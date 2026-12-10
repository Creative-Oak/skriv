// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Pictures: inserting, sizing, alternative text, removing, saving.

use std::io::Read;

use super::*;
use crate::pictures::{part_name, sniff};

/// 192 by 96 pixels, no stored resolution: 144 by 72 points.
pub(super) const PNG: &[u8] = include_bytes!("picture.png");
/// 288 by 144 pixels at 144 dpi: also 144 by 72 points.
const PNG_144: &[u8] = include_bytes!("picture-144dpi.png");
/// 1200 by 400 pixels: wider than any text column.
const PNG_WIDE: &[u8] = include_bytes!("wide.png");

fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            (f.name().unwrap().into_owned(), b)
        })
        .collect()
}

pub(super) fn entry(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    entries(bytes)
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, b)| b)
}

/// The pictures of paragraph `flat` as layout sees them.
fn pics(ed: &Editor, flat: usize) -> Vec<skriv_layout::input::Img> {
    ed.input().paras()[flat].images.clone()
}

fn placed(ed: &Editor) -> Vec<skriv_layout::PlacedImage> {
    ed.pages()
        .pages
        .iter()
        .flat_map(|p| p.images.iter().cloned())
        .collect()
}

#[test]
fn sniffing_reads_the_kind_and_size_of_each_format() {
    let p = sniff(PNG).unwrap();
    assert_eq!((p.mime, p.w, p.h, p.dpi), ("image/png", 192.0, 96.0, None));
    assert_eq!(p.points(), (144.0, 72.0));
    let p = sniff(PNG_144).unwrap();
    assert_eq!(p.points(), (144.0, 72.0), "stored resolution is used");
    // JPEG: SOI, JFIF (units dpi, 300), a start of frame 40 by 30.
    let mut jpg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16];
    jpg.extend_from_slice(b"JFIF\0\x01\x02\x01");
    jpg.extend_from_slice(&[1, 0x2c, 1, 0x2c, 0, 0]);
    jpg.extend_from_slice(&[0xff, 0xc0, 0, 11, 8, 0, 30, 0, 40, 1, 1, 0x11, 0]);
    let s = sniff(&jpg).unwrap();
    assert_eq!(
        (s.mime, s.ext, s.w, s.h, s.dpi),
        ("image/jpeg", "jpg", 40.0, 30.0, Some(300.0))
    );
    // GIF.
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&[20, 0, 10, 0]);
    let s = sniff(&gif).unwrap();
    assert_eq!((s.mime, s.w, s.h), ("image/gif", 20.0, 10.0));
    // WebP, extended: canvas 100 by 50 (stored minus one).
    let mut webp = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
    webp.extend_from_slice(&[10, 0, 0, 0, 0, 0, 0, 0, 99, 0, 0, 49, 0, 0]);
    let s = sniff(&webp).unwrap();
    assert_eq!((s.mime, s.w, s.h), ("image/webp", 100.0, 50.0));
    // SVG: by its width and height, else by its view box.
    let s = sniff(b"<?xml version=\"1.0\"?>\n<!-- c -->\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2in\" height=\"1in\"></svg>").unwrap();
    assert_eq!((s.mime, s.w, s.h), ("image/svg+xml", 192.0, 96.0));
    let s = sniff(b"<svg viewBox='0 0 400 100' xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    assert_eq!((s.w, s.h), (400.0, 100.0));
    // Not pictures.
    assert!(sniff(b"hello world").is_none());
    assert!(sniff(b"%PDF-1.7").is_none());
    assert!(sniff(b"<html><svg/></html>").is_none());
    assert!(sniff(&[]).is_none());
}

#[test]
fn a_new_picture_is_a_float_ht_by_default() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(ed.insert_picture((flat, 3), PNG.to_vec(), 0.0).ok);
    let im = &pics(&ed, flat)[0];
    assert_eq!(im.float, Some(skriv_layout::input::Float::Ht));
    assert!(im.chip, "its anchor is a character, shown as a chip");
    assert_eq!(ed.picture_placement(flat, 0), Some(crate::Placement::Ht));
    // In a table cell there is no room for a float: it goes in the line.
}

