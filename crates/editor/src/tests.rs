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
        .find(|f| ed.valued.contains_key(&ed.input().paras()[*f].id))
        .expect("a paragraph in a number cell");
    assert!(ed.insert((flat, 1), "QQQ", 0.0).ok);
    assert!(!ed.valued.contains_key(&ed.input().paras()[flat].id));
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
