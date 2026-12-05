// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Captions and cross-references: the numbers follow document order whatever
//! is moved, added or deleted, references follow their targets and break when
//! the target goes, and the saved file says what LibreOffice writes.

use skriv_layout::from_model::BOX_ORD;
use skriv_layout::xref::BROKEN;

use super::pictures::PNG;
use super::*;
use crate::{CaptionOptions, Placement};

/// The body paragraphs with some text (where figures can go).
fn spots(ed: &Editor) -> Vec<usize> {
    ed.input()
        .paras()
        .iter()
        .enumerate()
        .filter(|(f, p)| {
            p.text.chars().count() > 30 && ed.place(*f).is_none() && p.style.heading.is_none()
        })
        .map(|(f, _)| f)
        .collect()
}

/// The first line of every caption, in document order, with the paragraph
/// anchoring it and its `ord`.
fn captions(ed: &Editor) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    for (f, p) in ed.input().paras().iter().enumerate() {
        for im in &p.images {
            if let Some(b) = im.look.boxed.as_ref().filter(|b| b.pic.is_some()) {
                out.push((f, im.ord, b.paras[0].text.clone()));
            }
        }
    }
    out
}

fn texts_of(ed: &Editor) -> Vec<String> {
    captions(ed).into_iter().map(|c| c.2).collect()
}

/// An editor with three captioned pictures at three paragraphs.
fn three() -> Editor {
    let mut ed = open(&letter());
    let at = spots(&ed);
    // Back to front, so each paragraph's index stays.
    for (i, f) in [at[2], at[1], at[0]].into_iter().enumerate() {
        assert!(
            ed.insert_picture_as((f, 0), PNG.to_vec(), Placement::Ht, i as f64)
                .ok
        );
        let ord = ed.input().paras()[f].images[0].ord;
        let mut o = CaptionOptions::figure();
        o.text = format!("Billede {}", 3 - i);
        let out = ed.add_caption(f, Some(ord), &o, 10.0 + i as f64);
        assert!(out.ok, "{:?}", out.error);
    }
    ed
}

#[test]
fn captions_number_in_document_order() {
    let ed = three();
    assert_eq!(
        texts_of(&ed),
        [
            "Figur 1: Billede 1",
            "Figur 2: Billede 2",
            "Figur 3: Billede 3"
        ]
    );
    assert_eq!(ed.map_mismatches(), 0);
    ed.check_derived().unwrap();
}

#[test]
fn a_picture_moved_in_front_swaps_the_numbers() {
    let mut ed = three();
    let c = captions(&ed);
    // The last picture goes to the first paragraph.
    let first = spots(&ed)[0];
    assert!(ed.move_picture(c[2].0, c[2].1, (first, 0), 20.0).ok);
    assert_eq!(
        texts_of(&ed),
        [
            "Figur 1: Billede 3",
            "Figur 2: Billede 1",
            "Figur 3: Billede 2"
        ]
    );
    assert!(ed.undo().ok);
    assert_eq!(texts_of(&ed)[0], "Figur 1: Billede 1");
    ed.check_derived().unwrap();
}

#[test]
fn deleting_and_inserting_a_picture_renumbers() {
    let mut ed = three();
    let c = captions(&ed);
    assert!(ed.remove_picture(c[0].0, c[0].1, 30.0).ok);
    assert_eq!(texts_of(&ed), ["Figur 1: Billede 2", "Figur 2: Billede 3"]);
    // A new caption at the top.
    let first = spots(&ed)[0];
    assert!(
        ed.insert_picture_as((first, 0), PNG.to_vec(), Placement::Ht, 31.0)
            .ok
    );
    let ord = ed.input().paras()[first].images[0].ord;
    let mut o = CaptionOptions::figure();
    o.text = "Nyt".into();
    assert!(ed.add_caption(first, Some(ord), &o, 32.0).ok);
    assert_eq!(
        texts_of(&ed),
        ["Figur 1: Nyt", "Figur 2: Billede 2", "Figur 3: Billede 3"]
    );
    ed.check_derived().unwrap();
}

