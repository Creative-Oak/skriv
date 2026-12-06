// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use super::*;
use skriv_model::*;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0" xmlns:x="urn:example:foreign" office:version="1.4""#;

/// A content.xml in LibreOffice's style (no pretty-printing) touching every
/// Spike 1 feature, plus a foreign element and attribute.
fn content_xml() -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            "\n",
            r#"<office:document-content {ns}><office:scripts/><office:automatic-styles>"#,
            r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Heading_20_2"><style:text-properties fo:font-weight="bold" officeooo:rsid="00a1"/></style:style>"#,
            r#"<style:style style:name="co1" style:family="table-column"><style:table-column-properties style:column-width="4cm"/></style:style>"#,
            r#"<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1"><style:list-level-properties/></text:list-level-style-number><text:list-level-style-number text:level="2" style:num-format="a" text:display-levels="2"/></text:list-style>"#,
            r#"</office:automatic-styles><office:body><office:text>"#,
            r#"<text:sequence-decls><text:sequence-decl text:display-outline-level="0" text:name="Figure"/></text:sequence-decls>"#,
            r#"<text:tracked-changes text:track-changes="false"><text:changed-region xml:id="ct1" text:id="ct1"><text:deletion><office:change-info><dc:creator>Anna</dc:creator><dc:date>2026-01-01T10:00:00</dc:date></office:change-info><text:p>gone &amp; deleted</text:p></text:deletion></text:changed-region></text:tracked-changes>"#,
            r#"<text:h text:style-name="P1" text:outline-level="2" xml:id="id1">Overskrift <text:bookmark text:name="b1"/>én</text:h>"#,
            r#"<text:p text:style-name="Standard">A<text:s text:c="3"/>B<text:tab/>C<text:change text:change-id="ct1"/> &lt;x&gt; <text:span text:style-name="T1">span</text:span> <text:a xlink:type="simple" xlink:href="https://example.org/?a=1&amp;b=2">link</text:a> <text:page-number text:select-page="current">7</text:page-number> <text:bookmark-ref text:reference-format="page" text:ref-name="b1">1</text:bookmark-ref><office:annotation office:name="c1"><dc:creator>Bo</dc:creator><dc:date>2026-02-02T00:00:00</dc:date><text:p>a comment</text:p></office:annotation>commented<office:annotation-end office:name="c1"/><x:foreign x:a="1">foreign</x:foreign></text:p>"#,
            r#"<text:list text:style-name="L1"><text:list-item><text:p>one</text:p><text:list><text:list-item><text:p>one.a</text:p></text:list-item></text:list></text:list-item><text:list-header><text:p>header</text:p></text:list-header></text:list>"#,
            r#"<text:section text:style-name="Sect1" text:name="Section1"><text:p x:extra="kept">in section</text:p></text:section>"#,
            r#"<table:table table:name="Table1" table:style-name="Table1"><table:table-column table:style-name="co1" table:number-columns-repeated="2"/><table:table-header-rows><table:table-row><table:table-cell office:value-type="string"><text:p>h1</text:p></table:table-cell><table:table-cell><text:p>h2</text:p></table:table-cell></table:table-row></table:table-header-rows><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>wide</text:p></table:table-cell><table:covered-table-cell/></table:table-row></table:table>"#,
            r#"<text:p><draw:frame draw:name="Image1" text:anchor-type="as-char" svg:width="2cm" svg:height="1cm"><draw:image xlink:href="Pictures/a.png" xlink:type="simple"/><svg:title>Map of Aarhus</svg:title></draw:frame><text:sequence text:ref-name="refFigure0" text:name="Figure" text:formula="ooow:Figure+1" style:num-format="1">1</text:sequence></text:p>"#,
            r#"<text:p/>"#,
            r#"</office:text></office:body></office:document-content>"#,
        ),
        ns = NS
    )
}

