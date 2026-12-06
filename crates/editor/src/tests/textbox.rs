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
    assert!(
        !ed.input().box_paras().is_empty(),
        "the file has a text box"
    );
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
    let content = ed
        .source(skriv_model::PartKind::Content)
        .unwrap()
        .to_owned();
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

#[test]
fn undo_takes_back_only_ones_own_typing_in_a_shared_box() {
    let bytes = std::fs::read(corpus_dir().join(FILE)).unwrap();
    let mut a = open(&bytes);
    let mut b = open(&bytes);
    let flat = first_box(&a);
    let len = box_text(&a, flat).chars().count();
    assert!(a.insert((flat, len), " Anna", 1000.0).ok);
    assert!(b.insert((flat, 0), "Ben ", 1000.0).ok);
    let empty = loro::VersionVector::new().encode();
    let ua = a.sync_updates_since(&empty).unwrap();
    let ub = b.sync_updates_since(&empty).unwrap();
    a.sync_import(&ub).unwrap();
    b.sync_import(&ua).unwrap();
    assert_eq!(box_text(&a, flat), box_text(&b, flat));
    assert!(a.undo().ok);
    let t = box_text(&a, flat);
    assert!(t.starts_with("Ben ") && !t.ends_with(" Anna"), "{t:?}");
    assert_eq!(a.map_mismatches(), 0);
}

#[test]
fn a_batch_of_remote_updates_keeps_the_undo_stack() {
    let mut a = open(&letter());
    let mut b = open(&letter());
    let f = long_para(&a, 40);
    assert!(
        a.insert_text_box((f, 10), &BoxOptions::default(), 1000.0)
            .ok
    );
    let first = a.box_first_flat(f, BOX_ORD).unwrap();
    for (k, c) in "midten".chars().enumerate() {
        assert!(
            a.insert((first, k), &c.to_string(), 2000.0 + 10.0 * k as f64)
                .ok
        );
    }
    let vb = b.sync_version();
    let u = a.sync_updates_since(&vb).unwrap();
    b.sync_import(&u).unwrap();
    let fb = b.box_first_flat(f, BOX_ORD).unwrap();
    assert!(a.can_undo());
    for (k, c) in " Anna".chars().enumerate() {
        assert!(
            a.insert((first, 6 + k), &c.to_string(), 9000.0 + 10.0 * k as f64)
                .ok
        );
    }
    let mut ups = Vec::new();
    let mut vb = a.sync_version();
    for (k, c) in "Ben ".chars().enumerate() {
        assert!(
            b.insert((fb, k), &c.to_string(), 9000.0 + 10.0 * k as f64)
                .ok
        );
        ups.push(b.sync_updates_since(&vb).unwrap());
        vb = b.sync_version();
    }
    assert!(a.sync_import_batch(&ups).ok);
    assert_eq!(a.box_text(f, BOX_ORD).as_deref(), Some("Ben midten Anna"));
    assert!(
        a.can_undo(),
        "Loro's import_batch would have emptied the stack"
    );
    assert!(a.undo().ok);
    let t = a.box_text(f, BOX_ORD).unwrap();
    assert!(t.starts_with("Ben ") && !t.ends_with("Anna"), "{t:?}");
}

// ---------------------------------------------------------------- inserting

use skriv_layout::from_model::BOX_ORD;

fn letter_ed() -> Editor {
    open(&letter())
}

fn images_of(ed: &Editor, flat: usize) -> Vec<skriv_layout::input::Img> {
    ed.input().paras()[flat].images.clone()
}

#[test]
fn a_new_text_box_is_a_float_with_a_chip_and_its_text_is_typed_in_it() {
    let mut ed = letter_ed();
    let f = long_para(&ed, 40);
    let out = ed.insert_text_box((f, 10), &BoxOptions::default(), 1000.0);
    assert!(out.ok, "{:?}", out.error);
    let im = images_of(&ed, f)
        .into_iter()
        .find(|i| i.ord == BOX_ORD)
        .expect("the box");
    assert!(im.chip, "an anchor chip");
    assert_eq!(im.float, Some(skriv_layout::input::Float::Ht));
    assert!(im.look.boxed.as_ref().unwrap().live);
    // Its text can be typed in.
    let first = ed.box_first_flat(f, BOX_ORD).expect("a paragraph");
    assert_eq!(ed.input().all_paras()[first].text, "");
    assert!(ed.insert((first, 0), "Hej verden", 2000.0).ok);
    assert_eq!(ed.box_text(f, BOX_ORD).as_deref(), Some("Hej verden"));
    assert_eq!(ed.map_mismatches(), 0);
    // One undo step takes the typing, the next the whole box.
    assert!(ed.undo().ok);
    assert_eq!(ed.box_text(f, BOX_ORD).as_deref(), Some(""));
    assert!(ed.undo().ok);
    assert!(images_of(&ed, f).iter().all(|i| i.ord != BOX_ORD));
    assert!(ed.redo().ok);
    assert!(images_of(&ed, f).iter().any(|i| i.ord == BOX_ORD));
}

