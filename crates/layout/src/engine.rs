// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The paginator: our own layout engine (ADR 0007), from Spike 2b's
//! prototype (a) in `prototypes/layout/own`.
//!
//! - **Shaping**: Parley (HarfRust underneath), once per paragraph at
//!   unbounded width. We take its clusters: advance, text range, and the
//!   line-break opportunities from its Unicode analysis.
//! - **Line breaking**: our own. Knuth–Plass (total-fit) for justified
//!   paragraphs, greedy (first-fit, as LibreOffice does) for the rest, or
//!   greedy everywhere ([`Breaker::Greedy`]) for comparison.
//! - **Hyphenation**: TeX patterns through `hypher` (Danish: Frank Jensen's
//!   patterns, MIT OR LPPL-1.3+), as flagged penalties.
//! - **Pagination**: widows and orphans, keep-with-next, page breaks before;
//!   table rows split at line boundaries inside each cell (unless the row
//!   or table says not), with the header rows repeated; text goes around
//!   pictures (rectangular wrap), line by line with a width that depends on
//!   where the line falls.
//! - **Incremental**: paragraph layouts are cached by content and width.
//!   After an edit, pagination restarts at the edited block and stops as
//!   soon as a later block starts where it started before; everything after
//!   is reused.
//!
//! Known simplifications (from the spike): no reshaping at line ends (ligatures and
//! kerning across a hyphen or break use the unbroken shaping), no tab
//! stops, no bidi reordering beyond Parley's runs. Footnotes are placed at
//! the foot of their page, endnotes on pages after the body (`Page::notes`).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use crate::input::{
    Align, Block, Boxed, CapPic, Clip, Doc, Img, ImgAnchor, LineHeight, Look, PageSpec, Para,
    ParaStyle, Script, ShapeKind, TabStop, XPos, YPos,
};
use crate::{
    CellBox, EditHint, Engine, FloatEdge, Furniture, Line, Page, Pages, PlacedFloat, PlacedImage,
    Run,
};
use parley::{
    FontContext, FontFamily, FontFamilyName, FontStyle, FontWeight, Layout, LayoutContext,
    StyleProperty,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breaker {
    /// Knuth–Plass for justified paragraphs, greedy for ragged ones.
    Optimal,
    /// Greedy everywhere.
    Greedy,
}

/// Structural hashing helpers using `f32::to_bits()`, replacing `{:?}`
/// formatting so `core::fmt::Debug` impls aren't pinned in WASM and cache
/// lookups don't format floats. Destructuring ensures new fields are caught
/// at compile time.
fn hash_f32(v: f32, h: &mut impl Hasher) {
    v.to_bits().hash(h);
}

fn hash_script(s: Script, h: &mut impl Hasher) {
    match s {
        Script::Normal => 0u8.hash(h),
        Script::Shift { raise, scale } => {
            1u8.hash(h);
            hash_f32(raise, h);
            hash_f32(scale, h);
        }
    }
}

fn hash_para_style(s: &ParaStyle, h: &mut impl Hasher) {
    let ParaStyle {
        align,
        space_before,
        space_after,
        indent_left,
        indent_right,
        first_line,
        line_height,
        keep_with_next,
        page_break_before,
        tab_stops,
        tab_interval,
        widows,
        orphans,
        hyphenate,
        heading,
        label,
        font,
        size,
        lang,
    } = s;
    (*align as u8).hash(h);
    hash_f32(*space_before, h);
    hash_f32(*space_after, h);
    hash_f32(*indent_left, h);
    hash_f32(*indent_right, h);
    hash_f32(*first_line, h);
    match *line_height {
        LineHeight::Proportional(v) => {
            0u8.hash(h);
            hash_f32(v, h);
        }
        LineHeight::Exact(v) => {
            1u8.hash(h);
            hash_f32(v, h);
        }
        LineHeight::AtLeast(v) => {
            2u8.hash(h);
            hash_f32(v, h);
        }
    }
    (keep_with_next, page_break_before).hash(h);
    tab_stops.len().hash(h);
    for ts in tab_stops {
        let TabStop {
            pos,
            kind,
            decimal,
            leader,
        } = *ts;
        hash_f32(pos, h);
        (kind as u8, decimal, leader).hash(h);
    }
    hash_f32(*tab_interval, h);
    (widows, orphans, hyphenate, heading, label, font).hash(h);
    hash_f32(*size, h);
    (*lang as u8).hash(h);
}

fn hash_xpos(x: XPos, h: &mut impl Hasher) {
    match x {
        XPos::From(v) => {
            0u8.hash(h);
            hash_f32(v, h);
        }
        XPos::Center => 1u8.hash(h),
        XPos::End => 2u8.hash(h),
    }
}

fn hash_ypos(y: YPos, h: &mut impl Hasher) {
    match y {
        YPos::From(v) => {
            0u8.hash(h);
            hash_f32(v, h);
        }
        YPos::Middle => 1u8.hash(h),
        YPos::End => 2u8.hash(h),
    }
}

fn hash_clip(c: Option<Clip>, h: &mut impl Hasher) {
    match c {
        None => 0u8.hash(h),
        Some(Clip::Frac(a)) => {
            1u8.hash(h);
            for v in a {
                hash_f32(v, h);
            }
        }
        Some(Clip::Len(a)) => {
            2u8.hash(h);
            for v in a {
                hash_f32(v, h);
            }
        }
    }
}

fn hash_img(img: &Img, h: &mut impl Hasher) {
    let Img {
        anchor,
        at,
        w,
        h: ih,
        x,
        x_page,
        y,
        y_page,
        reserve,
        wrap,
        margin,
        page,
        href,
        alt,
        ord,
        float,
        chip,
        front,
        key,
        hidden,
        look,
    } = img;
    (*anchor as u8, at).hash(h);
    hash_f32(*w, h);
    hash_f32(*ih, h);
    hash_xpos(*x, h);
    x_page.hash(h);
    hash_ypos(*y, h);
    (y_page, reserve, *wrap as u8).hash(h);
    for m in *margin {
        hash_f32(m, h);
    }
    (
        page,
        href,
        alt,
        ord,
        float.map(|f| f as u8),
        chip,
        front,
        key,
        hidden,
    )
        .hash(h);
    let Look {
        rot,
        pw,
        ph,
        clip,
        boxed,
        style,
        inner,
    } = look;
    hash_f32(*rot, h);
    hash_f32(*pw, h);
    hash_f32(*ph, h);
    hash_clip(*clip, h);
    style.hash(h);
    match boxed {
        None => 0u8.hash(h),
        Some(b) => {
            1u8.hash(h);
            let Boxed {
                kind,
                fill,
                stroke,
                stroke_w,
                pad,
                paras,
                live,
                pic,
            } = b.as_ref();
            match *kind {
                ShapeKind::Rect => 0u8.hash(h),
                ShapeKind::RoundRect => 1u8.hash(h),
                ShapeKind::Ellipse => 2u8.hash(h),
                ShapeKind::Line(up) => {
                    3u8.hash(h);
                    up.hash(h);
                }
                ShapeKind::Placeholder => 4u8.hash(h),
            }
            (fill, stroke).hash(h);
            hash_f32(*stroke_w, h);
            for v in *pad {
                hash_f32(v, h);
            }
            paras.len().hash(h);
            for p in paras {
                hash_para_content(p, h);
            }
            live.hash(h);
            match *pic {
                None => 0u8.hash(h),
                Some(CapPic { h: ph, above }) => {
                    1u8.hash(h);
                    hash_f32(ph, h);
                    above.hash(h);
                }
            }
        }
    }
    inner.is_some().hash(h);
}

fn hash_para_content(p: &Para, h: &mut impl Hasher) {
    p.text.hash(h);
    p.spans.len().hash(h);
    for s in &p.spans {
        (
            s.range.start,
            s.range.end,
            &s.font,
            s.size.to_bits(),
            s.bold,
            s.italic,
            s.underline,
            &s.color,
            s.strike,
            &s.background,
        )
            .hash(h);
        hash_script(s.script, h);
    }
    p.tabs.hash(h);
    hash_para_style(&p.style, h);
    p.hidden.hash(h);
    p.images.len().hash(h);
    for img in &p.images {
        hash_img(img, h);
    }
}

/// The cache holds at least this many paragraph layouts before a sweep
/// is considered, so small documents never sweep, and after a sweep it
/// may grow to twice what survived (a sweep costs a full layout, so it
/// has to be rare compared with the edits that fill the cache).
const CACHE_FLOOR: usize = 2048;
/// A sweep keeps the layouts used in this many of the latest layouts.
const CACHE_KEEP: u64 = 8;

pub struct Paginator {
    fcx: FontContext,
    lcx: LayoutContext<()>,
    pub breaker: Breaker,
    pub hyphenate: bool,
    /// Let Knuth–Plass shrink spaces (TeX does, to two thirds). LibreOffice
    /// never shrinks, so off is the LibreOffice-compatible setting.
    pub shrink: bool,
    /// Paragraph layouts by key, each with the generation (the count of
    /// `layout` calls) that last used it.
    cache: HashMap<u64, (Arc<ParaBox>, u64)>,
    /// The number of `layout` calls so far.
    generation: u64,
    /// The cache size past which the next layout is a full one that then
    /// sweeps out the entries it did not use (see [`Paginator::sweep`]).
    cache_limit: usize,
    /// The smallest `cache_limit` (see [`CACHE_FLOOR`]).
    pub cache_floor: usize,
    /// Ascent, descent and line gap of each (font, size), for the strut.
    struts: HashMap<String, HashMap<u32, (f32, f32, f32)>>,
    /// Per flat paragraph index: the key of its current layout.
    keys: Vec<u64>,
    /// Per block: where it started, and the lines it placed.
    starts: Vec<Flow>,
    placed: Vec<Vec<(usize, Line)>>,
    /// Per block: the pictures it placed, with their page.
    placed_img: Vec<Vec<(usize, PlacedImage)>>,
    /// Per block: the table cell boxes it placed.
    placed_cells: Vec<Vec<(usize, CellBox)>>,
    /// Per block: the header rows of a table it repeats, with their page.
    placed_rep: Vec<Vec<(usize, Furniture)>>,
    /// Per page: the page style it is in, and whether it is the first page
    /// in it (where a first-page header applies).
    page_info: Vec<(usize, bool)>,
    pages: Pages,
    pub stats: Stats,
    /// Pages the last `layout` call rebuilt (the view repaints only these).
    pub rebuilt: Range<usize>,
    /// The flat index of each note's first paragraph, by citing paragraph
    /// and note index (note paragraphs are numbered after the body's).
    note_flats: HashMap<(usize, usize), usize>,
    /// The pages (lowest, highest) the pictures of blocks re-placed or
    /// removed by this layout were on, before or after. A picture can be
    /// fixed to a page other than its paragraph's, so the pages to rebuild
    /// must reach it (to draw it, or to stop drawing it).
    img_pages: Option<(usize, usize)>,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub paras_laid_out: usize,
    pub blocks_paginated: usize,
    pub pages_rebuilt: usize,
}

/// A paragraph in a table row: its x and its y within the row, its
/// layout, its flat offset within the table, and the cell (index in the
/// row) it is in.
struct RowPara {
    x: f32,
    y: f32,
    bx: Arc<ParaBox>,
    flat: usize,
    cell: usize,
}

/// A table row: its height and its paragraphs (cell by cell), the
/// padding of each cell (top, bottom), and whether it may not be split.
struct RowBox {
    h: f32,
    paras: Vec<RowPara>,
    pads: Vec<(f32, f32)>,
    keep: bool,
}

/// A table laid out: rows, the cells' geometry, and which rows hold
/// together (rows joined by a row span are never split over pages).
struct TableBox {
    rows: Vec<RowBox>,
    cells: Vec<CellGeo>,
    /// Row ranges, in order, covering all rows.
    groups: Vec<Range<usize>>,
}

/// Where a cell is in its table: its first row, the rows it spans, x and
/// width within the table, and what to draw.
struct CellGeo {
    row: usize,
    span: usize,
    x: f32,
    w: f32,
    borders: [Option<crate::input::Border>; 4],
    background: Option<String>,
}

/// The pagination state at the start of a block.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Flow {
    page: usize,
    y: f32,
    /// Pictures on this page that text is set beside, still ahead of `y`.
    obs: [Option<Obstacle>; MAX_OBS],
    /// Height of the footnote area already used on this page.
    notes: f32,
    /// The page style the page is in (an index into `Doc::formats`), and
    /// whether it is the first page in it.
    master: usize,
    first: bool,
    /// The page is the first of the document or began with a manual break
    /// or a new page style: LibreOffice keeps the first paragraph's space
    /// before at its top (it drops it at the top of a page reached by the
    /// text running over).
    keep: bool,
    /// Floats that did not fit where their paragraph is, waiting for the
    /// next page, in document order (see [`Deferred`]).
    defer: [Option<Deferred>; MAX_DEFER],
    /// Space at the foot of this page taken by floats put there.
    bottom: f32,
}

/// A float waiting for a page: picture `k` of block `b`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Deferred {
    b: usize,
    k: usize,
    rule: crate::input::Float,
}

/// How many floats can wait for a page at once (more are put where they are).
const MAX_DEFER: usize = 6;

/// The share of a page's body that floats put at its top and foot may take
/// (the rest of them wait for the next page).
const FLOAT_SHARE: f32 = 0.7;

/// How many wrapped pictures one page keeps track of at a time.
const MAX_OBS: usize = 3;

/// A picture the text goes around (`style:wrap` left, right, parallel,
/// dynamic or biggest): its frame with margins, from the body's left edge
/// and top.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Obstacle {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    wrap: crate::input::Wrap,
}

/// A line needs at least this much room beside a picture, else the text
/// skips below it (LibreOffice's minimum is about the same).
const MIN_BESIDE: f32 = 28.35;

/// A page's geometry cache while paginating: (page, master, first) and the
/// page's spec with the space its header and footer take.
type SpecMemo = Option<((usize, usize, bool), PageSpec)>;

/// One paragraph broken into lines, positions relative to its own top-left
/// (x relative to the body's left edge).
#[derive(Clone, Debug)]
pub struct ParaBox {
    pub lines: Vec<PLine>,
    pub space_before: f32,
    pub space_after: f32,
    pub keep_with_next: bool,
    pub page_break_before: bool,
    pub widows: usize,
    pub orphans: usize,
    /// The width it was laid out at.
    pub width: f32,
    /// Space above the first line for pictures the text starts below, and
    /// the pictures anchored to the paragraph (not in a line): each with
    /// its top within that space.
    pub lead: f32,
    pub anchored: Vec<(Img, f32)>,
}

/// A picture in a line (an `as-char` one), x from the body's left edge.
#[derive(Clone, Debug)]
pub struct LineImg {
    pub x: f32,
    pub w: f32,
    pub h: f32,
    pub href: String,
    pub alt: String,
    pub ord: usize,
    pub at: usize,
    pub look: crate::input::Look,
}

#[derive(Clone, Debug)]
pub struct PLine {
    pub range: Range<usize>,
    /// Space above the line: a line that could not sit beside a wrapped
    /// picture waits below it.
    pub pre: f32,
    pub height: f32,
    pub baseline: f32,
    pub carets: Vec<f32>,
    pub runs: Vec<Run>,
    pub hyphen: bool,
    /// Width used and width available, for typography statistics.
    pub natural: f32,
    pub avail: f32,
    pub spaces: usize,
    pub justified: bool,
    pub images: Vec<LineImg>,
}

