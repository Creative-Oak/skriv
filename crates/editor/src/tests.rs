// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::path::PathBuf;

use skriv_layout::Engine;
use skriv_model::PartKind;

use super::*;

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fidelity/corpus/generated")
}

fn corpus() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<_> = std::fs::read_dir(corpus_dir())
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "odt"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(&p).unwrap(),
            )
        })
        .collect();
    v.sort();
    v
}

fn open(bytes: &[u8]) -> Editor {
    Editor::open(bytes.to_vec(), skriv_layout::fonts::test_fonts()).unwrap()
}

fn letter() -> Vec<u8> {
    std::fs::read(corpus_dir().join("danish-municipal-letter.odt")).unwrap()
}

fn texts(ed: &Editor) -> Vec<String> {
    ed.input().paras().iter().map(|p| p.text.clone()).collect()
}

/// The first body paragraph (not in a table) with at least `n` characters.
fn long_para(ed: &Editor, n: usize) -> usize {
    ed.input()
        .paras()
        .iter()
        .enumerate()
        .position(|(f, p)| p.text.chars().count() >= n && ed.place(f).is_none())
        .expect("a long paragraph")
}

/// What layout sees of a paragraph, minus style names.
fn layout_view(ed: &Editor) -> Vec<String> {
    ed.input()
        .paras()
        .iter()
        .map(|p| format!("{:?}|{:?}|{:?}|{:?}", p.text, p.spans, p.style, p.notes))
        .collect()
}

#[test]
fn maps_agree_with_the_crdt_everywhere_in_the_corpus() {
    for (name, bytes) in corpus() {
        let ed = open(&bytes);
        for p in ed.input().paras() {
            let len = ed.crdt.para_len(&p.id);
            assert_eq!(Some(p.map.len()), len, "{name}: paragraph {:?}", p.text);
            let shown: usize = p.map.segs.iter().map(|s| s.text).sum();
            assert_eq!(shown, p.text.chars().count(), "{name}: {:?}", p.text);
        }
    }
}

#[test]
fn maps_put_inline_objects_on_one_side() {
    use skriv_layout::input::Seg;
    // "ab" [field showing "12"] "c" [bookmark] "d"
    let m = ParaMap {
        segs: vec![
            Seg {
                text: 2,
                atom: false,
            },
            Seg {
                text: 2,
                atom: true,
            },
            Seg {
                text: 1,
                atom: false,
            },
            Seg {
                text: 0,
                atom: true,
            },
            Seg {
                text: 1,
                atom: false,
            },
        ],
        ..Default::default()
    };
    assert_eq!(m.len(), 6);
    assert_eq!(m.to_pos(1, true, Snap::After), 1);
    assert_eq!(m.to_pos(2, true, Snap::After), 2, "before the field");
    assert_eq!(
        m.to_pos(3, true, Snap::After),
        3,
        "inside the field: after it"
    );
    assert_eq!(
        m.to_pos(3, true, Snap::Before),
        2,
        "inside the field: before it"
    );
    assert_eq!(m.to_pos(5, false, Snap::After), 4, "before the bookmark");
    assert_eq!(m.to_pos(5, true, Snap::After), 5, "after the bookmark");
    assert_eq!(m.to_pos(6, true, Snap::After), 6);
    for (pos, off) in [(0, 0), (2, 2), (3, 4), (4, 5), (5, 5), (6, 6)] {
        assert_eq!(m.to_offset(pos), off, "pos {pos}");
    }
}

#[test]
fn typing_rederives_the_paragraph_as_a_rebuild_would() {
    for (name, bytes) in corpus() {
        let mut ed = open(&bytes);
        let n = ed.input().paras().len();
        let mut now = 0.0;
        for flat in (0..n).step_by(3) {
            let len = ed.para_len(flat);
            for off in [0, len / 2, len] {
                now += 10.0;
                let out = ed.insert((flat, off), "æø", now);
                assert!(out.ok, "{name}: {:?}", out.error);
                assert_eq!(out.caret, (flat, off + 2), "{name}: caret");
            }
            now += 10.0;
            let out = ed.delete((flat, 0), (flat, 1), now);
            assert!(out.ok, "{name}: {:?}", out.error);
        }
        let incremental = layout_view(&ed);
        ed.rebuild();
        assert_eq!(incremental, layout_view(&ed), "{name}");
        // And the layout matches a fresh one.
        let a = skriv_layout::layout_hash(ed.pages());
        let mut fresh = Paginator::new(skriv_layout::fonts::test_fonts());
        fresh.breaker = Breaker::Greedy;
        let b = skriv_layout::layout_hash(fresh.layout(ed.input(), &EditHint::Full));
        assert_eq!(a, b, "{name}: layout");
    }
}

#[test]
fn enter_and_backspace_split_and_join() {
    let mut ed = open(&letter());
    let before = texts(&ed);
    let flat = long_para(&ed, 40);
    let text = before[flat].clone();
    let out = ed.split((flat, 10), 0.0);
    assert!(out.ok && out.structural);
    assert_eq!(out.caret, (flat + 1, 0));
    let after = texts(&ed);
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(after[flat], text.chars().take(10).collect::<String>());
    assert_eq!(after[flat + 1], text.chars().skip(10).collect::<String>());
    // Backspace at the start of the new paragraph.
    let out = ed.delete((flat, 10), (flat + 1, 0), 5000.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(texts(&ed), before);
    assert_eq!(out.caret, (flat, 10));
}

#[test]
fn deleting_across_paragraphs_joins_them() {
    let mut ed = open(&letter());
    let before = texts(&ed);
    let a = long_para(&ed, 40);
    let b = a + 2;
    let out = ed.delete((a, 5), (b, 3), 0.0);
    assert!(out.ok, "{:?}", out.error);
    let after = texts(&ed);
    assert_eq!(after.len(), before.len() - 2);
    let want: String = before[a]
        .chars()
        .take(5)
        .chain(before[b].chars().skip(3))
        .collect();
    assert_eq!(after[a], want);
}

#[test]
fn undo_and_redo_in_steps() {
    let mut ed = open(&letter());
    let original = texts(&ed);
    let flat = long_para(&ed, 40);
    // A burst of typing, Enter, more typing after a pause.
    for (i, c) in "Hej".chars().enumerate() {
        ed.insert((flat, 4 + i), &c.to_string(), 100.0 * i as f64);
    }
    let typed = texts(&ed);
    ed.split((flat, 7), 1000.0);
    let split = texts(&ed);
    ed.insert((flat + 1, 0), "X", 1100.0);
    ed.insert((flat + 1, 1), "Y", 5000.0);
    let edited = texts(&ed);

    let out = ed.undo();
    assert!(out.ok);
    assert_eq!(texts(&ed)[flat + 1].chars().take(2).collect::<String>(), {
        let mut s: String = "X".into();
        s.push(split[flat + 1].chars().next().unwrap());
        s
    });
    ed.undo();
    assert_eq!(texts(&ed), split, "the second burst is one step");
    ed.undo();
    assert_eq!(texts(&ed), typed, "Enter is one step");
    let out = ed.undo();
    assert_eq!(texts(&ed), original, "the first burst is one step");
    assert_eq!(out.caret, (flat, 4), "caret where the typing began");
    assert!(!ed.undo().ok, "nothing more to undo");

    for _ in 0..4 {
        assert!(ed.redo().ok);
    }
    assert_eq!(texts(&ed), edited);
}

/// Edit, save, and check the file: every element nobody touched is copied
/// byte for byte, the edits are in it, and it reads back.
#[test]
fn saving_keeps_everything_untouched() {
    for (name, bytes) in corpus() {
        let mut ed = open(&bytes);
        let originals: Vec<(PartKind, String)> =
            [PartKind::Content, PartKind::Styles, PartKind::Meta]
                .into_iter()
                .filter_map(|k| ed.source(k).map(|s| (k, s.to_owned())))
                .collect();
        let flat = ed
            .input()
            .paras()
            .iter()
            .position(|p| p.text.chars().count() > 3)
            .unwrap_or(0);
        ed.insert((flat, 1), "Ændret", 0.0);
        let s = ed.save().unwrap();
        let w = skriv_odf::Written {
            bytes: s.bytes.clone(),
            content_xml: s.content_xml.clone(),
            styles_xml: s.styles_xml.clone(),
            meta_xml: s.meta_xml.clone(),
            stats: Default::default(),
        };
        let r = skriv_fidelity::structural::compare_edited(&originals, &w, &s.touched);
        let (ok, total) = r
            .untouched
            .values()
            .fold((0, 0), |(o, t), v| (o + v.ok, t + v.total));
        assert!(
            ok == total && total > 0,
            "{name}: untouched {ok}/{total}: {:#?}",
            r.notes
        );
        let back = open(&s.bytes);
        assert!(
            texts(&back)[flat].contains("Ændret"),
            "{name}: the edit is in the file"
        );
        assert!(
            r.identical_parts.get("styles.xml").copied().unwrap_or(true),
            "{name}: styles.xml untouched"
        );
    }
}

/// Typing into a cell that holds a number makes it a text cell, or
/// LibreOffice would go on showing the number.
#[test]
fn typing_into_a_number_cell_makes_it_text() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fidelity/corpus/libreoffice/extras-uiwriter__tdf122756.odt");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("skipped: run fidelity/scripts/fetch-lo-corpus.sh");
        return;
    };
    let mut ed = open(&bytes);
    let flat = (0..ed.input().paras().len())
        .find(|f| ed.places.valued.contains_key(&ed.input().paras()[*f].id))
        .expect("a paragraph in a number cell");
    assert!(ed.insert((flat, 1), "QQQ", 0.0).ok);
    assert!(!ed.places.valued.contains_key(&ed.input().paras()[flat].id));
    let saved = ed.save().unwrap();
    let cell_start = saved.content_xml[..saved.content_xml.find("QQQ").unwrap()]
        .rfind("<table:table-cell")
        .unwrap();
    let tag = &saved.content_xml[cell_start..];
    let tag = &tag[..tag.find('>').unwrap()];
    assert!(!tag.contains("office:value"), "{tag}");
    // Undo brings the number back.
    ed.undo();
    let saved = ed.save().unwrap();
    assert!(
        saved.content_xml.contains("office:value-type=\"currency\"")
            || saved.content_xml.contains("office:value-type=\"float\"")
    );
}

fn sample(name: &str) -> Editor {
    open(&std::fs::read(corpus_dir().join(name)).unwrap())
}

/// Save, open the result again, and check every untouched element survived.
fn save_and_reopen(ed: &mut Editor) -> Editor {
    let originals: Vec<(PartKind, String)> = [PartKind::Content, PartKind::Styles, PartKind::Meta]
        .into_iter()
        .filter_map(|k| ed.source(k).map(|s| (k, s.to_owned())))
        .collect();
    let s = ed.save().unwrap();
    let w = skriv_odf::Written {
        bytes: s.bytes.clone(),
        content_xml: s.content_xml.clone(),
        styles_xml: s.styles_xml.clone(),
        meta_xml: s.meta_xml.clone(),
        stats: Default::default(),
    };
    let r = skriv_fidelity::structural::compare_edited(&originals, &w, &s.touched);
    let (ok, total) = r
        .untouched
        .values()
        .fold((0, 0), |(o, t), v| (o + v.ok, t + v.total));
    assert_eq!(ok, total, "untouched: {:#?}", r.notes);
    open(&s.bytes)
}

#[test]
fn bold_and_italic_on_and_off_survive_saving() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(!ed.has((flat, 0), (flat, 8), CharProp::Bold));
    let out = ed.format((flat, 0), (flat, 8), CharProp::Bold, true, 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert!(ed.has((flat, 0), (flat, 8), CharProp::Bold));
    assert!(
        !ed.has((flat, 0), (flat, 9), CharProp::Bold),
        "only the selection"
    );
    ed.format((flat, 4), (flat, 12), CharProp::Italic, true, 10.0);
    assert!(
        ed.para_style(flat)
            .direct
            .contains(&"font-weight".to_owned())
    );
    let back = save_and_reopen(&mut ed);
    assert!(back.has((flat, 0), (flat, 8), CharProp::Bold));
    assert!(back.has((flat, 4), (flat, 12), CharProp::Italic));
    assert!(!back.has((flat, 0), (flat, 12), CharProp::Italic));
    // Off again.
    ed.format((flat, 0), (flat, 8), CharProp::Bold, false, 20.0);
    assert!(!ed.has((flat, 0), (flat, 1), CharProp::Bold));
    // Undo puts it back.
    ed.undo();
    assert!(ed.has((flat, 0), (flat, 8), CharProp::Bold));
}

