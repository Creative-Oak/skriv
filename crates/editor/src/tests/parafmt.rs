// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Paragraph layout controls: line spacing, indents, spacing, tab stops,
//! page breaks, tabs, keeps, superscript and subscript.

use skriv_layout::input::{LineHeight, Script, TabKind};

use super::*;

const PT: f32 = 72.0 / 2.54;

fn change(json: &str) -> ParaChange {
    serde_json::from_str(json).unwrap()
}

fn style(ed: &Editor, flat: usize) -> skriv_layout::input::ParaStyle {
    ed.input().all_paras()[flat].style.clone()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn line_spacing_is_set_removed_undone_and_saved() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let want = [
        ("percent", 115.0, LineHeight::Proportional(1.15)),
        ("percent", 200.0, LineHeight::Proportional(2.0)),
        ("exact", 18.0, LineHeight::Exact(18.0)),
        ("atleast", 20.0, LineHeight::AtLeast(20.0)),
    ];
    for (i, (kind, value, lh)) in want.into_iter().enumerate() {
        let c = ParaChange {
            line: Some(Some(LineSpec {
                kind: kind.into(),
                value,
            })),
            ..ParaChange::default()
        };
        let out = ed.set_paragraph(f, f, &c, i as f64 * 5000.0);
        assert!(out.ok, "{kind}: {:?}", out.error);
        assert_eq!(style(&ed, f).line_height, lh, "{kind} {value}");
        let v = ed.para_values(f);
        assert_eq!((v.line_kind, v.line_value), (kind, value));
        let back = save_and_reopen(&mut ed);
        assert_eq!(style(&back, f).line_height, lh, "{kind} reopened");
    }
    // Back to the style's: removed.
    let c = change(r#"{"line": null}"#);
    assert!(ed.set_paragraph(f, f, &c, 30000.0).ok);
    let reset = style(&ed, f).line_height;
    assert_ne!(reset, LineHeight::AtLeast(20.0));
    // Undone: the last setting is back.
    ed.undo();
    assert_eq!(style(&ed, f).line_height, LineHeight::AtLeast(20.0));
    ed.redo();
    assert_eq!(style(&ed, f).line_height, reset);
}

#[test]
fn line_spacing_over_several_paragraphs_is_one_undo_step() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let before: Vec<_> = (f..=f + 2).map(|i| style(&ed, i).line_height).collect();
    let c = change(r#"{"line": {"kind": "percent", "value": 150}}"#);
    assert!(ed.set_paragraph(f, f + 2, &c, 0.0).ok);
    for i in f..=f + 2 {
        assert_eq!(style(&ed, i).line_height, LineHeight::Proportional(1.5));
    }
    ed.undo();
    let after: Vec<_> = (f..=f + 2).map(|i| style(&ed, i).line_height).collect();
    assert_eq!(before, after);
}

#[test]
fn indents_are_set_removed_undone_and_saved() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let c = change(r#"{"left": 2, "right": 1.5, "first": 1}"#);
    assert!(ed.set_paragraph(f, f, &c, 0.0).ok);
    let s = style(&ed, f);
    assert!(near(s.indent_left, 2.0 * PT), "{}", s.indent_left);
    assert!(near(s.indent_right, 1.5 * PT));
    assert!(near(s.first_line, PT));
    let v = ed.para_values(f);
    assert_eq!((v.left, v.right, v.first), (2.0, 1.5, 1.0));
    // A hanging indent: the first line comes out.
    assert!(
        ed.set_paragraph(f, f, &change(r#"{"left": 3, "first": -1.5}"#), 5000.0)
            .ok
    );
    let s = style(&ed, f);
    assert!(near(s.indent_left, 3.0 * PT) && near(s.first_line, -1.5 * PT));
    let back = save_and_reopen(&mut ed);
    let s = style(&back, f);
    assert!(near(s.indent_left, 3.0 * PT) && near(s.first_line, -1.5 * PT));
    assert!(near(s.indent_right, 1.5 * PT));
    // Removed: the style's values show again.
    let plain = style(&open(&letter()), f);
    assert!(
        ed.set_paragraph(
            f,
            f,
            &change(r#"{"left": null, "right": null, "first": null}"#),
            9000.0
        )
        .ok
    );
    let s = style(&ed, f);
    assert_eq!(
        (s.indent_left, s.indent_right, s.first_line),
        (plain.indent_left, plain.indent_right, plain.first_line)
    );
    // Undone: the hanging indent returns.
    ed.undo();
    assert!(near(style(&ed, f).first_line, -1.5 * PT));
}

#[test]
fn increase_and_decrease_indent_step_by_1_25_cm() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let start = ed.para_values(f).left;
    assert!(ed.change_indent(f, f, 1.25, 0.0).ok);
    assert!(ed.change_indent(f, f, 1.25, 5000.0).ok);
    assert!((ed.para_values(f).left - (start + 2.5)).abs() < 0.01);
    assert!(ed.change_indent(f, f, -1.25, 9000.0).ok);
    assert!((ed.para_values(f).left - (start + 1.25)).abs() < 0.01);
    // Never below nothing.
    assert!(ed.change_indent(f, f, -50.0, 12000.0).ok);
    assert_eq!(ed.para_values(f).left, 0.0);
    assert!(!ed.change_indent(f, f, f64::NAN, 15000.0).ok);
    assert!(!ed.change_indent(f, f, 1e9, 15000.0).ok);
}

#[test]
fn spacing_before_and_after_is_set_toggled_and_saved() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(
        ed.set_paragraph(f, f, &change(r#"{"before": 0.5, "after": 1}"#), 0.0)
            .ok
    );
    let s = style(&ed, f);
    assert!(near(s.space_before, 0.5 * PT) && near(s.space_after, PT));
    let back = save_and_reopen(&mut ed);
    let s = style(&back, f);
    assert!(near(s.space_before, 0.5 * PT) && near(s.space_after, PT));
    // The quick toggles: take away what is there, add 12 pt where nothing is.
    assert!(ed.toggle_space(f, f, true, 5000.0).ok);
    assert_eq!(style(&ed, f).space_before, 0.0);
    assert!(ed.toggle_space(f, f, true, 9000.0).ok);
    assert!(near(style(&ed, f).space_before, 12.0));
    assert!(ed.toggle_space(f, f, false, 12000.0).ok);
    assert_eq!(style(&ed, f).space_after, 0.0);
    ed.undo();
    assert!(near(style(&ed, f).space_after, PT));
}

#[test]
fn nonsense_paragraph_changes_are_refused() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let before = layout_view(&ed);
    for bad in [
        r#"{"left": 1e9}"#,
        r#"{"right": -200}"#,
        r#"{"before": -1}"#,
        r#"{"after": 1000}"#,
        r#"{"line": {"kind": "percent", "value": 5}}"#,
        r#"{"line": {"kind": "percent", "value": 9000}}"#,
        r#"{"line": {"kind": "wide", "value": 100}}"#,
        r#"{"line": {"kind": "exact", "value": 0}}"#,
        r#"{}"#,
    ] {
        let out = ed.set_paragraph(f, f, &change(bad), 0.0);
        assert!(!out.ok, "{bad} was accepted");
    }
    // The wasm layer refuses what isn't a ParaChange at all.
    assert!(serde_json::from_str::<ParaChange>(r#"{"leftt": 1}"#).is_err());
    assert!(!ed.set_tab_stop(f, f, f64::NAN, "left", 0.0).ok);
    assert!(!ed.set_tab_stop(f, f, -1.0, "left", 0.0).ok);
    assert!(!ed.set_tab_stop(f, f, 1e6, "left", 0.0).ok);
    assert!(!ed.set_tab_stop(f, f, 3.0, "sideways", 0.0).ok);
    assert_eq!(before, layout_view(&ed));
}

#[test]
fn tab_stops_are_set_cleared_undone_and_saved() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(ed.para_values(f).tabs.is_empty());
    assert!(ed.set_tab_stop(f, f, 4.0, "left", 0.0).ok);
    assert!(ed.set_tab_stop(f, f, 8.5, "right", 5000.0).ok);
    assert!(ed.set_tab_stop(f, f, 6.0, "center", 9000.0).ok);
    assert!(ed.set_tab_stop(f, f, 10.0, "decimal", 12000.0).ok);
    let stops = style(&ed, f).tab_stops;
    let got: Vec<(f32, TabKind)> = stops.iter().map(|t| (t.pos, t.kind)).collect();
    assert_eq!(got.len(), 4);
    assert!(near(got[0].0, 4.0 * PT) && got[0].1 == TabKind::Left);
    assert!(near(got[1].0, 6.0 * PT) && got[1].1 == TabKind::Center);
    assert!(near(got[2].0, 8.5 * PT) && got[2].1 == TabKind::Right);
    assert!(near(got[3].0, 10.0 * PT) && got[3].1 == TabKind::Decimal);
    // The same place again replaces the stop.
    assert!(ed.set_tab_stop(f, f, 4.0, "right", 15000.0).ok);
    let v = ed.para_values(f);
    assert_eq!(v.tabs.len(), 4);
    assert_eq!((v.tabs[0].pos, v.tabs[0].kind), (4.0, "right"));
    // Saved and reopened, and in the file as `style:tab-stop`.
    let saved = ed.save().unwrap();
    assert!(saved.content_xml.contains("<style:tab-stops>"));
    assert!(saved.content_xml.contains("style:type=\"char\""));
    let mut back = save_and_reopen(&mut ed);
    assert_eq!(back.para_values(f).tabs.len(), 4);
    assert_eq!(back.para_values(f).tabs[1].kind, "center");
    // Cleared one at a time, then all; undone.
    assert!(back.clear_tab_stop(f, f, 6.0, 20000.0).ok);
    assert_eq!(back.para_values(f).tabs.len(), 3);
    assert!(!back.clear_tab_stop(f, f, 6.0, 25000.0).ok, "already gone");
    assert!(back.clear_tab_stops(f, f, 30000.0).ok);
    assert!(back.para_values(f).tabs.is_empty());
    back.undo();
    assert_eq!(back.para_values(f).tabs.len(), 3);
    // Cleared all and saved: the paragraph has none on reopening.
    assert!(back.clear_tab_stops(f, f, 40000.0).ok);
    let again = save_and_reopen(&mut back);
    assert!(again.para_values(f).tabs.is_empty());
}

#[test]
fn tab_stops_over_several_paragraphs_are_one_undo_step() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(ed.set_tab_stop(f, f + 1, 5.0, "left", 0.0).ok);
    assert_eq!(ed.para_values(f).tabs.len(), 1);
    assert_eq!(ed.para_values(f + 1).tabs.len(), 1);
    ed.undo();
    assert!(ed.para_values(f).tabs.is_empty());
    assert!(ed.para_values(f + 1).tabs.is_empty());
}

#[test]
fn a_tab_in_text_is_a_tab_character_and_follows_the_stops() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    // "Name<tab>Value" at the start of a paragraph with one stop at 6 cm.
    assert!(ed.insert((f, 0), "Navn", 0.0).ok);
    assert!(ed.insert_tab((f, 4), 1000.0).ok);
    assert!(ed.insert((f, 5), "Værdi", 2000.0).ok);
    let p = &ed.input().all_paras()[f];
    assert!(p.text.starts_with("Navn Værdi"), "{:?}", p.text);
    assert_eq!(p.tabs, vec![4]);
    assert!(ed.set_tab_stop(f, f, 6.0, "left", 5000.0).ok);
    let line = &ed.pages().pages[ed
        .pages()
        .pages
        .iter()
        .position(|pg| pg.lines.iter().any(|l| l.para == f))
        .unwrap()]
    .lines
    .iter()
    .find(|l| l.para == f)
    .unwrap()
    .clone();
    // Text after the tab starts at the stop (6 cm from the left indent; the
    // carets are page coordinates, so the body's left edge is taken off).
    let indent = style(&ed, f).indent_left;
    let first = style(&ed, f).first_line;
    let left_edge = line.carets[0] - indent - first;
    let x_after = line.carets[5];
    assert!(
        near(x_after, left_edge + indent + 6.0 * PT),
        "caret after the tab at {x_after}, wanted {}",
        left_edge + indent + 6.0 * PT
    );
    // The tab is a run of its own, so what follows is drawn at the stop.
    assert!(line.runs.iter().any(|r| near(r.x, x_after)));
    // In the file as `text:tab`, and back.
    let saved = ed.save().unwrap();
    assert!(saved.content_xml.contains("<text:tab/>"));
    let back = save_and_reopen(&mut ed);
    assert_eq!(back.input().all_paras()[f].tabs, vec![4]);
    // Undone with the typing.
    ed.undo();
    ed.undo();
    ed.undo();
}

#[test]
fn a_page_break_starts_a_new_paragraph_on_a_new_page() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let paras = ed.input().all_paras().len();
    let pages = ed.pages().pages.len();
    let out = ed.insert_page_break((f, 10), 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(ed.input().all_paras().len(), paras + 1);
    assert!(style(&ed, f + 1).page_break_before);
    assert!(!style(&ed, f).page_break_before);
    assert_eq!(out.caret, (f + 1, 0));
    assert!(ed.pages().pages.len() > pages);
    // The new page starts with the new paragraph.
    let back = save_and_reopen(&mut ed);
    assert!(style(&back, f + 1).page_break_before);
    let saved = ed.save().unwrap();
    assert!(saved.content_xml.contains("fo:break-before=\"page\""));
    // One undo step.
    ed.undo();
    assert_eq!(ed.input().all_paras().len(), paras);
    assert!(!style(&ed, f).page_break_before);
    // At the start of a paragraph, it is the paragraph that starts the page.
    assert!(ed.insert_page_break((f, 0), 5000.0).ok);
    assert_eq!(ed.input().all_paras().len(), paras);
    assert!(style(&ed, f).page_break_before);
    // The "break before" can be taken away again.
    assert!(
        ed.set_paragraph(f, f, &change(r#"{"page_break": null}"#), 9000.0)
            .ok
    );
    assert!(!style(&ed, f).page_break_before);
}

#[test]
fn a_page_break_is_refused_in_a_table() {
    let mut ed = open(&letter());
    let f = (0..ed.input().all_paras().len()).find(|f| ed.place(*f).is_some());
    if let Some(f) = f {
        assert!(!ed.insert_page_break((f, 0), 0.0).ok);
    }
}

#[test]
fn keep_with_next_and_keep_lines_together_are_set_and_saved() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(
        ed.set_paragraph(
            f,
            f,
            &change(r#"{"keep_next": true, "keep_together": true}"#),
            0.0
        )
        .ok
    );
    let s = style(&ed, f);
    assert!(s.keep_with_next && s.orphans == 255);
    let back = save_and_reopen(&mut ed);
    let s = style(&back, f);
    assert!(s.keep_with_next && s.orphans == 255);
    assert!(
        ed.set_paragraph(f, f, &change(r#"{"keep_next": false}"#), 5000.0)
            .ok
    );
    assert!(!style(&ed, f).keep_with_next);
    ed.undo();
    assert!(style(&ed, f).keep_with_next);
}

#[test]
fn superscript_and_subscript_are_set_removed_undone_and_saved() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    assert!(!ed.has((f, 0), (f, 4), CharProp::Superscript));
    assert!(
        ed.format((f, 0), (f, 4), CharProp::Superscript, true, 0.0)
            .ok
    );
    assert!(ed.has((f, 0), (f, 4), CharProp::Superscript));
    assert!(!ed.has((f, 0), (f, 4), CharProp::Subscript));
    assert!(ed.char_values((f, 0), (f, 4)).superscript);
    let span = &ed.input().all_paras()[f].spans[0];
    assert!(matches!(span.script, Script::Shift { raise, scale } if raise > 0.0 && scale < 1.0));
    // As LibreOffice writes it.
    let saved = ed.save().unwrap();
    assert!(
        saved
            .content_xml
            .contains("style:text-position=\"super 58%\"")
    );
    let mut back = save_and_reopen(&mut ed);
    assert!(back.has((f, 0), (f, 4), CharProp::Superscript));
    // Subscript replaces it; the neighbours are untouched.
    assert!(
        back.format((f, 0), (f, 4), CharProp::Subscript, true, 5000.0)
            .ok
    );
    assert!(back.has((f, 0), (f, 4), CharProp::Subscript));
    assert!(!back.has((f, 0), (f, 4), CharProp::Superscript));
    assert!(!back.has((f, 4), (f, 8), CharProp::Subscript));
    assert!(back.save().unwrap().content_xml.contains("sub 58%"));
    // Off removes it; undone, it comes back.
    assert!(
        back.format((f, 0), (f, 4), CharProp::Subscript, false, 9000.0)
            .ok
    );
    assert!(!back.has((f, 0), (f, 4), CharProp::Subscript));
    back.undo();
    assert!(back.has((f, 0), (f, 4), CharProp::Subscript));
    // Typing with superscript chosen at the caret.
    assert!(
        ed.insert_formatted(
            (f, 10),
            "2",
            &[CharSet::Flag(CharProp::Superscript, true)],
            20000.0
        )
        .ok
    );
    assert!(ed.has((f, 10), (f, 11), CharProp::Superscript));
    assert!(!ed.has((f, 11), (f, 12), CharProp::Superscript));
    // Over several paragraphs as one undo step.
    assert!(
        ed.format((f, 0), (f + 1, 5), CharProp::Subscript, true, 30000.0)
            .ok
    );
    assert!(ed.has((f, 0), (f + 1, 5), CharProp::Subscript));
    ed.undo();
    assert!(!ed.has((f, 12), (f + 1, 5), CharProp::Subscript));
}

#[test]
fn paragraph_properties_survive_a_round_trip_together() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let c = change(
        r#"{"left": 1.5, "right": 0.5, "first": 1, "before": 0.2, "after": 0.4,
            "line": {"kind": "percent", "value": 150}, "keep_next": true}"#,
    );
    assert!(ed.set_paragraph(f, f, &c, 0.0).ok);
    assert!(ed.set_tab_stop(f, f, 7.0, "right", 5000.0).ok);
    let first = save_and_reopen(&mut ed);
    assert_eq!(layout_view(&ed)[f], layout_view(&first)[f]);
    // And again: saving what was reopened changes nothing.
    let mut first = first;
    let second = save_and_reopen(&mut first);
    assert_eq!(layout_view(&first)[f], layout_view(&second)[f]);
}

#[test]
fn the_whole_list_of_tab_stops_is_set_in_one_step() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let c = change(
        r#"{"left": 1, "tabs": [{"pos": 9, "kind": "right"}, {"pos": 3, "kind": "left"}, {"pos": 3.001, "kind": "center"}]}"#,
    );
    assert!(ed.set_paragraph(f, f, &c, 0.0).ok);
    let v = ed.para_values(f);
    assert_eq!(v.tabs.len(), 2, "{:?}", v.tabs);
    assert_eq!((v.tabs[0].pos, v.tabs[1].kind), (3.0, "right"));
    assert_eq!(v.left, 1.0);
    ed.undo();
    assert!(ed.para_values(f).tabs.is_empty());
    assert_eq!(ed.para_values(f).left, 0.0);
    assert!(
        ed.set_paragraph(
            f,
            f,
            &change(r#"{"tabs": [{"pos": 3, "kind": "left"}]}"#),
            5000.0
        )
        .ok
    );
    assert!(
        ed.set_paragraph(f, f, &change(r#"{"tabs": []}"#), 9000.0)
            .ok
    );
    assert!(ed.para_values(f).tabs.is_empty());
    for bad in [
        r#"{"tabs": [{"pos": -1, "kind": "left"}]}"#,
        r#"{"tabs": [{"pos": 1, "kind": "zigzag"}]}"#,
        r#"{"tabs": [{"pos": 1e9, "kind": "left"}]}"#,
    ] {
        assert!(!ed.set_paragraph(f, f, &change(bad), 12000.0).ok, "{bad}");
    }
}
