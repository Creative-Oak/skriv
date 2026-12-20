// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Text editing, clipboard, undo/redo, lists, tables and language bindings
//! for [`Session`].

use skriv_editor::{CharProp, CharSet, Editor, ListKind, Outcome, ValueProp};
use wasm_bindgen::prelude::*;

use crate::{Session, json};

#[wasm_bindgen]
impl Session {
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

    /// Split the paragraph at (flat, offset) (Enter).
    pub fn split(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.split((flat, offset), now))
    }

    /// A page break at (flat, offset): the text after it starts a new page.
    pub fn insert_page_break(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.insert_page_break((flat, offset), now))
    }

    /// A tab (`text:tab`) at (flat, offset).
    pub fn insert_tab(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.insert_tab((flat, offset), now))
    }

    /// A soft line break (`<text:line-break/>`, Shift+Enter) at (flat, offset).
    pub fn insert_line_break(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.insert_line_break((flat, offset), now))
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

    /// Inspect the table and cell holding `flat` (JSON or `null`).
    pub fn table_info(&self, flat: usize) -> String {
        match self.ed.as_ref().and_then(|e| e.table_info(flat)) {
            Some(info) => json(&info),
            None => "null".into(),
        }
    }

    /// Delete the entire table holding `flat`.
    pub fn delete_table(&mut self, flat: usize, now: f64) -> String {
        self.edit(|e| e.delete_table(flat, now))
    }

    /// Set the column widths (points) of the table holding `flat`.
    pub fn set_column_widths(&mut self, flat: usize, widths: &[f32], now: f64) -> String {
        self.edit(|e| e.set_column_widths(flat, widths, now))
    }

    /// Toggle whether row 0 of the table repeats as a header across page breaks.
    pub fn toggle_header_row(&mut self, flat: usize, now: f64) -> String {
        self.edit(|e| e.toggle_header_row(flat, now))
    }

    /// Set cell shading (`bg`, empty = clear, null = unchanged) and/or border preset on `scope` (`"cell"`, `"row"`, `"table"`).
    pub fn set_cell_style(
        &mut self,
        flat: usize,
        bg: Option<String>,
        border: Option<String>,
        scope: &str,
        now: f64,
    ) -> String {
        self.edit(|e| e.set_cell_style(flat, bg.as_deref(), border.as_deref(), scope, now))
    }

    /// Merge the cell at `flat` with its neighbor (`"right"` or `"down"`).
    pub fn merge_cells(&mut self, flat: usize, dir: &str, now: f64) -> String {
        self.edit(|e| e.merge_cells(flat, dir, now))
    }

    /// Split a merged cell at `flat` back into individual cells.
    pub fn split_cell(&mut self, flat: usize, now: f64) -> String {
        self.edit(|e| e.split_cell(flat, now))
    }

    /// Move a heading section subtree to sit before `before_flat` (`< 0` = end of document).
    pub fn move_section(&mut self, heading_flat: usize, before_flat: i32, now: f64) -> String {
        let target = (before_flat >= 0).then_some(before_flat as usize);
        self.edit(|e| e.move_section(heading_flat, target, now))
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
}
