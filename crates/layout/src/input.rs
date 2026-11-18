// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a paginator lays out: the model with styles resolved, flattened
//! to paragraphs and simple tables. Lengths are in points.

use std::ops::Range;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub page: PageSpec,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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

    /// Top of the body area.
    pub fn body_top(&self) -> f32 {
        self.top + self.header
    }
}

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
    /// Footnotes cited in this paragraph: the citation's character offset
    /// and the note's text (laid out at the foot of the page).
    #[serde(default)]
    pub notes: Vec<Note>,
    /// Pictures anchored in this paragraph (see [`Img`]).
    #[serde(default)]
    pub images: Vec<Img>,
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
    /// `Para` only: the text starts below the picture.
    pub reserve: bool,
    /// `Page` only: the page (from 0) the picture is fixed to, if it
    /// names one.
    #[serde(default)]
    pub page: Option<usize>,
    pub href: String,
    pub alt: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub at: usize,
    pub text: String,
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
    pub widows: u8,
    pub orphans: u8,
    pub hyphenate: bool,
    pub heading: Option<u8>,
    /// A list label drawn in the indent before the first line ("1.", "•").
    pub label: Option<String>,
    /// The default character style (used for empty paragraphs and labels).
    pub font: String,
    pub size: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub id: String,
    pub cols: Vec<f32>,
    pub rows: Vec<Vec<Cell>>,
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
        for i in &mut self.images {
            if i.anchor == ImgAnchor::AsChar && i.at >= offset {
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
            });
        }
    }
}

impl Doc {
    /// Every paragraph in document order, tables row by row; the index in
    /// this list is the paragraph's flat index ([`crate::Line::para`]).
    pub fn paras(&self) -> Vec<&Para> {
        let mut out = Vec::new();
        for b in &self.blocks {
            match b {
                Block::Para(p) => out.push(p),
                Block::Table(t) => {
                    for row in &t.rows {
                        for c in row {
                            out.extend(c.paras.iter());
                        }
                    }
                }
            }
        }
        out
    }

    pub fn para_mut(&mut self, flat: usize) -> Option<&mut Para> {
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
