// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The clipboard: copying a selection as blocks, pasting blocks.

use super::*;

fn run(text: &str) -> PasteRun {
    PasteRun {
        text: text.into(),
        ..PasteRun::default()
    }
}

fn bold(text: &str) -> PasteRun {
    PasteRun {
        b: true,
        ..run(text)
    }
}

fn para(runs: Vec<PasteRun>) -> PasteBlock {
    PasteBlock {
        runs,
        ..PasteBlock::default()
    }
}

fn heading(level: u8, text: &str) -> PasteBlock {
    PasteBlock {
        heading: Some(level),
        ..para(vec![run(text)])
    }
}

fn item(text: &str, ordered: bool, level: usize) -> PasteBlock {
    PasteBlock {
        list: Some(PasteList { ordered, level }),
        ..para(vec![run(text)])
    }
}

fn text_of(b: &PasteBlock) -> String {
    b.runs.iter().map(|r| r.text.as_str()).collect()
}

/// Everything a paste can change, per paragraph: text, heading, label.
fn shape(ed: &Editor) -> Vec<String> {
    ed.input()
        .paras()
        .iter()
        .map(|p| format!("{}|{:?}|{:?}", p.text, p.style.heading, p.style.label))
        .collect()
}

#[test]
fn a_formatted_paste_is_one_undo_step_and_survives_saving() {
    let mut ed = open(&letter());
    ed.set_verify(true);
    let flat = long_para(&ed, 60);
    let before = shape(&ed);
    let blocks = vec![
        para(vec![run("Først "), bold("fed")]),
        heading(1, "Overskrift"),
        item("punkt et", false, 0),
        item("punkt to", false, 1),
        item("punkt tre", false, 0),
        para(vec![run("sidst")]),
    ];
    let out = ed.paste_blocks((flat, 10), (flat, 10), &blocks, 0.0);
    assert!(out.ok, "{:?}", out.error);
    ed.check_derived().unwrap();
    let t = texts(&ed);
    assert!(t[flat].ends_with("Først fed"), "{:?}", t[flat]);
    assert_eq!(t[flat + 1], "Overskrift");
    assert_eq!(ed.input().paras()[flat + 1].style.heading, Some(1));
    assert_eq!(t[flat + 2], "punkt et");
    assert!(ed.list_kind(flat + 2).is_some());
    assert!(ed.list_kind(flat + 3).is_some());
    assert!(t[flat + 5].starts_with("sidst"), "{:?}", t[flat + 5]);
    let n = t[flat].chars().count();
    assert!(ed.has((flat, n - 3), (flat, n), CharProp::Bold));
    assert!(!ed.has((flat, 10), (flat, 15), CharProp::Bold));
    assert_eq!(out.caret, (flat + 5, 5), "the caret is after the paste");

    let re = save_and_reopen(&mut ed);
    assert_eq!(shape(&re), shape(&ed));
    assert!(re.has((flat, n - 3), (flat, n), CharProp::Bold));
    assert!(re.list_kind(flat + 2).is_some());
    assert!(re.list_kind(flat + 3).is_some());
    re.check_derived().unwrap();

    // One undo takes all of it away; redo brings it back.
    assert!(ed.undo().ok);
    assert_eq!(shape(&ed), before);
    ed.check_derived().unwrap();
    assert!(ed.redo().ok);
    assert_eq!(texts(&ed)[flat + 1], "Overskrift");
}

/// Headings, bold runs and paragraphs (no new list style) are spliced in:
/// no full derive. So are items of a kind the document already has.
#[test]
fn a_paste_is_incremental() {
    let mut ed = open(&letter());
    ed.set_verify(true);
    let flat = long_para(&ed, 60);
    let full = ed.derivations().1;
    let blocks: Vec<PasteBlock> = (0..20)
        .map(|i| {
            if i % 5 == 0 {
                heading(2, &format!("Rubrik {i}"))
            } else {
                para(vec![run("tekst "), bold("fed"), run(" og mere")])
            }
        })
        .collect();
    assert!(ed.paste_blocks((flat, 10), (flat, 10), &blocks, 0.0).ok);
    assert_eq!(ed.derivations().1, full, "no full derive");

    let mut ed = sample("lists-multilevel-numbering.odt");
    ed.set_verify(true);
    let flat = (0..ed.input().paras().len())
        .find(|f| ed.list_kind(*f) == Some(ListKind::Number))
        .expect("a numbered item");
    let full = ed.derivations().1;
    let blocks = [
        item("ét", true, 0),
        item("to", true, 1),
        para(vec![run("tre")]),
    ];
    assert!(ed.paste_blocks((flat, 0), (flat, 0), &blocks, 0.0).ok);
    assert_eq!(ed.derivations().1, full, "no full derive");
}

