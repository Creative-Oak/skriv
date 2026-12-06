// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! skriv's core in the browser (`@skriv/core`): open an ODT, edit it, lay
//! it out with our own paginator, and save it. The editing itself is
//! `skriv-editor`; this crate hands the view what it draws.
//!
//! - [`Session::begin`] reads a file and says which font files its text
//!   needs; [`Session::add_face`] gives the engine those (the same files the
//!   browser draws with; see `skriv_layout::fonts`), and [`Session::finish`]
//!   lays the document out. [`Session::open`] is both at once, for when the
//!   fonts are all there. Further faces can be added at any time (background
//!   loading); one the open document already needs lays it out again, and
//!   [`Session::missing_faces`] says what that would be.
//! - The view asks for the block structure (semantic DOM), each page's
//!   lines, the outline, and what the layout leaves out.
//! - Edits take layout positions (flat paragraph index, character offset)
//!   and a clock in milliseconds (for grouping typing into undo steps), and
//!   return an outcome: which pages changed, where the caret goes.
//!
//! Everything crossing into JavaScript is JSON or plain numbers. The JSON
//! shapes follow Spike 2's view B (`prototypes/view/engine`), whose
//! rendering and input handling the app reuses.

mod pages;

use serde::Serialize;
use skriv_editor::{CharProp, CharSet, Editor, ListKind, Outcome, ValueProp};
use skriv_layout::from_model::Omissions;
use skriv_layout::input::Block;
use skriv_layout::{Line, Pages};
use wasm_bindgen::prelude::*;

mod collab;
mod find;
mod panics;

/// The local date and time automatic date and time fields show. Set it
/// before a document is opened and before it is printed.
#[wasm_bindgen]
pub fn set_clock(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) {
    skriv_layout::from_model::set_clock(Some(skriv_model::datefmt::Clock {
        year,
        month,
        day,
        hour,
        minute,
        second,
    }));
}

#[wasm_bindgen]
#[derive(Default)]
pub struct Session {
    /// The font files given so far, by index in `skriv_layout::fonts::FILES`.
    fonts: Vec<(usize, Vec<u8>)>,
    ed: Option<Editor>,
    /// A document read by [`Session::begin`], not yet laid out; `ed` stays
    /// the open one until [`Session::finish`].
    next: Option<Editor>,
    /// The last save became the baseline (see [`Session::rebased`]).
    rebased: bool,
    /// The DOCX the open document was read from, if it was one: a DOCX save
    /// carries the parts skriv does not edit through from it.
    origin_docx: Option<Vec<u8>>,
    /// Same for the document read by [`Session::begin`].
    next_docx: Option<Vec<u8>>,
    /// The page a caret in a header or footer is on (they are drawn on
    /// every page).
    hf_page: Option<usize>,
}

/// What the view shows about an opened document.
#[derive(Serialize)]
struct Summary<'a> {
    title: Option<&'a str>,
    pages: usize,
    paragraphs: usize,
    words: usize,
    /// Paragraphs that can't be edited yet.
    locked: usize,
    omitted: &'a Omissions,
}

fn face_names(v: Vec<usize>) -> Vec<&'static str> {
    v.into_iter()
        .map(|i| skriv_layout::fonts::FILES[i])
        .collect()
}

fn json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

#[wasm_bindgen]
impl Session {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Session {
        panics::install_panic_hook();
        Session::default()
    }

    /// Give the engine a font file by name (one of
    /// `skriv_layout::fonts::FILES`), for the open document and the next.
    /// True when the open document had needed it and was laid out again:
    /// read every page again.
    pub fn add_face(&mut self, file: &str, data: Vec<u8>) -> bool {
        let Some(i) = skriv_layout::fonts::face_of_file(file) else {
            return false;
        };
        if self.fonts.iter().any(|(j, _)| *j == i) {
            return false;
        }
        if let Some(n) = &mut self.next {
            n.add_face(i, data.clone());
        }
        let changed = self
            .ed
            .as_mut()
            .is_some_and(|e| e.add_face(i, data.clone()));
        self.fonts.push((i, data));
        changed
    }

    /// Read an ODT (the file's bytes, and the snapshot of its edits, empty
    /// for none) without laying it out. Returns the font files its text
    /// needs (JSON, file names): give those to [`Session::add_face`], then
    /// [`Session::finish`]. The open document stays as it was until then.
    pub fn begin(&mut self, bytes: Vec<u8>, snapshot: Vec<u8>) -> Result<String, JsError> {
        // A Word document is read into the same model through an ODT the
        // reader makes (deterministically, so a snapshot still fits).
        #[cfg(feature = "docx")]
        if skriv_docx::sniff(&bytes) == Some(skriv_docx::Format::Docx) {
            let c = skriv_docx::docx_to_odt(&bytes).map_err(|e| JsError::new(&e.to_string()))?;
            return self.begin_with_origin(c.odt, snapshot, bytes);
        }
        self.begin_with_origin(bytes, snapshot, Vec::new())
    }

    /// As [`Session::begin`] for an ODT that was made from a Word document
    /// (by `docx_to_odt`, outside this module): `origin_docx` is that
    /// document, kept so that saving as DOCX carries over every part skriv
    /// does not edit. Empty for an ODT.
    pub fn begin_with_origin(
        &mut self,
        bytes: Vec<u8>,
        snapshot: Vec<u8>,
        origin_docx: Vec<u8>,
    ) -> Result<String, JsError> {
        let snap = (!snapshot.is_empty()).then_some(snapshot.as_slice());
        let docx = (!origin_docx.is_empty()).then_some(origin_docx);
        let ed = Editor::read(bytes, snap, self.fonts.clone()).map_err(|e| JsError::new(&e))?;
        let files = face_names(ed.needed_faces());
        self.next_docx = docx;
        self.next = Some(ed);
        Ok(json(&files))
    }

    /// Lay out the document read by [`Session::begin`] and open it. Returns
    /// the summary (JSON): `{title, pages, paragraphs, words, locked, omitted}`.
    pub fn finish(&mut self) -> Result<String, JsError> {
        let mut ed = self
            .next
            .take()
            .ok_or_else(|| JsError::new("no document begun"))?;
        ed.lay_out();
        self.ed = Some(ed);
        self.origin_docx = self.next_docx.take();
        Ok(self.summary())
    }

    /// The font files the open document needs and the engine lacks (JSON,
    /// file names). Empty when every edit so far was laid out with the
    /// right faces.
    pub fn missing_faces(&self) -> String {
        json(&face_names(
            self.ed
                .as_ref()
                .map(Editor::missing_faces)
                .unwrap_or_default(),
        ))
    }

    /// The font files the open document's text uses now (JSON, file names).
    pub fn needed_faces(&self) -> String {
        json(&face_names(
            self.ed
                .as_ref()
                .map(Editor::needed_faces)
                .unwrap_or_default(),
        ))
    }

    /// Open an ODT (the file's bytes) and lay it out with the faces given so
    /// far. Returns the summary (JSON): `{title, pages, paragraphs, words,
    /// locked, omitted}`.
    pub fn open(&mut self, bytes: Vec<u8>) -> Result<String, JsError> {
        self.begin(bytes, Vec::new())?;
        self.finish()
    }

    /// Open an ODT with the document's state from `snapshot` (see
    /// [`Session::snapshot`]), so edits made before it are there. Refused
    /// (an error) when the snapshot belongs to another file. Undo history is
    /// not restored. Returns the summary, as [`Session::open`].
    pub fn open_with(&mut self, bytes: Vec<u8>, snapshot: Vec<u8>) -> Result<String, JsError> {
        if snapshot.is_empty() {
            return Err(JsError::new("empty snapshot"));
        }
        self.begin(bytes, snapshot)?;
        self.finish()
    }

    /// The open document's full state, for [`Session::open_with`] together
    /// with the ODT it was opened from. Empty when nothing is open.
    pub fn snapshot(&mut self) -> Vec<u8> {
        self.ed.as_mut().map(Editor::snapshot).unwrap_or_default()
    }