/// One shaped cluster.
#[derive(Clone, Debug)]
struct Cl {
    chars: Range<usize>,
    advance: f32,
    space: bool,
    /// A line may break before this cluster.
    break_before: bool,
    hard_break: bool,
    ascent: f32,
    descent: f32,
    leading: f32,
    span: usize,
    letter: bool,
    /// An `as-char` picture, not text: it is drawn as an image, not a run.
    object: bool,
    /// A tab: as wide as the next tab stop makes it (see `fit_tabs`).
    tab: bool,
    /// The leader of the stop a tab goes to.
    leader: Option<char>,
}

struct SharedBytes(Arc<[u8]>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

fn font_blob(data: impl Into<Arc<[u8]>>) -> parley::fontique::Blob<u8> {
    parley::fontique::Blob::new(Arc::new(SharedBytes(data.into())))
}

impl Paginator {
    /// A paginator that lays out with exactly these font files (TrueType or
    /// OpenType bytes; see [`crate::fonts`]). System fonts are never used,
    /// so every platform lays out alike.
    pub fn new<I>(fonts: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Arc<[u8]>>,
    {
        let mut fcx = FontContext {
            collection: parley::fontique::Collection::new(parley::fontique::CollectionOptions {
                shared: false,
                system_fonts: false,
            }),
            source_cache: Default::default(),
        };
        for f in fonts {
            fcx.collection.register_fonts(font_blob(f), None);
        }
        Paginator {
            fcx,
            lcx: LayoutContext::new(),
            breaker: Breaker::Optimal,
            hyphenate: true,
            shrink: false,
            cache: HashMap::new(),
            generation: 0,
            cache_limit: 0,
            cache_floor: CACHE_FLOOR,
            struts: HashMap::new(),
            keys: Vec::new(),
            starts: Vec::new(),
            placed: Vec::new(),
            placed_img: Vec::new(),
            placed_cells: Vec::new(),
            placed_rep: Vec::new(),
            page_info: Vec::new(),
            pages: Pages::default(),
            stats: Stats::default(),
            rebuilt: 0..0,
            note_flats: HashMap::new(),
            img_pages: None,
        }
    }

    /// Register one more font file after construction. Layouts already
    /// cached stay valid unless they asked for this face (see
    /// [`Paginator::forget_layouts`]).
    pub fn add_font(&mut self, data: impl Into<Arc<[u8]>>) {
        self.fcx.collection.register_fonts(font_blob(data), None);
    }

    /// Drop every cached paragraph layout, so the next layout shapes them
    /// again (after a face they needed arrived).
    pub fn forget_layouts(&mut self) {
        self.cache.clear();
        self.struts.clear();
    }

    pub fn pages(&self) -> &Pages {
        &self.pages
    }

    fn key(&self, p: &Para, width: f32) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        hash_para_content(p, &mut h);
        width.to_bits().hash(&mut h);
        (self.breaker == Breaker::Greedy, self.hyphenate, self.shrink).hash(&mut h);
        h.finish()
    }

    /// Lay out one paragraph at `width` (cached).
    pub fn para_box(&mut self, p: &Para, width: f32) -> Arc<ParaBox> {
        let k = self.key(p, width);
        if let Some((b, used)) = self.cache.get_mut(&k) {
            *used = self.generation;
            return b.clone();
        }
        self.stats.paras_laid_out += 1;
        let b = Arc::new(self.break_para(p, width, None));
        self.cache.insert(k, (b.clone(), self.generation));
        b
    }

    /// How many paragraph layouts are cached (for tests and diagnostics).
    pub fn cached_layouts(&self) -> usize {
        self.cache.len()
    }

    /// Drop the cached layouts the layout just done did not use. The key
    /// of a paragraph hashes its text, so every edit adds an entry and
    /// leaves the previous one behind; without this the cache grows with
    /// every keystroke. Only called after a full layout, which uses every
    /// layout the document still needs, and it keeps the last few
    /// generations as well so that undo still finds what it undoes to.
    fn sweep(&mut self) {
        let oldest = self.generation.saturating_sub(CACHE_KEEP);
        self.cache.retain(|_, (_, used)| *used >= oldest);
        self.cache_limit = (self.cache.len() * 2).max(self.cache_floor);
    }

    /// Lay out one paragraph at `width` with text going around the
    /// pictures `obs` (its first line's top is `top` from the body's top).
    /// Not cached: the lines depend on where the paragraph sits.
    fn para_box_wrapped(
        &mut self,
        p: &Para,
        width: f32,
        top: f32,
        obs: &[Obstacle],
    ) -> Arc<ParaBox> {
        self.stats.paras_laid_out += 1;
        Arc::new(self.break_para(p, width, Some((top, obs))))
    }

    fn shape(&mut self, p: &Para) -> Vec<Cl> {
        let text: &str = if p.text.is_empty() { " " } else { &p.text };
        let byte_of: Vec<usize> = text
            .char_indices()
            .map(|(b, _)| b)
            .chain([text.len()])
            .collect();
        let char_of = |b: usize| byte_of.partition_point(|&x| x < b);
        let mut builder = self.lcx.ranged_builder(&mut self.fcx, text, 1.0, false);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Single(
            FontFamilyName::Named(p.style.font.as_str().into()),
        )));
        builder.push_default(StyleProperty::FontSize(p.style.size));
        let spans: &[crate::input::Span] = if p.text.is_empty() { &[] } else { &p.spans };
        for s in spans {
            let r = byte_of[s.range.start.min(byte_of.len() - 1)]
                ..byte_of[s.range.end.min(byte_of.len() - 1)];
            builder.push(
                StyleProperty::FontFamily(FontFamily::Single(FontFamilyName::Named(
                    s.font.as_str().into(),
                ))),
                r.clone(),
            );
            builder.push(StyleProperty::FontSize(s.script.size(s.size)), r.clone());
            builder.push(
                StyleProperty::FontWeight(if s.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                }),
                r.clone(),
            );
            builder.push(
                StyleProperty::FontStyle(if s.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                }),
                r,
            );
        }
        let mut layout: Layout<()> = builder.build(text);
        layout.break_all_lines(None);
        // The span of each character: the first one whose range holds it
        // (or the first span). Spans are normally in order and apart, and
        // then one pass over them is all it takes; ones that overlap or
        // are out of order (a stale range) are looked up the slow way.
        let n_chars = byte_of.len() - 1;
        let in_order = spans.windows(2).all(|w| w[0].range.end <= w[1].range.start)
            && spans.iter().all(|s| s.range.start <= s.range.end);
        let span_at: Vec<u32> = if in_order {
            let mut v = vec![0u32; n_chars];
            for (i, s) in spans.iter().enumerate() {
                let (a, b) = (s.range.start.min(n_chars), s.range.end.min(n_chars));
                v[a..b].fill(i as u32);
            }
            v
        } else {
            Vec::new()
        };
        let span_of = |c: usize| {
            if in_order {
                span_at.get(c).map_or(0, |&i| i as usize)
            } else {
                spans.iter().position(|s| s.range.contains(&c)).unwrap_or(0)
            }
        };
        let mut out = Vec::new();
        for line in layout.lines() {
            for run in line.runs() {
                let m = run.font_metrics();
                for cl in run.clusters() {
                    let r = cl.text_range();
                    let chars = char_of(r.start)..char_of(r.end);
                    let first = text[r.clone()].chars().next().unwrap_or(' ');
                    let tab = p.tabs.binary_search(&chars.start).is_ok() && !p.text.is_empty();
                    // A raised span lifts its top, a lowered one its bottom.
                    let raise = spans
                        .get(span_of(chars.start))
                        .map_or(0.0, |s| s.script.raise(s.size));
                    out.push(Cl {
                        span: span_of(chars.start),
                        chars,
                        advance: cl.advance(),
                        space: cl.is_space_or_nbsp() && first != '\u{a0}' && !tab,
                        break_before: cl.is_soft_line_break(),
                        hard_break: cl.is_hard_line_break(),
                        ascent: m.ascent + raise.max(0.0),
                        descent: m.descent + (-raise).max(0.0),
                        leading: m.leading,
                        letter: first.is_alphabetic(),
                        object: false,
                        tab,
                        leader: None,
                    });
                }
            }
        }
        out.sort_by_key(|c| c.chars.start);
        // Parley's clusters don't expose UAX #14 break opportunities, but
        // its analysis pass does, per character.
        let mut analysis = parley_engine::Analysis::default();
        parley_engine::Analyzer::default().analyze(
            text,
            &parley_engine::AnalysisOptions::default(),
            &mut analysis,
            &parley_engine::AnalysisDataSources::default(),
        );
        let info = analysis.char_info();
        for c in &mut out {
            c.break_before = info
                .get(c.chars.start)
                .is_some_and(|i| i.is_soft_wrap_opportunity());
        }
        // An `as-char` picture is one unbreakable cluster as wide as the
        // picture, standing on the baseline.
        for im in p.images.iter().filter(|i| i.anchor == ImgAnchor::AsChar) {
            let Some(k) = out.iter().position(|c| c.chars.start == im.at) else {
                continue;
            };
            let c = &mut out[k];
            c.advance = im.w;
            c.ascent = im.h;
            c.descent = 0.0;
            c.leading = 0.0;
            c.space = false;
            c.letter = false;
            c.break_before = false;
            c.object = true;
            if let Some(n) = out.get_mut(k + 1) {
                n.break_before = false;
            }
        }
        // The anchor of a float is one character without width.
        for im in p.images.iter().filter(|i| i.chip) {
            let Some(c) = out.iter_mut().find(|c| c.chars.start == im.at) else {
                continue;
            };
            c.advance = 0.0;
            c.ascent = 0.0;
            c.descent = 0.0;
            c.leading = 0.0;
            c.space = false;
            c.letter = false;
            c.break_before = false;
            c.object = true;
        }
        out
    }

    /// Every line is at least as tall as the paragraph's own font makes it,
    /// as in LibreOffice (a line holding only a small footnote citation is
    /// still a full line).
    fn strut(&mut self, font: &str, size: f32) -> (f32, f32, f32) {
        if let Some(v) = self.struts.get(font).and_then(|m| m.get(&size.to_bits())) {
            return *v;
        }
        let mut builder = self.lcx.ranged_builder(&mut self.fcx, " ", 1.0, false);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Single(
            FontFamilyName::Named(font.to_owned().into()),
        )));
        builder.push_default(StyleProperty::FontSize(size));
        let mut layout: Layout<()> = builder.build(" ");
        layout.break_all_lines(None);
        let mut v = (0.0, 0.0, 0.0);
        if let Some(line) = layout.lines().next()
            && let Some(run) = line.runs().next()
        {
            let m = run.font_metrics();
            v = (m.ascent, m.descent, m.leading);
        }
        self.struts
            .entry(font.to_owned())
            .or_default()
            .insert(size.to_bits(), v);
        v
    }

    fn hyphen_width(&mut self, p: &Para, span: usize) -> f32 {
        // Liberation's hyphen is 0.333 em in Serif and Sans, regular and bold.
        let size = p.spans.get(span).map_or(p.style.size, |s| s.size);
        size * 0.333
    }

    /// The height of a line holding `seg`: (ascent, descent, leading,
    /// natural height, height).
    fn line_metrics(
        &mut self,
        st: &crate::input::ParaStyle,
        seg: &[Cl],
    ) -> (f32, f32, f32, f32, f32) {
        let strut = self.strut(&st.font, st.size);
        let (asc, desc, lead) = seg.iter().fold(strut, |a, c| {
            (a.0.max(c.ascent), a.1.max(c.descent), a.2.max(c.leading))
        });
        let natural_h = asc + desc + lead;
        // Proportional spacing above 100 % scales the text, not a
        // picture standing in the line (as in LibreOffice).
        let text_h = if seg.iter().any(|c| c.object) {
            let (a, d, l) = seg.iter().filter(|c| !c.object).fold(strut, |a, c| {
                (a.0.max(c.ascent), a.1.max(c.descent), a.2.max(c.leading))
            });
            a + d + l
        } else {
            natural_h
        };
        let height = match st.line_height {
            LineHeight::Proportional(f) if f > 1.0 => (text_h * f).max(natural_h),
            LineHeight::Proportional(f) => natural_h * f,
            LineHeight::Exact(v) => v,
            LineHeight::AtLeast(v) => natural_h.max(v),
        };
        (asc, desc, lead, natural_h, height)
    }

    /// First-fit line breaks with the width of each line decided by the
    /// pictures the text goes around: a line's width and left edge depend
    /// on where it falls. `top` is the first line's top; `geo` gets each
    /// line's place.
    #[allow(clippy::too_many_arguments)]
    fn wrapped_breaks(
        &mut self,
        p: &Para,
        cls: &[Cl],
        items: &[Item],
        width: f32,
        top: f32,
        obs: &[Obstacle],
        geo: &mut Vec<LineGeo>,
    ) -> Vec<(usize, bool, bool)> {
        let st = &p.style;
        let strut = self.strut(&st.font, st.size);
        let band = strut.0 + strut.1 + strut.2;
        let mut bottom = top;
        let mut prev: Option<(usize, f32)> = None;
        let mut width_of = |li: usize, start: usize| -> f32 {
            if let Some((ps, line_top)) = prev {
                bottom = line_top + self.line_metrics(st, &cls[ps..start]).4;
            }
            let l0 = st.indent_left + if li == 0 { st.first_line } else { 0.0 };
            let r0 = width - st.indent_right;
            let mut y = bottom;
            let (mut l, mut r) = (l0, r0);
            for _ in 0..16 {
                match beside(obs, y, y + band, l0, r0) {
                    Ok((a, b)) => {
                        (l, r) = (a, b);
                        break;
                    }
                    Err(below) => y = below.max(y + 0.01),
                }
            }
            geo.push(LineGeo {
                l,
                avail: r - l,
                pre: y - bottom,
            });
            prev = Some((start, y));
            r - l
        };
        greedy_by(cls, items, &mut width_of)
    }

    fn break_para(&mut self, p: &Para, width: f32, wrap: Option<(f32, &[Obstacle])>) -> ParaBox {
        if p.hidden {
            // Not laid out: no lines, no room, no breaks.
            return ParaBox {
                lines: Vec::new(),
                space_before: 0.0,
                space_after: 0.0,
                keep_with_next: false,
                page_break_before: false,
                widows: 2,
                orphans: 2,
                width,
                lead: 0.0,
                anchored: Vec::new(),
            };
        }
        let st = &p.style;
        let mut cls = self.shape(p);
        let first_width = width - st.indent_left - st.indent_right - st.first_line;
        let rest_width = width - st.indent_left - st.indent_right;
        let justify = st.align == Align::Justify;
        // Break candidates: (cluster index where the next line starts,
        // width if breaking here adds, penalty, flagged, is glue).
        let items = self.items(p, &cls);
        // Pictures anchored to the paragraph: those the text goes below
        // stack at its top, one under the other.
        let mut lead = 0.0f32;
        let mut anchored = Vec::new();
        for im in p
            .images
            .iter()
            .filter(|i| i.anchor != ImgAnchor::AsChar && i.float.is_none())
        {
            let dy = match im.y {
                YPos::From(v) if im.anchor == ImgAnchor::Para => v,
                _ => 0.0,
            };
            let top_bottom_obs = im.chip
                && im.wrap == crate::input::Wrap::None
                && im.reserve
                && matches!(im.y, YPos::From(v) if v > 0.0);
            let beside = wrap.is_some() && (im.wrap.beside() || top_bottom_obs);
            if im.anchor == ImgAnchor::Para && im.reserve && !beside {
                anchored.push((im.clone(), lead + dy + im.margin[0]));
                lead += dy.max(0.0) + im.margin[0] + im.h + im.margin[2];
            } else {
                let mt = if beside && im.anchor == ImgAnchor::Para {
                    im.margin[0]
                } else {
                    0.0
                };
                anchored.push((im.clone(), dy + mt));
            }
        }
        let mut geo: Vec<LineGeo> = Vec::new();
        let tabbed = cls.iter().any(|c| c.tab);
        let break_lines = |this: &mut Self, cls: &[Cl], geo: &mut Vec<LineGeo>| {
            geo.clear();
            if let Some((top, obs)) = wrap {
                this.wrapped_breaks(p, cls, &items, width, top + lead, obs, geo)
            } else if justify && this.breaker == Breaker::Optimal && !tabbed {
                knuth_plass(cls, &items, first_width, rest_width, this.shrink)
                    .unwrap_or_else(|| greedy(cls, &items, first_width, rest_width))
            } else {
                greedy(cls, &items, first_width, rest_width)
            }
        };
        let mut breaks = break_lines(self, &cls, &mut geo);
        // A tab is as wide as the next stop makes it, which depends on where
        // it falls in its line, which depends on the tabs before it: settle
        // the widths for the lines found, break again, until they agree.
        if tabbed {
            let chars: Vec<char> = p.text.chars().collect();
            for round in 0..5 {
                let origins: Vec<f32> = (0..breaks.len())
                    .map(|li| match geo.get(li) {
                        Some(g) => g.l - st.indent_left,
                        None if li == 0 => st.first_line,
                        None => 0.0,
                    })
                    .collect();
                if !fit_tabs(&mut cls, &chars, &breaks, &origins, st) || round == 4 {
                    break;
                }
                breaks = break_lines(self, &cls, &mut geo);
            }
        }
        let text_len = p.char_len();
        let mut lines = Vec::new();
        let mut start = 0usize;
        for (li, &(end, hyphen, hard)) in breaks.iter().enumerate() {
            let last = li + 1 == breaks.len();
            let g = geo.get(li);
            let avail = g.map_or(if li == 0 { first_width } else { rest_width }, |g| g.avail);
            let base_x = g.map_or(
                st.indent_left + if li == 0 { st.first_line } else { 0.0 },
                |g| g.l,
            );
            let pre = g.map_or(0.0, |g| g.pre);
            let seg = &cls[start..end];
            // Trailing spaces hang.
            let mut vis = seg.len();
            while vis > 0 && (seg[vis - 1].space || seg[vis - 1].hard_break) {
                vis -= 1;
            }
            let hyph_w = if hyphen && vis > 0 {
                self.hyphen_width(p, seg[vis - 1].span)
            } else {
                0.0
            };
            let natural: f32 = seg[..vis].iter().map(|c| c.advance).sum::<f32>() + hyph_w;
            let spaces = seg[..vis].iter().filter(|c| c.space).count();
            let do_justify = justify && !last && !hard && spaces > 0;
            let extra = if do_justify {
                (avail - natural) / spaces as f32
            } else {
                0.0
            };
            let x0 = base_x
                + match st.align {
                    Align::Center => ((avail - natural) / 2.0).max(0.0),
                    Align::End => (avail - natural).max(0.0),
                    _ => 0.0,
                };
            let chars_start = seg.first().map_or(text_len.min(start), |c| c.chars.start);
            let chars_end = if last {
                text_len
            } else {
                cls.get(end).map_or(text_len, |c| c.chars.start)
            };
            let mut carets = Vec::with_capacity(chars_end - chars_start + 1);
            let mut runs: Vec<Run> = Vec::new();
            let mut images: Vec<LineImg> = Vec::new();
            // A picture ends the run before it: the next one starts anew.
            let mut split = false;
            let mut x = x0;
            for (i, c) in seg.iter().enumerate() {
                let w = if i >= vis {
                    // Hanging spaces take no room at a line break, but at
                    // the end of the paragraph the caret moves over them
                    // (as in LibreOffice), or a typed space wouldn't show.
                    if last && c.space && !c.hard_break {
                        c.advance
                    } else {
                        0.0
                    }
                } else if c.space {
                    c.advance + extra
                } else {
                    c.advance
                };
                let n = c.chars.len().max(1);
                for k in 0..c.chars.len() {
                    carets.push(x + w * k as f32 / n as f32);
                }
                if i < vis && c.object {
                    if let Some(im) = p
                        .images
                        .iter()
                        .find(|im| im.anchor == ImgAnchor::AsChar && im.at == c.chars.start)
                    {
                        images.push(LineImg {
                            x,
                            w: im.w,
                            h: im.h,
                            href: im.href.clone(),
                            alt: im.alt.clone(),
                            ord: im.ord,
                            at: im.at,
                            look: im.look.clone(),
                        });
                    }
                    split = true;
                } else if i < vis {
                    let s = p.spans.get(c.span);
                    let (size, raise) = s.map_or((st.size, 0.0), |s| {
                        (s.script.size(s.size), s.script.raise(s.size))
                    });
                    let same = !split
                        && !c.tab
                        && runs.last().is_some_and(|r| {
                            s.is_none_or(|s| {
                                r.font == s.font
                                    && r.size == size
                                    && r.raise == raise
                                    && r.bold == s.bold
                                    && r.italic == s.italic
                                    && r.underline == s.underline
                                    && r.color == s.color
                                    && r.strike == s.strike
                                    && r.background == s.background
                            })
                        });
                    split = c.tab;
                    if same {
                        let r = runs.last_mut().unwrap();
                        r.width += w;
                        r.range.end = c.chars.end;
                    } else {
                        runs.push(Run {
                            x,
                            width: w,
                            range: c.chars.clone(),
                            font: s.map_or(st.font.clone(), |s| s.font.clone()),
                            size,
                            raise,
                            bold: s.is_some_and(|s| s.bold),
                            italic: s.is_some_and(|s| s.italic),
                            underline: s.is_some_and(|s| s.underline),
                            color: s.and_then(|s| s.color.clone()),
                            strike: s.is_some_and(|s| s.strike),
                            background: s.and_then(|s| s.background.clone()),
                            word_spacing: extra,
                            leader: if c.tab { c.leader } else { None },
                        });
                    }
                }
                x += w;
            }
            // An empty paragraph is laid out as one space (for its height);
            // its caret is where typing starts, before that space.
            if p.text.is_empty() {
                carets.clear();
                x = x0;
            }
            carets.truncate(chars_end - chars_start);
            while carets.len() < chars_end - chars_start {
                carets.push(x);
            }
            carets.push(x);
            let (asc, _desc, lead, natural_h, height) = self.line_metrics(st, seg);
            lines.push(PLine {
                range: chars_start..chars_end,
                pre,
                height,
                baseline: lead / 2.0 + asc + (height - natural_h) / 2.0,
                carets,
                runs,
                hyphen,
                natural,
                avail,
                spaces,
                justified: do_justify,
                images,
            });
            start = end;
        }
        ParaBox {
            lines,
            space_before: st.space_before,
            space_after: st.space_after,
            keep_with_next: st.keep_with_next,
            page_break_before: st.page_break_before,
            widows: st.widows.max(1) as usize,
            orphans: st.orphans.max(1) as usize,
            width,
            lead,
            anchored,
        }
    }

    /// Break opportunities, with hyphenation points.
    fn items(&mut self, p: &Para, cls: &[Cl]) -> Vec<Item> {
        let mut out = Vec::new();
        for i in 1..cls.len() {
            if cls[i - 1].hard_break {
                out.push(Item {
                    at: i,
                    penalty: f32::NEG_INFINITY,
                    width: 0.0,
                    flagged: false,
                });
            } else if cls[i].break_before {
                out.push(Item {
                    at: i,
                    penalty: 0.0,
                    width: 0.0,
                    flagged: false,
                });
            }
        }
        let lang = match p.style.lang {
            crate::input::HyphLang::Unset | crate::input::HyphLang::Danish => {
                Some(hypher::Lang::Danish)
            }
            crate::input::HyphLang::English => Some(hypher::Lang::English),
            crate::input::HyphLang::Other => None,
        };
        if self.hyphenate
            && p.style.hyphenate
            && let Some(lang) = lang
        {
            let chars: Vec<char> = p.text.chars().collect();
            let mut i = 0;
            while i < cls.len() {
                if !cls[i].letter {
                    i += 1;
                    continue;
                }
                let mut j = i;
                while j < cls.len() && cls[j].letter && cls[j].chars.len() == 1 {
                    j += 1;
                }
                if j - i >= 5 {
                    let word: String = chars[cls[i].chars.start..cls[j - 1].chars.end]
                        .iter()
                        .collect();
                    let mut pos = 0;
                    let syl: Vec<usize> = hypher::hyphenate(&word, lang)
                        .map(|s| {
                            pos += s.chars().count();
                            pos
                        })
                        .collect();
                    for &k in &syl[..syl.len().saturating_sub(1)] {
                        let w = self.hyphen_width(p, cls[i + k - 1].span);
                        out.push(Item {
                            at: i + k,
                            penalty: 50.0,
                            width: w,
                            flagged: true,
                        });
                    }
                }
                i = j.max(i + 1);
            }
        }
        out.sort_by_key(|it| it.at);
        out.dedup_by_key(|it| it.at);
        out.push(Item {
            at: cls.len(),
            penalty: f32::NEG_INFINITY,
            width: 0.0,
            flagged: false,
        });
        out
    }

    // ---------------------------------------------------------------- pages

    fn table_rows(&mut self, t: &crate::input::Table) -> TableBox {
        let nrows = t.rows.len();
        let mut flat = 0;
        let mut heights = vec![0.0f32; nrows];
        let mut rows: Vec<RowBox> = Vec::new();
        let mut cells_geo = Vec::new();
        // Cells that span rows: (row, span, height needed).
        let mut spanning: Vec<(usize, usize, f32)> = Vec::new();
        for (r, row) in t.rows.iter().enumerate() {
            let mut col = 0;
            let mut cells: Vec<RowPara> = Vec::new();
            let mut pads: Vec<(f32, f32)> = Vec::new();
            for cell in row {
                let c0 = cell.col.unwrap_or(col).min(t.cols.len());
                let c1 = (c0 + cell.colspan.max(1)).min(t.cols.len());
                let x: f32 = t.cols[..c0].iter().sum();
                let w: f32 = t.cols[c0..c1].iter().sum();
                // A border takes room inside the cell, before the padding.
                let bw = |i: usize| cell.borders[i].as_ref().map_or(0.0, |b| b.width);
                let [pt, pr, pb, pl] = [
                    cell.padding[0] + bw(0),
                    cell.padding[1] + bw(1),
                    cell.padding[2] + bw(2),
                    cell.padding[3] + bw(3),
                ];
                let mut y = pt;
                let ci = pads.len();
                pads.push((pt, pb));
                for p in &cell.paras {
                    let b = self.para_box(p, (w - pl - pr).max(10.0));
                    y += b.space_before + b.lead;
                    cells.push(RowPara {
                        x: x + pl,
                        y,
                        bx: b.clone(),
                        flat,
                        cell: ci,
                    });
                    y += b.lines.iter().map(|l| l.height).sum::<f32>() + b.space_after;
                    flat += 1;
                }
                let need = y + pb;
                let span = cell.rowspan.max(1).min(nrows - r);
                if span > 1 {
                    spanning.push((r, span, need));
                } else {
                    heights[r] = heights[r].max(need);
                }
                if cell.borders.iter().any(Option::is_some) || cell.background.is_some() {
                    cells_geo.push(CellGeo {
                        row: r,
                        span,
                        x,
                        w,
                        borders: cell.borders.clone(),
                        background: cell.background.clone(),
                    });
                }
                col = c1;
            }
            rows.push(RowBox {
                h: 0.0,
                paras: cells,
                pads,
                keep: t.keep_rows.get(r).copied().unwrap_or(false),
            });
        }
        // A cell spanning rows grows the last row it spans, if it needs to.
        for (r, span, need) in spanning {
            let have: f32 = heights[r..r + span].iter().sum();
            if need > have {
                heights[r + span - 1] += need - have;
            }
        }
        for (row, h) in rows.iter_mut().zip(&heights) {
            row.h = *h;
        }
        // Rows held together by row spans.
        let mut spans_to = (0..nrows).collect::<Vec<_>>();
        for (r, row) in t.rows.iter().enumerate() {
            for cell in row {
                spans_to[r] = spans_to[r].max((r + cell.rowspan.max(1) - 1).min(nrows - 1));
            }
        }
        let mut groups = Vec::new();
        let mut r = 0;
        while r < nrows {
            let mut end = spans_to[r];
            let mut k = r;
            while k <= end {
                end = end.max(spans_to[k]);
                k += 1;
            }
            groups.push(r..end + 1);
            r = end + 1;
        }
        TableBox {
            rows,
            cells: cells_geo,
            groups,
        }
    }

    /// Note that pictures on these pages are being replaced or removed.
    fn note_img_pages(&mut self, imgs: &[(usize, PlacedImage)]) {
        for (pg, _) in imgs {
            let (lo, hi) = self.img_pages.unwrap_or((*pg, *pg));
            self.img_pages = Some((lo.min(*pg), hi.max(*pg)));
        }
    }

    /// Widen the pages to rebuild, `first..=last` (`None`: to the end),
    /// over the pages of the pictures this layout touched.
    fn widen_for_imgs(&self, first: usize, last: Option<usize>) -> (usize, Option<usize>) {
        match self.img_pages {
            Some((lo, hi)) => (first.min(lo), last.map(|l| l.max(hi))),
            None => (first, last),
        }
    }

    /// Paginate blocks from `from`, starting at `state`. Stops early once a
    /// block starts where it started in the previous layout. Returns the
    /// first block not re-placed.
    fn paginate_from(
        &mut self,
        doc: &Doc,
        from: usize,
        mut state: Flow,
        stop_after: Option<usize>,
    ) -> usize {
        let mut memo: SpecMemo = None;
        let mut spec = self.spec_for(doc, &state, &mut memo);
        if from == 0 {
            for o in page_obstacles(doc, &spec, state.page) {
                state.add_obstacle(o);
            }
        }
        let starts_flat = doc.block_starts();
        let old_starts = std::mem::take(&mut self.starts);
        let mut starts = old_starts[..from.min(old_starts.len())].to_vec();
        self.placed.truncate(doc.blocks.len().max(from));
        self.placed.resize(doc.blocks.len(), Vec::new());
        self.placed_img.truncate(doc.blocks.len().max(from));
        self.placed_img.resize(doc.blocks.len(), Vec::new());
        self.placed_cells.truncate(doc.blocks.len().max(from));
        self.placed_cells.resize(doc.blocks.len(), Vec::new());
        self.placed_rep.truncate(doc.blocks.len().max(from));
        self.placed_rep.resize(doc.blocks.len(), Vec::new());
        let mut b = from;
        while b < doc.blocks.len() {
            state.forget_passed();
            let pending_edited_float = stop_after.is_some_and(|e| {
                state
                    .defer
                    .iter()
                    .flatten()
                    .any(|d| d.b >= from && d.b <= e)
            });
            if !pending_edited_float
                && stop_after.is_some_and(|e| b > e)
                && old_starts.get(b) == Some(&state)
            {
                starts.extend_from_slice(&old_starts[b..]);
                self.starts = starts;
                return b;
            }
            starts.push(state);
            self.stats.blocks_paginated += 1;
            let mut out = Placed::default();
            match &doc.blocks[b] {
                Block::Para(p) => {
                    self.place_para(
                        doc,
                        (b, starts_flat[b]),
                        p,
                        &mut state,
                        &mut spec,
                        &mut memo,
                        &mut out,
                    );
                }
                Block::Table(t) => {
                    self.place_table(
                        doc,
                        (b, starts_flat[b]),
                        t,
                        &mut state,
                        &mut spec,
                        &mut memo,
                        &mut out,
                    );
                }
            }
            self.placed[b] = out.lines;
            let old_imgs = std::mem::take(&mut self.placed_img[b]);
            self.note_img_pages(&old_imgs);
            self.note_img_pages(&out.imgs);
            self.placed_img[b] = out.imgs;
            self.placed_cells[b] = out.cells;
            self.placed_rep[b] = out.rep;
            b += 1;
        }
        // Floats still waiting when the text ends get pages of their own.
        while state.defer[0].is_some() {
            let before = state.defer;
            state = self.turn(doc, &state, true);
            spec = self.spec_for(doc, &state, &mut memo);
            let mut out = Placed::default();
            self.start_page(doc, &mut state, &spec, &mut out);
            if let Some(last) = self.placed_img.last_mut() {
                last.extend(out.imgs);
            }
            if state.defer == before {
                break;
            }
        }
        self.starts = starts;
        doc.blocks.len()
    }

    /// The layout of a body paragraph at the current place: text goes
    /// around the pictures on the page (its own and those above it).
    fn body_box(&mut self, p: &Para, spec: &PageSpec, st: &Flow) -> Arc<ParaBox> {
        let before = if st.y > 0.0 || st.keep {
            p.style.space_before
        } else {
            0.0
        };
        let top = st.y + before;
        let width = spec.body_width();
        let own = own_obstacles(p, spec, top, st.page);
        let has_beside = p.images.iter().any(|i| {
            i.anchor != ImgAnchor::AsChar
                && i.float.is_none()
                && (i.wrap.beside()
                    || (i.chip
                        && i.wrap == crate::input::Wrap::None
                        && i.reserve
                        && matches!(i.y, YPos::From(v) if v > 0.0)))
        });
        let mut obs: Vec<Obstacle> = st.obs.iter().flatten().copied().collect();
        obs.extend(own);
        if !has_beside && obs.is_empty() {
            return self.para_box(p, width);
        }
        if !has_beside {
            // Pictures from above: only paragraphs they reach are affected.
            let plain = self.para_box(p, width);
            let h = plain.lead + plain.lines.iter().map(|l| l.height).sum::<f32>();
            if !obs.iter().any(|o| o.y0 < top + h && o.y1 > top) {
                return plain;
            }
        }
        self.para_box_wrapped(p, width, top, &obs)
    }

    #[allow(clippy::too_many_arguments)]
    fn place_para(
        &mut self,
        doc: &Doc,
        (b, flat0): (usize, usize),
        p: &Para,
        state: &mut Flow,
        spec: &mut PageSpec,
        memo: &mut SpecMemo,
        out: &mut Placed,
    ) {
        if p.hidden {
            // Nothing is laid out, but LibreOffice still starts a new page
            // for a page break or page style on the hidden paragraph (the
            // next paragraph then drops its space before, as after text
            // that ran over).
            if let Some(m) = doc.format_named(p.master.as_deref()) {
                let turned = state.y > 0.0;
                *state = Self::switch(state, m);
                state.keep &= !turned;
                *spec = self.spec_for(doc, state, memo);
                self.start_page(doc, state, spec, out);
            } else if p.style.page_break_before && state.y > 0.0 {
                *state = self.turn(doc, state, false);
                state.keep = false;
                *spec = self.spec_for(doc, state, memo);
                self.start_page(doc, state, spec, out);
            }
            return;
        }
        let mut bx = self.body_box(p, spec, state);
        // Keep with next: this paragraph's last line and the next
        // block's first lines must share a page.
        let need_next = if bx.keep_with_next {
            match doc.blocks.get(b + 1) {
                Some(Block::Para(n)) => {
                    let nb = self.para_box(n, spec.body_width());
                    nb.space_before
                        + nb.lines
                            .iter()
                            .take(nb.orphans)
                            .map(|l| l.height)
                            .sum::<f32>()
                }
                Some(Block::Table(t)) => {
                    let tb = self.table_rows(t);
                    tb.rows.first().map_or(0.0, |r| r.h)
                }
                None => 0.0,
            }
        } else {
            0.0
        };
        // A paragraph that names a page style starts a page in it
        // (on an empty page it only changes that page's style).
        let named = doc.format_named(p.master.as_deref());
        if let Some(m) = named {
            *state = Self::switch(state, m);
            *spec = self.spec_for(doc, state, memo);
            self.start_page(doc, state, spec, out);
            bx = self.body_box(p, spec, state);
        } else if bx.page_break_before && state.y > 0.0 {
            *state = self.turn(doc, state, false);
            *spec = self.spec_for(doc, state, memo);
            self.start_page(doc, state, spec, out);
            bx = self.body_box(p, spec, state);
        }
        let total: f32 = bx.lead + bx.lines.iter().map(|l| l.pre + l.height).sum::<f32>();
        let before = if state.y > 0.0 || state.keep {
            bx.space_before
        } else {
            0.0
        };
        if bx.keep_with_next
            && state.y > 0.0
            && state.y + before + total + need_next + state.notes + state.bottom
                > spec.body_height()
        {
            *state = self.turn(doc, state, true);
            *spec = self.spec_for(doc, state, memo);
            self.start_page(doc, state, spec, out);
            bx = self.body_box(p, spec, state);
        }
        // Where the page's text starts: after a kept space before it is
        // still the top of the page for the checks below.
        let mut top_y = if state.y > 0.0 { 0.0 } else { bx.space_before };
        if state.y <= 0.0 && !state.keep {
            top_y = 0.0;
        }
        if state.y > 0.0 || state.keep {
            state.y += bx.space_before;
        }
        // Floats of this paragraph: here if they fit, else they wait.
        for k in 0..p.images.len() {
            if p.images[k].float.is_some() {
                self.place_float((b, flat0), p, k, state, spec, out);
            }
        }
        // Decide page breaks inside the paragraph.
        let n = bx.lines.len();
        // Footnote height each line brings (its citations' notes).
        let note_h: Vec<f32> = bx
            .lines
            .iter()
            .map(|l| {
                p.notes
                    .iter()
                    .filter(|nt| !nt.endnote && l.range.contains(&nt.at))
                    .map(|nt| self.note_height(nt, spec.body_width()))
                    .sum()
            })
            .collect();
        let mut i = 0;
        while i < n {
            let room = spec.body_height() - state.bottom - state.y;
            let mut fit = 0;
            // The pictures the text starts below go with the
            // first line.
            let lead = if i == 0 { bx.lead } else { 0.0 };
            let mut used = lead;
            let mut notes = state.notes;
            while i + fit < n {
                let nh = note_h[i + fit];
                let sep = if nh > 0.0 && notes == 0.0 {
                    NOTE_SEPARATOR
                } else {
                    0.0
                };
                // A line waiting below a picture from a previous page doesn't wait at the top
                // of a new page; a fresh paragraph (`i == 0`) still respects top-of-page obstacles.
                let pre = if i > 0 && state.y <= top_y && used <= 0.0 {
                    0.0
                } else {
                    bx.lines[i + fit].pre
                };
                let h = pre + bx.lines[i + fit].height;
                if used + h + notes + nh + sep > room + 0.01 {
                    break;
                }
                used += h;
                notes += nh + sep;
                fit += 1;
            }
            if fit < n - i {
                // Orphans: too few lines would stay here.
                if i == 0 && fit < bx.orphans.min(n) && state.y > top_y {
                    fit = 0;
                }
                // Widows: too few lines would go to the next page.
                // Pull lines over; if that leaves too few behind
                // (orphans), the whole paragraph moves.
                let left = n - i - fit;
                if fit > 0 && left < bx.widows {
                    let keep = fit.saturating_sub(bx.widows - left);
                    let min_here = if i == 0 { bx.orphans } else { 1 };
                    fit = if keep >= min_here || state.y <= top_y {
                        keep.max(1)
                    } else {
                        0
                    };
                }
                if fit == 0 && state.y <= top_y {
                    fit = 1; // a line taller than the page
                }
            }
            if i == 0 && fit > 0 {
                place_anchored(
                    &bx,
                    spec,
                    (spec.left, state.y),
                    state.page,
                    (flat0, &p.id),
                    &mut out.imgs,
                );
                for o in own_obstacles(p, spec, state.y, state.page) {
                    state.add_obstacle(o);
                }
                state.y += bx.lead;
            }
            for (k, l) in bx.lines[i..i + fit].iter().enumerate() {
                if i == 0 || state.y > top_y {
                    state.y += l.pre;
                }
                out.lines
                    .push((state.page, line_at(l, spec, state.y, flat0, &p.id, 0.0)));
                place_line_images(
                    l,
                    spec,
                    (0.0, state.y),
                    state.page,
                    (flat0, &p.id),
                    &mut out.imgs,
                );
                state.y += l.height;
                let nh = note_h[i + k];
                if nh > 0.0 {
                    state.notes += nh
                        + if state.notes == 0.0 {
                            NOTE_SEPARATOR
                        } else {
                            0.0
                        };
                }
            }
            i += fit;
            if i < n {
                *state = self.turn(doc, state, true);
                *spec = self.spec_for(doc, state, memo);
                self.start_page(doc, state, spec, out);
                top_y = 0.0;
            }
        }
        state.y += bx.space_after;
    }

    /// A float of paragraph `p` (picture `k`): put at the paragraph if it
    /// fits on the page there and no earlier float is still waiting
    /// (floats keep their order), otherwise it waits for the next page.
    #[allow(clippy::too_many_arguments)]
    fn place_float(
        &mut self,
        (b, flat0): (usize, usize),
        p: &Para,
        k: usize,
        state: &mut Flow,
        spec: &PageSpec,
        out: &mut Placed,
    ) {
        let im = &p.images[k];
        let Some(rule) = im.float else { return };
        let need = im.margin[0] + im.h + im.margin[2];
        let room = spec.body_height() - state.bottom - state.y - state.notes;
        let waiting = state.defer[0].is_some();
        let fits = need <= room + 0.01 || state.y <= 0.01;
        if (fits && !waiting) || state.defer[MAX_DEFER - 1].is_some() {
            let y = state.y;
            push_float(
                out,
                spec,
                state.page,
                (flat0, &p.id),
                im,
                y,
                FloatEdge::Here,
            );
            state.y += need;
        } else if let Some(slot) = state.defer.iter_mut().find(|s| s.is_none()) {
            *slot = Some(Deferred { b, k, rule });
        }
    }

    /// A page has begun: the floats that were waiting go onto it, those for
    /// the top first (up to [`FLOAT_SHARE`] of the body), then those for the
    /// foot; what does not fit waits for the next page. The text goes on
    /// between them.
    fn start_page(&mut self, doc: &Doc, state: &mut Flow, spec: &PageSpec, out: &mut Placed) {
        for o in page_obstacles(doc, spec, state.page) {
            state.add_obstacle(o);
        }
        if state.defer[0].is_none() {
            return;
        }
        let starts = doc.block_starts();
        let cap = spec.body_height() * FLOAT_SHARE;
        let (mut used, mut first, mut stuck) = (0.0f32, true, false);
        let mut rest = [None; MAX_DEFER];
        let mut n = 0;
        for d in state.defer.into_iter().flatten() {
            let Some(Block::Para(p)) = doc.blocks.get(d.b) else {
                continue;
            };
            let Some(im) = p.images.get(d.k) else {
                continue;
            };
            let need = im.margin[0] + im.h + im.margin[2];
            if stuck || (!first && used + need > cap) {
                // A float never passes an earlier one.
                stuck = true;
                rest[n] = Some(d);
                n += 1;
                continue;
            }
            first = false;
            used += need;
            let who = (starts[d.b], p.id.as_str());
            match d.rule {
                crate::input::Float::Ht => {
                    let y = state.y;
                    push_float(out, spec, state.page, who, im, y, FloatEdge::Top);
                    state.y += need;
                }
                crate::input::Float::Hb => {
                    state.bottom += need;
                    let y = spec.body_height() - state.bottom;
                    push_float(out, spec, state.page, who, im, y, FloatEdge::Bottom);
                }
            }
        }
        state.defer = rest;
    }

    /// The footnotes cited in lines `lines` of the paragraphs of a table.
    fn table_notes(&mut self, notes: &[&crate::input::Note], width: f32) -> f32 {
        notes.iter().map(|n| self.note_height(n, width)).sum()
    }

    #[allow(clippy::too_many_arguments)]
    fn place_table(
        &mut self,
        doc: &Doc,
        (b, flat0): (usize, usize),
        t: &crate::input::Table,
        state: &mut Flow,
        spec: &mut PageSpec,
        memo: &mut SpecMemo,
        out: &mut Placed,
    ) {
        if let Some(m) = doc.format_named(t.master.as_deref()) {
            *state = Self::switch(state, m);
            *spec = self.spec_for(doc, state, memo);
            self.start_page(doc, state, spec, out);
        }
        // Push tables below any full-width obstacle (e.g. a Break-text image
        // pinned to the top of the page) so they never overlap it.
        for o in state.obs.into_iter().flatten() {
            if o.x0 <= 0.0 && o.x1 >= spec.body_width() && o.y0 <= state.y + 1.0 && o.y1 > state.y {
                state.y = o.y1;
            }
        }
        let tb = self.table_rows(t);
        let paras: Vec<&Para> = t
            .rows
            .iter()
            .flatten()
            .flat_map(|c| c.paras.iter())
            .collect();
        let nrows = t.rows.len();
        // Header rows repeat on the pages the table goes on over (not all
        // of its rows).
        let header = if t.header_rows < nrows {
            t.header_rows
        } else {
            0
        };
        let table_h: f32 = tb.rows.iter().map(|r| r.h).sum();
        let whole = t.no_split && table_h <= spec.body_height();
        let groups: Vec<Range<usize>> = if whole {
            std::iter::once(0..nrows).collect()
        } else {
            tb.groups.clone()
        };
        let mut cx = TableCx {
            doc,
            b,
            flat0,
            tb: &tb,
            paras: &paras,
            header,
            started: false,
            floor: 0.0,
        };
        for g in &groups {
            let h: f32 = tb.rows[g.clone()].iter().map(|r| r.h).sum();
            // The footnotes of the paragraphs in these rows.
            let mut gn_notes: Vec<&crate::input::Note> = Vec::new();
            for r in &tb.rows[g.clone()] {
                for rp in &r.paras {
                    gn_notes.extend(paras[rp.flat].notes.iter().filter(|n| !n.endnote));
                }
            }
            let gn = self.table_notes(&gn_notes, spec.body_width());
            let sep = if gn > 0.0 && state.notes == 0.0 {
                NOTE_SEPARATOR
            } else {
                0.0
            };
            let fits = state.y + h + state.notes + gn + sep + state.bottom <= spec.body_height();
            let splittable = g.len() == 1 && !tb.rows[g.start].keep && !whole;
            if !fits && splittable {
                self.split_row(&mut cx, g.start, state, spec, memo, out);
                cx.started = true;
                continue;
            }
            if !fits && state.y > cx.floor + 0.01 {
                self.table_turn(&mut cx, g.start, state, spec, memo, out);
            }
            // The rows go on the page, one under the other.
            let mut top = state.y;
            let mut row_tops = Vec::new();
            for r in g.clone() {
                row_tops.push(top);
                let row = &tb.rows[r];
                let part = RowPart::whole(row);
                let from = vec![0; row.paras.len()];
                let (lines, imgs) = place_part(row, &part, &from, spec, top, state.page, &|k| {
                    (flat0 + k, paras[k].id.clone())
                });
                out.lines
                    .extend(lines.into_iter().map(|(_, l)| (state.page, l)));
                out.imgs.extend(imgs);
                top += row.h;
            }
            for c in tb.cells.iter().filter(|c| g.contains(&c.row)) {
                let y0 = row_tops[c.row - g.start];
                let y1 = (c.row..(c.row + c.span).min(g.end))
                    .map(|r| tb.rows[r].h)
                    .sum::<f32>();
                out.cells.push((state.page, cell_box(c, spec, y0, y1)));
            }
            state.y += h;
            state.notes += gn + sep;
            cx.started = true;
        }
    }

    /// Go on to the next page in the middle of a table: the header rows
    /// repeat there, if the table is past them.
    fn table_turn(
        &mut self,
        cx: &mut TableCx,
        row: usize,
        state: &mut Flow,
        spec: &mut PageSpec,
        memo: &mut SpecMemo,
        out: &mut Placed,
    ) {
        *state = self.turn(cx.doc, state, true);
        *spec = self.spec_for(cx.doc, state, memo);
        self.start_page(cx.doc, state, spec, out);
        cx.floor = 0.0;
        if cx.started && cx.header > 0 && row >= cx.header {
            let mut f = Furniture::default();
            let mut imgs = Vec::new();
            let mut top = 0.0f32;
            let mut tops = Vec::new();
            for r in 0..cx.header {
                tops.push(top);
                let row = &cx.tb.rows[r];
                let part = RowPart::whole(row);
                let from = vec![0; row.paras.len()];
                let (lines, im) = place_part(row, &part, &from, spec, top, state.page, &|k| {
                    (crate::FURNITURE, format!("hf:t{}.{}.{}", cx.b, r, k))
                });
                for (k, l) in lines {
                    f.texts.push(cx.paras[k].text.clone());
                    f.lines.push(l);
                }
                imgs.extend(im);
                top += row.h;
            }
            f.images = imgs.into_iter().map(|(_, i)| i).collect();
            for c in cx.tb.cells.iter().filter(|c| c.row < cx.header) {
                let y1 = (c.row..(c.row + c.span).min(cx.header))
                    .map(|r| cx.tb.rows[r].h)
                    .sum::<f32>();
                f.cells.push(cell_box(c, spec, tops[c.row], y1));
            }
            state.y = top;
            cx.floor = top;
            out.rep.push((state.page, f));
        }
    }

    /// Place one row that doesn't fit in what is left of the page, in
    /// parts: each cell's lines go on while they fit, the rest of the row
    /// goes on the next page.
    #[allow(clippy::too_many_arguments)]
    fn split_row(
        &mut self,
        cx: &mut TableCx,
        r: usize,
        state: &mut Flow,
        spec: &mut PageSpec,
        memo: &mut SpecMemo,
        out: &mut Placed,
    ) {
        let tb = cx.tb;
        let row = &tb.rows[r];
        let mut from = vec![0usize; row.paras.len()];
        loop {
            let at_top = state.y <= cx.floor + 0.01;
            let room = spec.body_height() - state.bottom - state.y - state.notes;
            let mut avail = room;
            let mut chosen: Option<(RowPart, f32, f32)> = None;
            // The footnotes the lines bring take room too: shrink the part
            // until the lines and their notes fit together.
            for _ in 0..8 {
                let part = RowPart::split(row, &from, avail, false);
                if part.take.iter().all(|&n| n == 0) {
                    break;
                }
                let (gn, sep) = self.part_notes(cx, row, &part, &from, state.notes, spec);
                let over = part.h + gn + sep - room;
                if over <= 0.01 {
                    chosen = Some((part, gn, sep));
                    break;
                }
                avail -= over;
                if avail <= 0.0 {
                    break;
                }
            }
            let (part, gn, sep) = match chosen {
                Some(c) => c,
                None if !at_top => {
                    self.table_turn(cx, r, state, spec, memo, out);
                    continue;
                }
                None => {
                    // Nothing fits even on an empty page: one line each.
                    let part = RowPart::split(row, &from, room, true);
                    let (gn, sep) = self.part_notes(cx, row, &part, &from, state.notes, spec);
                    (part, gn, sep)
                }
            };
            let page = state.page;
            let (lines, imgs) = place_part(row, &part, &from, spec, state.y, page, &|k| {
                (cx.flat0 + k, cx.paras[k].id.clone())
            });
            out.lines.extend(lines.into_iter().map(|(_, l)| (page, l)));
            out.imgs.extend(imgs);
            for c in cx.tb.cells.iter().filter(|c| c.row == r) {
                out.cells.push((page, cell_box(c, spec, state.y, part.h)));
            }
            state.y += part.h;
            state.notes += gn + sep;
            if part.done {
                return;
            }
            for (f, t) in from.iter_mut().zip(&part.take) {
                *f += t;
            }
            cx.started = true;
            self.table_turn(cx, r, state, spec, memo, out);
        }
    }

    /// The height the footnotes of the lines in a row part take.
    fn part_notes(
        &mut self,
        cx: &TableCx,
        row: &RowBox,
        part: &RowPart,
        from: &[usize],
        have: f32,
        spec: &PageSpec,
    ) -> (f32, f32) {
        let mut notes: Vec<&crate::input::Note> = Vec::new();
        for (i, rp) in row.paras.iter().enumerate() {
            if part.take[i] == 0 {
                continue;
            }
            let lines = &rp.bx.lines[from[i]..from[i] + part.take[i]];
            notes.extend(
                cx.paras[rp.flat]
                    .notes
                    .iter()
                    .filter(|n| !n.endnote && lines.iter().any(|l| l.range.contains(&n.at))),
            );
        }
        let gn = self.table_notes(&notes, spec.body_width());
        let sep = if gn > 0.0 && have == 0.0 {
            NOTE_SEPARATOR
        } else {
            0.0
        };
        (gn, sep)
    }

    /// Rebuild pages `first..=last` from the placed lines.
    /// Blocks `first..first + removed` became `inserted` new ones: keep what
    /// was laid out before them, renumber what comes after, and paginate from
    /// the splice until the blocks after it land where they were.
    fn splice(
        &mut self,
        doc: &Doc,
        first: usize,
        removed: usize,
        inserted: usize,
        flat_delta: isize,
    ) -> &Pages {
        let state = self.starts[first];
        let after = first + removed;
        // The blocks after the splice keep their placement, renumbered.
        let from = after.min(self.placed.len());
        if flat_delta != 0 {
            for lines in &mut self.placed[from..] {
                for (_, l) in lines {
                    l.para = (l.para as isize + flat_delta) as usize;
                }
            }
            for imgs in &mut self.placed_img[from..] {
                for (_, i) in imgs {
                    i.para = (i.para as isize + flat_delta) as usize;
                }
            }
        }
        for b in first..from {
            let imgs = std::mem::take(&mut self.placed_img[b]);
            self.note_img_pages(&imgs);
        }
        self.starts
            .splice(first..after, std::iter::repeat_n(state, inserted));
        self.placed
            .splice(first..after, std::iter::repeat_n(Vec::new(), inserted));
        self.placed_img
            .splice(first..after, std::iter::repeat_n(Vec::new(), inserted));
        self.placed_cells
            .splice(first..after, std::iter::repeat_n(Vec::new(), inserted));
        self.placed_rep
            .splice(first..after, std::iter::repeat_n(Vec::new(), inserted));
        // A keep-with-next paragraph before the splice depends on it.
        let mut b = first;
        while b > 0 && matches!(&doc.blocks[b - 1], Block::Para(p) if p.style.keep_with_next) {
            b -= 1;
        }
        let state = if b < first { self.starts[b] } else { state };
        let last_new = (first + inserted).saturating_sub(1);
        let stop = self.paginate_from(doc, b, state, Some(last_new));
        // The notes' paragraphs are numbered after the body's: a splice that
        // added or took out note paragraphs renumbers the notes on every
        // page after it, though the body is not renumbered.
        let notes_moved = doc.note_flats() != self.note_flats;
        if !notes_moved && stop < doc.blocks.len() {
            // The blocks from `stop` on landed where they were: the pages
            // after the one `stop` starts on are as they were, but for the
            // paragraph numbers on them if the splice moved those.
            let last = self.starts[stop].page;
            let (from_page, to_page) = self.widen_for_imgs(state.page, Some(last));
            self.rebuild_pages(doc, from_page, to_page);
            if flat_delta != 0 {
                let after = doc
                    .block_starts()
                    .get(first + inserted)
                    .copied()
                    .unwrap_or_else(|| doc.body_len());
                let from = (after as isize - flat_delta) as usize;
                for page in self.pages.pages.iter_mut().skip(last + 1) {
                    renumber_page(page, from, flat_delta);
                }
            }
        } else {
            // Pages after the splice hold renumbered lines: rebuild to the end.
            let (from_page, _) = self.widen_for_imgs(state.page, None);
            self.rebuild_pages(doc, from_page, None);
        }
        // The notes' paragraphs are numbered after the body's: those on the
        // pages before the splice (cited before it) moved with the body's
        // end.
        if flat_delta != 0 {
            let upto = state.page.min(self.pages.pages.len());
            for page in &mut self.pages.pages[..upto] {
                for l in &mut page.notes.lines {
                    if l.para != crate::FURNITURE {
                        l.para = (l.para as isize + flat_delta) as usize;
                    }
                }
            }
        }
        &self.pages
    }

    /// Lay out the text of a text box: its lines, from the box's top left corner.
    fn fill_box(&mut self, im: &mut PlacedImage) {
        let Some(b) = im.look.boxed.as_ref() else {
            return;
        };
        if b.paras.is_empty() {
            return;
        }
        let paras = b.paras.clone();
        let inset = b.stroke_w / 2.0;
        let (pt, pr, pl) = (b.pad[0], b.pad[1], b.pad[3]);
        let width = (im.w - pl - pr - 2.0 * inset).max(12.0);
        let mut inner = crate::input::Inner::default();
        // A captioned picture: the text starts below the picture, unless the
        // caption is above it.
        let mut y = pt + inset + b.pic.filter(|c| !c.above).map_or(0.0, |c| c.h);
        for (n, p) in paras.iter().enumerate() {
            let bx = self.para_box(p, width);
            y += bx.space_before;
            for l in &bx.lines {
                y += l.pre;
                let x0 = pl + inset;
                inner.lines.push(Line {
                    para: crate::FURNITURE,
                    id: format!("bx:{}:{}:{n}", im.id, im.ord),
                    y,
                    height: l.height,
                    baseline: y + l.baseline,
                    range: l.range.clone(),
                    carets: l.carets.iter().map(|c| c + x0).collect(),
                    runs: l
                        .runs
                        .iter()
                        .map(|r| Run {
                            x: r.x + x0,
                            ..r.clone()
                        })
                        .collect(),
                    hyphen: l.hyphen,
                });
                inner.texts.push(p.text.clone());
                inner.ix.push(n);
                y += l.height;
            }
            y += bx.space_after;
        }
        im.look.inner = Some(Box::new(inner));
    }

    fn rebuild_pages(&mut self, doc: &Doc, first: usize, last: Option<usize>) {
        let body_max = self
            .placed
            .iter()
            .flat_map(|v| v.iter().map(|(p, _)| *p))
            .max()
            .unwrap_or(0);
        // Keep pages that still hold a float or page-anchored image even when all
        // body text on that page has been deleted (bounded against corrupt ODTs).
        let img_max = self
            .placed_img
            .iter()
            .flat_map(|v| {
                v.iter().map(|(p, i)| {
                    if i.float.is_some() || *p <= body_max + 32 {
                        *p
                    } else {
                        0
                    }
                })
            })
            .max()
            .unwrap_or(0);
        let total_pages = body_max.max(img_max) + 1;
        let last = last.unwrap_or(total_pages - 1).min(total_pages - 1);
        self.pages.pages.truncate(total_pages);
        self.page_info.truncate(total_pages);
        while self.pages.pages.len() < total_pages {
            self.pages.pages.push(Page::default());
        }
        let mut specs = Vec::new();
        for i in first..=last {
            let (spec, furniture) = self.page_furniture(doc, i, total_pages);
            specs.push(spec);
            self.pages.pages[i] = Page {
                width: spec.width,
                height: spec.height,
                furniture,
                ..Page::default()
            };
        }
        // Blocks that can have lines on those pages.
        let lo = self
            .starts
            .partition_point(|s| s.page < first)
            .saturating_sub(1);
        let hi = self.starts.partition_point(|s| s.page <= last);
        for b in lo..hi.min(self.placed.len()) {
            for (pg, l) in &self.placed[b] {
                if (first..=last).contains(pg) {
                    self.pages.pages[*pg].lines.push(l.clone());
                }
            }
            for (pg, c) in &self.placed_cells[b] {
                if (first..=last).contains(pg) {
                    self.pages.pages[*pg].cells.push(c.clone());
                }
            }
            for (pg, f) in &self.placed_rep[b] {
                if (first..=last).contains(pg) {
                    let r = &mut self.pages.pages[*pg].repeated;
                    r.lines.extend(f.lines.iter().cloned());
                    r.texts.extend(f.texts.iter().cloned());
                    r.images.extend(f.images.iter().cloned());
                    r.cells.extend(f.cells.iter().cloned());
                }
            }
        }
        // A picture can be fixed to a page other than its paragraph's, so
        // every block's pictures are looked at (there are few).
        for bi in 0..self.placed_img.len() {
            for k in 0..self.placed_img[bi].len() {
                let (pg, i) = &self.placed_img[bi][k];
                if (first..=last).contains(pg) {
                    let (pg, mut im) = (*pg, i.clone());
                    self.fill_box(&mut im);
                    self.pages.pages[pg].images.push(im);
                }
            }
        }
        // Footnotes: those cited on a page's lines, at its foot.
        let paras = doc.paras();
        self.note_flats = doc.note_flats();
        for (k, spec) in specs.iter().enumerate() {
            let i = first + k;
            let mut notes: Vec<NoteRef> = Vec::new();
            for l in &self.pages.pages[i].lines {
                if let Some(p) = paras.get(l.para) {
                    notes.extend(
                        p.notes
                            .iter()
                            .enumerate()
                            .filter(|(_, n)| !n.endnote && l.range.contains(&n.at))
                            .map(|(k, n)| (l.para, k, n)),
                    );
                }
            }
            if !notes.is_empty() {
                // The footnotes end at the foot of the body: a float put at
                // the foot stands above them (the text was fitted with both).
                let area = self.notes_extent(spec, &notes);
                for im in &mut self.pages.pages[i].images {
                    if im.float.is_some_and(|f| f.edge == FloatEdge::Bottom) {
                        im.y -= area;
                    }
                }
                self.pages.pages[i].notes = self.page_notes(spec, &notes);
            }
        }
        // The lines of the text boxes the store holds, in page coordinates,
        // for the caret (after the floats at a page's foot have moved).
        let firsts = doc.box_firsts();
        for page in self.pages.pages.iter_mut().take(last + 1).skip(first) {
            let mut out = Furniture::default();
            for im in &page.images {
                let (Some(b), Some(inner)) = (&im.look.boxed, &im.look.inner) else {
                    continue;
                };
                if !b.live {
                    continue;
                }
                let Some(&(_, k0)) = firsts.get(&(im.para, im.ord)) else {
                    continue;
                };
                for (li, l) in inner.lines.iter().enumerate() {
                    let n = inner.ix.get(li).copied().unwrap_or(0);
                    out.lines.push(Line {
                        para: crate::box_para(k0 + n),
                        id: l.id.clone(),
                        y: im.y + l.y,
                        height: l.height,
                        baseline: im.y + l.baseline,
                        range: l.range.clone(),
                        carets: l.carets.iter().map(|c| im.x + c).collect(),
                        runs: Vec::new(),
                        hyphen: l.hyphen,
                    });
                    out.texts
                        .push(inner.texts.get(li).cloned().unwrap_or_default());
                }
            }
            page.boxes = out;
        }
        self.stats.pages_rebuilt += last + 1 - first;
        self.rebuilt = first..last + 1;
    }
}