fn styles_xml() -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            "\n",
            r#"<office:document-styles {ns}><office:styles>"#,
            r#"<style:default-style style:family="paragraph"><style:text-properties fo:language="da" fo:country="DK"/></style:default-style>"#,
            r#"<style:style style:name="Standard" style:family="paragraph" style:class="text"/>"#,
            r#"<style:style style:name="Heading" style:family="paragraph" style:parent-style-name="Standard"><style:text-properties style:font-name="Inter" fo:font-size="14pt"/></style:style>"#,
            r#"<style:style style:name="Heading_20_2" style:display-name="Heading 2" style:family="paragraph" style:parent-style-name="Heading" style:default-outline-level="2"/>"#,
            r#"<text:outline-style style:name="Outline"><text:outline-level-style text:level="1" style:num-format=""/></text:outline-style>"#,
            r#"</office:styles><office:automatic-styles><style:page-layout style:name="pm1"/></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles></office:document-styles>"#,
        ),
        ns = NS
    )
}

fn meta_xml() -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            "\n",
            r#"<office:document-meta {ns}><office:meta><dc:title>Prøve</dc:title><meta:user-defined meta:name="Afdeling">Teknik</meta:user-defined><meta:document-statistic meta:page-count="1"/></office:meta></office:document-meta>"#,
        ),
        ns = NS
    )
}

fn build_odt(content: &str, styles: &str, meta: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    w.start_file("mimetype", stored).unwrap();
    w.write_all(b"application/vnd.oasis.opendocument.text")
        .unwrap();
    for (name, data) in [
        ("content.xml", content.as_bytes()),
        ("styles.xml", styles.as_bytes()),
        ("meta.xml", meta.as_bytes()),
    ] {
        w.start_file(name, deflated).unwrap();
        w.write_all(data).unwrap();
    }
    for (name, data) in extra {
        w.start_file(*name, deflated).unwrap();
        w.write_all(data).unwrap();
    }
    w.start_file("META-INF/manifest.xml", deflated).unwrap();
    w.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.4"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/></manifest:manifest>"#).unwrap();
    w.finish().unwrap().into_inner()
}

fn sample() -> Vec<u8> {
    build_odt(
        &content_xml(),
        &styles_xml(),
        &meta_xml(),
        &[("skriv/extra.bin", b"\x00\x01opaque")],
    )
}

fn entry(bytes: &[u8], name: &str) -> Vec<u8> {
    package::Package::open(bytes.to_vec())
        .unwrap()
        .read(name)
        .unwrap()
        .unwrap()
}

#[test]
fn identity_round_trip_is_byte_identical_per_part() {
    let mut odt = read(sample()).unwrap();
    let w = odt.write().unwrap();
    assert_eq!(w.content_xml, content_xml());
    assert_eq!(w.styles_xml.as_deref(), Some(styles_xml().as_str()));
    assert_eq!(w.meta_xml.as_deref(), Some(meta_xml().as_str()));
    assert_eq!(w.stats.regenerated_nodes, 0);
    let orig = sample();
    for name in odt.part_names() {
        assert_eq!(entry(&w.bytes, name), entry(&orig, name), "{name}");
    }
    assert_eq!(odt.part_names()[0], "mimetype");
}

#[test]
fn regenerating_everything_reproduces_libreoffice_style_xml() {
    let mut odt = read(sample()).unwrap();
    touch_all(&mut odt.doc);
    let w = odt
        .write_with(WriteOptions {
            regenerate_text: true,
            ..Default::default()
        })
        .unwrap();
    assert!(w.stats.regenerated_nodes > 50);
    assert_eq!(w.content_xml, content_xml());
    assert_eq!(w.styles_xml.as_deref(), Some(styles_xml().as_str()));
    assert_eq!(w.meta_xml.as_deref(), Some(meta_xml().as_str()));
}

