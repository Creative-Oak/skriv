// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The clipboard's structure: copying a selection as blocks (paragraphs
//! with character runs, styles, list membership and tables), and pasting
//! blocks at a caret, replacing the selection, as one undo step.
//!
//! The blocks are plain data (`serde`), so the app can make them from a
//! selection (`copy_blocks`: also the private skriv flavour of the
//! clipboard) or from pasted HTML (parsed in the browser) and hand them to
//! `paste_blocks`. Pasting goes through the CRDT by node ID and one
//! `Editor::sync` at the end, so it is incremental like any other edit.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use skriv_crdt::logical::{LNode, Para, Props, Run};
use skriv_layout::input::Snap;
use skriv_model::NodeId;

use crate::format::{self, CharProp, ValueProp};
use crate::lists::{self, ListKind};
use crate::tables;
use crate::{Editor, Kind, LOCKED, Outcome, Pos, places};

/// Prefix of every direct character property key in the CRDT.
const TEXT_PROPS: &str = "Δstyle:text-properties|";

/// Prefix of every direct paragraph property key in the CRDT.
const PARA_PROPS: &str = "Δstyle:paragraph-properties|";

/// Most cells a pasted table may have (the same limits as `insert_table`).
const MAX_ROWS: usize = 200;
const MAX_COLS: usize = 26;

/// Whether `name` is a safe XML QName (`prefix:local`) for an ODF property
/// attribute: ASCII letters/digits/`-`/`_`, starting with a letter on each
/// side of a single colon.
fn valid_odf_attr(name: &str) -> bool {
    let Some((prefix, local)) = name.split_once(':') else {
        return false;
    };
    let part = |s: &str| {
        let mut bytes = s.bytes();
        bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
            && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    part(prefix) && part(local)
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A stretch of text with one set of character formatting.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct PasteRun {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub b: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub i: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub u: bool,
    /// Struck through.
    #[serde(default, skip_serializing_if = "is_false")]
    pub s: bool,
    /// Size in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Background (highlight) colour, `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    /// The font's name (`Liberation Sans`, `Arial`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Other direct character properties, as the CRDT keys them (copied
    /// between skriv documents; only `Δstyle:text-properties|…` keys count).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, String>,
    /// The address the text links to (`http`, `https`, `mailto` or a
    /// `#bookmark`; anything else is dropped when it is pasted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// A picture's anchor (the chip): this run is that one character. The
    /// picture goes with it: its frame and its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pic: Option<PastePic>,
    /// A reference field (`text:sequence-ref` and its kin): its object JSON.
    /// `text` is what it showed. Pasted into a document that holds its
    /// target it is a reference again; anywhere else it is that text. The
    /// plain-text flavour has `%ref{text}` in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xref: Option<String>,
}

/// A picture on the clipboard: its frame as the document holds it (the
/// CRDT's object JSON, with `skriv:id`, the float rule and the size) and its
/// bytes (base64), so it can be pasted into another document, window or tab.
/// The plain-text flavour has `%fig{label}` in its place.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct PastePic {
    pub frame: String,
    #[serde(default)]
    pub bytes: String,
    /// Its caption, alternative text or name: what the token says.
    #[serde(default)]
    pub label: String,
    /// The media type of the bytes (for an `<img>` in the HTML flavour).
    #[serde(default)]
    pub mime: String,
    /// A text box (the frame names one): its paragraphs' text, for a document
    /// that does not hold the box, and the ID of the box it was copied from
    /// (so a copy within one document keeps its formatting).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub src: String,
}

/// A list item's place: kind and nesting level (0 is the outermost list).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct PasteList {
    pub ordered: bool,
    #[serde(default)]
    pub level: usize,
}

/// One block: a paragraph (with its style, heading level and list), or a
/// table (`table[row][column]` is the cell's blocks; cells hold paragraphs).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct PasteBlock {
    #[serde(default)]
    pub runs: Vec<PasteRun>,
    /// A named paragraph style from the document it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Outline level 1 to 6, for a heading (used when the style is unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<PasteList>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<Vec<Vec<Vec<PasteBlock>>>>,
    /// Direct paragraph properties (indents, spacing, line spacing, tab
    /// stops, alignment), as the CRDT keys them: copied between skriv
    /// documents, with whole paragraphs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, String>,
}

impl PasteBlock {
    fn structural(&self) -> bool {
        self.list.is_some() || self.heading.is_some() || self.style.is_some()
    }
}

/// Text as the CRDT takes it: no controls (a tab stays: it becomes a
/// `text:tab`), no object placeholders.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if matches!(c, '\n' | '\r') { ' ' } else { c })
        .filter(|c| (*c == '\t' || !c.is_control()) && *c != skriv_crdt::logical::OBJ)
        .collect()
}

fn known_keys() -> Vec<String> {
    let mut v = Vec::new();
    for p in [
        CharProp::Bold,
        CharProp::Italic,
        CharProp::Underline,
        CharProp::Strike,
    ] {
        v.extend(p.keys());
    }
    for p in [
        ValueProp::Size,
        ValueProp::Color,
        ValueProp::Background,
        ValueProp::Font,
    ] {
        v.extend(p.keys());
    }
    v
}

