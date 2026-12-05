// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Cropping and turning pictures: the model, the layout round the turned
//! box, the saved ODF form (`fo:clip`, `draw:transform`), reopening, undo
//! and co-editing.

use super::floats_support::{all_images, fake_png};
use super::*;
use crate::{Anchor, Placement};

/// A 192 by 96 pixel picture: 144 by 72 points.
fn pic() -> Vec<u8> {
    fake_png(192, 96)
}

fn setup() -> (Editor, usize) {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(
        ed.insert_picture_as((f, 3), pic(), Placement::Square(Anchor::Para), 0.0)
            .ok
    );
    (ed, f)
}

fn placed(ed: &Editor) -> skriv_layout::PlacedImage {
    all_images(ed).remove(0).1
}

#[test]
fn crop_keeps_the_scale_and_shrinks_the_frame() {
    let (mut ed, f) = setup();
    let before = placed(&ed);
    assert!((before.w - 144.0).abs() < 0.1, "{}", before.w);
    // Trim a quarter off the left and a fifth off the bottom.
    let out = ed.crop_picture(f, 0, [0.0, 0.0, 0.2, 0.25], 1.0);
    assert!(out.ok, "{:?}", out.error);
    let now = placed(&ed);
    assert!((now.w - 108.0).abs() < 0.2, "{}", now.w);
    assert!((now.h - 57.6).abs() < 0.2, "{}", now.h);
    // The untrimmed part stays where it was: the left edge moved right by what was cut.
    assert!(
        (now.x - (before.x + 36.0)).abs() < 0.3,
        "{} {}",
        now.x,
        before.x
    );
    let c = ed.picture_crop(f, 0).unwrap();
    assert!(
        (c[2] - 0.2).abs() < 1e-4 && (c[3] - 0.25).abs() < 1e-4,
        "{c:?}"
    );
    // Cropping again further keeps the scale of the first: 108 pt for 75 %.
    assert!(ed.crop_picture(f, 0, [0.0, 0.0, 0.2, 0.5], 2.0).ok);
    assert!((placed(&ed).w - 72.0).abs() < 0.3);
    // Reset: the whole picture at that scale again.
    assert!(ed.reset_crop(f, 0, 3.0).ok);
    assert!((placed(&ed).w - 144.0).abs() < 0.3);
    assert!(ed.picture_crop(f, 0).is_none());
    // Nothing to reset now.
    assert!(!ed.reset_crop(f, 0, 4.0).ok);
    ed.check_derived().unwrap();
}

#[test]
fn each_crop_and_each_turn_is_one_undo_step() {
    let (mut ed, f) = setup();
    let w0 = placed(&ed).w;
    assert!(ed.crop_picture(f, 0, [0.1, 0.1, 0.1, 0.1], 10.0).ok);
    assert!(ed.rotate_picture(f, 0, 30.0, 20.0).ok);
    assert!(ed.undo().ok);
    assert_eq!(ed.picture_rotation(f, 0), 0.0);
    assert!(ed.picture_crop(f, 0).is_some());
    assert!(ed.undo().ok);
    assert!(ed.picture_crop(f, 0).is_none());
    assert!((placed(&ed).w - w0).abs() < 0.1);
    assert!(ed.redo().ok);
    assert!(ed.redo().ok);
    assert_eq!(ed.picture_rotation(f, 0), 30.0);
}

