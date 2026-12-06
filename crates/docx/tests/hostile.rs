// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Hostile and degenerate packages: deep nesting, self-referencing notes,
//! absurd table spans, zip bombs. The wasm build aborts on any panic or
//! stack overflow and has a stack of about 1 MB, so each import runs on a
//! thread with that much stack: parse, readers, ODF reader, writers, drop.

mod common;

use std::io::Write;

use common::*;
use skriv_docx::{docx_to_odt, odt_to_docx};

/// Run `f` on a thread with a 1 MB stack, as in the browser.
fn small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .expect("panicked or overflowed on a 1 MB stack")
}

/// The whole round trip; an error from the reader is fine, a crash is not.
fn through(bytes: Vec<u8>) -> Option<skriv_docx::Converted> {
    small_stack(move || {
        let c = docx_to_odt(&bytes).ok()?;
        let _ = skriv_odf::read(c.odt.clone());
        let _ = odt_to_docx(&c.odt, Some(&bytes));
        Some(c)
    })
}

fn nest(open: &str, close: &str, n: usize, inner: &str) -> String {
    format!("{}{inner}{}", open.repeat(n), close.repeat(n))
}

#[test]
fn deep_nesting_does_not_overflow_a_small_stack() {
    let r = |t: &str| format!("<w:r><w:t>{t}</w:t></w:r>");
    let cases = [
        // Inside the limit: still imported. Outside: refused with an error.
        (
            "ins",
            format!(
                "<w:p>{}</w:p>",
                nest(
                    "<w:ins w:id=\"1\" w:author=\"a\">",
                    "</w:ins>",
                    150,
                    &r("x")
                )
            ),
        ),
        (
            "ins-over",
            format!(
                "<w:p>{}</w:p>",
                nest(
                    "<w:ins w:id=\"1\" w:author=\"a\">",
                    "</w:ins>",
                    5000,
                    &r("x")
                )
            ),
        ),
        (
            "hyperlink",
            format!(
                "<w:p>{}</w:p>",
                nest(
                    "<w:hyperlink w:anchor=\"a\">",
                    "</w:hyperlink>",
                    3000,
                    &r("x")
                )
            ),
        ),
        (
            "sdt",
            nest(
                "<w:sdt><w:sdtContent>",
                "</w:sdtContent></w:sdt>",
                10000,
                "<w:p/>",
            ),
        ),
        (
            "sdt-ok",
            nest(
                "<w:sdt><w:sdtContent>",
                "</w:sdtContent></w:sdt>",
                90,
                "<w:p><w:r><w:t>x</w:t></w:r></w:p>",
            ),
        ),
        (
            "tables",
            nest(
                "<w:tbl><w:tr><w:tc>",
                "</w:tc></w:tr></w:tbl>",
                60,
                "<w:p><w:r><w:t>x</w:t></w:r></w:p>",
            ),
        ),
        (
            "tables-over",
            nest(
                "<w:tbl><w:tr><w:tc>",
                "</w:tc></w:tr></w:tbl>",
                2000,
                "<w:p/>",
            ),
        ),
        ("unknown", nest("<w:foo>", "</w:foo>", 300_000, "")),
    ];
    for (name, body) in cases {
        let bytes = docx(&body, "", &[], &[]);
        let c = through(bytes);
        if name.ends_with("-ok") || matches!(name, "ins" | "tables") {
            assert!(c.is_some(), "{name} within the limit should import");
        } else {
            assert!(c.is_none(), "{name} beyond the limit should be refused");
        }
    }
}

fn notes_part(xml: &str) -> String {
    format!("<w:footnotes {NS}>{xml}</w:footnotes>")
}

#[test]
fn a_footnote_that_refers_to_itself_is_left_out() {
    let notes = notes_part(
        "<w:footnote w:id=\"2\"><w:p><w:r><w:footnoteReference w:id=\"2\"/></w:r></w:p></w:footnote>\
         <w:footnote w:id=\"3\"><w:p><w:r><w:footnoteReference w:id=\"4\"/></w:r></w:p></w:footnote>\
         <w:footnote w:id=\"4\"><w:p><w:r><w:footnoteReference w:id=\"3\"/></w:r></w:p></w:footnote>",
    );
    let body = "<w:p><w:r><w:t>a</w:t></w:r><w:r><w:footnoteReference w:id=\"2\"/></w:r>\
                <w:r><w:footnoteReference w:id=\"3\"/></w:r></w:p>";
    let bytes = docx(
        body,
        "",
        &[("word/footnotes.xml", &notes)],
        &[("rIdN", "footnotes", "footnotes.xml")],
    );
    let c = through(bytes).expect("imports");
    assert!(
        c.notes.iter().any(|n| n.contains("refers to itself")),
        "{:?}",
        c.notes
    );
}