#[test]
fn a_caption_is_one_undo_step_and_the_caret_ends_in_it() {
    let mut ed = open(&letter());
    let f = spots(&ed)[0];
    assert!(
        ed.insert_picture_as((f, 0), PNG.to_vec(), Placement::Ht, 0.0)
            .ok
    );
    let ord = ed.input().paras()[f].images[0].ord;
    let out = ed.add_caption(f, Some(ord), &CaptionOptions::figure(), 1.0);
    assert!(out.ok);
    assert_eq!(texts_of(&ed), ["Figur 1: "]);
    let flat = out.caret.0;
    assert!(flat >= ed.input().body_len(), "the caret is in the caption");
    assert!(ed.undo().ok);
    assert!(captions(&ed).is_empty());
    assert!(ed.input().paras()[f].images[0].look.boxed.is_none());
    assert!(ed.redo().ok);
    assert_eq!(texts_of(&ed), ["Figur 1: "]);
}

#[test]
fn the_caption_text_is_editable() {
    let mut ed = three();
    let c = captions(&ed);
    let flat = ed.box_first_flat(c[1].0, c[1].1).unwrap();
    let end = ed.para_len(flat);
    assert!(ed.insert((flat, end), " og mere", 40.0).ok);
    assert_eq!(texts_of(&ed)[1], "Figur 2: Billede 2 og mere");
}

#[test]
fn a_table_gets_its_caption_above_and_numbers_apart_from_figures() {
    let mut ed = sample("tables-widths-merged.odt");
    let t = (0..ed.input().body_len())
        .find(|f| ed.in_table(*f))
        .unwrap();
    let mut o = CaptionOptions::table();
    o.text = "Priser".into();
    let out = ed.add_caption(t, None, &o, 0.0);
    // The table may be first in the file: then there is nothing to put the
    // caption after, and it says so; below it always works.
    let out = if out.ok {
        out
    } else {
        o.above = false;
        ed.add_caption(t, None, &o, 1.0)
    };
    assert!(out.ok, "{:?}", out.error);
    let paras = ed.input().paras();
    let cap = paras
        .iter()
        .find(|p| p.text.starts_with("Tabel 1: Priser"))
        .expect("the caption paragraph");
    assert_eq!(cap.xf.len(), 1);
    assert!(ed.undo().ok);
    assert!(
        !ed.input()
            .paras()
            .iter()
            .any(|p| p.text.starts_with("Tabel 1"))
    );
}

/// A reference to the caption `n` (from 0) put at the start of paragraph
/// `flat`.
fn refer(ed: &mut Editor, n: usize, flat: usize, format: &str, now: f64) -> Outcome {
    let key = ed
        .xref_targets()
        .into_iter()
        .filter(|t| t.kind == skriv_layout::xref::TKind::Seq)
        .nth(n)
        .unwrap()
        .key;
    ed.insert_reference((flat, 0), &key, format, false, now)
}

fn shown(ed: &Editor, flat: usize) -> String {
    ed.input().paras()[flat].text.clone()
}

#[test]
fn a_reference_shows_figur_2_and_follows_a_reorder() {
    let mut ed = three();
    let f = spots(&ed)[1];
    let was = shown(&ed, f);
    assert!(refer(&mut ed, 1, f, "category-and-value", 50.0).ok);
    assert!(shown(&ed, f).starts_with("Figur 2"), "{}", shown(&ed, f));
    assert!(shown(&ed, f).ends_with(&was));
    // Figure 2 goes in front of figure 1: the reference follows.
    let c = captions(&ed);
    let first = spots(&ed)[0];
    assert!(ed.move_picture(c[1].0, c[1].1, (first, 0), 51.0).ok);
    assert!(shown(&ed, f).starts_with("Figur 1"), "{}", shown(&ed, f));
    ed.check_derived().unwrap();
    // The number only, and above or below.
    assert!(refer(&mut ed, 2, f, "value", 52.0).ok);
    assert!(shown(&ed, f).starts_with('3'), "{}", shown(&ed, f));
    assert!(refer(&mut ed, 0, f, "direction", 53.0).ok);
    let s = shown(&ed, f);
    assert!(s.starts_with("ovenfor") || s.starts_with("nedenfor"), "{s}");
}

#[test]
fn a_reference_to_a_deleted_target_is_broken_and_listed() {
    let mut ed = three();
    let f = spots(&ed)[1];
    assert!(refer(&mut ed, 2, f, "category-and-value", 60.0).ok);
    assert!(ed.broken_references().is_empty());
    let c = captions(&ed);
    assert!(ed.remove_picture(c[2].0, c[2].1, 61.0).ok);
    assert!(shown(&ed, f).starts_with(BROKEN), "{}", shown(&ed, f));
    let broken = ed.broken_references();
    assert_eq!(broken.len(), 1);
    assert_eq!(broken[0].0, f);
    assert_eq!(broken[0].2, BROKEN);
    assert_eq!(ed.reference_target(f, broken[0].1), Some(None));
    // Undo brings it back.
    assert!(ed.undo().ok);
    assert!(shown(&ed, f).starts_with("Figur 3"));
    assert!(ed.broken_references().is_empty());
}

