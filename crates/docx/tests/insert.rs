// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The Indsæt features through DOCX: links, tables of contents and date
//! and time fields, written from an ODT (as the editor saves it) and read
//! back. The packages must pass the structural checks of `common`
//! (relationships, element order against ECMA-376's sequences).

mod common;

use std::io::{Cursor, Write};

use common::*;
use skriv_docx::{docx_to_odt, odt_to_docx};
use skriv_model::*;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const NS_ODF: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" office:version="1.3""#;

/// The styles an editor-saved document has: Standard, headings, the
/// contents styles and the link styles.
const STYLES: &str = concat!(
    r#"<style:default-style style:family="paragraph"><style:text-properties fo:language="da" fo:country="DK"/></style:default-style>"#,
    r#"<style:style style:name="Standard" style:family="paragraph" style:class="text"/>"#,
    r#"<style:style style:name="Heading" style:family="paragraph" style:parent-style-name="Standard"><style:text-properties fo:font-size="14pt"/></style:style>"#,
    r#"<style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:parent-style-name="Heading" style:default-outline-level="1"/>"#,
    r#"<style:style style:name="Heading_20_2" style:display-name="Heading 2" style:family="paragraph" style:parent-style-name="Heading" style:default-outline-level="2"/>"#,
    r#"<style:style style:name="Contents_20_Heading" style:display-name="Contents Heading" style:family="paragraph" style:parent-style-name="Heading"/>"#,
    r#"<style:style style:name="Contents_20_1" style:display-name="Contents 1" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties><style:tab-stops><style:tab-stop style:position="16cm" style:type="right" style:leader-style="dotted" style:leader-text="."/></style:tab-stops></style:paragraph-properties></style:style>"#,
    r#"<style:style style:name="Contents_20_2" style:display-name="Contents 2" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:margin-left="0.5cm"><style:tab-stops><style:tab-stop style:position="15.5cm" style:type="right" style:leader-style="dotted" style:leader-text="."/></style:tab-stops></style:paragraph-properties></style:style>"#,
    r##"<style:style style:name="Internet_20_link" style:display-name="Internet link" style:family="text"><style:text-properties fo:color="#000080" style:text-underline-style="solid" style:text-underline-width="auto" style:text-underline-color="font-color"/></style:style>"##,
    r##"<style:style style:name="Visited_20_Internet_20_Link" style:display-name="Visited Internet Link" style:family="text"><style:text-properties fo:color="#800000" style:text-underline-style="solid" style:text-underline-width="auto" style:text-underline-color="font-color"/></style:style>"##,
    r#"<style:style style:name="Index_20_Link" style:display-name="Index Link" style:family="text"/>"#,
);

/// An ODT whose body is `body` and whose automatic styles are `auto`.
fn odt(body: &str, auto: &str) -> Vec<u8> {
    odt_with(body, auto, "")
}

/// As [`odt`], with `more` added to the document's named styles (data styles).
fn odt_with_styles(body: &str, more: &str) -> Vec<u8> {
    odt_with(body, "", more)
}