/// Renumber the paragraphs on a page that was not laid out again: those
/// numbered `from` or more (before the splice, in the old numbering; the
/// notes' paragraphs come after the body's) move by `delta`. The numbers
/// that are no flat index (furniture, text boxes) stay.
fn renumber_page(page: &mut Page, from: usize, delta: isize) {
    let moved = |p: &mut usize| {
        if *p >= from && *p < usize::MAX / 4 {
            *p = (*p as isize + delta) as usize;
        }
    };
    for l in &mut page.lines {
        moved(&mut l.para);
    }
    for i in &mut page.images {
        moved(&mut i.para);
    }
    for l in &mut page.notes.lines {
        moved(&mut l.para);
    }
    for l in &mut page.repeated.lines {
        moved(&mut l.para);
    }
}

/// A float's picture on `page`, centred in the text column, its margin box
/// starting `y` below the body's top.
fn push_float(
    out: &mut Placed,
    spec: &PageSpec,
    page: usize,
    who: (usize, &str),
    im: &Img,
    y: f32,
    edge: FloatEdge,
) {
    let Some(rule) = im.float else { return };
    out.imgs.push((
        page,
        PlacedImage {
            para: who.0,
            id: who.1.to_owned(),
            anchor: ImgAnchor::Para,
            x: spec.left + (spec.body_width() - im.w) / 2.0,
            y: spec.body_top() + y + im.margin[0],
            w: im.w,
            h: im.h,
            href: im.href.clone(),
            alt: im.alt.clone(),
            ord: im.ord,
            at: im.at,
            float: Some(PlacedFloat { rule, edge }),
            chip: im.chip,
            front: false,
            look: im.look.clone(),
        },
    ));
}

