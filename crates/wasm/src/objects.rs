// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Pictures, text boxes, footnotes/endnotes, links, bookmarks, captions,
//! cross-references, date/time fields and tables of contents for [`Session`].

use serde::Serialize;
use skriv_editor::{Editor, Outcome};
use wasm_bindgen::prelude::*;

use crate::{Session, json};

#[derive(Serialize)]
struct NoteParaDto<'a> {
    id: &'a str,
    flat: usize,
    note: [usize; 3],
    label: &'a str,
    at: usize,
    endnote: bool,
    locked: bool,
}

#[wasm_bindgen]
impl Session {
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

    /// Settings of the document's table of contents (JSON), or `null`.
    pub fn toc_settings(&self) -> String {
        match self.ed.as_ref().and_then(Editor::toc_settings) {
            Some(s) => json(&s),
            None => "null".into(),
        }
    }

    /// Whether the document's table of contents is out of sync with the headings/pages.
    pub fn toc_is_stale(&self) -> bool {
        self.ed.as_ref().is_some_and(Editor::toc_is_stale)
    }

    /// A new table of contents at (flat, offset): the headings 1 to 3 with
    /// their pages. One undo step.
    pub fn insert_toc(&mut self, flat: usize, offset: usize, now: f64) -> String {
        self.edit(|e| e.insert_toc((flat, offset), now))
    }

    /// A new table of contents at (flat, offset) with custom settings JSON.
    pub fn insert_toc_with(
        &mut self,
        flat: usize,
        offset: usize,
        settings: &str,
        now: f64,
    ) -> String {
        match serde_json::from_str::<skriv_editor::TocSettings>(settings) {
            Ok(s) => self.edit(|e| e.insert_toc_with((flat, offset), &s, now)),
            Err(e) => self.edit(|_| skriv_editor::Outcome {
                ok: false,
                error: Some(format!("bad toc settings: {e}")),
                ..Default::default()
            }),
        }
    }

    /// Reconfigure the document's table of contents from settings JSON.
    pub fn configure_toc(&mut self, settings: &str, now: f64) -> String {
        match serde_json::from_str::<skriv_editor::TocSettings>(settings) {
            Ok(s) => self.edit(|e| e.configure_toc(&s, now)),
            Err(e) => self.edit(|_| skriv_editor::Outcome {
                ok: false,
                error: Some(format!("bad toc settings: {e}")),
                ..Default::default()
            }),
        }
    }

    /// Remove the document's table of contents in one undo step.
    pub fn remove_toc(&mut self, now: f64) -> String {
        self.edit(|e| e.remove_toc(now))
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
        let v: Vec<NoteParaDto<'_>> = input
            .note_paras()
            .into_iter()
            .enumerate()
            .map(|(i, (c, k, j, p))| {
                let n = body.get(c).and_then(|b| b.notes.get(k));
                NoteParaDto {
                    id: &p.id,
                    flat: base + i,
                    note: [c, k, j],
                    label: n.map_or("", |n| n.label.as_str()),
                    at: n.map_or(0, |n| n.at),
                    endnote: n.is_some_and(|n| n.endnote),
                    locked: !ed.editable(base + i),
                }
            })
            .collect();
        json(&v)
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

    /// Snap a picture immediately to the `"top"` or `"bottom"` of its current page.
    pub fn snap_picture_page(&mut self, flat: usize, ord: usize, edge: &str, now: f64) -> String {
        self.edit(|e| e.snap_picture_page(flat, ord, edge, now))
    }

    /// Set or clear a picture's visual frame style preset (`"shadow"`, `"elevated"`, `"rounded"`, `"card"`, `"frame"`).
    pub fn set_picture_style(
        &mut self,
        flat: usize,
        ord: usize,
        style: Option<String>,
        now: f64,
    ) -> String {
        self.edit(|e| e.set_picture_style(flat, ord, style.as_deref(), now))
    }

    /// Live-drag a picture to page coordinates `(page_x, page_y)` on `page`.
    #[allow(clippy::too_many_arguments)]
    pub fn drag_picture(
        &mut self,
        flat: usize,
        ord: usize,
        target_flat: usize,
        page_x: f32,
        page_y: f32,
        page: usize,
        now: f64,
    ) -> String {
        self.edit(|e| e.drag_picture(flat, ord, target_flat, page_x, page_y, page, now))
    }

    /// Close an active live picture drag undo group.
    pub fn end_picture_drag(&mut self) {
        if let Some(e) = &mut self.ed {
            e.end_picture_drag();
        }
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
}
