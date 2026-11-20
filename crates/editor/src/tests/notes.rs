// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Notes in place: footnote and endnote bodies are paragraphs of the
//! document, edited at the caret in the note area.

use super::*;

/// The flat index of the first paragraph of the letter's footnote.
fn note_flat(ed: &Editor) -> usize {
    ed.input().body_len()
}

fn note_text_at(ed: &Editor, flat: usize) -> String {
    ed.input().all_paras()[flat].text.clone()
}

#[test]
fn note_paragraphs_follow_the_body_and_know_their_note() {
    let ed = open(&letter());
    let f = note_flat(&ed);
    assert_eq!(ed.input().all_paras().len(), f + 1);
    assert_eq!(note_text_at(&ed, f), "Jf. byggelovens § 16.");
    let cite = noted(&ed);
    assert_eq!(ed.note_of(f), Some((cite, 0, 0)));
    assert_eq!(ed.note_of(cite), None);
    assert!(ed.editable(f));
    // The note's lines carry its flat index; the label's don't.
    let page = &ed.pages().pages[0];
    let own: Vec<_> = page
        .notes
        .lines
        .iter()
        .filter(|l| l.para == f)
        .map(|l| l.range.clone())
        .collect();
    assert!(!own.is_empty());
    assert_eq!(
        page.notes
            .lines
            .iter()
            .filter(|l| l.para == skriv_layout::FURNITURE)
            .count(),
        1,
        "the citation label"
    );
}

