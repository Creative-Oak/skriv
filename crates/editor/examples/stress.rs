// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Edit and save every ODT in a directory, as the editor would, and check
//! the result. Per file, one JSON line:
//!
//! - `maps`: paragraphs whose offset map disagrees with the CRDT;
//! - `typed`, `split`, `joined`: edits that succeeded;
//! - `untouched`: elements outside the edits preserved byte for byte, of all;
//! - `reopened`: the saved file opens again with the edits in it;
//! - `row_added`, `row_found`: a row inserted into the first plain table (no
//!   merged cells), with a marker typed into it, and found there on reopening;
//! - `note_added`, `note_found`: a footnote inserted in the first editable
//!   paragraph with a marker as its text, and found again on reopening;
//!   `note_edited`, `note_edit_found`: the text of the first footnote the
//!   file already had replaced with another marker; `note_inplace`,
//!   `note_inplace_found`: then bold text typed at the end of that note's
//!   last paragraph, at the caret (a flat paragraph after the body's);
//! - `pic_added`, `pic_found`: a picture (a 37 by 23 pixel PNG, with alternative
//!   text) put into the first editable paragraph with text, and found again,
//!   with its bytes and alt text, on reopening. LibreOffice's PDF of the file
//!   must show it (an image of that size: see `edit_roundtrip.py`).
//!
//! Saved files go to `<out>/<name>`, for LibreOffice to check
//! (`fidelity/scripts/edit_roundtrip.py`).
//!
//! ```text
//! cargo run --release -p skriv-editor --example stress -- <dir> <out>
//! ```

use std::path::{Path, PathBuf};

use skriv_editor::{CharProp, CharSet, Editor, ListKind, ValueProp};
use skriv_model::PartKind;

const MARK: &str = "ÆØÅskriv";
const ROW_MARK: &str = "RÆKKEskriv";
const NOTE_MARK: &str = "FODNOTEskriv";
const NOTE_EDIT_MARK: &str = "NOTEÆNDRETskriv";
const NOTE_BOLD_MARK: &str = "NOTEFEDskriv";
const PIC_ALT: &str = "BILLEDEskriv";
/// 37 by 23 pixels: a size no picture in LibreOffice's own files has.
const PIC: &[u8] = include_bytes!("picture-37x23.png");

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().expect("dir"));
    let out = PathBuf::from(args.next().expect("out"));
    std::fs::create_dir_all(&out).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "odt"))
        .collect();
    files.sort();
    let fonts = skriv_layout::fonts::test_fonts();
    std::panic::set_hook(Box::new(|_| {}));
    for f in files {
        let line = match std::panic::catch_unwind(|| run(&f, &out, &fonts)) {
            Ok(v) => v,
            Err(p) => {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_else(|| "panic".into());
                serde_json::json!({"file": name(&f), "panic": msg})
            }
        };
        println!("{line}");
    }
}

fn name(f: &Path) -> String {
    f.file_name().unwrap().to_string_lossy().into_owned()
}

