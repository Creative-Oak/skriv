// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! skriv's core in the browser (`@skriv/core`): open an ODT, edit it, lay
//! it out with our own paginator, and save it. The editing itself is
//! `skriv-editor`; this crate hands the view what it draws.
//!
//! - [`Session::add_font`] the font files first (the same files the browser
//!   draws with; see `skriv_layout::fonts`), then [`Session::open`] a file.
//! - The view asks for the block structure (semantic DOM), each page's
//!   lines, the outline, and what the layout leaves out.
//! - Edits take layout positions (flat paragraph index, character offset)
//!   and a clock in milliseconds (for grouping typing into undo steps), and
//!   return an outcome: which pages changed, where the caret goes.
//!
//! Everything crossing into JavaScript is JSON or plain numbers. The JSON
//! shapes follow Spike 2's view B (`prototypes/view/engine`), whose
//! rendering and input handling the app reuses.

use serde::Serialize;
use skriv_editor::{CharProp, Editor, ListKind, Outcome};
use skriv_layout::from_model::Omissions;
use skriv_layout::input::Block;
use skriv_layout::{Line, Pages};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
#[derive(Default)]
pub struct Session {
    fonts: Vec<Vec<u8>>,
    ed: Option<Editor>,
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

fn json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

#[wasm_bindgen]
impl Session {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Session {
        Session::default()
    }

    /// Register a font file. Fonts must be added before `open`.
    pub fn add_font(&mut self, data: Vec<u8>) {
        self.fonts.push(data);
    }

    /// Open an ODT (the file's bytes) and lay it out. Returns the summary
    /// (JSON): `{title, pages, paragraphs, words, locked, omitted}`.
    pub fn open(&mut self, bytes: Vec<u8>) -> Result<String, JsError> {
        let ed = Editor::open(bytes, self.fonts.iter().cloned()).map_err(|e| JsError::new(&e))?;
        self.ed = Some(ed);
        Ok(self.summary())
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
    /// where `para = {id, flat, h, label, indent, locked}`.
    pub fn structure(&self) -> String {
        let Some(ed) = &self.ed else {
            return "[]".into();
        };
        let mut flat = 0usize;
        let mut para = |p: &skriv_layout::input::Para| {
            let v = serde_json::json!({
                "id": p.id, "flat": flat, "h": p.style.heading.unwrap_or(0),
                "label": p.style.label, "indent": p.style.indent_left,
                "locked": !ed.editable(flat),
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
            .and_then(|e| e.input().paras().get(flat).map(|p| p.text.clone()))
            .unwrap_or_default()
    }

    /// One page's lines (JSON): `[{id, p, y, h, b, s, e, hy, x0, runs:[[x,
    /// w, text, start, font, size, bold, italic, word_spacing]]}]`. A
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
        let lines: Vec<_> = page
            .lines
            .iter()
            .map(|l| {
                let text: Vec<char> = paras[l.para].text.chars().collect();
                let next = next_line_start(pages, index, l).unwrap_or(text.len());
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
                        let s: String = text[r.range.start.min(text.len())..end.min(text.len())]
                            .iter()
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
                            r.word_spacing
                        ])
                    })
                    .collect();
                serde_json::json!({
                    "id": l.id, "p": l.para, "y": l.y, "h": l.height, "b": l.baseline,
                    "s": l.range.start, "e": next.max(l.range.end), "hy": l.hyphen,
                    "x0": l.carets.first(), "runs": runs,
                })
            })
            .collect();
        serde_json::Value::from(lines).to_string()
    }