    /// The summary of the open document (JSON, as [`Session::open`]).
    pub fn summary(&self) -> String {
        let Some(ed) = &self.ed else {
            return "null".into();
        };
        let paras = ed.input().paras();
        json(&Summary {
            title: ed.title(),
            pages: ed.pages().pages.len(),
            paragraphs: paras.len(),
            words: paras
                .iter()
                .map(|p| p.text.split_whitespace().count())
                .sum(),
            locked: ed.locked(),
            omitted: ed.omitted(),
        })
    }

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
        serde_json::json!({
            "width": p.width, "height": p.height,
            "top": p.top, "bottom": p.bottom, "left": p.left, "right": p.right,
        })
        .to_string()
    }

    /// The block structure, for the semantic DOM (JSON):
    /// `[{t:"p", ...para}, {t:"table", id, cols, rows:[[{span, paras:[para]}]]}]`
    /// where `para = {id, flat, h, label, indent, locked, hidden}`.
    pub fn structure(&self) -> String {
        let Some(ed) = &self.ed else {
            return "[]".into();
        };
        let mut flat = 0usize;
        let mut para = |p: &skriv_layout::input::Para| {
            let v = serde_json::json!({
                "id": p.id, "flat": flat, "h": p.style.heading.unwrap_or(0),
                "label": p.style.label, "indent": p.style.indent_left,
                "locked": !ed.editable(flat), "hidden": p.hidden,
            });
            flat += 1;
            v
        };
        let blocks: Vec<_> = ed
            .input()
            .blocks
            .iter()
            .map(|b| match b {
                Block::Para(p) => {
                    let mut v = para(p);
                    v["t"] = "p".into();
                    v
                }
                Block::Table(t) => serde_json::json!({
                    "t": "table", "id": t.id, "cols": t.cols,
                    "rows": t.rows.iter().map(|r| r.iter().map(|c| serde_json::json!({
                        "span": c.colspan,
                        "paras": c.paras.iter().map(&mut para).collect::<Vec<_>>(),
                    })).collect::<Vec<_>>()).collect::<Vec<_>>(),
                }),
            })
            .collect();
        serde_json::Value::from(blocks).to_string()
    }

    /// Headings, for the outline pane (JSON): `[{flat, id, level, label,
    /// text, page}]`, where `page` is where the heading starts.
    pub fn outline(&self) -> String {
        let Some(ed) = &self.ed else {
            return "[]".into();
        };
        // The page each paragraph starts on, in one pass.
        let mut starts = vec![None; ed.input().paras().len()];
        for (i, p) in self.pages().pages.iter().enumerate() {
            for l in &p.lines {
                if let Some(s @ None) = starts.get_mut(l.para) {
                    *s = Some(i);
                }
            }
        }
        let first_page = |flat: usize| starts.get(flat).copied().flatten();
        let out: Vec<_> = ed
            .input()
            .paras()
            .iter()
            .enumerate()
            .filter_map(|(flat, p)| {
                let level = p.style.heading?;
                let text = p.text.split_whitespace().collect::<Vec<_>>().join(" ");
                (!text.is_empty()).then(|| {
                    serde_json::json!({
                        "flat": flat, "id": p.id, "level": level,
                        "label": p.style.label, "text": text, "page": first_page(flat),
                    })
                })
            })
            .collect();
        serde_json::Value::from(out).to_string()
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
        let lines: Vec<_> = page
            .lines
            .iter()
            .map(|l| {
                if text.0 != l.para {
                    text = (l.para, paras[l.para].text.chars().collect());
                }
                let next = starts.after(l).unwrap_or(text.1.len());
                line_json(l, &text.1, next)
            })
            .collect();
        serde_json::Value::from(lines).to_string()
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
            (Some(_), Some(page)) => {
                // The header rows of a table that goes on over this page are
                // drawn with the header and footer.
                let mut f = page.furniture.clone();
                f.lines.extend(page.repeated.lines.iter().cloned());
                f.texts.extend(page.repeated.texts.iter().cloned());
                f.images.extend(page.repeated.images.iter().cloned());
                f.cells.extend(page.repeated.cells.iter().cloned());
                furniture_json(&f, self.ed.as_ref())
            }
            _ => furniture_json(&Default::default(), None),
        }
    }

    /// One page's notes (JSON), in the same form as
    /// [`Session::page_furniture`] with a `rule` (`{x, y, w, h}` in points,
    /// or null): the footnotes at the page's foot (the citation is a line
    /// of its own), or, on the pages after the body, the endnotes.
    pub fn page_notes(&self, index: usize) -> String {
        match (&self.ed, self.pages().pages.get(index)) {
            (Some(_), Some(page)) => furniture_json(&page.notes, self.ed.as_ref()),
            _ => furniture_json(&Default::default(), None),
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
        let images: Vec<_> = page
            .images
            .iter()
            .map(|i| image_json(i, self.ed.as_ref()))
            .collect();
        serde_json::Value::from(images).to_string()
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

    /// One page's text box lines, for the caret (as `page_notes`' lines; `p`
    /// is the flat index of the paragraph).
    pub fn page_boxes(&self, index: usize) -> String {
        let (Some(ed), Some(page)) = (&self.ed, self.pages().pages.get(index)) else {
            return furniture_json(&Default::default(), None);
        };
        let mut f = page.boxes.clone();
        for l in &mut f.lines {
            l.para = ed.flat_of_layout(l.para);
        }
        let mut out: serde_json::Value =
            serde_json::from_str(&furniture_json(&f, None)).unwrap_or_default();
        // `lines_json` blanks a furniture line's `p`; here it is the flat index.
        if let Some(a) = out["lines"].as_array_mut() {
            for (v, l) in a.iter_mut().zip(&f.lines) {
                v["p"] = l.para.into();
            }
        }
        out.to_string()
    }

    /// Insert a floating text box at (flat, offset), `w` by `h` points (0:
    /// the default), placed as `mode` and `anchor` (as `insert_picture_as`),
    /// with `text` (line breaks make paragraphs). One undo step.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_text_box(
        &mut self,
        flat: usize,
        offset: usize,
        w: f32,
        h: f32,
        mode: &str,
        anchor: &str,
        text: &str,
        now: f64,
    ) -> String {
        let Some(p) = skriv_editor::Placement::parse(mode, anchor) else {
            return json(&Outcome {
                ok: false,
                error: Some("not a placement".into()),
                ..Outcome::default()
            });
        };
        let opts = skriv_editor::BoxOptions {
            width: w,
            height: h,
            placement: p,
            text: text.to_owned(),
        };
        self.edit(|e| e.insert_text_box((flat, offset), &opts, now))
    }

    /// The flat index of the first paragraph of text box `ord` of paragraph
    /// `flat`, or -1.
    pub fn box_first(&self, flat: usize, ord: usize) -> i32 {
        self.ed
            .as_ref()
            .and_then(|e| e.box_first_flat(flat, ord))
            .map_or(-1, |f| f as i32)
    }

    /// The text boxes (JSON): `[{p, o, first, n}]`: the paragraph anchoring
    /// each, its `ord`, the flat index of its first paragraph and how many
    /// paragraphs it has.
    pub fn text_boxes(&self) -> String {
        let v: Vec<_> = self
            .ed
            .as_ref()
            .map(|e| e.text_boxes())
            .unwrap_or_default()
            .into_iter()
            .map(|(p, o, first, n)| serde_json::json!({"p": p, "o": o, "first": first, "n": n}))
            .collect();
        serde_json::Value::from(v).to_string()
    }

    /// Where flat paragraph `flat` is if it is a text box's: `[anchoring
    /// paragraph, ord, index in the box]`, or `[]`.
    pub fn box_of(&self, flat: usize) -> Vec<u32> {
        self.ed
            .as_ref()
            .and_then(|e| e.box_of(flat))
            .map_or_else(Vec::new, |(p, o, j)| vec![p as u32, o as u32, j as u32])
    }

    /// The text box a `%tekstboks{label}` in pasted text stands for, if this
    /// document has it (JSON, a clipboard picture; `{}` if not).
    pub fn box_for_label(&self, label: &str) -> String {
        match self.ed.as_ref().and_then(|e| e.box_for_label(label)) {
            Some(p) => json(&p),
            None => "{}".into(),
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
                if a > b || (a == b && !(l.para < fb && b == l.range.end)) {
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

    // ------------------------------------------------------------- edits

    /// Type `text` at (flat, offset); line breaks split paragraphs.
    pub fn insert(&mut self, flat: usize, offset: usize, text: &str, now: f64) -> String {
        self.edit(|e| e.insert((flat, offset), text, now))
    }

    /// Delete from (fa, oa) to (fb, ob).
    pub fn delete(&mut self, fa: usize, oa: usize, fb: usize, ob: usize, now: f64) -> String {
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        self.edit(|e| e.delete((fa, oa), (fb, ob), now))
    }

    /// Replace (fa, oa)..(fa, ob) with `text` as one undo step.
    pub fn replace(&mut self, flat: usize, oa: usize, ob: usize, text: &str, now: f64) -> String {
        self.edit(|e| e.replace((flat, oa), (flat, ob), text, now))
    }

    /// Type `text` with formatting chosen at the caret. `pending` is JSON:
    /// `{bold?, italic?, underline?, strike?: bool, size?: number|null,
    /// color?, background?, font?: string|null}`; what it leaves out is as
    /// the text around it (null: no direct formatting).
    pub fn insert_formatted(
        &mut self,
        flat: usize,
        offset: usize,
        text: &str,
        pending: &str,
        now: f64,
    ) -> String {
        let v: serde_json::Value = serde_json::from_str(pending).unwrap_or_default();
        let mut props = Vec::new();
        for (k, p) in [
            ("bold", CharProp::Bold),
            ("italic", CharProp::Italic),
            ("underline", CharProp::Underline),
            ("strike", CharProp::Strike),
            ("superscript", CharProp::Superscript),
            ("subscript", CharProp::Subscript),
        ] {
            if let Some(on) = v.get(k).and_then(|x| x.as_bool()) {
                props.push(CharSet::Flag(p, on));
            }
        }
        if let Some(x) = v.get("size") {
            props.push(CharSet::Value(
                ValueProp::Size,
                x.as_f64().map(|n| n.to_string()),
            ));
        }
        for (k, p) in [
            ("color", ValueProp::Color),
            ("background", ValueProp::Background),
            ("font", ValueProp::Font),
        ] {
            if let Some(x) = v.get(k) {
                props.push(CharSet::Value(p, x.as_str().map(str::to_owned)));
            }
        }
        self.edit(|e| e.insert_formatted((flat, offset), text, &props, now))
    }

    /// Switch bold (`prop` 0), italic (1), underline (2), strikethrough (3),
    /// superscript (4) or subscript (5) on or off from (fa, oa) to (fb, ob).
    #[allow(clippy::too_many_arguments)]
    pub fn format(
        &mut self,
        fa: usize,
        oa: usize,
        fb: usize,
        ob: usize,
        prop: u8,
        on: bool,
        now: f64,
    ) -> String {
        let p = match prop {
            0 => CharProp::Bold,
            1 => CharProp::Italic,
            3 => CharProp::Strike,
            4 => CharProp::Superscript,
            5 => CharProp::Subscript,
            _ => CharProp::Underline,
        };
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        self.edit(|e| e.format((fa, oa), (fb, ob), p, on, now))
    }

    /// Set font size (`prop` 0, `value` in points, "14"), text colour (1,
    /// "#rrggbb"), background colour (2, "#rrggbb") or font (3, its name)
    /// from (fa, oa) to (fb, ob); an empty `value` removes it.
    #[allow(clippy::too_many_arguments)]
    pub fn format_value(
        &mut self,
        fa: usize,
        oa: usize,
        fb: usize,
        ob: usize,
        prop: u8,
        value: &str,
        now: f64,
    ) -> String {
        let p = match prop {
            0 => ValueProp::Size,
            2 => ValueProp::Background,
            3 => ValueProp::Font,
            _ => ValueProp::Color,
        };
        let v = (!value.is_empty()).then_some(value);
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        self.edit(|e| e.format_value((fa, oa), (fb, ob), p, v, now))
    }

    /// Align paragraphs `a` to `b`: `start`, `center`, `end` or `justify`.
    pub fn set_align(&mut self, a: usize, b: usize, align: &str, now: f64) -> String {
        self.edit(|e| e.set_align(a, b, align, now))
    }

    /// Paragraph `flat`'s layout (JSON): `{line_kind, line_value, left,
    /// right, first, before, after, tabs: [{pos, kind}], keep_next,
    /// keep_together, page_break, list}`, lengths in centimetres.
    pub fn para_values(&self, flat: usize) -> String {
        self.ed
            .as_ref()
            .map(|e| json(&e.para_values(flat)))
            .unwrap_or_else(|| "null".into())
    }

    /// Change paragraphs `a` to `b` (JSON: any of `left`, `right`, `first`,
    /// `before`, `after` in cm, `line: {kind: "percent"|"exact"|"atleast",
    /// value}`, `keep_next`, `keep_together`, `page_break`; `null` goes
    /// back to the style, what is absent stays) as one undo step.
    pub fn set_paragraph(&mut self, a: usize, b: usize, change: &str, now: f64) -> String {
        match serde_json::from_str::<skriv_editor::ParaChange>(change) {
            Ok(c) => self.edit(|e| e.set_paragraph(a, b, &c, now)),
            Err(err) => json(&Outcome {
                ok: false,
                error: Some(format!("not a paragraph change: {err}")),
                ..Outcome::default()
            }),
        }
    }

    /// Move paragraphs `a` to `b` by `delta` cm (Increase and Decrease
    /// indent; list items are left alone).
    pub fn change_indent(&mut self, a: usize, b: usize, delta: f64, now: f64) -> String {
        self.edit(|e| e.change_indent(a, b, delta, now))
    }

    /// Add 12 pt of space before (or after) paragraphs `a` to `b`, or take
    /// away what the first has.
    pub fn toggle_space(&mut self, a: usize, b: usize, before: bool, now: f64) -> String {
        self.edit(|e| e.toggle_space(a, b, before, now))
    }

    /// A tab stop (`left`, `center`, `right`, `decimal`) at `pos` cm on
    /// paragraphs `a` to `b`.
    pub fn set_tab_stop(&mut self, a: usize, b: usize, pos: f64, kind: &str, now: f64) -> String {
        self.edit(|e| e.set_tab_stop(a, b, pos, kind, now))
    }

    /// Take away the tab stop at `pos` cm on paragraphs `a` to `b`.
    pub fn clear_tab_stop(&mut self, a: usize, b: usize, pos: f64, now: f64) -> String {
        self.edit(|e| e.clear_tab_stop(a, b, pos, now))
    }

    /// Take away every tab stop on paragraphs `a` to `b`.
    pub fn clear_tab_stops(&mut self, a: usize, b: usize, now: f64) -> String {
        self.edit(|e| e.clear_tab_stops(a, b, now))
    }

    /// A page break at (flat, offset): the text after it starts a new page.
    pub fn insert_page_break(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.insert_page_break((flat, offset), now))
    }

    /// A tab (`text:tab`) at (flat, offset).
    pub fn insert_tab(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.insert_tab((flat, offset), now))
    }

    /// Give the text from (fa, oa) to (fb, ob) a language (`"da"`, `"en"`,
    /// `"zxx"` for no proofing, `"auto"` to take the direct language off);
    /// with a caret, the whole paragraph. One undo step.
    #[allow(clippy::too_many_arguments)]
    pub fn set_language(
        &mut self,
        fa: usize,
        oa: usize,
        fb: usize,
        ob: usize,
        lang: &str,
        now: f64,
    ) -> String {
        let Some(choice) = skriv_editor::LangChoice::parse(lang) else {
            return json(&Outcome {
                ok: false,
                error: Some(format!("no such language: {lang}")),
                ..Outcome::default()
            });
        };
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        self.edit(|e| e.set_language((fa, oa), (fb, ob), choice, now))
    }

    /// The language at (fa, oa)..(fb, ob), or at a caret (JSON): `{lang:
    /// "da"|"en"|"zxx"|<code>|null, mixed, direct}`; null: none set, so
    /// Danish and English are proofed together.
    pub fn language_at(&self, fa: usize, oa: usize, fb: usize, ob: usize) -> String {
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        self.ed
            .as_ref()
            .map(|e| json(&e.language_at((fa, oa), (fb, ob))))
            .unwrap_or_else(|| "null".into())
    }

    /// The languages set in paragraph `flat`, for the proofer: `[start,
    /// end, code, …]` in characters, code 1 Danish, 2 English, 3 not
    /// proofed; text with no language is not listed.
    pub fn language_runs(&self, flat: usize) -> Vec<u32> {
        self.ed
            .as_ref()
            .map(|e| e.language_runs(flat))
            .unwrap_or_default()
    }

    /// How many edits were followed incrementally and how many derived the
    /// whole document again (JSON `[incremental, full]`), for measuring.
    pub fn derivations(&self) -> String {
        self.ed
            .as_ref()
            .map(|e| json(&e.derivations()))
            .unwrap_or_else(|| "[0,0]".into())
    }

    /// The selection from (fa, oa) to (fb, ob) as clipboard blocks (JSON:
    /// an array of `{runs: [{text, b?, i?, u?, s?, size?, color?, bg?,
    /// font?, marks?}],
    /// style?, heading?, list?: {ordered, level}, table?: [[[block]]]}`).
    pub fn copy_blocks(&self, fa: usize, oa: usize, fb: usize, ob: usize) -> String {
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        self.ed
            .as_ref()
            .map(|e| json(&e.copy_blocks((fa, oa), (fb, ob))))
            .unwrap_or_else(|| "[]".into())
    }

    /// Replace the selection from (fa, oa) to (fb, ob) with clipboard blocks
    /// (the JSON `copy_blocks` gives) as one undo step.
    pub fn paste_blocks(
        &mut self,
        fa: usize,
        oa: usize,
        fb: usize,
        ob: usize,
        blocks: &str,
        now: f64,
    ) -> String {
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        match serde_json::from_str::<Vec<skriv_editor::PasteBlock>>(blocks) {
            Ok(b) => self.edit(|e| e.paste_blocks((fa, oa), (fb, ob), &b, now)),
            Err(err) => json(&Outcome {
                ok: false,
                error: Some(format!("not clipboard blocks: {err}")),
                ..Outcome::default()
            }),
        }
    }

    /// The formatting from (fa, oa) to (fb, ob), or at a caret (JSON):
    /// `{bold, italic, underline, strike, size, mixed_size, direct_size,
    /// color, mixed_color, direct_color, background, mixed_background,
    /// direct_background, font, mixed_font, direct_font, superscript,
    /// subscript, align}`.
    pub fn char_values(&self, fa: usize, oa: usize, fb: usize, ob: usize) -> String {
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        self.ed
            .as_ref()
            .map(|e| json(&e.char_values((fa, oa), (fb, ob))))
            .unwrap_or_else(|| "null".into())
    }

    /// Paragraph `flat`'s style (JSON): `{name, display, direct: [..]}`.
    pub fn para_style(&self, flat: usize) -> String {
        self.ed
            .as_ref()
            .map(|e| json(&e.para_style(flat)))
            .unwrap_or_else(|| "null".into())
    }

    /// The document's paragraph styles (JSON): `[{name, display, level}]`.
    pub fn styles(&self) -> String {
        self.ed
            .as_ref()
            .map(|e| json(&e.styles()))
            .unwrap_or_else(|| "[]".into())
    }

    /// Give paragraphs `a` to `b` the paragraph style `name`.
    pub fn set_style(&mut self, a: usize, b: usize, name: &str, now: f64) -> String {
        self.edit(|e| e.set_style(a, b, name, now))
    }

    /// Bulleted (`numbered` false) or numbered list on paragraphs `a` to
    /// `b`: makes one, switches kind, or, if it is that kind, takes it away.
    pub fn toggle_list(&mut self, a: usize, b: usize, numbered: bool, now: f64) -> String {
        let k = if numbered {
            ListKind::Number
        } else {
            ListKind::Bullet
        };
        self.edit(|e| e.toggle_list(a, b, k, now))
    }

    /// Tab (`deeper`) or Shift+Tab in a list item.
    pub fn indent(&mut self, flat: usize, deeper: bool, now: f64) -> String {
        self.edit(|e| e.indent(flat, deeper, now))
    }

    /// A table of `rows` by `cols` after the block holding paragraph `flat`.
    pub fn insert_table(&mut self, flat: usize, rows: usize, cols: usize, now: f64) -> String {
        self.edit(|e| e.insert_table(flat, rows, cols, now))
    }

    /// A row above or below the one holding paragraph `flat`.
    pub fn insert_row(&mut self, flat: usize, below: bool, now: f64) -> String {
        self.edit(|e| e.insert_row(flat, below, now))
    }

    pub fn delete_row(&mut self, flat: usize, now: f64) -> String {
        self.edit(|e| e.delete_row(flat, now))
    }

    /// A column left or right of the one holding paragraph `flat`.
    pub fn insert_col(&mut self, flat: usize, right: bool, now: f64) -> String {
        self.edit(|e| e.insert_col(flat, right, now))
    }

    pub fn delete_col(&mut self, flat: usize, now: f64) -> String {
        self.edit(|e| e.delete_col(flat, now))
    }

    /// Tab (or Shift+Tab) in a table cell: moves to the next (previous) cell,
    /// or adds a row after the last. The outcome's caret says where; an
    /// outcome with `ok` false and no error means paragraph `flat` is not in
    /// a table.
    pub fn table_tab(&mut self, flat: usize, back: bool, now: f64) -> String {
        match self.ed.as_mut().and_then(|e| e.table_tab(flat, back, now)) {
            Some(o) => json(&o),
            None => json(&Outcome::default()),
        }
    }

    /// Whether paragraph `flat` is in a table cell.
    pub fn in_table(&self, flat: usize) -> bool {
        self.ed.as_ref().is_some_and(|e| e.in_table(flat))
    }

    /// The list paragraph `flat` is an item of: 0 none, 1 bulleted, 2 numbered.
    pub fn list_kind(&self, flat: usize) -> u8 {
        match self.ed.as_ref().and_then(|e| e.list_kind(flat)) {
            None => 0,
            Some(ListKind::Bullet) => 1,
            Some(ListKind::Number) => 2,
        }
    }

    /// How deep list item `flat` is nested: 0 at the top level (also for a
    /// paragraph that is not in a list; see `list_kind`).
    pub fn list_level(&self, flat: usize) -> usize {
        self.ed
            .as_ref()
            .and_then(|e| e.list_level(flat))
            .unwrap_or(0)
    }

    /// Split the paragraph at (flat, offset) (Enter).
    pub fn split(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.split((flat, offset), now))
    }

    /// Insert a new, empty footnote (or endnote) at (flat, offset): cited
    /// with the next number, one empty paragraph in its body. The caret is
    /// after the citation. Which note it is: the paragraph's last one
    /// before the caret (see [`Session::note_at`]).
    pub fn insert_note(&mut self, flat: usize, offset: usize, endnote: bool, now: f64) -> String {
        self.edit(|e| e.insert_note((flat, offset), endnote, now))
    }

    /// The date and time formats, shown as the clock has them (JSON:
    /// `[{id, kind: "date"|"time", sample}]`). Empty before the clock is set.
    pub fn date_time_formats(&self) -> String {
        match (self.ed.as_ref(), skriv_layout::from_model::clock()) {
            (Some(e), Some(c)) => json(&e.date_time_formats(&c)),
            _ => "[]".into(),
        }
    }

    /// The date or time in format `id` at (flat, offset): an automatic field
    /// (`auto`) or the text as it reads now. One undo step.
    pub fn insert_date_time(
        &mut self,
        flat: usize,
        offset: usize,
        id: &str,
        auto: bool,
        now: f64,
    ) -> String {
        let Some(c) = skriv_layout::from_model::clock() else {
            return json(&Outcome {
                ok: false,
                error: Some("the clock is not set".into()),
                ..Outcome::default()
            });
        };
        self.edit(|e| e.insert_date_time((flat, offset), id, auto, &c, now))
    }

    /// Whether the document has a table of contents.
    pub fn has_toc(&self) -> bool {
        self.ed.as_ref().is_some_and(Editor::has_toc)
    }

    /// Whether paragraph `flat` is in a table of contents.
    pub fn toc_at(&self, flat: usize) -> bool {
        self.ed.as_ref().is_some_and(|e| e.toc_at(flat))
    }

    /// A new table of contents at (flat, offset): the headings 1 to 3 with
    /// their pages. One undo step.
    pub fn insert_toc(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.insert_toc((flat, offset), now))
    }

    /// Make the entries of every table of contents again from the headings
    /// and the pages. One undo step; an up-to-date table is left as it is.
    pub fn update_toc(&mut self, now: f64) -> String {
        self.edit(|e| e.update_toc(now))
    }

    /// Show the clock in the automatic date and time fields (not an edit).
    pub fn refresh_fields(&mut self) -> String {
        self.edit(Editor::refresh_fields)
    }

    /// The link the caret at (flat, offset) is in or touches (JSON:
    /// `{href, text, from, to, internal, safe}`, `from` and `to` offsets in
    /// the paragraph), or `null`.
    pub fn link_at(&self, flat: usize, offset: usize) -> String {
        json(&self.ed.as_ref().and_then(|e| e.link_at((flat, offset))))
    }

    /// Link (fa, oa) to (fb, ob) to `href`, showing `text` (empty: the
    /// selected text). See `skriv_editor::Editor::set_link`.
    #[allow(clippy::too_many_arguments)]
    pub fn set_link(
        &mut self,
        fa: usize,
        oa: usize,
        fb: usize,
        ob: usize,
        text: &str,
        href: &str,
        now: f64,
    ) -> String {
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        self.edit(|e| e.set_link((fa, oa), (fb, ob), text, href, now))
    }

    /// Take the link off (fa, oa) to (fb, ob), or off the link at the caret.
    pub fn remove_link(&mut self, fa: usize, oa: usize, fb: usize, ob: usize, now: f64) -> String {
        let (fb, ob) = self.focus(fa, oa, fb, ob);
        self.edit(|e| e.remove_link((fa, oa), (fb, ob), now))
    }

    /// The address to store for what was typed, or why not (JSON:
    /// `{href}` or `{error}`, with `empty`, `space` or `scheme`).
    pub fn check_link(&self, raw: &str) -> String {
        match skriv_editor::check_href(raw) {
            Ok(href) => json(&serde_json::json!({ "href": href })),
            Err(e) => json(&serde_json::json!({ "error": e.code() })),
        }
    }

    /// Where the bookmark `name` is (JSON `[flat, offset]`, or `[]`).
    pub fn bookmark(&self, name: &str) -> String {
        self.ed
            .as_ref()
            .and_then(|e| e.bookmark(name))
            .map_or_else(|| "[]".into(), |p| json(&p))
    }

    /// The text of the `k`-th note cited in paragraph `flat`, one note
    /// paragraph per line.
    pub fn note_text(&self, flat: usize, k: usize) -> String {
        self.ed
            .as_ref()
            .and_then(|e| e.note_text(flat, k))
            .unwrap_or_default()
    }

    /// Where paragraph `flat` is if it is a note's (JSON `[citing, k, j]`:
    /// the flat index of the paragraph citing the note, the note's index
    /// among that paragraph's notes, the paragraph's index in the note), else
    /// `[]`. Note paragraphs are numbered after the body's (`para_count`
    /// counts only the body's): `note_para_count` of them follow.
    pub fn note_of(&self, flat: usize) -> String {
        self.ed
            .as_ref()
            .and_then(|e| e.note_of(flat))
            .map_or_else(|| "[]".into(), |n| json(&n))
    }

    /// How many note paragraphs follow the body's in flat numbering.
    pub fn note_para_count(&self) -> usize {
        self.ed.as_ref().map_or(0, |e| e.input().note_paras().len())
    }

    /// The note paragraphs (JSON): `[{id, flat, note: [citing, k, j],
    /// label, at, endnote, locked}]`, in flat order; `label` is the note's
    /// stored citation ("1") and `at` where it sits in the citing
    /// paragraph's text (characters).
    pub fn note_structure(&self) -> String {
        let Some(ed) = &self.ed else {
            return "[]".into();
        };
        let input = ed.input();
        let body = input.paras();
        let base = input.body_len();
        let v: Vec<_> = input
            .note_paras()
            .into_iter()
            .enumerate()
            .map(|(i, (c, k, j, p))| {
                let n = body.get(c).and_then(|b| b.notes.get(k));
                serde_json::json!({
                    "id": p.id, "flat": base + i, "note": [c, k, j],
                    "label": n.map_or("", |n| n.label.as_str()),
                    "at": n.map_or(0, |n| n.at),
                    "endnote": n.is_some_and(|n| n.endnote),
                    "locked": !ed.editable(base + i),
                })
            })
            .collect();
        serde_json::Value::from(v).to_string()
    }

    /// Which note of paragraph `flat` is cited at character `offset`:
    /// its index among the paragraph's notes, or -1 (the citation's
    /// characters count, and the position right after it).
    pub fn note_at(&self, flat: usize, offset: usize) -> i32 {
        let Some(ed) = &self.ed else { return -1 };
        let Some(p) = ed.input().paras().get(flat).copied() else {
            return -1;
        };
        p.notes
            .iter()
            .position(|n| offset >= n.at && offset <= n.at + n.label.chars().count())
            .map_or(-1, |k| k as i32)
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

    /// Replace the text of the `k`-th note cited in paragraph `flat`, one
    /// note paragraph per line (one undo step).
    pub fn set_note_text(&mut self, flat: usize, k: usize, text: &str, now: f64) -> String {
        self.edit(|e| e.set_note_text(flat, k, text, now))
    }

    /// Insert a picture (the bytes of a PNG, JPEG, GIF, WebP or SVG file)
    /// at (flat, offset), in the line, one undo step. An outcome with the
    /// error `unsupported` (not such a file) or `too-large` (over 20 MB)
    /// when refused.
    pub fn insert_picture(
        &mut self,
        flat: usize,
        offset: usize,
        bytes: Vec<u8>,
        now: f64,
    ) -> String {
        self.edit(|e| e.insert_picture((flat, offset), bytes, now))
    }

    /// Make the `ord`-th picture of paragraph `flat` `w` by `h` points
    /// (one undo step).
    pub fn resize_picture(&mut self, flat: usize, ord: usize, w: f32, h: f32, now: f64) -> String {
        self.edit(|e| e.resize_picture(flat, ord, w, h, now))
    }

    /// Set the alternative text of the `ord`-th picture of paragraph
    /// `flat` (empty removes it; one undo step).
    pub fn set_picture_alt(&mut self, flat: usize, ord: usize, text: &str, now: f64) -> String {
        self.edit(|e| e.set_picture_alt(flat, ord, text, now))
    }

    /// Trim picture `ord` of paragraph `flat` to the fractions `top`, `right`,
    /// `bottom`, `left` of the whole picture (one undo step; the frame keeps the
    /// picture's scale).
    #[allow(clippy::too_many_arguments)]
    pub fn crop_picture(
        &mut self,
        flat: usize,
        ord: usize,
        top: f32,
        right: f32,
        bottom: f32,
        left: f32,
        now: f64,
    ) -> String {
        self.edit(|e| e.crop_picture(flat, ord, [top, right, bottom, left], now))
    }

    /// Take the crop off a picture (one undo step).
    pub fn reset_crop(&mut self, flat: usize, ord: usize, now: f64) -> String {
        self.edit(|e| e.reset_crop(flat, ord, now))
    }

    /// Turn a picture to `deg` degrees clockwise (one undo step).
    pub fn rotate_picture(&mut self, flat: usize, ord: usize, deg: f32, now: f64) -> String {
        self.edit(|e| e.rotate_picture(flat, ord, deg, now))
    }

    /// Turn a picture by `delta` degrees clockwise (one undo step).
    pub fn rotate_picture_by(&mut self, flat: usize, ord: usize, delta: f32, now: f64) -> String {
        self.edit(|e| e.rotate_picture_by(flat, ord, delta, now))
    }

    /// What `Billedtekst…` offers for picture or box `ord` of paragraph `flat`
    /// (a negative `ord` means the table the paragraph is in): `{label,
    /// above}`, or `null` when it has a caption already or cannot have one.
    pub fn caption_defaults(&self, flat: usize, ord: i32) -> String {
        let o = usize::try_from(ord).ok();
        match self.ed.as_ref().and_then(|e| e.caption_defaults(flat, o)) {
            Some(c) => json(&serde_json::json!({ "label": c.label, "above": c.above })),
            None => "null".into(),
        }
    }

    /// Give picture or box `ord` of paragraph `flat` (a negative `ord`: the
    /// table the paragraph is in) a numbered caption (one undo step).
    pub fn add_caption(
        &mut self,
        flat: usize,
        ord: i32,
        label: &str,
        above: bool,
        text: &str,
        now: f64,
    ) -> String {
        let o = usize::try_from(ord).ok();
        let opts = skriv_editor::CaptionOptions {
            label: label.to_owned(),
            above,
            text: text.to_owned(),
        };
        self.edit(|e| e.add_caption(flat, o, &opts, now))
    }

    /// What a reference can point at, in document order, for the picker:
    /// `[{key, group, label, number, text, level}]`, `group` one of
    /// `figures`, `tables`, `headings`, `notes`.
    pub fn xref_targets(&self) -> String {
        let Some(e) = self.ed.as_ref() else {
            return "[]".into();
        };
        let v: Vec<_> = e
            .xref_targets()
            .iter()
            .filter(|t| !matches!(t.kind, skriv_layout::xref::TKind::Bookmark))
            .map(|t| {
                serde_json::json!({
                    "key": t.key,
                    "group": skriv_editor::Editor::xref_group(t),
                    "label": t.label,
                    "number": t.number,
                    "text": t.text,
                    "level": t.level,
                })
            })
            .collect();
        json(&v)
    }

    /// Put a reference to target `key` at the caret place, shown as `format`
    /// (`category-and-value`, `value`, `page`, `direction`, `text`,
    /// `number`); `with_word` puts "side " before a page number (one undo
    /// step).
    pub fn insert_reference(
        &mut self,
        flat: usize,
        offset: usize,
        key: &str,
        format: &str,
        with_word: bool,
        now: f64,
    ) -> String {
        self.edit(|e| e.insert_reference((flat, offset), key, format, with_word, now))
    }

    /// The references whose target is gone: `[[flat, offset, text]]`.
    pub fn broken_references(&self) -> String {
        match self.ed.as_ref() {
            Some(e) => json(&e.broken_references()),
            None => "[]".into(),
        }
    }

    /// The reference at `(flat, offset)`: `null` when there is none,
    /// `"broken"` when its target is gone, else `[flat, offset]` of the
    /// target.
    pub fn reference_target(&self, flat: usize, offset: usize) -> String {
        match self
            .ed
            .as_ref()
            .and_then(|e| e.reference_target(flat, offset))
        {
            None => "null".into(),
            Some(None) => "\"broken\"".into(),
            Some(Some(p)) => json(&[p.0, p.1]),
        }
    }

    /// The clipboard token (`%ref{Figur 3}`) of the reference at
    /// `(flat, offset)`, or empty.
    pub fn reference_token(&self, flat: usize, offset: usize) -> String {
        self.ed
            .as_ref()
            .and_then(|e| e.reference_token(flat, offset))
            .unwrap_or_default()
    }

    /// Paste of a `%ref{label}` token: a reference again if one target has
    /// that label (one undo step), else `null` and the caller pastes text.
    pub fn paste_reference_token(
        &mut self,
        flat: usize,
        offset: usize,
        label: &str,
        now: f64,
    ) -> String {
        match self
            .ed
            .as_mut()
            .and_then(|e| e.paste_reference_token((flat, offset), label, now))
        {
            Some(o) => json(&o),
            None => "null".into(),
        }
    }

    /// How far a picture is turned (degrees clockwise) and what is cut off it
    /// (top, right, bottom, left, fractions): `[deg, t, r, b, l]`.
    pub fn picture_look(&self, flat: usize, ord: usize) -> Vec<f32> {
        let Some(e) = self.ed.as_ref() else {
            return vec![0.0; 5];
        };
        let c = e.picture_crop(flat, ord).unwrap_or([0.0; 4]);
        vec![e.picture_rotation(flat, ord), c[0], c[1], c[2], c[3]]
    }

    /// Insert a picture placed as `mode` (`inline`, `ht`, `hb`, `square`,
    /// `topbottom`, `behind`, `front`; for the last four `anchor` is `char`,
    /// `para` or `page`).
    #[allow(clippy::too_many_arguments)]
    pub fn insert_picture_as(
        &mut self,
        flat: usize,
        offset: usize,
        bytes: Vec<u8>,
        mode: &str,
        anchor: &str,
        now: f64,
    ) -> String {
        let Some(p) = skriv_editor::Placement::parse(mode, anchor) else {
            return json(&Outcome {
                ok: false,
                error: Some("not a placement".into()),
                ..Outcome::default()
            });
        };
        self.edit(|e| e.insert_picture_as((flat, offset), bytes, p, now))
    }

    /// Give the `ord`-th picture of paragraph `flat` a placement (names as
    /// for `insert_picture_as`): one undo step.
    pub fn set_picture_placement(
        &mut self,
        flat: usize,
        ord: usize,
        mode: &str,
        anchor: &str,
        now: f64,
    ) -> String {
        let Some(p) = skriv_editor::Placement::parse(mode, anchor) else {
            return json(&Outcome {
                ok: false,
                error: Some("not a placement".into()),
                ..Outcome::default()
            });
        };
        self.edit(|e| e.set_picture_placement(flat, ord, p, now))
    }

    /// The placement of the `ord`-th picture of paragraph `flat`:
    /// `{mode, anchor}` (see `insert_picture_as`), or `{}` for one placed by
    /// its file's own style.
    pub fn picture_placement(&self, flat: usize, ord: usize) -> String {
        match self
            .ed
            .as_ref()
            .and_then(|e| e.picture_placement(flat, ord))
        {
            Some(p) => {
                let (mode, anchor) = p.names();
                json(&serde_json::json!({ "mode": mode, "anchor": anchor }))
            }
            None => "{}".into(),
        }
    }

    /// Move the `ord`-th picture of paragraph `flat` to the text position
    /// (`to_flat`, `to_offset`): its anchor goes there. One undo step.
    pub fn move_picture(
        &mut self,
        flat: usize,
        ord: usize,
        to_flat: usize,
        to_offset: usize,
        now: f64,
    ) -> String {
        self.edit(|e| e.move_picture(flat, ord, (to_flat, to_offset), now))
    }

    /// Nudge a floating picture (a wrap mode) by `dx`, `dy` points. One undo step.
    pub fn nudge_picture(&mut self, flat: usize, ord: usize, dx: f32, dy: f32, now: f64) -> String {
        self.edit(|e| e.nudge_picture(flat, ord, dx, dy, now))
    }

    /// The picture a `%fig{label}` in pasted text stands for, if this
    /// document has it (JSON, a clipboard picture; `{}` if not).
    pub fn picture_for_label(&self, label: &str) -> String {
        self.ed
            .as_ref()
            .and_then(|e| e.picture_for_label(label))
            .map_or_else(|| "{}".into(), |p| json(&p))
    }

    /// Take the `ord`-th picture of paragraph `flat` out (one undo step).
    pub fn remove_picture(&mut self, flat: usize, ord: usize, now: f64) -> String {
        self.edit(|e| e.remove_picture(flat, ord, now))
    }

    pub fn undo(&mut self) -> String {
        self.edit(Editor::undo)
    }

    pub fn redo(&mut self) -> String {
        self.edit(Editor::redo)
    }

    pub fn can_undo(&self) -> bool {
        self.ed.as_ref().is_some_and(Editor::can_undo)
    }

    pub fn can_redo(&self) -> bool {
        self.ed.as_ref().is_some_and(Editor::can_redo)
    }

    /// Edited since the last save.
    pub fn edited(&self) -> bool {
        self.ed.as_ref().is_some_and(Editor::edited)
    }

    /// Whether paragraph `flat` can be edited.
    pub fn editable(&self, flat: usize) -> bool {
        self.ed.as_ref().is_some_and(|e| e.editable(flat))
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

    /// Replace ranges with `text` as one undo step (find and replace).
    /// `ranges` is `[flat, from, to, …]` in characters, each inside one
    /// paragraph. The outcome has `replaced` and `skipped` besides the usual.
    pub fn replace_all(&mut self, ranges: &[u32], text: &str, now: f64) -> String {
        let rs: Vec<_> = ranges
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| {
                (
                    (c[0] as usize, c[1] as usize),
                    (c[0] as usize, c[2] as usize),
                )
            })
            .collect();
        let Some(ed) = self.ed.as_mut() else {
            return json(&Outcome {
                ok: false,
                error: Some("no document".into()),
                ..Outcome::default()
            });
        };
        let r = ed.replace_all(&rs, text, now);
        let mut v = serde_json::to_value(&r.outcome).unwrap_or_default();
        v["replaced"] = r.replaced.into();
        v["skipped"] = r.skipped.into();
        v.to_string()
    }

    /// The document as ODT bytes.
    pub fn save(&mut self) -> Result<Vec<u8>, JsError> {
        let ed = self
            .ed
            .as_mut()
            .ok_or_else(|| JsError::new("no document"))?;
        let saved = ed.save().map_err(|e| JsError::new(&e))?;
        self.rebased = saved.rebased;
        Ok(saved.bytes)
    }

    /// The format the open document was read from: `"docx"` or `"odt"`.
    pub fn origin_format(&self) -> String {
        if self.origin_docx.is_some() {
            "docx"
        } else {
            "odt"
        }
        .into()
    }

    /// The Word document the open one was read from (empty for an ODT): what
    /// `odt_to_docx` takes to keep the parts skriv does not edit.
    pub fn origin_docx(&self) -> Vec<u8> {
        self.origin_docx.clone().unwrap_or_default()
    }

    /// DOCX bytes for the ODT a [`Session::save`] returned. A document
    /// that was opened as DOCX keeps every part skriv does not edit; any
    /// other gets a fresh package.
    #[cfg(feature = "docx")]
    pub fn to_docx(&self, odt: Vec<u8>) -> Result<Vec<u8>, JsError> {
        skriv_docx::odt_to_docx(&odt, self.origin_docx.as_deref())
            .map_err(|e| JsError::new(&e.to_string()))
    }

    /// The document as DOCX bytes (a save, then [`Session::to_docx`]).
    #[cfg(feature = "docx")]
    pub fn save_docx(&mut self) -> Result<Vec<u8>, JsError> {
        let odt = self.save()?;
        self.to_docx(odt)
    }

    /// Whether the last [`Session::save`] made the saved bytes the baseline:
    /// the next save copies untouched elements from them, and a snapshot
    /// taken now belongs to them. If false, the baseline is still the file
    /// the document was opened from.
    pub fn rebased(&self) -> bool {
        self.rebased
    }

    /// Check every edit's derived state against a fresh derivation, and
    /// panic at the first that differs (debug builds only: for diagnosis).
    #[cfg(debug_assertions)]
    pub fn set_verify(&mut self, on: bool) {
        if let Some(e) = self.ed.as_mut() {
            e.set_verify(on);
        }
    }

    /// The layout hash of the current pages (determinism checks).
    pub fn hash(&self) -> String {
        format!("{:016x}", skriv_layout::layout_hash(self.pages()))
    }
}

