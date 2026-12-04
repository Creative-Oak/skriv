// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Time what a remote edit costs the other peer on a long document (the
//! 100-page letter): importing one typed character, a typed burst, an Enter,
//! a pasted paragraph and a table row, and the cost of the catch-up after
//! 200 edits made offline. Median milliseconds.
//!
//! ```text
//! cargo run --release -p skriv-editor --example collab -- packages/app/public/samples/large/letter-100.odt
//! ```

use std::time::Instant;

use skriv_editor::Editor;

type Edit = Box<dyn FnMut(&mut Editor, usize) -> bool>;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let path = std::env::args().nth(1).expect("an ODT");
    let bytes = std::fs::read(&path).unwrap();
    let fonts = || skriv_layout::fonts::test_fonts();
    let t = Instant::now();
    let mut a = Editor::open(bytes.clone(), fonts()).unwrap();
    let open_ms = ms(t);
    let mut b = Editor::open(bytes, fonts()).unwrap();
    a.sync_start();
    b.sync_start();
    let n = a.input().paras().len();
    let mid = (n / 2..n)
        .find(|f| a.para_len(*f) > 30 && !a.in_table(*f))
        .unwrap();
    println!(
        "{n} paragraphs, {} pages, opened in {open_ms:.0} ms",
        a.pages().pages.len()
    );
    // For scale: the same character typed locally, with its layout.
    let mut local = Vec::new();
    for i in 0..9 {
        let t = Instant::now();
        assert!(a.insert((mid, i), "q", 900_000.0 + i as f64 * 3000.0).ok);
        local.push(ms(t));
    }
    println!(
        "typed locally (for scale)          {:>7.2} ms",
        median(&mut local)
    );
    let mut time = |what: &str, mut edit: Edit| {
        let mut v = Vec::new();
        for i in 0..9 {
            assert!(edit(&mut b, i));
            for u in b.sync_take() {
                let t = Instant::now();
                a.sync_import(&u).unwrap();
                v.push(ms(t));
            }
        }
        println!(
            "{what:<34} {:>7.2} ms (median of {})",
            median(&mut v),
            v.len()
        );
    };
    time(
        "one typed character",
        Box::new(move |e, i| e.insert((mid, i), "x", i as f64 * 3000.0).ok),
    );
    time(
        "Enter",
        Box::new(move |e, i| e.split((mid, 3 + i), 100_000.0 + i as f64 * 3000.0).ok),
    );
    time(
        "a pasted two-line text",
        Box::new(move |e, i| {
            e.insert((mid, 2), "alpha\nbeta", 200_000.0 + i as f64 * 3000.0)
                .ok
        }),
    );
    // Catch-up: 200 edits made offline by a third peer, applied as one update.
    let mut c = Editor::open(std::fs::read(&path).unwrap(), fonts()).unwrap();
    c.sync_start();
    for i in 0..200 {
        let f = mid + (i % 20);
        c.insert((f, 0), "z", 500_000.0 + i as f64 * 3000.0);
    }
    let all = c.sync_updates_since(&a.sync_version()).unwrap();
    let t = Instant::now();
    a.sync_import(&all).unwrap();
    println!(
        "catch-up on 200 offline edits      {:>7.2} ms ({} bytes)",
        ms(t),
        all.len()
    );
}