#[test]
fn a_paste_replaces_a_selection_across_paragraphs_in_one_step() {
    let mut ed = open(&letter());
    ed.set_verify(true);
    let flat = long_para(&ed, 40);
    let before = shape(&ed);
    let last = (flat + 2).min(ed.input().paras().len() - 1);
    assert!(
        (flat..=last).all(|f| ed.place(f).is_none()),
        "body paragraphs"
    );
    let out = ed.paste_blocks(
        (flat, 4),
        (last, 3),
        &[para(vec![run("ét")]), para(vec![bold("to")])],
        0.0,
    );
    assert!(out.ok, "{:?}", out.error);
    ed.check_derived().unwrap();
    let t = texts(&ed);
    assert!(t[flat].ends_with("ét"));
    assert!(t[flat + 1].starts_with("to"));
    assert!(ed.undo().ok, "the deletion and the paste are one step");
    assert_eq!(shape(&ed), before);
}

#[test]
fn pasting_in_a_list_item_makes_items_and_in_a_cell_makes_paragraphs() {
    let mut ed = sample("lists-multilevel-numbering.odt");
    ed.set_verify(true);
    let flat = ed
        .input()
        .paras()
        .iter()
        .position(|p| p.style.label.is_some() && p.text.chars().count() > 8)
        .expect("an item");
    let n = ed.input().paras().len();
    let out = ed.paste_blocks(
        (flat, 3),
        (flat, 3),
        &[
            para(vec![run("a")]),
            para(vec![run("b")]),
            para(vec![run("c")]),
        ],
        0.0,
    );
    assert!(out.ok, "{:?}", out.error);
    ed.check_derived().unwrap();
    assert_eq!(ed.input().paras().len(), n + 2);
    for f in flat..=flat + 2 {
        assert!(ed.input().paras()[f].style.label.is_some(), "item {f}");
    }
    let re = save_and_reopen(&mut ed);
    assert_eq!(shape(&re), shape(&ed));

    let mut ed = sample("tables-widths-merged.odt");
    ed.set_verify(true);
    let cell = cell_flat(&ed, 0, 0);
    let rows = vec![vec![vec![para(vec![run("x")])], vec![para(vec![run("y")])]]];
    let out = ed.paste_blocks(
        (cell, 0),
        (cell, 0),
        &[
            heading(2, "Rubrik"),
            item("punkt", false, 0),
            PasteBlock {
                table: Some(rows),
                ..PasteBlock::default()
            },
        ],
        0.0,
    );
    assert!(out.ok, "{:?}", out.error);
    ed.check_derived().unwrap();
    let t = texts(&ed);
    assert_eq!(&t[cell..cell + 2], ["Rubrik", "punkt"]);
    assert!(
        t[cell + 2].starts_with("x y"),
        "the last block joins what followed the caret"
    );
    assert_eq!(ed.input().paras()[cell].style.heading, Some(2));
    let re = save_and_reopen(&mut ed);
    assert_eq!(shape(&re), shape(&ed));
    assert!(ed.undo().ok);
    assert!(!texts(&ed).contains(&"Rubrik".to_owned()));
}

#[test]
fn a_pasted_table_has_its_content_and_survives_saving() {
    let mut ed = sample("styles-inheritance-and-direct-formatting.odt");
    ed.set_verify(true);
    let flat = (0..ed.input().paras().len())
        .find(|f| ed.editable(*f) && !ed.input().paras()[*f].text.is_empty())
        .unwrap();
    let before = shape(&ed);
    let cell = |s: &str| {
        vec![PasteBlock {
            runs: vec![bold(s)],
            ..PasteBlock::default()
        }]
    };
    let table = PasteBlock {
        table: Some(vec![vec![cell("A"), cell("B")], vec![cell("1"), cell("2")]]),
        ..PasteBlock::default()
    };
    let end = ed.para_len(flat);
    let out = ed.paste_blocks((flat, end), (flat, end), &[table], 0.0);
    assert!(out.ok, "{:?}", out.error);
    ed.check_derived().unwrap();
    let (_, start, t) = first_table(&ed);
    assert_eq!(grid(&t), vec![vec!["A", "B"], vec!["1", "2"]]);
    assert!(ed.has((start, 0), (start, 1), CharProp::Bold));
    assert!(
        t.rows[1][1].borders.iter().all(Option::is_some),
        "the default look"
    );
    let re = save_and_reopen(&mut ed);
    assert_eq!(grid(&first_table(&re).2), grid(&t));
    assert!(re.has((start, 0), (start, 1), CharProp::Bold));
    assert!(ed.undo().ok);
    assert_eq!(shape(&ed), before);
}