#[test]
fn inserting_a_picture_lays_it_out_in_the_line() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let line_h = |ed: &Editor| {
        let c = skriv_layout::locate(ed.pages(), flat, 0).unwrap();
        ed.pages().pages[c.page].lines[c.line].height
    };
    let before = line_h(&ed);
    let out = ed.insert_picture_as((flat, 0), PNG.to_vec(), crate::Placement::Inline, 0.0);
    assert!(out.ok, "{:?}", out.error);
    // One object in the text; the caret is after it.
    assert_eq!(out.caret, (flat, 1));
    let im = &pics(&ed, flat)[0];
    assert_eq!((im.w, im.h, im.at, im.ord), (144.0, 72.0, 0, 0));
    assert_eq!(im.anchor, skriv_layout::input::ImgAnchor::AsChar);
    assert!(im.href.starts_with("Pictures/") && im.href.ends_with(".png"));
    // Placed on a page, its height raising its line.
    let p = placed(&ed);
    let mine = p.iter().find(|i| i.para == flat).unwrap();
    assert_eq!((mine.w, mine.h), (144.0, 72.0));
    assert!(line_h(&ed) >= 72.0 && line_h(&ed) > before);
    // The view can get at its bytes.
    let (bytes, mime) = ed.image(&im.href).unwrap();
    assert_eq!((bytes.as_slice(), mime.as_str()), (PNG, "image/png"));
    #[cfg(debug_assertions)]
    ed.check_derived().unwrap();
}

#[test]
fn a_stored_resolution_sets_the_size_and_a_wide_picture_fits_the_text() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(ed.insert_picture((flat, 0), PNG_144.to_vec(), 0.0).ok);
    let im = &pics(&ed, flat)[0];
    assert_eq!((im.w, im.h), (144.0, 72.0));
    assert!(ed.insert_picture((flat, 1), PNG_WIDE.to_vec(), 1.0).ok);
    let wide = pics(&ed, flat).into_iter().find(|i| i.at == 1).unwrap();
    let spec = &ed
        .input()
        .formats
        .first()
        .map_or(&ed.input().page, |f| &f.spec)
        .clone();
    let room = spec.body_width()
        - ed.input().paras()[flat].style.indent_left.max(0.0)
        - ed.input().paras()[flat].style.indent_right.max(0.0);
    assert!((wide.w - room).abs() < 0.01, "{} against {room}", wide.w);
    assert!((wide.w / wide.h - 3.0).abs() < 0.01, "aspect kept");
}

#[test]
fn a_picture_survives_saving_with_its_bytes_and_manifest_entry() {
    let bytes = letter();
    let mut ed = open(&bytes);
    let flat = long_para(&ed, 40);
    assert!(
        ed.insert_picture_as((flat, 5), PNG.to_vec(), crate::Placement::Inline, 0.0)
            .ok
    );
    let href = pics(&ed, flat)[0].href.clone();
    assert_eq!(href, part_name(PNG, "png"));
    let saved = ed.save().unwrap();
    assert!(saved.rebased);
    // The part, with the bytes put in, and its manifest entry.
    assert_eq!(entry(&saved.bytes, &href).as_deref(), Some(PNG));
    let manifest =
        String::from_utf8(entry(&saved.bytes, "META-INF/manifest.xml").unwrap()).unwrap();
    assert_eq!(
        manifest
            .matches(&format!(
                "<manifest:file-entry manifest:full-path=\"{href}\" manifest:media-type=\"image/png\"/>"
            ))
            .count(),
        1,
        "{manifest}"
    );
    assert!(manifest.trim_end().ends_with("</manifest:manifest>"));
    // The frame, as LibreOffice writes one in a line.
    assert!(saved.content_xml.contains("text:anchor-type=\"as-char\""));
    assert!(
        saved.content_xml.contains("svg:width=\"5.080cm\""),
        "{}",
        saved.content_xml
    );
    assert!(
        saved
            .content_xml
            .contains(&format!("xlink:href=\"{href}\""))
    );
    // Everything else in the file is byte for byte as it was; the picture
    // is there after reopening, at the same size.
    let mut back = save_and_reopen(&mut ed);
    let im = &pics(&back, flat)[0];
    assert_eq!(
        (im.href.as_str(), im.w, im.h, im.at),
        (href.as_str(), 144.0, 72.0, 5)
    );
    assert!(back.image(&href).is_some());
    // And the file it was saved from the original package otherwise.
    let orig = entries(&bytes);
    let now = entries(&saved.bytes);
    for (n, b) in &orig {
        if n != "content.xml" && n != "META-INF/manifest.xml" {
            assert_eq!(
                now.iter().find(|(m, _)| m == n).map(|(_, x)| x),
                Some(b),
                "{n}"
            );
        }
    }
    // A second save changes nothing.
    let again = back.save().unwrap();
    assert_eq!(again.content_xml, saved.content_xml);
    assert_eq!(entry(&again.bytes, &href).as_deref(), Some(PNG));
}

