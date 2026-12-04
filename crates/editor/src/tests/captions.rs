// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Caption-ready: a picture with a caption as LibreOffice's "Insert Caption"
//! writes it (an outer `draw:frame` with a `draw:text-box` holding the picture
//! frame and a caption paragraph with `text:sequence`). The files are
//! LibreOffice's own output (`fidelity/corpus/generated/picture-with-caption*.odt`).
//! The picture is drawn where the outer frame is placed and the caption's text
//! under it (`boxes.rs`); the frame is saved back as it was.

use super::*;

const FILES: [&str; 2] = [
    "picture-with-caption.odt",
    "picture-with-caption-in-line.odt",
];

/// The outer frame as the file has it (`<draw:frame ...>` through its end).
fn outer_frame(xml: &str) -> &str {
    let a = xml.find("<draw:frame").expect("a frame");
    let b = xml.rfind("</draw:frame>").expect("the end of the frame") + "</draw:frame>".len();
    &xml[a..b]
}

#[test]
fn the_picture_of_a_captioned_frame_is_drawn_at_its_size() {
    for name in FILES {
        let ed = sample(name);
        let shown: Vec<_> = ed
            .input()
            .paras()
            .iter()
            .flat_map(|p| p.images.iter())
            .filter(|i| !i.href.is_empty())
            .collect();
        assert_eq!(shown.len(), 1, "{name}: the picture is in the layout input");
        let im = shown[0];
        assert!((im.w - 6.001 / 2.54 * 72.0).abs() < 0.5, "{name}: {}", im.w);
        assert!((im.h - 3.0 / 2.54 * 72.0).abs() < 0.5, "{name}: {}", im.h);
        assert!(
            im.ord >= skriv_layout::from_model::CAPTION_ORD,
            "{name}: no edit can name it"
        );
        let placed: Vec<_> = ed
            .pages()
            .pages
            .iter()
            .flat_map(|p| p.images.iter())
            .filter(|i| i.w > 0.0 && !i.href.is_empty())
            .collect();
        assert_eq!(placed.len(), 1, "{name}: and it is on a page");
        assert_eq!(ed.map_mismatches(), 0, "{name}");
    }
}

#[test]
fn a_captioned_frame_is_saved_as_it_was_and_stays_so_after_edits_elsewhere() {
    for name in FILES {
        let bytes = std::fs::read(corpus_dir().join(name)).unwrap();
        let mut ed = open(&bytes);
        let before = ed.source(PartKind::Content).unwrap().to_owned();
        let frame = outer_frame(&before).to_owned();
        for must in [
            "<draw:text-box",
            "text:sequence",
            "Matriklen med tilbygningen",
            "<draw:image",
        ] {
            assert!(frame.contains(must), "{name}: {must}");
        }
        // Saved untouched.
        let saved = ed.save().unwrap();
        assert_eq!(outer_frame(&saved.content_xml), frame, "{name}: identity");
        // An edit in the paragraph before it, then again through a reopen.
        assert!(ed.insert((0, 0), "Ny ", 0.0).ok);
        let mut back = save_and_reopen(&mut ed);
        let again = back.save().unwrap();
        assert_eq!(
            outer_frame(&again.content_xml),
            frame,
            "{name}: after an edit"
        );
        assert!(texts(&back)[0].starts_with("Ny "), "{name}");
        // The picture is still drawn in the reopened file.
        assert_eq!(
            back.input()
                .paras()
                .iter()
                .map(|p| p.images.iter().filter(|i| !i.href.is_empty()).count())
                .sum::<usize>(),
            1,
            "{name}"
        );
    }
}

#[test]
fn a_captioned_picture_cannot_be_resized_moved_or_deleted_as_a_picture() {
    let mut ed = sample(FILES[0]);
    let f = ed
        .input()
        .paras()
        .iter()
        .position(|p| !p.images.is_empty())
        .unwrap();
    let ord = ed.input().paras()[f].images[0].ord;
    assert!(!ed.resize_picture(f, ord, 50.0, 50.0, 0.0).ok);
    assert!(!ed.remove_picture(f, ord, 1.0).ok);
    assert!(!ed.nudge_picture(f, ord, 5.0, 5.0, 2.0).ok);
    assert_eq!(ed.map_mismatches(), 0);
}
