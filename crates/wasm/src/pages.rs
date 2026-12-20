// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Page setup, headers and footers for the view: where the caret is in a
//! header or footer (they are drawn on every page, so a caret is on one
//! page: the one being edited), which of them a point is in, and the page
//! setup itself. See `skriv_editor`'s `pagesetup` module.

use skriv_layout::input::Para;
use skriv_layout::{Pages, hf_ord, hf_para};
use wasm_bindgen::prelude::*;

use crate::{Session, json};

/// A header or footer paragraph's place in the layout: its `para`, the
/// offset as the page shows it, and the page.
struct Target {
    para: usize,
    shown: usize,
    page: usize,
}

impl Session {
    /// The header and footer paragraph for flat index `flat` as page
    /// `page` draws it, or the first page that draws it.
    fn hf_target(&self, flat: usize, offset: usize, page: Option<usize>) -> Option<Target> {
        let ed = self.ed.as_ref()?;
        let input = ed.input();
        let k = flat.checked_sub(input.hf_base())?;
        let para = hf_para(k);
        let pages = self.pages();
        let page = page
            .filter(|p| {
                pages
                    .pages
                    .get(*p)
                    .is_some_and(|pg| pg.furniture.lines.iter().any(|l| l.para == para))
            })
            .or_else(|| {
                pages
                    .pages
                    .iter()
                    .position(|pg| pg.furniture.lines.iter().any(|l| l.para == para))
            })?;
        let hf = input.hf_paras();
        let p: &Para = hf.get(k)?;
        Some(Target {
            para,
            shown: p.shown_offset(offset, page, pages.pages.len()),
            page,
        })
    }

    /// A header or footer line's paragraph and offset (as the page shows
    /// it) as the editor numbers them: `[flat, offset]`.
    fn hf_flat(&self, para: usize, shown: usize, page: usize) -> Option<Vec<u32>> {
        let ed = self.ed.as_ref()?;
        let input = ed.input();
        let k = hf_ord(para)?;
        let hf = input.hf_paras();
        let p = hf.get(k)?;
        let off = p.cached_offset(shown, page, self.pages().pages.len());
        Some(vec![(input.hf_base() + k) as u32, off as u32])
    }

    /// The page's header and footer lines: index in `furniture.lines`.
    fn hf_lines(pages: &Pages, page: usize) -> Vec<usize> {
        pages.pages.get(page).map_or_else(Vec::new, |p| {
            p.furniture
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| hf_ord(l.para).is_some())
                .map(|(i, _)| i)
                .collect()
        })
    }

    pub(crate) fn locate_hf(&self, flat: usize, offset: usize, page: Option<usize>) -> Vec<f32> {
        let pages = self.pages();
        let Some(t) = self.hf_target(flat, offset, page) else {
            return Vec::new();
        };
        match skriv_layout::locate_near(pages, t.para, t.shown, Some(t.page)) {
            Some(c) => {
                let l = pages.line(&c);
                vec![c.page as f32, c.line as f32, c.x, l.y, l.height, 2.0]
            }
            None => Vec::new(),
        }
    }

    /// The caret one line up or down in the header and footer lines of the
    /// page the caret is on.
    pub(crate) fn vertical_hf(&self, flat: usize, offset: usize, x: f32, dir: i32) -> Vec<u32> {
        let pages = self.pages();
        let Some(t) = self.hf_target(flat, offset, self.hf_page) else {
            return Vec::new();
        };
        let Some(c) = skriv_layout::locate_near(pages, t.para, t.shown, Some(t.page)) else {
            return Vec::new();
        };
        let here = pages.line(&c);
        let lines = Self::hf_lines(pages, c.page);
        let ys = lines
            .iter()
            .map(|&i| &pages.pages[c.page].furniture.lines[i]);
        let target = if dir < 0 {
            ys.filter(|l| l.y + l.height <= here.y + 0.01)
                .map(|l| l.y)
                .reduce(f32::max)
        } else {
            ys.filter(|l| l.y >= here.y + here.height - 0.01)
                .map(|l| l.y)
                .reduce(f32::min)
        };
        match target.and_then(|y| skriv_layout::hit_in(pages, c.page, x, y + 0.5, true)) {
            Some((p, o)) => self.hf_flat(p, o, c.page).unwrap_or_default(),
            None => Vec::new(),
        }
    }

    pub(crate) fn selection_rects_hf(
        &self,
        (fa, oa): (usize, usize),
        (fb, ob): (usize, usize),
        page: Option<usize>,
    ) -> Vec<f32> {
        let Some(ed) = &self.ed else {
            return Vec::new();
        };
        let input = ed.input();
        let base = input.hf_base();
        let hf = input.hf_paras();
        let pages = self.pages();
        let page = self
            .hf_target(fa, oa, page)
            .map_or(page.unwrap_or(0), |t| t.page);
        let Some(pg) = pages.pages.get(page) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for l in &pg.furniture.lines {
            let Some(k) = hf_ord(l.para) else { continue };
            let flat = base + k;
            if flat < fa || flat > fb {
                continue;
            }
            let Some(p) = hf.get(k) else { continue };
            let n = pages.pages.len();
            let lo = if flat == fa {
                p.shown_offset(oa, page, n)
            } else {
                0
            };
            let hi = if flat == fb {
                p.shown_offset(ob, page, n)
            } else {
                usize::MAX
            };
            let a = lo.max(l.range.start);
            let b = hi.min(l.range.end);
            if a > b || (a == b && !(flat < fb && b == l.range.end)) {
                continue;
            }
            let x0 = l.carets[a - l.range.start];
            let mut x1 = l.carets[b - l.range.start];
            if b == l.range.end && hi > l.range.end {
                x1 += 4.0;
            }
            out.extend([page as f32, x0, l.y, (x1 - x0).max(0.0), l.height]);
        }
        out
    }
}

