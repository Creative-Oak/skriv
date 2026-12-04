// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What "Søg og erstat" asks of the core besides the plain editing calls:
//! the text of every paragraph the editor can address (the body's, then the
//! notes'), the text of headers and footers as drawn, where a range of one
//! is drawn, and replacing with a text of its own for each range (regular
//! expressions with `$1`). The matching itself is in the app.

use super::Session;
use serde_json::json;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
impl Session {
    /// Every paragraph's text, the body's, then the notes', then the headers'
    /// and footers' (the flat numbering the editor uses; they are edited
    /// like the rest), joined with NUL characters.
    pub fn find_texts(&self) -> String {
        let Some(ed) = &self.ed else {
            return String::new();
        };
        let mut out = String::new();
        for (i, p) in ed.input().all_paras().iter().enumerate() {
            if i > 0 {
                out.push('\0');
            }
            out.push_str(&p.text);
        }
        out
    }

    /// The paragraphs of every page's header and footer as drawn (page
    /// numbers filled in), JSON `[[page, id, text], …]`: one entry per
    /// paragraph per page. `id` starts `hf:h` for the header and `hf:f` for
    /// the footer, and says which paragraph of it (`hf:h0`, `hf:f1.2` in a
    /// table); the same id on two pages is the same paragraph of the master
    /// page, or of another variant (first page, left page) of it.
    pub fn find_furniture(&self) -> String {
        let mut out = Vec::new();
        for (pi, page) in self.pages().pages.iter().enumerate() {
            let f = &page.furniture;
            let mut last: Option<&str> = None;
            for (l, t) in f.lines.iter().zip(&f.texts) {
                if skriv_layout::hf_ord(l.para).is_none() || last == Some(l.id.as_str()) {
                    continue;
                }
                last = Some(l.id.as_str());
                out.push(json!([pi, l.id, t]));
            }
            // The text of text boxes: `id` starts `bx:`.
            for im in &page.images {
                let Some(inner) = &im.look.inner else {
                    continue;
                };
                // A box the store holds is searched with the paragraphs.
                if im.look.boxed.as_ref().is_some_and(|b| b.live) {
                    continue;
                }
                let mut last: Option<&str> = None;
                for (l, t) in inner.lines.iter().zip(&inner.texts) {
                    if last != Some(l.id.as_str()) {
                        last = Some(l.id.as_str());
                        out.push(json!([pi, l.id, t]));
                    }
                }
            }
        }
        serde_json::Value::from(out).to_string()
    }

    /// Where characters `from..to` of the header or footer paragraph `id`
    /// on page `page` are drawn: `[x, y, w, h, …]` in page points (one
    /// rectangle per line it is on).
    pub fn furniture_rects(&self, page: usize, id: &str, from: usize, to: usize) -> Vec<f32> {
        let mut out = Vec::new();
        let Some(p) = self.pages().pages.get(page) else {
            return out;
        };
        for l in p.furniture.lines.iter().filter(|l| l.id == id) {
            let a = from.max(l.range.start);
            let b = to.min(l.range.end);
            if a >= b {
                continue;
            }
            let x0 = l.carets[a - l.range.start];
            let x1 = l.carets[b - l.range.start];
            out.extend([x0, l.y, (x1 - x0).max(0.0), l.height]);
        }
        // A text box's lines are from the box's top left corner.
        for im in &p.images {
            let Some(inner) = &im.look.inner else {
                continue;
            };
            for l in inner.lines.iter().filter(|l| l.id == id) {
                let a = from.max(l.range.start);
                let b = to.min(l.range.end);
                if a >= b {
                    continue;
                }
                let x0 = l.carets[a - l.range.start];
                let x1 = l.carets[b - l.range.start];
                out.extend([im.x + x0, im.y + l.y, (x1 - x0).max(0.0), l.height]);
            }
        }
        out
    }

