// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Print where the notes of a document land: `notes <file.odt>`.

fn main() {
    let path = std::env::args().nth(1).expect("an .odt path");
    let bytes = std::fs::read(path).expect("readable");
    let ed = skriv_editor::Editor::open(bytes, skriv_layout::fonts::test_fonts()).expect("opens");
    let pages = ed.pages();
    println!("{} pages", pages.pages.len());
    for (i, p) in pages.pages.iter().enumerate() {
        if p.notes.lines.is_empty() {
            continue;
        }
        println!("page {i}: rule {:?}", p.notes.rule);
        for (l, t) in p.notes.lines.iter().zip(&p.notes.texts) {
            let x = l.runs.first().map_or(0.0, |r| r.x);
            println!("  y {:.1} x {:.1} h {:.1}  {}", l.y, x, l.height, t);
        }
    }
}