#[test]
fn model_understands_the_core_subset() {
    let mut odt = read(sample()).unwrap();
    let doc = &odt.doc;
    // tracked changes, heading, paragraph, list, section, table, frame para, empty para + sequence-decls
    assert_eq!(doc.body.len(), 9);
    let Block::Paragraph(h) = &doc.body[2] else {
        panic!()
    };
    assert_eq!(h.outline_level(), Some(2));
    assert_eq!(h.meta.id.as_str(), "id1");
    assert_eq!(h.plain_text(), "Overskrift én");
    assert_eq!(
        doc.styles.explain("paragraph", "P1").sentence(),
        "Heading 2 + bold added by hand"
    );
    let Block::Paragraph(p) = &doc.body[3] else {
        panic!()
    };
    assert!(p.plain_text().starts_with("A   B\tC <x> span link 7 1"));
    let field = p
        .content
        .iter()
        .find_map(|i| match i {
            Inline::Field(f) if f.kind == FieldKind::Reference => Some(f),
            _ => None,
        })
        .unwrap();
    assert_eq!((field.target(), field.format()), (Some("b1"), Some("page")));
    let ann = p
        .content
        .iter()
        .find_map(|i| match i {
            Inline::Annotation(a) => Some(a),
            _ => None,
        })
        .unwrap();
    assert_eq!(ann.author.as_deref(), Some("Bo"));
    assert!(
        p.content
            .iter()
            .any(|i| matches!(i, Inline::Opaque(s) if s.name.as_deref() == Some("x:foreign")))
    );
    let Block::Table(t) = &doc.body[6] else {
        panic!()
    };
    assert_eq!(t.columns().len(), 2);
    assert_eq!(t.rows().len(), 2);
    let width = doc.styles.resolve(
        "table-column",
        t.columns()[0].style_name().unwrap(),
        "style:table-column-properties",
        "style:column-width",
    );
    assert_eq!(width.unwrap().value, "4cm");
    let Block::TrackedChanges(tc) = &doc.body[1] else {
        panic!()
    };
    let RegionChild::Region(r) = &tc.children[0] else {
        panic!()
    };
    assert_eq!(r.change.kind, ChangeKind::Deletion);
    assert_eq!(r.change.info.author.as_deref(), Some("Anna"));
    assert_eq!(r.change_id(), Some("ct1"));
    let l = doc.styles.list_style("L1").unwrap();
    assert_eq!(l.level(2).unwrap().num_format(), Some("a"));
    assert_eq!(doc.meta.user_defined("Afdeling"), Some("Teknik"));
    let Block::Paragraph(fp) = &doc.body[7] else {
        panic!()
    };
    let Inline::Frame(f) = &fp.content[0] else {
        panic!()
    };
    assert_eq!(f.alt_text(), Some("Map of Aarhus"));
    let counts = feature_counts(&mut odt.doc);
    for f in [
        Feature::Heading,
        Feature::List,
        Feature::Table,
        Feature::Section,
        Feature::Frame,
        Feature::Field,
        Feature::Comment,
        Feature::TrackedChange,
        Feature::Bookmark,
        Feature::Style,
        Feature::ListStyle,
        Feature::Meta,
    ] {
        assert!(counts.get(&f).copied().unwrap_or(0) > 0, "{f:?}");
    }
}

#[test]
fn editing_one_paragraph_leaves_everything_else_verbatim() {
    let mut odt = read(sample()).unwrap();
    // Edit the list's first paragraph; the list itself stays clean.
    let paras = paragraphs_mut(&mut odt.doc);
    let target = paras.into_iter().find(|p| p.plain_text() == "one").unwrap();
    target.content.push(Inline::Text(Text::new(" & two")));
    target.meta.dirty = true;
    let w = odt.write().unwrap();
    let orig = content_xml();
    assert_eq!(
        w.content_xml,
        orig.replace("<text:p>one</text:p>", "<text:p>one &amp; two</text:p>")
    );
    assert_eq!(w.styles_xml.as_deref(), Some(styles_xml().as_str()));
    // styles.xml untouched → copied raw
    let orig_bytes = sample();
    assert_eq!(
        entry(&w.bytes, "styles.xml"),
        entry(&orig_bytes, "styles.xml")
    );
}

