// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Floating pictures: the float rules (`[ht]`, `[hb]`) and the wrap modes,
//! their anchor character, their saved ODF form and co-editing.

use skriv_layout::input::{Float, ImgAnchor, Wrap};
use skriv_layout::{FloatEdge, PlacedImage};

use super::pictures::PNG;
use super::*;
use crate::{Anchor, Placement};

/// A PNG header for a picture `w` by `h` pixels (the core reads only that).
pub(super) fn fake_png(w: u32, h: u32) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    b.extend_from_slice(b"fake");
    b
}

pub(super) fn all_images(ed: &Editor) -> Vec<(usize, PlacedImage)> {
    ed.pages()
        .pages
        .iter()
        .enumerate()
        .flat_map(|(i, p)| p.images.iter().map(move |im| (i, im.clone())))
        .collect()
}

/// A body paragraph on page 0 whose text starts low on it, and the room
/// below its first line.
fn low(ed: &Editor) -> (usize, f32) {
    let page = &ed.pages().pages[0];
    let h = page.height;
    let mut best = (0, 0.0f32);
    for (f, p) in ed.input().paras().iter().enumerate() {
        if ed.place(f).is_some() || p.text.chars().count() < 40 {
            continue;
        }
        if let Some(l) = page.lines.iter().find(|l| l.para == f)
            && l.y > best.1
            && l.y < h - 150.0
        {
            best = (f, l.y);
        }
    }
    (best.0, h - 56.0 - best.1)
}

fn letter_ed() -> Editor {
    open(&letter())
}

#[test]
fn a_float_that_fits_stays_at_its_paragraph_and_is_an_anchor_character() {
    let mut ed = letter_ed();
    let f = long_para(&ed, 40);
    let len = ed.input().paras()[f].char_len();
    let out = ed.insert_picture_as((f, 3), PNG.to_vec(), Placement::Ht, 0.0);
    assert!(out.ok, "{:?}", out.error);
    // One character in the text: the anchor chip, with no width.
    assert_eq!(ed.input().paras()[f].char_len(), len + 1);
    assert_eq!(out.caret, (f, 4));
    let im = &ed.input().paras()[f].images[0];
    assert_eq!((im.float, im.chip, im.at), (Some(Float::Ht), true, 3));
    assert_eq!(im.wrap, Wrap::None);
    let placed = all_images(&ed);
    let (pg, p) = &placed[0];
    assert_eq!(*pg, 0);
    assert_eq!(p.float.unwrap().edge, FloatEdge::Here);
    assert!(p.chip);
    ed.check_derived().unwrap();
}

#[test]
fn a_picture_that_does_not_fit_goes_to_the_top_of_the_next_page() {
    let mut ed = letter_ed();
    let (f, room) = low(&ed);
    assert!(room > 60.0, "{room}");
    let before = ed.pages().pages[0].lines.len();
    // As tall as the room under the paragraph's first line, and a bit more.
    let tall = fake_png(200, (room * 4.0 / 3.0) as u32 + 40);
    let out = ed.insert_picture_as((f, 0), tall, Placement::Ht, 0.0);
    assert!(out.ok, "{:?}", out.error);
    let (pg, p) = all_images(&ed).remove(0);
    assert_eq!(pg, 1, "next page");
    assert_eq!(p.float.unwrap().edge, FloatEdge::Top);
    // The text on page 0 still fills the page up to where it did.
    assert!(ed.pages().pages[0].lines.len() >= before);
    // Undo: the picture is gone and the text is back.
    assert!(ed.undo().ok);
    assert!(all_images(&ed).is_empty());
}

#[test]
fn a_float_is_saved_as_standard_odf_with_the_intent_beside_it() {
    let mut ed = letter_ed();
    let (f, room) = low(&ed);
    let tall = fake_png(200, (room * 4.0 / 3.0) as u32 + 40);
    assert!(ed.insert_picture_as((f, 0), tall, Placement::Ht, 0.0).ok);
    let saved = ed.save().unwrap();
    let c = &saved.content_xml;
    assert!(
        c.contains("xmlns:skriv=\"urn:skriv:xmlns:odf:1.0\""),
        "namespace declared"
    );
    assert!(c.contains("skriv:float=\"ht\""));
    // Deferred to page 2: fixed to it, at the top of its text area.
    assert!(c.contains("text:anchor-type=\"page\""), "{c}");
    assert!(c.contains("text:anchor-page-number=\"2\""));
    assert!(c.contains("draw:style-name=\"skrFloatTop\""));
    assert!(c.contains("style:name=\"skrFloatTop\""));
    assert!(c.contains("style:vertical-rel=\"page-content\""));
    assert!(c.contains("style:wrap=\"none\""));
    // Reopened: the same intent, the same place, the chip where it was.
    let mut again = open(&saved.bytes);
    let im = &again.input().paras()[f].images[0];
    assert_eq!((im.float, im.chip, im.at), (Some(Float::Ht), true, 0));
    assert_eq!(all_images(&again)[0].0, 1);
    // Saving again with no edit changes nothing (the mapping is one-to-one).
    let second = again.save().unwrap();
    assert_eq!(second.content_xml, saved.content_xml);
    assert_eq!(second.bytes, saved.bytes);
}