#[test]
fn unbolding_a_bold_heading_overrides_the_style() {
    let mut ed = open(&letter());
    let h = ed
        .input()
        .paras()
        .iter()
        .position(|p| p.style.heading.is_some())
        .unwrap();
    assert!(
        ed.has((h, 0), (h, 5), CharProp::Bold),
        "headings are bold by style"
    );
    ed.format((h, 0), (h, 5), CharProp::Bold, false, 0.0);
    assert!(!ed.has((h, 0), (h, 5), CharProp::Bold));
    let back = save_and_reopen(&mut ed);
    assert!(!back.has((h, 0), (h, 5), CharProp::Bold));
    assert!(back.has((h, 5), (h, 8), CharProp::Bold));
}

#[test]
fn typing_with_formatting_chosen_at_the_caret() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let out = ed.insert_formatted(
        (flat, 3),
        "fed",
        &[CharSet::Flag(CharProp::Bold, true)],
        0.0,
    );
    assert!(out.ok);
    assert!(ed.has((flat, 3), (flat, 6), CharProp::Bold));
    assert!(!ed.has((flat, 6), (flat, 7), CharProp::Bold));
}

#[test]
fn underline_on_and_off_survives_saving() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(!ed.has((flat, 0), (flat, 8), CharProp::Underline));
    assert!(
        ed.format((flat, 0), (flat, 8), CharProp::Underline, true, 0.0)
            .ok
    );
    assert!(ed.has((flat, 0), (flat, 8), CharProp::Underline));
    assert!(!ed.has((flat, 0), (flat, 9), CharProp::Underline));
    assert!(ed.char_values((flat, 0), (flat, 8)).underline);
    assert!(
        ed.para_style(flat)
            .direct
            .contains(&"text-underline-style".to_owned())
    );
    let mut back = save_and_reopen(&mut ed);
    assert!(back.has((flat, 0), (flat, 8), CharProp::Underline));
    assert!(!back.has((flat, 0), (flat, 12), CharProp::Underline));
    // Off removes the marks; undo brings the line back.
    assert!(
        back.format((flat, 0), (flat, 8), CharProp::Underline, false, 3000.0)
            .ok
    );
    assert!(!back.has((flat, 0), (flat, 8), CharProp::Underline));
    back.undo();
    assert!(back.has((flat, 0), (flat, 8), CharProp::Underline));
    // Typing with underline chosen at the caret.
    assert!(
        ed.insert_formatted(
            (flat, 3),
            "xx",
            &[CharSet::Flag(CharProp::Underline, true)],
            9000.0
        )
        .ok
    );
    assert!(ed.has((flat, 3), (flat, 5), CharProp::Underline));
    // And switched off inside underlined text.
    assert!(
        ed.insert_formatted(
            (flat, 4),
            "zz",
            &[CharSet::Flag(CharProp::Underline, false)],
            12000.0
        )
        .ok
    );
    assert!(!ed.has((flat, 4), (flat, 6), CharProp::Underline));
    assert!(ed.has((flat, 6), (flat, 8), CharProp::Underline));
}

#[test]
fn taking_underline_off_part_of_a_line_leaves_the_rest() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    ed.format((flat, 0), (flat, 12), CharProp::Underline, true, 0.0);
    ed.format((flat, 4), (flat, 8), CharProp::Underline, false, 3000.0);
    let back = save_and_reopen(&mut ed);
    assert!(back.has((flat, 0), (flat, 4), CharProp::Underline));
    assert!(!back.has((flat, 4), (flat, 8), CharProp::Underline));
    assert!(back.has((flat, 8), (flat, 12), CharProp::Underline));
}

#[test]
fn font_size_set_and_removed_survives_saving() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let before = ed.char_values((flat, 0), (flat, 8)).size.unwrap();
    assert!(!ed.char_values((flat, 0), (flat, 8)).direct_size);
    assert!(
        ed.format_value((flat, 0), (flat, 8), ValueProp::Size, Some("19"), 0.0)
            .ok
    );
    let v = ed.char_values((flat, 0), (flat, 8));
    assert_eq!(v.size, Some(19.0));
    assert!(v.direct_size);
    assert!(ed.char_values((flat, 0), (flat, 12)).mixed_size);
    assert!(
        ed.para_style(flat).direct.contains(&"font-size".to_owned()),
        "counts as direct formatting"
    );
    let mut back = save_and_reopen(&mut ed);
    assert_eq!(back.char_values((flat, 0), (flat, 8)).size, Some(19.0));
    assert_eq!(back.char_values((flat, 8), (flat, 12)).size, Some(before));
    // Remove: the style's size shows again; undo restores.
    assert!(
        back.format_value((flat, 0), (flat, 8), ValueProp::Size, None, 3000.0)
            .ok
    );
    assert_eq!(back.char_values((flat, 0), (flat, 8)).size, Some(before));
    back.undo();
    assert_eq!(back.char_values((flat, 0), (flat, 8)).size, Some(19.0));
    // Nonsense is refused, and leaves nothing on the undo stack.
    assert!(
        !back
            .format_value((flat, 0), (flat, 8), ValueProp::Size, Some("huge"), 4000.0)
            .ok
    );
    assert!(
        !back
            .format_value((flat, 0), (flat, 8), ValueProp::Size, Some("0"), 4000.0)
            .ok
    );
    // Typing at the caret in a chosen size.
    assert!(
        ed.insert_formatted(
            (flat, 3),
            "yy",
            &[CharSet::Value(ValueProp::Size, Some("30".into()))],
            9000.0
        )
        .ok
    );
    assert_eq!(ed.char_values((flat, 3), (flat, 5)).size, Some(30.0));
}

#[test]
fn text_colour_set_and_removed_survives_saving() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(
        ed.format_value((flat, 2), (flat, 9), ValueProp::Color, Some("#C9211E"), 0.0)
            .ok
    );
    let v = ed.char_values((flat, 2), (flat, 9));
    assert_eq!(v.color.as_deref(), Some("#c9211e"));
    assert!(v.direct_color);
    let spans = &ed.input().paras()[flat].spans;
    assert!(spans.iter().any(|s| s.color.as_deref() == Some("#c9211e")));
    let mut back = save_and_reopen(&mut ed);
    assert_eq!(
        back.char_values((flat, 2), (flat, 9)).color.as_deref(),
        Some("#c9211e")
    );
    assert_eq!(back.char_values((flat, 9), (flat, 12)).color, None);
    assert!(
        back.format_value((flat, 2), (flat, 9), ValueProp::Color, None, 3000.0)
            .ok
    );
    assert_eq!(back.char_values((flat, 2), (flat, 9)).color, None);
    back.undo();
    assert_eq!(
        back.char_values((flat, 2), (flat, 9)).color.as_deref(),
        Some("#c9211e")
    );
    assert!(
        !back
            .format_value((flat, 2), (flat, 9), ValueProp::Color, Some("red"), 5000.0)
            .ok
    );
}

#[test]
fn strikethrough_on_and_off_survives_saving() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(!ed.has((flat, 0), (flat, 12), CharProp::Strike));
    assert!(
        ed.format((flat, 0), (flat, 12), CharProp::Strike, true, 0.0)
            .ok
    );
    assert!(ed.char_values((flat, 0), (flat, 12)).strike);
    assert!(ed.input().paras()[flat].spans.iter().any(|s| s.strike));
    ed.format((flat, 4), (flat, 8), CharProp::Strike, false, 3000.0);
    let s = ed.save().unwrap();
    assert!(
        s.content_xml
            .contains("style:text-line-through-style=\"solid\""),
        "written as LibreOffice writes it"
    );
    let mut back = save_and_reopen(&mut ed);
    assert!(back.has((flat, 0), (flat, 4), CharProp::Strike));
    assert!(!back.has((flat, 4), (flat, 8), CharProp::Strike));
    assert!(back.has((flat, 8), (flat, 12), CharProp::Strike));
    // Typed at the caret, struck or not.
    assert!(
        back.insert_formatted(
            (flat, 2),
            "zz",
            &[CharSet::Flag(CharProp::Strike, false)],
            9000.0
        )
        .ok
    );
    assert!(!back.has((flat, 2), (flat, 4), CharProp::Strike));
}

#[test]
fn background_colour_set_and_removed_survives_saving() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(
        ed.format_value(
            (flat, 2),
            (flat, 9),
            ValueProp::Background,
            Some("#FFFF00"),
            0.0
        )
        .ok
    );
    let v = ed.char_values((flat, 2), (flat, 9));
    assert_eq!(v.background.as_deref(), Some("#ffff00"));
    assert!(v.direct_background);
    assert!(ed.char_values((flat, 0), (flat, 9)).mixed_background);
    assert!(
        ed.para_style(flat)
            .direct
            .contains(&"background-color".to_owned())
    );
    let mut back = save_and_reopen(&mut ed);
    assert_eq!(
        back.char_values((flat, 2), (flat, 9)).background.as_deref(),
        Some("#ffff00")
    );
    assert_eq!(back.char_values((flat, 9), (flat, 12)).background, None);
    assert!(
        back.format_value((flat, 2), (flat, 9), ValueProp::Background, None, 3000.0)
            .ok
    );
    assert_eq!(back.char_values((flat, 2), (flat, 9)).background, None);
    assert!(
        !back
            .format_value(
                (flat, 2),
                (flat, 9),
                ValueProp::Background,
                Some("yellow"),
                5000.0
            )
            .ok
    );
}

#[test]
fn font_set_and_removed_is_declared_and_survives_saving() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let style_font = ed.char_values((flat, 0), (flat, 8)).font.unwrap();
    let other = if style_font == "Liberation Sans" {
        "Liberation Serif"
    } else {
        "Liberation Sans"
    };
    assert!(
        ed.format_value((flat, 0), (flat, 8), ValueProp::Font, Some(other), 0.0)
            .ok
    );
    let v = ed.char_values((flat, 0), (flat, 8));
    assert_eq!(v.font.as_deref(), Some(other));
    assert!(v.direct_font);
    assert!(ed.char_values((flat, 0), (flat, 12)).mixed_font);
    // A font no face declares gets one, so LibreOffice uses it.
    assert!(
        ed.format_value(
            (flat, 8),
            (flat, 10),
            ValueProp::Font,
            Some("'Skriv Testskrift Sans'"),
            1000.0
        )
        .ok
    );
    let s = ed.save().unwrap();
    assert!(
        s.content_xml
            .contains("<style:font-face style:name=\"Skriv Testskrift Sans\""),
        "declared"
    );
    assert_eq!(
        s.content_xml
            .matches(&format!("<style:font-face style:name=\"{other}\""))
            .count(),
        1,
        "declared once"
    );
    let mut back = save_and_reopen(&mut ed);
    assert_eq!(
        back.char_values((flat, 0), (flat, 8)).font.as_deref(),
        Some(other)
    );
    assert!(
        back.format_value((flat, 0), (flat, 10), ValueProp::Font, None, 3000.0)
            .ok
    );
    assert_eq!(
        back.char_values((flat, 0), (flat, 10)).font.as_deref(),
        Some(style_font.as_str())
    );
    for bad in ["", "a<b", "x\u{7}", &"n".repeat(65)] {
        assert!(
            !back
                .format_value((flat, 0), (flat, 8), ValueProp::Font, Some(bad), 5000.0)
                .ok,
            "{bad:?}"
        );
    }
}

#[test]
fn paragraph_alignment_survives_saving() {
    use skriv_layout::input::Align;
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    for (name, want) in [
        ("center", Align::Center),
        ("end", Align::End),
        ("justify", Align::Justify),
        ("start", Align::Start),
    ] {
        let out = ed.set_align(flat, flat, name, 0.0);
        assert!(out.ok, "{name}: {:?}", out.error);
        assert_eq!(ed.input().paras()[flat].style.align, want, "{name}");
        assert_eq!(ed.char_values((flat, 0), (flat, 0)).align, Some(name));
        let back = save_and_reopen(&mut ed);
        assert_eq!(
            back.input().paras()[flat].style.align,
            want,
            "{name} reopened"
        );
    }
    assert!(
        ed.para_style(flat)
            .direct
            .contains(&"text-align".to_owned())
    );
    // Over two paragraphs, as one undo step.
    let before: Vec<Align> = ed.input().paras()[flat..=flat + 1]
        .iter()
        .map(|p| p.style.align)
        .collect();
    assert!(ed.set_align(flat, flat + 1, "center", 5000.0).ok);
    assert!(
        ed.input().paras()[flat..=flat + 1]
            .iter()
            .all(|p| p.style.align == Align::Center)
    );
    ed.undo();
    let after: Vec<Align> = ed.input().paras()[flat..=flat + 1]
        .iter()
        .map(|p| p.style.align)
        .collect();
    assert_eq!(before, after);
    assert!(!ed.set_align(flat, flat, "diagonal", 6000.0).ok);
}

