// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Two peers insert or move blocks (tables, paragraphs) in the same run of
//! paragraphs at once, or one does while the other types. Both must end
//! with the same document, every paragraph ID once, the paragraphs in
//! their original order and no typed text lost.

use skriv_crdt::CrdtDoc;
use skriv_crdt::logical::{LCell, LDoc, LNode, LTable, Para, Props, Run};
use skriv_crdt::loro_flow_backend::LoroFlowDocument as D;

fn para(id: &str, text: &str) -> LNode {
    LNode::Para(Para {
        id: id.into(),
        props: Props::new(),
        runs: vec![Run {
            text: text.into(),
            marks: Default::default(),
        }],
    })
}

fn table(id: &str) -> LNode {
    LNode::Table(LTable {
        id: id.into(),
        props: Props::new(),
        cols: vec![(format!("{id}-c"), Props::new())],
        rows: vec![(format!("{id}-r"), Props::new())],
        cells: vec![vec![LCell {
            id: format!("{id}-cell"),
            props: Props::new(),
            blocks: vec![para(&format!("{id}-cell-p"), "")],
        }]],
    })
}

fn base() -> LDoc {
    LDoc {
        body: ["one", "two", "three", "four"]
            .iter()
            .enumerate()
            .map(|(i, t)| para(&format!("p{}", i + 1), t))
            .collect(),
        ..Default::default()
    }
}

fn pair() -> (D, D) {
    let mut a = D::create(&base(), 1);
    let b = a.fork(2);
    (a, b)
}

/// Both ways, so both peers have everything.
fn exchange(a: &mut D, b: &mut D) {
    a.merge(b);
    b.merge(a);
    a.commit();
    b.commit();
    a.refresh();
    b.refresh();
}

/// The top-level paragraphs and tables, in order: `text` or `[id]`.
fn flat(l: &LDoc) -> Vec<String> {
    l.body
        .iter()
        .map(|n| match n {
            LNode::Para(p) => p.text(),
            LNode::Table(t) => format!("[{}]", t.id),
            other => format!("?{}", other.id()),
        })
        .collect()
}

fn ids(l: &LDoc) -> Vec<String> {
    l.body.iter().map(|n| n.id().to_owned()).collect()
}

/// Converged, each ID once, and the paragraphs `one two three four` (those
/// that are there) still in order.
fn check(a: &D, b: &D) -> Vec<String> {
    let (la, lb) = (a.read(), b.read());
    assert_eq!(
        la,
        lb,
        "replicas diverge: {:?} / {:?}",
        flat(&la),
        flat(&lb)
    );
    let ids = ids(&la);
    let mut seen = std::collections::HashSet::new();
    for i in &ids {
        assert!(
            seen.insert(i.clone()),
            "duplicate ID {i} in {:?}",
            flat(&la)
        );
    }
    let words = ["one", "two", "three", "four"];
    let order: Vec<usize> = flat(&la)
        .iter()
        .filter_map(|t| words.iter().position(|w| t.starts_with(w)))
        .collect();
    assert!(
        order.windows(2).all(|w| w[0] < w[1]),
        "paragraphs out of order: {:?}",
        flat(&la)
    );
    // The index agrees: every paragraph is found by its ID, once.
    for p in la.paras() {
        assert_eq!(a.para(&p.id).as_ref(), Some(p), "A's index: {}", p.id);
        assert_eq!(b.para(&p.id).as_ref(), Some(p), "B's index: {}", p.id);
    }
    flat(&la)
}

fn all_text(a: &D) -> String {
    a.read()
        .paras()
        .iter()
        .map(|p| p.text())
        .collect::<Vec<_>>()
        .join("|")
}

#[test]
fn two_tables_at_different_places() {
    let (mut a, mut b) = pair();
    assert!(a.insert_after("p1", &table("T1")));
    assert!(b.insert_after("p3", &table("T2")));
    exchange(&mut a, &mut b);
    let f = check(&a, &b);
    for w in ["[T1]", "[T2]", "one", "two", "three", "four"] {
        assert!(f.iter().any(|x| x == w), "{w} missing: {f:?}");
    }
    assert_eq!(f.len(), 6, "{f:?}");
}

