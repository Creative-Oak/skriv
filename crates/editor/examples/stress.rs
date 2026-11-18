// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Edit and save every ODT in a directory, as the editor would, and check
//! the result. Per file, one JSON line:
//!
//! - `maps`: paragraphs whose offset map disagrees with the CRDT;
//! - `typed`, `split`, `joined`: edits that succeeded;
//! - `untouched`: elements outside the edits preserved byte for byte, of all;
//! - `reopened`: the saved file opens again with the edits in it.
//!
//! Saved files go to `<out>/<name>`, for LibreOffice to check
//! (`fidelity/scripts/edit_roundtrip.py`).
//!
//! ```text
//! cargo run --release -p skriv-editor --example stress -- <dir> <out>
//! ```

use std::path::{Path, PathBuf};

use skriv_editor::Editor;
use skriv_model::PartKind;

const MARK: &str = "ÆØÅskriv";

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().expect("dir"));
    let out = PathBuf::from(args.next().expect("out"));
    std::fs::create_dir_all(&out).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "odt"))
        .collect();
    files.sort();
    let fonts = skriv_layout::fonts::test_fonts();
    std::panic::set_hook(Box::new(|_| {}));
    for f in files {
        let line = match std::panic::catch_unwind(|| run(&f, &out, &fonts)) {
            Ok(v) => v,
            Err(p) => {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_else(|| "panic".into());
                serde_json::json!({"file": name(&f), "panic": msg})
            }
        };
        println!("{line}");
    }
}

fn name(f: &Path) -> String {
    f.file_name().unwrap().to_string_lossy().into_owned()
}

fn run(f: &Path, out: &Path, fonts: &[Vec<u8>]) -> serde_json::Value {
    let bytes = std::fs::read(f).unwrap();
    let mut ed = match Editor::open(bytes, fonts.iter().cloned()) {
        Ok(e) => e,
        Err(e) => return serde_json::json!({"file": name(f), "error": e}),
    };
    let originals: Vec<(PartKind, String)> = [PartKind::Content, PartKind::Styles, PartKind::Meta]
        .into_iter()
        .filter_map(|k| ed.source(k).map(|s| (k, s.to_owned())))
        .collect();
    let maps = ed.map_mismatches();
    let locked = ed.locked();
    let n = ed.input().paras().len();
    let mut now = 0.0;
    let (mut typed, mut split, mut joined) = (0, 0, 0);
    // Type into every fifth paragraph, in the middle.
    let mut flat = 0;
    while flat < n {
        now += 50.0;
        let len = ed.para_len(flat);
        if ed.insert((flat, len / 2), MARK, now).ok {
            typed += 1;
        }
        flat += 5;
    }
    // Enter in the middle of the longest paragraph not typed into (or at
    // the start of the first), then Backspace it away and press Enter again
    // (so the file has one new paragraph).
    let longest = (0..ed.input().paras().len())
        .filter(|f| f % 5 != 0)
        .max_by_key(|f| ed.para_len(*f));
    let target = longest
        .map(|f| (f, ed.para_len(f) / 2))
        .or((n > 0).then_some((0, 0)));
    if let Some((longest, mid)) = target {
        now += 2000.0;
        if ed.split((longest, mid), now).ok {
            split += 1;
            now += 2000.0;
            if ed
                .delete((longest, ed.para_len(longest)), (longest + 1, 0), now)
                .ok
            {
                joined += 1;
            }
            now += 2000.0;
            ed.split((longest, mid), now);
        }
    }
    let s = match ed.save() {
        Ok(s) => s,
        Err(e) => return serde_json::json!({"file": name(f), "maps": maps, "save_error": e}),
    };
    let w = skriv_odf::Written {
        bytes: s.bytes.clone(),
        content_xml: s.content_xml.clone(),
        styles_xml: s.styles_xml.clone(),
        meta_xml: s.meta_xml.clone(),
        stats: Default::default(),
    };
    let r = skriv_fidelity::structural::compare_edited(&originals, &w, &s.touched);
    let (ok, total) = r
        .untouched
        .values()
        .fold((0, 0), |(o, t), v| (o + v.ok, t + v.total));
    std::fs::write(out.join(name(f)), &s.bytes).unwrap();
    let reopened = Editor::open(s.bytes.clone(), fonts.iter().cloned())
        .map(|e| {
            e.input()
                .paras()
                .iter()
                .map(|p| p.text.matches(MARK).count())
                .sum::<usize>()
        })
        .map_err(|e| e.to_string());
    serde_json::json!({
        "file": name(f),
        "paras": n,
        "maps": maps,
        "locked": locked,
        "typed": typed,
        "split": split,
        "joined": joined,
        "untouched": [ok, total],
        "notes": r.notes.iter().take(3).collect::<Vec<_>>(),
        "reopened": reopened.as_ref().ok(),
        "reopen_error": reopened.err(),
    })
}