#[wasm_bindgen]
impl Session {
    /// [`Session::locate`] for a header or footer paragraph on page `page`
    /// (from 0), where they are drawn on every page: `[page, line, x, y,
    /// height, 2]` (the 2 says the line is one of the page's header and
    /// footer lines, `line` its index in [`Session::page_furniture`]'s
    /// own, without a table's repeated rows). Body and note paragraphs as
    /// `locate`.
    pub fn locate_on(&self, flat: usize, offset: usize, page: usize) -> Vec<f32> {
        match &self.ed {
            Some(e) if flat >= e.hf_base() => self.locate_hf(flat, offset, Some(page)),
            _ => self.locate(flat, offset),
        }
    }

    /// The header or footer paragraph and offset nearest to (x, y) on
    /// `page`: `[flat, offset]`, or `[]` if the page has none.
    pub fn hit_hf(&self, page: usize, x: f32, y: f32) -> Vec<u32> {
        match skriv_layout::hit_in(self.pages(), page, x, y, true) {
            Some((p, o)) => self.hf_flat(p, o, page).unwrap_or_default(),
            None => Vec::new(),
        }
    }

    /// Whether (x, y) on `page` is in the header's area (1) or the footer's
    /// (2): from the page's edge to a little past the last line of it. 0:
    /// neither (or the page has none).
    pub fn hf_zone(&self, page: usize, y: f32) -> u8 {
        let pages = self.pages();
        let Some(pg) = pages.pages.get(page) else {
            return 0;
        };
        const PAD: f32 = 10.0;
        let (mut head, mut foot) = (f32::NEG_INFINITY, f32::INFINITY);
        for l in &pg.furniture.lines {
            if hf_ord(l.para).is_none() {
                continue;
            }
            if l.id.starts_with("hf:h") {
                head = head.max(l.y + l.height);
            } else if l.id.starts_with("hf:f") {
                foot = foot.min(l.y);
            }
        }
        if y <= head + PAD {
            1
        } else if y >= foot - PAD {
            2
        } else {
            0
        }
    }

    /// [`Session::selection_rects`] for a selection in a header or footer
    /// drawn on `page`; the body's and notes' as `selection_rects`.
    pub fn selection_rects_on(
        &self,
        fa: usize,
        oa: usize,
        fb: usize,
        ob: usize,
        page: usize,
    ) -> Vec<f32> {
        match &self.ed {
            Some(e) if fa >= e.hf_base() => {
                let (fb, ob) = self.focus(fa, oa, fb, ob);
                let (a, b) = if (fa, oa) <= (fb, ob) {
                    ((fa, oa), (fb, ob))
                } else {
                    ((fb, ob), (fa, oa))
                };
                self.selection_rects_hf(a, b, Some(page))
            }
            _ => self.selection_rects(fa, oa, fb, ob),
        }
    }

