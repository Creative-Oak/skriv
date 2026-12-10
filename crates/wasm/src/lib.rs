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

mod collab;
mod editing;
mod find;
mod formatting;
mod objects;
mod pages;
mod panics;
mod render;

use std::sync::Arc;

use serde::Serialize;
use skriv_editor::{Editor, Outcome};
use skriv_layout::Pages;
use skriv_layout::from_model::Omissions;
use wasm_bindgen::prelude::*;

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
    fonts: Vec<(usize, Arc<[u8]>)>,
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
        let shared: Arc<[u8]> = Arc::from(data);
        if let Some(n) = &mut self.next {
            n.add_face(i, shared.clone());
        }
        let changed = self
            .ed
            .as_mut()
            .is_some_and(|e| e.add_face(i, shared.clone()));
        self.fonts.push((i, shared));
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

    /// How many edits were followed incrementally and how many derived the
    /// whole document again (JSON `[incremental, full]`), for measuring.
    pub fn derivations(&self) -> String {
        self.ed
            .as_ref()
            .map(|e| json(&e.derivations()))
            .unwrap_or_else(|| "[0,0]".into())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::LineStarts;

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
