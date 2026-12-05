// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! DOCX to model to DOCX to model: equal, and the DOCX valid.

mod common;

use common::*;
use skriv_docx::{docx_to_odt, odt_to_docx};
use skriv_model::*;

/// The editor's save: the model written back as ODT bytes.
fn saved_odt(docx: &[u8]) -> (skriv_odf::Odt, Vec<u8>) {
    let c = docx_to_odt(docx).unwrap();
    let mut odt = skriv_odf::read(c.odt).unwrap();
    let w = odt.write().unwrap();
    (odt, w.bytes)
}

#[test]
fn every_fixture_round_trips_with_the_original_carried() {
    for (name, orig) in fixtures() {
        let (odt, saved) = saved_odt(&orig);
        let before = fingerprint(&odt);
        let d1 = odt_to_docx(&saved, Some(&orig)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let problems = validate_with(&d1, false);
        assert!(problems.is_empty(), "{name}: {problems:#?}");
        let after = fingerprint(&model(&d1));
        assert_same(&name, &before, &after);
    }
}

#[test]
fn a_second_round_is_stable() {
    for (name, orig) in fixtures() {
        let (_, saved) = saved_odt(&orig);
        let d1 = odt_to_docx(&saved, Some(&orig)).unwrap();
        let (odt1, saved1) = saved_odt(&d1);
        let d2 = odt_to_docx(&saved1, Some(&d1)).unwrap();
        assert_same(&name, &fingerprint(&odt1), &fingerprint(&model(&d2)));
    }
}

#[test]
fn a_fresh_package_from_the_model_is_valid_and_keeps_the_text() {
    for (name, orig) in fixtures() {
        let (odt, saved) = saved_odt(&orig);
        let fresh = odt_to_docx(&saved, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        let problems = validate(&fresh);
        assert!(problems.is_empty(), "{name}: {problems:#?}");
        let back = model(&fresh);
        let texts = |o: &skriv_odf::Odt| {
            paras(&o.doc.body)
                .iter()
                .map(|p| p.plain_text())
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&odt), texts(&back), "{name}");
    }
}

#[test]
fn parts_skriv_does_not_edit_are_carried_through_unchanged() {
    let (_, orig) = fixtures()
        .into_iter()
        .find(|(n, _)| n == "handwritten-minimal")
        .unwrap();
    let (_, saved) = saved_odt(&orig);
    let out = odt_to_docx(&saved, Some(&orig)).unwrap();
    let a = skriv_docx::pkg::Package::open(&orig).unwrap();
    let b = skriv_docx::pkg::Package::open(&out).unwrap();
    for part in [
        "word/theme/theme1.xml",
        "customXml/item1.xml",
        "docProps/core.xml",
        "_rels/.rels",
    ] {
        assert_eq!(a.get(part), b.get(part), "{part} changed");
    }
    // The original's own style ids survive, and its settings.
    let styles = b.get_str("word/styles.xml").unwrap();
    assert!(styles.contains("w:styleId=\"Overskrift1\""));
    assert!(
        b.get_str("word/settings.xml")
            .unwrap()
            .contains("defaultTabStop w:val=\"1304\"")
    );
}

#[test]
fn an_odt_becomes_a_valid_docx_with_the_same_text() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fidelity/corpus/generated");
    let mut seen = 0;
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_none_or(|x| x != "odt") {
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&p).unwrap();
        let docx = odt_to_docx(&bytes, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        let problems = validate(&docx);
        assert!(problems.is_empty(), "{name}: {problems:#?}");
        let from = skriv_odf::read(bytes).unwrap();
        let back = model(&docx);
        let count = |b: &[Block]| {
            let mut tables = 0;
            fn walk(b: &[Block], t: &mut usize) {
                for x in b {
                    match x {
                        Block::Table(_) => *t += 1,
                        Block::List(l) => {
                            for c in &l.children {
                                if let ListChild::Item(i) = c {
                                    walk(&i.blocks, t);
                                }
                            }
                        }
                        Block::Section(s) => walk(&s.blocks, t),
                        _ => {}
                    }
                }
            }
            walk(b, &mut tables);
            (paras(b).len(), tables)
        };
        let words = |o: &skriv_odf::Odt| -> usize {
            paras(&o.doc.body)
                .iter()
                .map(|p| p.plain_text().split_whitespace().count())
                .sum()
        };
        let (pa, ta) = count(&from.doc.body);
        let (pb, tb) = count(&back.doc.body);
        assert_eq!(ta, tb, "{name}: tables");
        // Tracked changes, comments and the like may differ in what counts
        // as text; the plain corpus documents must keep every word.
        if !name.starts_with("tracked-changes") {
            assert_eq!(words(&from), words(&back), "{name}: words");
            assert!(pa.abs_diff(pb) <= 2, "{name}: paragraphs {pa} vs {pb}");
        }
        seen += 1;
    }
    assert!(seen >= 10, "corpus ODTs missing");
}

#[test]
fn an_edit_in_the_model_reaches_the_docx() {
    let (_, orig) = fixtures()
        .into_iter()
        .find(|(n, _)| n == "handwritten-minimal")
        .unwrap();
    let c = docx_to_odt(&orig).unwrap();
    let mut odt = skriv_odf::read(c.odt).unwrap();
    // Type into the first body paragraph.
    let p = skriv_model::paragraphs_mut(&mut odt.doc);
    let first = p.into_iter().next().unwrap();
    first.content.push(Inline::Text(Text::new(" NYTILFOEJET")));
    first.meta.dirty = true;
    skriv_model::propagate_dirty(&mut odt.doc);
    let saved = odt.write().unwrap().bytes;
    let out = odt_to_docx(&saved, Some(&orig)).unwrap();
    assert!(validate(&out).is_empty());
    let back = model(&out);
    assert!(
        paras(&back.doc.body)[0]
            .plain_text()
            .ends_with("NYTILFOEJET")
    );
}
