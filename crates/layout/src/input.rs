// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a paginator lays out: the model with styles resolved, flattened
//! to paragraphs and simple tables. Lengths are in points.

use std::collections::BTreeMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    /// The first page's size and margins (also what a document without
    /// `formats` uses for every page).
    pub page: PageSpec,
    pub blocks: Vec<Block>,
    /// The page styles (ODF master pages), if the document has any; a
    /// paragraph naming one ([`Para::master`]) starts a new page in it.
    /// Empty: every page is `page`, without header or footer.
    #[serde(default)]
    pub formats: Vec<PageFormat>,
    /// The format of the first page, if the first paragraph names none.
    #[serde(default)]
    pub first_format: usize,
}

/// One page style: a master page with its page layout. Header and footer
/// content is laid out on every page (page furniture, not part of the
/// flat paragraph list: see [`crate::Page::furniture`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageFormat {
    pub name: String,
    /// Size and margins. `header` and `footer` are unused here: the space
    /// they take comes from their content, per page.
    pub spec: PageSpec,
    /// Left and right pages swap their side margins (`style:page-usage`
    /// "mirrored").
    #[serde(default)]
    pub mirrored: bool,
    /// The format of the page after this one's last (`style:next-style-name`),
    /// by name; none: the same.
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub header: Area,
    #[serde(default)]
    pub footer: Area,
}

/// A header or footer: the space it needs at least and between it and the
/// body, and its content on first, left and other pages.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    /// `fo:min-height` of the content area.
    #[serde(default)]
    pub min: f32,
    /// Spacing between the area and the body.
    #[serde(default)]
    pub gap: f32,
    /// Right (and, where there is no left, all) pages.
    #[serde(default)]
    pub normal: Content,
    #[serde(default)]
    pub left: Content,
    #[serde(default)]
    pub first: Content,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Content {
    /// The master page has no such element: the next variant applies.
    #[default]
    Absent,
    /// `style:display="false"`: no header or footer on these pages.
    Hidden,
    Blocks(Vec<Block>),
}

impl Area {
    /// The content for a page: first page, then left page, then the rest.
    pub fn pick(&self, first: bool, left: bool) -> Option<&[Block]> {
        self.pick_at(first, left).map(|(_, b)| b)
    }

    /// [`Area::pick`] with the variant it came from: 0 normal, 1 left, 2
    /// first (the order of [`Doc::hf_paras`]).
    pub fn pick_at(&self, first: bool, left: bool) -> Option<(usize, &[Block])> {
        fn one(c: &Content) -> Option<Option<&[Block]>> {
            match c {
                Content::Blocks(b) => Some(Some(b.as_slice())),
                Content::Hidden => Some(None),
                Content::Absent => None,
            }
        }
        if first && let Some(r) = one(&self.first) {
            return r.map(|b| (2, b));
        }
        if left && let Some(r) = one(&self.left) {
            return r.map(|b| (1, b));
        }
        one(&self.normal).flatten().map(|b| (0, b))
    }

    /// The content of variant `v` (0 normal, 1 left, 2 first).
    pub fn variant(&self, v: usize) -> &Content {
        match v {
            0 => &self.normal,
            1 => &self.left,
            _ => &self.first,
        }
    }

    fn variant_mut(&mut self, v: usize) -> &mut Content {
        match v {
            0 => &mut self.normal,
            1 => &mut self.left,
            _ => &mut self.first,
        }
    }

    /// Some variant shows a page count.
    pub fn uses_page_count(&self) -> bool {
        [&self.normal, &self.left, &self.first]
            .iter()
            .any(|c| match c {
                Content::Blocks(b) => b.iter().any(|b| match b {
                    Block::Para(p) => p.has_count(),
                    Block::Table(t) => t
                        .rows
                        .iter()
                        .flatten()
                        .any(|c| c.paras.iter().any(Para::has_count)),
                }),
                _ => false,
            })
    }
}

