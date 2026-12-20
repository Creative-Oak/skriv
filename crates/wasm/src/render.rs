// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Page rendering, document structure, geometry, hit-testing and borrowed
//! serialization DTOs for the view.

use serde::Serialize;
use skriv_layout::input::Block;
use skriv_layout::{Line, Pages};
use wasm_bindgen::prelude::*;

use crate::{Session, json};

#[wasm_bindgen]
impl Session {
    pub fn page_count(&self) -> usize {
        self.pages().pages.len()
    }

    pub fn para_count(&self) -> usize {
        self.ed.as_ref().map_or(0, |e| e.input().paras().len())
    }

    /// Page size and margins, in points (JSON).
    pub fn page_spec(&self) -> String {
        let Some(ed) = &self.ed else {
            return "null".into();
        };
        let p = &ed.input().page;
        json(&PageSpecDto {
            width: p.width,
            height: p.height,
            top: p.top,
            bottom: p.bottom,
            left: p.left,
            right: p.right,
        })
    }

    /// The block structure, for the semantic DOM (JSON):
    /// `[{t:"p", ...para}, {t:"table", id, cols, rows:[[{span, paras:[para]}]]}]`
    /// where `para = {id, flat, h, label, indent, locked, hidden}`.
    pub fn structure(&self) -> String {
        let Some(ed) = &self.ed else {
            return "[]".into();
        };
        let mut flat = 0usize;
        let blocks: Vec<BlockDto<'_>> = ed
            .input()
            .blocks
            .iter()
            .map(|b| match b {
                Block::Para(p) => {
                    let dto = ParaDto {
                        id: &p.id,
                        flat,
                        h: p.style.heading.unwrap_or(0),
                        label: p.style.label.as_deref(),
                        indent: p.style.indent_left,
                        locked: !ed.editable(flat),
                        hidden: p.hidden,
                    };
                    flat += 1;
                    BlockDto::Para(dto)
                }
                Block::Table(t) => BlockDto::Table {
                    id: &t.id,
                    cols: &t.cols,
                    rows: t
                        .rows
                        .iter()
                        .map(|r| {
                            r.iter()
                                .map(|c| CellDto {
                                    span: c.colspan,
                                    paras: c
                                        .paras
                                        .iter()
                                        .map(|p| {
                                            let dto = ParaDto {
                                                id: &p.id,
                                                flat,
                                                h: p.style.heading.unwrap_or(0),
                                                label: p.style.label.as_deref(),
                                                indent: p.style.indent_left,
                                                locked: !ed.editable(flat),
                                                hidden: p.hidden,
                                            };
                                            flat += 1;
                                            dto
                                        })
                                        .collect(),
                                })
                                .collect()
                        })
                        .collect(),
                },
            })
            .collect();
        json(&blocks)
    }

    /// Headings, for the outline pane (JSON): `[{flat, id, level, label,
    /// text, page}]`, where `page` is where the heading starts.
    pub fn outline(&self) -> String {
        let Some(ed) = &self.ed else {
            return "[]".into();
        };
        let paras = ed.input().paras();
        // The page each paragraph starts on, in one pass.
        let mut starts = vec![None; paras.len()];
        for (i, p) in self.pages().pages.iter().enumerate() {
            for l in &p.lines {
                if let Some(s @ None) = starts.get_mut(l.para) {
                    *s = Some(i);
                }
            }
        }
        let first_page = |flat: usize| starts.get(flat).copied().flatten();
        let out: Vec<OutlineDto<'_>> = paras
            .iter()
            .enumerate()
            .filter_map(|(flat, p)| {
                let level = p.style.heading?;
                let text = p.text.split_whitespace().collect::<Vec<_>>().join(" ");
                (!text.is_empty()).then(|| OutlineDto {
                    flat,
                    id: &p.id,
                    level,
                    label: p.style.label.as_deref(),
                    text,
                    page: first_page(flat),
                })
            })
            .collect();
        json(&out)
    }

    pub fn para_text(&self, flat: usize) -> String {
        self.ed
            .as_ref()
            .and_then(|e| e.input().para_at_flat(flat).map(|p| p.text.clone()))
            .unwrap_or_default()
    }

