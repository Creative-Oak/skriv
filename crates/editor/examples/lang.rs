// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Languages in a document, for checking against LibreOffice.
//!
//! ```text
//! cargo run -p skriv-editor --example lang -- write in.odt out.odt
//! cargo run -p skriv-editor --example lang -- read file.odt
//! ```
//!
//! `write` gives the first paragraph English (a caret: the paragraph), the
//! first word of the second English and the third paragraph no language,
//! and saves. `read` prints each paragraph's language runs.

use skriv_editor::{Editor, LangChoice};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[2]).expect("readable");
    let mut ed = Editor::open(bytes, skriv_layout::fonts::test_fonts()).expect("opens");
    match args[1].as_str() {
        "write" => {
            let body: Vec<usize> = (0..ed.input().body_len())
                .filter(|f| ed.para_len(*f) > 12)
                .collect();
            let (a, b, c) = (body[0], body[1], body[2]);
            assert!(ed.set_language((a, 0), (a, 0), LangChoice::English, 0.0).ok);
            assert!(
                ed.set_language((b, 0), (b, 5), LangChoice::English, 5000.0)
                    .ok
            );
            assert!(ed.set_language((c, 0), (c, 0), LangChoice::None, 9000.0).ok);
            std::fs::write(&args[3], ed.save().expect("saves").bytes).expect("writable");
            println!("paragraphs {a} (en), {b} chars 0..5 (en), {c} (zxx)");
        }
        _ => {
            for f in 0..ed.input().body_len() {
                let runs = ed.language_runs(f);
                if !runs.is_empty() {
                    let t: String = ed.input().all_paras()[f].text.chars().take(30).collect();
                    println!("{f}: {runs:?} {t:?}");
                }
            }
        }
    }
}