#[test]
fn a_text_box_is_placed_moved_resized_and_removed_like_a_picture() {
    use crate::{Anchor, Placement};
    let mut ed = letter_ed();
    let f = long_para(&ed, 40);
    assert!(
        ed.insert_text_box(
            (f, 10),
            &BoxOptions {
                text: "x".into(),
                ..Default::default()
            },
            1.0
        )
        .ok
    );
    assert_eq!(ed.picture_placement(f, BOX_ORD), Some(Placement::Ht));
    assert!(
        ed.set_picture_placement(f, BOX_ORD, Placement::Square(Anchor::Char), 2.0)
            .ok
    );
    assert_eq!(
        ed.picture_placement(f, BOX_ORD),
        Some(Placement::Square(Anchor::Char))
    );
    assert!(ed.nudge_picture(f, BOX_ORD, 10.0, 5.0, 3.0).ok);
    assert!(ed.resize_picture(f, BOX_ORD, 200.0, 90.0, 4.0).ok);
    let im = images_of(&ed, f)
        .into_iter()
        .find(|i| i.ord == BOX_ORD)
        .unwrap();
    assert!(
        (im.w - 200.0).abs() < 0.5 && (im.h - 90.0).abs() < 0.5,
        "{} {}",
        im.w,
        im.h
    );
    // Crop and rotation are for pictures.
    assert!(!ed.crop_picture(f, BOX_ORD, [0.1; 4], 5.0).ok);
    assert!(!ed.rotate_picture(f, BOX_ORD, 30.0, 5.0).ok);
    // Move to another paragraph: its text goes with it.
    let g = (0..ed.input().body_len())
        .find(|g| *g != f && ed.input().paras()[*g].text.len() > 20)
        .unwrap();
    assert!(ed.move_picture(f, BOX_ORD, (g, 5), 6.0).ok);
    assert_eq!(ed.box_text(g, BOX_ORD).as_deref(), Some("x"));
    assert!(ed.remove_picture(g, BOX_ORD, 7.0).ok);
    assert!(ed.input().box_paras().is_empty());
    assert_eq!(ed.map_mismatches(), 0);
}

#[test]
fn a_new_text_box_is_saved_as_a_frame_and_read_again_whole() {
    let mut ed = letter_ed();
    let f = long_para(&ed, 40);
    assert!(
        ed.insert_text_box(
            (f, 10),
            &BoxOptions {
                text: "Første\nAnden".into(),
                ..Default::default()
            },
            1.0
        )
        .ok
    );
    let saved = ed.save().unwrap();
    let xml = &saved.content_xml;
    assert!(xml.contains("<draw:text-box"), "a text box is written");
    assert!(xml.contains("Første") && xml.contains("Anden"));
    assert!(xml.contains("skriv:float=\"ht\""));
    let again = open(&saved.bytes);
    let g = again
        .input()
        .paras()
        .iter()
        .position(|p| p.images.iter().any(|i| i.ord == BOX_ORD))
        .expect("the box is back");
    assert_eq!(again.box_text(g, BOX_ORD).as_deref(), Some("Første\nAnden"));
    let im = images_of(&again, g)
        .into_iter()
        .find(|i| i.ord == BOX_ORD)
        .unwrap();
    assert_eq!(im.float, Some(skriv_layout::input::Float::Ht));
    assert!(
        im.look.boxed.as_ref().unwrap().stroke.is_some(),
        "its outline survives"
    );
    // Saving again changes nothing.
    let mut again = again;
    let content = again
        .source(skriv_model::PartKind::Content)
        .unwrap()
        .to_owned();
    assert_eq!(again.save().unwrap().content_xml, content);
}

// ---------------------------------------------------------------- clipboard

fn with_box(text: &str) -> (Editor, usize) {
    let mut ed = letter_ed();
    let f = long_para(&ed, 40);
    assert!(
        ed.insert_text_box(
            (f, 3),
            &BoxOptions {
                text: text.into(),
                ..Default::default()
            },
            0.0
        )
        .ok
    );
    (ed, f)
}