#[test]
fn styles_change_the_paragraph_and_headings_follow() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let styles = ed.styles();
    let h2 = styles
        .iter()
        .find(|s| s.level == Some(2))
        .expect("a level 2 heading style");
    assert!(!styles.is_empty());
    let out = ed.set_style(flat, flat, &h2.name.clone(), 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(ed.input().paras()[flat].style.heading, Some(2));
    assert_eq!(ed.para_style(flat).display, "Overskrift 2");
    let back = save_and_reopen(&mut ed);
    assert_eq!(back.input().paras()[flat].style.heading, Some(2));
    // Back to body text.
    let body = ed
        .styles()
        .into_iter()
        .find(|s| s.name == "Text_20_body")
        .map(|s| s.name)
        .unwrap_or_else(|| "Standard".into());
    ed.set_style(flat, flat, &body, 10.0);
    assert_eq!(ed.input().paras()[flat].style.heading, None);
}

#[test]
fn a_standard_heading_the_document_lacks_is_made_when_chosen() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(ed.styles().iter().all(|s| s.level != Some(3)));
    let out = ed.set_style(flat, flat, "Heading_20_3", 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(ed.input().paras()[flat].style.heading, Some(3));
    assert_eq!(ed.para_style(flat).display, "Overskrift 3");
    assert!(ed.styles().iter().any(|s| s.level == Some(3)));
    // It is the file's own after a save.
    let back = save_and_reopen(&mut ed);
    assert_eq!(back.input().paras()[flat].style.heading, Some(3));
    // A name that is not a standard style is still refused.
    assert!(!ed.set_style(flat, flat, "Heading_20_7", 5.0).ok);
    assert!(!ed.set_style(flat, flat, "Nonsense", 6.0).ok);
}

#[test]
fn a_refused_style_change_leaves_no_style_behind() {
    let mut ed = open(&letter());
    let before = ed.styles().len();
    // A paragraph that is not there (or is locked) refuses the change...
    let past = ed.input().paras().len() + 5;
    let out = ed.set_style(past, past, "Heading_20_3", 0.0);
    assert!(!out.ok);
    // ...and does not make the standard style on the way.
    assert_eq!(ed.styles().len(), before);
    assert!(ed.styles().iter().all(|s| s.level != Some(3)));
    assert!(!ed.edited());
}

#[test]
fn enter_at_the_end_of_a_heading_gives_body_text() {
    let mut ed = open(&letter());
    let h = ed
        .input()
        .paras()
        .iter()
        .position(|p| p.style.heading.is_some())
        .unwrap();
    let len = ed.para_len(h);
    let out = ed.split((h, len), 0.0);
    assert!(out.ok);
    let p = &ed.input().paras()[h + 1];
    assert_eq!(p.style.heading, None, "the next paragraph isn't a heading");
    // In the middle, both halves stay headings.
    let out = ed.split((h, 3), 10_000.0);
    assert!(out.ok);
    assert!(ed.input().paras()[h].style.heading.is_some());
    assert!(ed.input().paras()[h + 1].style.heading.is_some());
}

#[test]
fn enter_in_a_list_makes_a_new_item_and_backspace_joins_items() {
    let mut ed = sample("lists-multilevel-numbering.odt");
    let labels = |ed: &Editor| -> Vec<Option<String>> {
        ed.input()
            .paras()
            .iter()
            .map(|p| p.style.label.clone())
            .collect()
    };
    let flat = ed
        .input()
        .paras()
        .iter()
        .position(|p| p.style.label.as_deref() == Some("1.") && p.text.len() > 8)
        .expect("a numbered item");
    let text = ed.input().paras()[flat].text.clone();
    let before = labels(&ed);
    let out = ed.split((flat, 5), 0.0);
    assert!(out.ok, "{:?}", out.error);
    let after = labels(&ed);
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(
        after[flat + 1].as_deref(),
        Some("2."),
        "a new numbered item"
    );
    assert_eq!(
        ed.input().paras()[flat + 1].text,
        text.chars().skip(5).collect::<String>()
    );
    let back = save_and_reopen(&mut ed);
    assert_eq!(labels(&back)[flat + 1].as_deref(), Some("2."));
    // Backspace at the new item's start: the items join again.
    let out = ed.delete((flat, 5), (flat + 1, 0), 10_000.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(ed.input().paras()[flat].text, text);
    assert_eq!(labels(&ed), before);
}

#[test]
fn enter_in_an_empty_last_item_leaves_the_list() {
    let mut ed = sample("lists-multilevel-numbering.odt");
    // The sample ends with an empty bullet item.
    let last = ed
        .input()
        .paras()
        .iter()
        .rposition(|p| p.style.label.is_some())
        .unwrap();
    assert!(ed.input().paras()[last].text.is_empty());
    let n = ed.input().paras().len();
    let out = ed.split((last, 0), 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(ed.input().paras().len(), n, "the item became a paragraph");
    let p = &ed.input().paras()[last];
    assert!(
        p.style.label.is_none(),
        "out of the list: {:?}",
        p.style.label
    );
    assert_eq!(out.caret, (last, 0));
    save_and_reopen(&mut ed);
}

/// Pictures are placed where the file anchors them, their bytes come out of
/// the package, and editing around them keeps them with their paragraph:
/// Enter above one moves it down, typing before an `as-char` one moves it
/// along.
#[test]
fn pictures_are_placed_and_move_with_edits() {
    let bytes = std::fs::read(corpus_dir().join("figures-captions-fields.odt")).unwrap();
    let mut ed = open(&bytes);
    assert_eq!(ed.omitted().images, 0, "the figure is drawn");
    let find = |ed: &Editor| -> Vec<skriv_layout::PlacedImage> {
        ed.pages()
            .pages
            .iter()
            .flat_map(|p| p.images.clone())
            .collect()
    };
    let before = find(&ed);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].alt, "Kort over matriklen");
    let (png, mime) = ed.image(&before[0].href).unwrap();
    assert_eq!(mime, "image/png");
    assert!(png.starts_with(b"\x89PNG"));
    assert_eq!(ed.map_mismatches(), 0);
    // Enter above it: it moves down with its paragraph.
    let flat = before[0].para;
    assert!(ed.split((flat - 1, 0), 0.0).ok);
    let after = find(&ed);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].para, flat + 1);
    assert!(after[0].y > before[0].y, "{} {}", after[0].y, before[0].y);
    assert_eq!(ed.map_mismatches(), 0);
    // Typing above it pushes it along too.
    let again = find(&ed)[0].y;
    for i in 0..300 {
        assert!(ed.insert((flat - 1, 0), "x", i as f64 * 1000.0).ok);
    }
    assert!(find(&ed)[0].y >= again);
    assert_eq!(ed.map_mismatches(), 0);
    save_and_reopen(&mut ed);

    // An `as-char` picture in LibreOffice's own corpus.
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fidelity/corpus/libreoffice/extras-uiwriter__image-comment.odt");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("skipped: run fidelity/scripts/fetch-lo-corpus.sh");
        return;
    };
    let mut ed = open(&bytes);
    let pic = find(&ed);
    assert!(!pic.is_empty());
    let c = pic
        .iter()
        .find(|i| i.anchor == skriv_layout::input::ImgAnchor::AsChar);
    let c = c.expect("an as-char picture").clone();
    let para = &ed.input().paras()[c.para];
    let at = para.images[0].at;
    let line_x = |ed: &Editor| find(ed).iter().find(|i| i.href == c.href).unwrap().x;
    assert!(ed.insert((c.para, at), "ab", 0.0).ok);
    assert!(line_x(&ed) > c.x, "typing before it moves it right");
    assert_eq!(ed.input().paras()[c.para].images[0].at, at + 2);
    assert_eq!(ed.map_mismatches(), 0);
}

/// Text typed next to pretty-printed white space (a line break between
/// tags, which the CRDT holds as an object) stays text: it can be
/// formatted, and it is still editable text after saving and opening again.
#[test]
fn typing_beside_indentation_stays_editable_text() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fidelity/corpus/libreoffice/extras-uiwriter__shape-textbox.odt");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("skipped: run fidelity/scripts/fetch-lo-corpus.sh");
        return;
    };
    let mut ed = open(&bytes);
    let out = ed.insert((0, 0), "Hej", 0.0);
    assert!(out.ok);
    assert!(ed.format((0, 0), (0, 3), CharProp::Bold, true, 2000.0).ok);
    assert!(ed.has((0, 0), (0, 3), CharProp::Bold));
    assert_eq!(ed.map_mismatches(), 0);
    let mut back = save_and_reopen(&mut ed);
    assert!(back.has((0, 0), (0, 3), CharProp::Bold));
    // Still text, not part of an object: it can be edited.
    assert!(back.delete((0, 0), (0, 1), 0.0).ok);
    assert_eq!(&back.input().paras()[0].text[..2], "ej");
}

#[test]
fn line_breaks_in_text_are_objects_only_where_white_space_breaks() {
    use skriv_model::text_pieces;
    assert_eq!(
        text_pieces("\n        Hej  med\tdig\n  "),
        vec![
            ("\n        ", true),
            ("Hej  med\tdig", false),
            ("\n  ", true)
        ]
    );
    assert_eq!(
        text_pieces("a\u{FFFC}b"),
        vec![("a", false), ("\u{FFFC}", true), ("b", false)]
    );
    assert_eq!(text_pieces("plain"), vec![("plain", false)]);
}

/// Enter and Backspace splice the layout input instead of rebuilding it;
/// the result must be what a rebuild and a fresh layout give.
#[test]
fn splitting_and_joining_splice_as_a_rebuild_would() {
    for (name, bytes) in corpus() {
        let mut ed = open(&bytes);
        let mut now = 0.0;
        let n = ed.input().paras().len();
        for flat in (0..n).step_by(4).rev() {
            if !ed.editable(flat) {
                continue;
            }
            let len = ed.para_len(flat);
            for off in [len / 2, len] {
                now += 5000.0;
                let out = ed.split((flat, off), now);
                if !out.ok {
                    continue;
                }
                // Backspace the new paragraph away again, every other time.
                if off == len / 2 {
                    now += 5000.0;
                    let len = ed.para_len(flat);
                    ed.delete((flat, len), (flat + 1, 0), now);
                }
            }
        }
        let incremental = layout_view(&ed);
        let ids: Vec<String> = ed.input().paras().iter().map(|p| p.id.clone()).collect();
        let hash = skriv_layout::layout_hash(ed.pages());
        ed.rebuild();
        assert_eq!(incremental, layout_view(&ed), "{name}: layout input");
        let rebuilt: Vec<String> = ed.input().paras().iter().map(|p| p.id.clone()).collect();
        assert_eq!(ids, rebuilt, "{name}: paragraph order");
        let mut fresh = Paginator::new(skriv_layout::fonts::test_fonts());
        fresh.breaker = Breaker::Greedy;
        assert_eq!(
            hash,
            skriv_layout::layout_hash(fresh.layout(ed.input(), &EditHint::Full)),
            "{name}: layout"
        );
    }
}

fn labels(ed: &Editor) -> Vec<Option<String>> {
    ed.input()
        .paras()
        .iter()
        .map(|p| p.style.label.clone())
        .collect()
}

/// Three body paragraphs in a row (not in a table or a list).
fn three_body_paras(ed: &Editor) -> usize {
    (0..ed.input().paras().len())
        .find(|f| {
            (*f..f + 3).all(|g| {
                g < ed.input().paras().len()
                    && ed.place(g).is_none()
                    && ed.editable(g)
                    && ed.input().paras()[g].style.label.is_none()
                    && ed.input().paras()[g].style.heading.is_none()
                    && !ed.input().paras()[g].text.is_empty()
            })
        })
        .expect("three body paragraphs")
}

#[test]
fn making_and_removing_a_bulleted_list() {
    let mut ed = open(&letter());
    let f = three_body_paras(&ed);
    let texts_before = texts(&ed);
    let out = ed.toggle_list(f, f + 2, ListKind::Bullet, 0.0);
    assert!(out.ok, "{:?}", out.error);
    let l = labels(&ed);
    assert_eq!(
        &l[f..f + 3],
        &[Some("•".into()), Some("•".into()), Some("•".into())]
    );
    assert_eq!(texts(&ed), texts_before, "the text is the same");
    assert_eq!(ed.list_kind(f), Some(ListKind::Bullet));
    let back = save_and_reopen(&mut ed);
    assert_eq!(&labels(&back)[f..f + 3], &l[f..f + 3]);
    // Bullets → numbers.
    ed.toggle_list(f, f + 2, ListKind::Number, 10.0);
    assert_eq!(
        &labels(&ed)[f..f + 3],
        &[Some("1.".into()), Some("2.".into()), Some("3.".into())]
    );
    // Off again.
    let out = ed.toggle_list(f, f + 2, ListKind::Number, 20.0);
    assert!(out.ok, "{:?}", out.error);
    assert!(labels(&ed)[f..f + 3].iter().all(Option::is_none));
    assert_eq!(texts(&ed), texts_before);
    save_and_reopen(&mut ed);
    // Undo brings the list back.
    ed.undo();
    assert_eq!(
        &labels(&ed)[f..f + 3],
        &[Some("1.".into()), Some("2.".into()), Some("3.".into())]
    );
}