#[test]
fn a_float_that_fits_is_saved_anchored_to_its_paragraph() {
    let mut ed = letter_ed();
    let f = long_para(&ed, 40);
    assert!(
        ed.insert_picture_as((f, 0), PNG.to_vec(), Placement::Hb, 0.0)
            .ok
    );
    let c = ed.save().unwrap().content_xml;
    assert!(c.contains("skriv:float=\"hb\""));
    assert!(c.contains("text:anchor-type=\"paragraph\""));
    assert!(c.contains("draw:style-name=\"skrFloatHere\""));
    assert!(c.contains("style:vertical-rel=\"paragraph\""));
}

#[test]
fn hb_goes_to_the_foot_of_the_next_page() {
    let mut ed = letter_ed();
    let (f, room) = low(&ed);
    let tall = fake_png(200, (room * 4.0 / 3.0) as u32 + 40);
    assert!(ed.insert_picture_as((f, 0), tall, Placement::Hb, 0.0).ok);
    let (pg, p) = all_images(&ed).remove(0);
    assert_eq!(pg, 1);
    assert_eq!(p.float.unwrap().edge, FloatEdge::Bottom);
    let page = &ed.pages().pages[1];
    assert!(p.y + p.h <= page.height + 0.01);
    for l in &page.lines {
        assert!(l.y + l.height <= p.y + 0.01);
    }
    let c = ed.save().unwrap().content_xml;
    assert!(c.contains("draw:style-name=\"skrFloatBottom\""));
    assert!(c.contains("style:vertical-pos=\"bottom\""));
}

#[test]
fn the_wrap_modes_are_laid_out_and_saved() {
    let mut ed = letter_ed();
    let f = long_para(&ed, 40);
    assert!(ed.insert_picture((f, 0), PNG.to_vec(), 0.0).ok);
    let cases = [
        (
            Placement::Square(Anchor::Para),
            Wrap::Parallel,
            "skrSquarePara",
            "parallel",
        ),
        (
            Placement::TopBottom(Anchor::Para),
            Wrap::None,
            "skrTopBottomPara",
            "none",
        ),
        (
            Placement::Behind(Anchor::Para),
            Wrap::RunThrough,
            "skrBehindPara",
            "run-through",
        ),
        (
            Placement::Front(Anchor::Page),
            Wrap::RunThrough,
            "skrFrontPage",
            "run-through",
        ),
    ];
    for (pl, wrap, style, odf) in cases {
        let out = ed.set_picture_placement(f, 0, pl, 1.0);
        assert!(out.ok, "{pl:?}: {:?}", out.error);
        let im = ed.input().paras()[f].images[0].clone();
        assert_eq!(im.wrap, wrap, "{pl:?}");
        assert!(im.chip);
        if matches!(pl, Placement::Front(_)) {
            assert!(im.front);
            assert_eq!(im.anchor, ImgAnchor::Page);
        }
        let c = ed.save().unwrap().content_xml;
        assert!(
            c.contains(&format!("draw:style-name=\"{style}\"")),
            "{pl:?}: {c}"
        );
        assert!(c.contains(&format!("style:wrap=\"{odf}\"")));
        // And it reads back the same.
        let again = open(&ed.save().unwrap().bytes);
        let back = &again.input().paras()[f].images[0];
        assert_eq!(
            (back.wrap, back.front, back.anchor),
            (im.wrap, im.front, im.anchor),
            "{pl:?}"
        );
    }
    // Back in the line: a character with width, no style.
    assert!(ed.set_picture_placement(f, 0, Placement::Inline, 2.0).ok);
    assert_eq!(ed.input().paras()[f].images[0].anchor, ImgAnchor::AsChar);
    // Every change was one undo step.
    for _ in 0..6 {
        assert!(ed.undo().ok);
    }
    assert!(ed.input().paras()[f].images.is_empty());
}