#[test]
fn two_tables_at_the_same_place() {
    let (mut a, mut b) = pair();
    assert!(a.insert_after("p2", &table("T1")));
    assert!(b.insert_after("p2", &table("T2")));
    exchange(&mut a, &mut b);
    let f = check(&a, &b);
    assert_eq!(f.len(), 6, "{f:?}");
}

#[test]
fn table_against_typing_at_start_of_next_paragraph() {
    let (mut a, mut b) = pair();
    assert!(a.insert_after("p1", &table("T1")));
    assert!(b.insert_text("p3", 0, "TYPED-"));
    exchange(&mut a, &mut b);
    let f = check(&a, &b);
    assert!(all_text(&a).contains("TYPED-"), "typing lost: {f:?}");
    assert!(f.iter().any(|x| x == "[T1]"));
}

#[test]
fn table_against_enter_in_the_tail() {
    let (mut a, mut b) = pair();
    assert!(a.insert_after("p1", &table("T1")));
    assert!(b.split_para("p3", 2, "x1"));
    exchange(&mut a, &mut b);
    let f = check(&a, &b);
    assert!(f.iter().any(|x| x == "[T1]"));
    // The text of `three` is still there, in one piece or two.
    assert!(all_text(&a).replace('|', "").contains("three"), "{f:?}");
}

#[test]
fn table_against_typing_in_the_tail() {
    let (mut a, mut b) = pair();
    assert!(a.insert_after("p1", &table("T1")));
    assert!(b.insert_text("p4", 4, "!!"));
    exchange(&mut a, &mut b);
    let f = check(&a, &b);
    assert!(all_text(&a).contains("!!"), "typing lost: {f:?}");
}

#[test]
fn concurrent_moves_of_one_paragraph() {
    let (mut a, mut b) = pair();
    assert!(a.move_block_after("p1", "p3"));
    assert!(b.move_block_after("p1", "p2"));
    exchange(&mut a, &mut b);
    let (la, lb) = (a.read(), b.read());
    assert_eq!(la, lb);
    let ids = ids(&la);
    let mut seen = std::collections::HashSet::new();
    for i in &ids {
        assert!(seen.insert(i.clone()), "duplicate ID {i}: {:?}", flat(&la));
    }
    assert_eq!(ids.len(), 4, "{:?}", flat(&la));
    for p in la.paras() {
        assert_eq!(a.para(&p.id).as_ref(), Some(p));
    }
}

#[test]
fn table_against_a_move_of_a_paragraph() {
    let (mut a, mut b) = pair();
    assert!(a.insert_after("p2", &table("T1")));
    assert!(b.move_block_after("p4", "p1"));
    exchange(&mut a, &mut b);
    let la = a.read();
    assert_eq!(la, b.read());
    let ids = ids(&la);
    let uniq: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(uniq.len(), ids.len(), "duplicates: {:?}", flat(&la));
    assert!(flat(&la).iter().any(|x| x == "four"));
}

#[test]
fn edits_after_the_merge_go_to_the_right_paragraph() {
    let (mut a, mut b) = pair();
    assert!(a.insert_after("p1", &table("T1")));
    assert!(b.insert_after("p3", &table("T2")));
    exchange(&mut a, &mut b);
    assert!(a.insert_text("p4", 0, "A>"));
    assert!(b.insert_text("p2", 0, "B>"));
    exchange(&mut a, &mut b);
    let f = check(&a, &b);
    assert!(f.iter().any(|x| x == "A>four"), "{f:?}");
    assert!(f.iter().any(|x| x == "B>two"), "{f:?}");
}

#[test]
fn deleting_a_doubled_paragraph_deletes_it() {
    let (mut a, mut b) = pair();
    assert!(a.insert_after("p1", &table("T1")));
    assert!(b.insert_after("p3", &table("T2")));
    exchange(&mut a, &mut b);
    assert!(a.delete_block("p4"));
    exchange(&mut a, &mut b);
    let f = check(&a, &b);
    assert!(!f.iter().any(|x| x == "four"), "{f:?}");
}