#[test]
fn a_turned_picture_lays_out_as_its_bounding_box() {
    let (mut ed, f) = setup();
    let flat = placed(&ed);
    assert!(ed.rotate_picture(f, 0, 90.0, 1.0).ok);
    let p = placed(&ed);
    // A quarter turn swaps the box's sides; the picture is 144 by 72 inside it.
    assert!(
        (p.w - 72.0).abs() < 0.1 && (p.h - 144.0).abs() < 0.1,
        "{} {}",
        p.w,
        p.h
    );
    assert_eq!((p.look.pw, p.look.ph, p.look.rot), (144.0, 72.0, 90.0));
    // The centre stays where the unturned frame's was.
    let (c0, c1) = (
        (flat.x + flat.w / 2.0, flat.y + flat.h / 2.0),
        (p.x + p.w / 2.0, p.y + p.h / 2.0),
    );
    assert!(
        (c0.0 - c1.0).abs() < 0.1 && (c0.1 - c1.1).abs() < 0.1,
        "{c0:?} {c1:?}"
    );
    // 30 degrees: 144 cos30 + 72 sin30 by 144 sin30 + 72 cos30.
    assert!(ed.rotate_picture(f, 0, 30.0, 2.0).ok);
    let p = placed(&ed);
    assert!(
        (p.w - 160.71).abs() < 0.1 && (p.h - 134.35).abs() < 0.1,
        "{} {}",
        p.w,
        p.h
    );
    // A full turn is none; "left" is minus a quarter.
    assert!(ed.rotate_picture(f, 0, 360.0, 3.0).ok);
    assert_eq!(ed.picture_rotation(f, 0), 0.0);
    assert!(ed.rotate_picture_by(f, 0, -90.0, 4.0).ok);
    assert_eq!(ed.picture_rotation(f, 0), 270.0);
}

#[test]
fn text_goes_round_the_turned_box() {
    let (mut ed, f) = setup();
    let lines_x = |ed: &Editor| -> Vec<f32> {
        // Where each line of the paragraph ends and stands: they change when the box does.
        ed.pages().pages[0]
            .lines
            .iter()
            .filter(|l| l.para == f)
            .map(|l| l.range.end as f32 + l.y)
            .collect()
    };
    let before = lines_x(&ed);
    assert!(ed.rotate_picture(f, 0, 90.0, 1.0).ok);
    // The box is 72 wide (it was 144), so the lines beside it start nearer the picture's
    // left edge or the margin, but the lines are not all where they were.
    assert_ne!(before, lines_x(&ed));
    ed.check_derived().unwrap();
}

#[test]
fn saved_as_libreoffice_writes_it_and_read_back() {
    let (mut ed, f) = setup();
    assert!(ed.crop_picture(f, 0, [0.1, 0.0, 0.0, 0.25], 1.0).ok);
    assert!(ed.rotate_picture(f, 0, 30.0, 2.0).ok);
    let saved = ed.save().unwrap();
    let c = &saved.content_xml;
    // fo:clip on the graphic style: lengths on the picture's natural size (144 by 72 pt).
    assert!(
        c.contains("fo:clip=\"rect(0.254cm, 0.000cm, 0.000cm, 1.270cm)\""),
        "{c}"
    );
    // draw:transform: about the frame's centre, in radians counter-clockwise (330 degrees).
    assert!(c.contains("draw:transform=\"translate (-"), "{c}");
    assert!(c.contains("rotate (5.759586531581) translate ("), "{c}");
    let mut again = open(&saved.bytes);
    assert_eq!(again.picture_rotation(f, 0), 30.0);
    let c1 = again.picture_crop(f, 0).unwrap();
    assert!(
        (c1[0] - 0.1).abs() < 0.01 && (c1[3] - 0.25).abs() < 0.01,
        "{c1:?}"
    );
    // The reopened file is the same on the page, and saving it again changes nothing.
    assert_eq!(placed(&again).w, placed(&ed).w);
    let twice = again.save().unwrap();
    assert_eq!(twice.content_xml, saved.content_xml);
}