    /// One page's lines (JSON): `[{id, p, y, h, b, s, e, hy, x0, runs:[[x,
    /// w, text, start, font, size, bold, italic, word_spacing, underline,
    /// color, strike, background, raise, leader]]}]`. A
    /// line's last run carries the whitespace collapsed at its end, so the
    /// DOM text reads continuously.
    pub fn page(&self, index: usize) -> String {
        let (Some(ed), pages) = (&self.ed, self.pages()) else {
            return "[]".into();
        };
        let Some(page) = pages.pages.get(index) else {
            return "[]".into();
        };
        let paras = ed.input().paras();
        let starts = LineStarts::new(pages, index);
        // The lines of one paragraph follow each other: its characters are
        // collected once, not for each line.
        let mut text: (usize, Vec<char>) = (usize::MAX, Vec::new());
        let lines: Vec<LineDto<'_>> = page
            .lines
            .iter()
            .map(|l| {
                if text.0 != l.para {
                    text = (l.para, paras[l.para].text.chars().collect());
                }
                let next = starts.after(l).unwrap_or(text.1.len());
                line_dto(l, &text.1, next, l.para as i64)
            })
            .collect();
        json(&lines)
    }

    /// Every page's size in points (JSON): `[[width, height], ...]`. Pages
    /// can differ (page styles).
    pub fn page_sizes(&self) -> String {
        if self.ed.is_none() {
            return "[]".into();
        }
        let sizes: Vec<_> = self
            .pages()
            .pages
            .iter()
            .map(|p| [p.width, p.height])
            .collect();
        serde_json::to_string(&sizes).unwrap_or_else(|_| "[]".into())
    }

    /// One page's header and footer (JSON): `{lines, images, cells}`, the
    /// lines as in [`Session::page`] (their `p` is -1: they are not body
    /// paragraphs), the pictures as in [`Session::page_images`], the cells
    /// as in [`Session::page_cells`].
    pub fn page_furniture(&self, index: usize) -> String {
        match (&self.ed, self.pages().pages.get(index)) {
            (Some(ed), Some(page)) => {
                // The header rows of a table that goes on over this page are
                // drawn with the header and footer, without cloning.
                furniture_parts_json(
                    &[&page.furniture, &page.repeated],
                    page.furniture.rule,
                    Some(ed),
                )
            }
            _ => furniture_parts_json(&[], None, None),
        }
    }

    /// One page's notes (JSON), in the same form as
    /// [`Session::page_furniture`] with a `rule` (`{x, y, w, h}` in points,
    /// or null): the footnotes at the page's foot (the citation is a line
    /// of its own), or, on the pages after the body, the endnotes.
    pub fn page_notes(&self, index: usize) -> String {
        match (&self.ed, self.pages().pages.get(index)) {
            (Some(ed), Some(page)) => {
                furniture_parts_json(&[&page.notes], page.notes.rule, Some(ed))
            }
            _ => furniture_parts_json(&[], None, None),
        }
    }

    /// One page's pictures (JSON): `[{id, o, t, p, a, x, y, w, h, href, alt}]`,
    /// in points from the page's top-left; `a` is how it is anchored
    /// (`char`, `para` or `page`); `o` is which of paragraph `p`'s pictures
    /// it is (what the picture calls below take) and `t` where it sits in
    /// the paragraph's text (an `as-char` picture is the character there).
    pub fn page_images(&self, index: usize) -> String {
        let Some(page) = self.pages().pages.get(index) else {
            return "[]".into();
        };
        let images: Vec<ImageDto<'_>> = page
            .images
            .iter()
            .map(|i| image_dto(i, self.ed.as_ref()))
            .collect();
        json(&images)
    }

    /// A picture's bytes (`Pictures/xyz.png`): empty if the document has
    /// none or the browser can't draw it. Its type is [`Session::image_type`].
    pub fn image(&self, href: &str) -> Vec<u8> {
        self.ed
            .as_ref()
            .and_then(|e| e.image(href))
            .map(|(b, _)| b)
            .unwrap_or_default()
    }