#[test]
fn a_float_syncs_and_two_peers_changing_it_converge() {
    let bytes = letter();
    let (mut a, mut b) = (open(&bytes), open(&bytes));
    a.sync_start();
    b.sync_start();
    let f = long_para(&a, 40);
    assert!(
        a.insert_picture_as((f, 2), PNG.to_vec(), Placement::Ht, 0.0)
            .ok
    );
    for u in a.sync_take() {
        assert!(b.sync_import(&u).unwrap().ok);
    }
    assert_eq!(b.input().paras()[f].images[0].float, Some(Float::Ht));
    // Both change the same picture's placement at once.
    assert!(a.set_picture_placement(f, 0, Placement::Hb, 10.0).ok);
    assert!(
        b.set_picture_placement(f, 0, Placement::Square(Anchor::Para), 10.0)
            .ok
    );
    let (ua, ub) = (a.sync_take(), b.sync_take());
    for u in ub {
        a.sync_import(&u).unwrap();
    }
    for u in ua {
        b.sync_import(&u).unwrap();
    }
    assert_eq!(a.pages(), b.pages());
    assert_eq!(a.save().unwrap().bytes, b.save().unwrap().bytes);
    a.check_derived().unwrap();
    b.check_derived().unwrap();
}

/// Writes the float samples LibreOffice is compared with (not a test: run
/// with `SKRIV_DUMP=<dir> SKRIV_PNG=<a png> cargo test dump_float_samples
/// -- --ignored`). Prints where skriv placed each picture.
#[test]
#[ignore]
fn dump_float_samples() {
    let (Ok(dir), Ok(png)) = (std::env::var("SKRIV_DUMP"), std::env::var("SKRIV_PNG")) else {
        return;
    };
    let png = std::fs::read(png).unwrap();
    let cases = [
        ("here", Placement::Ht, true),
        ("top", Placement::Ht, false),
        ("bottom", Placement::Hb, false),
        ("square", Placement::Square(Anchor::Para), true),
        ("topbottom", Placement::TopBottom(Anchor::Para), true),
        ("behind", Placement::Behind(Anchor::Para), true),
    ];
    for (name, pl, shallow) in cases {
        let mut ed = letter_ed();
        let f = if shallow {
            long_para(&ed, 40)
        } else {
            low(&ed).0
        };
        assert!(ed.insert_picture_as((f, 0), png.clone(), pl, 0.0).ok);
        let saved = ed.save().unwrap();
        std::fs::write(format!("{dir}/{name}.odt"), &saved.bytes).unwrap();
        for (pg, im) in all_images(&ed) {
            println!(
                "{name}: page {} x {:.2} y {:.2} w {:.2} h {:.2} {:?}",
                pg + 1,
                im.x,
                im.y,
                im.w,
                im.h,
                im.float
            );
        }
        if name == "square" {
            let t: Vec<char> = ed.input().paras()[f].text.chars().collect();
            for l in ed.pages().pages[0].lines.iter().filter(|l| l.para == f) {
                let txt: String = t[l.range.clone()].iter().collect();
                println!(
                    "square: line y {:.2} x_end {:.2} {txt}",
                    l.y,
                    l.carets.last().unwrap()
                );
            }
        }
        let first = |pg: usize| {
            ed.pages().pages[pg]
                .lines
                .iter()
                .map(|l| l.y)
                .fold(f32::MAX, f32::min)
        };
        println!(
            "{name}: first line y: page1 {:.2} page2 {:.2}",
            first(0),
            first(1)
        );
    }
}

#[test]
fn a_picture_moves_with_its_anchor_and_keeps_its_rule() {
    let mut ed = letter_ed();
    let f = long_para(&ed, 80);
    assert!(
        ed.insert_picture_as((f, 5), PNG.to_vec(), Placement::Hb, 0.0)
            .ok
    );
    let text = ed.input().paras()[f].text.clone();
    // Forward in its paragraph, to another paragraph, and back.
    let out = ed.move_picture(f, 0, (f, 40), 10.0);
    assert!(out.ok, "{:?}", out.error);
    let im = ed.input().paras()[f].images[0].clone();
    assert_eq!(
        (im.at, im.float),
        (39, Some(Float::Hb)),
        "after the removal it is one earlier"
    );
    assert_eq!(
        ed.input().paras()[f].text.chars().count(),
        text.chars().count()
    );
    ed.check_derived().unwrap();
    let other = (f + 1..ed.input().paras().len())
        .find(|g| ed.place(*g).is_none() && ed.input().paras()[*g].char_len() > 3)
        .unwrap();
    assert!(ed.move_picture(f, 0, (other, 2), 20.0).ok);
    assert!(ed.input().paras()[f].images.is_empty());
    let im = ed.input().paras()[other].images[0].clone();
    assert_eq!((im.at, im.float), (2, Some(Float::Hb)));
    ed.check_derived().unwrap();
    // The saved file keeps it where it is.
    let saved = ed.save().unwrap();
    let again = open(&saved.bytes);
    assert_eq!(again.input().paras()[other].images[0].at, 2);
    assert!(again.input().paras()[f].images.is_empty());
    // Each move was one undo step.
    assert!(ed.undo().ok);
    assert_eq!(ed.input().paras()[f].images.len(), 1);
    assert!(ed.undo().ok);
    assert_eq!(ed.input().paras()[f].images[0].at, 5);
    assert!(ed.redo().ok);
    assert_eq!(ed.input().paras()[f].images[0].at, 39);
    ed.check_derived().unwrap();
}

