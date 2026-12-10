// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! skriv's layout: the contract every view relies on, the input built from
//! the model ([`from_model`]), and the paginator ([`engine`], ADR 0007).
//! Lifted from the Spike 2b prototypes (`prototypes/layout`), which stay as
//! they were for the record.
//!
//! The layout contract (from `docs/spikes/02-03-next-spikes-plan.md`):
//!
//! ```text
//! layout(model snapshot, edit hint) -> Pages
//! locate(Pages, NodeId, offset) -> (page, line, x)
//! hit(Pages, page, x, y) -> (NodeId, offset)
//! ```
//!
//! Both paginators take the same [`input::Doc`] (styles already resolved)
//! and produce [`Pages`]. Every line carries the x position of every caret
//! stop in it, so [`locate`] and [`hit`] are the same code for both.
//! Positions are points (1/72 inch); offsets are in characters (Unicode
//! scalar values) within a paragraph's text.

pub mod engine;
pub mod fonts;
#[cfg(feature = "model")]
pub mod from_model;
pub mod input;
#[cfg(any(test, feature = "test-support"))]
pub mod testdoc;
pub mod xref;

use std::hash::{Hash, Hasher};
use std::ops::Range;

use serde::{Deserialize, Serialize};

/// Which part of the document changed since the last layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditHint {
    /// Lay out everything.
    Full,
    /// Only the paragraph at this flat index (see [`input::Doc::paras`])
    /// changed.
    Para(usize),
    /// Blocks were replaced: in the previous layout's block list,
    /// `first..first + removed` became the `inserted` blocks now at
    /// `first..first + inserted` (Enter, a join). Paragraphs after them
    /// moved by `flat_delta` flat indices.
    Splice {
        first: usize,
        removed: usize,
        inserted: usize,
        flat_delta: isize,
    },
}

pub trait Engine {
    fn name(&self) -> &'static str;
    /// Lay out `doc`. With [`EditHint::Para`], the engine may reuse its
    /// previous work for everything else.
    fn layout(&mut self, doc: &input::Doc, hint: &EditHint) -> &Pages;
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pages {
    pub pages: Vec<Page>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<Line>,
    /// Pictures drawn on this page, in document order.
    #[serde(default)]
    pub images: Vec<PlacedImage>,
    /// Table cells (or the parts of them) on this page: what a view draws
    /// behind the text.
    #[serde(default)]
    pub cells: Vec<CellBox>,
    /// The page's header and footer, placed. Not part of the body: its
    /// lines have `para: usize::MAX` (and IDs starting `hf:`), so
    /// [`locate`], [`hit`] and editing, which look at `lines`, never see
    /// them.
    #[serde(default)]
    pub furniture: Furniture,
    /// The page's footnotes (or, on the pages after the body, its
    /// endnotes): the separator rule and the note paragraphs, placed.
    /// A note's text lines carry the flat index of the note's paragraph
    /// (numbered after the body's, ids start `fn:`), so [`locate`] and
    /// [`hit`] find them; the citation label's line has `para` [`FURNITURE`].
    /// `lines[i]` shows `texts[i]`.
    #[serde(default)]
    pub notes: Furniture,
    /// The header rows of a table that goes on over this page, repeated
    /// (`table:table-header-rows`): drawn like furniture (`para` is
    /// [`FURNITURE`], ids start `hf:t`), so the caret, `hit` and editing
    /// stay with the real header rows where the table starts.
    #[serde(default)]
    pub repeated: Furniture,
    /// The lines of the text boxes on this page, in page coordinates, for
    /// the caret: [`locate`] and [`hit_box`] find them (a box's text is
    /// drawn from the box's own `look.inner`). Their `para` is
    /// [`box_para`]. `lines[i]` shows `texts[i]`.
    #[serde(default)]
    pub boxes: Furniture,
}

/// What a page shows outside its body: the header and footer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Furniture {
    pub lines: Vec<Line>,
    /// For each line, the text of its paragraph as shown on this page
    /// (page numbers filled in): `range` and the runs index into it.
    pub texts: Vec<String>,
    /// Pictures in the header or footer (`para` is `usize::MAX`).
    pub images: Vec<PlacedImage>,
    /// Cells of tables in the header or footer.
    pub cells: Vec<CellBox>,
    /// Notes only: the short rule above the first footnote.
    #[serde(default)]
    pub rule: Option<Rule>,
}

