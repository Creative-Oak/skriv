// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The anchor chip of a float on the clipboard: copy, cut and paste carry the
//! picture with its bytes and rule, within a document, into another one and
//! through co-editing.

use skriv_layout::input::Float;

use super::pictures::PNG;
use super::*;
use crate::Placement;

fn visible(ed: &Editor) -> Vec<(usize, skriv_layout::PlacedImage)> {
    ed.pages()
        .pages
        .iter()
        .enumerate()
        .flat_map(|(i, p)| p.images.iter().map(move |im| (i, im.clone())))
        .filter(|(_, im)| im.w > 0.0)
        .collect()
}

/// The paragraph indices that hold a picture anchor.
fn anchored(ed: &Editor) -> Vec<usize> {
    ed.input()
        .paras()
        .iter()
        .enumerate()
        .filter(|(_, p)| p.images.iter().any(|i| !i.hidden))
        .map(|(f, _)| f)
        .collect()
}

#[test]
fn copying_the_chip_carries_the_picture_and_its_bytes() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(ed.insert_picture((f, 3), PNG.to_vec(), 0.0).ok);
    let blocks = ed.copy_blocks((f, 2), (f, 6));
    let pic = blocks[0]
        .runs
        .iter()
        .find_map(|r| r.pic.as_ref())
        .expect("the chip is a run with its picture");
    assert_eq!(crate::paste::b64_decode(&pic.bytes).unwrap(), PNG);
    assert!(!pic.label.is_empty());
    // The text around it is text.
    assert!(blocks[0].runs.iter().any(|r| !r.text.is_empty()));
}

#[test]
fn cutting_the_chip_and_pasting_it_elsewhere_moves_the_picture_with_its_rule() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(
        ed.insert_picture_as((f, 3), PNG.to_vec(), Placement::Hb, 0.0)
            .ok
    );
    let key = ed.input().paras()[f].images[0].key.clone();
    let blocks = ed.copy_blocks((f, 3), (f, 4));
    assert!(ed.delete((f, 3), (f, 4), 1.0).ok, "cut");
    assert!(visible(&ed).is_empty());
    let g = (f + 2..ed.input().paras().len())
        .find(|g| ed.place(*g).is_none() && ed.input().paras()[*g].text.chars().count() > 10)
        .unwrap();
    let out = ed.paste_blocks((g, 5), (g, 5), &blocks, 2.0);
    assert!(out.ok, "{:?}", out.error);
    let im = &ed.input().paras()[g].images[0];
    assert_eq!(im.float, Some(Float::Hb), "it keeps its rule");
    assert_eq!(im.key, key, "a cut that is pasted is the same picture");
    assert_eq!(visible(&ed).len(), 1);
    assert_eq!(ed.picture_placement(g, 0), Some(Placement::Hb));
    // One undo step puts the paste back.
    assert!(ed.undo().ok);
    assert!(visible(&ed).is_empty());
    assert!(ed.redo().ok);
    assert_eq!(visible(&ed).len(), 1);
    ed.check_derived().unwrap();
}

#[test]
fn copying_and_pasting_in_the_same_document_duplicates_the_picture() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(ed.insert_picture((f, 3), PNG.to_vec(), 0.0).ok);
    let blocks = ed.copy_blocks((f, 3), (f, 4));
    let g = (f + 2..ed.input().paras().len())
        .find(|g| ed.place(*g).is_none() && ed.input().paras()[*g].text.chars().count() > 10)
        .unwrap();
    assert!(ed.paste_blocks((g, 5), (g, 5), &blocks, 2.0).ok);
    assert_eq!(anchored(&ed), vec![f, g]);
    let (a, b) = (
        &ed.input().paras()[f].images[0],
        &ed.input().paras()[g].images[0],
    );
    assert_ne!(a.key, b.key, "a copy is another picture");
    assert_eq!(a.href, b.href, "the bytes are held once");
    assert_eq!(visible(&ed).len(), 2);
    ed.check_derived().unwrap();
}

#[test]
fn pasting_into_another_document_brings_the_bytes_and_syncs() {
    let bytes = letter();
    let mut a = open(&bytes);
    let mut b = open(&bytes);
    let mut c = open(&bytes);
    let f = long_para(&a, 40);
    assert!(a.insert_picture((f, 3), PNG.to_vec(), 0.0).ok);
    let blocks = a.copy_blocks((f, 3), (f, 4));
    // The text goes through JSON, as the clipboard does.
    let blocks: Vec<crate::paste::PasteBlock> =
        serde_json::from_str(&serde_json::to_string(&blocks).unwrap()).unwrap();
    b.sync_start();
    c.sync_start();
    assert!(b.paste_blocks((f, 5), (f, 5), &blocks, 1.0).ok);
    let im = b.input().paras()[f].images[0].clone();
    assert!(b.image(&im.href).is_some(), "the bytes came with it");
    assert_eq!(visible(&b).len(), 1);
    for u in b.sync_take() {
        assert!(c.sync_import(&u).unwrap().ok);
    }
    assert_eq!(visible(&c).len(), 1);
    assert!(c.image(&im.href).is_some());
    assert_eq!(b.pages(), c.pages());
}

#[test]
fn a_label_finds_the_picture_in_the_document_and_an_unknown_one_does_not() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(ed.insert_picture((f, 3), PNG.to_vec(), 0.0).ok);
    assert!(ed.set_picture_alt(f, 0, "Rådhuset i sol", 1.0).ok);
    let blocks = ed.copy_blocks((f, 3), (f, 4));
    let label = blocks[0].runs[0].pic.as_ref().unwrap().label.clone();
    assert_eq!(label, "Rådhuset i sol");
    let pic = ed
        .picture_for_label(&label)
        .expect("known in this document");
    assert_eq!(crate::paste::b64_decode(&pic.bytes).unwrap(), PNG);
    assert!(ed.picture_for_label("ukendt").is_none());
    // Braces in an alternative text cannot break the token.
    assert!(ed.set_picture_alt(f, 0, "a {b}\nc", 2.0).ok);
    let blocks = ed.copy_blocks((f, 3), (f, 4));
    assert_eq!(blocks[0].runs[0].pic.as_ref().unwrap().label, "a (b) c");
}

#[test]
fn a_picture_pasted_into_a_table_cell_goes_in_the_line() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(ed.insert_picture((f, 3), PNG.to_vec(), 0.0).ok);
    let blocks = ed.copy_blocks((f, 3), (f, 4));
    let Some(cell) = (0..ed.input().paras().len()).find(|g| ed.place(*g).is_some()) else {
        return;
    };
    assert!(ed.paste_blocks((cell, 0), (cell, 0), &blocks, 2.0).ok);
    let im = &ed.input().paras()[cell].images[0];
    assert_eq!(im.anchor, skriv_layout::input::ImgAnchor::AsChar);
}