/// The CRDT marks a run stands for.
fn run_marks(r: &PasteRun) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    if let Some(href) = r.link.as_deref().map(str::trim)
        && crate::links::storable(href)
    {
        m.insert("link".to_owned(), crate::links::link_json(None, href));
    }
    for (k, v) in &r.marks {
        if let Some(attr) = k.strip_prefix(TEXT_PROPS)
            && valid_odf_attr(attr)
            && !k.contains("font-name")
            && !k.contains("rsid")
        {
            m.insert(k.clone(), v.clone());
        }
    }
    for (on, prop) in [
        (r.b, CharProp::Bold),
        (r.i, CharProp::Italic),
        (r.u, CharProp::Underline),
        (r.s, CharProp::Strike),
    ] {
        if on {
            for (k, v) in prop.marks(true) {
                m.insert(k, v.to_owned());
            }
        }
    }
    if let Some(v) = r
        .size
        .and_then(|s| ValueProp::Size.parse(&format!("{s}pt")))
    {
        for k in ValueProp::Size.keys() {
            m.insert(k, v.clone());
        }
    }
    for (value, prop) in [
        (&r.color, ValueProp::Color),
        (&r.bg, ValueProp::Background),
        (&r.font, ValueProp::Font),
    ] {
        if let Some(v) = value.as_deref().and_then(|c| prop.parse(c)) {
            for k in prop.keys() {
                m.insert(k, v.clone());
            }
        }
    }
    m
}