#[test]
fn a_reference_knows_where_its_target_is() {
    let mut ed = three();
    let f = spots(&ed)[0];
    assert!(refer(&mut ed, 2, f, "category-and-value", 70.0).ok);
    let at = ed.input().paras()[f]
        .xf
        .iter()
        .find(|x| x.len > 0)
        .unwrap()
        .at;
    let Some(Some(pos)) = ed.reference_target(f, at) else {
        panic!("a target")
    };
    // The caption paragraph of the third figure.
    assert!(pos.0 >= ed.input().body_len());
    assert!(ed.input().all_paras()[pos.0].text.starts_with("Figur 3"));
    assert_eq!(ed.reference_token(f, at).as_deref(), Some("%ref{Figur 3}"));
}

#[test]
fn a_ref_token_relinks_when_the_target_is_unambiguous() {
    let mut ed = three();
    let f = spots(&ed)[0];
    assert!(
        ed.paste_reference_token((f, 0), "Figur 2", 80.0)
            .is_some_and(|o| o.ok)
    );
    assert!(shown(&ed, f).starts_with("Figur 2"));
    assert_eq!(ed.input().paras()[f].xf.len(), 1);
    assert!(ed.paste_reference_token((f, 0), "Figur 9", 81.0).is_none());
}

#[test]
fn a_heading_reference_makes_a_bookmark_and_shows_the_heading_text() {
    let mut ed = open(&letter());
    let h = ed
        .input()
        .paras()
        .iter()
        .position(|p| p.style.heading.is_some())
        .expect("a heading");
    let title = ed.input().paras()[h].text.clone();
    let key = ed
        .xref_targets()
        .into_iter()
        .find(|t| t.kind == skriv_layout::xref::TKind::Heading && t.text == title)
        .unwrap()
        .key;
    let f = spots(&ed)[0];
    assert!(ed.insert_reference((f, 0), &key, "text", false, 90.0).ok);
    assert!(shown(&ed, f).starts_with(&title), "{}", shown(&ed, f));
    // The heading's text is as it was; the bookmark is zero-width.
    assert_eq!(ed.input().paras()[h].text, title);
    assert_eq!(ed.input().paras()[h].xm.len(), 1);
    assert_eq!(ed.map_mismatches(), 0);
    // One undo step takes the reference and the bookmark away.
    assert!(ed.undo().ok);
    assert!(ed.input().paras()[h].xm.is_empty());
}

#[test]
fn read_only_regions_refuse_a_reference() {
    let mut ed = three();
    let flat = ed.input().body_len() + 10_000;
    let key = ed.xref_targets()[0].key.clone();
    assert!(!ed.insert_reference((flat, 0), &key, "value", false, 0.0).ok);
}

#[test]
fn the_saved_file_says_what_libreoffice_writes() {
    let mut ed = three();
    let f = spots(&ed)[1];
    assert!(refer(&mut ed, 1, f, "category-and-value", 100.0).ok);
    let s = ed.save().unwrap();
    let x = &s.content_xml;
    assert!(x.contains("<text:sequence-decls>"), "{x}");
    assert!(x.contains("text:name=\"Figure\""));
    assert!(x.contains("text:formula=\"ooow:Figure+1\""));
    assert!(x.contains("style:num-format=\"1\""));
    assert_eq!(x.matches("<draw:text-box").count(), 3);
    assert!(x.contains("text:sequence-ref"));
    assert!(x.contains("text:reference-format=\"category-and-value\""));
    // The cache is what the document shows.
    assert!(x.contains(">2</text:sequence>"));
    assert!(x.contains(">Figur 2</text:sequence-ref>"), "{x}");
    // The picture is inside the text box, as a character, with the caption.
    let a = x.find("<draw:text-box").unwrap();
    let b = x[a..].find("</draw:text-box>").unwrap();
    let inner = &x[a..a + b];
    assert!(inner.contains("<draw:image"));
    assert!(inner.contains("Figur "));
    assert!(inner.contains("text:style-name=\"Caption\""), "{inner}");
    // And it reads back to the same numbers.
    let back = open(&s.bytes);
    assert_eq!(texts_of(&back), texts_of(&ed));
    assert_eq!(shown(&back, f), shown(&ed, f));
    assert_eq!(back.map_mismatches(), 0);
}

