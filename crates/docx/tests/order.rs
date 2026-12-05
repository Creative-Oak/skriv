// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The ECMA-376 element order Word insists on: the checker itself, and the
//! property writers with every property set.

mod common;

use common::*;
use skriv_docx::dom::{self, Out};
use skriv_docx::props::{Border, ParaProps, RunProps, Tab};

fn wrap(name: &str, inner: &str) -> skriv_docx::dom::Node {
    dom::parse(&format!(
        "<{name} xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{inner}</{name}>"
    ))
    .unwrap()
}

#[test]
fn the_checker_catches_out_of_order_children() {
    let mut e = Vec::new();
    check_order(
        &wrap("w:pPr", "<w:jc w:val=\"left\"/><w:keepNext/>"),
        "t",
        &mut e,
    );
    assert_eq!(e.len(), 1, "{e:?}");
    let mut e = Vec::new();
    check_order(&wrap("w:rPr", "<w:sz w:val=\"2\"/><w:b/>"), "t", &mut e);
    assert_eq!(e.len(), 1);
    let mut e = Vec::new();
    check_order(
        &wrap("w:tcPr", "<w:vAlign w:val=\"top\"/><w:tcW w:w=\"1\"/>"),
        "t",
        &mut e,
    );
    assert_eq!(e.len(), 1);
    let mut e = Vec::new();
    check_order(&wrap("w:sectPr", "<w:pgMar/><w:pgSz/>"), "t", &mut e);
    assert_eq!(e.len(), 1);
    let mut e = Vec::new();
    check_order(
        &wrap(
            "w:pPr",
            "<w:pStyle w:val=\"a\"/><w:jc w:val=\"left\"/><w:rPr/>",
        ),
        "t",
        &mut e,
    );
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn a_fully_set_paragraph_property_list_is_in_schema_order() {
    let b = Border {
        val: "single".into(),
        sz: 4,
        space: 1,
        color: "000000".into(),
    };
    let pp = ParaProps {
        jc: Some("both".into()),
        ind_left: Some(720),
        ind_right: Some(100),
        ind_first: Some(-360),
        before: Some(120),
        after: Some(120),
        line: Some((360, "auto".into())),
        keep_next: Some(true),
        keep_lines: Some(true),
        page_break_before: Some(true),
        widow: Some(true),
        background: Some("FFFF00".into()),
        borders: [Some(b.clone()), Some(b.clone()), Some(b.clone()), Some(b)],
        tabs: vec![Tab {
            pos: 1440,
            val: "left".into(),
            leader: Some("dot".into()),
        }],
        outline: Some(1),
        num: None,
        contextual: Some(true),
    };
    let mut o = Out::new();
    pp.write_children(Some("Heading1"), Some((3, 1)), &mut o);
    let mut e = Vec::new();
    check_order(&wrap("w:pPr", &o.s), "pPr", &mut e);
    assert!(e.is_empty(), "{e:?}\n{}", o.s);
    assert!(o.s.contains("<w:numId w:val=\"3\"/>") && o.s.contains("<w:pBdr>"));
}

#[test]
fn a_fully_set_run_property_list_is_in_schema_order() {
    let rp = RunProps {
        bold: Some(true),
        italic: Some(true),
        underline: Some("single".into()),
        strike: Some(true),
        dstrike: None,
        caps: Some(true),
        small_caps: None,
        vanish: Some(true),
        size: Some(24),
        color: Some("FF0000".into()),
        font: Some("Arial".into()),
        background: Some("ABCDEF".into()),
        vert: Some("superscript".into()),
        lang: Some("da-DK".into()),
        spacing: Some(20),
    };
    let mut o = Out::new();
    rp.write_children(Some("Strong"), &mut o);
    let mut e = Vec::new();
    check_order(&wrap("w:rPr", &o.s), "rPr", &mut e);
    assert!(e.is_empty(), "{e:?}\n{}", o.s);
}

#[test]
fn written_documents_are_in_order_everywhere() {
    // `validate` runs the checker over every part we regenerate; this is the
    // same over the corpus ODTs written as fresh packages.
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fidelity/corpus/generated");
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_none_or(|x| x != "odt") {
            continue;
        }
        let out = skriv_docx::odt_to_docx(&std::fs::read(&p).unwrap(), None).unwrap();
        let problems = validate(&out);
        assert!(problems.is_empty(), "{}: {problems:#?}", p.display());
        n += 1;
    }
    assert!(n >= 10);
}