/// A field whose text the document works out: a caption's number
/// (`text:sequence`) or a cross-reference.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct XField {
    /// Where its text is in the paragraph's text, in characters.
    pub at: usize,
    pub len: usize,
    pub kind: XKind,
    /// The text the file cached.
    #[serde(default)]
    pub cached: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum XKind {
    /// `text:sequence`: the `n`th of its `name`; `num_format` is
    /// `style:num-format`; `set` is a value the formula sets (`ooow:Name=5`).
    Seq {
        name: String,
        ref_name: String,
        num_format: String,
        set: Option<i64>,
    },
    /// A reference to a sequence, bookmark or note, shown as `format`.
    Ref {
        what: XWhat,
        target: String,
        format: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum XWhat {
    Seq,
    Bookmark,
    Note,
}

/// A bookmark: a point (`end == at`) or a range of the paragraph's text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct XMark {
    pub name: String,
    pub at: usize,
    pub end: usize,
}

/// A field in a header or footer whose text depends on the page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageField {
    /// Where its cached text is in the paragraph's text, in characters.
    pub at: usize,
    pub len: usize,
    pub kind: PageFieldKind,
    /// `style:num-format`: "1", "a", "A", "i", "I".
    pub format: String,
    /// `text:select-page` previous (-1) or next (1), plus `text:page-adjust`.
    pub offset: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageFieldKind {
    Number,
    Count,
}

/// The smallest and largest page a file may ask for, in points (an inch
/// to two hundred inches), and the least room it must leave for the body.
pub const MIN_PAGE: f32 = 72.0;
pub const MAX_PAGE: f32 = 14400.0;
pub const MIN_BODY: f32 = 72.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageSpec {
    pub width: f32,
    pub height: f32,
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
    /// Space reserved for the page header and footer (content plus their
    /// spacing), taken from the body.
    #[serde(default)]
    pub header: f32,
    #[serde(default)]
    pub footer: f32,
}

impl PageSpec {
    pub fn a4() -> Self {
        let cm = 72.0 / 2.54;
        PageSpec {
            width: 21.0 * cm,
            height: 29.7 * cm,
            top: 2.0 * cm,
            bottom: 2.0 * cm,
            left: 2.0 * cm,
            right: 2.0 * cm,
            header: 0.0,
            footer: 0.0,
        }
    }

    pub fn body_width(&self) -> f32 {
        self.width - self.left - self.right
    }

    pub fn body_height(&self) -> f32 {
        self.height - self.top - self.bottom - self.header - self.footer
    }

    /// The spec with a size and margins a document can be laid out in: a
    /// page file claims whatever it likes, and a body of no width or height
    /// makes one line per page, so a hostile file could ask for millions of
    /// pages. The size is kept within [`MIN_PAGE`] and [`MAX_PAGE`] (a
    /// non-number becomes A4's), negative margins become none, and margins
    /// that leave less than [`MIN_BODY`] are scaled down to leave that.
    /// Nothing a real document has is touched.
    pub fn sanitised(mut self) -> PageSpec {
        let a4 = PageSpec::a4();
        let size = |v: f32, d: f32| {
            if v.is_finite() {
                v.clamp(MIN_PAGE, MAX_PAGE)
            } else {
                d
            }
        };
        self.width = size(self.width, a4.width);
        self.height = size(self.height, a4.height);
        let margin = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let fit = |a: f32, b: f32, room: f32| {
            let (a, b) = (margin(a), margin(b));
            let keep = room - MIN_BODY.min(room / 2.0);
            if a + b > keep {
                let k = keep / (a + b);
                (a * k, b * k)
            } else {
                (a, b)
            }
        };
        (self.left, self.right) = fit(self.left, self.right, self.width);
        (self.top, self.bottom) = fit(self.top, self.bottom, self.height);
        self
    }

    /// Top of the body area.
    pub fn body_top(&self) -> f32 {
        self.top + self.header
    }
}

// A paragraph is by far the commonest block: boxing it would only add a hop.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Para(Para),
    Table(Table),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Para {
    pub id: String,
    pub text: String,
    /// Character style runs, contiguous, covering the whole text.
    pub spans: Vec<Span>,
    pub style: ParaStyle,
    /// Footnotes and endnotes cited in this paragraph: the citation's
    /// character offset and the note's paragraphs (laid out at the foot of
    /// the page, or after the body, as [`crate::Page::notes`]).
    #[serde(default)]
    pub notes: Vec<Note>,
    /// Pictures anchored in this paragraph (see [`Img`]).
    #[serde(default)]
    pub images: Vec<Img>,
    /// The page style this paragraph starts a new page in
    /// (`style:master-page-name`), by name.
    #[serde(default)]
    pub master: Option<String>,
    /// Page number and page count fields (header and footer paragraphs).
    #[serde(default)]
    pub fields: Vec<PageField>,
    /// Not shown (`text:display="none"` in the paragraph's text properties,
    /// all of its text in hidden spans, or inside a hidden section): it
    /// stays in the document but takes no room and has no lines.
    #[serde(default)]
    pub hidden: bool,
    /// Where the text holds a tab (`text:tab`): character offsets. The text
    /// has a space there.
    #[serde(default)]
    pub tabs: Vec<usize>,
    /// Derived fields in the text (caption numbers, cross-references), left
    /// to right: their text is worked out for the whole document by
    /// [`crate::xref`], not stored.
    #[serde(default)]
    pub xf: Vec<XField>,
    /// Bookmarks in the text (the targets of references), by character offset.
    #[serde(default)]
    pub xm: Vec<XMark>,
    /// How the text lines up with the paragraph's positions in the
    /// document store (see [`ParaMap`]). Not part of the layout.
    #[serde(skip)]
    pub map: ParaMap,
}

/// How a paragraph's layout text lines up with its positions in the CRDT
/// (`skriv-crdt`), where every inline object is one position however much
/// text it shows: a field shows its value, a footnote its citation, a run
/// of spaces (`text:s`) its spaces, and a bookmark, frame or comment
/// nothing at all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParaMap {
    pub segs: Vec<Seg>,
    /// The list label and list indent the paragraph had where it was built
    /// (they depend on its neighbours, not on itself).
    pub label: Option<String>,
    pub list_indent: f32,
    /// What the paragraph's content leaves out (a comment, a frame we
    /// can't draw), so an edit inside it can keep the document's count.
    pub omitted: Omissions,
}

/// A stretch of a paragraph: `text` characters of layout text that are
/// `text` positions of plain text, or one inline object (`atom`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seg {
    pub text: usize,
    pub atom: bool,
}

/// Where an offset inside an inline object goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snap {
    Before,
    After,
}

impl ParaMap {
    /// The CRDT position for layout offset `off`. At a boundary with
    /// invisible objects (bookmarks, frames), `skip` puts the position after
    /// them rather than before. Inside an object that shows text, `inside`
    /// says which side of it.
    pub fn to_pos(&self, off: usize, skip: bool, inside: Snap) -> usize {
        let (mut l, mut c) = (0usize, 0usize);
        for s in &self.segs {
            if s.atom {
                if s.text == 0 {
                    if off == l && !skip {
                        return c;
                    }
                } else {
                    if off <= l {
                        return c;
                    }
                    if off < l + s.text {
                        return c + usize::from(inside == Snap::After);
                    }
                    l += s.text;
                }
                c += 1;
            } else {
                if off < l + s.text || (off == l + s.text && !skip) {
                    return c + off.saturating_sub(l);
                }
                l += s.text;
                c += s.text;
            }
        }
        c
    }

    /// The layout offset of CRDT position `pos`.
    pub fn to_offset(&self, pos: usize) -> usize {
        let (mut l, mut c) = (0usize, 0usize);
        for s in &self.segs {
            if pos <= c {
                return l;
            }
            if !s.atom && pos <= c + s.text {
                return l + pos - c;
            }
            l += s.text;
            c += if s.atom { 1 } else { s.text };
        }
        l
    }

    /// Positions in the CRDT.
    pub fn len(&self) -> usize {
        self.segs
            .iter()
            .map(|s| if s.atom { 1 } else { s.text })
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }

    fn push(&mut self, text: usize, atom: bool) {
        if !atom {
            if text == 0 {
                return;
            }
            if let Some(last) = self.segs.last_mut()
                && !last.atom
            {
                last.text += text;
                return;
            }
        }
        self.segs.push(Seg { text, atom });
    }

    pub fn text(&mut self, n: usize) {
        self.push(n, false);
    }

    pub fn atom(&mut self, n: usize) {
        self.push(n, true);
    }
}

/// How a picture is anchored (`text:anchor-type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImgAnchor {
    /// In the line, like a character (`as-char`).
    AsChar,
    /// At its paragraph (`paragraph` and `char`).
    Para,
    /// At a place on the page (`page`).
    Page,
}