#[test]
fn box_ords_name_the_caption_frames() {
    let ed = three();
    for (_, ord, _) in captions(&ed) {
        assert!(Editor::is_box_ord(ord) && ord >= BOX_ORD);
    }
}

/// Writes the samples LibreOffice is checked against (`cargo test -p
/// skriv-editor dump_caption_samples -- --ignored`, with `SKRIV_SAMPLES`
/// naming a directory).
#[test]
#[ignore]
fn dump_caption_samples() {
    let dir = std::env::var("SKRIV_SAMPLES").expect("SKRIV_SAMPLES");
    let mut ed = three();
    let at = spots(&ed);
    // References of every kind in the first paragraph (back to front).
    let h = ed
        .input()
        .paras()
        .iter()
        .find(|p| p.style.heading.is_some())
        .unwrap()
        .text
        .clone();
    let hkey = ed
        .xref_targets()
        .into_iter()
        .find(|t| t.kind == skriv_layout::xref::TKind::Heading && t.text == h)
        .unwrap()
        .key;
    let f = at[0];
    assert!(ed.insert_reference((f, 0), &hkey, "text", false, 200.0).ok);
    for (n, fmt) in [
        (2, "page"),
        (1, "direction"),
        (1, "value"),
        (1, "category-and-value"),
    ] {
        assert!(refer(&mut ed, n, f, fmt, 201.0).ok);
    }
    let s = ed.save().unwrap();
    std::fs::write(format!("{dir}/captions.odt"), &s.bytes).unwrap();
    let lines: Vec<String> = ed.input().paras().iter().map(|p| p.text.clone()).collect();
    std::fs::write(format!("{dir}/captions.skriv.txt"), lines.join("\n")).unwrap();
}

#[test]
fn a_copied_reference_is_a_reference_again_in_the_same_document() {
    let mut ed = three();
    let f = spots(&ed)[0];
    assert!(
        ed.paste_reference_token((f, 0), "Figur 2", 80.0)
            .is_some_and(|o| o.ok)
    );
    let blocks = ed.copy_blocks((f, 0), (f, 1));
    let run = blocks[0]
        .runs
        .iter()
        .find(|r| r.xref.is_some())
        .expect("the reference travels");
    assert!(run.text.starts_with("Figur 2"));
    let g = spots(&ed)[1];
    assert!(ed.paste_blocks((g, 0), (g, 0), &blocks, 81.0).ok);
    assert_eq!(ed.input().paras()[g].xf.len(), 1);
    assert!(
        ed.input().paras()[g].text.starts_with("Figur 2"),
        "{:?}",
        ed.input().paras()[g].text
    );
    ed.check_derived().unwrap();
}

#[test]
fn a_reference_pasted_where_its_target_is_not_is_its_text() {
    let mut ed = three();
    let f = spots(&ed)[0];
    assert!(
        ed.paste_reference_token((f, 0), "Figur 2", 80.0)
            .is_some_and(|o| o.ok)
    );
    let blocks = ed.copy_blocks((f, 0), (f, 1));
    let mut other = open(&letter());
    let g = spots(&other)[0];
    assert!(other.paste_blocks((g, 0), (g, 0), &blocks, 81.0).ok);
    assert!(other.input().paras()[g].xf.is_empty());
    assert!(other.input().paras()[g].text.starts_with("Figur 2"));
}

#[test]
fn a_caption_travels_with_its_picture_and_is_numbered_in_its_new_place() {
    let mut ed = three();
    let c = captions(&ed);
    let (f, ord) = (c[0].0, c[0].1);
    let _ = ord;
    // The chip is the one character at the picture's anchor (offset 0).
    let at = 0;
    let blocks = ed.copy_blocks((f, at), (f, at + 1));
    let g = spots(&ed)[3.min(spots(&ed).len() - 1)];
    assert!(ed.paste_blocks((g, 0), (g, 0), &blocks, 82.0).ok);
    assert_eq!(captions(&ed).len(), 4);
    let t = texts_of(&ed);
    let nums: Vec<&str> = t.iter().map(|s| s.split(':').next().unwrap()).collect();
    assert_eq!(nums, ["Figur 1", "Figur 2", "Figur 3", "Figur 4"], "{t:?}");
    ed.check_derived().unwrap();
}