/// A package with a picture as LibreOffice writes a cropped, turned one: the crop
/// in `fo:clip` on the graphic style, the turn in `draw:transform` (measured, see
/// docs/phase1/m11-frames.md).
fn libreoffice_like() -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let plain = zip::write::SimpleFileOptions::default();
    z.start_file(
        "mimetype",
        plain.compression_method(zip::CompressionMethod::Stored),
    )
    .unwrap();
    z.write_all(b"application/vnd.oasis.opendocument.text")
        .unwrap();
    z.start_file("content.xml", plain).unwrap();
    // 4 cm by 2 cm frame; clip 1 cm off the left and 0.5 cm off the top of a
    // 144 by 72 pt (5.08 by 2.54 cm) picture; turned 30 degrees about the centre.
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" office:version="1.3"><office:automatic-styles><style:style style:name="fr1" style:family="graphic" style:parent-style-name="Graphics"><style:graphic-properties style:wrap="parallel" style:vertical-pos="from-top" style:vertical-rel="paragraph" style:horizontal-pos="from-left" style:horizontal-rel="paragraph" fo:clip="rect(0.5cm, 0cm, 0cm, 1cm)"/></style:style></office:automatic-styles><office:body><office:text><text:p>Hej verden og en lang tekst der skal go rundt om billedet, saa der er noget at flyde omkring. Hej verden og en lang tekst der skal go rundt om billedet.<draw:frame draw:style-name="fr1" draw:name="Billede1" text:anchor-type="paragraph" svg:x="8cm" svg:y="0.5cm" svg:width="4cm" svg:height="2cm" draw:z-index="0" draw:transform="translate (-10cm -1.5cm) rotate (0.523598775598299) translate (10cm 1.5cm)"><draw:image xlink:href="Pictures/a.png" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/></draw:frame></text:p></office:text></office:body></office:document-content>"#,
    )
    .unwrap();
    z.start_file("Pictures/a.png", plain).unwrap();
    z.write_all(super::pictures::PNG).unwrap();
    z.start_file("META-INF/manifest.xml", plain).unwrap();
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.text"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="Pictures/a.png" manifest:media-type="image/png"/></manifest:manifest>"#,
    )
    .unwrap();
    z.finish().unwrap().into_inner()
}

#[test]
fn a_libreoffice_file_with_a_clip_and_a_transform_is_read_and_kept() {
    let bytes = libreoffice_like();
    let mut ed = open(&bytes);
    let im = placed(&ed);
    // 30 degrees on a 4 by 2 cm (113.39 by 56.69 pt) frame.
    assert!(
        (im.look.rot - 30.0 + 0.0).abs() < 0.01 || (im.look.rot - 330.0).abs() < 0.01,
        "{}",
        im.look.rot
    );
    let (bw, bh) = skriv_layout::input::Look::bounds(im.look.rot, im.look.pw, im.look.ph);
    assert!((im.w - bw).abs() < 0.1 && (im.h - bh).abs() < 0.1);
    assert!((im.look.pw - 113.39).abs() < 0.1);
    // The clip is in lengths on the picture's natural size: 1 cm of 5.08, 0.5 of 2.54.
    let c = ed.picture_crop(0, 0).unwrap();
    assert!(
        (c[3] - 1.0 / 5.08).abs() < 0.002 && (c[0] - 0.5 / 2.54).abs() < 0.002,
        "{c:?}"
    );
    // Not edited: saved byte for byte as it was.
    assert_eq!(
        ed.save().unwrap().content_xml,
        String::from_utf8(super::pictures::entry(&bytes, "content.xml").unwrap()).unwrap()
    );
    // Turned further: the transform is rewritten, the file's crop is kept.
    assert!(ed.rotate_picture(0, 0, 90.0, 1.0).ok);
    let s = ed.save().unwrap();
    assert!(
        s.content_xml.contains("rotate (4.712388980385)"),
        "{}",
        s.content_xml
    );
    assert!(
        s.content_xml
            .contains("fo:clip=\"rect(0.5cm, 0cm, 0cm, 1cm)\"")
    );
}