impl Session {
    /// The selection's focus `(fb, ob)` kept in the region (the body, or one
    /// note) its anchor `(fa, oa)` is in.
    fn focus(&self, fa: usize, oa: usize, fb: usize, ob: usize) -> (usize, usize) {
        match &self.ed {
            Some(e) => e.clamp((fa, oa), (fb, ob)),
            None => (fb, ob),
        }
    }

    fn pages(&self) -> &Pages {
        static EMPTY: Pages = Pages { pages: Vec::new() };
        self.ed.as_ref().map_or(&EMPTY, Editor::pages)
    }

    fn edit(&mut self, f: impl FnOnce(&mut Editor) -> Outcome) -> String {
        match self.ed.as_mut() {
            Some(e) => json(&f(e)),
            None => json(&Outcome {
                ok: false,
                error: Some("no document".into()),
                ..Outcome::default()
            }),
        }
    }
}

/// Where each paragraph's lines start on a page and the next one, for
/// finding where the line after one starts.
struct LineStarts(std::collections::HashMap<usize, Vec<usize>>);

impl LineStarts {
    fn new(pages: &Pages, page: usize) -> Self {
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
    fn after(&self, l: &Line) -> Option<usize> {
        let v = self.0.get(&l.para)?;
        let least = l.range.end.max(l.range.start + 1);
        v.get(v.partition_point(|s| *s < least)).copied()
    }
}

/// A line as the view reads it (see [`Session::page`]); `next` is where the
/// next line of its paragraph starts, so the last run carries the
/// whitespace collapsed at the end of the line.
fn line_json(l: &Line, text: &[char], next: usize) -> serde_json::Value {
    let n = l.runs.len();
    let runs: Vec<_> = l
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
            serde_json::json!([
                r.x,
                r.width,
                s,
                r.range.start,
                r.font,
                r.size,
                r.bold,
                r.italic,
                r.word_spacing,
                r.underline,
                r.color,
                r.strike,
                r.background,
                r.raise,
                r.leader.map(String::from)
            ])
        })
        .collect();
    serde_json::json!({
        "id": l.id, "p": l.para, "y": l.y, "h": l.height, "b": l.baseline,
        "s": l.range.start, "e": next.max(l.range.end), "hy": l.hyphen,
        "x0": l.carets.first(), "runs": runs,
    })
}

