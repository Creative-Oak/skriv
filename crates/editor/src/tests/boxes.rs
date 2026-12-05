// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Text boxes and shapes from existing files (`text-box-and-shapes.odt`, made by
//! LibreOffice): the box's text is laid out inside it, the shapes are drawn
//! with their fill and outline, and the file is saved back as it was.

use super::floats_support::all_images;
use super::*;
use skriv_layout::input::ShapeKind;

const FILE: &str = "text-box-and-shapes.odt";

fn boxes(ed: &Editor) -> Vec<skriv_layout::PlacedImage> {
    all_images(ed)
        .into_iter()
        .map(|(_, i)| i)
        .filter(|i| i.look.boxed.is_some())
        .collect()
}

#[test]
fn the_text_box_is_laid_out_inside_its_width() {
    let ed = sample(FILE);
    let all = boxes(&ed);
    let tb = all
        .iter()
        .find(|i| i.look.inner.is_some())
        .expect("a box with text");
    assert!((tb.w - 1.9685 * 72.0).abs() < 0.5, "{}", tb.w);
    let inner = tb.look.inner.as_ref().unwrap();
    let text: Vec<_> = inner.texts.iter().collect();
    assert!(text[0].starts_with("Inside the box"), "{text:?}");
    // It wraps (several lines for the first paragraph) and stays inside.
    assert!(inner.lines.len() >= 4, "{}", inner.lines.len());
    let b = tb.look.boxed.as_ref().unwrap();
    for l in &inner.lines {
        for r in &l.runs {
            assert!(
                r.x + r.width <= tb.w - b.pad[1] + 0.5,
                "{} {}",
                r.x + r.width,
                tb.w
            );
        }
    }
    assert!(b.fill.as_deref() == Some("#ffffcc"), "{:?}", b.fill);
}

#[test]
fn the_shapes_have_their_kind_fill_and_outline() {
    let ed = sample(FILE);
    let kinds: Vec<_> = boxes(&ed)
        .iter()
        .map(|i| i.look.boxed.as_ref().unwrap().kind)
        .collect();
    for k in [ShapeKind::Ellipse, ShapeKind::Line(false)] {
        assert!(kinds.contains(&k), "{kinds:?}");
    }
    assert_eq!(
        kinds.iter().filter(|k| **k == ShapeKind::Rect).count(),
        3,
        "{kinds:?}"
    );
    let all = boxes(&ed);
    let rect = all
        .iter()
        .find(|i| {
            let b = i.look.boxed.as_ref().unwrap();
            b.kind == ShapeKind::Rect && b.stroke.is_some()
        })
        .unwrap();
    let b = rect.look.boxed.as_ref().unwrap();
    assert_eq!(b.fill.as_deref(), Some("#99ccff"));
    assert_eq!(b.stroke.as_deref(), Some("#003366"));
    assert!((b.stroke_w - 0.028 * 72.0).abs() < 0.2, "{}", b.stroke_w);
    assert!((rect.w - 1.1807 * 72.0).abs() < 0.5);
}

#[test]
fn nothing_is_changed_by_showing_them() {
    let mut ed = sample(FILE);
    let before = ed.source(PartKind::Content).unwrap().to_owned();
    let out = save_and_reopen(&mut ed);
    assert_eq!(out.source(PartKind::Content).unwrap(), before);
    assert_eq!(boxes(&out).len(), boxes(&ed).len());
}

#[test]
fn the_caption_of_a_caption_frame_is_drawn_with_its_number() {
    // The paragraph-anchored file: the picture, and under it the caption's text
    // (one frame: the picture and its caption go together).
    let ed = sample("picture-with-caption.odt");
    let all = boxes(&ed);
    let cap = all
        .iter()
        .find(|i| i.look.inner.is_some())
        .expect("the caption box");
    let t = &cap.look.inner.as_ref().unwrap().texts[0];
    assert!(t.starts_with("Figur 1"), "{t:?}");
    let pic = cap.look.boxed.as_ref().unwrap().pic.expect("its picture");
    let first = &cap.look.inner.as_ref().unwrap().lines[0];
    assert!(first.y >= pic.h - 0.5, "{} {}", first.y, pic.h);
    assert!(cap.h > pic.h);
}