#[test]
fn the_same_picture_twice_is_stored_once() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(ed.insert_picture((flat, 0), PNG.to_vec(), 0.0).ok);
    let other = (flat + 1..ed.input().paras().len())
        .find(|f| ed.input().paras()[*f].text.chars().count() > 10 && ed.place(*f).is_none())
        .unwrap();
    assert!(ed.insert_picture((other, 2), PNG.to_vec(), 1.0).ok);
    assert!(ed.insert_picture((other, 4), PNG_144.to_vec(), 2.0).ok);
    let a = pics(&ed, flat)[0].href.clone();
    assert_eq!(pics(&ed, other)[0].href, a);
    let saved = ed.save().unwrap();
    let names: Vec<_> = entries(&saved.bytes)
        .into_iter()
        .filter(|(n, _)| n.starts_with("Pictures/"))
        .collect();
    let of = |name: &str| names.iter().filter(|(n, _)| n == name).count();
    assert_eq!(
        of(&a),
        1,
        "{:?}",
        names.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
    assert_eq!(names.len(), 2, "two different pictures, two parts");
    let manifest =
        String::from_utf8(entry(&saved.bytes, "META-INF/manifest.xml").unwrap()).unwrap();
    assert_eq!(manifest.matches(&format!("full-path=\"{a}\"")).count(), 1);
    // Putting it in once more after the save adds no part.
    let mut back = open(&saved.bytes);
    assert!(back.insert_picture((flat, 0), PNG.to_vec(), 0.0).ok);
    let again = back.save().unwrap();
    assert_eq!(
        entries(&again.bytes)
            .iter()
            .filter(|(n, _)| n.starts_with("Pictures/"))
            .count(),
        2
    );
}

#[test]
fn undo_takes_the_picture_out_and_a_save_drops_its_bytes() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let texts0 = texts(&ed);
    assert!(ed.insert_picture((flat, 3), PNG.to_vec(), 0.0).ok);
    let href = pics(&ed, flat)[0].href.clone();
    assert!(ed.undo().ok, "one undo step");
    assert!(pics(&ed, flat).is_empty());
    assert_eq!(texts(&ed), texts0);
    assert!(placed(&ed).iter().all(|i| i.para != flat));
    // Not used: not written, not in the manifest.
    let saved = ed.save().unwrap();
    assert!(entry(&saved.bytes, &href).is_none());
    let manifest =
        String::from_utf8(entry(&saved.bytes, "META-INF/manifest.xml").unwrap()).unwrap();
    assert!(!manifest.contains("Pictures/"), "{manifest}");
    assert!(!saved.content_xml.contains("draw:frame"));
    // Redo brings it back, and the save writes it again.
    assert!(ed.redo().ok);
    assert_eq!(pics(&ed, flat)[0].href, href);
    let saved = ed.save().unwrap();
    assert_eq!(entry(&saved.bytes, &href).as_deref(), Some(PNG));
}