/// Where a picture anchored to a paragraph or a page is: x, y from the
/// page's top-left, and the page. `at` is the container's left edge and
/// the top of the space reserved for the pictures (from the body's top),
/// `width` the container's width, `dy` the offset from that top.
fn anchor_pos(
    im: &Img,
    dy: f32,
    spec: &crate::input::PageSpec,
    at: (f32, f32),
    width: f32,
    page: usize,
) -> (f32, f32, usize) {
    let (cx, cw) = if im.x_page {
        (0.0, spec.width)
    } else {
        (at.0, width)
    };
    let x = cx
        + match im.x {
            XPos::From(v) => v,
            XPos::Center => (cw - im.w) / 2.0,
            XPos::End => cw - im.w,
        };
    let (y, pg) = if im.anchor == ImgAnchor::Page {
        let (cy, ch) = if im.y_page {
            (0.0, spec.height)
        } else {
            (spec.body_top(), spec.body_height())
        };
        let y = cy
            + match im.y {
                YPos::From(v) => v,
                YPos::Middle => (ch - im.h) / 2.0,
                YPos::End => ch - im.h,
            };
        (y, im.page.unwrap_or(page))
    } else {
        (spec.body_top() + at.1 + dy, page)
    };
    (x, y, pg)
}

/// The pictures anchored to a paragraph (not in a line), once the page and
/// the top of its picture space are known. `at` is the container's left
/// edge and the top of the space reserved for them.
fn place_anchored(
    bx: &ParaBox,
    spec: &crate::input::PageSpec,
    at: (f32, f32),
    page: usize,
    who: (usize, &str),
    out: &mut Vec<(usize, PlacedImage)>,
) {
    for (im, dy) in &bx.anchored {
        let (x, y, pg) = anchor_pos(im, *dy, spec, at, bx.width, page);
        out.push((
            pg,
            PlacedImage {
                para: who.0,
                id: who.1.to_owned(),
                anchor: im.anchor,
                x,
                y,
                w: im.w,
                h: im.h,
                href: im.href.clone(),
                alt: im.alt.clone(),
                ord: im.ord,
                at: im.at,
                float: None,
                chip: im.chip,
                front: im.front,
                look: im.look.clone(),
            },
        ));
    }
}

