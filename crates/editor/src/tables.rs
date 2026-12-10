// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tables: inserting one, adding and removing rows and columns, and Tab
//! between cells.
//!
//! The CRDT keeps a table as a grid of cells with stable row and column IDs
//! (`skriv_crdt::loro_flow_backend::LoroFlowDocument::insert_row` and friends); these edits address
//! the cell holding the caret. They are structural: the layout input is
//! rebuilt, and an undo step restores the grid exactly.
//!
//! Merged cells are not split or grown: an edit that would cut across one
//! is refused, with a message, before anything changes.

use skriv_crdt::codec;
use skriv_crdt::logical::{LCell, LDoc, LNode, LTable, Para, Props};
use skriv_layout::from_model::length;
use skriv_layout::input::Block;
use skriv_model::{Attrs, NodeId, NodeMeta, PropertySet, Style, StyleChild, StyleEntry};

use crate::places::CellRef;
use crate::{Editor, Kind, LOCKED, Outcome};

const MERGED: &str = "the table has merged cells here";
const NOT_IN_TABLE: &str = "not in a table";

/// LibreOffice's default table: a half-point black border and 0.097 cm of
/// padding in every cell.
const BORDER: &str = "0.5pt solid #000000";
const PADDING: &str = "0.097cm";

/// Most rows and columns `insert_table` makes.
const MAX_ROWS: usize = 200;
const MAX_COLS: usize = 26;

fn span(c: &LCell, attr: &str) -> usize {
    c.props
        .get(attr)
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
        .max(1)
}

/// Whether a merged cell crosses the line between row `at - 1` and `at`.
fn splits_rows(t: &LTable, at: usize) -> bool {
    t.cells.iter().take(at).enumerate().any(|(r, row)| {
        row.iter()
            .any(|c| r + span(c, "table:number-rows-spanned") > at)
    })
}

/// Whether a merged cell crosses the line between column `at - 1` and `at`.
fn splits_cols(t: &LTable, at: usize) -> bool {
    t.cells.iter().any(|row| {
        row.iter()
            .take(at)
            .enumerate()
            .any(|(c, cell)| c + span(cell, "table:number-columns-spanned") > at)
    })
}

/// The first paragraph of a cell.
pub(crate) fn first_para(c: &LCell) -> Option<&str> {
    c.blocks.iter().find_map(|b| match b {
        LNode::Para(p) => Some(p.id.as_str()),
        _ => None,
    })
}

/// The top-level block of the body holding paragraph `pid`, at any depth.
pub(crate) fn top_level_of(l: &LDoc, pid: &str) -> Option<String> {
    fn holds(n: &LNode, pid: &str) -> bool {
        match n {
            LNode::Para(p) => p.id == pid,
            LNode::Container { children, .. } => children.iter().any(|c| holds(c, pid)),
            LNode::Table(t) => t
                .cells
                .iter()
                .flatten()
                .any(|c| c.blocks.iter().any(|b| holds(b, pid))),
            LNode::Embed { .. } => false,
        }
    }
    l.body
        .iter()
        .find(|n| holds(n, pid))
        .map(|n| n.id().to_owned())
}

/// Every `table:name` in the document.
pub(crate) fn table_names(nodes: &[LNode], out: &mut Vec<String>) {
    for n in nodes {
        match n {
            LNode::Table(t) => {
                if let Some(name) = t.props.get("table:name") {
                    out.push(name.clone());
                }
            }
            LNode::Container { children, .. } => table_names(children, out),
            _ => {}
        }
    }
}

fn style(family: &str, name: &str, set: &str, attrs: &[(&str, &str)]) -> StyleEntry {
    let mut a = Attrs::default();
    a.set("style:name", name);
    a.set("style:family", family);
    let mut props = Attrs::default();
    for (k, v) in attrs {
        props.set(k, *v);
    }
    StyleEntry::Style(Style {
        meta: NodeMeta::new(),
        default: false,
        attrs: a,
        children: vec![StyleChild::Props(PropertySet {
            meta: NodeMeta::new(),
            name: set.into(),
            attrs: props,
            children: Vec::new(),
        })],
    })
}

fn cm(pt: f32) -> String {
    format!("{:.3}cm", pt * 2.54 / 72.0)
}