#[test]
fn a_saved_picture_that_is_then_undone_is_left_out_of_the_next_save() {
    let bytes = letter();
    let mut ed = open(&bytes);
    let flat = long_para(&ed, 40);
    assert!(ed.insert_picture((flat, 3), PNG.to_vec(), 0.0).ok);
    let href = pics(&ed, flat)[0].href.clone();
    let first = ed.save().unwrap();
    assert!(first.rebased);
    assert!(entry(&first.bytes, &href).is_some());
    // Undone after the save: the next file has neither the part nor its entry.
    assert!(ed.undo().ok);
    let second = ed.save().unwrap();
    assert!(entry(&second.bytes, &href).is_none());
    let manifest =
        String::from_utf8(entry(&second.bytes, "META-INF/manifest.xml").unwrap()).unwrap();
    assert!(!manifest.contains("Pictures/"), "{manifest}");
    assert!(
        manifest.contains("full-path=\"content.xml\"")
            && manifest.trim_end().ends_with("</manifest:manifest>")
    );
    // And it is the original manifest again, byte for byte.
    let orig = String::from_utf8(entry(&bytes, "META-INF/manifest.xml").unwrap()).unwrap();
    assert_eq!(manifest, orig);
    assert!(open(&second.bytes).input().paras()[flat].images.is_empty());
    // Redo: written again.
    assert!(ed.redo().ok);
    let third = ed.save().unwrap();
    assert_eq!(entry(&third.bytes, &href).as_deref(), Some(PNG));
    assert_eq!(pics(&open(&third.bytes), flat).len(), 1);
}

#[test]
fn resizing_changes_only_that_frames_size() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(ed.insert_picture((flat, 3), PNG.to_vec(), 0.0).ok);
    let first = ed.save().unwrap().content_xml;
    let out = ed.resize_picture(flat, 0, 72.0, 36.0, 10.0);
    assert!(out.ok, "{:?}", out.error);
    let im = &pics(&ed, flat)[0];
    assert_eq!((im.w, im.h), (72.0, 36.0));
    let second = ed.save().unwrap().content_xml;
    // The two files differ in the two size attributes and nothing else.
    let w1 = "svg:width=\"5.080cm\" svg:height=\"2.540cm\"";
    let w2 = "svg:width=\"2.540cm\" svg:height=\"1.270cm\"";
    assert!(first.contains(w1) && second.contains(w2));
    assert_eq!(first.replace(w1, w2), second);
    // Same size again: refused, no undo step.
    assert!(!ed.resize_picture(flat, 0, 72.0, 36.0, 20.0).ok);
    // One undo step puts the size back.
    assert!(ed.undo().ok);
    assert_eq!((pics(&ed, flat)[0].w, pics(&ed, flat)[0].h), (144.0, 72.0));
    assert!(ed.redo().ok);
    assert_eq!(pics(&ed, flat)[0].w, 72.0);
    // Not a picture.
    assert!(!ed.resize_picture(flat, 3, 10.0, 10.0, 30.0).ok);
}

#[test]
fn alternative_text_is_the_frames_desc() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(ed.insert_picture((flat, 3), PNG.to_vec(), 0.0).ok);
    assert_eq!(pics(&ed, flat)[0].alt, "");
    let out = ed.set_picture_alt(flat, 0, "  Kort over\nAarhus <&> ", 5.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(pics(&ed, flat)[0].alt, "Kort over Aarhus <&>");
    assert_eq!(
        placed(&ed).iter().find(|i| i.para == flat).unwrap().alt,
        "Kort over Aarhus <&>"
    );
    let saved = ed.save().unwrap();
    assert!(
        saved
            .content_xml
            .contains("<svg:desc>Kort over Aarhus &lt;&amp;&gt;</svg:desc>"),
        "{}",
        saved.content_xml
    );
    let back = save_and_reopen(&mut ed);
    assert_eq!(pics(&back, flat)[0].alt, "Kort over Aarhus <&>");
    // Nothing changed: refused. Empty removes it. Undo brings it back.
    assert!(!ed.set_picture_alt(flat, 0, "Kort over Aarhus <&>", 6.0).ok);
    assert!(ed.set_picture_alt(flat, 0, "", 7.0).ok);
    assert_eq!(pics(&ed, flat)[0].alt, "");
    assert!(!ed.save().unwrap().content_xml.contains("svg:desc"));
    assert!(ed.undo().ok);
    assert_eq!(pics(&ed, flat)[0].alt, "Kort over Aarhus <&>");
}

#[test]
fn removing_a_picture_is_one_undo_step() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let texts0 = texts(&ed);
    assert!(ed.insert_picture((flat, 3), PNG.to_vec(), 0.0).ok);
    let out = ed.remove_picture(flat, 0, 5.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(out.caret, (flat, 3));
    assert!(pics(&ed, flat).is_empty());
    assert_eq!(texts(&ed), texts0);
    assert!(ed.undo().ok);
    assert_eq!(pics(&ed, flat).len(), 1);
    assert!(!ed.remove_picture(flat, 1, 6.0).ok);
}