/// The `as-char` pictures of a placed line: standing on its baseline.
fn place_line_images(
    l: &PLine,
    spec: &crate::input::PageSpec,
    at: (f32, f32),
    page: usize,
    who: (usize, &str),
    out: &mut Vec<(usize, PlacedImage)>,
) {
    for im in &l.images {
        out.push((
            page,
            PlacedImage {
                para: who.0,
                id: who.1.to_owned(),
                anchor: ImgAnchor::AsChar,
                x: spec.left + at.0 + im.x,
                y: spec.body_top() + at.1 + l.baseline - im.h,
                w: im.w,
                h: im.h,
                href: im.href.clone(),
                alt: im.alt.clone(),
                ord: im.ord,
                at: im.at,
                float: None,
                chip: false,
                front: false,
                look: im.look.clone(),
            },
        ));
    }
}

fn line_at(
    l: &PLine,
    spec: &crate::input::PageSpec,
    y: f32,
    para: usize,
    id: &str,
    dx: f32,
) -> Line {
    let x0 = spec.left + dx;
    let top = spec.body_top();
    Line {
        para,
        id: id.to_owned(),
        y: top + y,
        height: l.height,
        baseline: top + y + l.baseline,
        range: l.range.clone(),
        carets: l.carets.iter().map(|c| c + x0).collect(),
        runs: l
            .runs
            .iter()
            .map(|r| Run {
                x: r.x + x0,
                ..r.clone()
            })
            .collect(),
        hyphen: l.hyphen,
    }
}

