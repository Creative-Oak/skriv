// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Making a document in the CRDT from a file: what is read back is what
//! went in (marks, paragraph properties, embeds), and a long flow does not
//! take quadratic time.

use std::collections::BTreeMap;
use std::time::Instant;

use skriv_crdt::CrdtDoc;
use skriv_crdt::logical::{LDoc, LNode, Para, Props, Run};
use skriv_crdt::loro_flow_backend::LoroFlowDocument as D;

fn run(text: &str, marks: &[(&str, &str)]) -> Run {
    Run {
        text: text.into(),
        marks: marks
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
    }
}

#[test]
fn marks_properties_and_embeds_read_back() {
    let mut props = Props::new();
    props.insert("text:style-name".into(), "Heading_20_1".into());
    props.insert("@h".into(), "1".into());
    let body = vec![
        LNode::Para(Para {
            id: "a".into(),
            props,
            runs: vec![
                run("bold", &[("b", "1")]),
                run("plain", &[]),
                run("both", &[("b", "1"), ("link", "https://example.org")]),
                run("end", &[]),
            ],
        }),
        LNode::Embed {
            id: "e".into(),
            json: "{\"k\":1}".into(),
        },
        LNode::Para(Para {
            id: "b".into(),
            props: Props::new(),
            runs: vec![],
        }),
        LNode::Para(Para {
            id: "c".into(),
            props: Props::new(),
            runs: vec![run("x", &[("i", "1")])],
        }),
    ];
    let l = LDoc {
        body,
        ..Default::default()
    };
    let d = D::create(&l, 1);
    let mut want = l.clone();
    want.normalize();
    let mut got = d.read();
    got.normalize();
    assert_eq!(got.body, want.body);
    assert_eq!(d.para("a").unwrap().text(), "boldplainbothend");
    assert_eq!(d.para("c").unwrap().text(), "x");
    // Typing after a marked run is still the same as before.
    let mut d = d;
    assert!(d.insert_text("a", 4, "!"));
    assert_eq!(d.para("a").unwrap().text(), "bold!plainbothend");
}

#[test]
fn a_long_flow_is_made_in_linear_time() {
    let n = 20_000;
    let body = (0..n)
        .map(|i| {
            LNode::Para(Para {
                id: format!("p{i}"),
                props: Props::new(),
                runs: vec![
                    run(&format!("paragraph {i} "), &[]),
                    run("bold", &[("b", "1")]),
                ],
            })
        })
        .collect();
    let l = LDoc {
        body,
        ..Default::default()
    };
    let t = Instant::now();
    let d = D::create(&l, 1);
    let took = t.elapsed();
    assert_eq!(d.read().body.len(), n);
    // 16 s (in a release build) before the text was written in one piece.
    assert!(took.as_secs_f64() < 8.0, "{took:?}");
}

/// Enter and new paragraphs keep the paragraph index current without the
/// refresh reading the whole flow again, in one flow and in two, with
/// another peer's structural edits coming in between.
#[test]
fn the_index_follows_local_enters_and_remote_ones() {
    let body = (0..30)
        .map(|i| {
            LNode::Para(Para {
                id: format!("p{i}"),
                props: Props::new(),
                runs: vec![run(&format!("paragraph {i}"), &[])],
            })
        })
        .collect();
    let mut a = D::create(
        &LDoc {
            body,
            ..Default::default()
        },
        1,
    );
    let mut b = a.fork(2);
    a.refresh();
    b.refresh();
    let step = |d: &mut D| {
        let t = d.take_touched();
        d.refresh_with(&t.roots);
    };
    for i in 0..20 {
        assert!(a.split_para(&format!("p{}", i % 7), 2, &format!("a{i}")));
        step(&mut a);
        assert!(a.index_is_current(), "after Enter {i}");
        let p = Para {
            id: format!("n{i}"),
            props: Props::new(),
            runs: vec![run("new", &[])],
        };
        assert!(a.insert_para_after(&format!("p{}", 10 + i % 7), &p));
        step(&mut a);
        assert!(a.index_is_current(), "after insert {i}");
        // The other peer does it too, then they meet.
        assert!(b.split_para(&format!("p{}", 20 + i % 5), 1, &format!("b{i}")));
        step(&mut b);
        if i % 4 == 3 {
            a.merge(&mut b);
            b.merge(&mut a);
            step(&mut a);
            step(&mut b);
            assert!(
                a.index_is_current() && b.index_is_current(),
                "after merge {i}"
            );
        }
    }
    a.merge(&mut b);
    step(&mut a);
    assert!(a.index_is_current());
    // Typing, then Enter in a paragraph another Enter made.
    assert!(a.insert_text("a3", 0, "x"));
    assert!(a.split_para("a3", 1, "last"));
    step(&mut a);
    assert!(a.index_is_current());
    assert!(a.para("last").is_some());
}

#[test]
fn a_document_from_a_newer_format_is_refused() {
    let mut d = D::create(&LDoc::default(), 1);
    assert!(D::load(&d.save(), 2).is_ok());
    d.doc
        .get_map("doc")
        .insert("format", skriv_crdt::loro_flow_backend::FORMAT + 1)
        .unwrap();
    let err = D::load(&d.save(), 2).err().expect("refused");
    assert!(err.contains("newer"), "{err}");
}