    /// Caret for (paragraph, offset): `[page, line, x, y, height]` or `[]`.
    pub fn locate(&self, flat: usize, offset: usize) -> Vec<f32> {
        let pages = self.pages();
        match skriv_layout::locate(pages, flat, offset) {
            Some(c) => {
                let l = &pages.pages[c.page].lines[c.line];
                vec![c.page as f32, c.line as f32, c.x, l.y, l.height]
            }
            None => Vec::new(),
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
        let pages = self.pages();
        let Some(c) = skriv_layout::locate(pages, flat, offset) else {
            return Vec::new();
        };
        let here = &pages.pages[c.page].lines[c.line];
        let next_y = |page: usize, from: Option<f32>| -> Option<f32> {
            let ys = pages.pages[page].lines.iter().map(|l| (l.y, l.height));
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
        let target = match next_y(c.page, Some(from)) {
            Some(y) => Some((c.page, y)),
            None if dir < 0 && c.page > 0 => next_y(c.page - 1, None).map(|y| (c.page - 1, y)),
            None if dir > 0 && c.page + 1 < pages.pages.len() => {
                next_y(c.page + 1, None).map(|y| (c.page + 1, y))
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
        let ((fa, oa), (fb, ob)) = if (fa, oa) <= (fb, ob) {
            ((fa, oa), (fb, ob))
        } else {
            ((fb, ob), (fa, oa))
        };
        let mut out = Vec::new();
        for (pi, page) in self.pages().pages.iter().enumerate() {
            for l in &page.lines {
                if l.para < fa || l.para > fb {
                    continue;
                }
                let lo = if l.para == fa { oa } else { 0 };
                let hi = if l.para == fb { ob } else { usize::MAX };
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
        self.edit(|e| e.delete((fa, oa), (fb, ob), now))
    }

    /// Type `text` with formatting chosen at the caret: `bold` and
    /// `italic` are 1 (on), 0 (off) or -1 (as the text around it).
    pub fn insert_formatted(
        &mut self,
        flat: usize,
        offset: usize,
        text: &str,
        bold: i32,
        italic: i32,
        now: f64,
    ) -> String {
        let mut props = Vec::new();
        for (v, p) in [(bold, CharProp::Bold), (italic, CharProp::Italic)] {
            if v >= 0 {
                props.push((p, v == 1));
            }
        }
        self.edit(|e| e.insert_formatted((flat, offset), text, &props, now))
    }

    /// Switch bold (`prop` 0) or italic (1) on or off from (fa, oa) to (fb, ob).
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
        let p = if prop == 0 {
            CharProp::Bold
        } else {
            CharProp::Italic
        };
        self.edit(|e| e.format((fa, oa), (fb, ob), p, on, now))
    }

    /// Bold and italic from (fa, oa) to (fb, ob) (all of it), or at a
    /// caret: `[bold, italic]`.
    pub fn char_state(&self, fa: usize, oa: usize, fb: usize, ob: usize) -> Vec<u8> {
        let Some(e) = &self.ed else {
            return vec![0, 0];
        };
        [CharProp::Bold, CharProp::Italic]
            .iter()
            .map(|p| u8::from(e.has((fa, oa), (fb, ob), *p)))
            .collect()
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

    /// The list paragraph `flat` is an item of: 0 none, 1 bulleted, 2 numbered.
    pub fn list_kind(&self, flat: usize) -> u8 {
        match self.ed.as_ref().and_then(|e| e.list_kind(flat)) {
            None => 0,
            Some(ListKind::Bullet) => 1,
            Some(ListKind::Number) => 2,
        }
    }

    /// Split the paragraph at (flat, offset) (Enter).
    pub fn split(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.split((flat, offset), now))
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

    /// The document as ODT bytes.
    pub fn save(&mut self) -> Result<Vec<u8>, JsError> {
        let ed = self
            .ed
            .as_mut()
            .ok_or_else(|| JsError::new("no document"))?;
        ed.save().map(|s| s.bytes).map_err(|e| JsError::new(&e))
    }

    /// The layout hash of the current pages (determinism checks).
    pub fn hash(&self) -> String {
        format!("{:016x}", skriv_layout::layout_hash(self.pages()))
    }
}

impl Session {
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

/// Where the line after `l` (same paragraph) starts, looking on this page
/// and the next.
fn next_line_start(pages: &Pages, page: usize, l: &Line) -> Option<usize> {
    pages
        .pages
        .iter()
        .skip(page)
        .take(2)
        .flat_map(|p| p.lines.iter())
        .filter(|m| {
            m.para == l.para && m.range.start >= l.range.end && m.range.start > l.range.start
        })
        .map(|m| m.range.start)
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        let mut s = Session::new();
        for f in skriv_layout::fonts::test_fonts() {
            s.add_font(f);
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
}