#[test]
fn scrambled_regeneration_changes_only_touched_elements() {
    let mut odt = read(sample()).unwrap();
    let paras = paragraphs_mut(&mut odt.doc);
    let target = paras
        .into_iter()
        .find(|p| p.plain_text() == "in section")
        .unwrap();
    target.meta.dirty = true;
    let w = odt
        .write_with(WriteOptions {
            scramble_regenerated: true,
            ..Default::default()
        })
        .unwrap();
    // A single attribute can't change order, so the bytes stay the same.
    assert_eq!(w.content_xml, content_xml());
    // One attribute: order can't change. Use the heading, which has three.
    let mut odt = read(sample()).unwrap();
    let Block::Paragraph(h) = &mut odt.doc.body[2] else {
        panic!()
    };
    h.meta.dirty = true;
    let w = odt
        .write_with(WriteOptions {
            scramble_regenerated: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        w.content_xml,
        content_xml().replace(
            r#"<text:h text:style-name="P1" text:outline-level="2" xml:id="id1">"#,
            r#"<text:h xml:id="id1" text:outline-level="2" text:style-name="P1">"#
        )
    );
}

#[test]
fn stamping_ids_patches_only_start_tags() {
    let mut odt = read(sample()).unwrap();
    stamp_ids(&mut odt.doc);
    let w = odt.write().unwrap();
    let tree = xml::parse(&w.content_xml).unwrap();
    let ids: Vec<_> = tree
        .descendants(tree.root)
        .into_iter()
        .filter(|&i| matches!(tree.node(i).name(), Some("text:p" | "text:h")))
        .map(|i| tree.node(i).attr("xml:id").map(str::to_owned))
        .collect();
    assert!(ids.iter().all(Option::is_some));
    assert!(ids.contains(&Some("id1".to_owned())), "existing IDs kept");
    // Removing the stamped attributes gives the original back.
    let mut stripped = w.content_xml.clone();
    while let Some(i) = stripped.find(" xml:id=\"sk-") {
        let j = stripped[i + 1..].find('"').unwrap() + i + 1;
        let k = stripped[j + 1..].find('"').unwrap() + j + 2;
        stripped.replace_range(i..k, "");
    }
    assert_eq!(stripped, content_xml());
}

#[test]
fn adding_user_defined_metadata_regenerates_only_meta() {
    let mut odt = read(sample()).unwrap();
    odt.doc.meta.set_user_defined("skriv:doc-id", "sk-123");
    let w = odt.write().unwrap();
    assert!(w.meta_xml.unwrap().contains(
        r#"<meta:user-defined meta:name="skriv:doc-id">sk-123</meta:user-defined></office:meta>"#
    ));
    assert_eq!(w.content_xml, content_xml());
}

#[test]
fn unknown_parts_survive_raw() {
    let mut odt = read(sample()).unwrap();
    let w = odt.write().unwrap();
    assert_eq!(entry(&w.bytes, "skriv/extra.bin"), b"\x00\x01opaque");
}

#[test]
fn wrong_namespace_binding_is_refused() {
    let bad = content_xml().replace(
        "urn:oasis:names:tc:opendocument:xmlns:text:1.0",
        "urn:example:not-text",
    );
    let odt = build_odt(&bad, &styles_xml(), &meta_xml(), &[]);
    assert!(matches!(read(odt), Err(Error::Namespace { .. })));
}

#[test]
fn spreadsheet_is_not_text() {
    let ods = content_xml()
        .replace("<office:text>", "<office:spreadsheet>")
        .replace("</office:text>", "</office:spreadsheet>");
    let odt = build_odt(&ods, &styles_xml(), &meta_xml(), &[]);
    assert!(matches!(read(odt), Err(Error::NotText(_))));
}

mod prop {
    use super::*;
    use proptest::prelude::*;

    fn arb_text() -> impl Strategy<Value = String> {
        proptest::string::string_regex("[a-zæøåA-Z0-9 <>&\"'.]{0,20}").unwrap()
    }

    fn arb_para() -> impl Strategy<Value = String> {
        (arb_text(), arb_text(), 0usize..4, any::<bool>()).prop_map(|(a, b, sp, span)| {
            let esc = |s: &str| {
                let mut o = String::new();
                xml::escape_text(s, xml::Dialect::default(), &mut o);
                o
            };
            let mut p = String::from("<text:p text:style-name=\"Standard\">");
            p.push_str(&esc(&a));
            if sp > 0 {
                p.push_str(&format!("<text:s text:c=\"{sp}\"/>"));
            }
            if span {
                p.push_str(&format!(
                    "<text:span text:style-name=\"T1\">{}</text:span>",
                    esc(&b)
                ));
            } else {
                p.push_str(&esc(&b));
            }
            p.push_str("</text:p>");
            p
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        /// For LibreOffice-style XML, identity and full regeneration both give
        /// the exact original bytes.
        #[test]
        fn identity_and_regeneration_agree(paras in proptest::collection::vec(arb_para(), 0..12)) {
            let content = content_xml().replace(
                "<text:p/>",
                &format!("<text:p/>{}", paras.concat()),
            );
            let bytes = build_odt(&content, &styles_xml(), &meta_xml(), &[]);
            let mut odt = read(bytes.clone()).unwrap();
            prop_assert_eq!(&odt.write().unwrap().content_xml, &content);
            let mut odt = read(bytes).unwrap();
            touch_all(&mut odt.doc);
            let w = odt.write_with(WriteOptions { regenerate_text: true, ..Default::default() }).unwrap();
            prop_assert_eq!(&w.content_xml, &content);
        }
    }
}

/// Found in Spike 3: deleting a child of an otherwise clean node must not
/// resurrect it. Without `children_changed`, the clean section was copied
/// whole from source, deleted paragraph included.
#[test]
fn deleting_a_child_of_a_clean_node_takes_effect() {
    let mut odt = read(sample()).unwrap();
    let sec = odt
        .doc
        .body
        .iter_mut()
        .find_map(|b| match b {
            Block::Section(s) => Some(s),
            _ => None,
        })
        .unwrap();
    sec.blocks.clear();
    sec.blocks.push(Block::Paragraph(Paragraph {
        meta: NodeMeta::new(),
        heading: false,
        attrs: Attrs::default(),
        content: vec![Inline::Text(Text::new("replacement"))],
    }));
    // A plain deletion: the section loses its only original child.
    let mut odt2 = read(sample()).unwrap();
    for b in &mut odt2.doc.body {
        if let Block::Section(s) = b {
            s.blocks.clear();
            s.meta.children_changed = true;
        }
    }
    let w = odt2.write().unwrap();
    assert!(
        !w.content_xml.contains("in section"),
        "deleted paragraph came back"
    );
    assert!(
        w.content_xml
            .contains(r#"<text:section text:style-name="Sect1" text:name="Section1">"#)
    );
    let w = odt.write().unwrap();
    assert!(w.content_xml.contains("replacement") && !w.content_xml.contains("in section"));
}

/// Master pages are read for layout only: reading them changes nothing, and
/// editing the body leaves `styles.xml` byte for byte as it was.
#[test]
fn master_pages_are_read_and_styles_xml_stays_untouched() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fidelity/corpus/generated/letterhead-letter-first-page.odt");
    let bytes = std::fs::read(path).unwrap();
    let mut odt = read(bytes.clone()).unwrap();
    let masters = odt.masters();
    let m = masters.iter().find(|m| m.name == "Standard").unwrap();
    assert!(m.header.is_some() && m.header_first.is_some());
    assert!(m.footer.is_some() && m.footer_first.is_some());
    assert!(m.layout.as_ref().unwrap().header.is_some());
    // The first-page header holds a paragraph with a picture frame.
    let first = m.header_first.as_ref().unwrap();
    assert!(first.display && !first.blocks.is_empty());
    // Edit the body and write: styles.xml is copied raw.
    let target = paragraphs_mut(&mut odt.doc)
        .into_iter()
        .find(|p| p.plain_text().starts_with("Anne"))
        .unwrap();
    target.content.push(Inline::Text(Text::new("!")));
    target.meta.dirty = true;
    let w = odt.write().unwrap();
    assert_eq!(entry(&w.bytes, "styles.xml"), entry(&bytes, "styles.xml"));
}

fn plain_para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        meta: NodeMeta::default(),
        heading: false,
        attrs: Attrs::default(),
        content: vec![Inline::Text(Text::new(text))],
    })
}

