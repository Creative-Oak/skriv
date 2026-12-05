// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Generate the long test letters the perf tests and benchmarks need
//! (`large/letter-100.odt`: 100 copies of the Danish municipal letter, one
//! per section) from `fidelity/corpus/generated/danish-municipal-letter.odt`,
//! with no LibreOffice. The words are shuffled with a fixed seed, so the same
//! text comes out every time.
//!
//! ```text
//! cargo run --release -p skriv-editor --example gen_letter -- [copies] [out.odt] [--flat | --text-only]
//! ```
//!
//! With no arguments: 100 copies into
//! `packages/app/public/samples/large/letter-100.odt`.
//! `packages/app/scripts/assets.mjs` runs this when that file is missing.

use std::path::PathBuf;

use skriv_editor::longdoc::{Shape, letter};

fn main() {
    let flat = std::env::args().any(|a| a == "--flat");
    let text_only = std::env::args().any(|a| a == "--text-only");
    let args: Vec<String> = std::env::args().filter(|a| !a.starts_with("--")).collect();
    let copies: usize = args.get(1).map_or(100, |s| s.parse().expect("copies"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = args.get(2).map(PathBuf::from).unwrap_or_else(|| {
        root.join(format!(
            "packages/app/public/samples/large/letter-{copies}.odt"
        ))
    });
    let src = std::fs::read(root.join("fidelity/corpus/generated/danish-municipal-letter.odt"))
        .expect("the corpus letter");
    let bytes = letter(&src, copies, Shape { flat, text_only });
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).expect("mkdir");
    }
    std::fs::write(&out, &bytes).expect("write file");
    println!("{}: {} bytes", out.display(), bytes.len());
}