impl Editor {
    /// Whether paragraph `flat` is in a table cell.
    pub fn in_table(&self, flat: usize) -> bool {
        self.place(flat).is_some()
    }

    /// The table, and where in it paragraph `flat` is.
    fn table_target(&self, flat: usize) -> Result<(CellRef, LTable), Outcome> {
        let Some((pid, _)) = self.body_at(flat) else {
            return Err(if self.place(flat).is_some() {
                self.refuse(LOCKED)
            } else {
                self.refuse(NOT_IN_TABLE)
            });
        };
        let Some(at) = self.places.cells.get(&pid).cloned() else {
            return Err(self.refuse(NOT_IN_TABLE));
        };
        match self.crdt.table(&at.table) {
            Some(t) => Ok((at, t)),
            None => Err(self.refuse(NOT_IN_TABLE)),
        }
    }

    /// Where the first paragraph of cell (`row`, `col`) of table `tid` is now.
    fn cell_flat(&self, tid: &str, row: usize, col: usize) -> Option<usize> {
        let t = self.crdt.table(tid)?;
        let cell = t.cells.get(row.min(t.cells.len().checked_sub(1)?))?;
        let id = first_para(cell.get(col.min(cell.len().checked_sub(1)?))?)?;
        self.input.paras().iter().position(|p| p.id == id)
    }

    /// Commit a structural change to the table, lay out again and put the
    /// caret in cell (`row`, `col`) of table `tid`, or where it was.
    fn table_done(&mut self, tid: &str, cell: (usize, usize), was: usize) -> Outcome {
        let hint = self.sync();
        let flat = self.cell_flat(tid, cell.0, cell.1).unwrap_or(was);
        self.finish(hint, true, (flat, 0))
    }

    /// A row above or below the one holding paragraph `flat`, its cells
    /// styled like the row next to it.
    pub fn insert_row(&mut self, flat: usize, below: bool, now: f64) -> Outcome {
        let (at, t) = match self.table_target(flat) {
            Ok(x) => x,
            Err(o) => return o,
        };
        let index = at.row + usize::from(below);
        if splits_rows(&t, index) {
            return self.refuse(MERGED);
        }
        self.begin(Kind::Structure, (flat, 0), now);
        let id = NodeId::mint().0;
        if !self.crdt.insert_row(&t.id, index, &id) {
            self.end_group();
            return self.refuse(NOT_IN_TABLE);
        }
        // The caret goes to the new row when it is below, else it stays in
        // its cell, which moved down one.
        let row = if below { index } else { at.row + 1 };
        self.table_done(&t.id, (row, at.col), flat)
    }

    /// Delete the row holding paragraph `flat`.
    pub fn delete_row(&mut self, flat: usize, now: f64) -> Outcome {
        let (at, t) = match self.table_target(flat) {
            Ok(x) => x,
            Err(o) => return o,
        };
        if t.rows.len() < 2 {
            return self.refuse("the last row can't be deleted");
        }
        if splits_rows(&t, at.row) || splits_rows(&t, at.row + 1) {
            return self.refuse(MERGED);
        }
        self.begin(Kind::Structure, (flat, 0), now);
        if !self.crdt.delete_row(&t.id, &t.rows[at.row].0) {
            self.end_group();
            return self.refuse(NOT_IN_TABLE);
        }
        let row = at.row.min(t.rows.len() - 2);
        self.table_done(&t.id, (row, at.col), flat)
    }

    /// A column left or right of the one holding paragraph `flat`. Its
    /// width is the table's average column width.
    pub fn insert_col(&mut self, flat: usize, right: bool, now: f64) -> Outcome {
        let (at, t) = match self.table_target(flat) {
            Ok(x) => x,
            Err(o) => return o,
        };
        let index = at.col + usize::from(right);
        if splits_cols(&t, index) {
            return self.refuse(MERGED);
        }
        let widths: Vec<f32> = t
            .cols
            .iter()
            .filter_map(|(_, p)| p.get("@width").and_then(|w| length(w)))
            .collect();
        let width = if widths.len() == t.cols.len() && !widths.is_empty() {
            widths.iter().sum::<f32>() / widths.len() as f32
        } else {
            self.input.page.body_width() / (t.cols.len() + 1) as f32
        };
        self.begin(Kind::Structure, (flat, 0), now);
        let id = NodeId::mint().0;
        if !self.crdt.insert_col(&t.id, index, &id, &cm(width)) {
            self.end_group();
            return self.refuse(NOT_IN_TABLE);
        }
        let col = if right { index } else { at.col + 1 };
        self.table_done(&t.id, (at.row, col), flat)
    }