/// Where a picture sits across.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum XPos {
    From(f32),
    Center,
    End,
}

/// Where a picture sits down.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum YPos {
    From(f32),
    Middle,
    End,
}

/// `style:wrap` of a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wrap {
    /// No text beside it: the text goes above and below (also what a
    /// frame that names nothing does).
    #[default]
    None,
    /// Text on the left of the frame only.
    Left,
    /// Text on the right of the frame only.
    Right,
    /// Text on both sides.
    Parallel,
    /// Text on the sides with room (LibreOffice's "optimal").
    Dynamic,
    /// Text on the wider side only.
    Biggest,
    /// The text runs through it.
    RunThrough,
}

impl Wrap {
    /// Text is set beside the frame (rather than above and below it, or
    /// through it).
    pub fn beside(self) -> bool {
        matches!(
            self,
            Wrap::Left | Wrap::Right | Wrap::Parallel | Wrap::Dynamic | Wrap::Biggest
        )
    }
}

/// The room kept clear around a picture the text goes round, which skriv
/// puts on (0.3 cm, as LibreOffice does by default), in points.
pub const WRAP_MARGIN: f32 = 8.5;

/// A float rule, as in LaTeX's `[ht]` and `[hb]`: the picture sits at its
/// anchor paragraph, and if it does not fit on the page there it goes to
/// the top (`Ht`) or the bottom (`Hb`) of the next page while the text
/// goes on filling this one. Kept in the frame as `skriv:float="ht"` or
/// `"hb"`; the placement is worked out by the layout every time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Float {
    /// Here, else at the top of the next page (`ht`).
    Ht,
    /// Here, else at the bottom of the next page (`hb`).
    Hb,
}

/// A picture (`draw:frame` around a `draw:image`), sized and positioned in
/// points. An `AsChar` picture is one U+FFFC in the paragraph's text, at
/// `at`; the others take no text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Img {
    pub anchor: ImgAnchor,
    /// `AsChar`: the offset of its U+FFFC in the text.
    pub at: usize,
    pub w: f32,
    pub h: f32,
    /// Across: from the body's left edge (the page's if `x_page`).
    pub x: XPos,
    pub x_page: bool,
    /// Down: from the top of the paragraph (`Para`), or of the body area
    /// (the page if `y_page`) for `Page`.
    pub y: YPos,
    pub y_page: bool,
    /// `Para` only: the text starts below the picture (what text does in
    /// headers, notes and table cells, where it never wraps around a
    /// picture, and in the body for a picture that doesn't wrap beside).
    pub reserve: bool,
    /// `style:wrap`: how text goes around the picture. In the body,
    /// `Left`, `Right`, `Parallel`, `Dynamic` and `Biggest` put the text
    /// beside it (rectangular wrap) instead of below.
    #[serde(default)]
    pub wrap: Wrap,
    /// Space kept clear around the frame (`fo:margin-*`): top, right,
    /// bottom, left, in points.
    #[serde(default)]
    pub margin: [f32; 4],
    /// `Page` only: the page (from 0) the picture is fixed to, if it
    /// names one.
    #[serde(default)]
    pub page: Option<usize>,
    pub href: String,
    pub alt: String,
    /// Which of the paragraph's pictures this is: its place among the
    /// frames holding a `draw:image`, in document order (the editor finds
    /// the frame's object by it, also for one the layout can't draw).
    #[serde(default)]
    pub ord: usize,
    /// A float rule: the picture is placed by it, not by `y`, `x_page`,
    /// `wrap` (see [`Float`]). Such a picture is full width, centred, with
    /// the text above and below.
    #[serde(default)]
    pub float: Option<Float>,
    /// The anchor is a character in the text (a zero-width U+FFFC at
    /// `at`), shown as a chip on screen. Set for pictures that have a
    /// float rule.
    #[serde(default)]
    pub chip: bool,
    /// Drawn over the text (`style:run-through="foreground"`), not under it.
    #[serde(default)]
    pub front: bool,
    /// What names the picture across the document: the frame's `skriv:id`,
    /// or (a picture of a file) its part and name. Two anchors with one key
    /// are one picture (see [`Img::hide`]).
    #[serde(default)]
    pub key: String,
    /// A second anchor of a picture that is anchored more than once (two
    /// co-editors moved it at once): drawn as nothing.
    #[serde(default)]
    pub hidden: bool,
    /// How the picture is turned and trimmed. `w` and `h` are then the
    /// bounding box of the turned picture (what the text goes round); the
    /// picture's own size is in `look`.
    #[serde(default)]
    pub look: Look,
}

/// Rotation and crop of a picture (see [`Img::look`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// Degrees clockwise, 0 to 360 (0 = not turned).
    #[serde(default)]
    pub rot: f32,
    /// The picture's own (unturned) size in points; 0 when `rot` is 0.
    #[serde(default)]
    pub pw: f32,
    #[serde(default)]
    pub ph: f32,
    /// What is cut off the picture, if anything.
    #[serde(default)]
    pub clip: Option<Clip>,
    /// A text box or a drawn shape instead of a picture (`href` is empty).
    #[serde(default)]
    pub boxed: Option<Box<Boxed>>,
    /// Visual frame style preset (`"shadow"`, `"elevated"`, `"rounded"`, `"card"`, `"frame"`).
    #[serde(default)]
    pub style: Option<String>,
    /// Its text, laid out (filled in by the layout once the box is on a page).
    #[serde(default)]
    pub inner: Option<Box<Inner>>,
}

/// The look of a text box or shape: its outline, fill and text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Boxed {
    pub kind: ShapeKind,
    /// CSS colour of the fill, if it has one.
    pub fill: Option<String>,
    /// CSS colour of the outline and its width in points, if it has one.
    pub stroke: Option<String>,
    pub stroke_w: f32,
    /// Space between the outline and the text: top, right, bottom, left.
    pub pad: [f32; 4],
    /// The box's text, laid out in the width inside the padding.
    pub paras: Vec<Para>,
    /// The text is held by the document store, so the caret can be in it:
    /// its paragraphs have flat indices after the notes' (see
    /// [`Doc::box_paras`]).
    #[serde(default)]
    pub live: bool,
    /// A captioned picture: the picture is part of the frame, `h` points high
    /// (`Img::href` is its part), at the top with the text below it, or at the
    /// foot with the text above it.
    #[serde(default)]
    pub pic: Option<CapPic>,
}

