// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Make `insert-demo.odt` and `insert-demo.docx` in a directory from the
//! letter: a link, a table of contents, a date and a time field.
//! `insert_demo <letter.odt> <out-dir>`; open them in LibreOffice to check.

use skriv_model::datefmt::Clock;

fn main() {
    let mut a = std::env::args().skip(1);
    let letter = a.next().expect("the letter .odt");
    let out = a.next().expect("an output directory");
    let bytes = std::fs::read(letter).expect("readable");
    let mut ed =
        skriv_editor::Editor::open(bytes, skriv_layout::fonts::test_fonts()).expect("opens");
    let clock = Clock {
        year: 2026,
        month: 12,
        day: 4,
        hour: 18,
        minute: 16,
        second: 5,
    };
    let at = ed
        .input()
        .paras()
        .iter()
        .position(|p| p.text.chars().count() > 60 && !ed.toc_at(0))
        .expect("a paragraph");
    // Back to front, so the offsets stay where they were.
    let r = ed.insert_date_time((at, 10), "tid-kl", true, &clock, 1.0);
    assert!(r.ok, "{:?}", r.error);
    let r = ed.insert_date_time((at, 5), "dato-lang", true, &clock, 2.0);
    assert!(r.ok, "{:?}", r.error);
    let r = ed.set_link((at, 0), (at, 4), "", "https://example.org/", 3.0);
    assert!(r.ok, "{:?}", r.error);
    let r = ed.insert_toc((at, 0), 4.0);
    assert!(r.ok, "{:?}", r.error);
    let saved = ed.save().expect("saves");
    std::fs::write(format!("{out}/insert-demo.odt"), &saved.bytes).unwrap();
    let docx = skriv_docx::odt_to_docx(&saved.bytes, None).expect("converts");
    std::fs::write(format!("{out}/insert-demo.docx"), docx).unwrap();
}