fn odt_with(body: &str, auto: &str, more: &str) -> Vec<u8> {
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {NS_ODF}><office:scripts/><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"#
    );
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles {NS_ODF}><office:styles>{STYLES}{more}</office:styles><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2.5cm" fo:margin-right="2.5cm"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles></office:document-styles>"#
    );
    let manifest = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.text"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/></manifest:manifest>"#;
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default();
    z.start_file("mimetype", stored).unwrap();
    z.write_all(b"application/vnd.oasis.opendocument.text")
        .unwrap();
    for (n, x) in [
        ("content.xml", content.as_str()),
        ("styles.xml", styles.as_str()),
        ("META-INF/manifest.xml", manifest),
    ] {
        z.start_file(n, deflated).unwrap();
        z.write_all(x.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn document_xml(docx: &[u8]) -> String {
    let pkg = skriv_docx::pkg::Package::open(docx).unwrap();
    pkg.get_str("word/document.xml").unwrap().to_owned()
}

fn rels_xml(docx: &[u8]) -> String {
    let pkg = skriv_docx::pkg::Package::open(docx).unwrap();
    pkg.get_str("word/_rels/document.xml.rels")
        .unwrap()
        .to_owned()
}

/// The links of the first paragraph that has any.
fn links(doc: &Document) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for p in paras(&doc.body) {
        for i in &p.content {
            if let Inline::Link(l) = i {
                out.push((l.href().unwrap_or("").to_owned(), {
                    let mut s = String::new();
                    for c in &l.content {
                        c.push_plain_text(&mut s);
                    }
                    s
                }));
            }
        }
    }
    out
}

#[test]
fn a_link_is_a_hyperlink_with_an_external_relationship() {
    let link = |href: &str, text: &str| {
        format!(
            r#"<text:a xlink:type="simple" xlink:href="{href}" text:style-name="Internet_20_link" text:visited-style-name="Visited_20_Internet_20_Link">{text}</text:a>"#
        )
    };
    let body = format!(
        r#"<text:p text:style-name="Standard">Se {} og {} og {}.</text:p>"#,
        link("https://example.org/a?x=1&amp;y=2", "siden"),
        link("mailto:navn@firma.dk", "mailen"),
        link("#Afsnit", "afsnittet")
    );
    let bookmark = r#"<text:h text:style-name="Heading_20_1" text:outline-level="1"><text:bookmark-start text:name="Afsnit"/>Afsnit<text:bookmark-end text:name="Afsnit"/></text:h>"#;
    let odt = odt(&format!("{body}{bookmark}"), "");
    let d = odt_to_docx(&odt, None).unwrap();
    let problems = validate(&d);
    assert!(problems.is_empty(), "{problems:#?}");
    let xml = document_xml(&d);
    // The two outside addresses have relationships, the third an anchor.
    assert_eq!(xml.matches("<w:hyperlink r:id=").count(), 2, "{xml}");
    assert!(xml.contains("<w:hyperlink w:anchor=\"Afsnit\""), "{xml}");
    let rels = rels_xml(&d);
    assert!(
        rels.contains("Target=\"https://example.org/a?x=1&amp;y=2\""),
        "{rels}"
    );
    assert!(rels.contains("Target=\"mailto:navn@firma.dk\""), "{rels}");
    assert_eq!(rels.matches("TargetMode=\"External\"").count(), 2, "{rels}");
    assert!(rels.contains("relationships/hyperlink\""), "{rels}");
    // The link text is in runs inside the hyperlink, styled as "Hyperlink".
    assert!(xml.contains("<w:rStyle w:val=\"Hyperlink\"/>"), "{xml}");
    // Read back: the same three links, in the same order.
    let back = model(&d);
    assert_eq!(
        links(&back.doc),
        [
            (
                "https://example.org/a?x=1&y=2".to_owned(),
                "siden".to_owned()
            ),
            ("mailto:navn@firma.dk".to_owned(), "mailen".to_owned()),
            ("#Afsnit".to_owned(), "afsnittet".to_owned()),
        ]
    );
}

#[test]
fn a_docx_link_reads_into_text_a_and_survives_a_second_round() {
    let body = r#"<w:p><w:r><w:t xml:space="preserve">Se </w:t></w:r><w:hyperlink r:id="rIdH" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>siden</w:t></w:r></w:hyperlink></w:p>"#;
    let d = docx(
        body,
        r#"<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style>"#,
        &[],
        &[("rIdH", "hyperlink", "https://example.org/")],
    );
    let m = model(&d);
    assert_eq!(
        links(&m.doc),
        [("https://example.org/".to_owned(), "siden".to_owned())]
    );
    let c = docx_to_odt(&d).unwrap();
    let d2 = odt_to_docx(&c.odt, Some(&d)).unwrap();
    assert!(validate_with(&d2, false).is_empty());
    assert_eq!(links(&model(&d2).doc), links(&m.doc));
}

fn fields(doc: &Document) -> Vec<(FieldKind, Option<String>, bool)> {
    let mut out = Vec::new();
    for p in paras(&doc.body) {
        for i in &p.content {
            if let Inline::Field(f) = i {
                let fmt = f
                    .attrs
                    .get("style:data-style-name")
                    .and_then(|n| skriv_model::datefmt::find(&doc.styles, n))
                    .map(|d| d.picture());
                out.push((f.kind, fmt, f.attrs.get("text:fixed") == Some("false")));
            }
        }
    }
    out
}

const DATE_STYLES: &str = r#"<number:date-style style:name="Skriv_dato_lang" number:language="da" number:country="DK"><number:day/><number:text>. </number:text><number:month number:textual="true" number:style="long"/><number:text> </number:text><number:year number:style="long"/></number:date-style><number:time-style style:name="Skriv_tid_kl" number:language="da" number:country="DK"><number:text>kl. </number:text><number:hours number:style="long"/><number:text>.</number:text><number:minutes number:style="long"/></number:time-style>"#;

#[test]
fn date_and_time_fields_are_date_and_time_fields_with_their_picture() {
    let body = r#"<text:p text:style-name="Standard">Dato <text:date style:data-style-name="Skriv_dato_lang" text:date-value="2026-12-04" text:fixed="false">4. december 2026</text:date>, <text:time style:data-style-name="Skriv_tid_kl" text:time-value="18:16:05" text:fixed="false">kl. 18.16</text:time>, <text:date style:data-style-name="Skriv_dato_lang" text:date-value="2020-01-02" text:fixed="true">2. januar 2020</text:date>.</text:p>"#;
    let odt = odt_with_styles(body, DATE_STYLES);
    let d = odt_to_docx(&odt, None).unwrap();
    let problems = validate(&d);
    assert!(problems.is_empty(), "{problems:#?}");
    let xml = document_xml(&d);
    assert!(
        xml.contains("<w:fldSimple w:instr=\" DATE \\@ &quot;d. MMMM yyyy&quot; \">"),
        "{xml}"
    );
    assert!(
        xml.contains("<w:fldSimple w:instr=\" TIME \\@ &quot;&apos;kl. &apos;HH.mm&quot; \">")
            || xml.contains("<w:fldSimple w:instr=\" TIME \\@ &quot;'kl. 'HH.mm&quot; \">"),
        "{xml}"
    );
    // The fixed one is just its text.
    assert_eq!(xml.matches("<w:fldSimple").count(), 2, "{xml}");
    assert!(xml.contains("2. januar 2020"));
    // Read back: two automatic fields, the same pictures.
    let back = model(&d);
    assert_eq!(
        fields(&back.doc),
        [
            (FieldKind::Date, Some("d. MMMM yyyy".to_owned()), true),
            (FieldKind::Time, Some("'kl. 'HH.mm".to_owned()), true),
        ]
    );
}

#[test]
fn a_word_date_field_reads_as_an_automatic_date_and_survives_a_second_round() {
    let body = r#"<w:p><w:r><w:t xml:space="preserve">Den </w:t></w:r><w:fldSimple w:instr=" DATE \@ &quot;dddd 'den' d. MMMM yyyy&quot; "><w:r><w:t>fredag den 4. december 2026</w:t></w:r></w:fldSimple><w:r><w:t xml:space="preserve"> kl. </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> TIME \@ "HH:mm" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>18:16</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
    let d = docx(body, "", &[], &[]);
    let m = model(&d);
    assert_eq!(
        fields(&m.doc),
        [
            (
                FieldKind::Date,
                Some("dddd' den 'd. MMMM yyyy".to_owned()),
                true
            ),
            (FieldKind::Time, Some("HH:mm".to_owned()), true),
        ]
    );
    let c = docx_to_odt(&d).unwrap();
    let d2 = odt_to_docx(&c.odt, Some(&d)).unwrap();
    assert!(validate_with(&d2, false).is_empty());
    assert_eq!(fields(&model(&d2).doc), fields(&m.doc));
    let xml = document_xml(&d2);
    assert!(xml.contains(" DATE \\@ &quot;dddd"), "{xml}");
    assert!(xml.contains(" TIME \\@ &quot;HH:mm&quot; "), "{xml}");
}

fn toc_sections(doc: &Document) -> Vec<Vec<String>> {
    fn walk(blocks: &[Block], out: &mut Vec<Vec<String>>) {
        for b in blocks {
            if let Block::Section(s) = b {
                if s.is_toc() {
                    out.push(
                        s.blocks
                            .iter()
                            .filter_map(|b| match b {
                                Block::Paragraph(p) => Some(p.plain_text()),
                                _ => None,
                            })
                            .collect(),
                    );
                } else {
                    walk(&s.blocks, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(&doc.body, &mut out);
    out
}

#[test]
fn a_table_of_contents_is_an_sdt_with_a_toc_field_and_comes_back_as_one() {
    let odt = std::fs::read("../../fidelity/corpus/generated/table-of-contents.odt").unwrap();
    let d = odt_to_docx(&odt, None).unwrap();
    let problems = validate(&d);
    assert!(problems.is_empty(), "{problems:#?}");
    let xml = document_xml(&d);
    assert_eq!(xml.matches("<w:sdt>").count(), 1, "{xml}");
    assert!(xml.contains("<w:docPartGallery w:val=\"Table of Contents\"/><w:docPartUnique/>"));
    assert!(xml.contains("TOC \\o &quot;1-9&quot; \\h \\z \\u"), "{xml}");
    // The field begins once, separates once and ends once.
    for t in ["begin", "separate", "end"] {
        assert_eq!(
            xml.matches(&format!("<w:fldChar w:fldCharType=\"{t}\"/>"))
                .count(),
            1,
            "{t}"
        );
    }
    // The entries are links to the headings' bookmarks, in the TOC styles.
    assert!(xml.contains("<w:hyperlink w:anchor=\"__RefHeading___Toc44_2596841277\""));
    assert!(xml.contains("<w:pStyle w:val=\"TOCHeading\"/>"));
    assert!(xml.contains("<w:pStyle w:val=\"TOC1\"/>"));
    // Read back: a table of contents with the same title and entries.
    let back = model(&d);
    let want = vec![
        "Table of Contents".to_owned(),
        "Indledning\t1".to_owned(),
        "Baggrund\t1".to_owned(),
        "Vurdering\t1".to_owned(),
        "Konklusion\t1".to_owned(),
    ];
    assert_eq!(toc_sections(&back.doc), std::slice::from_ref(&want));
    // A second trip doesn't grow it (the paragraph that ends the field is not an entry).
    let c = docx_to_odt(&d).unwrap();
    let d2 = odt_to_docx(&c.odt, Some(&d)).unwrap();
    assert!(validate_with(&d2, false).is_empty());
    assert_eq!(toc_sections(&model(&d2).doc), [want]);
    assert_eq!(document_xml(&d2).matches("<w:sdt>").count(), 1);
}

#[test]
fn a_cell_background_that_is_not_hex_is_not_written_as_a_fill() {
    let auto = r##"<style:style style:name="ce1" style:family="table-cell"><style:table-cell-properties fo:background-color="#zzzzzz"/></style:style><style:style style:name="ce2" style:family="table-cell"><style:table-cell-properties fo:background-color="#a1b2c3"/></style:style>"##;
    let body = r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell table:style-name="ce1" office:value-type="string"><text:p>a</text:p></table:table-cell><table:table-cell table:style-name="ce2" office:value-type="string"><text:p>b</text:p></table:table-cell></table:table-row></table:table><text:p/>"#;
    let out = odt_to_docx(&odt(body, auto), None).unwrap();
    let xml = document_xml(&out);
    assert!(!xml.contains("zzzzzz") && !xml.contains("ZZZZZZ"), "{xml}");
    assert!(xml.contains("w:fill=\"A1B2C3\""), "{xml}");
}
