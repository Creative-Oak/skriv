// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Numbered captions and cross-references: `SEQ`, `REF`, `PAGEREF` and
//! `NOTEREF` fields with the `_Ref` bookmarks they point at, read as the
//! ODF fields and written back the way Word writes them.

mod common;

use common::*;
use skriv_docx::{docx_to_odt, odt_to_docx};

fn document_xml(bytes: &[u8]) -> String {
    let pkg = skriv_docx::pkg::Package::open(bytes).unwrap();
    String::from_utf8(pkg.get("word/document.xml").unwrap().to_vec()).unwrap()
}

fn content_xml(odt: &[u8]) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(odt)).unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut z.by_name("content.xml").unwrap(), &mut s).unwrap();
    s
}

/// What Word writes for a caption and its references: a simple SEQ field,
/// the label and number bookmarked as `_Ref…`, and complex REF, PAGEREF
/// fields.
fn word_like() -> Vec<u8> {
    let body = r#"
<w:p><w:pPr><w:pStyle w:val="Caption"/></w:pPr><w:bookmarkStart w:id="0" w:name="_Ref100200300"/><w:r><w:t xml:space="preserve">Figure </w:t></w:r><w:fldSimple w:instr=" SEQ Figure \* ARABIC "><w:r><w:rPr><w:noProof/></w:rPr><w:t>1</w:t></w:r></w:fldSimple><w:bookmarkEnd w:id="0"/><w:r><w:t>: A map</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> REF _Ref100200300 \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Figure 1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> on page </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGEREF _Ref100200300 \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t>.</w:t></w:r></w:p>"#;
    docx(body, "", &[], &[])
}

#[test]
fn word_captions_and_references_are_read_as_odf_fields() {
    let c = docx_to_odt(&word_like()).unwrap();
    let x = content_xml(&c.odt);
    assert!(x.contains("<text:sequence text:name=\"Figure\""), "{x}");
    assert!(x.contains("ooow:Figure+1"), "{x}");
    assert!(
        x.contains("text:reference-format=\"text\" text:ref-name=\"_Ref100200300\""),
        "{x}"
    );
    assert!(
        x.contains("text:reference-format=\"page\" text:ref-name=\"_Ref100200300\""),
        "{x}"
    );
    assert!(
        x.contains("<text:bookmark-start text:name=\"_Ref100200300\"/>"),
        "{x}"
    );
}

#[test]
fn a_word_caption_survives_a_round_trip() {
    let orig = word_like();
    let c = docx_to_odt(&orig).unwrap();
    let back = odt_to_docx(&c.odt, Some(&orig)).unwrap();
    assert!(validate(&back).is_empty(), "{:?}", validate(&back));
    let d = document_xml(&back);
    assert!(d.contains("SEQ Figure \\* ARABIC"), "{d}");
    assert!(d.contains("REF _Ref100200300 \\h"), "{d}");
    assert!(d.contains("PAGEREF _Ref100200300 \\h"), "{d}");
    assert!(d.contains("w:name=\"_Ref100200300\""), "{d}");
    // And once more: the same fields.
    let again = docx_to_odt(&back).unwrap();
    let x = content_xml(&again.odt);
    assert!(x.contains("<text:sequence text:name=\"Figure\""));
    assert!(x.contains("text:reference-format=\"page\""));
}

#[test]
fn libreoffice_fields_become_word_fields() {
    let odt = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/odt/captions-and-references.odt"),
    )
    .unwrap();
    let out = odt_to_docx(&odt, None).unwrap();
    let errors = validate(&out);
    assert!(errors.is_empty(), "{errors:?}");
    let d = document_xml(&out);
    // The caption number is a simple SEQ field, as Word's Insert Caption.
    assert!(
        d.contains("<w:fldSimple w:instr=\" SEQ Figure \\* ARABIC \">"),
        "{d}"
    );
    // Every reference points at a bookmark the file has.
    let names: Vec<&str> = d
        .match_indices("w:name=\"_Ref")
        .map(|(i, _)| &d[i + 8..i + 8 + 13])
        .collect();
    assert!(!names.is_empty(), "no _Ref bookmark: {d}");
    for (i, _) in d
        .match_indices(" REF _Ref")
        .chain(d.match_indices(" PAGEREF _Ref"))
    {
        let at = d[i..].find("_Ref").unwrap() + i;
        let n = &d[at..at + 13];
        assert!(names.contains(&n), "{n} has no bookmark");
    }
    assert!(
        d.contains(" REF _Ref") && d.contains(" PAGEREF _Ref"),
        "{d}"
    );
}

#[test]
#[ignore]
fn dump_docx_sample() {
    let odt = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/odt/captions-and-references.odt"),
    )
    .unwrap();
    let out = odt_to_docx(&odt, None).unwrap();
    std::fs::write(std::env::var("DUMP").unwrap(), out).unwrap();
}
