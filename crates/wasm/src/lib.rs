// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! skriv's core in the browser (`@skriv/core`). Milestone 1 is read only:
//! open an ODT, lay it out with our own paginator, and hand the view what
//! it draws.
//!
//! - [`Viewer::add_font`] the font files first (the same files the browser
//!   draws with; see `skriv_layout::fonts`), then [`Viewer::open`] a file.
//! - The view asks for the block structure (semantic DOM), each page's
//!   lines, the outline, and what the layout leaves out.
//!
//! Paragraphs are addressed by flat index (document order, tables row by
//! row); offsets are characters. Everything crossing into JavaScript is
//! JSON or plain numbers. The JSON shapes follow Spike 2's view B
//! (`prototypes/view/engine`), whose rendering the app reuses.

use serde::Serialize;
use skriv_layout::engine::{Breaker, Paginator};
use skriv_layout::from_model::Omissions;
use skriv_layout::input::{Block, Doc};
use skriv_layout::{EditHint, Engine, Line, Pages};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
#[derive(Default)]
pub struct Viewer {
    fonts: Vec<Vec<u8>>,
    engine: Option<Paginator>,
    open: Option<Open>,
}

struct Open {
    doc: Doc,
    title: Option<String>,
    omitted: Omissions,
}

/// What the view shows about an opened document.
#[derive(Serialize)]
struct Summary<'a> {
    title: Option<&'a str>,
    pages: usize,
    paragraphs: usize,
    words: usize,
    omitted: &'a Omissions,
}

#[wasm_bindgen]
impl Viewer {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Viewer {
        Viewer::default()
    }

    /// Register a font file. Fonts must be added before the first `open`.
    pub fn add_font(&mut self, data: Vec<u8>) {
        self.fonts.push(data);
        self.engine = None;
    }

    /// Open an ODT (the file's bytes) and lay it out. Returns a summary as
    /// JSON: `{title, pages, paragraphs, words, omitted}`.
    pub fn open(&mut self, bytes: Vec<u8>) -> Result<String, JsError> {
        let odt = skriv_odf::read(bytes).map_err(|e| JsError::new(&e.to_string()))?;
        let (doc, omitted) = skriv_layout::from_model::build_reporting(&odt.doc);
        let title = odt
            .doc
            .meta
            .get("dc:title")
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned);
        let engine = self.engine.get_or_insert_with(|| {
            // Greedy breaking everywhere: LibreOffice's own (ADR 0007).
            let mut e = Paginator::new(self.fonts.iter().cloned());
            e.breaker = Breaker::Greedy;
            e
        });
        engine.layout(&doc, &EditHint::Full);
        self.open = Some(Open {
            doc,
            title,
            omitted,
        });
        Ok(self.summary())
    }

    /// The summary of the open document (JSON, as [`Viewer::open`]).
    pub fn summary(&self) -> String {
        let Some(o) = &self.open else {
            return "null".into();
        };
        let paras = o.doc.paras();
        serde_json::to_string(&Summary {
            title: o.title.as_deref(),
            pages: self.pages().pages.len(),
            paragraphs: paras.len(),
            words: paras
                .iter()
                .map(|p| p.text.split_whitespace().count())
                .sum(),
            omitted: &o.omitted,
        })
        .unwrap_or_default()
    }

    pub fn page_count(&self) -> usize {
        self.pages().pages.len()
    }

    /// Page size and margins, in points (JSON).
    pub fn page_spec(&self) -> String {
        let Some(o) = &self.open else {
            return "null".into();
        };
        let p = &o.doc.page;
        serde_json::json!({
            "width": p.width, "height": p.height,
            "top": p.top, "bottom": p.bottom, "left": p.left, "right": p.right,
        })
        .to_string()
    }

    /// The block structure, for the semantic DOM (JSON):
    /// `[{t:"p", ...para}, {t:"table", id, cols, rows:[[{span, paras:[para]}]]}]`
    /// where `para = {id, flat, h, label, indent}`.
    pub fn structure(&self) -> String {
        let Some(o) = &self.open else {
            return "[]".into();
        };
        let mut flat = 0usize;
        let mut para = |p: &skriv_layout::input::Para| {
            let v = serde_json::json!({
                "id": p.id, "flat": flat, "h": p.style.heading.unwrap_or(0),
                "label": p.style.label, "indent": p.style.indent_left,
            });
            flat += 1;
            v
        };
        let blocks: Vec<_> = o
            .doc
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

    /// Headings, for the outline pane (JSON): `[{flat, id, level, text,
    /// page}]`, where `page` is where the heading starts.
    pub fn outline(&self) -> String {
        let Some(o) = &self.open else {
            return "[]".into();
        };
        let pages = self.pages();
        let first_page = |flat: usize| {
            pages
                .pages
                .iter()
                .position(|p| p.lines.iter().any(|l| l.para == flat))
        };
        let out: Vec<_> = o
            .doc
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

    /// One page's lines (JSON): `[{id, p, y, h, b, s, e, hy, x0, runs:[[x,
    /// w, text, start, font, size, bold, italic, word_spacing]]}]`. A line's last run
    /// carries the whitespace collapsed at its end, so the DOM text reads
    /// continuously.
    pub fn page(&self, index: usize) -> String {
        let (Some(o), pages) = (&self.open, self.pages()) else {
            return "[]".into();
        };
        let Some(page) = pages.pages.get(index) else {
            return "[]".into();
        };
        let paras = o.doc.paras();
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

    /// The layout hash of the current pages (determinism checks).
    pub fn hash(&self) -> String {
        format!("{:016x}", skriv_layout::layout_hash(self.pages()))
    }
}

impl Viewer {
    fn pages(&self) -> &Pages {
        static EMPTY: Pages = Pages { pages: Vec::new() };
        match (&self.engine, &self.open) {
            (Some(e), Some(_)) => e.pages(),
            _ => &EMPTY,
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

    #[test]
    fn opens_the_municipal_letter() {
        let mut v = Viewer::new();
        for f in skriv_layout::fonts::test_fonts() {
            v.add_font(f);
        }
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fidelity/corpus/generated/danish-municipal-letter.odt"
        );
        let summary: serde_json::Value =
            serde_json::from_str(&v.open(std::fs::read(path).unwrap()).unwrap()).unwrap();
        assert!(summary["pages"].as_u64().unwrap() >= 1);
        assert!(summary["words"].as_u64().unwrap() > 50);
        let page: serde_json::Value = serde_json::from_str(&v.page(0)).unwrap();
        assert!(!page.as_array().unwrap().is_empty());
        let structure: serde_json::Value = serde_json::from_str(&v.structure()).unwrap();
        assert!(!structure.as_array().unwrap().is_empty());
    }
}