fn written_styles(odt: &mut Odt) -> String {
    odt.write().unwrap().styles_xml.unwrap()
}

/// A header added to a master page that had none is written in place,
/// the page layout gets room for it, and reading it back gives the text.
#[test]
fn masters_apply_adds_a_header_and_reads_back() {
    let mut odt = read(sample()).unwrap();
    odt.set_page_edits(
        vec![MasterEdit {
            master: "Standard".into(),
            slot: "header".into(),
            display: true,
            blocks: Some(vec![plain_para("Sidehoved")]),
        }],
        vec![],
    );
    let s = written_styles(&mut odt);
    assert!(
        s.contains("<style:header><text:p>Sidehoved</text:p></style:header>"),
        "{s}"
    );
    assert!(
        s.contains("<style:header-style>"),
        "layout lacks a header area: {s}"
    );
    let w = odt.write().unwrap();
    let back = read(w.bytes).unwrap();
    let m = back.masters();
    let h = m[0].header.as_ref().unwrap();
    assert!(h.display);
    assert_eq!(
        h.blocks
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => p.plain_text(),
                _ => String::new(),
            })
            .collect::<Vec<_>>(),
        ["Sidehoved"]
    );
    // Nothing else in styles.xml moved.
    assert!(s.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?>"#));
    assert!(s.contains(r#"<style:style style:name="Heading_20_2""#));
}

/// An existing header is replaced; a slot given no blocks is left alone;
/// the display flag is written as `style:display`.
#[test]
fn masters_apply_replaces_keeps_and_hides() {
    let mut odt = read(sample()).unwrap();
    odt.set_page_edits(
        vec![MasterEdit {
            master: "Standard".into(),
            slot: "footer".into(),
            display: true,
            blocks: Some(vec![plain_para("one")]),
        }],
        vec![],
    );
    let bytes = odt.write().unwrap().bytes;
    let mut odt2 = read(bytes).unwrap();
    odt2.set_page_edits(
        vec![
            MasterEdit {
                master: "Standard".into(),
                slot: "footer".into(),
                display: false,
                blocks: Some(vec![plain_para("two")]),
            },
            MasterEdit {
                master: "Standard".into(),
                slot: "header".into(),
                display: true,
                blocks: None,
            },
        ],
        vec![],
    );
    let s = written_styles(&mut odt2);
    assert!(
        s.contains(r#"<style:footer style:display="false"><text:p>two</text:p></style:footer>"#),
        "{s}"
    );
    assert!(!s.contains("one</text:p>"));
    assert!(!s.contains("<style:header>"), "{s}");
    // Slots keep ODF order: header-first before footer.
    let mut odt3 = read(odt2.write().unwrap().bytes).unwrap();
    odt3.set_page_edits(
        vec![MasterEdit {
            master: "Standard".into(),
            slot: "header-first".into(),
            display: true,
            blocks: Some(vec![plain_para("first")]),
        }],
        vec![],
    );
    let s = written_styles(&mut odt3);
    assert!(
        s.find("<style:header-first>").unwrap() < s.find("<style:footer ").unwrap(),
        "{s}"
    );
}

/// An unknown master page is skipped, not an error.
#[test]
fn masters_apply_ignores_an_unknown_master() {
    let mut odt = read(sample()).unwrap();
    odt.set_page_edits(
        vec![MasterEdit {
            master: "Nope".into(),
            slot: "header".into(),
            display: true,
            blocks: Some(vec![plain_para("x")]),
        }],
        vec![],
    );
    assert_eq!(written_styles(&mut odt), styles_xml());
}

/// Layout attributes are set and removed on `style:page-layout-properties`,
/// and the text is escaped.
#[test]
fn masters_apply_layout_attributes() {
    let mut odt = read(sample()).unwrap();
    odt.set_page_edits(
        vec![],
        vec![LayoutEdit {
            layout: "pm1".into(),
            attrs: vec![
                ("fo:page-width".into(), Some("29.7cm".into())),
                ("fo:page-height".into(), Some("21cm".into())),
                ("style:print-orientation".into(), Some("landscape".into())),
            ],
        }],
    );
    let s = written_styles(&mut odt);
    assert!(
        s.contains(r#"fo:page-width="29.7cm""#) && s.contains(r#"fo:page-height="21cm""#),
        "{s}"
    );
    let mut back = read(odt.write().unwrap().bytes).unwrap();
    let l = back.masters()[0].layout.clone().unwrap();
    assert_eq!(l.attrs.get("fo:page-width"), Some("29.7cm"));
    // Remove one again.
    back.set_page_edits(
        vec![],
        vec![LayoutEdit {
            layout: "pm1".into(),
            attrs: vec![("style:print-orientation".into(), None)],
        }],
    );
    let s2 = written_styles(&mut back);
    assert!(!s2.contains("print-orientation"), "{s2}");
    assert!(s2.contains(r#"fo:page-width="29.7cm""#));
}

/// No edits: styles.xml is byte for byte the input.
#[test]
fn masters_apply_with_no_edits_is_untouched() {
    let mut odt = read(sample()).unwrap();
    odt.set_page_edits(vec![], vec![]);
    assert_eq!(written_styles(&mut odt), styles_xml());
}

/// A content.xml whose body is `inner`, with the usual namespaces.
fn body_xml(inner: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {NS}><office:body><office:text>{inner}</office:text></office:body></office:document-content>"#
    )
}

/// Import, touch everything, regenerate and write on a 1 MiB stack (about
/// what wasm gets, and it aborts on overflow). The deep part must come back
/// verbatim, because past the depth limit it is an opaque slot.
fn deep_round_trip(inner: String) {
    let content = body_xml(&inner);
    let ok = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            let mut odt = read(build_odt(&content, &styles_xml(), &meta_xml(), &[])).unwrap();
            touch_all(&mut odt.doc);
            let w = odt
                .write_with(WriteOptions {
                    regenerate_text: true,
                    ..Default::default()
                })
                .unwrap();
            w.content_xml.contains(&inner)
        })
        .unwrap()
        .join()
        .expect("deep nesting overflowed the stack");
    assert!(ok, "the deep subtree was not preserved verbatim");
}

#[test]
fn deeply_nested_lists_do_not_overflow_the_stack() {
    let n = 5000;
    deep_round_trip(format!(
        "{}<text:p>x</text:p>{}",
        "<text:list><text:list-item>".repeat(n),
        "</text:list-item></text:list>".repeat(n)
    ));
}

#[test]
fn deeply_nested_sections_do_not_overflow_the_stack() {
    let n = 5000;
    deep_round_trip(format!(
        "{}<text:p>x</text:p>{}",
        "<text:section text:name=\"s\">".repeat(n),
        "</text:section>".repeat(n)
    ));
}

#[test]
fn deeply_nested_spans_do_not_overflow_the_stack() {
    let n = 5000;
    deep_round_trip(format!(
        "<text:p>{}x{}</text:p>",
        "<text:span>".repeat(n),
        "</text:span>".repeat(n)
    ));
}

#[test]
fn deeply_nested_tables_do_not_overflow_the_stack() {
    let n = 5000;
    deep_round_trip(format!(
        "{}<table:table-row/>{}",
        "<table:table><table:table-header-rows>".repeat(n),
        "</table:table-header-rows></table:table>".repeat(n)
    ));
}

#[test]
fn many_pictures_do_not_make_part_lookups_quadratic() {
    // Before the package kept its parsed index and manifest, each `part` and
    // `media_type` call re-parsed the whole zip directory and manifest (about
    // 1 ms and 3 ms each at this size, so 5000 pictures took 20 s).
    let n = 5000;
    let names: Vec<String> = (0..n).map(|i| format!("Pictures/p{i}.png")).collect();
    let mut manifest = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.4"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/>"#,
    );
    for n in &names {
        manifest.push_str(&format!(
            r#"<manifest:file-entry manifest:full-path="{n}" manifest:media-type="image/png"/>"#
        ));
    }
    manifest.push_str("</manifest:manifest>");
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    w.start_file("mimetype", stored).unwrap();
    w.write_all(b"application/vnd.oasis.opendocument.text")
        .unwrap();
    for (name, data) in [
        ("content.xml", body_xml("<text:p/>")),
        ("META-INF/manifest.xml", manifest),
    ] {
        w.start_file(name, stored).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    for n in &names {
        w.start_file(n.as_str(), stored).unwrap();
        w.write_all(b"\x89PNG").unwrap();
    }
    let odt = read(w.finish().unwrap().into_inner()).unwrap();
    let t = std::time::Instant::now();
    for n in &names {
        assert_eq!(odt.part(n).unwrap(), b"\x89PNG");
        assert_eq!(odt.media_type(n).as_deref(), Some("image/png"));
        assert!(odt.has_part(n));
    }
    eprintln!("5000 pictures: {:?}", t.elapsed());
    assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
}

/// A document as a minimal generator writes it: every container an empty
/// element, so there is no place between tags to write into.
fn blank_odt() -> Vec<u8> {
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS}><office:body><office:text/></office:body></office:document-content>"#
    );
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-styles {NS}><office:styles/></office:document-styles>"#
    );
    let meta = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-meta {NS}><office:meta /></office:document-meta>"#
    );
    build_odt(&content, &styles, &meta, &[])
}