#[test]
fn an_item_out_of_the_middle_is_unnumbered_and_the_rest_count_on() {
    let mut ed = open(&letter());
    let f = three_body_paras(&ed);
    ed.toggle_list(f, f + 2, ListKind::Number, 0.0);
    let out = ed.toggle_list(f + 1, f + 1, ListKind::Number, 10.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(
        &labels(&ed)[f..f + 3],
        &[Some("1.".into()), None, Some("2.".into())]
    );
    save_and_reopen(&mut ed);
}

#[test]
fn tab_and_shift_tab_move_items_a_level() {
    let mut ed = open(&letter());
    let f = three_body_paras(&ed);
    ed.toggle_list(f, f + 2, ListKind::Number, 0.0);
    let out = ed.indent(f + 1, true, 10.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(
        &labels(&ed)[f..f + 3],
        &[Some("1.".into()), Some("1.".into()), Some("2.".into())]
    );
    assert!(
        ed.input().paras()[f + 1].style.indent_left > ed.input().paras()[f].style.indent_left,
        "further in"
    );
    // The next one joins it at the same level.
    ed.indent(f + 2, true, 20.0);
    assert_eq!(
        &labels(&ed)[f..f + 3],
        &[Some("1.".into()), Some("1.".into()), Some("2.".into())]
    );
    assert_eq!(
        ed.input().paras()[f + 1].style.indent_left,
        ed.input().paras()[f + 2].style.indent_left
    );
    save_and_reopen(&mut ed);
    // And back out: the item after it stays after it, now nested in it.
    let out = ed.indent(f + 1, false, 30.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(
        &labels(&ed)[f..f + 3],
        &[Some("1.".into()), Some("2.".into()), Some("1.".into())]
    );
    assert!(
        ed.input().paras()[f + 2].style.indent_left > ed.input().paras()[f + 1].style.indent_left
    );
    assert_eq!(texts(&ed)[f..f + 3], texts(&open(&letter()))[f..f + 3]);
    save_and_reopen(&mut ed);
}

/// A list edit leaves the caret in the paragraph it was in (the app puts
/// back the offset and the selection: these edits don't change the text).
#[test]
fn list_edits_keep_the_caret_in_its_paragraph() {
    let mut ed = open(&letter());
    let f = three_body_paras(&ed);
    let out = ed.toggle_list(f, f + 1, ListKind::Number, 0.0);
    assert_eq!(out.caret.0, f);
    let out = ed.indent(f + 1, true, 30.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(out.caret.0, f + 1);
    let out = ed.indent(f + 1, false, 40.0);
    assert_eq!(out.caret.0, f + 1);
    let out = ed.toggle_list(f + 1, f + 1, ListKind::Number, 50.0);
    assert_eq!(out.caret.0, f + 1);
}

#[test]
fn list_level_counts_the_nesting() {
    let mut ed = open(&letter());
    let f = three_body_paras(&ed);
    assert_eq!(ed.list_level(f), None, "not in a list");
    ed.toggle_list(f, f + 2, ListKind::Bullet, 0.0);
    assert_eq!(ed.list_level(f), Some(0));
    ed.indent(f + 1, true, 10.0);
    assert_eq!(ed.list_level(f + 1), Some(1));
    ed.indent(f + 2, true, 20.0);
    ed.indent(f + 2, true, 30.0);
    assert_eq!(ed.list_level(f + 2), Some(2));
    ed.indent(f + 2, false, 40.0);
    assert_eq!(ed.list_level(f + 2), Some(1));
}

#[test]
fn a_nested_bulleted_item_keeps_bullets() {
    let mut ed = open(&letter());
    let f = three_body_paras(&ed);
    ed.toggle_list(f, f + 2, ListKind::Bullet, 0.0);
    ed.indent(f + 1, true, 10.0);
    assert_eq!(
        labels(&ed)[f + 1].as_deref(),
        Some("•"),
        "the nested list uses the outer style"
    );
    assert_eq!(ed.list_kind(f + 1), Some(ListKind::Bullet));
}

/// Each formatting command is its own undo step, however quickly they come.
#[test]
fn formatting_commands_undo_one_at_a_time() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    ed.format((flat, 0), (flat, 8), CharProp::Bold, true, 0.0);
    ed.format((flat, 0), (flat, 8), CharProp::Italic, true, 10.0);
    ed.undo();
    assert!(ed.has((flat, 0), (flat, 8), CharProp::Bold), "bold stays");
    assert!(
        !ed.has((flat, 0), (flat, 8), CharProp::Italic),
        "italic undone"
    );
    ed.undo();
    assert!(!ed.has((flat, 0), (flat, 8), CharProp::Bold));
}

/// The first table: its block index, first flat paragraph, and a copy.
fn first_table(ed: &Editor) -> (usize, usize, skriv_layout::input::Table) {
    let starts = ed.input().block_starts();
    ed.input()
        .blocks
        .iter()
        .enumerate()
        .find_map(|(b, blk)| match blk {
            Block::Table(t) => Some((b, starts[b], t.clone())),
            _ => None,
        })
        .expect("a table")
}

/// The text of each cell's first paragraph, row by row.
fn grid(t: &skriv_layout::input::Table) -> Vec<Vec<String>> {
    t.rows
        .iter()
        .map(|r| {
            r.iter()
                .map(|c| c.paras.first().map(|p| p.text.clone()).unwrap_or_default())
                .collect()
        })
        .collect()
}

/// Flat index of the first paragraph of cell (row, col) of the first table.
fn cell_flat(ed: &Editor, row: usize, col: usize) -> usize {
    let (_, start, t) = first_table(ed);
    let mut flat = start;
    for (r, rw) in t.rows.iter().enumerate() {
        for (c, cell) in rw.iter().enumerate() {
            if (r, c) == (row, col) {
                return flat;
            }
            flat += cell.paras.len();
        }
    }
    panic!("no such cell")
}

fn label_cells(ed: &mut Editor) {
    let (_, _, t) = first_table(ed);
    for (r, row) in t.rows.iter().enumerate().take(3) {
        for c in 0..row.len() {
            let f = cell_flat(ed, r, c);
            assert!(ed.insert((f, 0), &format!("r{r}c{c}"), 0.0).ok);
        }
    }
}

#[test]
fn table_borders_padding_and_shading_reach_the_layout() {
    let ed = sample("tables-widths-merged.odt");
    let (_, _, t) = first_table(&ed);
    assert!(t.rows[0][0].borders.iter().any(Option::is_some));
    assert!(t.rows[0][0].padding[0] > 2.0, "cell padding is read");
    let cells: usize = ed.pages().pages.iter().map(|p| p.cells.len()).sum();
    assert!(cells >= 4, "cell boxes are laid out: {cells}");
}

#[test]
fn rows_inserted_and_deleted_survive_saving_and_undo() {
    let mut ed = sample("tables-widths-merged.odt");
    label_cells(&mut ed);
    let before = grid(&first_table(&ed).2);
    let flat = cell_flat(&ed, 1, 1);

    // Below row 1: caret in the new row, same column.
    let out = ed.insert_row(flat, true, 100.0);
    assert!(out.ok, "{out:?}");
    let g = grid(&first_table(&ed).2);
    assert_eq!(g.len(), before.len() + 1);
    assert_eq!(g[1], before[1]);
    assert_eq!(g[2], vec!["", "", ""]);
    assert_eq!(g[3], before[2]);
    assert_eq!(out.caret.0, cell_flat(&ed, 2, 1));
    // Above row 0.
    let out = ed.insert_row(cell_flat(&ed, 0, 0), false, 200.0);
    assert!(out.ok);
    let g = grid(&first_table(&ed).2);
    assert_eq!(g[0], vec!["", "", ""]);
    assert!(g[1][0].starts_with("r0c0"));
    assert_eq!(
        out.caret.0,
        cell_flat(&ed, 1, 0),
        "the caret stays in its cell"
    );

    let mut re = save_and_reopen(&mut ed);
    let reopened = grid(&first_table(&re).2);
    assert_eq!(reopened, grid(&first_table(&ed).2));
    // The new rows copied their neighbours' cell style: borders and padding.
    let (_, _, t) = first_table(&re);
    assert!(t.rows[0][0].borders.iter().any(Option::is_some));
    assert!(t.rows[0][0].padding[0] > 2.0);

    // Delete the row above row 0 again, and the new row below row 1.
    let out = re.delete_row(cell_flat(&re, 0, 0), 300.0);
    assert!(out.ok);
    let g = grid(&first_table(&re).2);
    assert_eq!(g.len(), before.len() + 1);
    assert!(g[0][0].starts_with("r0c0"));
    let out = re.delete_row(cell_flat(&re, 2, 0), 400.0);
    assert!(out.ok);
    assert_eq!(grid(&first_table(&re).2), before);
    let re = save_and_reopen(&mut re);
    assert_eq!(grid(&first_table(&re).2), before);

    // Undo restores the rows exactly, step by step.
    ed.undo();
    assert_eq!(grid(&first_table(&ed).2).len(), before.len() + 1);
    assert!(grid(&first_table(&ed).2)[0][0].starts_with("r0c0"));
    ed.undo();
    assert_eq!(grid(&first_table(&ed).2), before);
    ed.redo();
    ed.redo();
    assert_eq!(grid(&first_table(&ed).2).len(), before.len() + 2);
}

#[test]
fn columns_inserted_and_deleted_survive_saving_and_undo() {
    let mut ed = sample("tables-widths-merged.odt");
    label_cells(&mut ed);
    let before = grid(&first_table(&ed).2);
    let ncols = first_table(&ed).2.cols.len();
    // Row 3 merges its first two cells, but a column after the last cuts
    // nothing.
    let flat = cell_flat(&ed, 0, 2);
    let out = ed.insert_col(flat, true, 100.0);
    assert!(out.ok, "{out:?}");
    let (_, _, t) = first_table(&ed);
    assert_eq!(t.cols.len(), ncols + 1);
    assert_eq!(t.rows[0].len(), 4);
    assert_eq!(grid(&t)[0][..3], before[0][..3]);
    assert_eq!(out.caret.0, cell_flat(&ed, 0, 3));

    let mut re = save_and_reopen(&mut ed);
    let (_, _, t) = first_table(&re);
    assert_eq!(t.cols.len(), ncols + 1);
    assert_eq!(grid(&t)[1][..3], before[1][..3]);
    assert!(t.rows[0][3].borders.iter().any(Option::is_some));

    // Delete it again.
    let out = re.delete_col(cell_flat(&re, 0, 3), 200.0);
    assert!(out.ok, "{out:?}");
    assert_eq!(first_table(&re).2.cols.len(), ncols);
    assert_eq!(grid(&first_table(&re).2)[..3], before[..3]);
    let re = save_and_reopen(&mut re);
    assert_eq!(first_table(&re).2.cols.len(), ncols);

    ed.undo();
    assert_eq!(first_table(&ed).2.cols.len(), ncols);
    assert_eq!(grid(&first_table(&ed).2), before);
}

#[test]
fn edits_across_merged_cells_are_refused_untouched() {
    let mut ed = sample("tables-widths-merged.odt");
    let flat = cell_flat(&ed, 3, 0);
    let before = ed.crdt.read();
    // The last row merges its first two cells: a column between them, and
    // deleting either column, would cut it.
    let out = ed.insert_col(flat, true, 0.0);
    assert!(!out.ok, "{out:?}");
    let out = ed.delete_col(flat, 0.0);
    assert!(!out.ok);
    assert!(
        ed.crdt.read().body == before.body,
        "refusals change nothing"
    );
    // Rows with no merged cells are fine.
    assert!(ed.insert_row(cell_flat(&ed, 0, 0), true, 0.0).ok);
    // Not in a table.
    let out = ed.insert_row(0, true, 0.0);
    assert!(!out.ok);
    assert!(!ed.in_table(0) && ed.in_table(cell_flat(&ed, 0, 0)));
}

#[test]
fn tab_moves_between_cells_and_adds_a_row_at_the_end() {
    let mut ed = sample("tables-widths-merged.odt");
    let rows = first_table(&ed).2.rows.len();
    let out = ed.table_tab(cell_flat(&ed, 0, 0), false, 0.0).unwrap();
    assert_eq!(out.caret, (cell_flat(&ed, 0, 1), 0));
    let out = ed.table_tab(cell_flat(&ed, 0, 2), false, 0.0).unwrap();
    assert_eq!(out.caret, (cell_flat(&ed, 1, 0), 0), "next row");
    let out = ed.table_tab(cell_flat(&ed, 1, 0), true, 0.0).unwrap();
    assert_eq!(out.caret, (cell_flat(&ed, 0, 2), 0), "Shift+Tab goes back");
    // The first cell has nothing before it.
    assert!(ed.table_tab(cell_flat(&ed, 0, 0), true, 0.0).unwrap().ok);
    // In the last cell, Tab adds a row.
    let last_col = first_table(&ed).2.rows[rows - 1].len() - 1;
    let out = ed
        .table_tab(cell_flat(&ed, rows - 1, last_col), false, 10.0)
        .unwrap();
    assert!(out.ok, "{out:?}");
    assert_eq!(first_table(&ed).2.rows.len(), rows + 1);
    assert_eq!(out.caret, (cell_flat(&ed, rows, 0), 0));
    assert!(ed.table_tab(0, false, 0.0).is_none(), "not in a table");
}

#[test]
fn a_new_table_is_bordered_survives_saving_and_undoes() {
    let mut ed = sample("styles-inheritance-and-direct-formatting.odt");
    let f = (0..ed.input().paras().len())
        .find(|f| ed.editable(*f) && !ed.input().paras()[*f].text.is_empty())
        .unwrap();
    let tables = |ed: &Editor| {
        ed.input()
            .blocks
            .iter()
            .filter(|b| matches!(b, Block::Table(_)))
            .count()
    };
    assert_eq!(tables(&ed), 0);
    let out = ed.insert_table(f, 3, 3, 0.0);
    assert!(out.ok, "{out:?}");
    assert_eq!(tables(&ed), 1);
    let (_, start, t) = first_table(&ed);
    assert_eq!((t.rows.len(), t.cols.len()), (3, 3));
    assert!(
        t.rows.iter().flatten().all(|c| {
            c.borders.iter().all(Option::is_some) && c.padding.iter().all(|p| *p > 2.0)
        })
    );
    assert_eq!(out.caret, (start, 0), "the caret is in the first cell");
    assert!(ed.insert((start, 0), "hej", 10.0).ok);
    let cells: usize = ed.pages().pages.iter().map(|p| p.cells.len()).sum();
    assert_eq!(cells, 9, "nine cell boxes are drawn");

    let mut re = save_and_reopen(&mut ed);
    assert_eq!(tables(&re), 1);
    let (_, _, t) = first_table(&re);
    assert_eq!(grid(&t)[0][0], "hej");
    assert!(t.rows[2][2].borders.iter().all(Option::is_some));
    // The reopened table takes a row, too.
    assert!(re.insert_row(cell_flat(&re, 2, 2), true, 20.0).ok);
    assert_eq!(first_table(&re).2.rows.len(), 4);

    ed.undo();
    ed.undo();
    assert_eq!(tables(&ed), 0, "undo takes the table away");
    ed.redo();
    ed.redo();
    assert_eq!(tables(&ed), 1);
    assert_eq!(grid(&first_table(&ed).2)[0][0], "hej");
    assert!(!ed.insert_table(f, 0, 3, 30.0).ok);
}

/// A spelling correction replaces a word in one undo step, and the typing
/// before it stays a separate step.
#[test]
fn replace_is_one_undo_step() {
    let mut ed = open(&letter());
    let original = texts(&ed);
    let flat = long_para(&ed, 40);
    ed.insert((flat, 0), "Hejj ", 0.0);
    let typed = texts(&ed);
    let out = ed.replace((flat, 0), (flat, 4), "Hej", 100.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(out.caret, (flat, 3));
    assert!(texts(&ed)[flat].starts_with("Hej "));
    assert!(ed.undo().ok);
    assert_eq!(texts(&ed), typed, "one undo puts the word back");
    assert!(ed.undo().ok);
    assert_eq!(texts(&ed), original, "the typing is its own step");
    assert!(ed.redo().ok && ed.redo().ok);
    assert!(texts(&ed)[flat].starts_with("Hej "));
    assert!(!ed.replace((flat, 0), (flat + 1, 2), "x", 200.0).ok);
    assert!(!ed.replace((flat, 0), (flat, 0), "x", 200.0).ok);
}

/// Enter in a paragraph that starts a page (a page break, a new page
/// style) doesn't start another page with the new paragraph.
#[test]
fn enter_does_not_copy_a_page_break() {
    let mut checked = 0;
    for (name, bytes) in corpus() {
        let mut ed = open(&bytes);
        let Some(flat) = (0..ed.input().paras().len()).skip(1).find(|f| {
            let p = &ed.input().paras()[*f];
            ed.editable(*f)
                && ed.place(*f).is_none()
                && (p.style.page_break_before || p.master.is_some())
                && p.text.chars().count() > 4
        }) else {
            continue;
        };
        let pages = ed.pages().pages.len();
        let len = ed.para_len(flat);
        let out = ed.split((flat, len), 0.0);
        assert!(out.ok, "{name}: {:?}", out.error);
        let p = &ed.input().paras()[flat + 1];
        assert!(
            !p.style.page_break_before && p.master.is_none(),
            "{name}: the new paragraph starts no page"
        );
        assert!(ed.pages().pages.len() <= pages + 1, "{name}");
        checked += 1;
    }
    assert!(checked > 0, "a sample with a page-starting paragraph");
}

fn reopen_with(bytes: &[u8], snap: &[u8]) -> Editor {
    Editor::open_with(bytes.to_vec(), snap, skriv_layout::fonts::test_fonts()).unwrap()
}

#[test]
fn a_snapshot_reopens_with_the_edits_and_saving_keeps_the_rest() {
    let bytes = letter();
    let mut ed = open(&bytes);
    let flat = long_para(&ed, 40);
    assert!(ed.insert((flat, 3), "SNAPSHOT ", 0.0).ok);
    // A structural edit too: Enter mints a paragraph the file never had.
    assert!(ed.split((flat, 20), 2000.0).ok);
    assert!(
        ed.format((flat, 0), (flat, 5), CharProp::Bold, true, 4000.0)
            .ok
    );
    let snap = ed.snapshot();
    let want_texts = texts(&ed);
    let want_view = layout_view(&ed);

    let mut back = reopen_with(&bytes, &snap);
    assert_eq!(texts(&back), want_texts);
    assert_eq!(layout_view(&back), want_view);
    assert!(back.has((flat, 0), (flat, 5), CharProp::Bold));
    assert_eq!(back.pages().pages.len(), ed.pages().pages.len());
    assert_eq!(back.map_mismatches(), 0);
    // The undo steps are in the snapshot (see tests/collab.rs).
    assert!(back.can_undo());
    // A snapshot is kept for edits the file lacks.
    assert!(back.edited());
    // And it edits on: more typing, then a save where every untouched
    // element is byte for byte (save_and_reopen checks that).
    assert!(back.insert((flat, 0), "more ", 9000.0).ok);
    let saved = save_and_reopen(&mut back);
    assert!(texts(&saved)[flat].contains("SNAPSHOT"));
    assert!(texts(&saved)[flat].starts_with("more "));
    assert_eq!(texts(&saved).len(), want_texts.len());
}

#[test]
fn a_snapshot_is_refused_for_another_file() {
    let bytes = letter();
    let mut ed = open(&bytes);
    ed.insert((0, 0), "x", 0.0);
    let snap = ed.snapshot();
    let other = corpus()
        .into_iter()
        .map(|(_, b)| b)
        .find(|b| *b != bytes)
        .unwrap();
    let err = Editor::open_with(other, &snap, skriv_layout::fonts::test_fonts())
        .err()
        .expect("refused");
    assert!(err.contains("another file"), "{err}");
    let err = Editor::open_with(bytes, b"junk", skriv_layout::fonts::test_fonts())
        .err()
        .expect("refused");
    assert!(err.contains("not a skriv snapshot"), "{err}");
}

/// A snapshot cut off or damaged (a half-written store, a build that wrote a
/// different format) is refused with an error, so the app can open the file
/// instead; it must never panic (wasm aborts on a panic).
#[test]
fn a_damaged_snapshot_is_refused_not_a_panic() {
    let bytes = letter();
    let mut ed = open(&bytes);
    assert!(ed.insert((0, 0), "x", 0.0).ok);
    let snap = ed.snapshot();
    let fonts = || skriv_layout::fonts::test_fonts();
    for cut in [
        snap.len() - 1,
        snap.len() - 9,
        snap.len() / 2,
        snap.len() * 3 / 4,
    ] {
        let r = Editor::open_with(bytes.clone(), &snap[..cut], fonts());
        assert!(r.is_err(), "cut at {cut} of {}", snap.len());
    }
    // A section length near u32::MAX is an error, not an overflow.
    let mut huge = snap.clone();
    huge[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Editor::open_with(bytes.clone(), &huge, fonts()).is_err());
    // Flips in the CRDT part: refused or opened, never a panic.
    for i in (snap.len() - 400..snap.len()).step_by(37) {
        let mut b = snap.clone();
        b[i] ^= 0x10;
        let _ = Editor::open_with(bytes.clone(), &b, fonts());
    }
}

#[test]
fn every_corpus_file_reopens_from_its_snapshot() {
    for (name, bytes) in corpus() {
        let mut ed = open(&bytes);
        let snap = ed.snapshot();
        let back = reopen_with(&bytes, &snap);
        assert_eq!(texts(&back), texts(&ed), "{name}");
        assert_eq!(back.map_mismatches(), 0, "{name}");
    }
}

// ------------------------------------------------------------- notes

/// The letter's footnote, as the file has it.
const LETTER_NOTE: &str = "<text:note text:id=\"ftn0\" text:note-class=\"footnote\"><text:note-citation>1</text:note-citation><text:note-body><text:p text:style-name=\"Footnote\">Jf. byggelovens § 16.</text:p></text:note-body></text:note>";

/// The citation note `id` shows.
fn noted_label(ed: &Editor, id: &str) -> String {
    ed.input()
        .paras()
        .iter()
        .flat_map(|p| &p.notes)
        .find(|n| n.id == id)
        .map(|n| n.label.clone())
        .expect("the note")
}

/// The paragraph that cites the letter's footnote.
fn noted(ed: &Editor) -> usize {
    ed.input()
        .paras()
        .iter()
        .position(|p| !p.notes.is_empty())
        .expect("a paragraph with a note")
}

#[test]
fn the_letters_footnote_is_laid_out_at_the_foot_of_page_one() {
    let ed = open(&letter());
    let page = &ed.pages().pages[0];
    assert!(page.notes.rule.is_some(), "the separator rule");
    let text = page.notes.texts.join("|");
    assert!(text.contains("Jf. byggelovens § 16."), "{text}");
    // Its citation, then its text in the file's own "Footnote" style (10 pt,
    // hanging indent).
    let label = page.notes.lines.first().expect("the citation");
    let body = page.notes.lines.last().expect("the text");
    assert_eq!(page.notes.texts[0], "1");
    assert_eq!(body.runs[0].size, 10.0);
    assert!(body.runs[0].x > label.runs[0].x + 10.0, "hanging indent");
    // It ends at the foot of the body, below all body text.
    let body_bottom = page
        .lines
        .iter()
        .map(|l| l.y + l.height)
        .fold(0.0f32, f32::max);
    assert!(body.y > body_bottom);
    assert!(body.y + body.height <= page.height - 56.7 + 0.5);
    // The citation label is not text a caret can be in; the note's own
    // lines are paragraphs after the body's.
    assert_eq!(page.notes.lines[0].para, skriv_layout::FURNITURE);
    assert_eq!(body.para, ed.input().body_len());
}

#[test]
fn inserting_a_footnote_numbers_it_and_undoes() {
    let mut ed = open(&letter());
    let before = ed.pages().pages.len();
    let flat = long_para(&ed, 40);
    let out = ed.insert_note((flat, 10), false, 0.0);
    assert!(out.ok, "{:?}", out.error);
    // The caret is after the citation. The note comes before the letter's
    // own footnote, so it is 1 and that one 2 now (as LibreOffice numbers).
    assert_eq!(out.caret, (flat, 11));
    let old = noted_label(&ed, "ftn0");
    assert_eq!(old, "2");
    let p = &ed.input().paras()[flat];
    let n = p.notes.last().expect("the note");
    assert_eq!((n.label.as_str(), n.id.as_str()), ("1", "ftn1"));
    assert_eq!(n.paras.len(), 1);
    assert!(n.paras[0].text.is_empty());
    assert_eq!(ed.note_text(flat, p.notes.len() - 1).as_deref(), Some(""));
    // Fill it in.
    let k = ed.input().paras()[flat].notes.len() - 1;
    let out = ed.set_note_text(flat, k, "Ny fodnote\nAnden linje", 1.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(
        ed.note_text(flat, k).as_deref(),
        Some("Ny fodnote\nAnden linje")
    );
    let shown = |ed: &Editor| {
        ed.pages()
            .pages
            .iter()
            .flat_map(|p| p.notes.texts.iter().cloned())
            .collect::<Vec<_>>()
    };
    assert!(shown(&ed).contains(&"Ny fodnote".to_owned()));
    assert!(shown(&ed).contains(&"Anden linje".to_owned()));
    // Save and reopen: everything untouched is byte-identical, the new
    // note is in the file, the old one is as it was.
    let saved = ed.save().unwrap();
    assert!(saved.content_xml.contains(LETTER_NOTE));
    assert!(saved.content_xml.contains("text:id=\"ftn1\""));
    let mut back = save_and_reopen(&mut ed);
    assert_eq!(noted_label(&back, "ftn1"), "1");
    assert_eq!(noted_label(&back, "ftn0"), "2");
    let flat = back
        .input()
        .paras()
        .iter()
        .position(|p| p.notes.iter().any(|n| n.id == "ftn1"))
        .expect("the new note after reopening");
    let k = back.input().paras()[flat]
        .notes
        .iter()
        .position(|n| n.id == "ftn1")
        .unwrap();
    assert_eq!(
        back.note_text(flat, k).as_deref(),
        Some("Ny fodnote\nAnden linje")
    );
    assert_eq!(back.pages().pages.len(), ed.pages().pages.len());
    // Undo takes the text out, then the note.
    assert!(ed.undo().ok);
    assert_eq!(ed.note_text(flat, k).as_deref(), Some(""));
    assert!(ed.undo().ok);
    assert!(
        ed.input().paras()[flat]
            .notes
            .iter()
            .all(|n| n.id != "ftn1")
    );
    // The letter's footnote is 1 again, on the page too.
    assert_eq!(noted_label(&ed, "ftn0"), "1");
    assert_eq!(ed.pages().pages[0].notes.texts[0], "1");
    assert_eq!(ed.pages().pages.len(), before);
    assert!(ed.redo().ok);
    assert!(ed.redo().ok);
    assert!(
        ed.input().paras()[flat]
            .notes
            .iter()
            .any(|n| n.id == "ftn1" && n.label == "1")
    );
    assert_eq!(noted_label(&ed, "ftn0"), "2");
    let _ = back.undo();
}

#[test]
fn editing_a_notes_text_changes_only_that_note() {
    let mut ed = open(&letter());
    let flat = noted(&ed);
    let out = ed.set_note_text(flat, 0, "Jf. byggelovens § 17.", 0.0);
    assert!(out.ok, "{:?}", out.error);
    // The citation's number stays.
    assert_eq!(ed.input().paras()[flat].notes[0].label, "1");
    let saved = ed.save().unwrap();
    assert!(!saved.content_xml.contains("§ 16."));
    assert!(saved.content_xml.contains(
        "<text:note-citation>1</text:note-citation><text:note-body><text:p text:style-name=\"Footnote\">Jf. byggelovens § 17.</text:p></text:note-body></text:note>"
    ));
    // Everything else in the file is byte for byte as it was.
    let back = save_and_reopen(&mut ed);
    assert_eq!(
        back.note_text(noted(&back), 0).as_deref(),
        Some("Jf. byggelovens § 17.")
    );
    // Nothing to change: refused, nothing recorded.
    assert!(!ed.set_note_text(flat, 0, "Jf. byggelovens § 17.", 1.0).ok);
}

#[test]
fn typing_around_an_untouched_note_leaves_it_byte_identical() {
    let mut ed = open(&letter());
    let flat = noted(&ed);
    assert!(ed.insert((flat, 0), "Ny ", 0.0).ok);
    let saved = ed.save().unwrap();
    assert!(saved.content_xml.contains(LETTER_NOTE));
    save_and_reopen(&mut ed);
}

#[test]
fn endnotes_go_on_pages_after_the_body() {
    let mut ed = open(&letter());
    let before = ed.pages().pages.len();
    let flat = long_para(&ed, 40);
    let out = ed.insert_note((flat, 10), true, 0.0);
    assert!(out.ok, "{:?}", out.error);
    let n = ed.input().paras()[flat]
        .notes
        .iter()
        .find(|n| n.endnote)
        .expect("the endnote")
        .clone();
    // The letter numbers endnotes in lower-case roman numerals.
    assert_eq!((n.label.as_str(), n.id.as_str()), ("i", "edn0"));
    let k = ed.input().paras()[flat]
        .notes
        .iter()
        .position(|n| n.endnote)
        .unwrap();
    assert!(ed.set_note_text(flat, k, "Slutnotens tekst", 2.0).ok);
    let pages = ed.pages();
    assert_eq!(pages.pages.len(), before + 1, "a page after the body");
    let last = pages.pages.last().unwrap();
    assert!(last.lines.is_empty(), "no body text on it");
    assert!(last.notes.rule.is_none());
    assert!(last.notes.texts.contains(&"Slutnotens tekst".to_owned()));
    // No footnote area on the body page for it.
    assert!(
        !pages.pages[0]
            .notes
            .texts
            .contains(&"Slutnotens tekst".to_owned())
    );
    // The file has an endnote.
    let saved = ed.save().unwrap();
    assert!(saved.content_xml.contains("text:note-class=\"endnote\""));
    let back = save_and_reopen(&mut ed);
    assert_eq!(back.pages().pages.len(), before + 1);
}

// ------------------------------------------------- structural edits, derived in pieces

/// A fresh paginator's layout of the editor's input must be the layout the
/// editor holds, after whatever incremental work got it there.
pub(crate) fn assert_layout_fresh(ed: &Editor) {
    let mut fresh = Paginator::new(skriv_layout::fonts::test_fonts());
    fresh.breaker = Breaker::Greedy;
    fresh.layout(ed.input(), &EditHint::Full);
    let (a, b) = (ed.pages(), fresh.pages());
    if a == b {
        return;
    }
    let at = (0..a.pages.len().max(b.pages.len()))
        .find(|i| a.pages.get(*i) != b.pages.get(*i))
        .unwrap();
    let (x, y) = (&a.pages[at], &b.pages[at]);
    let what = [
        ("lines", x.lines == y.lines),
        ("images", x.images == y.images),
        ("cells", x.cells == y.cells),
        ("furniture", x.furniture == y.furniture),
        ("notes", x.notes == y.notes),
    ]
    .iter()
    .filter(|(_, same)| !same)
    .map(|(n, _)| *n)
    .collect::<Vec<_>>();
    panic!(
        "the layout differs from a fresh one at page {at} in {what:?} ({} pages, a fresh layout has {})",
        a.pages.len(),
        b.pages.len()
    );
}

/// xorshift: a seeded sequence, so a failure can be run again.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// One random edit: Enter, a join, a delete or paste over several
/// paragraphs, a list toggled or indented, a style, typing, undo or redo.
/// Edits the document refuses do nothing. Every edit that goes through is
/// checked against a fresh derivation inside `finish` (and its layout
/// against a fresh layout).
fn random_edit(ed: &mut Editor, r: &mut Rng, now: &mut f64) -> bool {
    random_edit_with(ed, r, now, true)
}

/// [`random_edit`], optionally leaving pictures out (their bytes are not
/// in the CRDT, so peers don't share them).
fn random_edit_with(ed: &mut Editor, r: &mut Rng, now: &mut f64, pictures: bool) -> bool {
    *now += 3000.0;
    let n = ed.input().paras().len();
    let f = r.below(n);
    let at = (f, r.below(ed.para_len(f) + 1));
    let g = (f + r.below(4)).min(n - 1);
    let to = (g, r.below(ed.para_len(g) + 1));
    let img = ed.input().paras()[f].images.first().map(|i| i.ord);
    match r.below(24) {
        20..=23 if !pictures => false,
        20 => ed.insert_picture(at, pictures::PNG.to_vec(), *now).ok,
        21 => img.is_some_and(|o| {
            ed.resize_picture(f, o, 30.0 + r.below(200) as f32, 40.0, *now)
                .ok
        }),
        22 => img.is_some_and(|o| {
            ed.set_picture_alt(f, o, ["", "alt", "to ord"][r.below(3)], *now)
                .ok
        }),
        23 => img.is_some_and(|o| ed.remove_picture(f, o, *now).ok),
        14 => ed.format(at, to, CharProp::Bold, r.below(2) == 0, *now).ok,
        15 => ed.insert_row(f, r.below(2) == 0, *now).ok,
        16 => {
            if r.below(2) == 0 {
                ed.delete_row(f, *now).ok
            } else {
                ed.delete_col(f, *now).ok
            }
        }
        17 => ed.insert_col(f, r.below(2) == 0, *now).ok,
        18 => ed.insert_note(at, r.below(2) == 0, *now).ok,
        19 => ed.table_tab(f, r.below(2) == 0, *now).is_some_and(|o| o.ok),
        0 | 1 => ed.split(at, *now).ok,
        2 => {
            // Backspace at the start of a paragraph.
            let len = ed.para_len(f.saturating_sub(1));
            f > 0 && ed.delete((f, 0), (f - 1, len), *now).ok
        }
        3 | 4 => ed.delete(at, to, *now).ok,
        5 | 6 => {
            let lines = ["a\nb", "one\ntwo\nthree", "\nx", "tail\n", "p\nq\nr\ns"];
            ed.insert(at, lines[r.below(lines.len())], *now).ok
        }
        7 => {
            let kind = if r.below(2) == 0 {
                ListKind::Bullet
            } else {
                ListKind::Number
            };
            ed.toggle_list(f, g, kind, *now).ok
        }
        8 => ed.indent(f, r.below(2) == 0, *now).ok,
        9 => {
            let styles = ed.styles();
            let name = styles[r.below(styles.len())].name.clone();
            ed.set_style(f, g, &name, *now).ok
        }
        10 => ed.insert(at, "xyz", *now).ok,
        11 | 12 => ed.undo().ok,
        _ => ed.redo().ok,
    }
}

/// Run `steps` random edits on a document; returns how many went through
/// and how many of the structural ones were derived in pieces, and whole.
fn random_edits(name: &str, bytes: &[u8], seed: u64, steps: usize) -> (usize, (usize, usize)) {
    let mut ed = open(bytes);
    let mut done = 0;
    let mut r = Rng(seed);
    let mut now = 0.0;
    for step in 0..steps {
        let r0 = r.0;
        // A panic inside names the document, step and the generator's state.
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            done += usize::from(random_edit(&mut ed, &mut r, &mut now));
        }));
        if let Err(e) = res {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_default();
            panic!("{name}: seed {seed:#x} step {step} (rng {r0:#x}): {msg}");
        }
    }
    // What was derived step by step saves and reads back as it is.
    let before = texts(&ed);
    let back = save_and_reopen(&mut ed);
    assert_eq!(texts(&back), before, "{name}: saved text");
    (done, ed.derivations())
}

#[test]
fn random_structural_edits_match_a_fresh_derivation_on_the_corpus() {
    // More seeds and steps for a longer run: SKRIV_RANDOM_SEEDS, SKRIV_RANDOM_STEPS.
    let knob = |name: &str, default: usize| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let (seeds, steps) = (
        knob(
            "SKRIV_RANDOM_SEEDS",
            if cfg!(debug_assertions) { 1 } else { 3 },
        ),
        knob(
            "SKRIV_RANDOM_STEPS",
            if cfg!(debug_assertions) { 40 } else { 60 },
        ),
    );
    let (mut done, mut pieces, mut whole) = (0, 0, 0);
    for (i, (name, bytes)) in corpus().iter().enumerate() {
        for seed in 0..seeds as u64 {
            let (d, (p, w)) =
                random_edits(name, bytes, 0x9e37_79b9 + (i as u64) * 7919 + seed, steps);
            (done, pieces, whole) = (done + d, pieces + p, whole + w);
        }
    }
    eprintln!("{done} random edits went through; {pieces} derived in pieces, {whole} whole");
    // Most of them are structural, and nearly all go in pieces: only an edit
    // that adds a style (the first list) derives the whole document.
    assert!(done > 250 * seeds * steps / 60, "{done}");
    assert!(
        pieces > 130 * seeds * steps / 60 && whole * 8 < pieces,
        "{pieces} {whole}"
    );
}

#[test]
fn random_structural_edits_match_a_fresh_derivation_on_a_long_document() {
    let knob = |name: &str, default: usize| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    // The 100-page letter is generated (`longdoc`, as `examples/gen_letter.rs`
    // makes the app's sample), not committed. Debug runs default to 25 copies;
    // override with SKRIV_LONG_COPIES / SKRIV_LONG_STEPS.
    let copies = knob(
        "SKRIV_LONG_COPIES",
        if cfg!(debug_assertions) { 25 } else { 100 },
    );
    let steps = knob("SKRIV_LONG_STEPS", 40);
    let bytes = longdoc::letter(&letter(), copies, longdoc::Shape::default());
    let (done, (pieces, whole)) = random_edits("letter-long", &bytes, 0x5eed, steps);
    eprintln!("letter-{copies}: {done} edits; {pieces} in pieces, {whole} whole");
    assert!(pieces > 10);
}

/// Enter in a list item and its undo leave the list numbered as a fresh
/// derivation numbers it: the labels after the item move on, and back.
#[test]
fn an_enter_in_a_list_item_renumbers_the_items_after_it() {
    let mut ed = open(&letter());
    let labels = |ed: &Editor| -> Vec<Option<String>> {
        ed.input()
            .paras()
            .iter()
            .map(|p| p.map.label.clone())
            .collect()
    };
    let item = (0..ed.input().paras().len())
        .find(|f| ed.list_kind(*f).is_some())
        .expect("a list item");
    let before = labels(&ed);
    let o = ed.split((item, ed.para_len(item) / 2), 0.0);
    assert!(o.ok && o.structural);
    let after = labels(&ed);
    assert_eq!(after.len(), before.len() + 1);
    assert!(ed.undo().ok);
    assert_eq!(labels(&ed), before);
}

// ------------------------------------------------- the saved file is the baseline

/// Save, check the untouched elements against the baseline the save started
/// from, and say whether the saved file became the baseline.
fn save_checked(ed: &mut Editor) -> (Vec<u8>, bool) {
    let originals: Vec<(PartKind, String)> = [PartKind::Content, PartKind::Styles, PartKind::Meta]
        .into_iter()
        .filter_map(|k| ed.source(k).map(|s| (k, s.to_owned())))
        .collect();
    let s = ed.save().unwrap();
    let w = skriv_odf::Written {
        bytes: s.bytes.clone(),
        content_xml: s.content_xml.clone(),
        styles_xml: s.styles_xml.clone(),
        meta_xml: s.meta_xml.clone(),
        stats: Default::default(),
    };
    let r = skriv_fidelity::structural::compare_edited(&originals, &w, &s.touched);
    let (ok, total) = r
        .untouched
        .values()
        .fold((0, 0), |(o, t), v| (o + v.ok, t + v.total));
    assert_eq!(ok, total, "untouched: {:#?}", r.notes);
    (s.bytes, s.rebased)
}

#[test]
fn a_second_save_copies_untouched_elements_from_the_first_save() {
    let mut ed = open(&letter());
    let (a, b) = (long_para(&ed, 40), ed.input().paras().len() - 1);
    assert!(ed.insert((a, 3), "første", 0.0).ok);
    let (first, rebased) = save_checked(&mut ed);
    assert!(rebased, "the saved file is the baseline");
    // The baseline is the saved file now, and the history is kept.
    assert_eq!(ed.source(PartKind::Content).unwrap().len(), {
        let o = skriv_odf::read(first.clone()).unwrap();
        o.source(PartKind::Content).unwrap().len()
    });
    assert!(ed.can_undo());
    assert!(ed.insert((b, 0), "anden", 5000.0).ok);
    // Compared with the first save, not the file opened.
    let (second, rebased) = save_checked(&mut ed);
    assert!(rebased);
    assert_ne!(first, second);
    // Undo still works across the save.
    assert!(ed.undo().ok);
    assert!(!ed.input().paras()[b].text.starts_with("anden"));
    assert!(ed.input().paras()[a].text.contains("første"));
}

#[test]
fn every_corpus_file_saves_twice_against_the_saved_file() {
    let (mut rebased, mut total) = (0, 0);
    for (name, bytes) in corpus() {
        let mut ed = open(&bytes);
        let Some(f) = (0..ed.input().paras().len()).find(|f| ed.editable(*f)) else {
            continue;
        };
        assert!(ed.insert((f, 0), "A", 0.0).ok, "{name}");
        let (_, r1) = save_checked(&mut ed);
        let n = ed.input().paras().len();
        let g = (0..n).rev().find(|f| ed.editable(*f)).unwrap();
        assert!(ed.insert((g, 0), "B", 9000.0).ok, "{name}");
        let (second, r2) = save_checked(&mut ed);
        // What was typed is in the file.
        let back = open(&second);
        assert!(
            texts(&back)[f].contains('A') && texts(&back)[g].contains('B'),
            "{name}"
        );
        total += 1;
        rebased += usize::from(r1 && r2);
    }
    eprintln!("{rebased} of {total} corpus files rebased on both saves");
    assert!(rebased * 4 >= total * 3, "{rebased} of {total}");
}

#[test]
fn a_snapshot_after_a_save_reopens_against_the_saved_file() {
    let mut ed = open(&letter());
    let a = long_para(&ed, 40);
    assert!(ed.insert((a, 3), "første", 0.0).ok);
    // A structural edit, so IDs and offsets move in the saved file.
    assert!(ed.split((a, 20), 5000.0).ok);
    let (saved, rebased) = save_checked(&mut ed);
    assert!(rebased);
    assert!(ed.insert((a, 0), "efter", 9000.0).ok);
    let snap = ed.snapshot();
    let want = texts(&ed);
    // The saved file with the snapshot: the edits after the save are there.
    let mut again = Editor::open_with(saved.clone(), &snap, skriv_layout::fonts::test_fonts())
        .expect("the snapshot belongs to the saved file");
    assert_eq!(texts(&again), want);
    assert!(again.edited());
    // The original file refuses it.
    assert!(Editor::open_with(letter(), &snap, skriv_layout::fonts::test_fonts()).is_err());
    // Saving from it copies what is untouched from the saved file.
    let (third, rebased) = save_checked(&mut again);
    assert!(rebased);
    assert_eq!(texts(&open(&third)), want);
}

// ------------------------------------------------------- fonts on demand

/// An editor that has only the faces its document needs.
fn open_needed(bytes: &[u8]) -> Editor {
    let all = skriv_layout::fonts::test_fonts();
    let mut ed = Editor::read(bytes.to_vec(), None, Vec::new()).unwrap();
    for i in ed.needed_faces() {
        ed.add_face(i, all[i].clone());
    }
    ed.lay_out();
    ed
}

#[test]
fn layout_with_only_the_needed_faces_is_the_layout_with_all() {
    for (name, bytes) in corpus() {
        let few = open_needed(&bytes);
        let full = open(&bytes);
        assert_eq!(
            skriv_layout::layout_hash(few.pages()),
            skriv_layout::layout_hash(full.pages()),
            "{name}"
        );
        assert!(few.missing_faces().is_empty(), "{name}");
    }
}

#[test]
fn a_face_that_arrives_after_an_edit_lays_the_document_out_again() {
    let bytes = letter();
    let all = skriv_layout::fonts::test_fonts();
    let mut few = open_needed(&bytes);
    let mut full = open(&bytes);
    let f = long_para(&full, 40);
    // An unused face changes nothing.
    let before = skriv_layout::layout_hash(few.pages());
    let unused = (0..8)
        .find(|i| !few.needed_faces().contains(i))
        .expect("the letter does not use all eight faces");
    assert!(!few.add_face(unused, all[unused].clone()));
    assert_eq!(skriv_layout::layout_hash(few.pages()), before);
    // Bold over part of a paragraph: its face may be missing now.
    for e in [&mut few, &mut full] {
        assert!(e.format((f, 0), (f, 30), CharProp::Bold, true, 0.0).ok);
    }
    for i in few.missing_faces() {
        assert!(few.add_face(i, all[i].clone()));
    }
    assert!(few.missing_faces().is_empty());
    assert_eq!(
        skriv_layout::layout_hash(few.pages()),
        skriv_layout::layout_hash(full.pages())
    );
}

fn corpus_file(name: &str) -> Vec<u8> {
    std::fs::read(corpus_dir().join(name)).unwrap()
}

/// Typing, Enter and undo in a table row that goes over a page break (the
/// continuation is on the next page, the header row repeats there) and next
/// to a picture the text goes around: every edit leaves the derived state
/// and the layout as a fresh one would have it (`check_derived` runs in
/// debug tests, `assert_layout_fresh` after splices).
#[test]
fn edits_in_a_split_row_and_beside_a_wrapped_picture_stay_consistent() {
    // The split row.
    let mut ed = open(&corpus_file("table-rows-split-across-pages.odt"));
    let pages = ed.pages().pages.len();
    assert!(pages >= 2);
    assert!(
        ed.pages().pages[1]
            .repeated
            .texts
            .iter()
            .any(|t| t == "Sag"),
        "the header row repeats on the continuation page"
    );
    let find = |ed: &Editor, text: &str| {
        ed.input()
            .paras()
            .iter()
            .position(|p| p.text.starts_with(text))
            .unwrap_or_else(|| panic!("{text}"))
    };
    // The cell with 70 steps is one paragraph with line breaks, split between
    // the pages: edit near its start (page one) and near its end (page two).
    let f = find(&ed, "Forløb, trin 1");
    let len = ed.input().paras()[f].text.chars().count();
    for at in [2usize, len - 6] {
        let before = texts(&ed);
        assert!(ed.insert((f, at), "æøå", 0.0).ok, "type at {at}");
        assert!(ed.split((f, at + 1), 1.0).ok, "Enter at {at}");
        assert!(ed.insert((f + 1, 0), "x", 2.0).ok);
        for _ in 0..8 {
            if texts(&ed) == before {
                break;
            }
            assert!(ed.undo().ok);
        }
        assert_eq!(texts(&ed), before, "undone at {at}");
    }
    // Many new lines in the first cell move the break; they go away again.
    let f = find(&ed, "Forløb, trin 1");
    let before = texts(&ed);
    for i in 0..30 {
        assert!(ed.split((f, 3), 100.0 + i as f64 * 5000.0).ok);
    }
    assert!(ed.pages().pages.len() >= pages);
    for _ in 0..30 {
        assert!(ed.undo().ok);
    }
    assert_eq!(texts(&ed), before);

    // The wrapped pictures.
    let mut ed = open(&corpus_file("wrapped-images-text-beside.odt"));
    let imgs: usize = ed.pages().pages.iter().map(|p| p.images.len()).sum();
    assert_eq!(imgs, 3);
    let beside: Vec<usize> = ed
        .input()
        .paras()
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.images.is_empty())
        .map(|(i, _)| i)
        .collect();
    assert_eq!(beside.len(), 3);
    for &f in &beside {
        let before = texts(&ed);
        assert!(ed.insert((f, 5), "billede ", 0.0).ok);
        assert!(ed.split((f, 20), 1.0).ok);
        assert!(ed.insert((f + 1, 3), "tekst", 2.0).ok);
        for _ in 0..8 {
            if texts(&ed) == before {
                break;
            }
            assert!(ed.undo().ok);
        }
        assert_eq!(texts(&ed), before);
    }
    // The first picture's paragraph is set beside it: its lines stop
    // before the picture.
    let page = &ed.pages().pages[0];
    let pic = &page.images[0];
    assert!(
        page.lines
            .iter()
            .any(|l| l.para == beside[0] && *l.carets.last().unwrap() <= pic.x),
        "text beside the picture"
    );
}

/// A paragraph with hidden text (a style with `text:display="none"`) stays
/// in the file untouched, is held like an opaque paragraph (the editor won't
/// change it, so the caret never enters it) and has no lines.
#[test]
fn hidden_paragraphs_are_kept_untouched_and_locked() {
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    let ns = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0""#;
    let hidden = r#"<text:p text:style-name="Hid">Skjult tekst</text:p>"#;
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {ns} office:version="1.3"><office:automatic-styles><style:style style:name="Hid" style:family="paragraph"><style:text-properties text:display="none"/></style:style></office:automatic-styles><office:body><office:text><text:p>Første</text:p>{hidden}<text:p>Tredje</text:p></office:text></office:body></office:document-content>"#
    );
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    w.start_file("mimetype", stored).unwrap();
    w.write_all(b"application/vnd.oasis.opendocument.text")
        .unwrap();
    w.start_file("content.xml", SimpleFileOptions::default())
        .unwrap();
    w.write_all(content.as_bytes()).unwrap();
    w.start_file("META-INF/manifest.xml", SimpleFileOptions::default())
        .unwrap();
    w.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.4"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/></manifest:manifest>"#).unwrap();
    let bytes = w.finish().unwrap().into_inner();

    let mut ed = open(&bytes);
    assert_eq!(texts(&ed), ["Første", "Skjult tekst", "Tredje"]);
    assert!(ed.input().paras()[1].hidden);
    assert!(!ed.editable(1) && ed.editable(0) && ed.editable(2));
    // No lines for it; the others are laid out one after the other.
    let ys: Vec<(usize, f32)> = ed.pages().pages[0]
        .lines
        .iter()
        .map(|l| (l.para, l.y))
        .collect();
    assert_eq!(ys.iter().map(|(p, _)| *p).collect::<Vec<_>>(), [0, 2]);
    // Edits around it leave it as it was, byte for byte.
    ed.insert((2, 0), "Ny ", 0.0);
    let s = ed.save().unwrap();
    assert!(
        s.content_xml.contains(hidden),
        "the hidden paragraph is kept as it was: {}",
        s.content_xml
    );
    let back = open(&s.bytes);
    assert_eq!(texts(&back), ["Første", "Skjult tekst", "Ny Tredje"]);
    assert!(back.input().paras()[1].hidden);
    // Replace all skips it: it can't be edited, and stays as it was.
    let mut ed = back;
    let r = ed.replace_all(&[((1, 0), (1, 5)), ((2, 3), (2, 9))], "X", 9000.0);
    assert!(r.outcome.ok, "{:?}", r.outcome.error);
    assert_eq!((r.replaced, r.skipped), (1, 1));
    assert_eq!(texts(&ed), ["Første", "Skjult tekst", "Ny X"]);
    let s = ed.save().unwrap();
    assert!(s.content_xml.contains(hidden), "{}", s.content_xml);
}