/// A horizontal rule in page points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The `para` of a line or picture that belongs to a header or footer.
pub const FURNITURE: usize = usize::MAX;

/// The `para` of the lines of the `k`-th header or footer paragraph (the
/// order of [`input::Doc::hf_paras`]): counted down from just below
/// [`FURNITURE`], so it can't be a body or note paragraph's flat index
/// (which shifts as the body changes) and is still the same value on every
/// page the header is drawn on. [`hf_ord`] gives `k` back.
pub const fn hf_para(k: usize) -> usize {
    FURNITURE - 1 - k
}

/// The `k` of a header or footer line's `para` (see [`hf_para`]).
pub const fn hf_ord(para: usize) -> Option<usize> {
    if para != FURNITURE && para > usize::MAX / 2 {
        Some(FURNITURE - 1 - para)
    } else {
        None
    }
}

/// The `para` of the lines of the `k`-th text box paragraph (the order of
/// [`input::Doc::box_paras`]): counted down from half of `usize`'s range, so
/// it is neither a body, note or header paragraph's flat index (which shift as
/// the document changes) and a page's lines keep it while others change.
/// [`box_ord`] gives `k` back.
pub const fn box_para(k: usize) -> usize {
    usize::MAX / 2 - k
}

/// The `k` of a text box line's `para` (see [`box_para`]).
pub const fn box_ord(para: usize) -> Option<usize> {
    if para <= usize::MAX / 2 && para > usize::MAX / 4 {
        Some(usize::MAX / 2 - para)
    } else {
        None
    }
}

/// A picture placed on a page, in points from the page's top-left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlacedImage {
    /// The paragraph it is anchored in: its flat index and ID.
    pub para: usize,
    pub id: String,
    pub anchor: input::ImgAnchor,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The picture's part in the package (`Pictures/xyz.png`).
    pub href: String,
    /// Alternative text (empty if the file gives none).
    pub alt: String,
    /// Which of its paragraph's pictures it is (see `input::Img::ord`).
    #[serde(default)]
    pub ord: usize,
    /// Where it sits in the paragraph's text (characters): an `as-char`
    /// picture is the one character there.
    #[serde(default)]
    pub at: usize,
    /// How the layout resolved the picture's float rule (see
    /// `input::Float`), if it has one.
    #[serde(default)]
    pub float: Option<PlacedFloat>,
    /// The picture's anchor is a character of the text (shown as a chip).
    #[serde(default)]
    pub chip: bool,
    /// Drawn over the text.
    #[serde(default)]
    pub front: bool,
    /// Turned and trimmed: `x`, `y`, `w`, `h` are the bounding box of the
    /// turned picture; the picture itself is `look.pw` by `look.ph` at the
    /// box's centre (the whole box if it is not turned).
    #[serde(default)]
    pub look: input::Look,
}

/// Where a float came out: at its paragraph, or moved to the top or the
/// bottom of a later page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedFloat {
    pub rule: input::Float,
    pub edge: FloatEdge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FloatEdge {
    /// At its paragraph: it fitted.
    Here,
    /// Deferred to the top of a page.
    Top,
    /// Deferred to the bottom of a page.
    Bottom,
}