/// Lines of a header, a footer, a note or a text box, as drawn: `texts[i]` is
/// the text of line `i`'s paragraph.
fn lines_json(lines: &[skriv_layout::Line], texts: &[String]) -> Vec<serde_json::Value> {
    lines
        .iter()
        .zip(texts)
        .enumerate()
        .map(|(i, (l, t))| {
            let text: Vec<char> = t.chars().collect();
            // Where the next line of the same paragraph starts (lines of one
            // paragraph share an ID): a line's last run ends there, not at
            // the paragraph's end.
            let next = lines[i + 1..]
                .iter()
                .find(|m| m.id == l.id && m.para == l.para && m.range.start >= l.range.end)
                .map_or(text.len(), |m| m.range.start);
            let mut v = line_json(l, &text, next);
            v["p"] = if l.para == skriv_layout::FURNITURE || skriv_layout::hf_ord(l.para).is_some()
            {
                (-1).into()
            } else {
                l.para.into()
            };
            v
        })
        .collect()
}

fn furniture_json(f: &skriv_layout::Furniture, ed: Option<&skriv_editor::Editor>) -> String {
    let lines = lines_json(&f.lines, &f.texts);
    // A second anchor of a picture anchored twice has no size: not drawn.
    let images: Vec<_> = f
        .images
        .iter()
        .filter(|i| i.w > 0.0 || i.h > 0.0)
        .map(|i| image_json(i, ed))
        .collect();
    serde_json::json!({
        "lines": lines, "images": images, "cells": f.cells, "rule": f.rule,
    })
    .to_string()
}