    /// A picture's media type (`image/png`), or empty.
    pub fn image_type(&self, href: &str) -> String {
        self.ed
            .as_ref()
            .and_then(|e| e.image(href))
            .map(|(_, m)| m)
            .unwrap_or_default()
    }

    /// The table cells drawn on a page, in page points (JSON): `[{x, y, w,
    /// h, top, bottom, left, right, background}]`, each border `{width,
    /// color, style}` or null, the background `#rrggbb` or null.
    pub fn page_cells(&self, index: usize) -> String {
        match self.pages().pages.get(index) {
            Some(page) if self.ed.is_some() => {
                serde_json::to_string(&page.cells).unwrap_or_else(|_| "[]".into())
            }
            _ => "[]".into(),
        }
    }

    /// One page's text box lines, for the caret (as `page_notes`' lines; `p`
    /// is the flat index of the paragraph).
    pub fn page_boxes(&self, index: usize) -> String {
        let (Some(ed), Some(page)) = (&self.ed, self.pages().pages.get(index)) else {
            return furniture_parts_json(&[], None, None);
        };
        let mut lines = lines_dto(&page.boxes.lines, &page.boxes.texts);
        for (dto, l) in lines.iter_mut().zip(&page.boxes.lines) {
            dto.p = ed.flat_of_layout(l.para) as i64;
        }
        let images = page
            .boxes
            .images
            .iter()
            .filter(|i| i.w > 0.0 || i.h > 0.0)
            .map(|i| image_dto(i, None))
            .collect();
        let cells = page.boxes.cells.iter().collect();
        json(&FurnitureDto {
            lines,
            images,
            cells,
            rule: page.boxes.rule,
        })
    }

    /// Caret for (paragraph, offset): `[page, line, x, y, height, note]`
    /// or `[]`. `note` is 1 when the line is one of the page's note lines
    /// (`line` then indexes the lines of [`Session::page_notes`]), else 0.
    pub fn locate(&self, flat: usize, offset: usize) -> Vec<f32> {
        if self.ed.as_ref().is_some_and(|e| flat >= e.hf_base()) {
            return self.locate_hf(flat, offset, self.hf_page);
        }
        let pages = self.pages();
        let para = self.ed.as_ref().map_or(flat, |e| e.layout_para(flat));
        match skriv_layout::locate(pages, para, offset) {
            Some(c) => {
                let l = pages.line(&c);
                vec![
                    c.page as f32,
                    c.line as f32,
                    c.x,
                    l.y,
                    l.height,
                    // 0 body, 1 note, 3 text box (2 is a header or footer).
                    if c.boxed {
                        3.0
                    } else {
                        f32::from(u8::from(c.note))
                    },
                ]
            }
            None => Vec::new(),
        }
    }

    /// The text box paragraph and offset nearest to (x, y) on `page`, if the
    /// point is in a text box the store holds: `[flat, offset]`, else `[]`.
    pub fn hit_box(&self, page: usize, x: f32, y: f32) -> Vec<u32> {
        match (&self.ed, skriv_layout::hit_box(self.pages(), page, x, y)) {
            (Some(e), Some((p, o))) => vec![e.flat_of_layout(p) as u32, o as u32],
            _ => Vec::new(),
        }
    }

    /// Paragraph and offset nearest to (x, y) on `page`: `[flat, offset]`.
    pub fn hit(&self, page: usize, x: f32, y: f32) -> Vec<u32> {
        match skriv_layout::hit(self.pages(), page, x, y) {
            Some((p, o)) => vec![p as u32, o as u32],
            None => Vec::new(),
        }
    }