#[test]
fn files_that_are_not_pictures_or_are_too_big_are_refused() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let out = ed.insert_picture((flat, 0), b"just some text".to_vec(), 0.0);
    assert_eq!(
        (out.ok, out.error.as_deref()),
        (false, Some(crate::UNSUPPORTED))
    );
    let mut big = PNG.to_vec();
    big.resize(crate::MAX_PICTURE_BYTES + 1, 0);
    let out = ed.insert_picture((flat, 0), big, 0.0);
    assert_eq!(
        (out.ok, out.error.as_deref()),
        (false, Some(crate::TOO_LARGE))
    );
    assert!(!ed.can_undo(), "nothing was recorded");
    assert!(pics(&ed, flat).is_empty());
}

#[test]
fn a_snapshot_brings_the_picture_back_with_its_bytes() {
    let bytes = letter();
    let mut ed = open(&bytes);
    let flat = long_para(&ed, 40);
    assert!(ed.insert_picture((flat, 3), PNG.to_vec(), 0.0).ok);
    assert!(ed.set_picture_alt(flat, 0, "Et billede", 5.0).ok);
    let snap = ed.snapshot();
    // The browser holds the file it opened and the snapshot.
    let mut back = reopen_with(&bytes, &snap);
    let im = &pics(&back, flat)[0];
    assert_eq!((im.alt.as_str(), im.w), ("Et billede", 144.0));
    assert_eq!(back.image(&im.href).unwrap().0, PNG);
    let saved = back.save().unwrap();
    assert_eq!(entry(&saved.bytes, &im.href.clone()).as_deref(), Some(PNG));
    #[cfg(debug_assertions)]
    back.check_derived().unwrap();
    // A snapshot after a save belongs to the saved file, which holds the picture.
    let snap = back.snapshot();
    let mut third = reopen_with(&saved.bytes, &snap);
    assert_eq!(pics(&third, flat).len(), 1);
    assert!(third.save().is_ok());
    // An older snapshot (no pictures section) still opens.
    let plain = open(&bytes).snapshot();
    assert!(Editor::open_with(bytes.clone(), &plain, skriv_layout::fonts::test_fonts()).is_ok());
}

#[test]
fn a_picture_in_a_table_cell_fits_the_cell() {
    let mut ed = sample("tables-widths-merged.odt");
    let cell = cell_flat(&ed, 0, 0);
    let out = ed.insert_picture((cell, 0), PNG_WIDE.to_vec(), 0.0);
    assert!(out.ok, "{:?}", out.error);
    let im = &pics(&ed, cell)[0];
    let Some(skriv_layout::input::Block::Table(t)) = ed
        .input()
        .blocks
        .iter()
        .find(|b| matches!(b, skriv_layout::input::Block::Table(_)))
    else {
        panic!("a table")
    };
    assert!(
        im.w <= t.cols[0] + 0.01,
        "{} in a cell {} wide",
        im.w,
        t.cols[0]
    );
    assert!(ed.undo().ok);
}

#[test]
fn existing_pictures_can_be_resized_and_removed() {
    let mut ed = sample("wrapped-images-text-beside.odt");
    let flat = ed
        .input()
        .paras()
        .iter()
        .position(|p| !p.images.is_empty())
        .expect("a paragraph with a picture");
    let im = pics(&ed, flat)[0].clone();
    let out = ed.resize_picture(flat, im.ord, im.w / 2.0, im.h / 2.0, 0.0);
    assert!(out.ok, "{:?}", out.error);
    let now = &pics(&ed, flat)[0];
    assert!((now.w - im.w / 2.0).abs() < 0.05 && (now.h - im.h / 2.0).abs() < 0.05);
    assert_eq!(now.href, im.href);
    let back = save_and_reopen(&mut ed);
    assert_eq!(pics(&back, flat)[0].href, im.href);
    assert!(ed.remove_picture(flat, im.ord, 1.0).ok);
    assert_eq!(pics(&ed, flat).len(), pics(&back, flat).len() - 1);
    assert!(ed.undo().ok);
    assert!(ed.undo().ok);
    assert_eq!(pics(&ed, flat)[0].w, im.w);
}