/// A CRDT run as a clipboard run.
fn paste_run(r: &Run, known: &[String]) -> PasteRun {
    let g = |attr: &str| r.marks.get(&format!("{TEXT_PROPS}{attr}"));
    PasteRun {
        pic: None,
        xref: None,
        text: clean(&r.text),
        b: g("fo:font-weight")
            .is_some_and(|v| v == "bold" || v.parse::<u32>().is_ok_and(|n| n >= 600)),
        i: g("fo:font-style").is_some_and(|v| v == "italic" || v == "oblique"),
        u: g("style:text-underline-style").is_some_and(|v| v != "none"),
        s: g("style:text-line-through-style").is_some_and(|v| v != "none"),
        size: g("fo:font-size")
            .and_then(|v| v.strip_suffix("pt"))
            .and_then(|v| v.parse().ok()),
        color: g("fo:color").filter(|c| c.starts_with('#')).cloned(),
        bg: g("fo:background-color")
            .filter(|c| c.starts_with('#'))
            .cloned(),
        font: g("style:font-name").cloned(),
        link: r
            .marks
            .get("link")
            .map(|j| crate::links::href_of(j))
            .filter(|h| !h.is_empty()),
        marks: r
            .marks
            .iter()
            .filter(|(k, _)| {
                k.starts_with(TEXT_PROPS)
                    && !known.contains(k)
                    && !k.contains("font-name")
                    && !k.contains("rsid")
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    }
}

/// The runs of `p` between CRDT positions `s` and `e`.
fn slice(p: &Para, s: usize, e: usize, known: &[String]) -> Vec<PasteRun> {
    let mut out = Vec::new();
    let mut at = 0;
    for r in &p.runs {
        let n = r.text.chars().count();
        let (lo, hi) = (at.max(s), (at + n).min(e));
        at += n;
        if lo >= hi {
            continue;
        }
        // A picture's anchor is a run of its own, with the picture in it.
        if r.text.starts_with(skriv_crdt::logical::OBJ)
            && lo == at - n
            && let Some(j) = r.marks.get("obj")
            && let Some(skriv_model::Inline::Frame(f)) = skriv_crdt::codec::parse_object(j)
            && (f
                .children
                .iter()
                .any(|c| matches!(c, skriv_model::FrameChild::Image(_)))
                || f.stripped_box().is_some())
        {
            out.push(PasteRun {
                pic: Some(PastePic {
                    frame: j.clone(),
                    label: crate::pictures::picture_label(&f),
                    ..PastePic::default()
                }),
                ..PasteRun::default()
            });
            continue;
        }
        // A reference travels as itself, with what it showed.
        if r.text.starts_with(skriv_crdt::logical::OBJ)
            && lo == at - n
            && let Some(j) = r.marks.get("obj")
            && let Some(skriv_model::Inline::Field(f)) = skriv_crdt::codec::parse_object(j)
            && f.kind == skriv_model::FieldKind::Reference
        {
            let shown: String = f
                .display
                .iter()
                .filter_map(|i| match i {
                    skriv_model::Inline::Text(t) => Some(t.text.as_str()),
                    _ => None,
                })
                .collect();
            out.push(PasteRun {
                text: shown,
                xref: Some(j.clone()),
                ..PasteRun::default()
            });
            continue;
        }
        // A tab object copies as a tab character.
        let objs = r
            .marks
            .get("obj")
            .is_some_and(|j| crate::parafmt::is_tab_json(j));
        let mut marks = r.marks.clone();
        let text: String = r
            .text
            .chars()
            .skip(lo - (at - n))
            .take(hi - lo)
            .map(|c| {
                if objs && c == skriv_crdt::logical::OBJ {
                    '\t'
                } else {
                    c
                }
            })
            .collect();
        if objs {
            marks.remove("obj");
        }
        let piece = Run { text, marks };
        let run = paste_run(&piece, known);
        if !run.text.is_empty() {
            out.push(run);
        }
    }
    out
}

impl Editor {
    // ------------------------------------------------------------- copy

    /// The selection from `a` to `b` as clipboard blocks. Paragraphs keep
    /// their style, heading level and list kind and level; character
    /// formatting is the direct formatting (what differs from the style).
    /// A selection across two or more cells of one table gives the table
    /// (whole cells, the rectangle the selection spans).
    pub fn copy_blocks(&self, a: Pos, b: Pos) -> Vec<PasteBlock> {
        let (a, b) = self.span(a, b);
        let known = known_keys();
        let last = b.0.min(self.input.all_paras().len().saturating_sub(1));
        let mut out = Vec::new();
        let mut f = a.0;
        let region = self.region(a.0);
        while f <= last && self.region(f) == region {
            if let Some((block, end)) = self.copy_table(f, last, &known) {
                out.push(block);
                f = end + 1;
                continue;
            }
            let lo = if f == a.0 { a.1 } else { 0 };
            let hi = if f == b.0 { b.1 } else { self.para_len(f) };
            if let Some(block) = self.copy_para(f, lo, hi, &known) {
                out.push(block);
            }
            f += 1;
        }
        out
    }

    fn copy_para(&self, f: usize, lo: usize, hi: usize, known: &[String]) -> Option<PasteBlock> {
        let (pid, map) = self.para_at(f)?;
        let lp = self.crdt.para(&pid)?;
        let s = map.to_pos(lo, true, Snap::Before);
        let e = map.to_pos(hi, false, Snap::After).max(s);
        let mut runs = slice(&lp, s, e, known);
        self.fill_pictures(&mut runs);
        // A reference's cached text may be stale: what the layout shows now.
        if runs.iter().any(|r| r.xref.is_some())
            && let Some(p) = self.input.all_paras().get(f)
        {
            let mut shown =
                p.xf.iter()
                    .filter(|x| {
                        matches!(x.kind, skriv_layout::input::XKind::Ref { .. })
                            && x.at >= lo
                            && x.at < hi.max(lo + 1)
                    })
                    .map(|x| p.text.chars().skip(x.at).take(x.len).collect::<String>());
            for r in runs.iter_mut().filter(|r| r.xref.is_some()) {
                if let Some(t) = shown.next() {
                    r.text = t;
                }
            }
        }
        let mut block = self.block_of_para(&lp, runs);
        // Only a paragraph taken whole brings its style and list with it.
        if lo == 0 && hi >= self.para_len(f) {
            block.list = self.list_of(f, &pid);
        } else {
            block.style = None;
            block.heading = None;
            block.props.clear();
        }
        Some(block)
    }

    fn block_of_para(&self, lp: &Para, runs: Vec<PasteRun>) -> PasteBlock {
        let style = format::style_of(&lp.props).map(str::to_owned);
        let heading = style
            .as_deref()
            .and_then(|s| format::outline_level(&self.styles, s))
            .or_else(|| {
                lp.props
                    .get("text:outline-level")
                    .and_then(|l| l.parse().ok())
                    .filter(|l: &u8| (1..=6).contains(l))
            });
        // A page break belongs to one place, not to the paragraph's text.
        let props = lp
            .props
            .iter()
            .filter(|(k, _)| k.starts_with(PARA_PROPS) && !k.ends_with("fo:break-before"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        PasteBlock {
            runs,
            style,
            heading,
            props,
            ..PasteBlock::default()
        }
    }

    /// The list paragraph `f` is an item of: its kind and nesting level.
    fn list_of(&self, f: usize, pid: &str) -> Option<PasteList> {
        let kind = self.list_kind(f)?;
        let it = self.places.items.get(pid)?;
        let mut level = 0;
        let mut cur = it.list.clone();
        while let Some(parent) = self
            .places
            .lists
            .get(&cur)
            .and_then(|l| l.parent_item.clone())
        {
            level += 1;
            match self
                .places
                .item_para
                .get(&parent)
                .and_then(|p| self.places.items.get(p))
            {
                Some(i) => cur = i.list.clone(),
                None => break,
            }
        }
        Some(PasteList {
            ordered: kind == ListKind::Number,
            level,
        })
    }

    /// If paragraph `f` starts a run of paragraphs in one table that spans
    /// two or more cells: the table block for the rectangle of cells, and
    /// the last paragraph (up to `last`) the run covers.
    fn copy_table(&self, f: usize, last: usize, known: &[String]) -> Option<(PasteBlock, usize)> {
        let paras = self.input.paras();
        let at = self.places.cells.get(&paras.get(f)?.id)?.clone();
        let (mut r, mut c) = ((at.row, at.row), (at.col, at.col));
        let mut end = f;
        for (g, p) in paras.iter().enumerate().take(last + 1).skip(f + 1) {
            match self.places.cells.get(&p.id) {
                Some(x) if x.table == at.table => {
                    r = (r.0.min(x.row), r.1.max(x.row));
                    c = (c.0.min(x.col), c.1.max(x.col));
                    end = g;
                }
                _ => break,
            }
        }
        if r.0 == r.1 && c.0 == c.1 {
            return None;
        }
        let t = self.crdt.table(&at.table)?;
        let rows = (r.0..=r.1)
            .map(|ri| {
                (c.0..=c.1)
                    .map(|ci| {
                        let cell = &t.cells[ri][ci];
                        cell.blocks
                            .iter()
                            .filter_map(|n| match n {
                                LNode::Para(p) => {
                                    let n = p.len();
                                    Some(self.block_of_para(p, slice(p, 0, n, known)))
                                }
                                _ => None,
                            })
                            .collect()
                    })
                    .collect()
            })
            .collect();
        Some((
            PasteBlock {
                table: Some(rows),
                ..PasteBlock::default()
            },
            end,
        ))
    }

    // ------------------------------------------------------------ paste

    /// Replace the selection `a..b` (a caret if equal) with `blocks`, as
    /// one undo step.
    ///
    /// The first block's text joins the paragraph at the caret (its style
    /// applies only if that paragraph is empty); the last block's text joins
    /// what followed the caret; the blocks between become paragraphs, list
    /// items or tables after it. In a table cell, lists and tables become
    /// paragraphs (a table's rows become one paragraph each, cells apart by a
    /// space); in a list item, paragraphs become items.
    pub fn paste_blocks(&mut self, a: Pos, b: Pos, blocks: &[PasteBlock], now: f64) -> Outcome {
        let (a, b) = self.span(a, b);
        if blocks.is_empty() {
            return self.refuse("nothing to paste");
        }
        let Some((pid, map)) = self.para_at(a.0) else {
            return self.refuse(LOCKED);
        };
        if a != b {
            if self.para_at(b.0).is_none() {
                return self.refuse(LOCKED);
            }
            if self.place(a.0) != self.place(b.0) {
                return self
                    .refuse("a selection that leaves or enters a table can't be replaced yet");
            }
            if self.middle_ids(a.0, b.0).is_err() {
                return self.refuse("a selection across a table can't be replaced yet");
            }
        }
        if self.region(a.0) != self.region(b.0) {
            return self.refuse("a selection can't go between the text and a note");
        }
        // A note takes plain paragraphs with character formatting only.
        let in_note = self.region(a.0).is_some();
        let in_cell = in_note || self.place(a.0).is_some();
        let item = self.places.items.get(&pid).cloned();
        let mut blocks = flatten(blocks, in_cell, item.is_some());
        if in_note {
            for b in &mut blocks {
                b.style = None;
                b.heading = None;
                b.list = None;
                b.table = None;
            }
        }
        if blocks.is_empty() {
            return self.refuse("nothing to paste");
        }
        self.adopt_pictures(&mut blocks, in_note, in_cell || item.is_some());

        self.end_group();
        self.begin(Kind::Structure, a, now);
        for c in std::mem::take(&mut self.pending_boxes) {
            self.crdt.add_note(&c);
        }
        let mut pos = map.to_pos(a.1.min(self.para_len(a.0)), true, Snap::After);
        if a != b {
            pos = self.cut(&pid, &map, a, b);
        }
        self.textify(&pid);
        let Some(lp) = self.crdt.para(&pid) else {
            return self.refuse_begun(LOCKED);
        };
        let len = lp.len();
        let (tail, head_empty) = (pos < len, pos == 0);
        let n = blocks.len();
        let first = &blocks[0];
        let first_struct = first.table.is_none() && first.structural();
        let list_inline = in_cell || item.is_some();
        let inline = first.table.is_none()
            && (!first_struct
                || (head_empty && (first.list.is_none() || list_inline))
                || (tail && !head_empty));
        let split = tail && (n >= 2 || !inline || (first_struct && head_empty));

        // The paragraph after the caret, if the pasted blocks go between.
        let mut q: Option<String> = None;
        if split {
            let qid = NodeId::mint().0;
            let ok = match &item {
                Some(it) => {
                    let runs = places::tail(&lp, pos);
                    self.crdt.delete_text(&pid, pos, len - pos);
                    let node = LNode::Container {
                        id: NodeId::mint().0,
                        kind: "item".into(),
                        props: places::copy_props(&it.props),
                        children: vec![LNode::Para(Para {
                            id: qid.clone(),
                            props: places::copy_props(&lp.props),
                            runs,
                        })],
                    };
                    let ok = self.crdt.insert_after(&it.item, &node);
                    let mut after = qid.clone();
                    for r in &it.rest {
                        if self.crdt.move_block_after(r, &after) {
                            after = r.clone();
                        }
                    }
                    ok
                }
                None => self.crdt.split_para(&pid, pos, &qid),
            };
            if !ok {
                return self.refuse_begun("the paragraph can't be split here");
            }
            q = Some(qid);
        }

        // The first block, into the paragraph at the caret.
        let mut end: (String, usize) = (pid.clone(), pos);
        let mut rest = &blocks[..];
        if inline {
            end.1 = self.put_runs(&pid, pos, &first.runs);
            if head_empty
                && (split || !tail)
                && let Some((name, _)) = self.resolve_style(first)
            {
                self.apply_style(&pid, &name);
            }
            rest = &blocks[1..];
        }
        let merge_last = q.is_some() && rest.last().is_some_and(|l| l.table.is_none());
        let (middle, last) = if merge_last {
            (&rest[..rest.len() - 1], rest.last())
        } else {
            (rest, None)
        };

        // The blocks between, as nodes after the paragraph (or its item).
        let base = self.base_props(&lp);
        let mut after = item.as_ref().map_or(pid.clone(), |it| it.item.clone());
        let mut names = Vec::new();
        let cell_props = self.cell_props();
        let mut i = 0;
        let mut trailing_table = false;
        while i < middle.len() {
            let blk = &middle[i];
            trailing_table = false;
            if let Some(rows) = &blk.table {
                if names.is_empty() {
                    let l = self.crdt.read();
                    tables::table_names(&l.body, &mut names);
                }
                let cells: Vec<Vec<Vec<Para>>> = rows
                    .iter()
                    .take(MAX_ROWS)
                    .map(|row| {
                        row.iter()
                            .take(MAX_COLS)
                            .map(|c| {
                                c.iter()
                                    .filter(|b| b.table.is_none())
                                    .map(|b| self.new_para(b, &cell_props))
                                    .collect()
                            })
                            .collect()
                    })
                    .collect();
                let cols = cells.iter().map(Vec::len).max().unwrap_or(0);
                if cells.is_empty() || cols == 0 {
                    i += 1;
                    continue;
                }
                let cells: Vec<Vec<Vec<Para>>> = cells
                    .into_iter()
                    .map(|mut r| {
                        r.resize(cols, Vec::new());
                        r
                    })
                    .collect();
                let (table, entries) = self.new_table(&names, cells.len(), cols, Some(&cells));
                if let Some(LNode::Para(p)) = table
                    .cells
                    .last()
                    .and_then(|r| r.last())
                    .and_then(|c| c.blocks.last())
                {
                    end = (p.id.clone(), p.len());
                }
                for e in entries {
                    let key = format!("auto:{:05}", 90_000 + self.styles.content_automatic.len());
                    self.crdt
                        .put_style(&key, &skriv_crdt::codec::style_json(&e));
                    self.styles.content_automatic.push(e);
                }
                self.styles_added = true;
                names.push(table.props.get("table:name").cloned().unwrap_or_default());
                let id = table.id.clone();
                if self.crdt.insert_after(&after, &LNode::Table(table)) {
                    after = id;
                    trailing_table = true;
                }
                i += 1;
            } else if blk.list.is_some() && !in_cell {
                let mut j = i;
                while j < middle.len() && middle[j].list.is_some() && middle[j].table.is_none() {
                    j += 1;
                }
                let run = &middle[i..j];
                let min = run
                    .iter()
                    .filter_map(|b| b.list.as_ref())
                    .map(|l| l.level)
                    .min();
                let items: Vec<(usize, ListKind, Para)> = run
                    .iter()
                    .map(|b| {
                        let l = b.list.as_ref().expect("list blocks");
                        let kind = if l.ordered {
                            ListKind::Number
                        } else {
                            ListKind::Bullet
                        };
                        (l.level - min.unwrap_or(0), kind, self.new_para(b, &base))
                    })
                    .collect();
                if let Some((_, _, p)) = items.last() {
                    end = (p.id.clone(), p.len());
                }
                let list = self.list_node(&items, 0);
                // In a list item the items join the list; elsewhere the
                // list is a new block.
                let nodes = match (&item, list) {
                    (Some(_), LNode::Container { children, .. }) => children,
                    (_, list) => vec![list],
                };
                for node in nodes {
                    let id = node.id().to_owned();
                    if self.crdt.insert_after(&after, &node) {
                        after = id;
                    }
                }
                i = j;
            } else {
                let para = self.new_para(blk, &base);
                end = (para.id.clone(), para.len());
                let node = match &item {
                    Some(it) => lists::container(
                        "item",
                        places::copy_props(&it.props),
                        vec![LNode::Para(para)],
                    ),
                    None => LNode::Para(para),
                };
                let id = node.id().to_owned();
                if self.crdt.insert_after(&after, &node) {
                    after = id;
                }
                i += 1;
            }
        }

        // The last block, in front of what followed the caret; or room to
        // keep typing after a table that ends what was pasted.
        if let (Some(qid), Some(l)) = (&q, last) {
            end = (qid.clone(), self.put_runs(qid, 0, &l.runs));
        } else if trailing_table {
            match &q {
                Some(qid) => end = (qid.clone(), 0),
                None => {
                    let para = Para {
                        id: NodeId::mint().0,
                        props: base.clone(),
                        runs: Vec::new(),
                    };
                    end = (para.id.clone(), 0);
                    self.crdt.insert_after(&after, &LNode::Para(para));
                }
            }
        }
        // A list or table that stood in for an empty paragraph replaces it.
        if !inline && head_empty && !list_inline {
            self.crdt.delete_block(&pid);
        }

        let hint = self.sync();
        let caret = self
            .input
            .all_paras()
            .iter()
            .position(|p| p.id == end.0)
            .map_or(a, |f| (f, self.map(f).to_offset(end.1)));
        let out = self.finish(hint, true, caret);
        self.end_group();
        out
    }

    /// Delete `a..b` without opening a step or syncing; the CRDT position
    /// in paragraph `pid` (the one `a` is in) the caret is at afterwards.
    fn cut(&mut self, pid: &str, map: &skriv_layout::input::ParaMap, a: Pos, b: Pos) -> usize {
        let s = map.to_pos(a.1, true, Snap::Before);
        let Some((pb, mb)) = self.para_at(b.0) else {
            return s;
        };
        if a.0 == b.0 {
            let e = map.to_pos(b.1, false, Snap::After);
            if e > s {
                self.crdt.delete_text(pid, s, e - s);
            }
            return s;
        }
        let middle = self.middle_ids(a.0, b.0).unwrap_or_default();
        let len_a = self.crdt.para_len(pid).unwrap_or(s);
        if len_a > s {
            self.crdt.delete_text(pid, s, len_a - s);
        }
        let e = mb.to_pos(b.1, false, Snap::After);
        if e > 0 {
            self.crdt.delete_text(&pb, 0, e);
        }
        for id in &middle {
            self.crdt.delete_block(id);
        }
        if !self.crdt.join_para(&pb) {
            self.merge_into(pid, &pb);
        }
        s
    }

    /// Insert `runs` into paragraph `pid` at CRDT position `at`, with their
    /// own formatting and none of what the text around passes on. Returns
    /// the position after them.
    fn put_runs(&mut self, pid: &str, mut at: usize, runs: &[PasteRun]) -> usize {
        for r in runs {
            if let Some(pic) = &r.pic {
                if self.put_picture_anchor(pid, at, &pic.frame) {
                    at += 1;
                }
                continue;
            }
            if let Some(j) = self.live_xref(r)
                && self.put_picture_anchor(pid, at, &j)
            {
                at += 1;
                continue;
            }
            let text = clean(&r.text);
            let want = run_marks(r);
            for (i, piece) in text.split('\t').enumerate() {
                if i > 0 && self.put_tab(pid, at) {
                    at += 1;
                }
                let n = piece.chars().count();
                if n == 0 {
                    continue;
                }
                self.crdt.insert_text(pid, at, piece);
                if let Some(p) = self.crdt.para(pid) {
                    let mut keys: Vec<String> = p
                        .runs
                        .iter()
                        .flat_map(|r| r.marks.keys().cloned())
                        .collect();
                    keys.sort();
                    keys.dedup();
                    for k in keys {
                        if !want.contains_key(&k) {
                            self.crdt.mark(pid, at, at + n, &k, None);
                        }
                    }
                }
                for (k, v) in &want {
                    self.crdt.mark(pid, at, at + n, k, Some(v));
                }
                at += n;
            }
        }
        at
    }

    /// The style (and outline level) a block asks for, if the document has
    /// it: its own named style, or the heading style of its level.
    fn resolve_style(&self, b: &PasteBlock) -> Option<(String, Option<u8>)> {
        if let Some(n) = &b.style
            && self.styles.find("paragraph", n).is_some()
        {
            return Some((n.clone(), format::outline_level(&self.styles, n)));
        }
        let h = b.heading.filter(|h| (1..=6).contains(h))?;
        let all = format::styles(&self.styles);
        let exact = format!("Heading_20_{h}");
        all.iter()
            .find(|s| s.name == exact)
            .or_else(|| all.iter().find(|s| s.level == Some(h)))
            .map(|s| (s.name.clone(), s.level))
    }

    /// Properties for paragraphs made next to `lp`: its own, minus what
    /// belongs to one place (a page break) and what makes it a heading.
    fn base_props(&self, lp: &Para) -> Props {
        let mut p = places::copy_props(&lp.props);
        for k in [
            "Δ@style:master-page-name",
            "Δstyle:paragraph-properties|fo:break-before",
        ] {
            p.remove(k);
        }
        if p.contains_key("@h") {
            for k in ["@h", "text:outline-level", "@style", "text:style-name"] {
                p.remove(k);
            }
            let next = format::style_of(&lp.props)
                .and_then(|s| format::style_attr(&self.styles, s, "style:next-style-name"));
            if let Some(n) = next {
                p.insert("@style".into(), n.to_owned());
            }
        }
        p
    }

    /// A new paragraph for `b`: its style if the document has it, else
    /// `base`.
    fn new_para(&self, b: &PasteBlock, base: &Props) -> Para {
        let props = match self.resolve_style(b) {
            Some((name, level)) => {
                let mut p = Props::new();
                p.insert("@style".into(), name);
                if let Some(l) = level {
                    p.insert("@h".into(), "1".into());
                    p.insert("text:outline-level".into(), l.to_string());
                }
                p
            }
            None => base.clone(),
        };
        let mut props = props;
        for (k, v) in &b.props {
            if let Some(attr) = k.strip_prefix(PARA_PROPS)
                && valid_odf_attr(attr)
                && !k.ends_with("fo:break-before")
            {
                if attr == skriv_crdt::codec::TAB_STOPS {
                    // `style:tab-stops` is emitted as raw child XML on ODF export;
                    // always parse and re-emit through `tab_stops_xml` so untrusted
                    // clipboard payloads cannot inject arbitrary XML.
                    let stops = skriv_layout::from_model::parse_tab_stops(v);
                    if !stops.is_empty() {
                        props.insert(k.clone(), crate::parafmt::tab_stops_xml(&stops));
                    }
                } else {
                    props.insert(k.clone(), v.clone());
                }
            }
        }
        Para {
            id: NodeId::mint().0,
            props,
            runs: b
                .runs
                .iter()
                .flat_map(|r| {
                    if let Some(pic) = &r.pic {
                        return vec![Run {
                            text: skriv_crdt::logical::OBJ.to_string(),
                            marks: BTreeMap::from([("obj".to_owned(), pic.frame.clone())]),
                        }];
                    }
                    if let Some(j) = self.live_xref(r) {
                        return vec![Run {
                            text: skriv_crdt::logical::OBJ.to_string(),
                            marks: BTreeMap::from([("obj".to_owned(), j.clone())]),
                        }];
                    }
                    let marks = run_marks(r);
                    let mut out = Vec::new();
                    for (i, piece) in clean(&r.text).split('\t').enumerate() {
                        if i > 0 {
                            out.push(Run {
                                text: skriv_crdt::logical::OBJ.to_string(),
                                marks: BTreeMap::from([(
                                    "obj".to_owned(),
                                    crate::parafmt::tab_json(),
                                )]),
                            });
                        }
                        if !piece.is_empty() {
                            out.push(Run {
                                text: piece.to_owned(),
                                marks: marks.clone(),
                            });
                        }
                    }
                    out
                })
                .collect(),
        }
    }

    /// Paragraphs in a new table's cells take the cell paragraph style
    /// unless they ask for their own.
    fn cell_props(&self) -> Props {
        let mut p = Props::new();
        if self.styles.find("paragraph", "Table_20_Contents").is_some() {
            p.insert("text:style-name".into(), "Table_20_Contents".into());
        }
        p
    }

    /// A list of `items` (level, kind, paragraph), from `level` on: items
    /// deeper than the level are nested in the item before them.
    fn list_node(&mut self, items: &[(usize, ListKind, Para)], level: usize) -> LNode {
        let kind = items.first().map_or(ListKind::Bullet, |i| i.1);
        let mut children = Vec::new();
        let mut i = 0;
        while i < items.len() {
            let para = items[i].2.clone();
            i += 1;
            let mut j = i;
            while j < items.len() && items[j].0 > level {
                j += 1;
            }
            let mut kids = vec![LNode::Para(para)];
            if j > i {
                kids.push(self.list_node(&items[i..j], level + 1));
            }
            children.push(lists::container("item", Props::new(), kids));
            i = j;
        }
        let mut props = Props::new();
        props.insert("text:style-name".into(), self.list_style(kind));
        lists::container("list", props, children)
    }
}

/// The blocks as the destination can take them: in a table cell or a list
/// item, a table becomes one paragraph per row (cells apart by a space); in
/// a cell, lists become plain paragraphs.
fn flatten(blocks: &[PasteBlock], in_cell: bool, in_item: bool) -> Vec<PasteBlock> {
    let mut out = Vec::new();
    for b in blocks {
        match &b.table {
            Some(rows) if in_cell || in_item => {
                for row in rows {
                    let mut runs: Vec<PasteRun> = Vec::new();
                    for cell in row {
                        let text: Vec<PasteRun> = cell
                            .iter()
                            .flat_map(|p| {
                                let mut r = p.runs.clone();
                                r.push(PasteRun {
                                    text: " ".into(),
                                    ..PasteRun::default()
                                });
                                r
                            })
                            .collect();
                        runs.extend(text);
                    }
                    while runs.last().is_some_and(|r| r.text == " ") {
                        runs.pop();
                    }
                    out.push(PasteBlock {
                        runs,
                        ..PasteBlock::default()
                    });
                }
            }
            _ => {
                let mut b = b.clone();
                if in_cell {
                    b.list = None;
                }
                out.push(b);
            }
        }
    }
    out
}

// ----------------------------------------------------------- pictures

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn b64_encode(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for ch in s.bytes().filter(|c| *c != b'=') {
        let v = B64.iter().position(|b| *b == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits & 0xff) as u8);
        }
    }
    Some(out)
}

/// What a text box is called in the plain-text flavour of the clipboard
/// (`%tekstboks{...}`): the start of its text, else the name of its frame,
/// on one line and without braces.
pub(crate) fn box_label(texts: &[String], f: &skriv_model::Frame) -> String {
    let raw = texts
        .iter()
        .map(|t| t.trim())
        .find(|t| !t.is_empty())
        .or_else(|| f.attrs.get("draw:name"))
        .unwrap_or("Tekstboks");
    let clean: String = raw
        .chars()
        .map(|c| match c {
            '{' => '(',
            '}' => ')',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(40)
        .collect();
    clean.trim().to_owned()
}

impl Editor {
    /// The bytes of the pictures in `runs`, for the clipboard.
    fn fill_pictures(&self, runs: &mut [PasteRun]) {
        for r in runs {
            let Some(pic) = &mut r.pic else { continue };
            if let Some(skriv_model::Inline::Frame(f)) = skriv_crdt::codec::parse_object(&pic.frame)
                && let Some(tb) = f.stripped_box()
            {
                pic.src = tb.meta.id.0.clone();
                pic.texts = self.box_lines(&pic.src);
                pic.label = box_label(&pic.texts, &f);
                continue;
            }
            if let Some(skriv_model::Inline::Frame(f)) = skriv_crdt::codec::parse_object(&pic.frame)
                && let Some(href) = crate::pictures::frame_href(&f)
                && let Some((bytes, mime)) = self.image(href)
            {
                pic.bytes = b64_encode(&bytes);
                pic.mime = mime;
            }
        }
    }

    /// The picture whose label is `label` (its caption, alternative text or
    /// name), as the clipboard would carry it: what a `%fig{label}` in pasted
    /// text stands for, if this document has it. The first in the text.
    pub fn picture_for_label(&self, label: &str) -> Option<PastePic> {
        for (flat, p) in self.input.paras().into_iter().enumerate() {
            for im in &p.images {
                // Pictures only (not text boxes, captions and shapes).
                if im.hidden || im.ord >= skriv_layout::from_model::CAPTION_ORD {
                    continue;
                }
                let ord = im.ord;
                let Some((pid, _)) = self.body_at(flat) else {
                    continue;
                };
                let Some((_, f)) = self.picture_object(&pid, ord) else {
                    continue;
                };
                if crate::pictures::picture_label(&f) != label {
                    continue;
                }
                let href = crate::pictures::frame_href(&f)?;
                let (bytes, mime) = self.image(href)?;
                return Some(PastePic {
                    frame: skriv_crdt::codec::object_json(&skriv_model::Inline::Frame(f)),
                    bytes: b64_encode(&bytes),
                    label: label.to_owned(),
                    mime,
                    ..PastePic::default()
                });
            }
        }
        None
    }

    /// Make the pictures of the pasted `blocks` ready to put in: the bytes
    /// go into the document (a picture it holds already is not stored
    /// twice), the frame names them, a picture the document already has an
    /// anchor for gets an id of its own (a copy is another picture; a cut
    /// that is pasted keeps its id: it moved), and where floats have no
    /// room (a table, a list item) the picture goes in the line. A picture
    /// whose bytes are missing or not a picture is left out; in a note
    /// there are none.
    fn adopt_pictures(&mut self, blocks: &mut [PasteBlock], in_note: bool, no_floats: bool) {
        let mut taken: std::collections::HashSet<String> = self
            .input
            .paras()
            .iter()
            .flat_map(|p| p.images.iter().map(|i| i.key.clone()))
            .collect();
        fn walk<'a>(bs: &'a mut [PasteBlock], out: &mut Vec<&'a mut PasteRun>) {
            for b in bs {
                out.extend(b.runs.iter_mut().filter(|r| r.pic.is_some()));
                if let Some(t) = &mut b.table {
                    for row in t {
                        for cell in row {
                            walk(cell, out);
                        }
                    }
                }
            }
        }
        let mut runs: Vec<&mut PasteRun> = Vec::new();
        walk(blocks, &mut runs);
        for r in runs {
            let Some(pic) = r.pic.take() else { continue };
            if in_note {
                continue;
            }
            if let Some(frame) = self.adopt_picture(&pic, no_floats, &mut taken) {
                r.pic = Some(PastePic {
                    frame,
                    label: pic.label,
                    texts: pic.texts,
                    src: pic.src,
                    ..PastePic::default()
                });
            }
        }
    }

    fn adopt_picture(
        &mut self,
        pic: &PastePic,
        no_floats: bool,
        taken: &mut std::collections::HashSet<String>,
    ) -> Option<String> {
        use skriv_model::{FrameChild, Inline};
        let Some(Inline::Frame(mut f)) = skriv_crdt::codec::parse_object(&pic.frame) else {
            return None;
        };
        if f.stripped_box().is_some() {
            return self.adopt_box(f, pic, no_floats, taken);
        }
        let old = crate::pictures::frame_href(&f)?.to_owned();
        // The bytes: the clipboard's, else the ones this document holds.
        let bytes = if pic.bytes.is_empty() {
            self.image(&old)?.0
        } else {
            b64_decode(&pic.bytes)?
        };
        if bytes.len() > crate::pictures::MAX_PICTURE_BYTES {
            return None;
        }
        let s = crate::pictures::sniff(&bytes)?;
        let name = self.add_picture(bytes, &s);
        for c in &mut f.children {
            if let FrameChild::Image(i) = c {
                i.attrs.set("xlink:href", name.clone());
            }
        }
        let key = crate::pictures::frame_key(&f)?;
        if !taken.insert(key) {
            f.attrs.set("skriv:id", NodeId::mint().0);
            taken.insert(crate::pictures::frame_key(&f)?);
        }
        if no_floats && crate::pictures::placement_of(&f) != Some(crate::Placement::Inline) {
            self.place_frame(&mut f, crate::Placement::Inline, (0.0, 0.0));
        }
        f.meta.dirty = true;
        Some(skriv_crdt::codec::object_json(&Inline::Frame(f)))
    }

    /// A text box on the clipboard: cut and pasted it keeps its IDs (it
    /// moved, and its paragraphs are still in the document); copied, or from
    /// another document, it is a box of its own, with paragraphs made from
    /// the original's (formatting kept when this document holds it) or from
    /// the text on the clipboard.
    fn adopt_box(
        &mut self,
        mut f: skriv_model::Frame,
        pic: &PastePic,
        no_floats: bool,
        taken: &mut std::collections::HashSet<String>,
    ) -> Option<String> {
        use skriv_model::{FrameChild, Inline};
        let old = f.stripped_box()?.meta.id.0.clone();
        let key = f.attrs.get("skriv:id").map(str::to_owned);
        let held = self.crdt.note_body(&old);
        let moved = key.as_ref().is_some_and(|k| !taken.contains(k)) && held.is_some();
        if moved {
            taken.extend(key);
        } else {
            let id = NodeId::mint().0;
            taken.insert(id.clone());
            f.attrs.set("skriv:id", id);
            let new = NodeId::mint();
            for c in &mut f.children {
                if let FrameChild::TextBox(tb) = c {
                    tb.meta.id = new.clone();
                }
            }
            let kids: Vec<LNode> = match held {
                Some(v) => v
                    .into_iter()
                    .filter_map(|k| match k {
                        LNode::Para(p) => Some(LNode::Para(Para {
                            id: NodeId::mint().0,
                            props: crate::places::copy_props(&p.props),
                            runs: p.runs,
                        })),
                        _ => None,
                    })
                    .collect(),
                None => pic
                    .texts
                    .iter()
                    .map(|t| {
                        LNode::Para(Para {
                            id: NodeId::mint().0,
                            props: Default::default(),
                            runs: if t.is_empty() {
                                Vec::new()
                            } else {
                                vec![Run {
                                    text: clean(t),
                                    marks: Default::default(),
                                }]
                            },
                        })
                    })
                    .collect(),
            };
            let kids = if kids.is_empty() {
                vec![LNode::Para(Para {
                    id: NodeId::mint().0,
                    props: Default::default(),
                    runs: Vec::new(),
                })]
            } else {
                kids
            };
            self.pending_boxes.push(LNode::Container {
                id: new.0,
                kind: skriv_crdt::codec::NOTE_KIND.into(),
                props: Default::default(),
                children: kids,
            });
        }
        if no_floats && crate::pictures::placement_of(&f) != Some(crate::Placement::Inline) {
            self.place_frame(&mut f, crate::Placement::Inline, (0.0, 0.0));
        }
        f.meta.dirty = true;
        Some(skriv_crdt::codec::object_json(&Inline::Frame(f)))
    }

    /// The text of each paragraph of the text box whose container is `id`
    /// (objects in it left out).
    pub(crate) fn box_lines(&self, id: &str) -> Vec<String> {
        self.crdt
            .note_body(id)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|k| match k {
                LNode::Para(p) => Some(
                    p.runs
                        .iter()
                        .filter(|r| !r.marks.contains_key("obj"))
                        .map(|r| r.text.as_str())
                        .collect::<String>(),
                ),
                _ => None,
            })
            .collect()
    }

    /// The text box whose label is `label` (what `%tekstboks{label}` says),
    /// as the clipboard would carry it: the first in the text.
    pub fn box_for_label(&self, label: &str) -> Option<PastePic> {
        for (flat, p) in self.input.paras().into_iter().enumerate() {
            for im in &p.images {
                if im.hidden || !crate::Editor::is_box_ord(im.ord) {
                    continue;
                }
                let (pid, _) = self.body_at(flat)?;
                let Some((_, f)) = self.picture_object(&pid, im.ord) else {
                    continue;
                };
                let id = f.stripped_box()?.meta.id.0.clone();
                let texts = self.box_lines(&id);
                if box_label(&texts, &f) != label {
                    continue;
                }
                return Some(PastePic {
                    frame: skriv_crdt::codec::object_json(&skriv_model::Inline::Frame(f)),
                    label: label.to_owned(),
                    texts,
                    src: id,
                    ..PastePic::default()
                });
            }
        }
        None
    }

    /// Put a picture's anchor character (with the frame `json`) into
    /// paragraph `pid` at CRDT position `at`.
    /// The object JSON of a pasted reference whose target this document
    /// holds; a reference to anything else is pasted as its text.
    fn live_xref(&self, r: &PasteRun) -> Option<String> {
        let j = r.xref.as_ref()?;
        let skriv_model::Inline::Field(f) = skriv_crdt::codec::parse_object(j)? else {
            return None;
        };
        let what = crate::captions::xwhat_of(&f)?;
        let name = f.attrs.get("text:ref-name")?;
        self.xref_exists(what, name).then(|| j.clone())
    }

    fn put_picture_anchor(&mut self, pid: &str, at: usize, json: &str) -> bool {
        if !self
            .crdt
            .insert_text(pid, at, &skriv_crdt::logical::OBJ.to_string())
        {
            return false;
        }
        if let Some(p) = self.crdt.para(pid) {
            let keys: std::collections::BTreeSet<String> = p
                .runs
                .iter()
                .flat_map(|r| r.marks.keys().cloned())
                .filter(|k| k != "obj")
                .collect();
            for k in keys {
                self.crdt.mark(pid, at, at + 1, &k, None);
            }
        }
        self.crdt.mark(pid, at, at + 1, "obj", Some(json));
        true
    }
}