/// A table cell's box on a page, in page coordinates (points). A cell that
/// continues over a page break has one box per page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CellBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub top: Option<input::Border>,
    #[serde(default)]
    pub bottom: Option<input::Border>,
    #[serde(default)]
    pub left: Option<input::Border>,
    #[serde(default)]
    pub right: Option<input::Border>,
    /// `#rrggbb`.
    #[serde(default)]
    pub background: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// The paragraph this line belongs to: its flat index and ID.
    pub para: usize,
    pub id: String,
    /// Top of the line box and its height.
    pub y: f32,
    pub height: f32,
    pub baseline: f32,
    /// Character range of the paragraph's text shown on this line.
    pub range: Range<usize>,
    /// x of each caret stop: `carets[i]` is before character
    /// `range.start + i`; there are `range.len() + 1` of them.
    pub carets: Vec<f32>,
    pub runs: Vec<Run>,
    /// The line ends in an inserted hyphen.
    pub hyphen: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub x: f32,
    pub width: f32,
    pub range: Range<usize>,
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    /// `#rrggbb`, or none for the automatic colour.
    #[serde(default)]
    pub color: Option<String>,
    /// Struck through.
    #[serde(default)]
    pub strike: bool,
    /// Background (highlight) colour, `#rrggbb`; none is no background.
    #[serde(default)]
    pub background: Option<String>,
    /// Width added to each space in the run, in points: non-zero on
    /// justified lines. A view draws it as CSS `word-spacing`.
    #[serde(default)]
    pub word_spacing: f32,
    /// How far the run is raised from the baseline, in points (negative:
    /// lowered): superscript and subscript. `size` is already the smaller
    /// size they are drawn at.
    #[serde(default)]
    pub raise: f32,
    /// A tab with a leader: the character that fills its width (`.` for
    /// dots, `-` for dashes, `_` for a solid rule).
    #[serde(default)]
    pub leader: Option<char>,
}

/// Where a caret is: page, line on that page, and x.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    pub page: usize,
    /// Index in the page's `lines`, or in its `notes.lines` when `note`.
    pub line: usize,
    pub x: f32,
    /// The line is one of the page's note lines.
    pub note: bool,
    /// The line is one of the page's header or footer lines (`line`
    /// indexes `furniture.lines`).
    pub hf: bool,
    /// The line is one of a text box's lines on the page (`line` indexes
    /// `boxes.lines`).
    pub boxed: bool,
}

impl Pages {
    /// The line a [`Caret`] is on.
    pub fn line(&self, c: &Caret) -> &Line {
        let p = &self.pages[c.page];
        if c.hf {
            &p.furniture.lines[c.line]
        } else if c.boxed {
            &p.boxes.lines[c.line]
        } else if c.note {
            &p.notes.lines[c.line]
        } else {
            &p.lines[c.line]
        }
    }
}

/// Where a caret line is on its page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Body,
    Note,
    Hf,
    Box,
}

/// A page's lines that hold text a caret can be in: the body's, then the
/// notes' (not the citation labels, whose `para` is [`FURNITURE`]), and
/// where `hf` says so the header's and footer's (those with a paragraph of
/// their own).
fn caret_lines(p: &Page, hf: bool) -> impl Iterator<Item = (usize, Spot, &Line)> {
    p.lines
        .iter()
        .enumerate()
        .map(|(i, l)| (i, Spot::Body, l))
        .chain(
            p.notes
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.para != FURNITURE)
                .map(|(i, l)| (i, Spot::Note, l)),
        )
        .chain(
            p.boxes
                .lines
                .iter()
                .enumerate()
                .map(|(i, l)| (i, Spot::Box, l)),
        )
        .chain(
            p.furniture
                .lines
                .iter()
                .enumerate()
                .filter(move |(_, l)| hf && hf_ord(l.para).is_some())
                .map(|(i, l)| (i, Spot::Hf, l)),
        )
}

/// Caret position for character offset `offset` in paragraph `para`. At a
/// line break the caret belongs to the line the offset starts (the next
/// line), except at the end of the paragraph. A header or footer paragraph
/// is on every page that shows it: the first of them.
pub fn locate(pages: &Pages, para: usize, offset: usize) -> Option<Caret> {
    locate_near(pages, para, offset, None)
}