/// A snapshot cut short or damaged is an error, never a panic (the
/// editor is compiled to wasm with `panic = "abort"`).
#[test]
fn damaged_snapshots_do_not_load_or_panic() {
    let mut d = D::create(&base(), 1);
    assert!(d.insert_after("p1", &table("T1")));
    let bytes = d.save();
    assert!(D::load(&bytes, 2).is_ok());
    assert!(D::load(&[], 2).is_err());
    for cut in (0..bytes.len()).step_by(3) {
        assert!(D::load(&bytes[..cut], 2).is_err(), "cut at {cut}");
    }
    for i in (0..bytes.len()).step_by(5) {
        for bit in [0x01u8, 0x80] {
            let mut b = bytes.clone();
            b[i] ^= bit;
            // Whether a flip is caught is up to Loro's checksum; it must
            // not panic either way, and a copy that loads must read.
            if let Ok(l) = D::load(&b, 2) {
                let _ = l.read();
            }
        }
    }
}

fn two_by_two(id: &str) -> LNode {
    let LNode::Table(mut t) = table(id) else {
        unreachable!()
    };
    t.rows.push((format!("{id}-r2"), Props::new()));
    t.cells.push(vec![LCell {
        id: format!("{id}-cell2"),
        props: Props::new(),
        blocks: vec![para(&format!("{id}-cell2-p"), "")],
    }]);
    LNode::Table(t)
}

#[test]
fn a_table_stays_a_table_when_peers_delete_every_row_or_column() {
    let check = |a: &D, b: &D| {
        let (la, lb) = (a.read(), b.read());
        assert_eq!(la, lb);
        let t = la.tables()[0].clone();
        assert!(
            !t.rows.is_empty() && !t.cols.is_empty(),
            "{}x{}",
            t.rows.len(),
            t.cols.len()
        );
        assert_eq!(t.cells.len(), t.rows.len());
        assert!(t.cells.iter().all(|r| r.len() == t.cols.len()));
    };
    // The only row against the only column.
    let mut doc = D::create(
        &LDoc {
            body: vec![para("p1", "x"), table("T")],
            ..Default::default()
        },
        1,
    );
    let (mut a, mut b) = (doc.fork(2), doc.fork(3));
    assert!(a.delete_row("T", "T-r"));
    assert!(b.delete_col("T", "T-c"));
    exchange(&mut a, &mut b);
    check(&a, &b);
    // Each deletes a different row of two.
    let mut doc = D::create(
        &LDoc {
            body: vec![para("p1", "x"), two_by_two("T")],
            ..Default::default()
        },
        1,
    );
    let (mut a, mut b) = (doc.fork(2), doc.fork(3));
    assert!(a.delete_row("T", "T-r"));
    assert!(b.delete_row("T", "T-r2"));
    exchange(&mut a, &mut b);
    check(&a, &b);
}

fn note(id: &str) -> LNode {
    LNode::Container {
        id: id.into(),
        kind: skriv_crdt::codec::NOTE_KIND.into(),
        props: Props::new(),
        children: vec![para(&format!("{id}-p"), "note text")],
    }
}

#[test]
fn two_first_footnotes_at_once_make_one_notes_container() {
    let (mut a, mut b) = pair();
    assert!(a.add_note(&note("n1")));
    assert!(b.add_note(&note("n2")));
    exchange(&mut a, &mut b);
    for d in [&a, &b] {
        let l = d.read();
        let notes: Vec<_> = l
            .body
            .iter()
            .filter_map(|n| match n {
                LNode::Container { kind, children, .. }
                    if kind == skriv_crdt::codec::NOTES_KIND =>
                {
                    Some(
                        children
                            .iter()
                            .map(|c| c.id().to_owned())
                            .collect::<Vec<_>>(),
                    )
                }
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), 1, "{:?}", flat(&l));
        let mut got = notes[0].clone();
        got.sort();
        assert_eq!(got, ["n1", "n2"]);
        assert!(d.note_body("n1").is_some() && d.note_body("n2").is_some());
        assert_eq!(d.note_sigs().len(), 2);
        let tops: Vec<_> = d
            .top_nodes()
            .into_iter()
            .filter(|t| Some(*t) == d.notes_root())
            .collect();
        assert_eq!(tops.len(), 1);
    }
    assert_eq!(a.read(), b.read());
    // A third note goes in the same container.
    assert!(a.add_note(&note("n3")));
    let l = a.read();
    assert_eq!(l.body.len(), 5, "{:?}", flat(&l));
}