#[test]
fn a_blank_document_with_empty_containers_keeps_what_is_added() {
    let mut odt = read(blank_odt()).unwrap();
    odt.doc.body.push(plain_para("hello"));
    odt.doc.meta.set_user_defined("k", "v");
    odt.doc.styles.named.push(StyleEntry::Style(Style {
        meta: NodeMeta::new(),
        default: false,
        attrs: {
            let mut a = Attrs::default();
            a.set("style:name", "Internet_20_link");
            a.set("style:family", "text");
            a
        },
        children: Vec::new(),
    }));
    let w = odt.write().unwrap();
    assert!(
        w.content_xml.contains("<office:text><text:p"),
        "{}",
        w.content_xml
    );
    assert!(w.content_xml.contains("hello</text:p></office:text>"));
    assert!(
        w.meta_xml
            .as_ref()
            .unwrap()
            .contains(r#"<meta:user-defined meta:name="k">v</meta:user-defined></office:meta>"#)
    );
    assert!(
        w.styles_xml
            .as_ref()
            .unwrap()
            .contains(r#"style:name="Internet_20_link""#)
    );
    // And it reads back.
    let back = read(w.bytes).unwrap();
    assert_eq!(back.doc.body.len(), 1);
    assert_eq!(back.doc.meta.user_defined("k"), Some("v"));
}

#[test]
fn a_blank_document_left_alone_is_byte_identical() {
    let mut odt = read(blank_odt()).unwrap();
    let w = odt.write().unwrap();
    assert_eq!(w.content_xml, odt.source(PartKind::Content).unwrap());
    assert_eq!(w.styles_xml.as_deref(), odt.source(PartKind::Styles));
    assert_eq!(w.meta_xml.as_deref(), odt.source(PartKind::Meta));
}

fn pic_added(odt: &mut Odt) {
    odt.set_added_parts(vec![(
        "Pictures/n.png".into(),
        b"\x89PNG".to_vec(),
        "image/png".into(),
    )]);
}

#[test]
fn added_pictures_enter_unusual_manifests() {
    let content = body_xml("<text:p/>");
    let manifest_of = |manifest: Option<&str>| {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        w.start_file("mimetype", stored).unwrap();
        w.write_all(b"application/vnd.oasis.opendocument.text")
            .unwrap();
        w.start_file("content.xml", stored).unwrap();
        w.write_all(content.as_bytes()).unwrap();
        if let Some(m) = manifest {
            w.start_file("META-INF/manifest.xml", stored).unwrap();
            w.write_all(m.as_bytes()).unwrap();
        }
        let mut odt = read(w.finish().unwrap().into_inner()).unwrap();
        pic_added(&mut odt);
        let w = odt.write().unwrap();
        let pkg = package::Package::open(w.bytes).unwrap();
        assert!(pkg.has("Pictures/n.png"));
        pkg.media_type("Pictures/n.png").map(str::to_owned)
    };
    // Another prefix, an empty root, trailing whitespace, no manifest at all.
    let ns = r#"xmlns:m="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0""#;
    assert_eq!(
        manifest_of(Some(&format!(
            r#"<m:manifest {ns}><m:file-entry m:full-path="/" m:media-type="x"/></m:manifest>"#
        )))
        .as_deref(),
        Some("image/png")
    );
    assert_eq!(
        manifest_of(Some(&format!(
            r#"<?xml version="1.0"?><m:manifest {ns} />"#
        )))
        .as_deref(),
        Some("image/png")
    );
    assert_eq!(
        manifest_of(Some(&format!(
            r#"<m:manifest {ns}></m:manifest>
"#
        )))
        .as_deref(),
        Some("image/png")
    );
    assert_eq!(manifest_of(None).as_deref(), Some("image/png"));
}
