// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Lay out one ODT file as the app does and print what is where, as JSON
//! lines: one per line of text `{page, para, text, x, baseline, size}`, one
//! per table cell box `{page, cell: {x, y, w, h}}`, one per picture
//! `{page, image: {x, y, w, h}}`, and repeated table header lines with
//! `"repeat": true`. `fidelity/scripts/compare_positions.py` sets these
//! against the positions in LibreOffice's PDF.
//!
//! ```text
//! cargo run --release -p skriv-layout --example dump -- <file.odt>
//! ```

use skriv_layout::engine::{Breaker, Paginator};
use skriv_layout::{EditHint, Engine, Line};

fn main() {
    let path = std::env::args().nth(1).expect("a file");
    let bytes = std::fs::read(&path).expect("read");
    let odt = skriv_odf::read(bytes).expect("open");
    let masters = odt.masters();
    let (doc, _) = skriv_layout::from_model::build_with(&odt.doc, &masters);
    let mut e = Paginator::new(skriv_layout::fonts::test_fonts());
    e.breaker = Breaker::Greedy;
    let pages = e.layout(&doc, &EditHint::Full).clone();
    let paras = doc.paras();
    if std::env::var_os("DUMP_TABLES").is_some() {
        for b in &doc.blocks {
            if let skriv_layout::input::Block::Table(t) = b {
                eprintln!(
                    "table cols {:?} hdr {} rows {:?}",
                    t.cols,
                    t.header_rows,
                    t.rows
                        .iter()
                        .map(|r| r.iter().map(|c| (c.col, c.colspan)).collect::<Vec<_>>())
                        .collect::<Vec<_>>()
                );
            }
        }
    }
    for (pi, page) in pages.pages.iter().enumerate() {
        let text_of = |l: &Line, t: &str| -> String {
            t.chars()
                .skip(l.range.start)
                .take(l.range.len())
                .collect::<String>()
        };
        let line = |l: &Line, text: &str, repeat: bool| {
            let size = l.runs.first().map_or(0.0, |r| r.size);
            serde_json::json!({
                "page": pi, "para": l.para as i64, "text": text_of(l, text),
                "x": l.carets.first(), "y": l.y, "baseline": l.baseline,
                "size": size, "repeat": repeat,
            })
        };
        for l in &page.lines {
            println!("{}", line(l, &paras[l.para].text, false));
        }
        for (l, t) in page.repeated.lines.iter().zip(&page.repeated.texts) {
            println!("{}", line(l, t, true));
        }
        for c in page.cells.iter().chain(&page.repeated.cells) {
            println!(
                "{}",
                serde_json::json!({"page": pi, "cell": {"x": c.x, "y": c.y, "w": c.w, "h": c.h}})
            );
        }
        for i in &page.images {
            println!(
                "{}",
                serde_json::json!({"page": pi, "image": {"x": i.x, "y": i.y, "w": i.w, "h": i.h}})
            );
        }
    }
}