/// Every occurrence of `word` in the document, as ranges in characters.
fn occurrences(ed: &Editor, word: &str) -> Vec<(Pos, Pos)> {
    let n = word.chars().count();
    let mut out = Vec::new();
    for (f, p) in ed.input().paras().iter().enumerate() {
        let chars: Vec<char> = p.text.chars().collect();
        let w: Vec<char> = word.chars().collect();
        let mut i = 0;
        while i + n <= chars.len() {
            if chars[i..i + n] == w[..] {
                out.push(((f, i), (f, i + n)));
                i += n;
            } else {
                i += 1;
            }
        }
    }
    out
}

/// The most common word of at least four letters, and how often it comes.
fn common_word(ed: &Editor) -> String {
    let mut counts: std::collections::HashMap<String, usize> = Default::default();
    for p in ed.input().paras() {
        for w in p.text.split(|c: char| !c.is_alphabetic()) {
            if w.chars().count() >= 4 {
                *counts.entry(w.to_owned()).or_default() += 1;
            }
        }
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.swap_remove(0).0
}

/// Replace all is one undo step, one derivation, equal to a fresh one;
/// saving keeps what it didn't touch and reopening shows the new text.
#[test]
fn replace_all_is_one_undo_step_and_saves() {
    let mut ed = open(&letter());
    let original = texts(&ed);
    let word = common_word(&ed);
    let ranges = occurrences(&ed, &word);
    assert!(ranges.len() > 2, "{word}: {}", ranges.len());
    let (full, _) = ed.derivations();
    // A typing step first: it must stay its own step.
    ed.insert((0, 0), "x", 0.0);
    let typed = texts(&ed);
    let want: Vec<String> = typed.iter().map(|t| t.replace(&word, "ÆØÅ æøå")).collect();
    let r = ed.replace_all(&ranges, "ÆØÅ æøå", 5000.0);
    assert!(r.outcome.ok, "{:?}", r.outcome.error);
    assert_eq!((r.replaced, r.skipped), (ranges.len(), 0));
    assert_eq!(texts(&ed), want);
    assert_eq!(ed.derivations().1, full, "no full derivation");
    #[cfg(debug_assertions)]
    ed.check_derived().unwrap();
    let back = save_and_reopen(&mut ed);
    assert_eq!(texts(&back), want);
    assert_eq!(back.map_mismatches(), 0);
    assert!(ed.undo().ok);
    assert_eq!(texts(&ed), typed, "one undo puts every one back");
    #[cfg(debug_assertions)]
    ed.check_derived().unwrap();
    assert!(ed.redo().ok);
    assert_eq!(texts(&ed), want);
    assert!(ed.undo().ok && ed.undo().ok);
    assert_eq!(texts(&ed), original);
    // An empty replacement deletes.
    let r = ed.replace_all(&ranges, "", 9000.0);
    assert!(r.outcome.ok);
    assert_eq!(
        texts(&ed),
        original
            .iter()
            .map(|t| t.replace(&word, ""))
            .collect::<Vec<_>>()
    );
    // Overlapping and cross-paragraph ranges are skipped, not applied.
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let r = ed.replace_all(
        &[
            ((flat, 0), (flat, 4)),
            ((flat, 2), (flat, 6)),
            ((flat, 0), (flat + 1, 1)),
        ],
        "Q",
        0.0,
    );
    assert_eq!((r.replaced, r.skipped), (1, 2));
    assert!(texts(&ed)[flat].starts_with('Q'));
    assert!(
        !ed.replace_all(&[((flat, 1), (flat, 1))], "Q", 1.0)
            .outcome
            .ok
    );
    assert!(
        !ed.replace_all(&[((flat, 1), (flat, 3))], "a\nb", 1.0)
            .outcome
            .ok
    );
}

/// A replacement takes the formatting of the first character it replaces.
#[test]
fn replace_all_keeps_the_first_characters_formatting() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    ed.format((flat, 0), (flat, 4), CharProp::Bold, true, 0.0);
    ed.format((flat, 10), (flat, 14), CharProp::Italic, true, 10.0);
    let r = ed.replace_all(
        &[((flat, 0), (flat, 4)), ((flat, 10), (flat, 14))],
        "længere ord",
        100.0,
    );
    assert!(r.outcome.ok, "{:?}", r.outcome.error);
    assert_eq!(r.replaced, 2);
    let n = "længere ord".chars().count();
    assert!(ed.has((flat, 0), (flat, n), CharProp::Bold), "bold stays");
    assert!(!ed.has((flat, 0), (flat, n), CharProp::Italic));
    let s = n + 6;
    assert!(ed.has((flat, s), (flat, s + n), CharProp::Italic));
    assert!(!ed.has((flat, s), (flat, s + n), CharProp::Bold));
    // A one-character match too, and the formatting survives a save.
    ed.format((flat, 40), (flat, 41), CharProp::Bold, true, 200.0);
    let r = ed.replace_all(&[((flat, 40), (flat, 41))], "ABC", 300.0);
    assert!(r.outcome.ok);
    assert!(ed.has((flat, 40), (flat, 43), CharProp::Bold));
    assert!(!ed.has((flat, 43), (flat, 44), CharProp::Bold));
    let back = save_and_reopen(&mut ed);
    assert!(back.has((flat, 0), (flat, n), CharProp::Bold));
    assert!(back.has((flat, 40), (flat, 43), CharProp::Bold));
}