/// [`locate`], for a header or footer paragraph on page `page` if it is
/// drawn there.
pub fn locate_near(
    pages: &Pages,
    para: usize,
    offset: usize,
    page: Option<usize>,
) -> Option<Caret> {
    if hf_ord(para).is_some()
        && let Some(pg) = page
        && let Some(c) = locate_in(pages, para, offset, pg..pg + 1)
    {
        return Some(c);
    }
    locate_in(pages, para, offset, 0..pages.pages.len())
}

fn locate_in(
    pages: &Pages,
    para: usize,
    offset: usize,
    range: std::ops::Range<usize>,
) -> Option<Caret> {
    // Characters a kernel didn't draw (whitespace collapsed at a line
    // break) get the caret at the end of the line before them.
    let mut last = None;
    let mut before: Option<(usize, Caret)> = None;
    for pi in range {
        let Some(p) = pages.pages.get(pi) else { break };
        for (li, spot, l) in caret_lines(p, true) {
            if l.para != para {
                continue;
            }
            let at = |x: f32| Caret {
                page: pi,
                line: li,
                x,
                note: spot == Spot::Note,
                hf: spot == Spot::Hf,
                boxed: spot == Spot::Box,
            };
            if offset >= l.range.start && offset < l.range.end {
                return Some(at(l.carets[offset - l.range.start]));
            }
            if offset == l.range.end {
                last = Some(at(*l.carets.last()?));
            }
            if l.range.end < offset && before.is_none_or(|(end, _)| l.range.end >= end) {
                before = Some((l.range.end, at(*l.carets.last()?)));
            }
        }
    }
    last.or(before.map(|(_, c)| c))
}

/// The paragraph and character offset nearest to point (x, y) on `page`,
/// in the body and the notes.
pub fn hit(pages: &Pages, page: usize, x: f32, y: f32) -> Option<(usize, usize)> {
    hit_in(pages, page, x, y, false)
}

/// [`hit`], or with `hf` the nearest in the page's header and footer
/// instead (their paragraphs' `para` is [`hf_para`]).
pub fn hit_in(pages: &Pages, page: usize, x: f32, y: f32, hf: bool) -> Option<(usize, usize)> {
    let p = pages.pages.get(page)?;
    let lines = || {
        caret_lines(p, hf)
            .filter(move |(_, spot, _)| (*spot == Spot::Hf) == hf && *spot != Spot::Box)
            .map(|(_, _, l)| l)
    };
    // Nearest line vertically; among lines at that distance (table cells
    // side by side), the one nearest horizontally.
    let best = lines().map(|l| dist(l, y)).fold(f32::INFINITY, f32::min);
    let line = lines()
        .filter(|l| dist(l, y) <= best + 0.01)
        .min_by(|a, b| xdist(a, x).total_cmp(&xdist(b, x)))?;
    let i = line
        .carets
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
        .map(|(i, _)| i)?;
    Some((line.para, line.range.start + i))
}

/// The text box paragraph and offset nearest to (x, y) on `page`, if the
/// point is inside a text box whose text can be edited (`para` is
/// [`box_para`]); [`input::Doc::box_firsts`] numbers them.
pub fn hit_box(pages: &Pages, page: usize, x: f32, y: f32) -> Option<(usize, usize)> {
    let p = pages.pages.get(page)?;
    // The last box in drawing order that holds the point.
    let inside = p.images.iter().rev().find(|im| {
        im.look.boxed.as_ref().is_some_and(|b| b.live)
            && x >= im.x
            && x <= im.x + im.w
            && y >= im.y
            && y <= im.y + im.h
    })?;
    let mine = |l: &&Line| {
        l.carets.first().is_some_and(|c| *c >= inside.x - 0.5)
            && l.y >= inside.y - 0.5
            && l.y + l.height <= inside.y + inside.h + 0.5
    };
    let dist_to = |l: &Line| dist(l, y);
    let best = p
        .boxes
        .lines
        .iter()
        .filter(mine)
        .map(dist_to)
        .fold(f32::INFINITY, f32::min);
    let line = p
        .boxes
        .lines
        .iter()
        .filter(mine)
        .filter(|l| dist(l, y) <= best + 0.01)
        .min_by(|a, b| xdist(a, x).total_cmp(&xdist(b, x)))?;
    let i = line
        .carets
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
        .map(|(i, _)| i)?;
    Some((line.para, line.range.start + i))
}