    /// The caret one line up (`dir` = -1) or down (+1) from (flat,
    /// offset), keeping `x`: `[flat, offset]`, crossing pages.
    pub fn vertical(&self, flat: usize, offset: usize, x: f32, dir: i32) -> Vec<u32> {
        if self.ed.as_ref().is_some_and(|e| flat >= e.hf_base()) {
            return self.vertical_hf(flat, offset, x, dir);
        }
        let pages = self.pages();
        let Some(ed) = &self.ed else {
            return Vec::new();
        };
        let Some(c) = skriv_layout::locate(pages, ed.layout_para(flat), offset) else {
            return Vec::new();
        };
        let here = pages.line(&c);
        if c.boxed {
            // Up and down stay in the text box: the line above or below in
            // its own lines (the caret stays at the first and the last).
            let (lo, hi) = ed.region_bounds(flat);
            let mine = |l: &&Line| {
                let f = ed.flat_of_layout(l.para);
                f >= lo && f <= hi
            };
            let lines = pages.pages[c.page].boxes.lines.iter().filter(mine);
            let target = if dir < 0 {
                lines
                    .filter(|l| l.y + l.height <= here.y + 0.01)
                    .map(|l| l.y)
                    .reduce(f32::max)
            } else {
                lines
                    .filter(|l| l.y >= here.y + here.height - 0.01)
                    .map(|l| l.y)
                    .reduce(f32::min)
            };
            let Some(y) = target else {
                return Vec::new();
            };
            let best = pages.pages[c.page]
                .boxes
                .lines
                .iter()
                .filter(mine)
                .filter(|l| (l.y - y).abs() < 0.01)
                .min_by(|a, b| {
                    let d = |l: &Line| {
                        l.carets
                            .iter()
                            .map(|c| (c - x).abs())
                            .fold(f32::INFINITY, f32::min)
                    };
                    d(a).total_cmp(&d(b))
                });
            return match best {
                Some(l) => {
                    let i = l
                        .carets
                        .iter()
                        .enumerate()
                        .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
                        .map_or(0, |(i, _)| i);
                    vec![ed.flat_of_layout(l.para) as u32, (l.range.start + i) as u32]
                }
                None => Vec::new(),
            };
        }
        let in_note = c.note;
        // The lines a caret can be on: the body's and the notes' (not the
        // citation labels); across a page break only the body's.
        let next_y = |page: usize, from: Option<f32>, body_only: bool| -> Option<f32> {
            let p = &pages.pages[page];
            let notes = p
                .notes
                .lines
                .iter()
                .filter(|l| l.para != skriv_layout::FURNITURE);
            let all = p.lines.iter().chain(
                if body_only { None } else { Some(notes) }
                    .into_iter()
                    .flatten(),
            );
            let ys = all.map(|l| (l.y, l.height));
            let ys: Vec<_> = match (dir < 0, from) {
                (true, Some(top)) => ys
                    .filter(|(y, h)| y + h <= top + 0.01)
                    .map(|(y, _)| y)
                    .collect(),
                (false, Some(bottom)) => ys
                    .filter(|(y, _)| *y >= bottom - 0.01)
                    .map(|(y, _)| y)
                    .collect(),
                (_, None) => ys.map(|(y, _)| y).collect(),
            };
            if dir < 0 {
                ys.into_iter().reduce(f32::max)
            } else {
                ys.into_iter().reduce(f32::min)
            }
        };
        let from = if dir < 0 {
            here.y
        } else {
            here.y + here.height
        };
        let target = match next_y(c.page, Some(from), false) {
            Some(y) => Some((c.page, y)),
            // The last line of a page's notes: the caret stays.
            None if dir > 0 && in_note => None,
            None if dir < 0 && c.page > 0 => {
                next_y(c.page - 1, None, true).map(|y| (c.page - 1, y))
            }
            None if dir > 0 && c.page + 1 < pages.pages.len() => {
                next_y(c.page + 1, None, true).map(|y| (c.page + 1, y))
            }
            None => None,
        };
        match target.and_then(|(p, y)| skriv_layout::hit(pages, p, x, y + 0.5)) {
            Some((p, o)) => vec![p as u32, o as u32],
            None => Vec::new(),
        }
    }