#[test]
fn a_crop_and_a_turn_sync_and_two_peers_converge() {
    let bytes = letter();
    let (mut a, mut b) = (open(&bytes), open(&bytes));
    a.sync_start();
    b.sync_start();
    let f = long_para(&a, 40);
    assert!(a.insert_picture_as((f, 2), pic(), Placement::Ht, 0.0).ok);
    for u in a.sync_take() {
        assert!(b.sync_import(&u).unwrap().ok);
    }
    // One crops, the other turns, at once.
    assert!(a.crop_picture(f, 0, [0.0, 0.2, 0.0, 0.0], 10.0).ok);
    assert!(b.rotate_picture(f, 0, 45.0, 10.0).ok);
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

/// Writes the crop and rotation samples LibreOffice is compared with (not a
/// test: `SKRIV_DUMP=<dir> SKRIV_PNG=<png, 200 by 100 px> cargo test -p
/// skriv-editor dump_crop_samples -- --ignored --nocapture`). Prints where
/// skriv placed each picture and its paragraph's lines.
#[test]
#[ignore]
fn dump_crop_samples() {
    let (Ok(dir), Ok(png)) = (std::env::var("SKRIV_DUMP"), std::env::var("SKRIV_PNG")) else {
        return;
    };
    let png = std::fs::read(png).unwrap();
    type Edit = fn(&mut Editor, usize);
    let cases: [(&str, Placement, Edit); 5] = [
        ("crop", Placement::Square(Anchor::Para), |e, f| {
            assert!(e.crop_picture(f, 0, [0.1, 0.0, 0.2, 0.25], 1.0).ok)
        }),
        ("rot30", Placement::Square(Anchor::Para), |e, f| {
            assert!(e.rotate_picture(f, 0, 30.0, 1.0).ok)
        }),
        ("rot90", Placement::Square(Anchor::Para), |e, f| {
            assert!(e.rotate_picture(f, 0, 90.0, 1.0).ok)
        }),
        ("rot30float", Placement::Ht, |e, f| {
            assert!(e.rotate_picture(f, 0, 30.0, 1.0).ok)
        }),
        ("cropturn", Placement::Square(Anchor::Para), |e, f| {
            assert!(e.crop_picture(f, 0, [0.0, 0.2, 0.0, 0.2], 1.0).ok);
            assert!(e.rotate_picture(f, 0, 330.0, 2.0).ok)
        }),
    ];
    for (name, pl, edit) in cases {
        let mut ed = letter_for_dump();
        let f = long_para(&ed, 40);
        assert!(ed.insert_picture_as((f, 0), png.clone(), pl, 0.0).ok);
        edit(&mut ed, f);
        let saved = ed.save().unwrap();
        std::fs::write(format!("{dir}/{name}.odt"), &saved.bytes).unwrap();
        for (pg, im) in all_images(&ed) {
            println!(
                "{name}: page {} box x {:.2} y {:.2} w {:.2} h {:.2} own {:.2}x{:.2} rot {:.1} crop {:?}",
                pg + 1,
                im.x,
                im.y,
                im.w,
                im.h,
                im.look.pw,
                im.look.ph,
                im.look.rot,
                ed.picture_crop(f, 0)
            );
        }
        let t: Vec<char> = ed.input().paras()[f].text.chars().collect();
        for l in ed.pages().pages[0].lines.iter().filter(|l| l.para == f) {
            let txt: String = t[l.range.clone()].iter().collect();
            println!(
                "{name}: line base {:.2} x {:.2}..{:.2} {}",
                l.baseline,
                l.carets[0],
                l.carets.last().unwrap(),
                txt.chars().take(14).collect::<String>()
            );
        }
    }
}

fn letter_for_dump() -> Editor {
    open(&letter())
}

#[test]
fn the_libreoffice_corpus_file_with_a_crop_and_a_turn_is_drawn_and_kept() {
    let path = corpus_dir().join("picture-cropped-rotated.odt");
    let bytes = std::fs::read(path).unwrap();
    let mut ed = open(&bytes);
    let im = placed(&ed);
    assert!((im.look.rot - 330.0).abs() < 0.01, "{}", im.look.rot);
    // 5 by 2.5 cm frame, trimmed 1 cm left and 0.3 right of a 5.29 cm picture.
    let c = ed
        .picture_crop(0, 0)
        .or_else(|| ed.picture_crop(first_para_with_picture(&ed), 0));
    let c = c.expect("a crop");
    assert!(
        (c[3] - 1.0 / 5.29).abs() < 0.01 && (c[1] - 0.3 / 5.29).abs() < 0.01,
        "{c:?}"
    );
    // Untouched, the file is saved as it was.
    assert_eq!(
        ed.save().unwrap().content_xml,
        String::from_utf8(super::pictures::entry(&bytes, "content.xml").unwrap()).unwrap()
    );
}

fn first_para_with_picture(ed: &Editor) -> usize {
    ed.input()
        .paras()
        .iter()
        .position(|p| !p.images.is_empty())
        .unwrap()
}