/// The picture of a captioned frame (see [`Boxed::pic`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CapPic {
    pub h: f32,
    /// The caption's text is above the picture.
    pub above: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ShapeKind {
    Rect,
    RoundRect,
    Ellipse,
    /// From the first corner of the box to the opposite one: `true` when it
    /// runs from the bottom left to the top right.
    Line(bool),
    /// Something we do not draw: a light dashed box where it is.
    Placeholder,
}

/// The lines of a box's text, relative to the box's top left corner (points).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Inner {
    pub lines: Vec<crate::Line>,
    /// For each line, the text of its paragraph.
    pub texts: Vec<String>,
    /// For each line, the index of its paragraph in the box.
    #[serde(default)]
    pub ix: Vec<usize>,
}

/// What is trimmed off a picture's edges: top, right, bottom, left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Clip {
    /// Fractions of the picture's own width and height (skriv's `skriv:crop`,
    /// and DOCX's `a:srcRect`).
    Frac([f32; 4]),
    /// Lengths in points on the picture at its natural size (ODF's
    /// `fo:clip`): turned into fractions where the picture's size is known.
    Len([f32; 4]),
}

impl Look {
    /// The size of the box a `w` by `h` picture turned `rot` degrees fills.
    pub fn bounds(rot: f32, w: f32, h: f32) -> (f32, f32) {
        let a = rot.to_radians();
        let (s, c) = (a.sin().abs(), a.cos().abs());
        // A quarter turn is exact, not 6e-8 off.
        let (s, c) = if s < 1e-6 {
            (0.0, 1.0)
        } else if c < 1e-6 {
            (1.0, 0.0)
        } else {
            (s, c)
        };
        (w * c + h * s, w * s + h * c)
    }
}

impl Img {
    /// The picture is one character of the paragraph's text, at `at`.
    pub fn in_text(&self) -> bool {
        self.anchor == ImgAnchor::AsChar || self.chip
    }

    /// Make this anchor draw as nothing: a zero-width character in the text
    /// that takes no room and shows no picture. Its character stays in the
    /// text, so offsets and the CRDT positions behind them do not move.
    pub fn hide(&mut self) {
        self.anchor = ImgAnchor::Para;
        self.chip = true;
        self.float = None;
        self.reserve = false;
        self.wrap = Wrap::RunThrough;
        self.front = false;
        self.w = 0.0;
        self.h = 0.0;
        self.margin = [0.0; 4];
        self.hidden = true;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// Where the citation sits in the paragraph's text (characters).
    pub at: usize,
    /// The citation shown ("1", "iv", "*"): the note's number in the
    /// document's sequence (see [`crate::from_model::note_labels`]), or the
    /// stored citation where it isn't numbered automatically.
    #[serde(default)]
    pub label: String,
    /// A citation of its own (`text:label`, "*"): not numbered, and not
    /// counted in the sequence.
    #[serde(default)]
    pub custom: bool,
    /// `text:id`: what the note is called in the file.
    #[serde(default)]
    pub id: String,
    /// An endnote: collected after the body instead of at the page's foot.
    #[serde(default)]
    pub endnote: bool,
    /// The note's paragraphs, built as the body's are: their own styles
    /// and character formatting.
    pub paras: Vec<Para>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub range: Range<usize>,
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    /// Text colour as `#rrggbb`; none is the automatic colour.
    #[serde(default)]
    pub color: Option<String>,
    /// Struck through.
    #[serde(default)]
    pub strike: bool,
    /// Background (highlight) colour as `#rrggbb`; none is no background.
    #[serde(default)]
    pub background: Option<String>,
    /// Raised or lowered, and smaller (superscript, subscript).
    #[serde(default)]
    pub script: Script,
}

/// Where a span sits against the baseline (`style:text-position`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Script {
    #[default]
    Normal,
    /// `raise` is a share of the font size (negative: lowered), `scale`
    /// the share of the size the text is drawn at.
    Shift { raise: f32, scale: f32 },
}

impl Script {
    /// The size the text is drawn at, for a nominal `size`.
    pub fn size(self, size: f32) -> f32 {
        match self {
            Script::Normal => size,
            Script::Shift { scale, .. } => size * scale,
        }
    }

    /// How far the baseline moves up, in points, for a nominal `size`.
    pub fn raise(self, size: f32) -> f32 {
        match self {
            Script::Normal => 0.0,
            Script::Shift { raise, .. } => size * raise,
        }
    }
}