#[test]
fn a_picture_is_one_character_for_the_caret_and_deleting_it() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let len = ed.para_len(flat);
    assert!(ed.insert_picture((flat, 3), PNG.to_vec(), 0.0).ok);
    assert_eq!(ed.para_len(flat), len + 1);
    // Backspace after it, as the app does it: delete the character before.
    let out = ed.delete((flat, 3), (flat, 4), 5.0);
    assert!(out.ok, "{:?}", out.error);
    assert!(pics(&ed, flat).is_empty());
    assert_eq!(ed.para_len(flat), len);
    assert!(ed.undo().ok);
    assert_eq!(pics(&ed, flat).len(), 1);
}

/// A bare package: a paragraph, a manifest, nothing else.
fn minimal_odt(manifest_lines: bool) -> Vec<u8> {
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
    z.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3"><office:body><office:text><text:p>Hej verden</text:p></office:text></office:body></office:document-content>"#,
    )
    .unwrap();
    z.start_file("META-INF/manifest.xml", plain).unwrap();
    let nl = if manifest_lines { "\n" } else { "" };
    z.write_all(
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>{nl}<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3">{nl} <manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.text"/>{nl} <manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>{nl}</manifest:manifest>"#
        )
        .as_bytes(),
    )
    .unwrap();
    z.finish().unwrap().into_inner()
}

#[test]
fn a_picture_in_a_bare_file_declares_what_it_needs() {
    for lines in [true, false] {
        let mut ed = open(&minimal_odt(lines));
        assert!(ed.insert_picture((0, 4), PNG.to_vec(), 0.0).ok);
        let saved = ed.save().unwrap();
        let root = &saved.content_xml[..saved.content_xml.find("<office:body>").unwrap()];
        for ns in ["xmlns:draw=", "xmlns:svg=", "xmlns:xlink="] {
            assert_eq!(root.matches(ns).count(), 1, "{ns} in {root}");
        }
        let manifest =
            String::from_utf8(entry(&saved.bytes, "META-INF/manifest.xml").unwrap()).unwrap();
        assert!(
            manifest.contains("Pictures/") && manifest.ends_with("</manifest:manifest>"),
            "{manifest}"
        );
        let back = open(&saved.bytes);
        assert_eq!(pics(&back, 0).len(), 1);
        assert_eq!(pics(&back, 0)[0].w, 144.0);
    }
}

#[test]
fn dangerous_svg_is_rejected_on_ingest() {
    let safe = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="#123456"/><text direction="ltr">one = 1, version=1</text></svg>"##;
    assert_eq!(
        crate::pictures::sniff(safe).map(|s| s.mime),
        Some("image/svg+xml")
    );

    let dangerous: &[&[u8]] = &[
        br#"<svg width="100" height="50"><script>alert(1)</script></svg>"#,
        br#"<svg width="100" height="50"><SCRIPT>alert(1)</SCRIPT></svg>"#,
        br#"<svg width="100" height="50"><svg:script>alert(1)</svg:script></svg>"#,
        br#"<svg width="100" height="50"><foreignObject><body>hi</body></foreignObject></svg>"#,
        br#"<svg width="100" height="50" onload="alert(1)"><rect width="10" height="10"/></svg>"#,
        br#"<svg width="100" height="50"><rect onclick = "alert(1)" width="10" height="10"/></svg>"#,
        br#"<svg width="100" height="50"><a href="javascript:alert(1)"><rect width="10" height="10"/></a></svg>"#,
        br#"<svg width="100" height="50"><a href="&#x6a;avascript:alert(1)"><rect width="10" height="10"/></a></svg>"#,
        br#"<svg width="100" height="50"><a href="&#0000000106;avascript:alert(1)"><rect width="10" height="10"/></a></svg>"#,
        br#"<svg width="100" height="50"><a href="java&#x09;script:alert(1)"><rect width="10" height="10"/></a></svg>"#,
    ];
    for svg in dangerous {
        assert!(
            crate::pictures::sniff(svg).is_none(),
            "should reject {}",
            String::from_utf8_lossy(svg)
        );
    }
    let mut ed = open(&minimal_odt(true));
    let out = ed.insert_picture((0, 0), dangerous[0].to_vec(), 0.0);
    assert!(!out.ok);
    assert_eq!(out.error.as_deref(), Some(crate::pictures::UNSUPPORTED));
}
