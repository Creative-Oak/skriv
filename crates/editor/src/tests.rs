// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::path::PathBuf;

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
