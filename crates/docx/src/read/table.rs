// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `w:tbl`: grid, widths, borders, shading, merged cells and header rows as
//! an ODF table. Table styles are resolved into the cells that show them.

use super::Ctx;
use super::body::St;
use super::styles::Kind;
use crate::dom::{self, Node, Out};
use crate::props::{Border, ParaProps, RunProps, tw_to_len};

/// What a table style (and its ancestors) gives the table as a whole.
#[derive(Default, Clone)]
struct TblFmt {
    /// top, left, bottom, right, insideH, insideV
    borders: [Option<Border>; 6],
    /// top, left, bottom, right (twips)
    mar: [Option<i64>; 4],
}

#[derive(Default, Clone)]
struct CellFmt {
    shd: Option<String>,
    borders: [Option<Border>; 4],
}

const SIDES: [(&str, &str); 4] = [
    ("w:top", "w:top"),
    ("w:left", "w:start"),
    ("w:bottom", "w:bottom"),
    ("w:right", "w:end"),
];

/// The most grid columns a table gets (Word's own limit is 63). Spans,
/// `gridBefore` and the grid itself are clamped to it, so a hostile count
/// cannot ask for gigabytes of cells.
const MAX_GRID_COLS: usize = 1024;
/// The widest a grid column may be (about 17 m); keeps sums of widths from
/// overflowing.
const MAX_COL_TWIPS: i64 = 1 << 24;

/// The empty grid columns before a row's first cell, clamped.
fn grid_before(row_pr: Option<&Node>) -> usize {
    row_pr
        .and_then(|p| p.child("w:gridBefore"))
        .and_then(|g| g.int("w:val"))
        .unwrap_or(0)
        .clamp(0, MAX_GRID_COLS as i64) as usize
}