/// A link stays on what replaces its first character.
#[test]
fn replace_all_keeps_a_link() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    let (pid, _) = ed.para_at(flat).unwrap();
    assert!(
        ed.crdt
            .mark(&pid, 0, 6, "link", Some("https://example.dk/"))
    );
    ed.crdt.commit();
    ed.rederive(flat);
    let r = ed.replace_all(&[((flat, 0), (flat, 3))], "xyz", 0.0);
    assert!(r.outcome.ok, "{:?}", r.outcome.error);
    let lp = ed.crdt.para(&pid).unwrap();
    for at in [0, 2, 3, 5] {
        assert_eq!(
            lp.link_at(at).as_deref(),
            Some("https://example.dk/"),
            "{at}"
        );
    }
    assert_eq!(lp.link_at(6), None, "the link ends where it did");
    assert!(lp.text().starts_with("xyz"));
}

/// Matches in table cells are replaced like those in the body.
#[test]
fn replace_all_works_in_table_cells() {
    let mut ed = sample("tables-widths-merged.odt");
    let cell = cell_flat(&ed, 0, 0);
    ed.insert((cell, 0), "abc abc", 100.0);
    let r = ed.replace_all(
        &[((cell, 0), (cell, 3)), ((cell, 4), (cell, 7))],
        "xy",
        200.0,
    );
    assert!(r.outcome.ok, "{:?}", r.outcome.error);
    assert!(texts(&ed)[cell].starts_with("xy xy"));
    #[cfg(debug_assertions)]
    ed.check_derived().unwrap();
    assert!(ed.undo().ok);
    assert!(texts(&ed)[cell].starts_with("abc abc"));
}