#[test]
fn typing_enter_and_backspace_in_a_note() {
    let mut ed = open(&letter());
    let f = note_flat(&ed);
    assert!(ed.insert((f, 3), "XY", 0.0).ok);
    assert_eq!(note_text_at(&ed, f), "Jf.XY byggelovens § 16.");
    // Enter makes a new paragraph of the note.
    let out = ed.split((f, 5), 1.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(out.caret, (f + 1, 0));
    assert_eq!(note_text_at(&ed, f), "Jf.XY");
    assert_eq!(note_text_at(&ed, f + 1), " byggelovens § 16.");
    assert_eq!(ed.note_of(f + 1), Some((noted(&ed), 0, 1)));
    // Backspace at the start of the second paragraph joins them.
    let out = ed.delete((f, 5), (f + 1, 0), 2.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(note_text_at(&ed, f), "Jf.XY byggelovens § 16.");
    assert_eq!(ed.input().all_paras().len(), f + 1);
    // Saved and reopened: the text is the note's.
    let back = save_and_reopen(&mut ed);
    assert_eq!(
        note_text_at(&back, note_flat(&back)),
        "Jf.XY byggelovens § 16."
    );
}

#[test]
fn backspace_at_the_start_of_a_note_and_delete_at_its_end_do_nothing() {
    let mut ed = open(&letter());
    let f = note_flat(&ed);
    let body_last = f - 1;
    let before = texts(&ed);
    // Backspace at the start of the note's first paragraph.
    let n = ed.para_len(body_last);
    assert!(!ed.delete((body_last, n), (f, 0), 0.0).ok);
    // Delete at the end of the body's last paragraph.
    assert!(!ed.delete((body_last, n), (f, 0), 0.0).ok);
    // Delete at the end of the note's last paragraph.
    let end = ed.para_len(f);
    assert!(!ed.delete((f, end), (f + 1, 0), 0.0).ok);
    assert_eq!(texts(&ed), before);
    assert_eq!(note_text_at(&ed, f), "Jf. byggelovens § 16.");
    // A selection from the body into the note is clamped to its anchor.
    assert_eq!(ed.clamp((body_last, 0), (f, 3)), (body_last, n));
    assert_eq!(ed.clamp((f, 2), (body_last, 1)), (f, 0));
    assert_eq!(ed.clamp((f, 2), (f, 4)), (f, 4));
}

#[test]
fn bold_in_a_note_survives_saving_and_the_rest_is_byte_identical() {
    let mut ed = open(&letter());
    let f = note_flat(&ed);
    let out = ed.format((f, 0), (f, 3), CharProp::Bold, true, 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert!(ed.input().all_paras()[f].spans[0].bold);
    let saved = ed.save().unwrap();
    // The note's paragraph is regenerated around its style; the citation
    // and the rest of the document are as they were.
    assert!(
        saved
            .content_xml
            .contains("<text:note-citation>1</text:note-citation>")
    );
    assert!(saved.content_xml.contains("text:style-name=\"Footnote\""));
    let back = save_and_reopen(&mut ed);
    let g = note_flat(&back);
    assert!(back.input().all_paras()[g].spans[0].bold);
    assert!(!back.input().all_paras()[g].spans.last().unwrap().bold);
    // Editing the text of a note that has formatting keeps it.
    let mut ed = back;
    assert!(ed.insert((g, 10), "zz", 5.0).ok);
    let again = save_and_reopen(&mut ed);
    assert!(again.input().all_paras()[note_flat(&again)].spans[0].bold);
}

#[test]
fn undo_and_redo_in_a_note() {
    let mut ed = open(&letter());
    let f = note_flat(&ed);
    assert!(ed.insert((f, 0), "A", 0.0).ok);
    assert!(ed.split((f, 4), 5000.0).ok);
    assert_eq!(ed.input().all_paras().len(), f + 2);
    assert!(ed.undo().ok);
    assert_eq!(ed.input().all_paras().len(), f + 1);
    assert_eq!(note_text_at(&ed, f), "AJf. byggelovens § 16.");
    assert!(ed.undo().ok);
    assert_eq!(note_text_at(&ed, f), "Jf. byggelovens § 16.");
    assert!(ed.redo().ok);
    assert!(ed.redo().ok);
    assert_eq!(ed.input().all_paras().len(), f + 2);
    assert_eq!(note_text_at(&ed, f), "AJf.");
}

#[test]
fn an_untouched_note_is_byte_identical_and_an_edited_one_is_regenerated() {
    let mut ed = open(&letter());
    let saved = ed.save().unwrap();
    assert!(saved.content_xml.contains(LETTER_NOTE));
    assert!(saved.touched.is_empty(), "{:?}", saved.touched);
    // Typing in the body leaves the note alone.
    let mut ed = open(&letter());
    assert!(ed.insert((0, 0), "x", 0.0).ok);
    assert!(ed.save().unwrap().content_xml.contains(LETTER_NOTE));
    // Typing in the note changes it, and only it.
    let mut ed = open(&letter());
    let f = note_flat(&ed);
    assert!(ed.insert((f, 0), "Se ", 0.0).ok);
    let saved = ed.save().unwrap();
    assert!(!saved.content_xml.contains(LETTER_NOTE));
    assert!(saved.content_xml.contains("Se Jf. byggelovens § 16."));
    assert!(saved.content_xml.contains("<text:note text:id=\"ftn0\""));
}

#[test]
fn the_panel_api_still_works_on_notes_in_place() {
    let mut ed = open(&letter());
    let cite = noted(&ed);
    assert_eq!(
        ed.note_text(cite, 0).as_deref(),
        Some("Jf. byggelovens § 16.")
    );
    let out = ed.set_note_text(cite, 0, "Ny tekst\nTo", 0.0);
    assert!(out.ok, "{:?}", out.error);
    let f = note_flat(&ed);
    assert_eq!(note_text_at(&ed, f), "Ny tekst");
    assert_eq!(note_text_at(&ed, f + 1), "To");
    assert!(ed.undo().ok);
    assert_eq!(note_text_at(&ed, f), "Jf. byggelovens § 16.");
    assert_eq!(ed.input().all_paras().len(), f + 1);
}

#[test]
fn paste_into_a_note_is_plain() {
    let mut ed = open(&letter());
    let f = note_flat(&ed);
    let blocks = vec![
        PasteBlock {
            runs: vec![PasteRun {
                text: "ab".into(),
                b: true,
                ..Default::default()
            }],
            heading: Some(1),
            ..Default::default()
        },
        PasteBlock {
            runs: vec![PasteRun {
                text: "cd".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
    ];
    let out = ed.paste_blocks((f, 3), (f, 3), &blocks, 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(note_text_at(&ed, f), "Jf.ab");
    assert!(ed.input().all_paras()[f].spans.iter().any(|s| s.bold));
    assert!(ed.input().all_paras()[f].style.heading.is_none());
    assert!(ed.input().all_paras()[f + 1].text.starts_with("cd"));
    assert!(ed.input().all_paras()[f + 1].style.heading.is_none());
}

#[test]
fn locate_and_hit_round_trip_on_note_lines() {
    let ed = open(&letter());
    let f = note_flat(&ed);
    let pages = ed.pages();
    let len = ed.para_len(f);
    for k in 0..=len {
        let c = skriv_layout::locate(pages, f, k).expect("a caret in the note");
        assert!(c.note);
        let l = pages.line(&c);
        let got = skriv_layout::hit(pages, c.page, c.x, l.y + l.height / 2.0);
        assert_eq!(got, Some((f, k)), "offset {k}");
    }
}

#[test]
fn a_growing_note_pushes_its_citation_and_layout_stays_fresh() {
    let mut ed = open(&letter());
    // A citation on the last line of page 1.
    let line = ed.pages().pages[0].lines.last().unwrap().clone();
    let (cite, at) = (line.para, line.range.start);
    assert!(ed.insert_note((cite, at), false, 0.0).ok);
    let k = ed.input().paras()[cite]
        .notes
        .iter()
        .position(|n| n.at == at)
        .expect("the new note");
    let page_of = |ed: &Editor| skriv_layout::locate(ed.pages(), cite, at).unwrap().page;
    assert_eq!(page_of(&ed), 0);
    let mut now = 0.0;
    for i in 0..80 {
        now += 5000.0;
        // The note's last paragraph.
        let last = ed
            .input()
            .note_paras()
            .iter()
            .enumerate()
            .filter(|(_, n)| (n.0, n.1) == (cite, k))
            .map(|(j, _)| ed.input().body_len() + j)
            .max()
            .unwrap();
        let end = ed.para_len(last);
        let out = ed.insert(
            (last, end),
            " en lang saetning der fylder noten op og op",
            now,
        );
        assert!(out.ok, "{:?}", out.error);
        tests::assert_layout_fresh(&ed);
        ed.check_derived().unwrap();
        if i % 5 == 4 {
            now += 5000.0;
            let end = ed.para_len(last);
            assert!(ed.split((last, end), now).ok);
            tests::assert_layout_fresh(&ed);
            ed.check_derived().unwrap();
        }
        if page_of(&ed) != 0 {
            return;
        }
    }
    panic!("the citation never moved to the next page");
}
