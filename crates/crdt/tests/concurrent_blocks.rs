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