mod lang;
mod limits;

mod paste;

mod pictures;

mod notes;
mod pages;

mod captions;
mod chip;
mod collab;
mod datetime;
mod find;
mod floats;
mod links;
mod parafmt;
mod xref;
mod floats_support {
    pub(super) use super::floats::{all_images, fake_png};
}
mod boxes;
mod crop;
mod textbox;
mod toc;

/// The letter with its footer style's `fo:min-height` and `fo:margin-top`
/// replaced (centimetres).
fn letter_with_footer(min_height: &str, margin_top: &str) -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    use zip::write::SimpleFileOptions;
    let mut r = zip::ZipArchive::new(Cursor::new(letter())).unwrap();
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for k in 0..r.len() {
        let mut f = r.by_index(k).unwrap();
        let name = f.name().unwrap().to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name == "styles.xml" {
            let s = String::from_utf8(data).unwrap();
            let old = r#"<style:footer-style><style:header-footer-properties fo:min-height="0.499cm" fo:margin-left="0cm" fo:margin-right="0cm" fo:margin-top="0cm"/>"#;
            assert!(s.contains(old), "the letter's footer style changed");
            let new = old.replace("0.499cm", min_height).replace(
                r#"margin-top="0cm""#,
                &format!(r#"margin-top="{margin_top}""#),
            );
            data = s.replace(old, &new).into_bytes();
        }
        let o = SimpleFileOptions::default().compression_method(if name == "mimetype" {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        });
        w.start_file(name, o).unwrap();
        w.write_all(&data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// The footnote area stands directly above the footer (LibreOffice: the
/// note's text ends at the footer's top; the footer style's `fo:margin-top`
/// is the space between them and `fo:min-height` the least the footer takes),
/// and the footer ends at the bottom margin. Positions are LibreOffice's PDF
/// of the same files (`pdftotext -bbox`, points), which are glyph boxes: they
/// agree with the line boxes to within a point (the footer text sits a few tenths lower in LibreOffice).
#[test]
fn the_footnote_area_stands_above_the_footer() {
    const BOTTOM_MARGIN: f32 = 56.692_91;
    // (min-height cm, margin-top cm, LibreOffice: note text bottom, footer text top)
    let cases = [
        ("0.499cm", "0cm", 771.01, 771.56),
        ("0.499cm", "0.5cm", 757.21, 771.91),
        ("1.5cm", "0cm", 742.66, 743.21),
    ];
    for (min, gap, lo_note_bottom, lo_footer_top) in cases {
        let ed = open(&letter_with_footer(min, gap));
        let page = &ed.pages().pages[0];
        let bottom = |f: &skriv_layout::Furniture| {
            f.lines
                .iter()
                .map(|l| l.y + l.height)
                .fold(f32::MIN, f32::max)
        };
        let note_bottom = bottom(&page.notes);
        let footer = page
            .furniture
            .lines
            .iter()
            .find(|l| l.y > 400.0)
            .expect("a footer line");
        let (footer_top, footer_bottom) = (footer.y, footer.y + footer.height);
        let label = format!("min {min}, margin-top {gap}");
        assert!(
            note_bottom <= footer_top + 0.01,
            "{label}: notes {note_bottom} over footer {footer_top}"
        );
        assert!(
            (note_bottom - lo_note_bottom).abs() < 0.5 && (footer_top - lo_footer_top).abs() < 1.0,
            "{label}: notes end {note_bottom} (LibreOffice {lo_note_bottom}), footer starts {footer_top} ({lo_footer_top})"
        );
        let area = page
            .furniture
            .lines
            .iter()
            .map(|l| l.y)
            .fold(f32::MAX, f32::min);
        assert!(
            area > 0.0 && footer_bottom <= page.height - BOTTOM_MARGIN + 0.5,
            "{label}: footer ends {footer_bottom}"
        );
        // The rule is above the first note line, and the body text above the rule.
        let rule = page.notes.rule.as_ref().expect("the rule");
        let first_note = page
            .notes
            .lines
            .iter()
            .map(|l| l.y)
            .fold(f32::MAX, f32::min);
        assert!(
            rule.y + rule.h <= first_note + 0.01,
            "{label}: rule {rule:?} under the note at {first_note}"
        );
        let body_bottom = page
            .lines
            .iter()
            .map(|l| l.y + l.height)
            .fold(f32::MIN, f32::max);
        assert!(
            body_bottom <= rule.y + 0.01,
            "{label}: body ends {body_bottom}, rule at {}",
            rule.y
        );
    }
}