    /// Delete the column holding paragraph `flat`.
    pub fn delete_col(&mut self, flat: usize, now: f64) -> Outcome {
        let (at, t) = match self.table_target(flat) {
            Ok(x) => x,
            Err(o) => return o,
        };
        if t.cols.len() < 2 {
            return self.refuse("the last column can't be deleted");
        }
        if splits_cols(&t, at.col) || splits_cols(&t, at.col + 1) {
            return self.refuse(MERGED);
        }
        self.begin(Kind::Structure, (flat, 0), now);
        if !self.crdt.delete_col(&t.id, &t.cols[at.col].0) {
            self.end_group();
            return self.refuse(NOT_IN_TABLE);
        }
        let col = at.col.min(t.cols.len() - 2);
        self.table_done(&t.id, (at.row, col), flat)
    }

    /// Tab (or Shift+Tab, `back`) in a table cell: the caret goes to the
    /// next (previous) cell; Tab in the last cell adds a row, as LibreOffice
    /// does. `None` when paragraph `flat` is not in a table.
    pub fn table_tab(&mut self, flat: usize, back: bool, now: f64) -> Option<Outcome> {
        let (b, cell) = self.block_of(flat)?;
        let (r, c, _) = cell?;
        let Block::Table(t) = &self.input.blocks[b] else {
            return None;
        };
        // First paragraph of every cell that has one, in order.
        let start = self.input.block_starts()[b];
        let mut firsts = Vec::new();
        let mut at = start;
        let mut here = 0;
        for (ri, row) in t.rows.iter().enumerate() {
            for (ci, cell) in row.iter().enumerate() {
                if cell.paras.is_empty() {
                    continue;
                }
                if (ri, ci) == (r, c) {
                    here = firsts.len();
                }
                firsts.push(at);
                at += cell.paras.len();
            }
        }
        let target = if back {
            here.checked_sub(1)
        } else {
            (here + 1 < firsts.len()).then_some(here + 1)
        };
        match target {
            Some(i) => {
                self.caret = (firsts[i], 0);
                Some(Outcome {
                    ok: true,
                    pages: self.pages().pages.len(),
                    caret: (firsts[i], 0),
                    ..Outcome::default()
                })
            }
            None if back => Some(Outcome {
                ok: true,
                pages: self.pages().pages.len(),
                caret: self.caret,
                ..Outcome::default()
            }),
            None => {
                // The last cell: a row after this one, caret in its first cell.
                let out = self.insert_row(flat, true, now);
                if !out.ok {
                    return Some(out);
                }
                let (at, _) = self.table_target(flat).ok()?;
                let flat = self.cell_flat(&at.table, at.row + 1, 0)?;
                self.caret = (flat, 0);
                Some(Outcome {
                    caret: (flat, 0),
                    ..out
                })
            }
        }
    }

    /// A new table of `rows` by `cols` empty cells after the block holding
    /// paragraph `flat`, in LibreOffice's default look: a thin black border
    /// round every cell and a little padding. The caret goes to its first
    /// cell.
    pub fn insert_table(&mut self, flat: usize, rows: usize, cols: usize, now: f64) -> Outcome {
        if rows == 0 || cols == 0 || rows > MAX_ROWS || cols > MAX_COLS {
            return self.refuse("a table needs 1 to 200 rows and 1 to 26 columns");
        }
        let Some((pid, _)) = self.body_at(flat) else {
            return self.refuse(LOCKED);
        };
        let l = self.crdt.read();
        let Some(anchor) = top_level_of(&l, &pid) else {
            return self.refuse(LOCKED);
        };
        let last_in_body = l.body.last().is_some_and(|n| n.id() == anchor);
        let mut names = Vec::new();
        table_names(&l.body, &mut names);
        let (table, entries) = self.new_table(&names, rows, cols, None);
        let tid = table.id.clone();
        let first_para = first_para(&table.cells[0][0]).map(str::to_owned);

        self.begin(Kind::Structure, (flat, 0), now);
        for e in entries {
            let key = format!("auto:{:05}", 90_000 + self.styles.content_automatic.len());
            self.crdt.put_style(&key, &codec::style_json(&e));
            self.styles.content_automatic.push(e);
        }
        self.styles_added = true;
        if !self.crdt.insert_after(&anchor, &LNode::Table(table)) {
            self.end_group();
            return self.refuse(LOCKED);
        }
        if last_in_body {
            // Room to keep typing after a table that ends the document.
            self.crdt.insert_para_after(
                &tid,
                &Para {
                    id: NodeId::mint().0,
                    props: Props::new(),
                    runs: Vec::new(),
                },
            );
        }
        let hint = self.sync();
        let caret = first_para
            .and_then(|id| self.input.paras().iter().position(|p| p.id == id))
            .unwrap_or(flat);
        self.finish(hint, true, (caret, 0))
    }