fn run(f: &Path, out: &Path, fonts: &[Vec<u8>]) -> serde_json::Value {
    let bytes = std::fs::read(f).unwrap();
    let mut ed = match Editor::open(bytes, fonts.iter().cloned()) {
        Ok(e) => e,
        Err(e) => return serde_json::json!({"file": name(f), "error": e}),
    };
    let originals: Vec<(PartKind, String)> = [PartKind::Content, PartKind::Styles, PartKind::Meta]
        .into_iter()
        .filter_map(|k| ed.source(k).map(|s| (k, s.to_owned())))
        .collect();
    let maps = ed.map_mismatches();
    let locked = ed.locked();
    let n = ed.input().paras().len();
    let mut now = 0.0;
    let (mut typed, mut split, mut joined, mut bold, mut items) = (0, 0, 0, 0, 0);
    let mut styled = 0;
    // Type into every fifth paragraph, in the middle, and make it bold.
    let mut flat = 0;
    let marks = MARK.chars().count();
    while flat < n {
        now += 50.0;
        let len = ed.para_len(flat);
        let out = ed.insert((flat, len / 2), MARK, now);
        if out.ok {
            typed += 1;
            now += 2000.0;
            let start = (flat, out.caret.1 - marks);
            if ed.format(start, out.caret, CharProp::Bold, true, now).ok {
                bold += 1;
                // Underlined, red and centred too: what survives saving.
                now += 2000.0;
                let u = ed.format(start, out.caret, CharProp::Underline, true, now);
                let c = ed.format_value(start, out.caret, ValueProp::Color, Some("#c9211e"), now);
                let a = ed.set_align(flat, flat, "center", now);
                if u.ok && c.ok && a.ok {
                    styled += 1;
                }
            }
        }
        flat += 5;
    }
    // Enter in the middle of the first list item that has text, if any.
    if let Some(f) = (0..ed.input().paras().len()).find(|f| {
        let p = &ed.input().paras()[*f];
        p.style.label.is_some() && ed.para_len(*f) > 4 && ed.editable(*f) && !p.text.contains(MARK)
    }) {
        now += 2000.0;
        if ed.split((f, 2), now).ok {
            items += 1;
        }
    }
    // Three body paragraphs in a row (no list, no table, no marker) become
    // a bulleted list; their openings are recorded for LibreOffice's check.
    let mut listed: Vec<String> = Vec::new();
    let paras = ed.input().paras().len();
    if let Some(f) = (0..paras.saturating_sub(2)).find(|f| {
        (*f..f + 3).all(|g| {
            let p = &ed.input().paras()[g];
            ed.editable(g)
                && ed.list_kind(g).is_none()
                && p.style.label.is_none()
                && p.style.heading.is_none()
                && p.text.trim().chars().count() >= 12
                && !p.text.contains(MARK)
        })
    }) {
        now += 2000.0;
        let opening: Vec<String> = (f..f + 3)
            .map(|g| ed.input().paras()[g].text.trim().chars().take(12).collect())
            .collect();
        if ed.toggle_list(f, f + 2, ListKind::Bullet, now).ok
            && ed.list_kind(f) == Some(ListKind::Bullet)
        {
            listed = opening;
        }
    }
    // Enter in the middle of the longest paragraph not typed into (or at
    // the start of the first), then Backspace it away and press Enter again
    // (so the file has one new paragraph).
    let longest = (0..ed.input().paras().len())
        .filter(|f| !ed.input().paras()[*f].text.contains(MARK))
        .max_by_key(|f| ed.para_len(*f));
    let target = longest
        .map(|f| (f, ed.para_len(f) / 2))
        .or((n > 0).then_some((0, 0)));
    if let Some((longest, mid)) = target {
        now += 2000.0;
        if ed.split((longest, mid), now).ok {
            split += 1;
            now += 2000.0;
            if ed
                .delete((longest, ed.para_len(longest)), (longest + 1, 0), now)
                .ok
            {
                joined += 1;
            }
            now += 2000.0;
            ed.split((longest, mid), now);
        }
    }
    // A row after the first row of the first plain table, with a marker in
    // its first cell: (the table's ordinal, its rows now), if it worked.
    let mut row_added: Option<(usize, usize)> = None;
    let mut attempted = false;
    let starts = ed.input().block_starts();
    let plain = ed
        .input()
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(b, blk)| match blk {
            skriv_layout::input::Block::Table(t) => Some((b, t)),
            _ => None,
        })
        .enumerate()
        .find(|(_, (b, t))| {
            let n: usize = t.rows.iter().flatten().map(|c| c.paras.len()).sum();
            !t.rows.is_empty()
                && t.rows
                    .iter()
                    .flatten()
                    .all(|c| c.colspan <= 1 && c.rowspan <= 1 && !c.paras.is_empty())
                && (starts[*b]..starts[*b] + n).all(|f| ed.editable(f))
        })
        .map(|(ord, (b, t))| (ord, starts[b], t.rows.len()));
    if let Some((ord, flat, rows)) = plain {
        attempted = true;
        now += 2000.0;
        let o = ed.insert_row(flat, true, now);
        if o.ok {
            now += 2000.0;
            if ed.insert((o.caret.0, 0), ROW_MARK, now).ok {
                row_added = Some((ord, rows + 1));
            }
        }
    }
    // The text of the first footnote the file already has, replaced.
    let mut note_edited = false;
    if let Some((f, k)) = (0..ed.input().paras().len()).find_map(|f| {
        let p = &ed.input().paras()[f];
        (ed.editable(f) && !p.notes.is_empty()).then_some((f, 0))
    }) {
        now += 2000.0;
        note_edited = ed.set_note_text(f, k, NOTE_EDIT_MARK, now).ok;
    }
    // Bold text typed at the end of that note, in place: the note's paragraphs
    // are flat paragraphs after the body's.
    let mut note_inplace = false;
    if note_edited
        && let Some((f, _)) = (0..ed.input().paras().len()).find_map(|f| {
            let p = &ed.input().paras()[f];
            (ed.editable(f) && !p.notes.is_empty()).then_some((f, 0))
        })
    {
        let base = ed.input().body_len();
        let last = ed
            .input()
            .note_paras()
            .iter()
            .enumerate()
            .filter(|(_, n)| (n.0, n.1) == (f, 0))
            .map(|(j, _)| base + j)
            .max();
        if let Some(last) = last
            && ed.editable(last)
        {
            now += 2000.0;
            let at = (last, ed.para_len(last));
            note_inplace = ed
                .insert_formatted(
                    at,
                    &format!(" {NOTE_BOLD_MARK}"),
                    &[CharSet::Flag(CharProp::Bold, true)],
                    now,
                )
                .ok;
        }
    }
    // A new footnote in the first editable paragraph with text, its text a
    // marker.
    let mut note_added = false;
    if let Some(f) = (0..ed.input().paras().len()).find(|f| {
        ed.editable(*f) && ed.para_len(*f) >= 12 && !ed.input().paras()[*f].text.contains(MARK)
    }) {
        now += 2000.0;
        let o = ed.insert_note((f, 6), false, now);
        if o.ok
            && let Some(k) = (0..ed.input().paras()[f].notes.len())
                .find(|k| ed.note_text(f, *k).is_some_and(|t| t.is_empty()))
        {
            now += 2000.0;
            note_added = ed.set_note_text(f, k, NOTE_MARK, now).ok;
        }
    }
    // A picture in the first editable paragraph with some text, described.
    let mut pic_added = false;
    let mut pic_href = None;
    if let Some(f) = (0..ed.input().paras().len())
        .find(|f| ed.editable(*f) && ed.para_len(*f) >= 12 && !ed.input().paras()[*f].hidden)
    {
        now += 2000.0;
        let o = ed.insert_picture((f, 0), PIC.to_vec(), now);
        if o.ok
            && let Some(im) = ed.input().paras()[f]
                .images
                .iter()
                .find(|i| i.at == 0 && ed.image(&i.href).is_some_and(|(b, _)| b == PIC))
        {
            let (href, ord) = (im.href.clone(), im.ord);
            now += 2000.0;
            pic_added = ed.set_picture_alt(f, ord, PIC_ALT, now).ok;
            pic_href = Some(href);
        }
    }
    let s = match ed.save() {
        Ok(s) => s,
        Err(e) => return serde_json::json!({"file": name(f), "maps": maps, "save_error": e}),
    };
    let w = skriv_odf::Written {
        bytes: s.bytes.clone(),
        content_xml: s.content_xml.clone(),
        styles_xml: s.styles_xml.clone(),
        meta_xml: s.meta_xml.clone(),
        stats: Default::default(),
    };
    let r = skriv_fidelity::structural::compare_edited(&originals, &w, &s.touched);
    let (ok, total) = r
        .untouched
        .values()
        .fold((0, 0), |(o, t), v| (o + v.ok, t + v.total));
    std::fs::write(out.join(name(f)), &s.bytes).unwrap();
    let reopened = Editor::open(s.bytes.clone(), fonts.iter().cloned()).map_err(|e| e.to_string());
    // Every marker in the saved file, and how many of them are bold.
    let (found, found_bold, found_styled) = reopened.as_ref().map_or((0, 0, 0), |e| {
        let mut n = 0;
        let mut b = 0;
        let mut st = 0;
        for (f, p) in e.input().paras().iter().enumerate() {
            let chars: Vec<char> = p.text.chars().collect();
            let m: Vec<char> = MARK.chars().collect();
            for i in 0..chars.len().saturating_sub(m.len() - 1) {
                if chars[i..i + m.len()] == m[..] {
                    n += 1;
                    if e.has((f, i), (f, i + m.len()), CharProp::Bold) {
                        b += 1;
                    }
                    let v = e.char_values((f, i), (f, i + m.len()));
                    if v.underline
                        && v.color.as_deref() == Some("#c9211e")
                        && v.align == Some("center")
                    {
                        st += 1;
                    }
                }
            }
        }
        (n, b, st)
    });
    // The new row, in the reopened file.
    let row_found = row_added.map(|(ord, rows)| {
        reopened.as_ref().is_ok_and(|e| {
            e.input()
                .blocks
                .iter()
                .filter_map(|b| match b {
                    skriv_layout::input::Block::Table(t) => Some(t),
                    _ => None,
                })
                .nth(ord)
                .is_some_and(|t| {
                    t.rows.len() == rows
                        && t.rows[1]
                            .first()
                            .is_some_and(|c| c.paras.iter().any(|p| p.text.contains(ROW_MARK)))
                })
        })
    });
    // The notes, in the reopened file.
    let note_text = |mark: &str| {
        reopened.as_ref().is_ok_and(|e| {
            e.input().paras().iter().any(|p| {
                p.notes
                    .iter()
                    .any(|n| n.paras.iter().any(|q| q.text.contains(mark)))
            })
        })
    };
    // The text typed into a note in place, bold, in the reopened file.
    let inplace_found = || {
        reopened.as_ref().is_ok_and(|e| {
            e.input().all_paras().iter().any(|q| {
                q.text.find(NOTE_BOLD_MARK).is_some_and(|b| {
                    let c = q.text[..b].chars().count();
                    q.spans.iter().any(|s| s.bold && s.range.contains(&c))
                })
            })
        })
    };
    // The picture, in the reopened file: its bytes and its alternative text.
    let pic_found = pic_added.then(|| {
        reopened.as_ref().is_ok_and(|e| {
            e.input().paras().iter().any(|p| {
                p.images.iter().any(|i| {
                    i.alt == PIC_ALT
                        && Some(&i.href) == pic_href.as_ref()
                        && e.image(&i.href)
                            .is_some_and(|(b, m)| b == PIC && m == "image/png")
                })
            })
        })
    });
    serde_json::json!({
        "file": name(f),
        "pic_added": pic_added,
        "pic_found": pic_found,
        "note_added": note_added,
        "note_found": note_added.then(|| note_text(NOTE_MARK)),
        "note_inplace": note_inplace,
        "note_inplace_found": note_inplace.then(inplace_found),
        "note_edited": note_edited,
        "note_edit_found": note_edited.then(|| note_text(NOTE_EDIT_MARK)),
        "paras": n,
        "row_attempted": attempted,
        "row_added": row_added.is_some(),
        "row_found": row_found,
        "maps": maps,
        "locked": locked,
        "typed": typed,
        "split": split,
        "joined": joined,
        "untouched": [ok, total],
        "notes": r.notes.iter().take(3).collect::<Vec<_>>(),
        "bold": bold,
        "styled": styled,
        "listed": listed,
        "items": items,
        "reopened": reopened.is_ok().then_some(found),
        "reopened_bold": found_bold,
        "reopened_styled": found_styled,
        "reopen_error": reopened.err(),
    })
}