#[test]
fn copying_a_formatted_range_and_pasting_it_elsewhere_keeps_the_formatting() {
    let mut ed = open(&letter());
    ed.set_verify(true);
    let flat = long_para(&ed, 60);
    assert!(
        ed.format((flat, 2), (flat, 8), CharProp::Bold, true, 0.0)
            .ok
    );
    assert!(
        ed.format((flat, 5), (flat, 12), CharProp::Italic, true, 10.0)
            .ok
    );
    assert!(
        ed.format_value(
            (flat, 0),
            (flat, 4),
            ValueProp::Color,
            Some("#cc0000"),
            20.0
        )
        .ok
    );
    let last = flat + 1;
    let blocks = ed.copy_blocks((flat, 0), (last, 5));
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0].runs.iter().any(|r| r.b));
    assert!(blocks[0].runs.iter().any(|r| r.i));
    assert!(
        blocks[0]
            .runs
            .iter()
            .any(|r| r.color.as_deref() == Some("#cc0000"))
    );
    assert_eq!(
        text_of(&blocks[1]),
        ed.input().paras()[last]
            .text
            .chars()
            .take(5)
            .collect::<String>()
    );
    // Through JSON, as the clipboard carries it.
    let json = serde_json::to_string(&blocks).unwrap();
    let blocks: Vec<PasteBlock> = serde_json::from_str(&json).unwrap();
    let to = ed.input().paras().len() - 1;
    let at = ed.para_len(to);
    let out = ed.paste_blocks((to, at), (to, at), &blocks, 30.0);
    assert!(out.ok, "{:?}", out.error);
    ed.check_derived().unwrap();
    // The first block joined the last paragraph.
    assert!(ed.has((to, at + 2), (to, at + 8), CharProp::Bold));
    assert!(ed.has((to, at + 5), (to, at + 12), CharProp::Italic));
    assert!(!ed.has((to, at + 12), (to, at + 14), CharProp::Italic));
    let v = ed.char_values((to, at), (to, at + 3));
    assert_eq!(v.color.as_deref(), Some("#cc0000"));
    let re = save_and_reopen(&mut ed);
    assert!(re.has((to, at + 2), (to, at + 8), CharProp::Bold));
    assert_eq!(
        re.char_values((to, at), (to, at + 3)).color.as_deref(),
        Some("#cc0000")
    );
}

#[test]
fn strikethrough_background_and_font_are_copied_and_pasted() {
    let mut ed = open(&letter());
    ed.set_verify(true);
    let flat = long_para(&ed, 40);
    assert!(
        ed.format((flat, 0), (flat, 3), CharProp::Strike, true, 0.0)
            .ok
    );
    for (prop, v) in [
        (ValueProp::Background, "#ffff00"),
        (ValueProp::Font, "Liberation Sans"),
    ] {
        assert!(
            ed.format_value((flat, 3), (flat, 6), prop, Some(v), 10.0)
                .ok
        );
    }
    let blocks = ed.copy_blocks((flat, 0), (flat, 6));
    let runs = &blocks[0].runs;
    assert!(runs.iter().any(|r| r.s));
    assert!(runs.iter().any(|r| r.bg.as_deref() == Some("#ffff00")));
    assert!(
        runs.iter()
            .any(|r| r.font.as_deref() == Some("Liberation Sans"))
    );
    // Only the explicit fields carry them, not `marks` too.
    assert!(
        runs.iter()
            .all(|r| r.marks.keys().all(|k| !k.contains("line-through")
                && !k.contains("background")
                && !k.contains("font-name")))
    );
    let json = serde_json::to_string(&blocks).unwrap();
    let blocks: Vec<PasteBlock> = serde_json::from_str(&json).unwrap();
    let to = ed.input().paras().len() - 1;
    let at = ed.para_len(to);
    assert!(ed.paste_blocks((to, at), (to, at), &blocks, 30.0).ok);
    ed.check_derived().unwrap();
    assert!(ed.has((to, at), (to, at + 3), CharProp::Strike));
    assert!(!ed.has((to, at + 3), (to, at + 6), CharProp::Strike));
    let v = ed.char_values((to, at + 3), (to, at + 6));
    assert_eq!(v.background.as_deref(), Some("#ffff00"));
    assert_eq!(v.font.as_deref(), Some("Liberation Sans"));
    let re = save_and_reopen(&mut ed);
    assert_eq!(
        re.char_values((to, at + 3), (to, at + 6))
            .background
            .as_deref(),
        Some("#ffff00")
    );
}