    /// Highlight rectangles for the selection from (fa, oa) to (fb, ob),
    /// in document order: `[page, x, y, w, h, ...]` flattened.
    pub fn selection_rects(&self, fa: usize, oa: usize, fb: usize, ob: usize) -> Vec<f32> {
        if self.ed.as_ref().is_some_and(|e| fa >= e.hf_base()) {
            return self.selection_rects_on(fa, oa, fb, ob, self.hf_page.unwrap_or(0));
        }
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        let ((fa, oa), (fb, ob)) = if (fa, oa) <= (fb, ob) {
            ((fa, oa), (fb, ob))
        } else {
            ((fb, ob), (fa, oa))
        };
        let mut out = Vec::new();
        // A selection in a text box is in its lines; any other leaves them out.
        let in_box = self.ed.as_ref().is_some_and(|e| e.box_of(fa).is_some());
        for (pi, page) in self.pages().pages.iter().enumerate() {
            let notes = page
                .notes
                .lines
                .iter()
                .filter(|l| l.para != skriv_layout::FURNITURE);
            let all: Vec<&Line> = if in_box {
                page.boxes.lines.iter().collect()
            } else {
                page.lines.iter().chain(notes).collect()
            };
            for l in all {
                let lpara = match (&self.ed, in_box) {
                    (Some(e), true) => e.flat_of_layout(l.para),
                    _ => l.para,
                };
                if lpara < fa || lpara > fb {
                    continue;
                }
                let lo = if lpara == fa { oa } else { 0 };
                let hi = if lpara == fb { ob } else { usize::MAX };
                let a = lo.max(l.range.start);
                let b = hi.min(l.range.end);
                if a > b || (a == b && !(lpara < fb && b == l.range.end)) {
                    continue;
                }
                let x0 = l.carets[a - l.range.start];
                let mut x1 = l.carets[b - l.range.start];
                if b == l.range.end && hi > l.range.end {
                    x1 += 4.0; // the line's end is selected too
                }
                out.extend([pi as f32, x0, l.y, (x1 - x0).max(0.0), l.height]);
            }
        }
        out
    }

    /// The first and last flat paragraphs of the region paragraph `flat`
    /// is in (the body, or one note): `[first, last]`.
    pub fn region_bounds(&self, flat: usize) -> Vec<u32> {
        let Some(ed) = &self.ed else {
            return vec![0, 0];
        };
        let (a, b) = ed.region_bounds(flat);
        vec![a as u32, b as u32]
    }

    /// The selection's focus (fb, ob) kept in the region its anchor (fa, oa)
    /// is in, as editing keeps it: `[flat, offset]`.
    pub fn clamp(&self, fa: usize, oa: usize, fb: usize, ob: usize) -> Vec<u32> {
        let (f, o) = self.focus(fa, oa, fb, ob);
        vec![f as u32, o as u32]
    }

    /// Every paragraph's text, in order, joined with NUL characters (one
    /// crossing instead of one per paragraph; for searching).
    pub fn texts(&self) -> String {
        let Some(ed) = &self.ed else {
            return String::new();
        };
        let mut out = String::new();
        for (i, p) in ed.input().paras().iter().enumerate() {
            if i > 0 {
                out.push('\0');
            }
            out.push_str(&p.text);
        }
        out
    }
}

/// Where each paragraph's lines start on a page and the next one, for
/// finding where the line after one starts.
pub(crate) struct LineStarts(std::collections::HashMap<usize, Vec<usize>>);

impl LineStarts {
    pub(crate) fn new(pages: &Pages, page: usize) -> Self {
        let mut by_para: std::collections::HashMap<usize, Vec<usize>> =
            std::collections::HashMap::new();
        for m in pages.pages.iter().skip(page).take(2).flat_map(|p| &p.lines) {
            by_para.entry(m.para).or_default().push(m.range.start);
        }
        for v in by_para.values_mut() {
            v.sort_unstable();
        }
        LineStarts(by_para)
    }

    /// Where the line after `l` (same paragraph) starts, looking on this page
    /// and the next: the first start at or after the end of `l`, and past
    /// its own.
    pub(crate) fn after(&self, l: &Line) -> Option<usize> {
        let v = self.0.get(&l.para)?;
        let least = l.range.end.max(l.range.start + 1);
        v.get(v.partition_point(|s| *s < least)).copied()
    }
}

#[derive(Serialize)]
struct PageSpecDto {
    width: f32,
    height: f32,
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
}

