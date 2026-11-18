// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Time structural edits on a long document (the 100-page letter): Enter
//! in a list item, Backspace joining two list items, a delete across three
//! paragraphs, a paste of three paragraphs, and undo of each. Prints the
//! median of several runs, in milliseconds.
//!
//! ```text
//! cargo run --release -p skriv-editor --example structural -- packages/app/public/samples/large/letter-100.odt
//! ```

use std::time::Instant;

use skriv_editor::{Editor, ListKind};

type Op = Box<dyn Fn(&mut Editor, f64) -> skriv_editor::Outcome>;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let path = std::env::args().nth(1).expect("an ODT");
    let bytes = std::fs::read(path).unwrap();
    let fonts = skriv_layout::fonts::test_fonts();
    let mut ed = Editor::open(bytes, fonts).unwrap();
    let n = ed.input().paras().len();
    // A body paragraph about halfway down with some text to work on.
    let mid = (n / 2..n)
        .find(|f| ed.para_len(*f) > 30 && !ed.in_table(*f))
        .unwrap();
    // Two plain body paragraphs in a row, after the list.
    let body = (mid + 10..n - 2)
        .find(|f| (*f..*f + 2).all(|g| !ed.in_table(g) && ed.para_len(g) > 12))
        .unwrap();
    let mut now = 0.0;
    let mut tick = || {
        now += 5000.0;
        now
    };
    // A bulleted list of ten paragraphs from `mid`.
    let t = Instant::now();
    assert!(
        ed.toggle_list(mid, mid + 9, ListKind::Bullet, tick()).ok,
        "list"
    );
    println!("toggle_list (10 paragraphs): {:.2} ms", ms(t));
    let rows: Vec<(&str, Op)> = vec![
        (
            "Enter in a list item",
            Box::new(move |ed, now| ed.split((mid + 3, 10), now)),
        ),
        (
            "Backspace joining two list items",
            Box::new(move |ed, now| ed.delete((mid + 4, 0), (mid + 3, 10), now)),
        ),
        (
            "Delete across 3 paragraphs",
            Box::new(move |ed, now| ed.delete((mid + 2, 5), (mid + 4, 5), now)),
        ),
        (
            "Paste of 3 paragraphs",
            Box::new(move |ed, now| ed.insert((mid + 6, 3), "one\ntwo\nthree", now)),
        ),
        (
            "Enter in a body paragraph",
            Box::new(move |ed, now| ed.split((body, 10), now)),
        ),
        (
            "Join two body paragraphs",
            Box::new(move |ed, now| ed.delete((body + 1, 0), (body, ed.para_len(body)), now)),
        ),
        (
            "Indent a list item",
            Box::new(move |ed, now| ed.indent(mid + 5, true, now)),
        ),
        (
            "Style of one paragraph",
            Box::new(move |ed, now| {
                let name = ed
                    .styles()
                    .into_iter()
                    .find(|s| s.name != ed.para_style(mid + 12).name.unwrap_or_default())
                    .map(|s| s.name)
                    .unwrap();
                ed.set_style(mid + 12, mid + 12, &name, now)
            }),
        ),
    ];
    println!("{:<36} {:>9} {:>9} {:>9}", "", "edit", "undo", "redo");
    for (name, f) in rows {
        let (mut edit, mut undo, mut redo) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..7 {
            let t = Instant::now();
            let o = f(&mut ed, tick());
            assert!(o.ok, "{name}: {:?}", o.error);
            edit.push(ms(t));
            let t = Instant::now();
            assert!(ed.undo().ok);
            undo.push(ms(t));
            let t = Instant::now();
            assert!(ed.redo().ok);
            redo.push(ms(t));
            assert!(ed.undo().ok);
        }
        println!(
            "{name:<36} {:>9.2} {:>9.2} {:>9.2}",
            median(&mut edit),
            median(&mut undo),
            median(&mut redo)
        );
    }
}