#[test]
fn copying_a_list_and_a_table_gives_their_structure() {
    let ed = sample("lists-multilevel-numbering.odt");
    let items: Vec<usize> = (0..ed.input().paras().len())
        .filter(|f| ed.list_kind(*f).is_some())
        .collect();
    let (a, b) = (items[0], *items.last().unwrap());
    let blocks = ed.copy_blocks((a, 0), (b, 0));
    assert!(
        blocks
            .iter()
            .any(|b| b.list.as_ref().is_some_and(|l| l.level > 0))
    );
    assert!(blocks.iter().all(|b| b.table.is_none()));

    let ed = sample("tables-widths-merged.odt");
    let (_, start, t) = first_table(&ed);
    let n: usize = t.rows.iter().flatten().map(|c| c.paras.len()).sum();
    let blocks = ed.copy_blocks((start, 0), (start + n - 1, 0));
    assert_eq!(blocks.len(), 1);
    let rows = blocks[0].table.as_ref().expect("a table");
    assert_eq!(rows.len(), t.rows.len());
    // A selection inside one cell is paragraphs, not a table.
    let one = ed.copy_blocks((start, 0), (start, 1));
    assert!(one.iter().all(|b| b.table.is_none()));
}

#[test]
fn paragraph_layout_travels_with_whole_paragraphs() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 40);
    let c: ParaChange = serde_json::from_str(
        r#"{"left": 2, "first": -1, "before": 0.5, "line": {"kind": "percent", "value": 150},
            "tabs": [{"pos": 6, "kind": "right"}]}"#,
    )
    .unwrap();
    assert!(ed.set_paragraph(f, f, &c, 0.0).ok);
    let len = ed.input().paras()[f].char_len();
    let blocks = ed.copy_blocks((f, 0), (f, len));
    assert_eq!(blocks.len(), 1);
    assert!(
        blocks[0]
            .props
            .contains_key("Δstyle:paragraph-properties|fo:margin-left")
    );
    // The JSON the app carries between documents holds them too.
    let json = serde_json::to_string(&blocks).unwrap();
    let back: Vec<PasteBlock> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, blocks);
    // Part of a paragraph brings none of it.
    let part = ed.copy_blocks((f, 3), (f, 10));
    assert!(part[0].props.is_empty());
    // Pasted as a paragraph of its own (after another one), it keeps them.
    let other = (0..ed.input().paras().len())
        .find(|g| *g != f && ed.place(*g).is_none() && ed.input().paras()[*g].char_len() > 10)
        .unwrap();
    let tail = ed.input().paras()[other].char_len();
    let mut two = back.clone();
    two.insert(0, para(vec![run("first")]));
    assert!(
        ed.paste_blocks((other, tail), (other, tail), &two, 5000.0)
            .ok
    );
    let v = ed.para_values(other + 1);
    assert_eq!(
        (v.left, v.first, v.before, v.line_value),
        (2.0, -1.0, 0.5, 150.0)
    );
    assert_eq!(v.tabs.len(), 1);
    assert_eq!(v.tabs[0].kind, "right");
    let again = save_and_reopen(&mut ed);
    assert_eq!(again.para_values(other + 1).tabs.len(), 1);
    let paras = ed.input().paras().len();
    ed.undo();
    assert!(ed.input().paras().len() < paras);
}

#[test]
fn paste_rejects_malformed_odf_attribute_names() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 20);
    let mut r = run("safe");
    r.marks
        .insert("Δstyle:text-properties|fo:color".into(), "#112233".into());
    r.marks.insert(
        "Δstyle:text-properties|fo:color=\"red\" evil:x".into(),
        "1".into(),
    );
    r.marks
        .insert("Δstyle:text-properties|nocolon".into(), "1".into());
    r.marks
        .insert("Δstyle:text-properties|a:b:c".into(), "1".into());
    r.marks
        .insert("Δstyle:text-properties|><bad/>".into(), "1".into());

    let mut b = para(vec![r]);
    b.props.insert(
        "Δstyle:paragraph-properties|fo:margin-left".into(),
        "1cm".into(),
    );
    b.props.insert(
        "Δstyle:paragraph-properties|fo:x\" y=\"z".into(),
        "1cm".into(),
    );
    b.props
        .insert("Δstyle:paragraph-properties|bad attr".into(), "1cm".into());
    b.props.insert(
        "Δstyle:paragraph-properties|style:tab-stops".into(),
        "<style:tab-stops><evil:injected/></style:tab-stops>".into(),
    );
    let blocks = vec![para(vec![run("head")]), b];
    assert!(ed.paste_blocks((f, 0), (f, 0), &blocks, 0.0).ok);
    let saved = ed.save().unwrap();
    assert!(!saved.content_xml.contains("evil:x"));
    assert!(!saved.content_xml.contains("evil:injected"));
    assert!(!saved.content_xml.contains("nocolon"));
    assert!(!saved.content_xml.contains("bad attr"));
    assert!(!saved.content_xml.contains("<bad/>"));
    assert!(saved.content_xml.contains("#112233"));
}