/// A tab stop (`style:tab-stop`), position in points from the paragraph's
/// left indent.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabStop {
    pub pos: f32,
    pub kind: TabKind,
    /// The character a decimal stop lines up on.
    pub decimal: char,
    /// What fills the space the tab leaves (a dot leader in a table of
    /// contents): the view draws it between the text and the stop.
    #[serde(default)]
    pub leader: Option<char>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabKind {
    Left,
    Center,
    Right,
    Decimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Align {
    Start,
    Center,
    End,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LineHeight {
    /// A multiple of the font's natural line height (1.0 = single).
    Proportional(f32),
    Exact(f32),
    AtLeast(f32),
}

/// LibreOffice's default: 1.25 cm.
pub const DEFAULT_TAB: f32 = 1.25 / 2.54 * 72.0;

fn default_tab() -> f32 {
    DEFAULT_TAB
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParaStyle {
    pub align: Align,
    pub space_before: f32,
    pub space_after: f32,
    pub indent_left: f32,
    pub indent_right: f32,
    pub first_line: f32,
    pub line_height: LineHeight,
    pub keep_with_next: bool,
    pub page_break_before: bool,
    /// Tab stops, by position, from the left indent.
    #[serde(default)]
    pub tab_stops: Vec<TabStop>,
    /// The distance between default tab stops, after the last explicit one.
    #[serde(default = "default_tab")]
    pub tab_interval: f32,
    pub widows: u8,
    pub orphans: u8,
    pub hyphenate: bool,
    pub heading: Option<u8>,
    /// A list label drawn in the indent before the first line ("1.", "•").
    pub label: Option<String>,
    /// The default character style (used for empty paragraphs and labels).
    pub font: String,
    pub size: f32,
    /// The language hyphenation patterns to use.
    #[serde(default)]
    pub lang: HyphLang,
}

/// Which hyphenation patterns a paragraph gets, from its `fo:language`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HyphLang {
    /// No language set: Danish, as this is a Danish word processor first.
    #[default]
    Unset,
    Danish,
    English,
    /// A language we have no patterns for (or none, `zxx`): no hyphens,
    /// rather than wrong ones.
    Other,
}

impl HyphLang {
    /// From an ODF language code (`da`, `en`, `und`, …).
    pub fn from_code(code: Option<&str>) -> HyphLang {
        match code.map(str::to_ascii_lowercase).as_deref() {
            None | Some("") | Some("und") => HyphLang::Unset,
            Some("da") => HyphLang::Danish,
            Some("en") => HyphLang::English,
            Some(_) => HyphLang::Other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub id: String,
    /// The page style the table starts a new page in (`style:master-page-name`
    /// on the table's style), by name.
    #[serde(default)]
    pub master: Option<String>,
    pub cols: Vec<f32>,
    pub rows: Vec<Vec<Cell>>,
    /// Rows at the top that repeat on every page the table continues on
    /// (`table:table-header-rows`).
    #[serde(default)]
    pub header_rows: usize,
    /// The table's style says it may not break between rows
    /// (`style:may-break-between-rows="false"`): it moves to the next page
    /// whole, if it fits on one.
    #[serde(default)]
    pub no_split: bool,
    /// Per row, `fo:keep-together="always"` on its style: the row isn't
    /// split over two pages (empty: none is).
    #[serde(default)]
    pub keep_rows: Vec<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub paras: Vec<Para>,
    pub colspan: usize,
    /// Rows the cell spans (0 and 1 both mean one).
    #[serde(default)]
    pub rowspan: usize,
    /// The grid column the cell starts in, where the row has cells covered
    /// by a cell above (row spans); none: right after the previous cell.
    #[serde(default)]
    pub col: Option<usize>,
    /// Content inset: top, right, bottom, left.
    #[serde(default)]
    pub padding: [f32; 4],
    /// Borders: top, right, bottom, left.
    #[serde(default)]
    pub borders: [Option<Border>; 4],
    /// Background colour as `#rrggbb`.
    #[serde(default)]
    pub background: Option<String>,
}

/// A cell border (also the shape layout hands to views: [`crate::CellBox`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Border {
    /// Width in points.
    pub width: f32,
    /// `#rrggbb`.
    pub color: String,
    /// ODF's `solid`, `dotted`, `dashed`, `double`, ...
    pub style: String,
}

impl Para {
    fn has_count(&self) -> bool {
        self.fields.iter().any(|f| f.kind == PageFieldKind::Count)
    }

    /// This paragraph on page `page` (from 0) of `total`: page fields
    /// replaced by their values.
    pub fn on_page(&self, page: usize, total: usize) -> Para {
        let mut p = self.clone();
        p.fields.clear();
        for f in self.fields.iter().rev() {
            let n = match f.kind {
                PageFieldKind::Number => (page as i64 + 1 + i64::from(f.offset)).max(0) as usize,
                PageFieldKind::Count => total,
            };
            p.replace(f.at, f.len, &number_text(n, &f.format));
        }
        p
    }

    /// The fields of this paragraph, left to right, with the text each
    /// shows on page `page` (from 0) of `total`.
    fn shown_fields(&self, page: usize, total: usize) -> Vec<(usize, usize, usize)> {
        let mut v: Vec<(usize, usize, usize)> = self
            .fields
            .iter()
            .map(|f| {
                let n = match f.kind {
                    PageFieldKind::Number => {
                        (page as i64 + 1 + i64::from(f.offset)).max(0) as usize
                    }
                    PageFieldKind::Count => total,
                };
                (f.at, f.len, number_text(n, &f.format).chars().count())
            })
            .collect();
        v.sort_unstable();
        v
    }

    /// Offset `o` in this paragraph's text (the cached one) as it is in
    /// [`Para::on_page`]'s text.
    pub fn shown_offset(&self, o: usize, page: usize, total: usize) -> usize {
        let mut delta = 0i64;
        for (at, len, new) in self.shown_fields(page, total) {
            if o <= at {
                break;
            }
            if o >= at + len {
                delta += new as i64 - len as i64;
            } else {
                return (at as i64 + delta) as usize + (o - at).min(new);
            }
        }
        (o as i64 + delta).max(0) as usize
    }

    /// The reverse of [`Para::shown_offset`]: an offset in the text as it
    /// is on a page, in the cached text (inside a field: its start or its
    /// end, whichever is nearer).
    pub fn cached_offset(&self, shown: usize, page: usize, total: usize) -> usize {
        let mut delta = 0i64;
        for (at, len, new) in self.shown_fields(page, total) {
            let start = at as i64 + delta;
            let end = start + new as i64;
            let s = shown as i64;
            if s <= start {
                break;
            }
            if s >= end {
                delta += new as i64 - len as i64;
            } else if (s - start) * 2 < new as i64 {
                return at;
            } else {
                return at + len;
            }
        }
        (shown as i64 - delta).max(0) as usize
    }

    /// Replace `len` characters at `at` with `with`, keeping spans, pictures
    /// and notes in step: the new text takes the style of what was there.
    fn replace(&mut self, at: usize, len: usize, with: &str) {
        let new = with.chars().count();
        let byte = |t: &str, c: usize| t.char_indices().nth(c).map_or(t.len(), |(b, _)| b);
        let (b0, b1) = (byte(&self.text, at), byte(&self.text, at + len));
        self.text.replace_range(b0..b1, with);
        let map = |pos: usize| {
            if pos <= at {
                pos
            } else if pos >= at + len {
                pos + new - len
            } else {
                at + (pos - at).min(new)
            }
        };
        for s in &mut self.spans {
            s.range = map(s.range.start)..map(s.range.end);
        }
        // Keep the runs contiguous over the whole text.
        let total = self.text.chars().count();
        let mut end = 0;
        for s in &mut self.spans {
            s.range.start = end;
            s.range.end = s.range.end.max(end);
            end = s.range.end;
        }
        if let Some(l) = self.spans.last_mut() {
            l.range.end = total;
        }
        for i in &mut self.images {
            i.at = map(i.at);
        }
        for t in &mut self.tabs {
            *t = map(*t);
        }
        for n in &mut self.notes {
            n.at = map(n.at);
        }
    }

    pub fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    /// Type a character: it takes the style of the character before it.
    pub fn insert(&mut self, offset: usize, c: char) {
        let byte = self
            .text
            .char_indices()
            .nth(offset)
            .map_or(self.text.len(), |(b, _)| b);
        self.text.insert(byte, c);
        for t in &mut self.tabs {
            if *t >= offset {
                *t += 1;
            }
        }
        for i in &mut self.images {
            if i.in_text() && i.at >= offset {
                i.at += 1;
            }
        }
        let mut hit = false;
        for s in &mut self.spans {
            if !hit
                && (offset > s.range.start && offset <= s.range.end
                    || offset == 0 && s.range.start == 0)
            {
                s.range.end += 1;
                hit = true;
            } else if hit || s.range.start >= offset {
                s.range.start += 1;
                s.range.end += 1;
            }
        }
        // The map: the character lands in plain text.
        let mut l = 0;
        let mut done = false;
        for s in &mut self.map.segs {
            if !s.atom && offset <= l + s.text {
                s.text += 1;
                done = true;
                break;
            }
            l += s.text;
        }
        if !done {
            self.map.text(1);
        }
        if self.spans.is_empty() {
            self.spans.push(Span {
                range: 0..1,
                font: self.style.font.clone(),
                size: self.style.size,
                bold: false,
                italic: false,
                underline: false,
                color: None,
                strike: false,
                background: None,
                script: Script::Normal,
            });
        }
    }
}

/// Where a header or footer paragraph is: see [`Doc::hf_at`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HfAt {
    /// Its slot's index in [`Doc::hf_contents`].
    pub slot: usize,
    pub format: usize,
    pub footer: bool,
    /// 0 normal, 1 left, 2 first.
    pub variant: usize,
    /// The paragraph's index in the slot.
    pub index: usize,
}

impl Block {
    /// The paragraphs in this block, tables row by row (as [`Doc::paras`]).
    pub fn paras(&self) -> Vec<&Para> {
        match self {
            Block::Para(p) => vec![p],
            Block::Table(t) => t
                .rows
                .iter()
                .flatten()
                .flat_map(|c| c.paras.iter())
                .collect(),
        }
    }

    pub fn para_count(&self) -> usize {
        match self {
            Block::Para(_) => 1,
            Block::Table(t) => t.rows.iter().flatten().map(|c| c.paras.len()).sum(),
        }
    }
}

impl Doc {
    /// A picture that has more than one anchor in the body (two co-editors
    /// moved it at once) is the first anchor in document order: the later
    /// ones are hidden (see [`Img::hide`]). Every peer computes the same.
    pub fn hide_duplicate_pictures(&mut self) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut any = false;
        let mut one = |p: &mut Para| {
            for i in &mut p.images {
                if !i.key.is_empty() && !seen.insert(i.key.clone()) && !i.hidden {
                    i.hide();
                    any = true;
                }
            }
        };
        for b in &mut self.blocks {
            match b {
                Block::Para(p) => one(p),
                Block::Table(t) => {
                    for c in t.rows.iter_mut().flatten() {
                        c.paras.iter_mut().for_each(&mut one);
                    }
                }
            }
        }
        any
    }

    /// The index of the page format with this name, if there is one.
    pub fn format_named(&self, name: Option<&str>) -> Option<usize> {
        let n = name?;
        self.formats.iter().position(|f| f.name == n)
    }

    /// Every paragraph in document order, tables row by row; the index in
    /// this list is the paragraph's flat index ([`crate::Line::para`]).
    pub fn paras(&self) -> Vec<&Para> {
        let mut out = Vec::with_capacity(self.blocks.len());
        self.each_para(|_, p| out.push(p));
        out
    }

    /// The paragraph with flat index `flat` ([`Doc::all_paras`]`[flat]`),
    /// found without making the list when it is in the body.
    pub fn para_at_flat(&self, flat: usize) -> Option<&Para> {
        let mut i = 0;
        for b in &self.blocks {
            match b {
                Block::Para(p) => {
                    if i == flat {
                        return Some(p);
                    }
                    i += 1;
                }
                Block::Table(t) => {
                    let n: usize = t.rows.iter().flatten().map(|c| c.paras.len()).sum();
                    if flat < i + n {
                        return t
                            .rows
                            .iter()
                            .flatten()
                            .flat_map(|c| c.paras.iter())
                            .nth(flat - i);
                    }
                    i += n;
                }
            }
        }
        self.all_paras().get(flat).copied()
    }

    /// How many paragraphs [`Doc::all_paras`] lists.
    pub fn total_paras(&self) -> usize {
        let hf: usize = self
            .hf_contents()
            .iter()
            .map(|c| c.3.iter().map(Block::para_count).sum::<usize>())
            .sum();
        self.body_len() + self.note_para_count() + self.box_para_count() + hf
    }

    /// Call `f` with each body paragraph and its flat index, in order,
    /// without making a list of them (the lists are what an edit on a long
    /// document would otherwise make over and over).
    pub fn each_para<'a>(&'a self, mut f: impl FnMut(usize, &'a Para)) {
        let mut flat = 0;
        for b in &self.blocks {
            match b {
                Block::Para(p) => {
                    f(flat, p);
                    flat += 1;
                }
                Block::Table(t) => {
                    for c in t.rows.iter().flatten() {
                        for p in &c.paras {
                            f(flat, p);
                            flat += 1;
                        }
                    }
                }
            }
        }
    }

    /// Paragraphs in the body (not the notes').
    pub fn body_len(&self) -> usize {
        self.blocks
            .iter()
            .map(|b| match b {
                Block::Para(_) => 1,
                Block::Table(t) => t.rows.iter().flatten().map(|c| c.paras.len()).sum(),
            })
            .sum()
    }

    /// Every paragraph of every note, in the order of the citations that
    /// hold them: `(flat index of the citing paragraph, index of the note in
    /// it, index in the note, paragraph)`. Their flat indices follow the
    /// body's: the first is `body_len()`.
    pub fn note_paras(&self) -> Vec<(usize, usize, usize, &Para)> {
        let mut out = Vec::new();
        self.each_para(|f, p| {
            for (k, n) in p.notes.iter().enumerate() {
                for (j, np) in n.paras.iter().enumerate() {
                    out.push((f, k, j, np));
                }
            }
        });
        out
    }

    /// How many paragraphs [`Doc::note_paras`] lists.
    pub fn note_para_count(&self) -> usize {
        let mut n = 0;
        self.each_para(|_, p| n += p.notes.iter().map(|x| x.paras.len()).sum::<usize>());
        n
    }

    /// Every paragraph of every text box the store holds, in the order of
    /// the paragraphs that anchor them: `(flat index of the anchoring
    /// paragraph, `ord` of the box in it, index in the box, paragraph)`.
    /// Their flat indices follow the notes': the first is
    /// `body_len() + note_paras().len()`.
    pub fn box_paras(&self) -> Vec<(usize, usize, usize, &Para)> {
        let mut out = Vec::new();
        self.each_para(|f, p| {
            for im in &p.images {
                if im.hidden {
                    continue;
                }
                if let Some(b) = im.look.boxed.as_ref().filter(|b| b.live) {
                    for (j, bp) in b.paras.iter().enumerate() {
                        out.push((f, im.ord, j, bp));
                    }
                }
            }
        });
        out
    }

    /// How many paragraphs [`Doc::box_paras`] lists.
    pub fn box_para_count(&self) -> usize {
        let mut n = 0;
        self.each_para(|_, p| {
            n += p
                .images
                .iter()
                .filter(|i| !i.hidden)
                .filter_map(|i| i.look.boxed.as_ref().filter(|b| b.live))
                .map(|b| b.paras.len())
                .sum::<usize>();
        });
        n
    }

    /// The flat index of the first paragraph of each text box, by anchoring
    /// paragraph and `ord`, and the box's number among the boxes (the
    /// layout's `para` for its lines: [`crate::box_para`]).
    pub fn box_firsts(&self) -> std::collections::HashMap<(usize, usize), (usize, usize)> {
        let base = self.body_len() + self.note_para_count();
        let mut out = std::collections::HashMap::new();
        for (i, (f, ord, j, _)) in self.box_paras().into_iter().enumerate() {
            if j == 0 {
                out.insert((f, ord), (base + i, i));
            }
        }
        out
    }

    /// Where flat paragraph `flat` is, if it is a text box's: the flat index
    /// of the paragraph anchoring the box, the box's `ord` in it and the
    /// paragraph's index in the box.
    pub fn box_at(&self, flat: usize) -> Option<(usize, usize, usize)> {
        let n = flat.checked_sub(self.body_len() + self.note_para_count())?;
        self.box_paras().get(n).map(|t| (t.0, t.1, t.2))
    }

    /// The body's paragraphs, then the notes', then the text boxes', then
    /// the headers' and footers' (see [`Doc::note_paras`],
    /// [`Doc::box_paras`], [`Doc::hf_paras`]): the index in this list is the
    /// flat index the caret and editing use.
    pub fn all_paras(&self) -> Vec<&Para> {
        let (notes, boxes, hf) = (self.note_paras(), self.box_paras(), self.hf_paras());
        let mut out = Vec::with_capacity(self.body_len() + notes.len() + boxes.len() + hf.len());
        self.each_para(|_, p| out.push(p));
        out.extend(notes.into_iter().map(|n| n.3));
        out.extend(boxes.into_iter().map(|n| n.3));
        out.extend(hf);
        out
    }

    /// The header and footer content of every page format: for each format
    /// its header's normal, left and first content, then its footer's. Only
    /// content that is there (`Content::Blocks`); `(format, footer,
    /// variant, blocks)`.
    pub fn hf_contents(&self) -> Vec<(usize, bool, usize, &[Block])> {
        let mut out = Vec::new();
        for (f, fmt) in self.formats.iter().enumerate() {
            for (footer, area) in [(false, &fmt.header), (true, &fmt.footer)] {
                for v in 0..3 {
                    if let Content::Blocks(b) = area.variant(v) {
                        out.push((f, footer, v, b.as_slice()));
                    }
                }
            }
        }
        out
    }

    /// Every paragraph of the headers and footers (tables row by row), in
    /// the order of [`Doc::hf_contents`]. Their flat indices follow the
    /// notes': the first is [`Doc::hf_base`].
    pub fn hf_paras(&self) -> Vec<&Para> {
        self.hf_contents()
            .into_iter()
            .flat_map(|c| c.3.iter().flat_map(Block::paras))
            .collect()
    }

    /// The flat index of the first header or footer paragraph: after the
    /// body's and the notes'.
    pub fn hf_base(&self) -> usize {
        self.body_len() + self.note_para_count() + self.box_para_count()
    }

    /// How many header and footer paragraphs come before the content of
    /// `format`'s header (or footer) variant `variant`.
    pub fn hf_ordinal(&self, format: usize, footer: bool, variant: usize) -> usize {
        let mut n = 0;
        for (f, ft, v, blocks) in self.hf_contents() {
            if (f, ft, v) == (format, footer, variant) {
                break;
            }
            n += blocks.iter().map(|b| b.paras().len()).sum::<usize>();
        }
        n
    }

    /// Where flat paragraph `flat` is, if it is a header's or footer's.
    pub fn hf_at(&self, flat: usize) -> Option<HfAt> {
        let mut n = flat.checked_sub(self.hf_base())?;
        for (slot, (format, footer, variant, blocks)) in self.hf_contents().into_iter().enumerate()
        {
            let len: usize = blocks.iter().map(|b| b.paras().len()).sum();
            if n < len {
                return Some(HfAt {
                    slot,
                    format,
                    footer,
                    variant,
                    index: n,
                });
            }
            n -= len;
        }
        None
    }

    /// The flat indices of the first and last paragraph of header or
    /// footer slot `slot` (the `slot` of [`HfAt`]).
    pub fn hf_slot_range(&self, slot: usize) -> Option<(usize, usize)> {
        let mut at = self.hf_base();
        for (i, c) in self.hf_contents().into_iter().enumerate() {
            let len: usize = c.3.iter().map(|b| b.paras().len()).sum();
            if i == slot {
                return (len > 0).then_some((at, at + len - 1));
            }
            at += len;
        }
        None
    }

    fn hf_para_mut(&mut self, flat: usize) -> Option<&mut Para> {
        let at = self.hf_at(flat)?;
        let area = match at.footer {
            false => &mut self.formats.get_mut(at.format)?.header,
            true => &mut self.formats.get_mut(at.format)?.footer,
        };
        let Content::Blocks(blocks) = area.variant_mut(at.variant) else {
            return None;
        };
        let mut i = at.index;
        for b in blocks {
            match b {
                Block::Para(p) => {
                    if i == 0 {
                        return Some(p);
                    }
                    i -= 1;
                }
                Block::Table(t) => {
                    for p in t.rows.iter_mut().flatten().flat_map(|c| c.paras.iter_mut()) {
                        if i == 0 {
                            return Some(p);
                        }
                        i -= 1;
                    }
                }
            }
        }
        None
    }

    /// Where flat paragraph `flat` is, if it is a note's: the flat index of
    /// the paragraph citing the note, the note's index in it, and the
    /// paragraph's index in the note.
    pub fn note_at(&self, flat: usize) -> Option<(usize, usize, usize)> {
        let n = flat.checked_sub(self.body_len())?;
        self.note_paras().get(n).map(|t| (t.0, t.1, t.2))
    }

    /// The flat index of the first paragraph of each note, by citing
    /// paragraph and index.
    pub fn note_flats(&self) -> std::collections::HashMap<(usize, usize), usize> {
        let base = self.body_len();
        let mut out = std::collections::HashMap::new();
        for (i, (f, k, j, _)) in self.note_paras().into_iter().enumerate() {
            if j == 0 {
                out.insert((f, k), base + i);
            }
        }
        out
    }

    pub fn para_mut(&mut self, flat: usize) -> Option<&mut Para> {
        let body = self.body_len();
        if flat >= body {
            if flat >= self.hf_base() {
                return self.hf_para_mut(flat);
            }
            if let Some((f, k, j)) = self.note_at(flat) {
                return self.para_mut(f)?.notes.get_mut(k)?.paras.get_mut(j);
            }
            let (f, ord, j) = self.box_at(flat)?;
            let im = self.para_mut(f)?.images.iter_mut().find(|i| i.ord == ord)?;
            return im.look.boxed.as_mut()?.paras.get_mut(j);
        }
        let mut i = 0;
        for b in &mut self.blocks {
            match b {
                Block::Para(p) => {
                    if i == flat {
                        return Some(p);
                    }
                    i += 1;
                }
                Block::Table(t) => {
                    for row in &mut t.rows {
                        for c in row {
                            for p in &mut c.paras {
                                if i == flat {
                                    return Some(p);
                                }
                                i += 1;
                            }
                        }
                    }
                }
            }
        }
        None
    }

    /// Flat index of the first paragraph of each block.
    pub fn block_starts(&self) -> Vec<usize> {
        let mut out = Vec::new();
        let mut i = 0;
        for b in &self.blocks {
            out.push(i);
            i += match b {
                Block::Para(_) => 1,
                Block::Table(t) => t.rows.iter().flatten().map(|c| c.paras.len()).sum(),
            };
        }
        out
    }
}

/// A number as page-number text: `style:num-format` "1", "a", "A", "i",
/// "I" (anything else, and "", plain digits).
pub fn number_text(n: usize, format: &str) -> String {
    match format {
        "a" | "A" => {
            if n == 0 {
                return String::new();
            }
            let mut n = n;
            let mut out = Vec::new();
            while n > 0 {
                n -= 1;
                out.push(b'a' + (n % 26) as u8);
                n /= 26;
            }
            out.reverse();
            let s = String::from_utf8(out).unwrap_or_default();
            if format == "A" { s.to_uppercase() } else { s }
        }
        "i" | "I" => {
            const R: [(usize, &str); 13] = [
                (1000, "m"),
                (900, "cm"),
                (500, "d"),
                (400, "cd"),
                (100, "c"),
                (90, "xc"),
                (50, "l"),
                (40, "xl"),
                (10, "x"),
                (9, "ix"),
                (5, "v"),
                (4, "iv"),
                (1, "i"),
            ];
            let mut n = n.min(3999);
            let mut s = String::new();
            for (v, t) in R {
                while n >= v {
                    s.push_str(t);
                    n -= v;
                }
            }
            if format == "I" { s.to_uppercase() } else { s }
        }
        _ => n.to_string(),
    }
}

/// What the layout input leaves out of a document. A view shows this, so
/// nobody mistakes a gap in our layout for a gap in their file.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Omissions {
    /// Frames holding an image we can't draw (linked, or no size).
    pub images: usize,
    /// Frames holding text, and other frames.
    pub frames: usize,
    pub comments: usize,
    /// The document records tracked changes (deleted text is not shown).
    pub tracked_changes: bool,
    /// Footnotes and endnotes the model could not read (kept verbatim): the
    /// text is shown as one plain paragraph.
    pub footnotes: usize,
    /// Sections or pages set in more than one column (laid out as one).
    pub columns: usize,
    /// Everything else not laid out, by ODF element name.
    pub other: BTreeMap<String, usize>,
}