fn target(ed: &Editor, f: usize) -> usize {
    (f + 2..ed.input().body_len())
        .find(|g| ed.place(*g).is_none() && ed.input().paras()[*g].text.chars().count() > 10)
        .unwrap()
}

#[test]
fn the_chip_of_a_text_box_cuts_and_pastes_and_the_text_goes_with_it() {
    let (mut ed, f) = with_box("Flyt mig");
    let key = images_of(&ed, f)
        .iter()
        .find(|i| i.ord == BOX_ORD)
        .unwrap()
        .key
        .clone();
    let blocks = ed.copy_blocks((f, 3), (f, 4));
    let pic = blocks[0]
        .runs
        .iter()
        .find_map(|r| r.pic.as_ref())
        .expect("the chip");
    assert_eq!(pic.label, "Flyt mig");
    assert_eq!(pic.texts, vec!["Flyt mig".to_string()]);
    assert!(ed.delete((f, 3), (f, 4), 1.0).ok, "cut");
    assert!(ed.input().box_paras().is_empty());
    let g = target(&ed, f);
    let out = ed.paste_blocks((g, 5), (g, 5), &blocks, 2.0);
    assert!(out.ok, "{:?}", out.error);
    let im = images_of(&ed, g)
        .into_iter()
        .find(|i| i.ord == BOX_ORD)
        .unwrap();
    assert_eq!(im.key, key, "a cut that is pasted is the same box");
    assert_eq!(
        im.float,
        Some(skriv_layout::input::Float::Ht),
        "with its rule"
    );
    assert_eq!(ed.box_text(g, BOX_ORD).as_deref(), Some("Flyt mig"));
    assert!(ed.undo().ok);
    assert!(ed.input().box_paras().is_empty());
    assert!(ed.redo().ok);
    assert_eq!(ed.box_text(g, BOX_ORD).as_deref(), Some("Flyt mig"));
    ed.check_derived().unwrap();
}

#[test]
fn copying_a_text_box_duplicates_it_with_a_text_of_its_own() {
    let (mut ed, f) = with_box("Kopi");
    let blocks = ed.copy_blocks((f, 3), (f, 4));
    let g = target(&ed, f);
    assert!(ed.paste_blocks((g, 5), (g, 5), &blocks, 2.0).ok);
    let a = images_of(&ed, f)
        .into_iter()
        .find(|i| i.ord == BOX_ORD)
        .unwrap();
    let b = images_of(&ed, g)
        .into_iter()
        .find(|i| i.ord == BOX_ORD)
        .unwrap();
    assert_ne!(a.key, b.key, "a copy is another box");
    // Typing in the copy leaves the original alone.
    let first = ed.box_first_flat(g, BOX_ORD).unwrap();
    assert!(ed.insert((first, 4), "!", 3.0).ok);
    assert_eq!(ed.box_text(g, BOX_ORD).as_deref(), Some("Kopi!"));
    assert_eq!(ed.box_text(f, BOX_ORD).as_deref(), Some("Kopi"));
    assert_eq!(ed.map_mismatches(), 0);
    ed.check_derived().unwrap();
}

#[test]
fn pasting_a_text_box_into_another_document_brings_the_text_and_the_token_finds_it() {
    let (a, f) = with_box("Til dig");
    let blocks = a.copy_blocks((f, 3), (f, 4));
    let blocks: Vec<crate::paste::PasteBlock> =
        serde_json::from_str(&serde_json::to_string(&blocks).unwrap()).unwrap();
    let mut b = letter_ed();
    assert!(b.paste_blocks((f, 5), (f, 5), &blocks, 1.0).ok);
    assert_eq!(b.box_text(f, BOX_ORD).as_deref(), Some("Til dig"));
    assert_eq!(b.map_mismatches(), 0);
    // `%tekstboks{Til dig}` stands for the box a document holds.
    let p = a.box_for_label("Til dig").expect("the box with that label");
    assert_eq!(p.texts, vec!["Til dig".to_string()]);
    assert!(a.box_for_label("Findes ikke").is_none());
    // A box the sync made reaches a second peer whole.
    let mut c = letter_ed();
    c.sync_start();
    let mut d = letter_ed();
    d.sync_start();
    assert!(c.paste_blocks((f, 5), (f, 5), &blocks, 1.0).ok);
    let empty = loro::VersionVector::new().encode();
    let up = c.sync_updates_since(&empty).unwrap();
    d.sync_import(&up).unwrap();
    assert_eq!(d.box_text(f, BOX_ORD).as_deref(), Some("Til dig"));
}
