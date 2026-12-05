// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! WordprocessingML to the model, one mapping area at a time, and back.

mod common;

use common::*;
use skriv_docx::{docx_to_odt, odt_to_docx};
use skriv_model::*;

const HEADINGS: &str = r#"
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="Overskrift1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Minstil"><w:name w:val="Min stil"/><w:basedOn w:val="Overskrift1"/><w:rPr><w:i/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Fremhaev"><w:name w:val="Emphasis"/><w:rPr><w:i/></w:rPr></w:style>"#;

fn p(inner: &str) -> String {
    format!("<w:p>{inner}</w:p>")
}

fn run(props: &str, text: &str) -> String {
    format!("<w:r><w:rPr>{props}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// The text properties a span (or paragraph style) in the model carries.
fn text_props(doc: &Document, span: &Span) -> Vec<(String, String)> {
    let Some(n) = span.style_name() else {
        return Vec::new();
    };
    let (s, _) = doc.styles.find("text", n).expect("span style");
    s.own_properties()
        .map(|(_, k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

fn has(props: &[(String, String)], k: &str, v: &str) -> bool {
    props.iter().any(|(a, b)| a == k && b == v)
}

fn spans(p: &Paragraph) -> Vec<&Span> {
    p.content
        .iter()
        .filter_map(|i| {
            if let Inline::Span(s) = i {
                Some(s)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn direct_character_formatting_becomes_automatic_text_styles() {
    let body = p(&[
        run("<w:b/>", "fed"),
        run("<w:i/>", "kursiv"),
        run("<w:u w:val=\"single\"/>", "streg"),
        run("<w:strike/>", "ud"),
        run("<w:color w:val=\"FF0000\"/><w:sz w:val=\"28\"/>", "rød"),
        run("<w:vertAlign w:val=\"superscript\"/>", "op"),
        run("<w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\"/>", "arial"),
        run("<w:caps/>", "versal"),
    ]
    .concat());
    let m = model(&docx(&body, HEADINGS, &[], &[]));
    let para = paras(&m.doc.body)[0];
    let s = spans(para);
    assert_eq!(s.len(), 8);
    assert!(has(&text_props(&m.doc, s[0]), "fo:font-weight", "bold"));
    assert!(has(&text_props(&m.doc, s[1]), "fo:font-style", "italic"));
    assert!(
        text_props(&m.doc, s[2])
            .iter()
            .any(|(k, v)| k == "style:text-underline-style" && v != "none")
    );
    assert!(
        text_props(&m.doc, s[3])
            .iter()
            .any(|(k, v)| k == "style:text-line-through-style" && v != "none")
    );
    let red = text_props(&m.doc, s[4]);
    assert!(has(&red, "fo:color", "#FF0000") || has(&red, "fo:color", "#ff0000"));
    assert!(has(&red, "fo:font-size", "14pt"));
    assert!(
        text_props(&m.doc, s[5])
            .iter()
            .any(|(k, v)| k == "style:text-position" && v.starts_with("super"))
    );
    assert!(
        text_props(&m.doc, s[6])
            .iter()
            .any(|(k, v)| k == "style:font-name" && v == "Arial")
    );
    assert!(has(
        &text_props(&m.doc, s[7]),
        "fo:text-transform",
        "uppercase"
    ));
    assert_eq!(para.plain_text(), "fedkursivstregudrødoparialversal");
}

#[test]
fn named_styles_keep_their_chain_and_get_the_odf_names() {
    let body = p("<w:pPr><w:pStyle w:val=\"Overskrift1\"/></w:pPr><w:r><w:t>Kapitel</w:t></w:r>")
        + &p("<w:pPr><w:pStyle w:val=\"Minstil\"/></w:pPr><w:r><w:t>Egen</w:t></w:r>")
        + &p("<w:r><w:rPr><w:rStyle w:val=\"Fremhaev\"/></w:rPr><w:t>vigtigt</w:t></w:r>");
    let m = model(&docx(&body, HEADINGS, &[], &[]));
    let ps = paras(&m.doc.body);
    // Word's English built-in name decides the ODF name, whatever the id.
    assert_eq!(ps[0].style_name(), Some("Heading_20_1"));
    assert!(ps[0].heading, "a style with an outline level is a heading");
    assert_eq!(ps[0].outline_level(), Some(1));
    let (own, _) = m
        .doc
        .styles
        .find("paragraph", "Minstil")
        .expect("custom style kept under its id");
    assert_eq!(own.parent(), Some("Heading_20_1"));
    assert_eq!(ps[1].style_name(), Some("Minstil"));
    let (h, _) = m.doc.styles.find("paragraph", "Heading_20_1").unwrap();
    assert_eq!(h.attrs.get("style:next-style-name"), Some("Standard"));
    let sp = spans(ps[2])[0].style_name().unwrap();
    assert_eq!(
        m.doc
            .styles
            .find("text", sp)
            .unwrap()
            .0
            .parent()
            .or(Some(sp)),
        Some("Fremhaev")
    );
}

#[test]
fn paragraph_properties_indents_spacing_tabs_and_breaks() {
    let body = p(
        "<w:pPr><w:keepNext/><w:tabs><w:tab w:val=\"left\" w:pos=\"1440\"/><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"8640\"/></w:tabs><w:spacing w:before=\"240\" w:after=\"120\" w:line=\"360\" w:lineRule=\"auto\"/><w:ind w:left=\"720\" w:hanging=\"360\"/><w:jc w:val=\"both\"/></w:pPr><w:r><w:t>a</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>b</w:t></w:r><w:r><w:br/></w:r><w:r><w:t>c</w:t></w:r>",
    ) + &p("<w:r><w:br w:type=\"page\"/></w:r><w:r><w:t>ny side</w:t></w:r>");
    let m = model(&docx(&body, HEADINGS, &[], &[]));
    let ps = paras(&m.doc.body);
    assert_eq!(ps[0].plain_text(), "a\tb\nc");
    let (s, _) = m
        .doc
        .styles
        .find("paragraph", ps[0].style_name().unwrap())
        .unwrap();
    let pp = s.props("style:paragraph-properties").unwrap();
    assert_eq!(pp.attrs.get("fo:text-align"), Some("justify"));
    assert_eq!(pp.attrs.get("fo:keep-with-next"), Some("always"));
    assert_eq!(pp.attrs.get("fo:margin-left"), Some("1.27cm"));
    assert_eq!(pp.attrs.get("fo:text-indent"), Some("-0.635cm"));
    assert_eq!(pp.attrs.get("fo:margin-top"), Some("0.4233cm"));
    assert_eq!(pp.attrs.get("fo:line-height"), Some("150%"));
    let tabs = pp
        .children
        .iter()
        .map(|c| c.raw.as_str())
        .collect::<String>();
    assert!(tabs.contains("style:position=\"2.54cm\""), "{tabs}");
    assert!(tabs.contains("style:leader-text=\".\""), "{tabs}");
    // The break-only paragraph is gone; the next one starts a page.
    assert_eq!(ps.len(), 2);
    let (b, _) = m
        .doc
        .styles
        .find("paragraph", ps[1].style_name().unwrap())
        .unwrap();
    assert_eq!(
        b.props("style:paragraph-properties")
            .unwrap()
            .attrs
            .get("fo:break-before"),
        Some("page")
    );
}

#[test]
fn numbering_becomes_lists_with_levels_and_restarts() {
    let numbering = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="&#8226;"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%2."/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#;
    let item = |lvl: u8, t: &str| {
        p(&format!(
            "<w:pPr><w:numPr><w:ilvl w:val=\"{lvl}\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t>{t}</w:t></w:r>"
        ))
    };
    let body =
        item(0, "en") + &item(1, "under") + &item(0, "to") + &p("<w:r><w:t>udenfor</w:t></w:r>");
    let bytes = docx(
        &body,
        HEADINGS,
        &[(
            "word/numbering.xml",
            &format!("<w:numbering {NS}>{numbering}</w:numbering>"),
        )],
        &[("rIdN", "numbering", "numbering.xml")],
    );
    let m = model(&bytes);
    let Block::List(l) = &m.doc.body[0] else {
        panic!("a list first: {:?}", m.doc.body[0])
    };
    let ListChild::Item(first) = &l.children[0] else {
        panic!()
    };
    assert!(
        matches!(first.blocks.last(), Some(Block::List(_))),
        "level 1 nests in the item"
    );
    assert_eq!(l.children.len(), 2);
    let ls = m
        .doc
        .styles
        .list_style(l.style_name().unwrap())
        .expect("list style");
    assert_eq!(ls.level(1).unwrap().kind, ListLevelKind::Bullet);
    assert_eq!(ls.level(2).unwrap().kind, ListLevelKind::Number);
    assert!(matches!(m.doc.body[1], Block::Paragraph(_)));
    // Back: the same numbering, the paragraphs in it.
    let saved = odt_to_docx(
        &skriv_odf::read(docx_to_odt(&bytes).unwrap().odt)
            .unwrap()
            .write()
            .unwrap()
            .bytes,
        Some(&bytes),
    )
    .unwrap();
    let pkg = skriv_docx::pkg::Package::open(&saved).unwrap();
    let doc = pkg.get_str("word/document.xml").unwrap();
    assert_eq!(doc.matches("<w:numId w:val=\"1\"/>").count(), 3, "{doc}");
    assert!(doc.contains("<w:ilvl w:val=\"1\"/>"));
}

#[test]
fn tables_keep_grid_spans_merges_and_shading() {
    let cell = |w: u32, extra: &str, t: &str| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/>{extra}</w:tcPr><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>"
        )
    };
    let body = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"6000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl>",
        cell(
            3000,
            "<w:gridSpan w:val=\"2\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FFFF00\"/>",
            "bred"
        ),
        cell(3000, "<w:vMerge w:val=\"restart\"/>", "høj"),
        cell(1000, "", "a"),
        cell(2000, "", "b"),
        cell(3000, "<w:vMerge/>", ""),
    );
    let m = model(&docx(&body, HEADINGS, &[], &[]));
    let Block::Table(t) = &m.doc.body[0] else {
        panic!()
    };
    assert_eq!(t.columns().len(), 3);
    let rows = t.rows();
    assert_eq!(rows.len(), 2);
    let CellChild::Cell(c0) = &rows[0].cells[0] else {
        panic!()
    };
    assert_eq!((c0.column_span(), c0.row_span()), (2, 1));
    assert!(matches!(&rows[0].cells[1], CellChild::Cell(c) if c.covered));
    let CellChild::Cell(c2) = &rows[0].cells[2] else {
        panic!()
    };
    assert_eq!(c2.row_span(), 2);
    assert!(matches!(&rows[1].cells[2], CellChild::Cell(c) if c.covered));
    let style = m
        .doc
        .styles
        .find("table-cell", c0.attrs.get("table:style-name").unwrap())
        .unwrap()
        .0;
    assert_eq!(
        style
            .props("style:table-cell-properties")
            .unwrap()
            .attrs
            .get("fo:background-color")
            .map(str::to_ascii_uppercase)
            .as_deref(),
        Some("#FFFF00")
    );
    let col = t.columns()[1].style_name().unwrap();
    let w = m
        .doc
        .styles
        .resolve(
            "table-column",
            col,
            "style:table-column-properties",
            "style:column-width",
        )
        .unwrap();
    assert_eq!(w.value, "3.5278cm");
}

#[test]
fn pictures_inline_and_anchored_become_frames() {
    let pic = |wrapper: &str, attrs: &str, pos: &str| {
        format!(
            "<w:r><w:drawing><wp:{wrapper} {attrs}>{pos}<wp:extent cx=\"1800000\" cy=\"900000\"/><wp:docPr id=\"7\" name=\"Bil\" descr=\"En beskrivelse\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"0\" name=\"x.png\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdP\"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:{wrapper}></w:drawing></w:r>"
        )
    };
    let anchored = "<wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\"><wp:posOffset>360000</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>";
    let body = p(&format!(
        "{}<w:r><w:t>efter</w:t></w:r>",
        pic(
            "inline",
            "distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"",
            ""
        )
    )) + &p(&format!(
        "{}<w:r><w:t>tekst ved siden af</w:t></w:r>",
        pic(
            "anchor",
            "distT=\"0\" distB=\"0\" distL=\"114300\" distR=\"114300\" simplePos=\"0\" relativeHeight=\"0\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"",
            anchored
        )
    ));
    let bytes = docx(
        &body,
        HEADINGS,
        &[("word/media/x.png", "stand-in for picture bytes")],
        &[("rIdP", "image", "media/x.png")],
    );
    let m = model(&bytes);
    let frames: Vec<&Frame> = paras(&m.doc.body)
        .iter()
        .flat_map(|p| p.content.iter())
        .filter_map(|i| {
            if let Inline::Frame(f) = i {
                Some(f)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].anchor(), Some("as-char"));
    assert_eq!(frames[0].size(), (Some("5cm"), Some("2.5cm")));
    assert_eq!(frames[0].alt_text(), Some("En beskrivelse"));
    assert_ne!(frames[1].anchor(), Some("as-char"));
    let FrameChild::Image(img) = &frames[0].children[0] else {
        panic!("image first")
    };
    assert_eq!(
        m.part(img.href().unwrap()).as_deref(),
        Some(b"stand-in for picture bytes".as_slice())
    );
    // Back: both pictures are in the package, one inline and one anchored,
    // with distinct drawing ids.
    let saved = odt_to_docx(
        &skriv_odf::read(docx_to_odt(&bytes).unwrap().odt)
            .unwrap()
            .write()
            .unwrap()
            .bytes,
        Some(&bytes),
    )
    .unwrap();
    assert!(validate(&saved).is_empty(), "{:?}", validate(&saved));
    let pkg = skriv_docx::pkg::Package::open(&saved).unwrap();
    let d = pkg.get_str("word/document.xml").unwrap();
    assert_eq!(d.matches("<wp:inline ").count(), 1);
    assert_eq!(d.matches("<wp:anchor ").count(), 1);
    assert!(pkg.parts.iter().any(|(n, _)| n.starts_with("word/media/")));
}

#[test]
fn a_float_rule_survives_in_an_ignorable_attribute() {
    // skriv keeps its float rule (`skriv:float`) on the wp:anchor, in a
    // namespace the root declares ignorable, so Word reads past it.
    let anchor = "<wp:anchor skriv:float=\"ht\" distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" relativeHeight=\"0\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"margin\"><wp:align>center</wp:align></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:align>top</wp:align></wp:positionV><wp:extent cx=\"1800000\" cy=\"900000\"/><wp:wrapTopAndBottom/><wp:docPr id=\"7\" name=\"Bil\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"0\" name=\"x.png\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdP\"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:anchor>";
    let body = p(&format!(
        "<w:r><w:drawing>{anchor}</w:drawing></w:r><w:r><w:t>tekst</w:t></w:r>"
    ));
    let bytes = docx(
        &body,
        HEADINGS,
        &[("word/media/x.png", "stand-in for picture bytes")],
        &[("rIdP", "image", "media/x.png")],
    );
    let m = model(&bytes);
    let f = paras(&m.doc.body)
        .iter()
        .flat_map(|p| p.content.iter())
        .find_map(|i| {
            if let Inline::Frame(f) = i {
                Some(f.clone())
            } else {
                None
            }
        })
        .expect("a frame");
    assert_eq!(f.attrs.get("skriv:float"), Some("ht"));
    assert_eq!(f.anchor(), Some("char"));
    let saved = odt_to_docx(
        &skriv_odf::read(docx_to_odt(&bytes).unwrap().odt)
            .unwrap()
            .write()
            .unwrap()
            .bytes,
        Some(&bytes),
    )
    .unwrap();
    assert!(validate(&saved).is_empty(), "{:?}", validate(&saved));
    let pkg = skriv_docx::pkg::Package::open(&saved).unwrap();
    let d = pkg.get_str("word/document.xml").unwrap();
    assert!(d.contains("skriv:float=\"ht\""), "{d}");
    assert!(d.contains("mc:Ignorable=\"skriv\""));
    assert!(d.contains("<wp:wrapTopAndBottom/>"));
}

#[test]
fn a_crop_and_a_rotation_are_read_and_written() {
    // a:srcRect (thousandths of a percent: l t r b) and a:xfrm rot (sixty-thousandths of a
    // degree, clockwise), as Word writes them; the extent is the unturned size.
    let inline = "<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"1800000\" cy=\"900000\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/><wp:docPr id=\"7\" name=\"Bil\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"0\" name=\"x.png\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdP\"/><a:srcRect l=\"25000\" t=\"10000\" b=\"5500\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm rot=\"1800000\"><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1800000\" cy=\"900000\"/></a:xfrm></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline>";
    let body = p(&format!(
        "<w:r><w:drawing>{inline}</w:drawing></w:r><w:r><w:t>tekst</w:t></w:r>"
    ));
    let bytes = docx(
        &body,
        HEADINGS,
        &[("word/media/x.png", "stand-in for picture bytes")],
        &[("rIdP", "image", "media/x.png")],
    );
    let m = model(&bytes);
    let f = paras(&m.doc.body)
        .iter()
        .flat_map(|p| p.content.iter())
        .find_map(|i| {
            if let Inline::Frame(f) = i {
                Some(f.clone())
            } else {
                None
            }
        })
        .expect("a frame");
    assert_eq!(f.attrs.get("skriv:crop"), Some("0.1 0 0.055 0.25"));
    assert_eq!(f.attrs.get("skriv:rotate"), Some("30"));
    let saved = odt_to_docx(
        &skriv_odf::read(docx_to_odt(&bytes).unwrap().odt)
            .unwrap()
            .write()
            .unwrap()
            .bytes,
        Some(&bytes),
    )
    .unwrap();
    assert!(validate(&saved).is_empty(), "{:?}", validate(&saved));
    let pkg = skriv_docx::pkg::Package::open(&saved).unwrap();
    let d = pkg.get_str("word/document.xml").unwrap();
    // Element order of CT_BlipFillProperties: blip, srcRect, stretch.
    assert!(d.contains("<a:blip r:embed=\"rId"), "{d}");
    assert!(
        d.contains("<a:srcRect l=\"25000\" t=\"10000\" b=\"5500\"/><a:stretch>"),
        "{d}"
    );
    assert!(d.contains("<a:xfrm rot=\"1800000\">"), "{d}");
    // The room the turn takes: (1800000 cos30 + 900000 sin30 - 1800000) / 2 and so on.
    assert!(
        d.contains("<wp:effectExtent l=\"104423\" t=\"389711\" r=\"104423\" b=\"389711\"/>"),
        "{d}"
    );
}

#[test]
fn footnotes_hyperlinks_fields_and_bookmarks() {
    let notes = format!(
        "<w:footnotes {NS}><w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id=\"1\"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> Kilden.</w:t></w:r></w:p></w:footnote></w:footnotes>"
    );
    let body = p(
        "<w:bookmarkStart w:id=\"3\" w:name=\"mark\"/><w:r><w:t>Ord</w:t></w:r><w:bookmarkEnd w:id=\"3\"/><w:r><w:footnoteReference w:id=\"1\"/></w:r><w:hyperlink r:id=\"rIdH\"><w:r><w:t>link</w:t></w:r></w:hyperlink><w:hyperlink w:anchor=\"mark\"><w:r><w:t>intern</w:t></w:r></w:hyperlink><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>4</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:fldSimple w:instr=\" DATE \"><w:r><w:t>1. maj</w:t></w:r></w:fldSimple>",
    );
    let m = model(&docx(
        &body,
        HEADINGS,
        &[("word/footnotes.xml", &notes)],
        &[
            ("rIdF", "footnotes", "footnotes.xml"),
            ("rIdH", "hyperlink", "https://example.org/"),
        ],
    ));
    let para = paras(&m.doc.body)[0];
    let mut notes_n = 0;
    let mut links = Vec::new();
    let mut fields = Vec::new();
    let mut marks = 0;
    for i in &para.content {
        match i {
            Inline::Note(n) => {
                notes_n += 1;
                assert!(
                    matches!(&n.body.blocks[0], Block::Paragraph(p) if p.plain_text().trim() == "Kilden.")
                );
            }
            Inline::Link(l) => links.push(l.href().unwrap_or("").to_owned()),
            Inline::Field(f) => fields.push(f.kind),
            Inline::Bookmark(_) => marks += 1,
            _ => {}
        }
    }
    assert_eq!(notes_n, 1);
    assert_eq!(links, ["https://example.org/", "#mark"]);
    // A date field is a date field; its cached result stays as what it shows.
    assert_eq!(fields, [FieldKind::PageNumber, FieldKind::Date]);
    assert!(para.plain_text().ends_with("1. maj"));
    assert_eq!(marks, 2);
}

#[test]
fn sections_headers_footers_and_page_setup() {
    let hdr = format!("<w:hdr {NS}><w:p><w:r><w:t>Sidehoved</w:t></w:r></w:p></w:hdr>");
    let ftr = format!(
        "<w:ftr {NS}><w:p><w:r><w:t>Side </w:t></w:r><w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>"
    );
    let body = format!(
        "{}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rIdA\"/><w:footerReference w:type=\"default\" r:id=\"rIdB\"/><w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/><w:pgMar w:top=\"1440\" w:right=\"1134\" w:bottom=\"1440\" w:left=\"1134\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>",
        p("<w:r><w:t>tekst</w:t></w:r>")
    );
    let bytes = docx(
        &body,
        HEADINGS,
        &[("word/header1.xml", &hdr), ("word/footer1.xml", &ftr)],
        &[
            ("rIdA", "header", "header1.xml"),
            ("rIdB", "footer", "footer1.xml"),
        ],
    );
    let m = model(&bytes);
    let masters = m.masters();
    let std = masters.iter().find(|m| m.name == "Standard").unwrap();
    let l = std.layout.as_ref().unwrap();
    assert_eq!(l.attrs.get("fo:page-width"), Some("29.7004cm"));
    assert_eq!(l.attrs.get("fo:page-height"), Some("21.0009cm"));
    assert_eq!(l.attrs.get("fo:margin-left"), Some("2.0003cm"));
    assert_eq!(l.attrs.get("style:print-orientation"), Some("landscape"));
    assert!(std.header.is_some() && std.footer.is_some());
    // And back out with the page setup intact, header and footer as parts.
    let saved = odt_to_docx(
        &skriv_odf::read(docx_to_odt(&bytes).unwrap().odt)
            .unwrap()
            .write()
            .unwrap()
            .bytes,
        Some(&bytes),
    )
    .unwrap();
    let pkg = skriv_docx::pkg::Package::open(&saved).unwrap();
    let d = pkg.get_str("word/document.xml").unwrap();
    assert!(
        d.contains("<w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/>"),
        "{d}"
    );
    assert!(d.contains("w:top=\"1440\"") && d.contains("w:header=\"720\""));
    assert!(
        pkg.get_str("word/header1.xml")
            .unwrap()
            .contains("Sidehoved")
    );
    assert!(pkg.get_str("word/footer1.xml").unwrap().contains("PAGE"));
}

/// What the editor's page setup and header editing do to a DOCX: edited
/// through the ODT (`Editor::save`), then written as DOCX and read again.
#[test]
fn a_header_edit_and_a_landscape_change_survive_save_as_docx_and_reopen() {
    let hdr = format!("<w:hdr {NS}><w:p><w:r><w:t>Gammelt sidehoved</w:t></w:r></w:p></w:hdr>");
    let body = format!(
        "{}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rIdA\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1134\" w:bottom=\"1440\" w:left=\"1134\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>",
        p("<w:r><w:t>tekst</w:t></w:r>")
    );
    let bytes = docx(
        &body,
        HEADINGS,
        &[("word/header1.xml", &hdr)],
        &[("rIdA", "header", "header1.xml")],
    );
    let mut odt = skriv_odf::read(docx_to_odt(&bytes).unwrap().odt).unwrap();
    let before = odt.masters();
    let l = before[0].layout.as_ref().unwrap();
    let w0: f64 = l
        .attrs
        .get("fo:page-width")
        .unwrap()
        .trim_end_matches("cm")
        .parse()
        .unwrap();
    assert!((w0 - 21.0).abs() < 0.01, "A4 portrait to begin with: {w0}");
    let layout = before[0].layout_name.clone().unwrap();
    let header = Block::Paragraph(Paragraph {
        meta: NodeMeta::default(),
        heading: false,
        attrs: Attrs::default(),
        content: vec![Inline::Text(Text::new("Nyt sidehoved"))],
    });
    odt.set_page_edits(
        vec![skriv_odf::MasterEdit {
            master: before[0].name.clone(),
            slot: "header".into(),
            display: true,
            blocks: Some(vec![header]),
        }],
        vec![skriv_odf::LayoutEdit {
            layout,
            attrs: vec![
                ("fo:page-width".into(), Some("29.7cm".into())),
                ("fo:page-height".into(), Some("21cm".into())),
                ("style:print-orientation".into(), Some("landscape".into())),
            ],
        }],
    );
    let saved_odt = odt.write().unwrap().bytes;
    let saved = odt_to_docx(&saved_odt, Some(&bytes)).unwrap();
    let problems = validate_with(&saved, false);
    assert!(problems.is_empty(), "{problems:#?}");
    let pkg = skriv_docx::pkg::Package::open(&saved).unwrap();
    let d = pkg.get_str("word/document.xml").unwrap();
    assert!(d.contains("w:orient=\"landscape\""), "{d}");
    let hdr_part = pkg.get_str("word/header1.xml").unwrap();
    assert!(
        hdr_part.contains("Nyt sidehoved") && !hdr_part.contains("Gammelt"),
        "{hdr_part}"
    );
    // And the editor's reopen sees both.
    let again = model(&saved);
    let m = again.masters();
    let l = m[0].layout.as_ref().unwrap();
    let w: f64 = l
        .attrs
        .get("fo:page-width")
        .unwrap()
        .trim_end_matches("cm")
        .parse()
        .unwrap();
    let h: f64 = l
        .attrs
        .get("fo:page-height")
        .unwrap()
        .trim_end_matches("cm")
        .parse()
        .unwrap();
    assert!(
        w > h && (w - 29.7).abs() < 0.01 && (h - 21.0).abs() < 0.01,
        "{w} x {h}"
    );
    let text: String = m[0]
        .header
        .as_ref()
        .unwrap()
        .blocks
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => p.plain_text(),
            _ => String::new(),
        })
        .collect();
    assert_eq!(text, "Nyt sidehoved");
}

#[test]
fn tracked_changes_become_odf_change_records_and_are_not_accepted() {
    let body = p(
        "<w:r><w:t xml:space=\"preserve\">Før </w:t></w:r><w:ins w:id=\"1\" w:author=\"A\" w:date=\"2024-01-01T00:00:00Z\"><w:r><w:t>ind</w:t></w:r></w:ins><w:del w:id=\"2\" w:author=\"B\" w:date=\"2024-01-02T10:00:00Z\"><w:r><w:delText>ud</w:delText></w:r></w:del><w:r><w:t xml:space=\"preserve\"> efter</w:t></w:r>",
    );
    let bytes = docx(&body, HEADINGS, &[], &[]);
    let c = docx_to_odt(&bytes).unwrap();
    assert!(c.notes.is_empty(), "{:?}", c.notes);
    let m = model(&bytes);
    // The deleted text is in the record, not in the flow.
    assert_eq!(paras(&m.doc.body)[0].plain_text(), "Før ind efter");
    let regions: Vec<_> = m
        .doc
        .body
        .iter()
        .filter_map(|b| {
            if let Block::TrackedChanges(t) = b {
                Some(t)
            } else {
                None
            }
        })
        .flat_map(|t| t.children.iter())
        .filter_map(|c| {
            if let RegionChild::Region(r) = c {
                Some(r)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(regions.len(), 2);
    assert_eq!(regions[0].change.kind, ChangeKind::Insertion);
    assert_eq!(regions[0].change.info.author.as_deref(), Some("A"));
    assert_eq!(
        regions[0].change.info.date.as_deref(),
        Some("2024-01-01T00:00:00")
    );
    assert_eq!(regions[1].change.kind, ChangeKind::Deletion);
    assert_eq!(regions[1].change.info.author.as_deref(), Some("B"));
    let Block::Paragraph(del) = &regions[1].change.blocks[0] else {
        panic!()
    };
    assert_eq!(del.plain_text(), "ud");
}

#[test]
fn google_docs_style_export_imports_cleanly() {
    let (_, bytes) = fixtures()
        .into_iter()
        .find(|(n, _)| n == "google-docs-style")
        .unwrap();
    let c = docx_to_odt(&bytes).unwrap();
    assert!(c.notes.is_empty(), "nothing is lost: {:?}", c.notes);
    let m = model(&bytes);
    let ps = paras(&m.doc.body);
    assert_eq!(ps[0].plain_text(), "Referat fra bestyrelsesmødet");
    let parent = |p: &Paragraph, m: &skriv_odf::Odt| {
        let n = p.style_name().unwrap();
        m.doc
            .styles
            .find("paragraph", n)
            .and_then(|(s, auto)| auto.then(|| s.parent()).flatten())
            .unwrap_or(n)
            .to_owned()
    };
    assert_eq!(parent(ps[0], &m), "Title");
    assert!(ps[1].heading);
    // Explicit run properties on every run are shared by one automatic style.
    let names: std::collections::BTreeSet<_> = ps
        .iter()
        .flat_map(|p| spans(p))
        .filter_map(|s| s.style_name())
        .collect();
    assert!(names.len() <= 4, "automatic styles are shared: {names:?}");
    // The nine-level list: three levels are used and nest.
    let list = m
        .doc
        .body
        .iter()
        .find_map(|b| {
            if let Block::List(l) = b {
                Some(l)
            } else {
                None
            }
        })
        .unwrap();
    fn depth(l: &List) -> usize {
        1 + l
            .children
            .iter()
            .filter_map(|c| {
                if let ListChild::Item(i) = c {
                    Some(i)
                } else {
                    None
                }
            })
            .flat_map(|i| i.blocks.iter())
            .filter_map(|b| {
                if let Block::List(x) = b {
                    Some(depth(x))
                } else {
                    None
                }
            })
            .max()
            .unwrap_or(0)
    }
    assert_eq!(depth(list), 3);
    assert!(
        m.doc
            .body
            .iter()
            .any(|b| matches!(b, Block::Table(t) if t.columns().len() == 2))
    );
}

#[test]
fn things_that_are_not_word_documents_are_refused() {
    assert!(docx_to_odt(b"not a zip").is_err());
    let odt = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fidelity/corpus/generated/comments-ranged.odt"),
    )
    .unwrap();
    assert_eq!(skriv_docx::sniff(&odt), Some(skriv_docx::Format::Odt));
    let (_, d) = fixtures().into_iter().next().unwrap();
    assert_eq!(skriv_docx::sniff(&d), Some(skriv_docx::Format::Docx));
    assert!(docx_to_odt(&odt).is_err());
}

#[test]
fn a_text_box_and_shapes_are_read() {
    // `wps:wsp` as Word writes it: a text box with text, a filled ellipse, a line.
    let wsp = |geom: &str, look: &str, tx: &str| {
        format!(
            "<w:r><mc:AlternateContent><mc:Choice Requires=\"wps\"><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" relativeHeight=\"1\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\"><wp:posOffset>360000</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx=\"1800000\" cy=\"900000\"/><wp:wrapSquare wrapText=\"bothSides\"/><wp:docPr id=\"3\" name=\"Form\"/><a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1800000\" cy=\"900000\"/></a:xfrm><a:prstGeom prst=\"{geom}\"><a:avLst/></a:prstGeom>{look}</wps:spPr>{tx}<wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict/></mc:Fallback></mc:AlternateContent></w:r>"
        )
    };
    let look = "<a:solidFill><a:srgbClr val=\"FFFFCC\"/></a:solidFill><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"003366\"/></a:solidFill></a:ln>";
    let text = "<wps:txbx><w:txbxContent><w:p><w:r><w:t>Inde i kassen</w:t></w:r></w:p></w:txbxContent></wps:txbx>";
    let body = p(&format!(
        "{}{}{}<w:r><w:t>tekst</w:t></w:r>",
        wsp("rect", look, text),
        wsp("ellipse", look, ""),
        wsp(
            "line",
            "<a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"CC0000\"/></a:solidFill></a:ln>",
            ""
        ),
    ));
    let bytes = docx(&body, HEADINGS, &[], &[]);
    let m = model(&bytes);
    let content: Vec<_> = paras(&m.doc.body)
        .iter()
        .flat_map(|p| p.content.iter().cloned())
        .collect();
    let tb = content
        .iter()
        .find_map(|i| match i {
            Inline::Frame(f) => f.children.iter().find_map(|c| match c {
                FrameChild::TextBox(t) => Some((f, t)),
                _ => None,
            }),
            _ => None,
        })
        .expect("a text box");
    assert_eq!(tb.0.attrs.get("svg:width"), Some("5cm"));
    assert!(
        matches!(&tb.1.blocks[0], Block::Paragraph(p) if format!("{p:?}").contains("Inde i kassen"))
    );
    let opaque: Vec<_> = content
        .iter()
        .filter_map(|i| match i {
            Inline::Opaque(s) => Some(s.raw.clone()),
            _ => None,
        })
        .collect();
    assert!(
        opaque.iter().any(|r| r.contains("draw:type=\"ellipse\"")),
        "{opaque:?}"
    );
    assert!(
        opaque.iter().any(|r| r.starts_with("<draw:line ")),
        "{opaque:?}"
    );
    // Saved: the text box as `wps` with a VML fallback, in the order of ECMA-376; read
    // back, it is the same text box.
    let saved = odt_to_docx(
        &skriv_odf::read(docx_to_odt(&bytes).unwrap().odt)
            .unwrap()
            .write()
            .unwrap()
            .bytes,
        Some(&bytes),
    )
    .unwrap();
    let pkg = skriv_docx::pkg::Package::open(&saved).unwrap();
    let d = pkg.get_str("word/document.xml").unwrap();
    let at = |t: &str| d.find(t).unwrap_or_else(|| panic!("{t} in {d}"));
    assert!(at("<mc:Choice Requires=\"wps\">") < at("<wps:cNvSpPr txBox=\"1\"/>"));
    assert!(at("<wps:spPr>") < at("<wps:txbx>") && at("<wps:txbx>") < at("<wps:bodyPr "));
    assert!(at("</a:prstGeom><a:solidFill>") < at("<a:ln w=\"12700\">"));
    assert!(at("</mc:Choice>") < at("<mc:Fallback><w:pict><v:rect"));
    assert!(d.contains("<v:textbox inset="), "{d}");
    assert_eq!(d.matches("Inde i kassen").count(), 2, "{d}");
    let again = model(&saved);
    let has = paras(&again.doc.body)
        .iter()
        .flat_map(|p| p.content.iter())
        .any(|i| matches!(i, Inline::Frame(f) if f.children.iter().any(|c| matches!(c, FrameChild::TextBox(_)))));
    assert!(has);
}

#[test]
fn plain_shapes_survive_docx_to_skriv_to_docx() {
    // A rectangle, a rounded rectangle, an ellipse and a line (one running up), as Word
    // writes them: each comes back out as `wps:wsp` with the same geometry, fill and outline
    // inside `mc:AlternateContent`, with a VML shape as the fallback.
    let wsp = |geom: &str, ext: &str, xfrm: &str, look: &str, name: &str| {
        format!(
            "<w:r><mc:AlternateContent><mc:Choice Requires=\"wps\"><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" relativeHeight=\"1\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\"><wp:posOffset>360000</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx=\"1800000\" cy=\"900000\"/><wp:wrapSquare wrapText=\"bothSides\"/><wp:docPr id=\"3\" name=\"{name}\"/><a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm{xfrm}><a:off x=\"0\" y=\"0\"/><a:ext {ext}/></a:xfrm><a:prstGeom prst=\"{geom}\"><a:avLst/></a:prstGeom>{look}</wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict/></mc:Fallback></mc:AlternateContent></w:r>"
        )
    };
    let fill = "<a:solidFill><a:srgbClr val=\"FFFFCC\"/></a:solidFill><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"003366\"/></a:solidFill></a:ln>";
    let green = "<a:solidFill><a:srgbClr val=\"99CC00\"/></a:solidFill><a:ln w=\"19050\"><a:solidFill><a:srgbClr val=\"336600\"/></a:solidFill></a:ln>";
    let red = "<a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"CC0000\"/></a:solidFill></a:ln>";
    let ext = "cx=\"1800000\" cy=\"900000\"";
    let body = p(&format!(
        "{}{}{}{}{}<w:r><w:t>tekst</w:t></w:r>",
        wsp("rect", ext, "", fill, "Firkant"),
        wsp("roundRect", ext, "", green, "Afrundet"),
        wsp("ellipse", ext, "", fill, "Oval"),
        wsp("line", ext, "", red, "Linje"),
        wsp("line", ext, " flipV=\"1\"", red, "Linje op"),
    ));
    let bytes = docx(&body, HEADINGS, &[], &[]);
    let saved = odt_to_docx(
        &skriv_odf::read(docx_to_odt(&bytes).unwrap().odt)
            .unwrap()
            .write()
            .unwrap()
            .bytes,
        Some(&bytes),
    )
    .unwrap();
    if let Ok(dir) = std::env::var("SKRIV_TEST_OUT") {
        std::fs::write(std::path::Path::new(&dir).join("shapes.docx"), &saved).unwrap();
    }
    let pkg = skriv_docx::pkg::Package::open(&saved).unwrap();
    let d = pkg.get_str("word/document.xml").unwrap();
    assert_eq!(d.matches("<wps:wsp>").count(), 5, "{d}");
    for g in ["rect", "roundRect", "ellipse", "line"] {
        assert!(
            d.contains(&format!("<a:prstGeom prst=\"{g}\">")),
            "{g} in {d}"
        );
    }
    assert_eq!(d.matches("<a:prstGeom prst=\"line\">").count(), 2);
    // Fill and outline are kept; a line has no fill.
    assert!(d.contains("<a:srgbClr val=\"FFFFCC\"/>") && d.contains("<a:srgbClr val=\"003366\"/>"));
    assert!(
        d.contains("<a:ln w=\"19050\"><a:solidFill><a:srgbClr val=\"336600\"/>"),
        "{d}"
    );
    assert!(
        d.contains("<a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"CC0000\"/>"),
        "{d}"
    );
    assert_eq!(d.matches(" flipV=\"1\"").count(), 1, "{d}");
    // The VML fallback, one shape each, after the choice.
    for v in ["<v:rect ", "<v:roundrect ", "<v:oval ", "<v:line "] {
        assert!(d.contains(v), "{v} in {d}");
    }
    assert!(d.find("</mc:Choice>").unwrap() < d.find("<mc:Fallback><w:pict><v:rect").unwrap());
    assert!(d.contains("fillcolor=\"#FFFFCC\"") && d.contains("strokecolor=\"#CC0000\""));
    // In the order of ECMA-376.
    let mut errors = Vec::new();
    check_order(
        &skriv_docx::dom::parse(&d).unwrap(),
        "document.xml",
        &mut errors,
    );
    assert!(errors.is_empty(), "{errors:?}");
    // And read again, every shape is still there (once saved, once more: the same).
    let kinds = |bytes: &[u8]| -> Vec<String> {
        let m = model(bytes);
        paras(&m.doc.body)
            .iter()
            .flat_map(|p| p.content.iter())
            .filter_map(|i| match i {
                Inline::Opaque(s) => Some(s.raw.split_once("draw:type=\"").map_or_else(
                    || s.name.clone().unwrap_or_default(),
                    |(_, r)| r[..r.find('"').unwrap()].to_owned(),
                )),
                _ => None,
            })
            .collect()
    };
    let want = [
        "rectangle",
        "round-rectangle",
        "ellipse",
        "draw:line",
        "draw:line",
    ];
    assert_eq!(kinds(&bytes), want);
    assert_eq!(kinds(&saved), want);
    let again = odt_to_docx(
        &skriv_odf::read(docx_to_odt(&saved).unwrap().odt)
            .unwrap()
            .write()
            .unwrap()
            .bytes,
        Some(&saved),
    )
    .unwrap();
    assert_eq!(kinds(&again), want);
}