impl Engine for Paginator {
    fn name(&self) -> &'static str {
        match (self.breaker, self.shrink) {
            (Breaker::Optimal, false) => "own",
            (Breaker::Optimal, true) => "own-shrink",
            (Breaker::Greedy, _) => "own-greedy",
        }
    }

    fn layout(&mut self, doc: &Doc, hint: &EditHint) -> &Pages {
        self.generation += 1;
        // A cache that outgrew the document is swept by a full layout,
        // which touches every layout still in use.
        let sweeping = self.cache.len() > self.cache_limit.max(self.cache_floor);
        let hint = if sweeping { &EditHint::Full } else { hint };
        let before = self.pages.pages.len();
        self.layout_core(doc, hint);
        // Endnotes: pages after the body.
        let body = self.pages.pages.len();
        self.endnote_pages(doc, body);
        let n = self.pages.pages.len();
        if n > body || before > body {
            self.rebuilt = self.rebuilt.start.min(body)..self.rebuilt.end.max(n);
        }
        // A page count in a header or footer changed on every page. Pages
        // rebuilt while the count stayed the same were built knowing only the
        // body's pages: with endnote pages after it, they need it again.
        if (n != before || n > body)
            && doc
                .formats
                .iter()
                .any(|f| f.header.uses_page_count() || f.footer.uses_page_count())
        {
            let all = n != before;
            let pages = if all {
                0..n
            } else {
                self.rebuilt.start..self.rebuilt.end.min(body)
            };
            for i in pages {
                let (_, furniture) = self.page_furniture(doc, i, n);
                self.pages.pages[i].furniture = furniture;
            }
            if all {
                self.rebuilt = 0..n;
            }
        }
        if sweeping {
            // Only a full layout reaches every live entry; one that was
            // widened to it is the same.
            self.sweep();
        }
        &self.pages
    }
}

/// Rule and spacing above the first footnote on a page (LibreOffice's
/// default: 0.101 cm, a 0.018 cm rule, 0.101 cm).
const NOTE_SEPARATOR: f32 = (0.101 + 0.018 + 0.101) * 72.0 / 2.54;
/// Where the rule sits in it, and its thickness.
const NOTE_RULE_GAP: f32 = 0.101 * 72.0 / 2.54;
const NOTE_RULE: f32 = 0.018 * 72.0 / 2.54;

impl Paginator {
    /// [`Engine::layout`] without the page furniture's follow-up.
    fn layout_core(&mut self, doc: &Doc, hint: &EditHint) {
        self.img_pages = None;
        if let EditHint::Splice {
            first,
            removed,
            inserted,
            flat_delta,
        } = *hint
            && !self.starts.is_empty()
            // `first` must name an existing block (a splice at the very end
            // has none to start from: it is laid out in full), and the
            // sums are saturating as the numbers come from the caller.
            && first < self.starts.len()
            && self.starts.len().saturating_add(inserted) == doc.blocks.len().saturating_add(removed)
            && first.saturating_add(removed) <= self.starts.len()
        {
            self.splice(doc, first, removed, inserted, flat_delta);
            return;
        }
        let from = match hint {
            EditHint::Para(flat)
                if !self.starts.is_empty() && self.starts.len() == doc.blocks.len() =>
            {
                let starts = doc.block_starts();
                let edited = starts.partition_point(|&s| s <= *flat).saturating_sub(1);
                // A keep-with-next paragraph before it depends on it.
                let mut b = edited;
                while b > 0
                    && matches!(&doc.blocks[b - 1], Block::Para(p) if p.style.keep_with_next)
                {
                    b -= 1;
                }
                Some((b, edited))
            }
            _ => None,
        };
        match from {
            None => {
                self.starts.clear();
                self.page_info.clear();
                self.placed.clear();
                self.placed_img.clear();
                self.placed_cells.clear();
                self.placed_rep.clear();
                self.pages.pages.clear();
                self.paginate_from(
                    doc,
                    0,
                    Flow {
                        page: 0,
                        y: 0.0,
                        obs: [None; MAX_OBS],
                        notes: 0.0,
                        master: doc.first_format.min(doc.formats.len().saturating_sub(1)),
                        first: true,
                        keep: true,
                        defer: [None; MAX_DEFER],
                        bottom: 0.0,
                    },
                    None,
                );
                self.rebuild_pages(doc, 0, None);
            }
            Some((b, edited)) => {
                let state = self.starts[b];
                let old_last_page = self.pages.pages.len().saturating_sub(1);
                let stop = self.paginate_from(doc, b, state, Some(edited));
                let last = if stop < doc.blocks.len() {
                    // Up to the page the first reused block starts on.
                    Some(self.starts[stop].page)
                } else {
                    None
                };
                let _ = old_last_page;
                let (from_page, to_page) = self.widen_for_imgs(state.page, last);
                self.rebuild_pages(doc, from_page, to_page);
            }
        }
        let _ = &self.keys;
    }

    /// A block names page style `m`: it starts a page in it (on an empty
    /// page it only changes that page's style).
    fn switch(st: &Flow, m: usize) -> Flow {
        if st.y > 0.0 {
            Flow {
                page: st.page + 1,
                y: 0.0,
                obs: [None; MAX_OBS],
                notes: 0.0,
                master: m,
                first: true,
                keep: true,
                defer: st.defer,
                bottom: 0.0,
            }
        } else {
            Flow {
                master: m,
                first: true,
                keep: true,
                ..*st
            }
        }
    }

    /// The page after `st`'s: automatic (the text ran over) takes the page
    /// style's next style, a manual break stays in the same one.
    fn turn(&self, doc: &Doc, st: &Flow, auto: bool) -> Flow {
        let (mut master, mut first) = (st.master, false);
        if auto
            && let Some(next) = doc
                .formats
                .get(st.master)
                .and_then(|f| f.next.as_deref())
                .and_then(|n| doc.formats.iter().position(|f| f.name == n))
            && next != st.master
        {
            (master, first) = (next, true);
        }
        Flow {
            page: st.page + 1,
            y: 0.0,
            obs: [None; MAX_OBS],
            notes: 0.0,
            master,
            first,
            keep: !auto,
            defer: st.defer,
            bottom: 0.0,
        }
    }

    /// The page's size and margins with the space its header and footer
    /// take, remembering which page style the page is in.
    fn spec_for(&mut self, doc: &Doc, st: &Flow, memo: &mut SpecMemo) -> PageSpec {
        let key = (st.page, st.master, st.first);
        if let Some((k, s)) = memo
            && *k == key
        {
            return *s;
        }
        if self.page_info.len() <= st.page {
            self.page_info.resize(st.page + 1, (0, false));
        }
        self.page_info[st.page] = (st.master, st.first);
        let (spec, _) = self.furniture(doc, st.page, st.master, st.first, st.page + 1);
        *memo = Some((key, spec));
        spec
    }

    /// The index of the page format (master page) page `page` has, once laid out.
    pub fn page_format_of(&self, page: usize) -> Option<usize> {
        self.page_info.get(page).map(|p| p.0)
    }

    /// Page `page` of `total`: its spec and its header and footer placed.
    fn page_furniture(&mut self, doc: &Doc, page: usize, total: usize) -> (PageSpec, Furniture) {
        let (master, first) = self
            .page_info
            .get(page)
            .copied()
            .unwrap_or((doc.first_format, page == 0));
        self.furniture(doc, page, master, first, total)
    }

    fn furniture(
        &mut self,
        doc: &Doc,
        page: usize,
        master: usize,
        first: bool,
        total: usize,
    ) -> (PageSpec, Furniture) {
        let Some(fmt) = doc.formats.get(master) else {
            return (doc.page, Furniture::default());
        };
        let left = page % 2 == 1;
        let mut spec = fmt.spec;
        spec.header = 0.0;
        spec.footer = 0.0;
        if fmt.mirrored && left {
            std::mem::swap(&mut spec.left, &mut spec.right);
        }
        let mut out = Furniture::default();
        if let Some((v, blocks)) = fmt.header.pick_at(first, left) {
            let ord = doc.hf_ordinal(master, false, v);
            let h = self.place_blocks(blocks, &spec, spec.top, (page, total), ("h", ord), &mut out);
            spec.header = h.max(fmt.header.min) + fmt.header.gap;
        }
        if let Some((v, blocks)) = fmt.footer.pick_at(first, left) {
            let ord = doc.hf_ordinal(master, true, v);
            let mut tmp = Furniture::default();
            let h = self.place_blocks(blocks, &spec, 0.0, (page, total), ("f", ord), &mut tmp);
            let content = h.max(fmt.footer.min);
            spec.footer = content + fmt.footer.gap;
            let dy = spec.height - spec.bottom - content;
            out.texts.extend(std::mem::take(&mut tmp.texts));
            for l in &mut tmp.lines {
                l.y += dy;
                l.baseline += dy;
            }
            for i in &mut tmp.images {
                i.y += dy;
            }
            for c in &mut tmp.cells {
                c.y += dy;
            }
            out.lines.extend(tmp.lines);
            out.images.extend(tmp.images);
            out.cells.extend(tmp.cells);
        }
        // A header and footer that leave the body nothing (a huge picture, a
        // runaway table) are held to 60% of the page: the body must go on.
        let avail = spec.height - spec.top - spec.bottom;
        let used = spec.header + spec.footer;
        if used > 0.6 * avail {
            let k = 0.6 * avail / used;
            spec.header *= k;
            spec.footer *= k;
        }
        (spec, out)
    }

