// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The text of a text box lives in the document store like a note's body:
//! its paragraphs have flat indices after the notes', typing, undo and
//! saving work in them, and a box nobody edited is saved as it was.

use super::*;

const FILE: &str = "text-box-and-shapes.odt";

/// The flat index of the first paragraph of the first text box.
fn first_box(ed: &Editor) -> usize {
    let base = ed.input().body_len() + ed.input().note_paras().len();
    assert!(!ed.input().box_paras().is_empty(), "the file has a text box");
    base
}

fn box_text(ed: &Editor, flat: usize) -> String {
    ed.input().all_paras()[flat].text.clone()
}

#[test]
fn the_text_of_a_box_is_in_the_flat_paragraphs_and_in_the_store() {
    let ed = sample(FILE);
    let flat = first_box(&ed);
    assert!(box_text(&ed, flat).starts_with("Inside the box"));
    assert_eq!(ed.map_mismatches(), 0);
    let p = ed.input().all_paras()[flat];
    assert!(ed.crdt.para_len(&p.id).is_some(), "the CRDT holds it");
    assert!(ed.box_of(flat).is_some());
    // Its lines are on a page, found by locate.
    let c = skriv_layout::locate(ed.pages(), flat_para(&ed, flat), 3);
    assert!(c.is_some_and(|c| c.boxed));
}

/// The `para` the layout gives the lines of box paragraph `flat`.
fn flat_para(ed: &Editor, flat: usize) -> usize {
    let base = ed.input().body_len() + ed.input().note_paras().len();
    skriv_layout::box_para(flat - base)
}

#[test]
fn typing_in_a_box_undo_and_redo() {
    let mut ed = sample(FILE);
    let flat = first_box(&ed);
    let before = box_text(&ed, flat);
    let out = ed.insert((flat, 0), "Hej ", 1000.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(box_text(&ed, flat), format!("Hej {before}"));
    assert_eq!(ed.map_mismatches(), 0);
    assert!(ed.undo().ok);
    assert_eq!(box_text(&ed, flat), before);
    assert!(ed.redo().ok);
    assert_eq!(box_text(&ed, flat), format!("Hej {before}"));
}

#[test]
fn enter_in_a_box_splits_the_paragraph_and_keeps_the_box_whole() {
    let mut ed = sample(FILE);
    let flat = first_box(&ed);
    let n = ed.input().box_paras().len();
    let before = box_text(&ed, flat);
    let out = ed.insert((flat, 6), "\n", 1000.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(ed.input().box_paras().len(), n + 1);
    assert_eq!(box_text(&ed, flat), before[..6]);
    assert_eq!(box_text(&ed, flat + 1), before[6..]);
    assert_eq!(ed.map_mismatches(), 0);
    assert!(ed.undo().ok);
    assert_eq!(ed.input().box_paras().len(), n);
    assert_eq!(box_text(&ed, flat), before);
}

#[test]
fn an_edited_box_is_saved_and_read_again_and_an_untouched_one_is_as_it_was() {
    let bytes = std::fs::read(corpus_dir().join(FILE)).unwrap();
    let mut ed = open(&bytes);
    let content = ed.source(skriv_model::PartKind::Content).unwrap().to_owned();
    let saved = ed.save().unwrap();
    assert_eq!(saved.content_xml, content, "untouched: byte for byte");
    let flat = first_box(&ed);
    assert!(ed.insert((flat, 0), "Hej ", 1000.0).ok);
    let saved = ed.save().unwrap();
    let again = open(&saved.bytes);
    let f2 = first_box(&again);
    assert!(box_text(&again, f2).starts_with("Hej Inside the box"));
    // The other shapes are still there.
    assert_eq!(
        again.input().paras().iter().flat_map(|p| &p.images).count(),
        ed.input().paras().iter().flat_map(|p| &p.images).count()
    );
}

#[test]
fn two_peers_typing_in_one_box_converge() {
    let bytes = std::fs::read(corpus_dir().join(FILE)).unwrap();
    let mut a = open(&bytes);
    let mut b = open(&bytes);
    let flat = first_box(&a);
    assert!(a.insert((flat, 0), "A: ", 1000.0).ok);
    assert!(b.insert((flat, 6), "B!", 1000.0).ok);
    let empty = loro::VersionVector::new().encode();
    let ua = a.sync_updates_since(&empty).unwrap();
    let ub = b.sync_updates_since(&empty).unwrap();
    a.sync_import(&ub).unwrap();
    b.sync_import(&ua).unwrap();
    assert_eq!(box_text(&a, flat), box_text(&b, flat));
    assert!(box_text(&a, flat).contains("A: "));
    assert!(box_text(&a, flat).contains("B!"));
    assert_eq!(a.map_mismatches(), 0);
    assert_eq!(b.map_mismatches(), 0);
    assert_eq!(a.save().unwrap().content_xml, b.save().unwrap().content_xml);
}