#[test]
fn two_peers_adding_captions_at_once_converge_with_consistent_numbers() {
    let bytes = letter();
    let (mut a, mut b) = (open(&bytes), open(&bytes));
    a.sync_start();
    b.sync_start();
    let at = spots(&a);
    // Two pictures, made by one peer and seen by the other.
    for (i, f) in [at[2], at[0]].into_iter().enumerate() {
        assert!(
            a.insert_picture_as((f, 0), PNG.to_vec(), Placement::Ht, i as f64)
                .ok
        );
    }
    for u in a.sync_take() {
        assert!(b.sync_import(&u).unwrap().ok);
    }
    // At once: each captions one of them; a also refers to the first.
    let pa = a.input().paras()[at[0]].images[0].ord;
    let pb = b.input().paras()[at[2]].images[0].ord;
    let mut o = CaptionOptions::figure();
    o.text = "fra a".into();
    assert!(a.add_caption(at[0], Some(pa), &o, 10.0).ok);
    o.text = "fra b".into();
    assert!(b.add_caption(at[2], Some(pb), &o, 10.0).ok);
    let (ua, ub) = (a.sync_take(), b.sync_take());
    for u in ub {
        assert!(a.sync_import(&u).unwrap().ok);
    }
    for u in ua {
        assert!(b.sync_import(&u).unwrap().ok);
    }
    assert_eq!(texts_of(&a), ["Figur 1: fra a", "Figur 2: fra b"]);
    assert_eq!(texts_of(&a), texts_of(&b));
    assert_eq!(a.pages(), b.pages());
    assert_eq!(a.save().unwrap().bytes, b.save().unwrap().bytes);
    a.check_derived().unwrap();
    b.check_derived().unwrap();
    // A reference one makes follows when the other moves the target.
    let f = spots(&a)[1];
    assert!(
        a.paste_reference_token((f, 0), "Figur 2", 20.0)
            .is_some_and(|o| o.ok)
    );
    for u in a.sync_take() {
        assert!(b.sync_import(&u).unwrap().ok);
    }
    let c = captions(&b);
    let first = spots(&b)[0];
    assert!(b.move_picture(c[1].0, c[1].1, (first, 0), 21.0).ok);
    for u in b.sync_take() {
        assert!(a.sync_import(&u).unwrap().ok);
    }
    assert_eq!(texts_of(&a), texts_of(&b));
    assert_eq!(a.save().unwrap().bytes, b.save().unwrap().bytes);
    a.check_derived().unwrap();
    b.check_derived().unwrap();
}

fn corpus_file(name: &str) -> Editor {
    open(&std::fs::read(corpus_dir().join(name)).unwrap())
}

fn all_text(ed: &Editor) -> String {
    let mut s = String::new();
    for p in ed.input().all_paras() {
        s.push_str(&p.text);
        s.push('\n');
    }
    s
}

#[test]
fn libreoffice_captions_and_references_are_shown_and_survive_saving() {
    for name in [
        "figures-captions-fields.odt",
        "picture-with-caption.odt",
        "picture-with-caption-in-line.odt",
    ] {
        let mut ed = corpus_file(name);
        let before = all_text(&ed);
        assert!(
            !before.contains(BROKEN),
            "{name}: a broken reference\n{before}"
        );
        ed.check_derived().unwrap();
        let saved = ed.save().unwrap();
        let mut again = open(&saved.bytes);
        assert_eq!(
            all_text(&again),
            before,
            "{name}: text differs after a save"
        );
        // And a second save changes nothing.
        assert_eq!(
            again.save().unwrap().content_xml,
            saved.content_xml,
            "{name}"
        );
    }
}

#[test]
fn the_sample_with_fields_shows_its_numbers() {
    let ed = corpus_file("figures-captions-fields.odt");
    let t = all_text(&ed);
    eprintln!("{t}");
    assert!(t.contains("Figur 1"), "{t}");
}

#[test]
fn libreoffice_caption_frames_are_drawn_with_their_text() {
    for name in [
        "picture-with-caption.odt",
        "picture-with-caption-in-line.odt",
    ] {
        let ed = corpus_file(name);
        let boxes: Vec<(bool, Vec<String>)> = ed
            .input()
            .paras()
            .iter()
            .flat_map(|p| p.images.iter())
            .filter_map(|i| i.look.boxed.as_ref())
            .map(|b| {
                (
                    b.pic.is_some(),
                    b.paras.iter().map(|p| p.text.clone()).collect(),
                )
            })
            .collect();
        eprintln!("{name}: {boxes:?}");
        assert!(
            boxes
                .iter()
                .any(|(_, t)| t.iter().any(|s| s.contains("Figur"))),
            "{name}: the caption text is not drawn: {boxes:?}"
        );
    }
}
