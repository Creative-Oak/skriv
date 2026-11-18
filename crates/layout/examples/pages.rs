// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Lay out ODT files as the app does (greedy breaking, the layout fonts)
//! and print one JSON line per file: `{file, pages, omitted, ms}` or
//! `{file, error}`. Used by `fidelity/scripts/page_parity.py`.
//!
//! ```text
//! cargo run --release -p skriv-layout --example pages -- <file-or-dir>...
//! ```

use std::path::{Path, PathBuf};
use std::time::Instant;

use skriv_layout::engine::{Breaker, Paginator};
use skriv_layout::{EditHint, Engine};

fn main() {
    let mut files: Vec<PathBuf> = Vec::new();
    for a in std::env::args().skip(1) {
        let p = PathBuf::from(a);
        if p.is_dir() {
            let mut v: Vec<_> = std::fs::read_dir(&p)
                .expect("read dir")
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "odt"))
                .collect();
            v.sort();
            files.extend(v);
        } else {
            files.push(p);
        }
    }
    let fonts = skriv_layout::fonts::test_fonts();
    // Panics are reported per file, not printed.
    std::panic::set_hook(Box::new(|_| {}));
    for f in files {
        let line = match std::panic::catch_unwind(|| lay_out(&f, &fonts)) {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => serde_json_line(&f, None, Some(&e)),
            Err(p) => {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_else(|| "panic".into());
                serde_json_line(&f, None, Some(&format!("panic: {msg}")))
            }
        };
        println!("{line}");
    }
}

fn lay_out(f: &Path, fonts: &[Vec<u8>]) -> Result<String, String> {
    let bytes = std::fs::read(f).map_err(|e| e.to_string())?;
    let t = Instant::now();
    let odt = skriv_odf::read(bytes).map_err(|e| e.to_string())?;
    let masters = odt.masters();
    let (doc, omitted) = skriv_layout::from_model::build_with(&odt.doc, &masters);
    let mut e = Paginator::new(fonts.iter().cloned());
    e.breaker = Breaker::Greedy;
    let pages = e.layout(&doc, &EditHint::Full).pages.len();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut v = serde_json::json!({ "file": f.display().to_string(), "pages": pages, "ms": ms });
    v["omitted"] = serde_json::to_value(&omitted).map_err(|e| e.to_string())?;
    // What the file uses that is drawn now: for the parity report's rows.
    let switches = doc
        .blocks
        .iter()
        .skip(1)
        .filter(|b| match b {
            skriv_layout::input::Block::Para(p) => p.master.is_some(),
            skriv_layout::input::Block::Table(t) => t.master.is_some(),
        })
        .count();
    let headers = doc.formats.iter().any(|f| {
        [&f.header, &f.footer].iter().any(|a| {
            a.pick(false, false).is_some()
                || a.pick(true, false).is_some()
                || a.pick(false, true).is_some()
        })
    });
    v["features"] = serde_json::json!({ "page_styles": switches, "header_footer": headers });
    Ok(v.to_string())
}

fn serde_json_line(f: &Path, pages: Option<usize>, error: Option<&str>) -> String {
    serde_json::json!({ "file": f.display().to_string(), "pages": pages, "error": error })
        .to_string()
}