#[derive(Serialize)]
struct ParaDto<'a> {
    id: &'a str,
    flat: usize,
    h: u8,
    label: Option<&'a str>,
    indent: f32,
    locked: bool,
    hidden: bool,
}

#[derive(Serialize)]
struct CellDto<'a> {
    span: usize,
    paras: Vec<ParaDto<'a>>,
}

#[derive(Serialize)]
#[serde(tag = "t")]
enum BlockDto<'a> {
    #[serde(rename = "p")]
    Para(ParaDto<'a>),
    #[serde(rename = "table")]
    Table {
        id: &'a str,
        cols: &'a [f32],
        rows: Vec<Vec<CellDto<'a>>>,
    },
}

#[derive(Serialize)]
struct OutlineDto<'a> {
    flat: usize,
    id: &'a str,
    level: u8,
    label: Option<&'a str>,
    text: String,
    page: Option<usize>,
}

#[derive(Serialize)]
struct RunDto<'a>(
    f32,
    f32,
    String,
    usize,
    &'a str,
    f32,
    bool,
    bool,
    f32,
    bool,
    Option<&'a str>,
    bool,
    Option<&'a str>,
    f32,
    Option<char>,
);

#[derive(Serialize)]
struct LineDto<'a> {
    id: &'a str,
    p: i64,
    y: f32,
    h: f32,
    b: f32,
    s: usize,
    e: usize,
    hy: bool,
    x0: Option<f32>,
    runs: Vec<RunDto<'a>>,
}

#[derive(Serialize)]
struct CapPicDto {
    h: f32,
    above: bool,
}

#[derive(Serialize)]
struct BoxDto<'a> {
    k: &'static str,
    f: Option<&'a str>,
    s: Option<&'a str>,
    w: f32,
    pad: [f32; 4],
    l: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pic: Option<CapPicDto>,
}

#[derive(Serialize)]
struct ImageDto<'a> {
    id: &'a str,
    o: usize,
    t: usize,
    p: i64,
    a: &'static str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    href: &'a str,
    alt: &'a str,
    c: bool,
    f: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    r: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pw: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ph: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cl: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bx: Option<BoxDto<'a>>,
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    inner: Option<Vec<LineDto<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    st: Option<&'a str>,
}

#[derive(Serialize)]
struct FurnitureDto<'a> {
    lines: Vec<LineDto<'a>>,
    images: Vec<ImageDto<'a>>,
    cells: Vec<&'a skriv_layout::CellBox>,
    rule: Option<skriv_layout::Rule>,
}

/// A line as the view reads it (see [`Session::page`]); `next` is where the
/// next line of its paragraph starts, so the last run carries the
/// whitespace collapsed at the end of the line.
fn line_dto<'a>(l: &'a Line, text: &[char], next: usize, para: i64) -> LineDto<'a> {
    let n = l.runs.len();
    let runs: Vec<RunDto<'a>> = l
        .runs
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let end = if i + 1 == n {
                next.max(r.range.end)
            } else {
                r.range.end
            };
            // A picture in the line is one U+FFFC: the view draws
            // it as an image, and the text keeps its length.
            let s: String = text[r.range.start.min(text.len())..end.min(text.len())]
                .iter()
                .map(|&c| if c == '\u{FFFC}' { '\u{200B}' } else { c })
                .collect();
            RunDto(
                r.x,
                r.width,
                s,
                r.range.start,
                &r.font,
                r.size,
                r.bold,
                r.italic,
                r.word_spacing,
                r.underline,
                r.color.as_deref(),
                r.strike,
                r.background.as_deref(),
                r.raise,
                r.leader,
            )
        })
        .collect();
    LineDto {
        id: &l.id,
        p: para,
        y: l.y,
        h: l.height,
        b: l.baseline,
        s: l.range.start,
        e: next.max(l.range.end),
        hy: l.hyphen,
        x0: l.carets.first().copied(),
        runs,
    }
}