impl Omissions {
    pub fn is_empty(&self) -> bool {
        *self == Omissions::default()
    }

    /// What `self` leaves out beyond `before` (an earlier state of the same
    /// count).
    pub fn minus(&self, before: &Omissions) -> Omissions {
        let mut other = BTreeMap::new();
        for (k, v) in &self.other {
            let n = v - before.other.get(k).copied().unwrap_or(0);
            if n > 0 {
                other.insert(k.clone(), n);
            }
        }
        Omissions {
            images: self.images - before.images,
            frames: self.frames - before.frames,
            comments: self.comments - before.comments,
            tracked_changes: self.tracked_changes && !before.tracked_changes,
            footnotes: self.footnotes - before.footnotes,
            columns: self.columns - before.columns,
            other,
        }
    }

    /// Stop counting `other`'s omissions (counted before with
    /// [`add`](Self::add)). `tracked_changes` is a flag, not a count, and
    /// stays.
    pub fn sub(&mut self, other: &Omissions) {
        self.images = self.images.saturating_sub(other.images);
        self.frames = self.frames.saturating_sub(other.frames);
        self.comments = self.comments.saturating_sub(other.comments);
        self.footnotes = self.footnotes.saturating_sub(other.footnotes);
        self.columns = self.columns.saturating_sub(other.columns);
        for (k, v) in &other.other {
            if let Some(n) = self.other.get_mut(k) {
                *n = n.saturating_sub(*v);
                if *n == 0 {
                    self.other.remove(k);
                }
            }
        }
    }

    /// Count `other`'s omissions too.
    pub fn add(&mut self, other: &Omissions) {
        self.images += other.images;
        self.frames += other.frames;
        self.comments += other.comments;
        self.tracked_changes |= other.tracked_changes;
        self.footnotes += other.footnotes;
        self.columns += other.columns;
        for (k, v) in &other.other {
            *self.other.entry(k.clone()).or_default() += v;
        }
    }
}