    /// A table of `rows` by `cols` cells in LibreOffice's default look, and
    /// the two automatic styles it needs (not yet added to the document).
    /// `names` are the table names the document uses. `content`, if given,
    /// holds each cell's paragraphs (`content[row][col]`).
    pub(crate) fn new_table(
        &self,
        names: &[String],
        rows: usize,
        cols: usize,
        content: Option<&[Vec<Vec<Para>>]>,
    ) -> (LTable, [StyleEntry; 2]) {
        // Free names: the table, its style, its cell style.
        let n = (1..)
            .find(|n| {
                let name = format!("Table{n}");
                !names.contains(&name)
                    && self.styles.find("table", &name).is_none()
                    && self
                        .styles
                        .find("table-cell", &format!("{name}.A1"))
                        .is_none()
            })
            .expect("a free name");
        let name = format!("Table{n}");
        let cell_style = format!("{name}.A1");
        let body = self.input.page.body_width();
        let entries = [
            style(
                "table",
                &name,
                "style:table-properties",
                &[("style:width", &cm(body)), ("table:align", "margins")],
            ),
            style(
                "table-cell",
                &cell_style,
                "style:table-cell-properties",
                &[
                    ("fo:padding", PADDING),
                    ("fo:border-left", BORDER),
                    ("fo:border-right", BORDER),
                    ("fo:border-top", BORDER),
                    ("fo:border-bottom", BORDER),
                ],
            ),
        ];
        let para_style = self
            .styles
            .find("paragraph", "Table_20_Contents")
            .is_some()
            .then_some("Table_20_Contents");

        let tid = NodeId::mint().0;
        let col_ids: Vec<String> = (0..cols).map(|_| NodeId::mint().0).collect();
        let mut table_props = Props::new();
        table_props.insert("table:name".into(), name.clone());
        table_props.insert("table:style-name".into(), name.clone());
        table_props.insert("@order".into(), "table:name table:style-name".into());
        let width = cm(body / cols as f32);
        let mut grid = Vec::new();
        let mut row_ids = Vec::new();
        for r in 0..rows {
            let rid = NodeId::mint().0;
            let mut row = Vec::new();
            for (c, cid) in col_ids.iter().enumerate() {
                let mut cell = skriv_crdt::new_cell(&format!("{rid}|{cid}"), None);
                cell.props
                    .insert("table:style-name".into(), cell_style.clone());
                cell.props
                    .insert("office:value-type".into(), "string".into());
                cell.props
                    .insert("calcext:value-type".into(), "string".into());
                cell.props.insert(
                    "@order".into(),
                    "table:style-name office:value-type calcext:value-type".into(),
                );
                let given = content
                    .and_then(|t| t.get(r)?.get(c))
                    .filter(|p| !p.is_empty());
                if let Some(paras) = given {
                    cell.blocks = paras.iter().cloned().map(LNode::Para).collect();
                } else if let Some(LNode::Para(p)) = cell.blocks.first_mut()
                    && let Some(s) = para_style
                {
                    p.props.insert("text:style-name".into(), s.into());
                }
                row.push(cell);
            }
            grid.push(row);
            row_ids.push((rid, Props::new()));
        }
        let table = LTable {
            id: tid.clone(),
            props: table_props,
            cols: col_ids
                .iter()
                .map(|id| {
                    let mut p = Props::new();
                    p.insert("@width".into(), width.clone());
                    (id.clone(), p)
                })
                .collect(),
            rows: row_ids,
            cells: grid,
        };
        (table, entries)
    }
}