/// Lines of a header, a footer, a note or a text box, as drawn: `texts[i]` is
/// the text of line `i`'s paragraph.
fn lines_dto<'a>(lines: &'a [skriv_layout::Line], texts: &'a [String]) -> Vec<LineDto<'a>> {
    let mut cached: Option<(&str, Vec<char>)> = None;
    lines
        .iter()
        .zip(texts)
        .enumerate()
        .map(|(i, (l, t))| {
            let chars = match &mut cached {
                Some((prev, chars)) if *prev == t.as_str() => chars.as_slice(),
                _ => {
                    cached = Some((t.as_str(), t.chars().collect()));
                    cached.as_ref().unwrap().1.as_slice()
                }
            };
            // Where the next line of the same paragraph starts (lines of one
            // paragraph share an ID): a line's last run ends there, not at
            // the paragraph's end.
            let next = match lines.get(i + 1) {
                Some(m) if m.id == l.id && m.para == l.para && m.range.start >= l.range.end => {
                    m.range.start
                }
                _ => lines[i + 1..]
                    .iter()
                    .find(|m| m.id == l.id && m.para == l.para && m.range.start >= l.range.end)
                    .map_or(chars.len(), |m| m.range.start),
            };
            let para =
                if l.para == skriv_layout::FURNITURE || skriv_layout::hf_ord(l.para).is_some() {
                    -1
                } else {
                    l.para as i64
                };
            line_dto(l, chars, next, para)
        })
        .collect()
}

fn furniture_parts_json(
    parts: &[&skriv_layout::Furniture],
    rule: Option<skriv_layout::Rule>,
    ed: Option<&skriv_editor::Editor>,
) -> String {
    let mut lines = Vec::new();
    let mut images = Vec::new();
    let mut cells = Vec::new();
    for f in parts {
        lines.extend(lines_dto(&f.lines, &f.texts));
        // A second anchor of a picture anchored twice has no size: not drawn.
        images.extend(
            f.images
                .iter()
                .filter(|i| i.w > 0.0 || i.h > 0.0)
                .map(|i| image_dto(i, ed)),
        );
        cells.extend(f.cells.iter());
    }
    json(&FurnitureDto {
        lines,
        images,
        cells,
        rule,
    })
}

fn image_dto<'a>(
    i: &'a skriv_layout::PlacedImage,
    ed: Option<&skriv_editor::Editor>,
) -> ImageDto<'a> {
    let (r, pw, ph) = if i.look.rot != 0.0 {
        (Some(i.look.rot), Some(i.look.pw), Some(i.look.ph))
    } else {
        (None, None, None)
    };
    let cl = ed.and_then(|e| e.clip_fractions(&i.href, i.look.clip));
    let (bx, inner) = match &i.look.boxed {
        Some(b) => {
            use skriv_layout::input::ShapeKind as K;
            let bx = BoxDto {
                k: match b.kind {
                    K::Rect => "rect",
                    K::RoundRect => "round",
                    K::Ellipse => "ellipse",
                    K::Line(false) => "line",
                    K::Line(true) => "line-up",
                    K::Placeholder => "ph",
                },
                f: b.fill.as_deref(),
                s: b.stroke.as_deref(),
                w: b.stroke_w,
                pad: b.pad,
                l: b.live,
                pic: b.pic.as_ref().map(|c| CapPicDto {
                    h: c.h,
                    above: c.above,
                }),
            };
            let inner = i
                .look
                .inner
                .as_ref()
                .map(|inn| lines_dto(&inn.lines, &inn.texts));
            (Some(bx), inner)
        }
        None => (None, None),
    };
    ImageDto {
        id: &i.id,
        o: i.ord,
        t: i.at,
        p: if i.para == skriv_layout::FURNITURE {
            -1
        } else {
            i.para as i64
        },
        a: match i.anchor {
            skriv_layout::input::ImgAnchor::AsChar => "char",
            skriv_layout::input::ImgAnchor::Para => "para",
            skriv_layout::input::ImgAnchor::Page => "page",
        },
        x: i.x,
        y: i.y,
        w: i.w,
        h: i.h,
        href: &i.href,
        alt: &i.alt,
        c: i.chip,
        f: i.front,
        r,
        pw,
        ph,
        cl,
        bx,
        inner,
        st: i.look.style.as_deref(),
    }
}