    /// Tell the session which page a caret in a header or footer is on
    /// (`vertical` and friends need it): from 0, or -1 for none.
    pub fn set_hf_page(&mut self, page: i32) {
        self.hf_page = usize::try_from(page).ok();
    }

    /// The name of the page style of page `page` (from 0), or empty.
    pub fn page_style(&self, page: usize) -> String {
        self.ed
            .as_ref()
            .and_then(|e| e.page_style(page))
            .unwrap_or_default()
    }

    /// The page setup of page style `style` (JSON, see
    /// `skriv_editor::PageSetup`), or `null`.
    pub fn page_setup(&self, style: &str) -> String {
        match self.ed.as_ref().and_then(|e| e.page_setup(style)) {
            Some(s) => json(&s),
            None => "null".into(),
        }
    }

    /// Set the page setup of a page style from the JSON `page_setup` gave
    /// (changed): one undo step. Returns the outcome.
    pub fn set_page_setup(&mut self, style: &str, setup: &str, now: f64) -> String {
        match serde_json::from_str::<skriv_editor::PageSetup>(setup) {
            Ok(s) => self.edit(|e| e.set_page_setup(style, &s, now)),
            Err(e) => self.edit(|_| skriv_editor::Outcome {
                ok: false,
                error: Some(format!("bad page setup: {e}")),
                ..Default::default()
            }),
        }
    }

    /// Read the active page-number settings for page style `style`, or `null`.
    pub fn page_number_settings(&self, style: &str) -> String {
        match self.ed.as_ref().and_then(|e| e.page_number_settings(style)) {
            Some(s) => json(&s),
            None => "null".into(),
        }
    }

    /// Apply page-number settings JSON to page style `style` in one undo step.
    pub fn set_page_number_settings(&mut self, style: &str, settings: &str, now: f64) -> String {
        match serde_json::from_str::<skriv_editor::PageNumberSettings>(settings) {
            Ok(s) => self.edit(|e| e.set_page_number_settings(style, &s, now)),
            Err(e) => self.edit(|_| skriv_editor::Outcome {
                ok: false,
                error: Some(format!("bad page number settings: {e}")),
                ..Default::default()
            }),
        }
    }

    /// A page number (`count` false) or the page count at (flat, offset).
    pub fn insert_page_field(
        &mut self,
        flat: usize,
        offset: usize,
        count: bool,
        now: f64,
    ) -> String {
        self.edit(|e| e.insert_page_field((flat, offset), count, now))
    }

    /// Whether flat paragraph `flat` is in a header or footer.
    pub fn in_header_footer(&self, flat: usize) -> bool {
        self.ed.as_ref().is_some_and(|e| e.in_header_footer(flat))
    }

    /// The flat index of the first header or footer paragraph.
    pub fn hf_base(&self) -> usize {
        self.ed.as_ref().map_or(0, |e| e.hf_base())
    }

    /// Insert a section break after `flat` switching to Portrait/Landscape and
    /// optionally restarting page numbering (`restart_page <= 0` = continue).
    pub fn insert_section_break(
        &mut self,
        flat: usize,
        landscape: bool,
        restart_page: i32,
        now: f64,
    ) -> String {
        let restart = (restart_page > 0).then_some(restart_page as u32);
        self.edit(|e| e.insert_section_break(flat, landscape, restart, now))
    }

    /// Apply a company document master (JSON `DocumentMaster` + optional logo
    /// image bytes) in a single undo step.
    pub fn apply_document_master(
        &mut self,
        master_json: &str,
        logo: Option<Vec<u8>>,
        now: f64,
    ) -> String {
        match serde_json::from_str::<skriv_editor::DocumentMaster>(master_json) {
            Ok(m) => self.edit(|e| e.apply_document_master(&m, logo, now)),
            Err(e) => self.edit(|_| skriv_editor::Outcome {
                ok: false,
                error: Some(format!("bad document master: {e}")),
                ..Default::default()
            }),
        }
    }
}