fn table_with(grid: &str, cell_pr: &str) -> Vec<u8> {
    let body = format!(
        "<w:tbl><w:tblGrid>{grid}</w:tblGrid><w:tr><w:tc><w:tcPr>{cell_pr}</w:tcPr><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc>\
         <w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"
    );
    docx(&body, "", &[], &[])
}

#[test]
fn absurd_table_spans_are_clamped() {
    let big = [
        "1000000000",
        "9223372036854775807",
        "-1",
        "-9223372036854775808",
        "65536",
    ];
    for v in big {
        for pr in [
            format!("<w:gridSpan w:val=\"{v}\"/>"),
            format!("<w:gridBefore w:val=\"{v}\"/>"),
        ] {
            let bytes = table_with("<w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"1000\"/>", &pr);
            let bytes2 = {
                // gridBefore/gridAfter live in the row's properties.
                let body = format!(
                    "<w:tbl><w:tr><w:trPr><w:gridBefore w:val=\"{v}\"/><w:gridAfter w:val=\"{v}\"/></w:trPr>\
                     <w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"
                );
                docx(&body, "", &[], &[])
            };
            for b in [bytes, bytes2] {
                let t = std::time::Instant::now();
                let c = through(b);
                assert!(t.elapsed().as_secs() < 10, "{v} {pr}: too slow");
                assert!(c.is_some(), "{v} {pr}: should import");
            }
        }
    }
}

#[test]
fn a_huge_table_grid_is_clamped() {
    let grid = "<w:gridCol w:w=\"10\"/>".repeat(200_000);
    let c = through(table_with(&grid, ""));
    assert!(c.is_some());
}

fn zip_with(extra: impl FnOnce(&mut zip::ZipWriter<std::io::Cursor<Vec<u8>>>)) -> Vec<u8> {
    let base = docx("<w:p><w:r><w:t>hello</w:t></w:r></w:p>", "", &[], &[]);
    let pkg = skriv_docx::pkg::Package::open(&base).unwrap();
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (n, d) in &pkg.parts {
        z.start_file(n.as_str(), o).unwrap();
        z.write_all(d).unwrap();
    }
    extra(&mut z);
    z.finish().unwrap().into_inner()
}

#[test]
fn an_oversized_unneeded_part_is_skipped_not_held() {
    let bytes = zip_with(|z| {
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        z.start_file("customXml/junk.bin", o).unwrap();
        let chunk = vec![0u8; 1 << 20];
        for _ in 0..(skriv_docx::pkg::MAX_PART_BYTES >> 20) + 2 {
            z.write_all(&chunk).unwrap();
        }
    });
    assert!(bytes.len() < 4 << 20, "the bomb itself is small");
    let pkg = skriv_docx::pkg::Package::open(&bytes).unwrap();
    assert!(!pkg.has("customXml/junk.bin"));
    assert!(pkg.has("word/document.xml"));
    assert!(docx_to_odt(&bytes).is_ok());
}

#[test]
fn an_oversized_xml_part_is_an_error() {
    let bytes = zip_with(|z| {
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        z.start_file("word/huge.xml", o).unwrap();
        let chunk = vec![b' '; 1 << 20];
        for _ in 0..(skriv_docx::pkg::MAX_PART_BYTES >> 20) + 2 {
            z.write_all(&chunk).unwrap();
        }
    });
    assert!(skriv_docx::pkg::Package::open(&bytes).is_err());
}

#[test]
fn an_unsupported_compression_on_an_unneeded_part_does_not_block_opening() {
    let mut bytes = zip_with(|z| {
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        z.start_file("customXml/odd.bin", o).unwrap();
        z.write_all(b"ZZZZ-marker-ZZZZ").unwrap();
    });
    // Rewrite the compression method (offset 8 in the local header, 10 in
    // the central directory) of that entry to 99 (AES).
    let name = b"customXml/odd.bin";
    let mut hits = 0;
    for i in 0..bytes.len().saturating_sub(46 + name.len()) {
        if &bytes[i..i + 4] == b"PK\x03\x04" && &bytes[i + 30..i + 30 + name.len()] == name {
            bytes[i + 8] = 99;
            hits += 1;
        }
        if &bytes[i..i + 4] == b"PK\x01\x02" && &bytes[i + 46..i + 46 + name.len()] == name {
            bytes[i + 10] = 99;
            hits += 1;
        }
    }
    assert_eq!(hits, 2);
    let c = docx_to_odt(&bytes).expect("opens despite the odd part");
    assert!(!c.odt.is_empty());
}
