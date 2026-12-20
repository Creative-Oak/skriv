// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Character formatting, paragraph layout and named style bindings for
//! [`Session`].

use skriv_editor::{CharProp, Outcome, ValueProp};
use wasm_bindgen::prelude::*;

use crate::{Session, json};

#[wasm_bindgen]
impl Session {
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

    /// Clear direct character and paragraph formatting on `(af, ao)..(bf, bo)`.
    pub fn clear_formatting(
        &mut self,
        af: usize,
        ao: usize,
        bf: usize,
        bo: usize,
        now: f64,
    ) -> String {
        self.edit(|e| e.clear_formatting((af, ao), (bf, bo), now))
    }

    /// Update the named paragraph style of paragraph `flat` to match selection at `(flat, offset)`.
    pub fn update_style_from_selection(
        &mut self,
        flat: usize,
        offset: usize,
        now: f64,
    ) -> String {
        self.edit(|e| e.update_style_from_selection(flat, offset, now))
    }
}