#[test]
fn a_wrapped_picture_is_nudged_by_its_offset_only() {
    let mut ed = letter_ed();
    let f = long_para(&ed, 40);
    assert!(
        ed.insert_picture_as((f, 0), PNG.to_vec(), Placement::Square(Anchor::Para), 0.0)
            .ok
    );
    let x0 = ed.pages().pages[0].images[0].x;
    let y0 = ed.pages().pages[0].images[0].y;
    assert!(ed.nudge_picture(f, 0, -10.0, 20.0, 1.0).ok);
    let im = &ed.pages().pages[0].images[0];
    assert!((im.x - (x0 - 10.0)).abs() < 0.2 && (im.y - (y0 + 20.0)).abs() < 0.2);
    assert!(ed.undo().ok);
    assert!((ed.pages().pages[0].images[0].x - x0).abs() < 0.01);
    // A float or an inline picture has no offset to nudge.
    assert!(ed.set_picture_placement(f, 0, Placement::Ht, 2.0).ok);
    assert!(!ed.nudge_picture(f, 0, 5.0, 0.0, 3.0).ok);
}

#[test]
fn two_peers_moving_the_same_picture_converge() {
    let bytes = letter();
    let (mut a, mut b) = (open(&bytes), open(&bytes));
    a.sync_start();
    b.sync_start();
    let f = long_para(&a, 80);
    assert!(
        a.insert_picture_as((f, 2), PNG.to_vec(), Placement::Ht, 0.0)
            .ok
    );
    for u in a.sync_take() {
        b.sync_import(&u).unwrap();
    }
    assert!(a.move_picture(f, 0, (f, 30), 10.0).ok);
    assert!(b.move_picture(f, 0, (f, 50), 10.0).ok);
    let (ua, ub) = (a.sync_take(), b.sync_take());
    for u in ub {
        a.sync_import(&u).unwrap();
    }
    for u in ua {
        b.sync_import(&u).unwrap();
    }
    assert_eq!(texts(&a), texts(&b));
    assert_eq!(a.pages(), b.pages());
    // Loro has no move of text: both moves insert the picture and both remove
    // the old one, so two anchors of one picture result. One counts: the
    // first in document order. The other draws as nothing.
    for ed in [&a, &b] {
        let imgs = &ed.input().paras()[f].images;
        assert_eq!(imgs.len(), 2, "both anchors are still in the text");
        assert_eq!(imgs.iter().filter(|i| i.hidden).count(), 1);
        assert_eq!(imgs.iter().filter(|i| !i.hidden).count(), 1);
        assert!(!imgs[0].hidden && imgs[1].hidden, "the first anchor wins");
        assert_eq!(
            all_images(ed).iter().filter(|(_, i)| i.w > 0.0).count(),
            1,
            "one picture on the pages"
        );
    }
    // The save has one picture, whichever peer saves (b still has both anchors).
    let saved = b.save().unwrap();
    assert_eq!(saved.content_xml.matches("<draw:frame").count(), 1);
    // The next local edit takes the extra anchor out, and the peer follows.
    let o = a.replace((f, 0), (f, 1), "x", 20.0);
    assert!(o.ok, "{:?}", o.error);
    assert_eq!(a.input().paras()[f].images.len(), 1);
    for u in a.sync_take() {
        b.sync_import(&u).unwrap();
    }
    assert_eq!(b.input().paras()[f].images.len(), 1);
    assert_eq!(a.pages(), b.pages());
    assert_eq!(all_images(&b).iter().filter(|(_, i)| i.w > 0.0).count(), 1);
    assert_eq!(a.save().unwrap().bytes, b.save().unwrap().bytes);
    a.check_derived().unwrap();
    b.check_derived().unwrap();
}