    /// Lay out a header or footer's blocks from `top`, one under the other;
    /// returns their height. `at` is (page, page count) for the fields.
    fn place_blocks(
        &mut self,
        blocks: &[Block],
        spec: &PageSpec,
        top: f32,
        at: (usize, usize),
        (tag, ord): (&str, usize),
        out: &mut Furniture,
    ) -> f32 {
        use crate::{FURNITURE, hf_para};
        let width = spec.body_width();
        // Each paragraph's lines carry its place in the header and footer
        // paragraphs (`hf_para`), so the editor can find and place a caret
        // in it.
        let mut next = ord;
        // Placement helpers measure from the body's top: make that `top`.
        let fs = PageSpec {
            top,
            header: 0.0,
            ..*spec
        };
        let mut y = 0.0f32;
        let mut imgs: Vec<(usize, PlacedImage)> = Vec::new();
        for (bi, b) in blocks.iter().enumerate() {
            match b {
                Block::Para(p) => {
                    let p = p.on_page(at.0, at.1);
                    let bx = self.para_box(&p, width);
                    let id = format!("hf:{tag}{bi}");
                    let who = hf_para(next);
                    next += 1;
                    y += bx.space_before;
                    // Pictures anchored to a header paragraph overlay the body
                    // (LibreOffice's header doesn't grow for them): the text
                    // doesn't start below them, and they take no height.
                    place_anchored(&bx, &fs, (fs.left, y), 0, (FURNITURE, &id), &mut imgs);
                    for l in &bx.lines {
                        out.lines.push(line_at(l, &fs, y, who, &id, 0.0));
                        out.texts.push(p.text.clone());
                        place_line_images(l, &fs, (0.0, y), 0, (FURNITURE, &id), &mut imgs);
                        y += l.height;
                    }
                    y += bx.space_after;
                }
                Block::Table(t) => {
                    let mut t = t.clone();
                    for c in t.rows.iter_mut().flatten() {
                        for p in &mut c.paras {
                            *p = p.on_page(at.0, at.1);
                        }
                    }
                    let tb = self.table_rows(&t);
                    let paras: Vec<&Para> = t
                        .rows
                        .iter()
                        .flatten()
                        .flat_map(|c| c.paras.iter())
                        .collect();
                    let first_of_table = next;
                    next += paras.len();
                    let mut row_top = y;
                    let mut row_tops = Vec::new();
                    for row in &tb.rows {
                        row_tops.push(row_top);
                        for rp in &row.paras {
                            let (x, bx, k) = (rp.x, &rp.bx, rp.flat);
                            let id = format!("hf:{tag}{bi}.{k}");
                            let mut yy = row_top + rp.y;
                            place_anchored(
                                bx,
                                &fs,
                                (fs.left + x, yy - bx.lead),
                                0,
                                (FURNITURE, &id),
                                &mut imgs,
                            );
                            for l in &bx.lines {
                                out.lines.push(line_at(
                                    l,
                                    &fs,
                                    yy,
                                    hf_para(first_of_table + k),
                                    &id,
                                    x,
                                ));
                                out.texts.push(paras[k].text.clone());
                                place_line_images(l, &fs, (x, yy), 0, (FURNITURE, &id), &mut imgs);
                                yy += l.height;
                            }
                        }
                        row_top += row.h;
                    }
                    for c in &tb.cells {
                        let y1: f32 = tb.rows[c.row..(c.row + c.span).min(tb.rows.len())]
                            .iter()
                            .map(|r| r.h)
                            .sum();
                        let [t_, r_, b_, l_] = c.borders.clone();
                        out.cells.push(CellBox {
                            x: fs.left + c.x,
                            y: top + row_tops[c.row],
                            w: c.w,
                            h: y1,
                            top: t_,
                            bottom: b_,
                            left: l_,
                            right: r_,
                            background: c.background.clone(),
                        });
                    }
                    y = row_top;
                }
            }
        }
        out.images.extend(imgs.into_iter().map(|(_, i)| i));
        y
    }
}

/// A note, with the flat index of the paragraph citing it and its place
/// among that paragraph's notes.
type NoteRef<'a> = (usize, usize, &'a crate::input::Note);

/// One paragraph of a note, laid out for the note area.
struct NoteItem {
    para: Para,
    bx: Arc<ParaBox>,
    /// The citation before the first paragraph: its text, its layout and
    /// its x from the body's left edge.
    label: Option<(String, Arc<ParaBox>, f32)>,
}

impl NoteItem {
    fn height(&self) -> f32 {
        self.bx.space_before
            + self.bx.space_after
            + self.bx.lines.iter().map(|l| l.height).sum::<f32>()
    }
}

impl Paginator {
    /// A note's paragraphs laid out at `width`. The citation is placed
    /// before the first one: in the hanging indent a style like
    /// "Footnote" has (text then starts at the indent), else directly
    /// followed by a space.
    fn note_items(&mut self, n: &crate::input::Note, width: f32) -> Vec<NoteItem> {
        let mut out = Vec::new();
        for (k, p) in n.paras.iter().enumerate() {
            let mut para = p.clone();
            para.notes.clear();
            let mut label = None;
            if k == 0 && !n.label.is_empty() {
                let (font, size, bold, italic) = para
                    .spans
                    .first()
                    .map(|s| (s.font.clone(), s.size, s.bold, s.italic))
                    .unwrap_or_else(|| (para.style.font.clone(), para.style.size, false, false));
                let mut style = para.style.clone();
                style.indent_left = 0.0;
                style.indent_right = 0.0;
                style.first_line = 0.0;
                style.space_before = 0.0;
                style.space_after = 0.0;
                style.label = None;
                style.align = Align::Start;
                let lp = Para {
                    id: String::new(),
                    text: n.label.clone(),
                    spans: vec![crate::input::Span {
                        range: 0..n.label.chars().count(),
                        font,
                        size,
                        bold,
                        italic,
                        underline: false,
                        color: None,
                        strike: false,
                        background: None,
                        script: Default::default(),
                    }],
                    style,
                    notes: Vec::new(),
                    images: Vec::new(),
                    master: None,
                    fields: Vec::new(),
                    hidden: false,
                    tabs: Vec::new(),
                    xf: Vec::new(),
                    xm: Vec::new(),
                    map: Default::default(),
                };
                let lbx = self.para_box(&lp, width);
                let lw = lbx
                    .lines
                    .first()
                    .and_then(|l| l.carets.last())
                    .copied()
                    .unwrap_or(0.0);
                let left = para.style.indent_left;
                let x = (left + para.style.first_line).max(0.0);
                let hanging = para.style.first_line < 0.0 && x + lw <= left + 0.01;
                let start = if hanging { left } else { x + lw + size * 0.25 };
                para.style.first_line = start - left;
                label = Some((lp.text, lbx, x));
            }
            let bx = self.para_box(&para, width);
            out.push(NoteItem { para, bx, label });
        }
        out
    }

    /// Height of a note laid out in the note area at `width`.
    fn note_height(&mut self, n: &crate::input::Note, width: f32) -> f32 {
        self.note_items(n, width).iter().map(NoteItem::height).sum()
    }

    /// Place notes one under the other from page y `top`: their lines (the
    /// citation as a line of its own, so its text is in `texts`). Each note
    /// comes with the flat index of the paragraph that cites it and its
    /// place among that paragraph's notes: line IDs are `fn:{para}.{k}.{n}`
    /// (the `n`-th paragraph of the note), so a view can tell which note a
    /// line belongs to.
    fn place_notes(&mut self, notes: &[NoteRef], spec: &PageSpec, top: f32, out: &mut Furniture) {
        use crate::FURNITURE;
        let fs = PageSpec {
            top: 0.0,
            header: 0.0,
            ..*spec
        };
        let mut y = top;
        for &(flat, k, n) in notes {
            for (pi, it) in self
                .note_items(n, spec.body_width())
                .into_iter()
                .enumerate()
            {
                let id = format!("fn:{flat}.{k}.{pi}");
                // The note's paragraphs have flat indices of their own, after
                // the body's: the caret can be in them.
                let own = self
                    .note_flats
                    .get(&(flat, k))
                    .map_or(FURNITURE, |first| first + pi);
                y += it.bx.space_before;
                if let (Some((text, lbx, x)), Some(l)) = (&it.label, it.bx.lines.first())
                    && let Some(ll) = lbx.lines.first()
                {
                    let mut line = line_at(ll, &fs, y, FURNITURE, &id, *x);
                    // Stand on the first line's baseline.
                    line.baseline = fs.body_top() + y + l.baseline;
                    out.lines.push(line);
                    out.texts.push(text.clone());
                }
                for l in &it.bx.lines {
                    out.lines.push(line_at(l, &fs, y, own, &id, 0.0));
                    out.texts.push(it.para.text.clone());
                    y += l.height;
                }
                y += it.bx.space_after;
            }
        }
    }

    /// The height the footnotes of a page take at its foot, with the room
    /// above them for the rule.
    fn notes_extent(&mut self, spec: &PageSpec, notes: &[NoteRef]) -> f32 {
        let height: f32 = notes
            .iter()
            .map(|&(_, _, n)| self.note_height(n, spec.body_width()))
            .sum();
        height + NOTE_SEPARATOR
    }

    /// The footnotes of a page: the rule and the notes, ending at the
    /// foot of its body.
    fn page_notes(&mut self, spec: &PageSpec, notes: &[NoteRef]) -> Furniture {
        let mut out = Furniture::default();
        if notes.is_empty() {
            return out;
        }
        let height: f32 = notes
            .iter()
            .map(|&(_, _, n)| self.note_height(n, spec.body_width()))
            .sum();
        let foot = spec.height - spec.bottom - spec.footer;
        let top = foot - height - NOTE_SEPARATOR;
        out.rule = Some(crate::Rule {
            x: spec.left,
            y: top + NOTE_RULE_GAP,
            w: spec.body_width() * 0.25,
            h: NOTE_RULE,
        });
        self.place_notes(notes, spec, top + NOTE_SEPARATOR, &mut out);
        out
    }

    /// Endnotes go after the body, on pages of their own (LibreOffice's
    /// default for a document with no endnote section): pages are added
    /// to `self.pages` here, each notes-only, in the style of the last
    /// body page.
    fn endnote_pages(&mut self, doc: &Doc, body_pages: usize) {
        self.pages.pages.truncate(body_pages);
        self.page_info.truncate(body_pages);
        // Nearly no document has endnotes: don't list its paragraphs to
        // find that out on every keystroke. (`note_flats` is kept by
        // `rebuild_pages`, which every layout runs.)
        if !doc.blocks.iter().any(|b| match b {
            Block::Para(p) => p.notes.iter().any(|n| n.endnote),
            Block::Table(t) => t
                .rows
                .iter()
                .flatten()
                .flat_map(|c| &c.paras)
                .any(|p| p.notes.iter().any(|n| n.endnote)),
        }) {
            return;
        }
        let paras = doc.paras();
        self.note_flats = doc.note_flats();
        let notes: Vec<NoteRef> = paras
            .iter()
            .enumerate()
            .flat_map(|(f, p)| p.notes.iter().enumerate().map(move |(k, n)| (f, k, n)))
            .filter(|(_, _, n)| n.endnote)
            .collect();
        if notes.is_empty() || body_pages == 0 {
            return;
        }
        let (master, _) = self
            .page_info
            .get(body_pages - 1)
            .copied()
            .unwrap_or((0, false));
        // Which notes go on which page: each note whole, in order.
        let spec0 = self
            .furniture(doc, body_pages, master, false, body_pages + 1)
            .0;
        let mut groups: Vec<Vec<NoteRef>> = vec![Vec::new()];
        let mut used = 0.0;
        for r in notes {
            let h = self.note_height(r.2, spec0.body_width());
            if used > 0.0 && used + h > spec0.body_height() + 0.01 {
                groups.push(Vec::new());
                used = 0.0;
            }
            used += h;
            groups.last_mut().expect("one group").push(r);
        }
        let total = body_pages + groups.len();
        for (k, g) in groups.iter().enumerate() {
            let page = body_pages + k;
            self.page_info.push((master, false));
            let (spec, furniture) = self.furniture(doc, page, master, false, total);
            let mut notes = Furniture::default();
            self.place_notes(g, &spec, spec.body_top(), &mut notes);
            self.pages.pages.push(Page {
                width: spec.width,
                height: spec.height,
                furniture,
                notes,
                ..Page::default()
            });
        }
    }
}

// ------------------------------------------------------------- breaking

#[derive(Clone, Copy, Debug)]
struct Item {
    /// The next line starts at this cluster.
    at: usize,
    penalty: f32,
    /// Width added at the end of the line when breaking here (a hyphen).
    width: f32,
    flagged: bool,
}

/// Set the advance of every tab in `cls` for lines broken at `breaks`
/// (`origins`: where each line starts, from the paragraph's left indent).
/// Returns whether any advance changed.
fn fit_tabs(
    cls: &mut [Cl],
    chars: &[char],
    breaks: &[(usize, bool, bool)],
    origins: &[f32],
    st: &crate::input::ParaStyle,
) -> bool {
    use crate::input::TabKind;
    let mut changed = false;
    let mut start = 0;
    for (li, &(end, ..)) in breaks.iter().enumerate() {
        let end = end.min(cls.len());
        let mut x = origins.get(li).copied().unwrap_or(0.0);
        let mut k = start;
        while k < end {
            if !cls[k].tab {
                x += cls[k].advance;
                k += 1;
                continue;
            }
            // Past the last stop of its own (or with none): the default ones.
            let stop = st
                .tab_stops
                .iter()
                .find(|t| t.pos > x + 0.01)
                .copied()
                .unwrap_or_else(|| crate::input::TabStop {
                    pos: (((x + 0.01) / st.tab_interval).floor() + 1.0) * st.tab_interval,
                    kind: TabKind::Left,
                    decimal: '.',
                    leader: None,
                });
            cls[k].leader = stop.leader;
            // The text the stop lines up: up to the next tab or the line's end.
            let mut w = 0.0;
            let mut j = k + 1;
            while j < end && !cls[j].tab {
                if stop.kind == TabKind::Decimal
                    && chars.get(cls[j].chars.start) == Some(&stop.decimal)
                {
                    break;
                }
                w += cls[j].advance;
                j += 1;
            }
            let adv = match stop.kind {
                TabKind::Left => stop.pos - x,
                TabKind::Center => stop.pos - w / 2.0 - x,
                TabKind::Right | TabKind::Decimal => stop.pos - w - x,
            }
            .max(0.0);
            if (cls[k].advance - adv).abs() > 0.001 {
                cls[k].advance = adv;
                changed = true;
            }
            x += adv;
            k += 1;
        }
        start = end;
    }
    changed
}

/// Natural width, stretch and shrink of clusters `a..b`, trailing spaces
/// excluded.
fn measure(cls: &[Cl], a: usize, b: usize) -> (f32, f32, f32) {
    let mut end = b;
    while end > a && (cls[end - 1].space || cls[end - 1].hard_break) {
        end -= 1;
    }
    let mut w = 0.0;
    let mut st = 0.0;
    let mut sh = 0.0;
    for c in &cls[a..end] {
        w += c.advance;
        if c.space {
            st += c.advance * 0.5;
            sh += c.advance / 3.0;
        }
    }
    (w, st, sh)
}

/// Where a line sits when the text goes around pictures: its left edge
/// and width (from the body's left edge), and the space above it.
#[derive(Clone, Copy, Debug)]
struct LineGeo {
    l: f32,
    avail: f32,
    pre: f32,
}