fn xdist(l: &Line, x: f32) -> f32 {
    let (a, b) = (l.carets[0], *l.carets.last().unwrap_or(&l.carets[0]));
    if x < a {
        a - x
    } else if x > b {
        x - b
    } else {
        0.0
    }
}

fn dist(l: &Line, y: f32) -> f32 {
    if y < l.y {
        l.y - y
    } else if y > l.y + l.height {
        y - l.y - l.height
    } else {
        0.0
    }
}

/// A hash of the layout, with positions rounded to 1/64 pt: equal hashes
/// mean the same pages, lines, breaks and caret positions.
pub fn layout_hash(pages: &Pages) -> u64 {
    // FNV-1a: stable across platforms and Rust versions, unlike
    // `DefaultHasher`.
    struct Fnv(u64);
    impl Hasher for Fnv {
        fn finish(&self) -> u64 {
            self.0
        }
        fn write(&mut self, bytes: &[u8]) {
            for b in bytes {
                self.0 ^= u64::from(*b);
                self.0 = self.0.wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    let q = |v: f32| (v * 64.0).round() as i64;
    // Hash usize as u64: usize is 4 bytes on wasm32 and 8 natively.
    let u = |v: usize| v as u64;
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    u(pages.pages.len()).hash(&mut h);
    for p in &pages.pages {
        u(p.lines.len()).hash(&mut h);
        for l in &p.lines {
            (u(l.para), u(l.range.start), u(l.range.end), l.hyphen).hash(&mut h);
            (q(l.y), q(l.height), q(l.baseline)).hash(&mut h);
            for c in &l.carets {
                q(*c).hash(&mut h);
            }
        }
        (q(p.width), q(p.height)).hash(&mut h);
        hash_furniture(&p.furniture, &mut h);
        hash_furniture(&p.notes, &mut h);
        hash_furniture(&p.repeated, &mut h);
        hash_furniture(&p.boxes, &mut h);
        u(p.images.len()).hash(&mut h);
        for i in &p.images {
            (u(i.para), i.anchor as u8, &i.href).hash(&mut h);
            (q(i.x), q(i.y), q(i.w), q(i.h)).hash(&mut h);
        }
        if !p.cells.is_empty() {
            u(p.cells.len()).hash(&mut h);
            for c in &p.cells {
                (q(c.x), q(c.y), q(c.w), q(c.h)).hash(&mut h);
                for b in [&c.top, &c.bottom, &c.left, &c.right] {
                    match b {
                        Some(b) => (1u8, q(b.width), &b.color, &b.style).hash(&mut h),
                        None => 0u8.hash(&mut h),
                    }
                }
                c.background.hash(&mut h);
            }
        }
    }
    h.finish()
}

fn hash_furniture(f: &Furniture, h: &mut impl Hasher) {
    if f.lines.is_empty() && f.images.is_empty() && f.cells.is_empty() && f.rule.is_none() {
        return;
    }
    if let Some(r) = &f.rule {
        for v in [r.x, r.y, r.w, r.h] {
            ((v * 64.0).round() as i64).hash(h);
        }
    }
    let q = |v: f32| (v * 64.0).round() as i64;
    (
        f.lines.len() as u64,
        f.images.len() as u64,
        f.cells.len() as u64,
    )
        .hash(h);
    for l in &f.lines {
        (&l.id, l.range.start as u64, l.range.end as u64).hash(h);
        (q(l.y), q(l.height), q(l.baseline)).hash(h);
        for c in &l.carets {
            q(*c).hash(h);
        }
    }
    f.texts.hash(h);
    for i in &f.images {
        (&i.href, q(i.x), q(i.y), q(i.w), q(i.h)).hash(h);
    }
    for c in &f.cells {
        (q(c.x), q(c.y), q(c.w), q(c.h), &c.background).hash(h);
    }
}

/// Flat paragraph indices that live in tables.
pub fn table_paras(doc: &input::Doc) -> std::collections::HashSet<usize> {
    let mut out = std::collections::HashSet::new();
    let starts = doc.block_starts();
    for (b, blk) in doc.blocks.iter().enumerate() {
        if let input::Block::Table(t) = blk {
            let n: usize = t.rows.iter().flatten().map(|c| c.paras.len()).sum();
            out.extend(starts[b]..starts[b] + n);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(para: usize, y: f32, range: std::ops::Range<usize>, x0: f32) -> Line {
        let carets = (0..=range.len()).map(|i| x0 + 6.0 * i as f32).collect();
        Line {
            para,
            id: String::new(),
            y,
            height: 14.0,
            baseline: y + 11.0,
            range,
            carets,
            runs: Vec::new(),
            hyphen: false,
        }
    }

    #[test]
    fn locate_and_hit_round_trip_with_side_by_side_cells() {
        let pages = Pages {
            pages: vec![Page {
                cells: Vec::new(),
                width: 595.0,
                height: 842.0,
                lines: vec![
                    line(0, 50.0, 0..10, 60.0),
                    line(0, 64.0, 10..20, 60.0),
                    line(1, 50.0, 0..5, 300.0),
                ],
                images: Vec::new(),
                furniture: Furniture::default(),
                notes: Furniture::default(),
                repeated: Furniture::default(),
                boxes: Furniture::default(),
            }],
        };
        for (para, len) in [(0, 20), (1, 5)] {
            for k in 0..=len {
                let c = locate(&pages, para, k).unwrap();
                let l = &pages.pages[c.page].lines[c.line];
                assert_eq!(
                    hit(&pages, c.page, c.x, l.y + 7.0),
                    Some((para, k)),
                    "para {para} offset {k}"
                );
            }
        }
    }

    #[test]
    fn collapsed_whitespace_gets_the_caret_at_the_end_of_the_line_before() {
        let pages = Pages {
            pages: vec![Page {
                cells: Vec::new(),
                width: 595.0,
                height: 842.0,
                lines: vec![line(0, 50.0, 0..10, 60.0), line(0, 64.0, 12..20, 60.0)],
                images: Vec::new(),
                furniture: Furniture::default(),
                notes: Furniture::default(),
                repeated: Furniture::default(),
                boxes: Furniture::default(),
            }],
        };
        let c = locate(&pages, 0, 11).unwrap();
        assert_eq!((c.line, c.x), (0, 120.0));
    }

    #[test]
    fn hash_ignores_sub_pixel_noise_but_not_breaks() {
        let a = Pages {
            pages: vec![Page {
                cells: Vec::new(),
                width: 1.0,
                height: 1.0,
                lines: vec![line(0, 50.0, 0..10, 60.0)],
                images: Vec::new(),
                furniture: Furniture::default(),
                notes: Furniture::default(),
                repeated: Furniture::default(),
                boxes: Furniture::default(),
            }],
        };
        let mut b = a.clone();
        b.pages[0].lines[0].y += 0.001;
        assert_eq!(layout_hash(&a), layout_hash(&b));
        b.pages[0].lines[0].range.end = 9;
        assert_ne!(layout_hash(&a), layout_hash(&b));
    }
}