    /// Replace ranges as [`Session::replace_all`] does, each with a text
    /// of its own: `texts` are the replacements in the order of the ranges,
    /// joined with NUL characters.
    pub fn replace_each(&mut self, ranges: &[u32], texts: &str, now: f64) -> String {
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
        let each: Vec<&str> = texts.split('\0').collect();
        let Some(ed) = self.ed.as_mut() else {
            return super::json(&skriv_editor::Outcome {
                ok: false,
                error: Some("no document".into()),
                ..Default::default()
            });
        };
        let r = ed.replace_each(&rs, &each, now);
        let mut v = serde_json::to_value(&r.outcome).unwrap_or_default();
        v["replaced"] = r.replaced.into();
        v["skipped"] = r.skipped.into();
        v.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(name: &str) -> Session {
        let mut s = Session::new();
        for (n, f) in skriv_layout::fonts::FILES
            .iter()
            .zip(skriv_layout::fonts::test_fonts())
        {
            s.add_face(n, f);
        }
        let path = format!(
            "{}/../../fidelity/corpus/generated/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        s.open(std::fs::read(path).unwrap()).unwrap();
        s
    }

    fn furniture(s: &Session) -> Vec<(usize, String, String)> {
        let v: Vec<(usize, String, String)> = serde_json::from_str(&s.find_furniture()).unwrap();
        v
    }

    /// The texts the find bar searches: the body's, the notes', then the
    /// headers' and footers'.
    #[test]
    fn find_texts_are_the_bodys_then_the_notes_then_the_headers() {
        let s = open("danish-municipal-letter.odt");
        let all: Vec<_> = s.find_texts().split('\0').map(str::to_owned).collect();
        let body: Vec<_> = s.texts().split('\0').map(str::to_owned).collect();
        assert_eq!(all.len(), s.hf_base() + 2);
        assert_eq!(s.hf_base(), body.len() + s.note_para_count());
        assert_eq!(all[..body.len()], body[..]);
        assert_eq!(all[body.len()], "Jf. byggelovens § 16.");
        assert_eq!(s.para_text(body.len()), all[body.len()]);
    }

    /// The letterhead's header and footer are found where they are drawn:
    /// each page has its paragraphs (page numbers filled in), the same
    /// paragraph on every page has the same id, and the rectangles of a
    /// range are on the page.
    #[test]
    fn header_and_footer_text_is_listed_per_page_with_where_it_is_drawn() {
        let s = open("letterhead-letter-first-page.odt");
        let f = furniture(&s);
        assert!(!f.is_empty(), "a header or footer");
        let pages = s.page_count();
        assert!(pages >= 2);
        // Ids say header or footer, and the page numbers differ per page.
        assert!(f.iter().all(|(_, id, _)| id.starts_with("hf:")));
        let foot: Vec<_> = f
            .iter()
            .filter(|(_, id, _)| id.starts_with("hf:f"))
            .collect();
        assert!(foot.len() >= pages, "a footer paragraph on every page");
        let side: Vec<_> = foot.iter().filter(|(_, _, t)| t.contains("Side")).collect();
        assert!(side.len() >= 2);
        assert_ne!(
            side[0].2, side[1].2,
            "the page number is filled in per page"
        );
        assert_eq!(side[0].1, side[1].1, "the same paragraph, the same id");
        // Where "Side" is drawn on its page.
        let (page, id, text) = side[0];
        let a = text.find("Side").unwrap();
        let a = text[..a].chars().count();
        let r = s.furniture_rects(*page, id, a, a + 4);
        assert_eq!(r.len() % 4, 0);
        assert!(!r.is_empty());
        assert!(r[2] > 0.0 && r[3] > 0.0, "{r:?}");
        let sizes: Vec<[f32; 2]> = serde_json::from_str(&s.page_sizes()).unwrap();
        assert!(r[0] + r[2] <= sizes[*page][0] && r[1] + r[3] <= sizes[*page][1]);
        // Nothing for a range outside the paragraph, or a page that isn't there.
        assert!(s.furniture_rects(*page, id, 10_000, 10_004).is_empty());
        assert!(s.furniture_rects(pages + 3, id, 0, 4).is_empty());
        // The header's own text is searched after the body's.
        let texts: Vec<String> = s.find_texts().split('\0').map(str::to_owned).collect();
        assert!(texts[..s.hf_base()].iter().all(|t| t != text));
        assert!(texts[s.hf_base()..].iter().any(|t| t.contains("Byggesag")));
    }

    /// A header or footer is replaced like the text: one call, one undo
    /// step, on every page.
    #[test]
    fn replacing_in_a_header_is_one_undo_step_and_shows_on_every_page() {
        let mut s = open("letterhead-letter-first-page.odt");
        let texts: Vec<String> = s.find_texts().split('\0').map(str::to_owned).collect();
        let (flat, text) = texts
            .iter()
            .enumerate()
            .skip(s.hf_base())
            .find(|(_, t)| t.contains("Byggesag"))
            .map(|(i, t)| (i, t.clone()))
            .unwrap();
        let a = text[..text.find("Byggesag").unwrap()].chars().count() as u32;
        let range = [flat as u32, a, a + 8];
        let body_before = s.texts();
        let out: serde_json::Value =
            serde_json::from_str(&s.replace_all(&range, "Sagsnr", 0.0)).unwrap();
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(out["replaced"], 1);
        assert!(s.para_text(flat).contains("Sagsnr"));
        let f = furniture(&s);
        let on_pages: Vec<usize> = f
            .iter()
            .filter(|(_, id, t)| id.starts_with("hf:h") && t.contains("Sagsnr"))
            .map(|(p, _, _)| *p)
            .collect();
        assert!(!on_pages.is_empty());
        assert_eq!(s.texts(), body_before, "the body is as it was");
        let undone: serde_json::Value = serde_json::from_str(&s.undo()).unwrap();
        assert_eq!(undone["ok"], true);
        assert!(s.para_text(flat).contains("Byggesag"));
        assert!(!s.para_text(flat).contains("Sagsnr"));
    }
}