/// The room for a line spanning `y0..y1` between `left` and `right`, with
/// text going around `obs`; or, if there is too little, `Err(y)`: the
/// line goes below the picture, to `y`.
fn beside(obs: &[Obstacle], y0: f32, y1: f32, left: f32, right: f32) -> Result<(f32, f32), f32> {
    use crate::input::Wrap;
    let (mut l, mut r) = (left, right);
    let mut below: Option<f32> = None;
    for o in obs.iter().filter(|o| o.y0 < y1 && o.y1 > y0) {
        if o.x1 <= l || o.x0 >= r {
            continue;
        }
        let lp = (o.x0 - l).max(0.0);
        let rp = (r - o.x1).max(0.0);
        let left_side = match o.wrap {
            Wrap::Left => true,
            Wrap::Right => false,
            _ => lp >= rp,
        };
        let (room, new) = if left_side {
            (lp, (l, l + lp))
        } else {
            (rp, (r - rp, r))
        };
        if room < MIN_BESIDE {
            below = Some(below.map_or(o.y1, |b: f32| b.max(o.y1)));
        } else {
            (l, r) = new;
        }
    }
    match below {
        Some(y) => Err(y),
        None => Ok((l, r)),
    }
}

/// First fit. Returns (end cluster, hyphenated, hard break) per line.
fn greedy(cls: &[Cl], items: &[Item], first: f32, rest: f32) -> Vec<(usize, bool, bool)> {
    greedy_by(cls, items, &mut |li, _| if li == 0 { first } else { rest })
}

/// First fit with the width of each line given by `width_of(line index,
/// the cluster it starts at)`, called once per line, in order.
fn greedy_by(
    cls: &[Cl],
    items: &[Item],
    width_of: &mut dyn FnMut(usize, usize) -> f32,
) -> Vec<(usize, bool, bool)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut k = 0;
    while start < cls.len() {
        let width = width_of(out.len(), start);
        let mut best: Option<usize> = None;
        while k < items.len() && items[k].at <= start {
            k += 1;
        }
        let mut j = k;
        while j < items.len() {
            let it = items[j];
            let (w, _, _) = measure(cls, start, it.at);
            if w + it.width > width && best.is_some() {
                break;
            }
            best = Some(j);
            if it.penalty == f32::NEG_INFINITY {
                break;
            }
            if w + it.width > width {
                break;
            }
            j += 1;
        }
        let Some(j) = best else { break };
        let it = items[j];
        out.push((
            it.at,
            it.flagged,
            it.penalty == f32::NEG_INFINITY && it.at < cls.len(),
        ));
        start = it.at;
        k = j + 1;
    }
    if out.is_empty() {
        out.push((cls.len(), false, false));
    }
    out
}

/// Knuth–Plass total-fit line breaking (TeX's algorithm, without looseness).
fn knuth_plass(
    cls: &[Cl],
    items: &[Item],
    first: f32,
    rest: f32,
    shrink: bool,
) -> Option<Vec<(usize, bool, bool)>> {
    const TOLERANCE: f32 = 2.0;
    const LINE_PENALTY: f32 = 10.0;
    const FLAGGED: f32 = 3000.0;
    const FITNESS: f32 = 100.0;
    #[derive(Clone)]
    struct Node {
        item: Option<usize>,
        line: usize,
        fitness: u8,
        demerits: f32,
        prev: Option<usize>,
    }
    let mut nodes = vec![Node {
        item: None,
        line: 0,
        fitness: 1,
        demerits: 0.0,
        prev: None,
    }];
    let mut active: Vec<usize> = vec![0];
    for (ii, it) in items.iter().enumerate() {
        let mut new: Vec<Node> = Vec::new();
        let mut keep = Vec::with_capacity(active.len());
        for &a in &active {
            let start = nodes[a].item.map_or(0, |i| items[i].at);
            let line = nodes[a].line;
            let width = if line == 0 { first } else { rest };
            let last = it.penalty == f32::NEG_INFINITY && it.at == cls.len();
            let (w, st, sh) = measure(cls, start, it.at);
            let sh = if shrink { sh } else { 0.0 };
            let w = w + it.width;
            let ratio = if w < width {
                if last {
                    0.0
                } else if st > 0.0 {
                    (width - w) / st
                } else {
                    f32::INFINITY
                }
            } else if w > width {
                if sh > 0.0 {
                    (width - w) / sh
                } else {
                    f32::NEG_INFINITY
                }
            } else {
                0.0
            };
            if ratio < -1.0 || it.penalty == f32::NEG_INFINITY {
                // Too long (deactivate), or a forced break ends every line.
            } else {
                keep.push(a);
            }
            if (-1.0..=TOLERANCE).contains(&ratio) || (ratio > TOLERANCE && last) {
                let ratio = ratio.min(TOLERANCE);
                let badness = 100.0 * ratio.abs().powi(3);
                let pen = if it.penalty.is_finite() {
                    it.penalty
                } else {
                    0.0
                };
                let mut d = (LINE_PENALTY + badness).powi(2);
                if pen > 0.0 {
                    d += pen * pen;
                }
                let fitness = if ratio < -0.5 {
                    0
                } else if ratio <= 0.5 {
                    1
                } else if ratio <= 1.0 {
                    2
                } else {
                    3
                };
                if it.flagged
                    && let Some(pi) = nodes[a].item
                    && items[pi].flagged
                {
                    d += FLAGGED;
                }
                if (i32::from(fitness) - i32::from(nodes[a].fitness)).abs() > 1 {
                    d += FITNESS;
                }
                let total = nodes[a].demerits + d;
                match new.iter_mut().find(|n| n.fitness == fitness) {
                    Some(n) if n.demerits <= total => {}
                    Some(n) => {
                        *n = Node {
                            item: Some(ii),
                            line: line + 1,
                            fitness,
                            demerits: total,
                            prev: Some(a),
                        }
                    }
                    None => new.push(Node {
                        item: Some(ii),
                        line: line + 1,
                        fitness,
                        demerits: total,
                        prev: Some(a),
                    }),
                }
            }
        }
        active = keep;
        for n in new {
            nodes.push(n);
            active.push(nodes.len() - 1);
        }
        if active.is_empty() {
            return None;
        }
    }
    let end = active
        .iter()
        .copied()
        .filter(|&a| nodes[a].item.is_some_and(|i| items[i].at == cls.len()))
        .min_by(|a, b| nodes[*a].demerits.total_cmp(&nodes[*b].demerits))?;
    let mut out = Vec::new();
    let mut cur = Some(end);
    while let Some(c) = cur {
        if let Some(i) = nodes[c].item {
            let it = items[i];
            out.push((
                it.at,
                it.flagged,
                it.penalty == f32::NEG_INFINITY && it.at < cls.len(),
            ));
        }
        cur = nodes[c].prev;
    }
    out.reverse();
    Some(out)
}

/// What one block placed.
#[derive(Default)]
struct Placed {
    lines: Vec<(usize, Line)>,
    imgs: Vec<(usize, PlacedImage)>,
    cells: Vec<(usize, CellBox)>,
    /// A table's header rows repeated on the pages it goes on over.
    rep: Vec<(usize, Furniture)>,
}

/// A table being placed.
struct TableCx<'a> {
    doc: &'a Doc,
    b: usize,
    flat0: usize,
    tb: &'a TableBox,
    paras: &'a [&'a Para],
    header: usize,
    /// Something of the table is on a page already.
    started: bool,
    /// Where the rows start on this page (below repeated header rows).
    floor: f32,
}

/// The part of a row that goes on one page: per paragraph of the row, the
/// y of its first line here (within the part) and how many of its lines
/// go here.
struct RowPart {
    ys: Vec<f32>,
    take: Vec<usize>,
    h: f32,
    /// Nothing of the row is left for another page.
    done: bool,
}

impl RowPart {
    fn whole(row: &RowBox) -> RowPart {
        RowPart {
            ys: row.paras.iter().map(|p| p.y).collect(),
            take: row.paras.iter().map(|p| p.bx.lines.len()).collect(),
            h: row.h,
            done: true,
        }
    }

    /// As much of the row, from line `from[i]` of each paragraph, as fits in
    /// `avail` points (padding included): in each cell the paragraphs and
    /// lines go on in order until one doesn't fit; widows and orphans
    /// hold. `force`: at least one line in each cell, whatever the room.
    fn split(row: &RowBox, from: &[usize], avail: f32, force: bool) -> RowPart {
        let nc = row.pads.len();
        let mut cursor: Vec<f32> = row.pads.iter().map(|p| p.0).collect();
        let mut blocked = vec![false; nc];
        let mut started = vec![false; nc];
        let mut ys = vec![0.0f32; row.paras.len()];
        let mut take = vec![0usize; row.paras.len()];
        for (i, rp) in row.paras.iter().enumerate() {
            let c = rp.cell;
            let bx = &rp.bx;
            let n = bx.lines.len();
            let a = from[i];
            ys[i] = cursor[c];
            if a >= n || blocked[c] {
                continue;
            }
            let fresh = a == 0;
            let pre = if fresh {
                bx.space_before + bx.lead
            } else {
                0.0
            };
            let limit = avail - row.pads[c].1;
            let top = cursor[c] + pre;
            let mut y = top;
            let mut fit = 0;
            while a + fit < n && y + bx.lines[a + fit].height <= limit + 0.01 {
                y += bx.lines[a + fit].height;
                fit += 1;
            }
            let rest = n - a;
            if fit < rest {
                if fresh && fit < bx.orphans.min(n) {
                    fit = 0;
                }
                let left = rest - fit;
                if fit > 0 && left < bx.widows {
                    let keep = fit.saturating_sub(bx.widows - left);
                    let min_here = if fresh { bx.orphans } else { 1 };
                    fit = if keep >= min_here { keep } else { 0 };
                }
            }
            if fit == 0 && force && !started[c] {
                fit = 1;
            }
            started[c] |= fit > 0;
            ys[i] = top;
            take[i] = fit;
            let end = top + bx.lines[a..a + fit].iter().map(|l| l.height).sum::<f32>();
            if fit < rest {
                blocked[c] = true;
                if fit > 0 {
                    cursor[c] = end;
                }
            } else {
                cursor[c] = end + bx.space_after;
            }
        }
        let mut h = (0..nc)
            .map(|c| cursor[c] + row.pads[c].1)
            .fold(0.0f32, f32::max);
        if !force {
            h = h.min(avail);
        }
        let done = row
            .paras
            .iter()
            .enumerate()
            .all(|(i, rp)| from[i] + take[i] >= rp.bx.lines.len());
        RowPart { ys, take, h, done }
    }
}

/// Lines (with the index in the table of their paragraph) and pictures.
type PartPlaced = (Vec<(usize, Line)>, Vec<(usize, PlacedImage)>);

/// The lines and pictures of a row part, `top` from the body's top.
/// `who(k)` gives the paragraph (flat index, id) a line belongs to, k
/// being its index in the table.
fn place_part(
    row: &RowBox,
    part: &RowPart,
    from: &[usize],
    spec: &PageSpec,
    top: f32,
    page: usize,
    who: &dyn Fn(usize) -> (usize, String),
) -> PartPlaced {
    let mut lines = Vec::new();
    let mut imgs = Vec::new();
    for (i, rp) in row.paras.iter().enumerate() {
        let take = part.take[i];
        if take == 0 {
            continue;
        }
        let (para, id) = who(rp.flat);
        let mut yy = top + part.ys[i];
        if from[i] == 0 {
            place_anchored(
                &rp.bx,
                spec,
                (spec.left + rp.x, yy - rp.bx.lead),
                page,
                (para, &id),
                &mut imgs,
            );
        }
        for l in &rp.bx.lines[from[i]..from[i] + take] {
            lines.push((rp.flat, line_at(l, spec, yy, para, &id, rp.x)));
            place_line_images(l, spec, (rp.x, yy), page, (para, &id), &mut imgs);
            yy += l.height;
        }
    }
    (lines, imgs)
}

/// A cell's box on the page, `y0` from the body's top and `h` high.
fn cell_box(c: &CellGeo, spec: &PageSpec, y0: f32, h: f32) -> CellBox {
    let [top, right, bottom, left] = c.borders.clone();
    CellBox {
        x: spec.left + c.x,
        y: spec.body_top() + y0,
        w: c.w,
        h,
        top,
        bottom,
        left,
        right,
        background: c.background.clone(),
    }
}

/// Turn a non-inline picture into a wrap obstacle on `page`, if it wraps text.
fn img_obstacle(im: &Img, spec: &PageSpec, top: f32, page: usize) -> Option<Obstacle> {
    if im.anchor == ImgAnchor::AsChar || im.float.is_some() {
        return None;
    }
    let full_width = im.chip
        && im.wrap == crate::input::Wrap::None
        && (im.anchor == ImgAnchor::Page
            || (im.anchor == ImgAnchor::Para
                && im.reserve
                && matches!(im.y, YPos::From(v) if v > 0.0)));
    if !im.wrap.beside() && !full_width {
        return None;
    }
    let dy = match im.y {
        YPos::From(v) if im.anchor == ImgAnchor::Para => v + im.margin[0],
        _ => 0.0,
    };
    let (x, y, pg) = anchor_pos(im, dy, spec, (spec.left, top), spec.body_width(), page);
    if pg != page {
        return None;
    }
    let [mt, mr, mb, ml] = im.margin;
    let (x0, x1) = if full_width {
        (-1.0, spec.body_width() + 1.0)
    } else {
        // LibreOffice keeps the margins on both sides of the frame
        // clear of text (measured: 17 pt for 0.3 cm margins each side).
        (x - spec.left - ml - mr, x + im.w - spec.left + ml + mr)
    };
    let (y0, y1) = if full_width {
        let rel_y = y - spec.body_top();
        let top_y = if rel_y <= 2.0 {
            -1.0
        } else {
            rel_y - mt.max(6.0)
        };
        (top_y, rel_y + im.h + mb.max(8.0))
    } else {
        (y - spec.body_top() - mt, y + im.h - spec.body_top() + mb)
    };
    Some(Obstacle {
        x0,
        x1,
        y0,
        y1,
        wrap: im.wrap,
    })
}

/// Page-anchored wrapping obstacles targeting `page`, active from the top of `page`.
fn page_obstacles(doc: &Doc, spec: &PageSpec, page: usize) -> Vec<Obstacle> {
    let mut out = Vec::new();
    for b in &doc.blocks {
        let Block::Para(p) = b else { continue };
        for im in &p.images {
            if im.anchor == ImgAnchor::Page
                && im.page == Some(page)
                && let Some(o) = img_obstacle(im, spec, 0.0, page)
            {
                out.push(o);
            }
        }
    }
    out
}

/// The pictures a paragraph has text go beside (`style:wrap` left, right,
/// parallel, dynamic, biggest) or break above/below, as frames from the body's
/// left edge and top, if the paragraph's text starts at `top` on `page`.
fn own_obstacles(p: &Para, spec: &PageSpec, top: f32, page: usize) -> Vec<Obstacle> {
    let mut out = Vec::new();
    for im in &p.images {
        // Page-anchored pictures with an explicit page are already loaded at page start.
        if im.anchor == ImgAnchor::Page && im.page == Some(page) {
            continue;
        }
        if let Some(o) = img_obstacle(im, spec, top, page) {
            out.push(o);
        }
    }
    out
}

impl Flow {
    /// Forget pictures the text has gone past.
    fn forget_passed(&mut self) {
        let mut keep = [None; MAX_OBS];
        let mut n = 0;
        for o in self.obs.iter().flatten() {
            if o.y1 > self.y + 0.01 {
                keep[n] = Some(*o);
                n += 1;
            }
        }
        self.obs = keep;
    }

    fn add_obstacle(&mut self, o: Obstacle) {
        if let Some(slot) = self.obs.iter_mut().find(|s| s.is_none()) {
            *slot = Some(o);
        } else if let Some(slot) = self
            .obs
            .iter_mut()
            .min_by(|a, b| a.map_or(0.0, |o| o.y1).total_cmp(&b.map_or(0.0, |o| o.y1)))
        {
            *slot = Some(o);
        }
    }
}