/// The rows of a table or of a content control inside it: Word wraps rows
/// in `w:sdt` (a repeating section), `w:ins`, `w:moveTo` and `w:customXml`.
fn rows_of(parent: &Node) -> Vec<&Node> {
    fn walk<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
        for c in &n.children {
            match c.name.as_str() {
                "w:tr" => out.push(c),
                "w:sdt" => {
                    if let Some(sc) = c.child("w:sdtContent") {
                        walk(sc, out);
                    }
                }
                "w:ins" | "w:moveTo" | "w:customXml" | "w:smartTag" => walk(c, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(parent, &mut out);
    out
}

fn side(n: &Node, i: usize) -> Option<&Node> {
    n.child(SIDES[i].0).or_else(|| n.child(SIDES[i].1))
}

fn read_tbl_borders(n: &Node, into: &mut [Option<Border>; 6]) {
    for (i, slot) in into.iter_mut().enumerate().take(4) {
        if let Some(b) = side(n, i) {
            *slot = Some(Border::from_xml(b));
        }
    }
    if let Some(b) = n.child("w:insideH") {
        into[4] = Some(Border::from_xml(b));
    }
    if let Some(b) = n.child("w:insideV") {
        into[5] = Some(Border::from_xml(b));
    }
}

fn read_mar(n: &Node, into: &mut [Option<i64>; 4]) {
    for (i, slot) in into.iter_mut().enumerate() {
        if let Some(c) = side(n, i) {
            *slot = c.int("w:w");
        }
    }
}

fn shd_fill(n: &Node) -> Option<String> {
    let s = n.child("w:shd")?;
    let f = s.attr("w:fill")?;
    (f.len() == 6 && f.chars().all(|c| c.is_ascii_hexdigit())).then(|| f.to_ascii_uppercase())
}

struct Look {
    first_row: bool,
    last_row: bool,
    first_col: bool,
    last_col: bool,
    no_hband: bool,
}

fn look(tbl_pr: Option<&Node>) -> Look {
    let mut l = Look {
        first_row: true,
        last_row: false,
        first_col: true,
        last_col: false,
        no_hband: false,
    };
    if let Some(n) = tbl_pr.and_then(|p| p.child("w:tblLook")) {
        if let Some(v) = n
            .attr("w:val")
            .and_then(|v| u32::from_str_radix(v, 16).ok())
        {
            l.first_row = v & 0x20 != 0;
            l.last_row = v & 0x40 != 0;
            l.first_col = v & 0x80 != 0;
            l.last_col = v & 0x100 != 0;
            l.no_hband = v & 0x200 != 0;
        }
        let on = |a: &str, d: bool| n.attr(a).map_or(d, |v| matches!(v, "1" | "true" | "on"));
        l.first_row = on("w:firstRow", l.first_row);
        l.last_row = on("w:lastRow", l.last_row);
        l.first_col = on("w:firstColumn", l.first_col);
        l.last_col = on("w:lastColumn", l.last_col);
        l.no_hband = on("w:noHBand", l.no_hband);
    }
    l
}

struct Cell<'a> {
    node: &'a Node,
    col: usize,
    span: usize,
    /// `Some(true)`: starts a vertical merge; `Some(false)`: continues one.
    vmerge: Option<bool>,
    rowspan: usize,
}

pub(super) fn table(cx: &mut Ctx, st: &mut St, tbl: &Node, out: &mut String) {
    let tbl_pr = tbl.child("w:tblPr");
    let style_id = tbl_pr
        .and_then(|p| p.child_val("w:tblStyle"))
        .map(str::to_owned);
    // Table style chain, base first.
    let mut chain: Vec<crate::read::styles::StyleDef> = Vec::new();
    if let Some(id) = style_id.as_deref() {
        chain = cx.sheet.chain(id).into_iter().cloned().collect();
        chain.reverse();
    } else if let Some(d) = cx.sheet.default_of(Kind::Table) {
        chain.push(d.clone());
    }
    let mut fmt = TblFmt::default();
    let mut t_ppr = ParaProps::default();
    let mut t_rpr = RunProps::default();
    for s in &chain {
        if let Some(p) = &s.tbl_pr {
            if let Some(b) = p.child("w:tblBorders") {
                read_tbl_borders(b, &mut fmt.borders);
            }
            if let Some(m) = p.child("w:tblCellMar") {
                read_mar(m, &mut fmt.mar);
            }
        }
        t_ppr.merge(&s.ppr);
        t_rpr.merge(&s.rpr);
    }
    // The table's own direct formatting.
    if let Some(p) = tbl_pr {
        if let Some(b) = p.child("w:tblBorders") {
            read_tbl_borders(b, &mut fmt.borders);
        }
        if let Some(m) = p.child("w:tblCellMar") {
            read_mar(m, &mut fmt.mar);
        }
    }
    let lk = look(tbl_pr);

    // Grid.
    let mut grid: Vec<i64> = tbl
        .child("w:tblGrid")
        .map(|g| {
            g.children_named("w:gridCol")
                .take(MAX_GRID_COLS)
                .map(|c| c.int("w:w").unwrap_or(0).clamp(0, MAX_COL_TWIPS))
                .collect()
        })
        .unwrap_or_default();
    let rows: Vec<&Node> = rows_of(tbl);

    // Cells with their grid positions.
    let mut matrix: Vec<Vec<Cell>> = Vec::new();
    for r in &rows {
        let mut col = grid_before(r.child("w:trPr"));
        let mut cells = Vec::new();
        let mut tcs: Vec<&Node> = Vec::new();
        for c in &r.children {
            match c.name.as_str() {
                "w:tc" => tcs.push(c),
                "w:sdt" => {
                    if let Some(sc) = c.child("w:sdtContent") {
                        tcs.extend(sc.children_named("w:tc"));
                    }
                }
                _ => {}
            }
        }
        for tc in tcs {
            let pr = tc.child("w:tcPr");
            let span = pr
                .and_then(|p| p.child("w:gridSpan"))
                .and_then(|g| g.int("w:val"))
                .unwrap_or(1)
                .clamp(1, MAX_GRID_COLS as i64) as usize;
            // Cells past the last column pile up on it rather than widening
            // the table without limit.
            let span = span.min(MAX_GRID_COLS.saturating_sub(col)).max(1);
            let vmerge = pr
                .and_then(|p| p.child("w:vMerge"))
                .map(|v| v.val() == Some("restart"));
            cells.push(Cell {
                node: tc,
                col,
                span,
                vmerge,
                rowspan: 1,
            });
            col = (col + span).min(MAX_GRID_COLS);
        }
        matrix.push(cells);
    }
    let ncols = grid
        .len()
        .max(
            matrix
                .iter()
                .map(|r| r.last().map_or(0, |c| c.col + c.span))
                .max()
                .unwrap_or(0),
        )
        .min(MAX_GRID_COLS);
    if grid.len() < ncols {
        // A grid that is short: spread what is missing over the rest.
        let known: i64 = grid.iter().sum();
        let missing = ncols - grid.len();
        let each = if known > 0 {
            (known / grid.len().max(1) as i64).max(360)
        } else {
            9000 / ncols.max(1) as i64
        };
        grid.extend(std::iter::repeat_n(each, missing));
    }
    if grid.iter().all(|w| *w == 0) {
        grid = vec![9000 / ncols.max(1) as i64; ncols];
    }
    // Row spans.
    for r in 0..matrix.len() {
        for ci in 0..matrix[r].len() {
            if matrix[r][ci].vmerge == Some(true) {
                let (col, mut n) = (matrix[r][ci].col, 1);
                let mut rr = r + 1;
                while rr < matrix.len() {
                    let cont = matrix[rr]
                        .iter()
                        .any(|c| c.col == col && c.vmerge == Some(false));
                    if !cont {
                        break;
                    }
                    n += 1;
                    rr += 1;
                }
                matrix[r][ci].rowspan = n;
            }
        }
    }

    let tname = format!(
        "Table{}",
        cx.counter
            .entry("table")
            .and_modify(|c| *c += 1)
            .or_insert(1)
    );
    // Table style.
    let total: i64 = grid.iter().sum();
    let mut tb = Out::new();
    let mut tattrs: Vec<(String, String)> = vec![("style:width".into(), tw_to_len(total))];
    let jc = tbl_pr.and_then(|p| p.child_val("w:jc"));
    let ind = tbl_pr
        .and_then(|p| p.child("w:tblInd"))
        .and_then(|i| i.int("w:w"))
        .unwrap_or(0);
    match jc {
        Some("center") => tattrs.push(("table:align".into(), "center".into())),
        Some("right") | Some("end") => tattrs.push(("table:align".into(), "right".into())),
        _ => {
            tattrs.push(("table:align".into(), "left".into()));
            if ind != 0 {
                tattrs.push(("fo:margin-left".into(), tw_to_len(ind)));
            }
        }
    }
    let _ = &mut tb;
    let master = st.pending_master.take();
    if st.pending_break {
        tattrs.push(("fo:break-before".into(), "page".into()));
        st.pending_break = false;
    }
    tattrs.push(("style:may-break-between-rows".into(), "true".into()));
    let mut body = Out::new();
    {
        let refs: Vec<(&str, &str)> = tattrs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        body.empty("style:table-properties", &refs);
    }
    // `style:master-page-name` belongs to the style, not its properties.
    let master_attr: Vec<(&str, &str)> = master
        .iter()
        .map(|m| ("style:master-page-name", m.as_str()))
        .collect();
    let table_style = cx.auto_style("table", "Tbl", &master_attr, &body.s);

    let mut o = Out::new();
    o.start(
        "table:table",
        &[("table:name", &tname), ("table:style-name", &table_style)],
    );
    for w in &grid {
        let mut b = Out::new();
        b.empty(
            "style:table-column-properties",
            &[("style:column-width", &tw_to_len(*w))],
        );
        let s = cx.auto_style("table-column", "Col", &[], &b.s);
        o.empty("table:table-column", &[("table:style-name", &s)]);
    }

    // Leading header rows go in `table:table-header-rows`.
    let is_header = |r: &Node| {
        r.child("w:trPr")
            .and_then(|p| p.child("w:tblHeader"))
            .is_some_and(|h| !matches!(h.val(), Some("0" | "false")))
    };
    let mut header_rows = 0;
    for r in &rows {
        if is_header(r) {
            header_rows += 1;
        } else {
            break;
        }
    }
    let nrows = rows.len();
    let default_mar = [
        fmt.mar[0].unwrap_or(0),
        fmt.mar[1].unwrap_or(108),
        fmt.mar[2].unwrap_or(0),
        fmt.mar[3].unwrap_or(108),
    ];
    for (ri, r) in rows.iter().enumerate() {
        if ri == 0 && header_rows > 0 {
            o.start("table:table-header-rows", &[]);
        }
        // Row style.
        let pr = r.child("w:trPr");
        let mut rb = Out::new();
        let mut rattrs: Vec<(&str, String)> = Vec::new();
        if let Some(h) = pr
            .and_then(|p| p.child("w:trHeight"))
            .and_then(|h| h.int("w:val"))
        {
            if pr
                .and_then(|p| p.child("w:trHeight"))
                .and_then(|h| h.attr("w:hRule"))
                == Some("exact")
            {
                rattrs.push(("style:row-height", tw_to_len(h)));
            } else {
                rattrs.push(("style:min-row-height", tw_to_len(h)));
            }
        }
        if pr.and_then(|p| p.child("w:cantSplit")).is_some() {
            rattrs.push(("fo:keep-together", "always".into()));
        }
        let rrefs: Vec<(&str, &str)> = rattrs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let row_style = if rrefs.is_empty() {
            None
        } else {
            rb.empty("style:table-row-properties", &rrefs);
            Some(cx.auto_style("table-row", "Row", &[], &rb.s))
        };
        match &row_style {
            Some(s) => o.start("table:table-row", &[("table:style-name", s)]),
            None => o.start("table:table-row", &[]),
        }
        let before = grid_before(pr);
        for _ in 0..before {
            o.raw("<table:table-cell office:value-type=\"string\"><text:p/></table:table-cell>");
        }
        let cells = &matrix[ri];
        let mut cursor = before;
        for cell in cells {
            while cursor < cell.col {
                o.raw(
                    "<table:table-cell office:value-type=\"string\"><text:p/></table:table-cell>",
                );
                cursor += 1;
            }
            cursor = cell.col + cell.span;
            if cell.vmerge == Some(false) {
                for _ in 0..cell.span {
                    o.raw("<table:covered-table-cell/>");
                }
                continue;
            }
            // Format: table style parts, then the cell's own.
            let mut cf = CellFmt::default();
            let mut part_ppr = ParaProps::default();
            let mut part_rpr = RunProps::default();
            let last_col = cell.col + cell.span >= ncols;
            let mut applies: Vec<&str> = Vec::new();
            if !lk.no_hband {
                let first = usize::from(lk.first_row);
                if ri >= first {
                    applies.push(if (ri - first) % 2 == 0 {
                        "band1Horz"
                    } else {
                        "band2Horz"
                    });
                }
            }
            if lk.first_col && cell.col == 0 {
                applies.push("firstCol");
            }
            if lk.last_col && last_col {
                applies.push("lastCol");
            }
            if lk.first_row && ri == 0 {
                applies.push("firstRow");
            }
            if lk.last_row && ri + 1 == nrows {
                applies.push("lastRow");
            }
            for s in &chain {
                if let Some(tc) = &s.tc_pr
                    && let Some(f) = shd_fill(tc)
                {
                    cf.shd = Some(f);
                }
                for kind in &applies {
                    for (k, part) in &s.parts {
                        if k == kind {
                            if let Some(tc) = &part.tc_pr {
                                if let Some(f) = shd_fill(tc) {
                                    cf.shd = Some(f);
                                }
                                if let Some(b) = tc.child("w:tcBorders") {
                                    for (i, slot) in cf.borders.iter_mut().enumerate() {
                                        if let Some(x) = side(b, i) {
                                            *slot = Some(Border::from_xml(x));
                                        }
                                    }
                                }
                            }
                            part_ppr.merge(&part.ppr);
                            part_rpr.merge(&part.rpr);
                        }
                    }
                }
            }
            // Borders from the table, by position.
            let pos = [ri == 0, cell.col == 0, ri + cell.rowspan >= nrows, last_col];
            let mut borders: [Option<Border>; 4] = Default::default();
            for i in 0..4 {
                borders[i] = if pos[i] {
                    fmt.borders[i].clone()
                } else {
                    fmt.borders[if i % 2 == 0 { 4 } else { 5 }].clone()
                };
                if cf.borders[i].is_some() {
                    borders[i] = cf.borders[i].clone();
                }
            }
            let pr = cell.node.child("w:tcPr");
            if let Some(b) = pr.and_then(|p| p.child("w:tcBorders")) {
                for (i, slot) in borders.iter_mut().enumerate() {
                    if let Some(x) = side(b, i) {
                        *slot = Some(Border::from_xml(x));
                    }
                }
            }
            let mut shd = cf.shd.clone();
            if let Some(f) = pr.and_then(shd_fill) {
                shd = Some(f);
            } else if pr
                .and_then(|p| p.child("w:shd"))
                .is_some_and(|s| s.attr("w:fill") == Some("auto"))
            {
                shd = None;
            }
            let mut mar = default_mar;
            if let Some(m) = pr.and_then(|p| p.child("w:tcMar")) {
                for (i, slot) in mar.iter_mut().enumerate() {
                    if let Some(c) = side(m, i)
                        && let Some(v) = c.int("w:w")
                    {
                        *slot = v;
                    }
                }
            }
            let mut cb = Out::new();
            let mut cattrs: Vec<(String, String)> = Vec::new();
            for (i, name) in ["top", "left", "bottom", "right"].iter().enumerate() {
                cattrs.push((format!("fo:padding-{name}"), tw_to_len(mar[i])));
            }
            for (i, name) in ["top", "left", "bottom", "right"].iter().enumerate() {
                cattrs.push((
                    format!("fo:border-{name}"),
                    borders[i]
                        .as_ref()
                        .map_or_else(|| "none".to_owned(), Border::to_odf),
                ));
            }
            if let Some(s) = &shd {
                cattrs.push((
                    "fo:background-color".into(),
                    format!("#{}", s.to_ascii_lowercase()),
                ));
            }
            match pr.and_then(|p| p.child_val("w:vAlign")) {
                Some("center") => cattrs.push(("style:vertical-align".into(), "middle".into())),
                Some("bottom") => cattrs.push(("style:vertical-align".into(), "bottom".into())),
                _ => {}
            }
            let refs: Vec<(&str, &str)> = cattrs
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            cb.empty("style:table-cell-properties", &refs);
            let cs = cx.auto_style("table-cell", "Cell", &[], &cb.s);
            let mut at: Vec<(String, String)> = vec![
                ("table:style-name".into(), cs),
                ("office:value-type".into(), "string".into()),
            ];
            if cell.span > 1 {
                at.push(("table:number-columns-spanned".into(), cell.span.to_string()));
            }
            if cell.rowspan > 1 {
                at.push(("table:number-rows-spanned".into(), cell.rowspan.to_string()));
            }
            let refs: Vec<(&str, &str)> =
                at.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            o.start("table:table-cell", &refs);
            // Cell content.
            let mut inner = St::default();
            let mut tp = t_ppr.clone();
            tp.merge(&part_ppr);
            let mut tr = t_rpr.clone();
            tr.merge(&part_rpr);
            inner.tbl = Some((tp, tr));
            let mut body = String::new();
            cx.blocks(&mut inner, cell.node, &mut body);
            cx.close_lists(&mut inner, &mut body);
            if body.is_empty() {
                body.push_str("<text:p/>");
            }
            o.raw(&body);
            o.end("table:table-cell");
            for _ in 1..cell.span {
                o.raw("<table:covered-table-cell/>");
            }
        }
        o.end("table:table-row");
        if ri + 1 == header_rows {
            o.end("table:table-header-rows");
        }
    }
    o.end("table:table");
    let _ = dom::text;
    out.push_str(&o.s);
}