fn image_json(
    i: &skriv_layout::PlacedImage,
    ed: Option<&skriv_editor::Editor>,
) -> serde_json::Value {
    let mut v = serde_json::json!({
        "id": i.id, "o": i.ord, "t": i.at, "p": if i.para == skriv_layout::FURNITURE { -1 } else { i.para as i64 },
        "a": match i.anchor {
            skriv_layout::input::ImgAnchor::AsChar => "char",
            skriv_layout::input::ImgAnchor::Para => "para",
            skriv_layout::input::ImgAnchor::Page => "page",
        },
        "x": i.x, "y": i.y, "w": i.w, "h": i.h, "href": i.href, "alt": i.alt,
        // The anchor is a character (a chip on screen); drawn over the text.
        "c": i.chip, "f": i.front,
    });
    // Turned and trimmed. `r`: degrees clockwise; `pw`, `ph`: the picture's own size
    // (it is drawn at the centre of the box `x, y, w, h`); `cl`: what is cut off,
    // as fractions of the picture (top, right, bottom, left).
    if i.look.rot != 0.0 {
        v["r"] = i.look.rot.into();
        v["pw"] = i.look.pw.into();
        v["ph"] = i.look.ph.into();
    }
    if let Some(cl) = ed.and_then(|e| e.clip_fractions(&i.href, i.look.clip)) {
        v["cl"] = serde_json::json!(cl);
    }
    // A text box or a shape: `bx` is its look (kind, fill, outline colour and
    // width, padding), `in` the lines of its text from its top left corner.
    if let Some(b) = &i.look.boxed {
        use skriv_layout::input::ShapeKind as K;
        v["bx"] = serde_json::json!({
            "k": match b.kind {
                K::Rect => "rect", K::RoundRect => "round", K::Ellipse => "ellipse",
                K::Line(false) => "line", K::Line(true) => "line-up", K::Placeholder => "ph",
            },
            "f": b.fill, "s": b.stroke, "w": b.stroke_w, "pad": b.pad,
            "l": b.live,
        });
        // A captioned picture: the picture is part of the frame, `h` points
        // high, at the top (the text below it) or at the foot.
        if let Some(c) = &b.pic {
            v["bx"]["pic"] = serde_json::json!({ "h": c.h, "above": c.above });
        }
        if let Some(inner) = &i.look.inner {
            v["in"] = serde_json::Value::Array(lines_json(&inner.lines, &inner.texts));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_of_the_next_line_is_what_a_scan_of_two_pages_finds() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let pages = s.pages();
        assert!(!pages.pages.is_empty());
        for index in 0..pages.pages.len() {
            let starts = LineStarts::new(pages, index);
            for l in &pages.pages[index].lines {
                let scan = pages
                    .pages
                    .iter()
                    .skip(index)
                    .take(2)
                    .flat_map(|p| p.lines.iter())
                    .filter(|m| {
                        m.para == l.para
                            && m.range.start >= l.range.end
                            && m.range.start > l.range.start
                    })
                    .map(|m| m.range.start)
                    .min();
                assert_eq!(starts.after(l), scan, "page {index} line {:?}", l.range);
            }
        }
    }

    #[test]
    fn unframe_reports_truncation_without_overflowing() {
        use crate::collab::unframe;
        let frame = |b: &[u8]| {
            let mut v = (b.len() as u32).to_le_bytes().to_vec();
            v.extend_from_slice(b);
            v
        };
        let mut ok = frame(b"ab");
        ok.extend(frame(b""));
        ok.extend(frame(b"xyz"));
        let (u, e) = unframe(&ok);
        assert_eq!((u.len(), e), (3, None));
        // A header cut short keeps the whole frames before it.
        let mut cut = frame(b"ab");
        cut.extend_from_slice(&[1, 0]);
        let (u, e) = unframe(&cut);
        assert_eq!(u.len(), 1);
        assert_eq!(e.as_deref(), Some("truncated update header"));
        // A body cut short.
        let mut cut = frame(b"ab");
        cut.extend_from_slice(&[5, 0, 0, 0, 1]);
        let (u, e) = unframe(&cut);
        assert_eq!(u.len(), 1);
        assert_eq!(e.as_deref(), Some("truncated update"));
        // A length near usize::MAX (on 32-bit targets: u32::MAX) never
        // overflows the end of the range.
        let (u, e) = unframe(&[0xff, 0xff, 0xff, 0xff, 1, 2]);
        assert!(u.is_empty());
        assert_eq!(e.as_deref(), Some("truncated update"));
    }

    fn session() -> Session {
        let mut s = Session::new();
        for (name, f) in skriv_layout::fonts::FILES
            .iter()
            .zip(skriv_layout::fonts::test_fonts())
        {
            s.add_face(name, f);
        }
        s
    }

    #[test]
    fn opens_edits_and_saves_the_municipal_letter() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        let summary: serde_json::Value =
            serde_json::from_str(&s.open(std::fs::read(path).unwrap()).unwrap()).unwrap();
        assert!(summary["pages"].as_u64().unwrap() >= 1);
        let page: serde_json::Value = serde_json::from_str(&s.page(0)).unwrap();
        assert!(!page.as_array().unwrap().is_empty());
        let flat = (0..s.para_count())
            .find(|f| s.editable(*f) && s.para_text(*f).len() > 10)
            .unwrap();
        let out: serde_json::Value = serde_json::from_str(&s.insert(flat, 0, "Hej ", 0.0)).unwrap();
        assert_eq!(out["ok"], true);
        assert!(s.para_text(flat).starts_with("Hej "));
        assert!(s.edited());
        let bytes = s.save().unwrap();
        let mut again = session();
        again.open(bytes).unwrap();
        assert!(again.para_text(flat).starts_with("Hej "));
    }

    /// Opening a reviewed Word file and typing in it must not accept the
    /// reviewer's changes: they come back out of Gem as .docx.
    #[test]
    #[cfg(feature = "docx")]
    fn typing_in_a_reviewed_docx_keeps_its_tracked_changes() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../docx/tests/fixtures/tracked-changes-two-authors.docx"
        );
        let summary: serde_json::Value =
            serde_json::from_str(&s.open(std::fs::read(path).unwrap()).unwrap()).unwrap();
        // The app lists them under "Ikke vist".
        assert_eq!(summary["omitted"]["tracked_changes"], true, "{summary}");
        let plain = (0..s.para_count())
            .find(|f| s.para_text(*f).starts_with("Uændret"))
            .unwrap();
        let tracked = (0..s.para_count())
            .find(|f| s.para_text(*f).starts_with("Kommunen"))
            .unwrap();
        for f in [plain, tracked] {
            let out: serde_json::Value =
                serde_json::from_str(&s.insert(f, 0, "Nyt ", 0.0)).unwrap();
            assert_eq!(out["ok"], true);
        }
        let docx = s.save_docx().unwrap();
        let pkg = skriv_docx::pkg::Package::open(&docx).unwrap();
        let d = pkg.get_str("word/document.xml").unwrap();
        assert_eq!(d.matches("<w:ins ").count(), 3, "{d}");
        assert_eq!(d.matches("<w:del ").count(), 3, "{d}");
        assert!(d.contains("Nyt "));
        assert!(d.contains("w:author=\"Anna Madsen\"") && d.contains("w:author=\"Bo Jensen\""));
        // Reopened, still pending.
        let mut again = session();
        let summary: serde_json::Value = serde_json::from_str(&again.open(docx).unwrap()).unwrap();
        assert_eq!(summary["omitted"]["tracked_changes"], true);
    }

    /// A note paragraph is a place the caret can be: its lines carry its
    /// flat index, each line's runs hold only that line's text (a long note
    /// wraps), `locate` says it is a note line, and a selection from the
    /// body is kept out of the note.
    #[test]
    fn note_paragraphs_are_drawn_line_by_line_and_located() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let notes: serde_json::Value = serde_json::from_str(&s.note_structure()).unwrap();
        let first = &notes[0];
        let flat = first["flat"].as_u64().unwrap() as usize;
        assert_eq!(flat, s.para_count());
        assert_eq!(first["label"], "1");
        assert_eq!(first["endnote"], false);
        assert_eq!(s.region_bounds(flat), vec![flat as u32, flat as u32]);
        assert_eq!(s.region_bounds(0), vec![0, s.para_count() as u32 - 1]);
        let long = " Denne note er gjort lang med vilje, så den bryder over flere linjer i noteområdet nederst på siden.";
        let end = s.para_text(flat).chars().count();
        let out: serde_json::Value = serde_json::from_str(&s.insert(flat, end, long, 0.0)).unwrap();
        assert_eq!(out["ok"], true);
        let text = s.para_text(flat);
        let page = (0..s.page_count())
            .find(|&i| s.page_notes(i).contains(&format!("\"p\":{flat}")))
            .unwrap();
        let f: serde_json::Value = serde_json::from_str(&s.page_notes(page)).unwrap();
        let lines: Vec<_> = f["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["p"] == flat)
            .collect();
        assert!(lines.len() >= 2, "the note should wrap");
        let drawn: String = lines
            .iter()
            .flat_map(|l| l["runs"].as_array().unwrap())
            .map(|r| r[2].as_str().unwrap())
            .collect();
        assert_eq!(drawn, text, "each character is drawn once");
        for l in &lines {
            assert!(l["e"].as_u64() <= Some(text.chars().count() as u64));
        }
        assert!(lines[0]["e"].as_u64() < lines[1]["e"].as_u64());
        let c = s.locate(flat, 0);
        assert_eq!(c.len(), 6);
        assert_eq!(c[5], 1.0);
        assert_eq!(s.locate(0, 0)[5], 0.0);
        // A drag from the body into the note stops at the body's end.
        let last = s.para_count() - 1;
        let end = s.para_text(last).chars().count() as u32;
        assert_eq!(s.clamp(0, 0, flat, 3), vec![last as u32, end]);
    }

    /// The language of text through the session's API: set on a selection
    /// or a paragraph, read back, and handed on as runs for the proofer.
    #[test]
    fn language_is_set_read_and_listed_for_the_proofer() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let flat = (0..s.para_count())
            .find(|f| s.editable(*f) && s.para_text(*f).chars().count() > 40)
            .unwrap();
        assert!(s.language_runs(flat).is_empty());
        let v = |r: String| serde_json::from_str::<serde_json::Value>(&r).unwrap();
        assert_eq!(v(s.set_language(flat, 3, flat, 9, "en", 0.0))["ok"], true);
        assert_eq!(s.language_runs(flat), vec![3, 9, 2]);
        let at = v(s.language_at(flat, 3, flat, 9));
        assert_eq!(
            (&at["lang"], &at["direct"], &at["mixed"]),
            (&"en".into(), &true.into(), &false.into())
        );
        assert_eq!(v(s.language_at(flat, 0, flat, 20))["mixed"], true);
        // A caret takes the paragraph.
        assert_eq!(
            v(s.set_language(flat, 5, flat, 5, "zxx", 5000.0))["ok"],
            true
        );
        let n = s.para_text(flat).chars().count() as u32;
        assert_eq!(s.language_runs(flat), vec![0, n, 3]);
        assert_eq!(
            v(s.set_language(flat, 5, flat, 5, "auto", 9000.0))["ok"],
            true
        );
        assert!(s.language_runs(flat).is_empty());
        assert_eq!(v(s.set_language(flat, 0, flat, 3, "fr", 0.0))["ok"], false);
    }

    /// Underline, size, colour and alignment through the session's API,
    /// and what `page()` tells the view about them.
    #[test]
    fn formatting_reaches_the_runs_the_view_draws() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let flat = (0..s.para_count())
            .find(|f| s.editable(*f) && s.para_text(*f).chars().count() > 40)
            .unwrap();
        let ok = |r: String| {
            let v: serde_json::Value = serde_json::from_str(&r).unwrap();
            assert_eq!(v["ok"], true, "{v}");
        };
        ok(s.format(flat, 0, flat, 8, 2, true, 0.0));
        ok(s.format_value(flat, 0, flat, 8, 1, "#c9211e", 0.0));
        ok(s.format_value(flat, 0, flat, 8, 0, "19", 0.0));
        ok(s.format(flat, 0, flat, 8, 3, true, 0.0));
        ok(s.format_value(flat, 0, flat, 8, 2, "#ffff00", 0.0));
        ok(s.format_value(flat, 0, flat, 8, 3, "Liberation Sans", 0.0));
        ok(s.set_align(flat, flat, "center", 0.0));
        let v: serde_json::Value = serde_json::from_str(&s.char_values(flat, 0, flat, 8)).unwrap();
        assert_eq!(v["underline"], true);
        assert_eq!(v["size"], 19.0);
        assert_eq!(v["color"], "#c9211e");
        assert_eq!(v["align"], "center");
        assert_eq!(v["strike"], true);
        assert_eq!(v["background"], "#ffff00");
        assert_eq!(
            (&v["font"], &v["direct_font"]),
            (&"Liberation Sans".into(), &true.into())
        );
        // The first run on the paragraph's first line carries all of it.
        let mut found = false;
        for p in 0..s.page_count() {
            let page: serde_json::Value = serde_json::from_str(&s.page(p)).unwrap();
            for l in page.as_array().unwrap() {
                if l["p"] == flat && l["s"] == 0 {
                    let r = &l["runs"][0];
                    assert_eq!(r.as_array().unwrap().len(), 15);
                    assert_eq!((&r[9], &r[10]), (&true.into(), &"#c9211e".into()));
                    assert_eq!(r[4], "Liberation Sans");
                    assert_eq!((&r[11], &r[12]), (&true.into(), &"#ffff00".into()));
                    found = true;
                }
            }
        }
        assert!(found);
        // Typing at a caret with the formatting chosen, as the app sends it.
        let pending = r##"{"underline":true,"size":null,"color":"#1f4f7a","strike":true,"background":"#00ff00","font":"Liberation Serif"}"##;
        ok(s.insert_formatted(flat, 20, "ab", pending, 5000.0));
        let v: serde_json::Value =
            serde_json::from_str(&s.char_values(flat, 20, flat, 22)).unwrap();
        assert_eq!(v["color"], "#1f4f7a");
        assert_eq!(v["underline"], true);
        assert_eq!(v["strike"], true);
        assert_eq!(v["background"], "#00ff00");
        assert_eq!(v["font"], "Liberation Serif");
    }

    /// Superscript and subscript, indents, spacing, line spacing, tabs and a
    /// page break through the session's API, and what `page()` tells the view.
    /// Writes an ODT with every paragraph-layout property set, for a person to
    /// open in LibreOffice (see docs/phase1/m3-formatting.md):
    /// `SKRIV_SAMPLE_OUT=/tmp/layout.odt cargo test -p skriv-wasm -- --ignored sample_for_libreoffice`.
    #[test]
    #[ignore = "writes a file for a manual check"]
    fn sample_for_libreoffice() {
        let out = std::env::var("SKRIV_SAMPLE_OUT").expect("SKRIV_SAMPLE_OUT");
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let flats: Vec<usize> = (0..s.para_count())
            .filter(|f| s.editable(*f) && !s.in_table(*f) && s.para_text(*f).chars().count() > 25)
            .take(7)
            .collect();
        assert!(flats.len() >= 7);
        let mut now = 100.0;
        let mut set = |s: &mut Session, f: usize, json: &str| {
            now += 100.0;
            let v: serde_json::Value =
                serde_json::from_str(&s.set_paragraph(f, f, json, now)).unwrap();
            assert_eq!(v["ok"], true, "{v}");
        };
        set(
            &mut s,
            flats[0],
            r#"{"line": {"kind": "percent", "value": 150}}"#,
        );
        set(
            &mut s,
            flats[1],
            r#"{"line": {"kind": "exact", "value": 24}}"#,
        );
        set(
            &mut s,
            flats[2],
            r#"{"line": {"kind": "atleast", "value": 30}}"#,
        );
        set(&mut s, flats[3], r#"{"left": 2, "right": 2, "first": 1}"#);
        set(
            &mut s,
            flats[4],
            r#"{"left": 3, "first": -1.5, "before": 1, "after": 1}"#,
        );
        s.set_tab_stop(flats[5], flats[5], 6.0, "right", 900.0);
        s.set_tab_stop(flats[5], flats[5], 3.0, "center", 910.0);
        s.insert_tab(flats[5], 5, 920.0);
        s.insert_tab(flats[5], 7, 930.0);
        s.format(flats[6], 0, flats[6], 3, 4, true, 940.0);
        s.format(flats[6], 5, flats[6], 8, 5, true, 950.0);
        s.insert_page_break(flats[6], 12, 960.0);
        std::fs::write(out, s.save().ok().unwrap()).unwrap();
    }

    #[test]
    fn paragraph_layout_reaches_the_lines_the_view_draws() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let flat = (0..s.para_count())
            .find(|f| s.editable(*f) && !s.in_table(*f) && s.para_text(*f).chars().count() > 80)
            .unwrap();
        let ok = |r: String| -> serde_json::Value {
            let v: serde_json::Value = serde_json::from_str(&r).unwrap();
            assert_eq!(v["ok"], true, "{v}");
            v
        };
        let lines_of = |s: &Session, flat: usize| -> Vec<serde_json::Value> {
            let mut out = Vec::new();
            for p in 0..s.page_count() {
                let page: serde_json::Value = serde_json::from_str(&s.page(p)).unwrap();
                for l in page.as_array().unwrap() {
                    if l["p"] == flat {
                        out.push(l.clone());
                    }
                }
            }
            out
        };
        let first = |s: &Session, flat: usize| lines_of(s, flat)[0].clone();
        let (y0, x0) = (
            first(&s, flat)["y"].as_f64().unwrap(),
            first(&s, flat)["x0"].as_f64().unwrap(),
        );
        let n0 = lines_of(&s, flat).len();

        // Superscript and subscript: smaller runs, raised and lowered.
        ok(s.format(flat, 0, flat, 3, 4, true, 0.0));
        ok(s.format(flat, 5, flat, 7, 5, true, 0.0));
        let l = first(&s, flat);
        let runs = l["runs"].as_array().unwrap();
        let size = runs.iter().find(|r| r[3] == 3).unwrap()[5]
            .as_f64()
            .unwrap();
        let up = &runs[0];
        let down = runs.iter().find(|r| r[3] == 5).unwrap();
        assert_eq!(up.as_array().unwrap().len(), 15);
        assert!(up[5].as_f64().unwrap() < size, "smaller");
        assert!(up[13].as_f64().unwrap() > 0.0, "raised");
        assert!(down[5].as_f64().unwrap() < size);
        assert!(down[13].as_f64().unwrap() < 0.0, "lowered");
        assert_eq!(runs.iter().find(|r| r[3] == 3).unwrap()[13], 0.0);
        let v: serde_json::Value = serde_json::from_str(&s.char_values(flat, 0, flat, 3)).unwrap();
        assert_eq!(
            (&v["superscript"], &v["subscript"]),
            (&true.into(), &false.into())
        );
        ok(s.format(flat, 0, flat, 3, 4, false, 1.0));
        ok(s.format(flat, 5, flat, 7, 5, false, 1.0));

        // An indent moves the line; the right indent and a first-line indent too.
        ok(s.set_paragraph(flat, flat, r#"{"left": 2, "first": 1}"#, 100.0));
        let l = first(&s, flat);
        assert!(
            (l["x0"].as_f64().unwrap() - (x0 + 3.0 * 72.0 / 2.54)).abs() < 0.1,
            "{l}"
        );
        ok(s.set_paragraph(
            flat,
            flat,
            r#"{"left": 6, "right": 6, "first": null}"#,
            200.0,
        ));
        assert!(lines_of(&s, flat).len() > n0, "narrower, so more lines");
        // Spacing before pushes the paragraph down; line spacing the lines apart.
        ok(s.set_paragraph(flat, flat, r#"{"left": null, "right": null}"#, 300.0));
        let y1 = first(&s, flat)["y"].as_f64().unwrap();
        ok(s.set_paragraph(flat, flat, r#"{"before": 2}"#, 400.0));
        let y2 = first(&s, flat)["y"].as_f64().unwrap();
        assert!(y2 > y1 + 40.0, "{y1} -> {y2}");
        ok(s.set_paragraph(flat, flat, r#"{"before": null}"#, 500.0));
        let h1 = lines_of(&s, flat)[0]["h"].as_f64().unwrap();
        ok(s.set_paragraph(
            flat,
            flat,
            r#"{"line": {"kind": "percent", "value": 200}}"#,
            600.0,
        ));
        let h2 = lines_of(&s, flat)[0]["h"].as_f64().unwrap();
        assert!(h2 > h1 * 1.5, "{h1} -> {h2}");
        let _ = y0;
        // Nonsense is refused, with nothing changed.
        let bad: serde_json::Value =
            serde_json::from_str(&s.set_paragraph(flat, flat, r#"{"left": 1e9}"#, 700.0)).unwrap();
        assert_eq!(bad["ok"], false);
        let bad: serde_json::Value =
            serde_json::from_str(&s.set_paragraph(flat, flat, "42", 700.0)).unwrap();
        assert_eq!(bad["ok"], false);
        assert_eq!(h2, lines_of(&s, flat)[0]["h"].as_f64().unwrap());

        // A tab and a tab stop: the text after the tab moves to the stop.
        ok(s.set_paragraph(flat, flat, r#"{"line": null}"#, 800.0));
        ok(s.insert(flat, 0, "ab", 900.0));
        ok(s.insert_tab(flat, 2, 1000.0));
        ok(s.set_tab_stop(flat, flat, 5.0, "left", 1100.0));
        let l = first(&s, flat);
        let after = l["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[3] == 3)
            .unwrap()[0]
            .as_f64()
            .unwrap();
        assert!(
            (after - (l["x0"].as_f64().unwrap() + 5.0 * 72.0 / 2.54)).abs() < 0.1,
            "{l}"
        );
        let pv: serde_json::Value = serde_json::from_str(&s.para_values(flat)).unwrap();
        assert_eq!(pv["tabs"][0]["pos"], 5.0);
        assert_eq!(pv["tabs"][0]["kind"], "left");
        ok(s.clear_tab_stops(flat, flat, 1200.0));

        // A page break: the rest starts the next page.
        let pages = s.page_count();
        ok(s.insert_page_break(flat, 30, 2000.0));
        assert!(s.page_count() > pages);
        let next = first(&s, flat + 1);
        assert_eq!(next["s"], 0);
        assert!((next["y"].as_f64().unwrap() - first(&s, 0)["y"].as_f64().unwrap()).abs() < 80.0);
        // Saved and reopened, all of it is there.
        let bytes = s.save().unwrap();
        let mut again = session();
        again.open(bytes).unwrap();
        assert_eq!(again.page_count(), s.page_count());
        let pv: serde_json::Value = serde_json::from_str(&again.para_values(flat + 1)).unwrap();
        assert_eq!(pv["page_break"], true);
    }

    /// Cells for drawing, rows and columns through the session's API.
    #[test]
    fn tables_are_drawn_and_edited() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/tables-widths-merged.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let cells = |s: &Session| -> usize {
            (0..s.page_count())
                .map(|p| {
                    let v: serde_json::Value = serde_json::from_str(&s.page_cells(p)).unwrap();
                    v.as_array().unwrap().len()
                })
                .sum()
        };
        let before = cells(&s);
        assert!(before >= 4, "{before}");
        let first: serde_json::Value = serde_json::from_str(&s.page_cells(0)).unwrap();
        assert!(first[0]["top"]["width"].as_f64().unwrap() > 0.0);
        assert!(first[0]["top"]["color"].as_str().unwrap().starts_with('#'));
        let flat = (0..s.para_count()).find(|f| s.in_table(*f)).unwrap();
        assert!(!s.in_table(0));
        let ok = |r: String| {
            let v: serde_json::Value = serde_json::from_str(&r).unwrap();
            assert_eq!(v["ok"], true, "{v}");
        };
        ok(s.insert_row(flat, true, 0.0));
        assert_eq!(cells(&s), before + 3, "a row of three cells");
        ok(s.table_tab(flat, false, 1.0));
        ok(s.delete_row(flat, 2.0));
        ok(s.insert_col(flat + 2, true, 3.0));
        ok(s.delete_col(flat + 2, 4.0));
        ok(s.undo());
        ok(s.undo());
        let bytes = s.save().unwrap();
        let mut again = session();
        again.open(bytes).unwrap();
        assert!(again.page_cells(0).len() > 10);
    }

    /// After a page setup change the pages follow it: size, margins, and
    /// where lines (and the header and footer) are placed.
    #[test]
    fn page_setup_moves_the_lines_to_the_new_margins() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let style = s.page_style(0);
        let mut setup: serde_json::Value = serde_json::from_str(&s.page_setup(&style)).unwrap();
        setup["left"] = 4.0.into();
        setup["right"] = 3.5.into();
        setup["landscape"] = true.into();
        setup["width"] = 29.7.into();
        setup["height"] = 21.0.into();
        let out: serde_json::Value =
            serde_json::from_str(&s.set_page_setup(&style, &setup.to_string(), 0.0)).unwrap();
        assert_eq!(out["ok"], true, "{out}");
        let pt = |cm: f64| cm * 72.0 / 2.54;
        let spec: serde_json::Value = serde_json::from_str(&s.page_spec()).unwrap();
        assert!(
            (spec["width"].as_f64().unwrap() - pt(29.7)).abs() < 0.5,
            "{spec}"
        );
        assert!(
            (spec["left"].as_f64().unwrap() - pt(4.0)).abs() < 0.5,
            "{spec}"
        );
        assert!(
            (spec["right"].as_f64().unwrap() - pt(3.5)).abs() < 0.5,
            "{spec}"
        );
        let width = spec["width"].as_f64().unwrap();
        let page: serde_json::Value = serde_json::from_str(&s.page(0)).unwrap();
        let lines = page.as_array().unwrap();
        assert!(!lines.is_empty());
        for l in lines {
            let x0 = l["x0"].as_f64().unwrap();
            assert!(x0 >= pt(4.0) - 0.5, "a line starts left of the margin: {l}");
            let end = l["runs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r[0].as_f64().unwrap() + r[1].as_f64().unwrap())
                .fold(0.0, f64::max);
            assert!(
                end <= width - pt(3.5) + 1.0,
                "a line runs into the right margin: {l}"
            );
        }
        // The header is drawn, inside the page and above the body's first line.
        let furniture: serde_json::Value = serde_json::from_str(&s.page_furniture(0)).unwrap();
        let header = furniture["lines"].as_array().unwrap();
        assert!(!header.is_empty(), "{furniture}");
        let body_top = lines
            .iter()
            .map(|l| l["y"].as_f64().unwrap())
            .fold(f64::MAX, f64::min);
        let head_y = header
            .iter()
            .map(|l| l["y"].as_f64().unwrap())
            .fold(f64::MAX, f64::min);
        assert!(head_y < body_top);
        // Undo goes back to portrait.
        let undone: serde_json::Value = serde_json::from_str(&s.undo()).unwrap();
        assert_eq!(undone["ok"], true);
        let spec: serde_json::Value = serde_json::from_str(&s.page_spec()).unwrap();
        assert!(spec["width"].as_f64().unwrap() < spec["height"].as_f64().unwrap());
    }

    /// Header and footer paragraphs are flat paragraphs past the body and
    /// notes: what counts the body (summary, outline, paragraph count) must
    /// not change when they are edited, and the text of the body is not theirs.
    #[test]
    fn editing_a_header_leaves_the_bodys_counts_alone() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let before = (s.summary(), s.outline(), s.para_count());
        let base = s.hf_base();
        assert!(s.in_header_footer(base));
        assert!(base >= s.para_count());
        for flat in 0..base {
            assert!(!s.in_header_footer(flat), "flat {flat} is not furniture");
        }
        let out: serde_json::Value =
            serde_json::from_str(&s.insert(base, 0, " hvor mange ord mon", 0.0)).unwrap();
        assert_eq!(out["ok"], true, "{out}");
        assert!(s.para_text(base).contains("hvor mange ord mon"));
        let after = (s.summary(), s.outline(), s.para_count());
        assert_eq!(before, after);
        for flat in 0..s.para_count() {
            assert!(!s.para_text(flat).contains("hvor mange ord mon"));
        }
    }

    /// The text of a text box is addressed by flat paragraph: `locate` says it
    /// is a box line (3), `hit_box` finds it back, up and down stay in the
    /// box, a selection in it is drawn from its lines, and inserting a box
    /// gives it a first paragraph.
    #[test]
    fn text_box_paragraphs_are_located_hit_and_selected() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/text-box-and-shapes.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let boxes: serde_json::Value = serde_json::from_str(&s.text_boxes()).unwrap();
        let first = boxes[0]["first"].as_u64().unwrap() as usize;
        assert!(s.para_text(first).starts_with("Inside the box"));
        let c = s.locate(first, 4);
        assert_eq!(c.len(), 6);
        assert_eq!(c[5], 3.0);
        let page = c[0] as usize;
        // The caret's own spot hits the same place.
        let h = s.hit_box(page, c[2] + 0.1, c[3] + c[4] / 2.0);
        assert_eq!(h, vec![first as u32, 4]);
        // The box's lines are on the page, with the flat index.
        let bl: serde_json::Value = serde_json::from_str(&s.page_boxes(page)).unwrap();
        assert!(
            bl["lines"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l["p"] == first)
        );
        // Down goes to the next line of the box; up from the first stays.
        let down = s.vertical(first, 4, c[2], 1);
        assert_eq!(down.len(), 2);
        assert_eq!(down[0] as usize, first);
        assert!(down[1] > 4);
        assert!(s.vertical(first, 0, c[2], -1).is_empty());
        let r = s.selection_rects(first, 2, first, 6);
        assert!(r.len() >= 5 && r.len().is_multiple_of(5));
        assert_eq!(s.region_bounds(first)[0] as usize, first);
        // A body paragraph's selection leaves the box alone.
        assert_eq!(s.locate(0, 0)[5], 0.0);
    }

    #[test]
    fn a_text_box_can_be_inserted_and_typed_in() {
        let mut s = session();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        let flat = (0..s.para_count())
            .find(|f| s.editable(*f) && s.para_text(*f).len() > 40)
            .unwrap();
        let out: serde_json::Value =
            serde_json::from_str(&s.insert_text_box(flat, 5, 0.0, 0.0, "ht", "char", "", 0.0))
                .unwrap();
        assert_eq!(out["ok"], true, "{out}");
        let boxes: serde_json::Value = serde_json::from_str(&s.text_boxes()).unwrap();
        assert_eq!(boxes.as_array().unwrap().len(), 1);
        let first = boxes[0]["first"].as_u64().unwrap() as usize;
        assert_eq!(
            s.box_first(flat, boxes[0]["o"].as_u64().unwrap() as usize),
            first as i32
        );
        let out: serde_json::Value = serde_json::from_str(&s.insert(first, 0, "Hej", 1.0)).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(s.para_text(first), "Hej");
        assert_eq!(s.locate(first, 2)[5], 3.0);
    }
}
