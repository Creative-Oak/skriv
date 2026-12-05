// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Helpers shared by the integration tests: fixtures, a tiny DOCX builder,
//! a structural fingerprint of the model, and a package validator.
#![allow(dead_code)]

use skriv_docx::dom::{self, Node};
use skriv_docx::pkg::{self, Package};
use skriv_model::*;
use std::collections::BTreeSet;
use std::io::Write;

pub const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"";

pub fn fixture_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Every `.docx` under `tests/fixtures`, by name.
pub fn fixtures() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(fixture_dir())
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            (p.extension()? == "docx").then(|| {
                (
                    p.file_stem().unwrap().to_string_lossy().into_owned(),
                    std::fs::read(&p).unwrap(),
                )
            })
        })
        .collect();
    v.sort();
    assert!(v.len() >= 10, "fixtures missing");
    v
}

/// A package with the given body (the content of `w:body`, before the
/// section properties) and any extra parts: `(name, xml)`; relationships
/// of the main part as `(id, kind, target)`.
pub fn docx(
    body: &str,
    styles: &str,
    extra: &[(&str, &str)],
    rels: &[(&str, &str, &str)],
) -> Vec<u8> {
    let decl = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let mut parts: Vec<(String, String)> = vec![
        (
            "[Content_Types].xml".into(),
            format!(
                "{decl}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>"
            ),
        ),
        (
            "_rels/.rels".into(),
            format!(
                "{decl}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
            ),
        ),
    ];
    let mut r = String::new();
    if !styles.is_empty() {
        r.push_str("<Relationship Id=\"rIdS\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>");
        parts.push((
            "word/styles.xml".into(),
            format!("{decl}<w:styles {NS}>{styles}</w:styles>"),
        ));
    }
    for (id, kind, target) in rels {
        let ext = if target.starts_with("http") {
            " TargetMode=\"External\""
        } else {
            ""
        };
        r.push_str(&format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{target}\"{ext}/>"));
    }
    parts.push((
        "word/_rels/document.xml.rels".into(),
        format!("{decl}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{r}</Relationships>"),
    ));
    parts.push((
        "word/document.xml".into(),
        format!("{decl}<w:document {NS}><w:body>{body}</w:body></w:document>"),
    ));
    for (n, x) in extra {
        parts.push(((*n).into(), (*x).into()));
    }
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (n, x) in parts {
        z.start_file(n, o).unwrap();
        z.write_all(x.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// The model the editor gets from a DOCX.
pub fn model(docx: &[u8]) -> skriv_odf::Odt {
    let c = skriv_docx::docx_to_odt(docx).expect("docx_to_odt");
    skriv_odf::read(c.odt).expect("odf read")
}

pub fn body_of(docx: &[u8]) -> Vec<Block> {
    model(docx).doc.body
}

pub fn paras(blocks: &[Block]) -> Vec<&Paragraph> {
    let mut out = Vec::new();
    fn walk<'a>(b: &'a [Block], out: &mut Vec<&'a Paragraph>) {
        for x in b {
            match x {
                Block::Paragraph(p) => out.push(p),
                Block::List(l) => {
                    for c in &l.children {
                        if let ListChild::Item(i) = c {
                            walk(&i.blocks, out);
                        }
                    }
                }
                Block::Table(t) => {
                    for r in t.rows() {
                        for c in &r.cells {
                            if let CellChild::Cell(c) = c {
                                walk(&c.blocks, out);
                            }
                        }
                    }
                }
                Block::Section(s) => walk(&s.blocks, out),
                _ => {}
            }
        }
    }
    walk(blocks, &mut out);
    out
}

/// A style's own properties, resolved through automatic parents, as a
/// sorted `set.attr=value` list: what the paragraph looks like, free of
/// the names the converter gave its automatic styles.
fn style_sig(doc: &Document, family: &str, name: Option<&str>) -> String {
    // No style is Normal ("Standard") for a paragraph.
    let name = match (name, family) {
        (None, "paragraph") => "Standard",
        (None, _) => return String::new(),
        (Some(n), _) => n,
    };
    let Some((s, auto)) = doc.styles.find(family, name) else {
        return format!("?{name}");
    };
    if !auto {
        return name.to_owned();
    }
    let mut own: Vec<String> = s
        .own_properties()
        .map(|(set, k, v)| format!("{set}.{k}={v}"))
        .chain(
            s.attrs
                .iter()
                .filter(|a| a.name.starts_with("style:master") || a.name == "style:list-style-name")
                .map(|a| format!("{}={}", a.name, a.value)),
        )
        .collect();
    own.sort();
    format!("{}[{}]", s.parent().unwrap_or(""), own.join(";"))
}

fn inline_sig(doc: &Document, v: &[Inline], o: &mut String) {
    for i in v {
        match i {
            Inline::Text(t) => o.push_str(&t.text),
            Inline::Control(c) => o.push_str(match c.kind {
                ControlKind::Space => " ",
                ControlKind::Tab => "\\t",
                ControlKind::LineBreak => "\\n",
                ControlKind::SoftPageBreak => "",
            }),
            Inline::Span(s) => {
                o.push_str(&format!("<s {}>", style_sig(doc, "text", s.style_name())));
                inline_sig(doc, &s.content, o);
                o.push_str("</s>");
            }
            Inline::Link(s) => {
                o.push_str(&format!("<a {}>", s.href().unwrap_or("")));
                inline_sig(doc, &s.content, o);
                o.push_str("</a>");
            }
            Inline::Field(f) => {
                o.push_str(&format!("<f {:?}>", f.kind));
                inline_sig(doc, &f.display, o);
                o.push_str("</f>");
            }
            Inline::Bookmark(m) => o.push_str(&format!(
                "<bm {:?} {}>",
                m.kind,
                m.mark_name().unwrap_or("")
            )),
            Inline::Annotation(a) => {
                o.push_str(&format!("<c {}>", a.author.as_deref().unwrap_or("")));
                blocks_sig(doc, &a.body, o);
                o.push_str("</c>");
            }
            Inline::AnnotationEnd(m) => {
                o.push_str(&format!("<ce {}>", m.mark_name().unwrap_or("")))
            }
            Inline::Note(n) => {
                o.push_str(&format!("<n {:?}>", n.class()));
                blocks_sig(doc, &n.body.blocks, o);
                o.push_str("</n>");
            }
            Inline::Frame(f) => {
                let (w, h) = f.size();
                o.push_str(&format!(
                    "<fr {:?} {:?} {} alt={:?}>",
                    w,
                    h,
                    f.anchor().unwrap_or(""),
                    f.alt_text()
                ));
            }
            Inline::ChangeMark(m) => o.push_str(&format!(
                "<chg {:?} {}>",
                m.kind,
                region_sig(doc, m.mark_name().unwrap_or(""))
            )),
            Inline::Opaque(_) => {}
        }
    }
}

/// A tracked change by what it is, not by the id the producer gave it.
pub fn region_sig(doc: &Document, id: &str) -> String {
    for b in &doc.body {
        if let Block::TrackedChanges(t) = b {
            for c in &t.children {
                if let RegionChild::Region(r) = c
                    && r.change_id() == Some(id)
                {
                    let mut text = String::new();
                    for b in &r.change.blocks {
                        if let Block::Paragraph(p) = b {
                            text.push_str(&p.plain_text());
                        }
                    }
                    return format!(
                        "{:?} by {} on {} [{}]",
                        r.change.kind,
                        r.change.info.author.as_deref().unwrap_or(""),
                        r.change.info.date.as_deref().unwrap_or(""),
                        text
                    );
                }
            }
        }
    }
    format!("unknown({id})")
}

fn blocks_sig(doc: &Document, v: &[Block], o: &mut String) {
    for b in v {
        match b {
            Block::Paragraph(p) => {
                o.push_str(&format!(
                    "\n<p{} {}>",
                    if p.heading {
                        format!(" h{}", p.outline_level().unwrap_or(1))
                    } else {
                        String::new()
                    },
                    style_sig(doc, "paragraph", p.style_name())
                ));
                inline_sig(doc, &p.content, o);
                o.push_str("</p>");
            }
            Block::List(l) => {
                o.push_str(&format!("\n<list {}>", l.style_name().unwrap_or("")));
                for c in &l.children {
                    if let ListChild::Item(i) = c {
                        o.push_str("<li>");
                        blocks_sig(doc, &i.blocks, o);
                        o.push_str("</li>");
                    }
                }
                o.push_str("</list>");
            }
            Block::Table(t) => {
                o.push_str(&format!("\n<table cols={}>", t.columns().len()));
                for r in t.rows() {
                    o.push_str("<tr>");
                    for c in &r.cells {
                        if let CellChild::Cell(c) = c {
                            o.push_str(&format!(
                                "<td{} {}x{}>",
                                if c.covered { " covered" } else { "" },
                                c.column_span(),
                                c.row_span()
                            ));
                            blocks_sig(doc, &c.blocks, o);
                            o.push_str("</td>");
                        }
                    }
                    o.push_str("</tr>");
                }
                o.push_str("</table>");
            }
            Block::Section(s) => blocks_sig(doc, &s.blocks, o),
            Block::TrackedChanges(_) | Block::Opaque(_) => {}
        }
    }
}

/// What the document is, independent of the names automatic styles got:
/// block structure, text, style properties, tables, notes, comments.
pub fn fingerprint(odt: &skriv_odf::Odt) -> String {
    let mut o = String::new();
    blocks_sig(&odt.doc, &odt.doc.body, &mut o);
    for m in odt.masters() {
        let l = m.layout.as_ref();
        o.push_str(&format!(
            "\n<master {} w={:?} h={:?} ml={:?} mr={:?} first={} left={} hdr={} ftr={}>",
            m.name,
            l.and_then(|l| l.attrs.get("fo:page-width")),
            l.and_then(|l| l.attrs.get("fo:page-height")),
            l.and_then(|l| l.attrs.get("fo:margin-left")),
            l.and_then(|l| l.attrs.get("fo:margin-right")),
            m.header_first.is_some() || m.footer_first.is_some(),
            m.header_left.is_some() || m.footer_left.is_some(),
            m.header.is_some(),
            m.footer.is_some(),
        ));
        for hf in [
            &m.header,
            &m.header_first,
            &m.header_left,
            &m.footer,
            &m.footer_first,
            &m.footer_left,
        ]
        .into_iter()
        .flatten()
        {
            blocks_sig(&odt.doc, &hf.blocks, &mut o);
        }
    }
    o
}

// ------------------------------------------------------------ validation

const PPR: &[&str] = &[
    "pStyle",
    "keepNext",
    "keepLines",
    "pageBreakBefore",
    "framePr",
    "widowControl",
    "numPr",
    "suppressLineNumbers",
    "pBdr",
    "shd",
    "tabs",
    "suppressAutoHyphens",
    "kinsoku",
    "wordWrap",
    "overflowPunct",
    "topLinePunct",
    "autoSpaceDE",
    "autoSpaceDN",
    "bidi",
    "adjustRightInd",
    "snapToGrid",
    "spacing",
    "ind",
    "contextualSpacing",
    "mirrorIndents",
    "suppressOverlap",
    "jc",
    "textDirection",
    "textAlignment",
    "textboxTightWrap",
    "outlineLvl",
    "divId",
    "cnfStyle",
    "rPr",
    "sectPr",
    "pPrChange",
];
const RPR: &[&str] = &[
    "rStyle",
    "rFonts",
    "b",
    "bCs",
    "i",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "noProof",
    "snapToGrid",
    "vanish",
    "webHidden",
    "color",
    "spacing",
    "w",
    "kern",
    "position",
    "sz",
    "szCs",
    "highlight",
    "u",
    "effect",
    "bdr",
    "shd",
    "fitText",
    "vertAlign",
    "rtl",
    "cs",
    "em",
    "lang",
    "eastAsianLayout",
    "specVanish",
    "oMath",
];
const TBLPR: &[&str] = &[
    "tblStyle",
    "tblpPr",
    "tblOverlap",
    "bidiVisual",
    "tblStyleRowBandSize",
    "tblStyleColBandSize",
    "tblW",
    "jc",
    "tblCellSpacing",
    "tblInd",
    "tblBorders",
    "shd",
    "tblLayout",
    "tblCellMar",
    "tblLook",
    "tblCaption",
    "tblDescription",
];
const TCPR: &[&str] = &[
    "cnfStyle",
    "tcW",
    "gridSpan",
    "hMerge",
    "vMerge",
    "tcBorders",
    "shd",
    "noWrap",
    "tcMar",
    "textDirection",
    "tcFitText",
    "vAlign",
    "hideMark",
];
const SECTPR: &[&str] = &[
    "headerReference",
    "footerReference",
    "footnotePr",
    "endnotePr",
    "type",
    "pgSz",
    "pgMar",
    "paperSrc",
    "pgBorders",
    "lnNumType",
    "pgNumType",
    "cols",
    "formProt",
    "vAlign",
    "noEndnote",
    "titlePg",
    "textDirection",
    "bidi",
    "rtlGutter",
    "docGrid",
    "printerSettings",
];
const LVL: &[&str] = &[
    "start",
    "numFmt",
    "lvlRestart",
    "pStyle",
    "isLgl",
    "suff",
    "lvlText",
    "lvlPicBulletId",
    "legacy",
    "lvlJc",
    "pPr",
    "rPr",
];
const STYLE: &[&str] = &[
    "name",
    "aliases",
    "basedOn",
    "next",
    "link",
    "autoRedefine",
    "hidden",
    "uiPriority",
    "semiHidden",
    "unhideWhenUsed",
    "qFormat",
    "locked",
    "personal",
    "personalCompose",
    "personalReply",
    "rsid",
    "pPr",
    "rPr",
    "tblPr",
    "trPr",
    "tcPr",
    "tblStylePr",
];
const TBL: &[&str] = &["tblPr", "tblGrid", "tr"];
const TR: &[&str] = &["tblPrEx", "trPr", "tc"];
const TC: &[&str] = &["tcPr", "p", "tbl"];
const ANCHOR: &[&str] = &[
    "simplePos",
    "positionH",
    "positionV",
    "extent",
    "effectExtent",
    "wrap",
    "docPr",
    "cNvGraphicFramePr",
    "graphic",
];
const INLINE: &[&str] = &[
    "extent",
    "effectExtent",
    "docPr",
    "cNvGraphicFramePr",
    "graphic",
];
/// CT_WordprocessingShape, CT_ShapeProperties (the geometry and fill choices are one slot each),
/// CT_LineProperties and CT_Transform2D.
const WSP: &[&str] = &[
    "cNvPr",
    "cNvSpPr",
    "cNvCnPr",
    "spPr",
    "style",
    "extLst",
    "txbx",
    "linkedTxbx",
    "bodyPr",
];
const SPPR: &[&str] = &[
    "xfrm",
    "custGeom",
    "prstGeom",
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
    "ln",
    "effectLst",
    "effectDag",
    "scene3d",
    "sp3d",
    "extLst",
];
const LN: &[&str] = &[
    "noFill",
    "solidFill",
    "gradFill",
    "pattFill",
    "prstDash",
    "custDash",
    "round",
    "bevel",
    "miter",
    "headEnd",
    "tailEnd",
    "extLst",
];
const XFRM: &[&str] = &["off", "ext", "chOff", "chExt"];
const ABSTRACT: &[&str] = &[
    "nsid",
    "multiLevelType",
    "tmpl",
    "name",
    "styleLink",
    "numStyleLink",
    "lvl",
];
const TBLBORDERS: &[&str] = &[
    "top", "left", "start", "bottom", "right", "end", "insideH", "insideV",
];
const PBDR: &[&str] = &["top", "left", "bottom", "right", "between", "bar"];

fn table_for(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "w:pPr" => PPR,
        "w:rPr" => RPR,
        "w:tblPr" => TBLPR,
        "w:tcPr" => TCPR,
        "w:sectPr" => SECTPR,
        "w:lvl" => LVL,
        "w:style" => STYLE,
        "w:tbl" => TBL,
        "w:tr" => TR,
        "w:tc" => TC,
        "wp:anchor" => ANCHOR,
        "wp:inline" => INLINE,
        "wps:wsp" => WSP,
        "wps:spPr" => SPPR,
        "a:ln" => LN,
        "a:xfrm" => XFRM,
        "w:abstractNum" => ABSTRACT,
        "w:tblBorders" | "w:tcBorders" => TBLBORDERS,
        "w:pBdr" => PBDR,
        _ => return None,
    })
}

fn rank(table: &[&str], child: &str) -> Option<usize> {
    let local = child.split(':').nth(1).unwrap_or(child);
    // `wrapSquare`, `wrapNone`, ...: all the one choice.
    let local = if local.starts_with("wrap") {
        "wrap"
    } else {
        local
    };
    table.iter().position(|t| *t == local)
}

/// Check the children of every element that has a schema sequence.
pub fn check_order(n: &Node, part: &str, errors: &mut Vec<String>) {
    if let Some(t) = table_for(&n.name) {
        let mut last = 0usize;
        let mut last_name = "";
        for c in &n.children {
            match rank(t, &c.name) {
                Some(r) if r >= last => {
                    last = r;
                    last_name = &c.name;
                }
                Some(_) => errors.push(format!(
                    "{part}: {} after {} inside {}",
                    c.name, last_name, n.name
                )),
                None => errors.push(format!("{part}: unexpected {} inside {}", c.name, n.name)),
            }
        }
    }
    if n.name == "w:p" || n.name == "w:r" {
        let first = if n.name == "w:p" { "w:pPr" } else { "w:rPr" };
        if n.children.iter().skip(1).any(|c| c.name == first) {
            errors.push(format!("{part}: {first} is not first in {}", n.name));
        }
    }
    for c in &n.children {
        check_order(c, part, errors);
    }
}

fn collect_attr<'a>(n: &'a Node, name: &str, out: &mut Vec<&'a str>) {
    if let Some(v) = n.attr(name) {
        out.push(v);
    }
    for c in &n.children {
        collect_attr(c, name, out);
    }
}

fn collect_named<'a>(n: &'a Node, name: &str, out: &mut Vec<&'a Node>) {
    if n.name == name {
        out.push(n);
    }
    for c in &n.children {
        collect_named(c, name, out);
    }
}

/// What makes Word open a file without offering a repair: well-formed XML
/// parts, content types for every part, relationships that resolve, ids that
/// are unique, element order. Returns the problems found.
pub fn validate(bytes: &[u8]) -> Vec<String> {
    validate_with(bytes, true)
}

/// As [`validate`]; `strict_carried` false leaves the element order of
/// `styles.xml` and `numbering.xml` unchecked, for packages that carry the
/// producer's own (LibreOffice writes `w:pStyle` before `w:numFmt`, which
/// Word reads all the same).
pub fn validate_with(bytes: &[u8], strict_carried: bool) -> Vec<String> {
    let mut errors = Vec::new();
    let pkg = match Package::open(bytes) {
        Ok(p) => p,
        Err(e) => return vec![format!("not a zip: {e}")],
    };
    if pkg.parts.first().map(|p| p.0.as_str()) != Some("[Content_Types].xml") {
        errors.push("[Content_Types].xml is not the first entry".into());
    }
    let mut names = BTreeSet::new();
    for (n, _) in &pkg.parts {
        if !names.insert(n.clone()) {
            errors.push(format!("duplicate part {n}"));
        }
    }
    // Content types.
    let ct = pkg.xml("[Content_Types].xml").ok().flatten();
    let Some(ct) = ct else {
        errors.push("no [Content_Types].xml".into());
        return errors;
    };
    let mut defaults = BTreeSet::new();
    let mut overrides = BTreeSet::new();
    for c in &ct.children {
        if c.name.ends_with("Default") {
            defaults.insert(c.attr("Extension").unwrap_or("").to_ascii_lowercase());
        } else if c.name.ends_with("Override") {
            overrides.insert(c.attr("PartName").unwrap_or("").to_owned());
        }
    }
    for p in &overrides {
        if !names.contains(p.trim_start_matches('/')) {
            errors.push(format!("override for missing part {p}"));
        }
    }
    for n in &names {
        if n == "[Content_Types].xml" {
            continue;
        }
        let ext = n.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if !overrides.contains(&format!("/{n}")) && !defaults.contains(&ext) {
            errors.push(format!("no content type for {n}"));
        }
    }
    // XML parts parse; relationships resolve; order.
    for (n, data) in &pkg.parts {
        if n.ends_with(".xml") || n.ends_with(".rels") {
            let s = String::from_utf8_lossy(data);
            let root = match dom::parse(&s) {
                Ok(r) => r,
                Err(e) => {
                    errors.push(format!("{n}: not well-formed: {e}"));
                    continue;
                }
            };
            let carried = n == "word/styles.xml" || n == "word/numbering.xml";
            if n.starts_with("word/")
                && !n.contains("/_rels/")
                && !n.contains("theme")
                && (strict_carried || !carried)
            {
                check_order(&root, n, &mut errors);
            }
            if n.ends_with(".rels") {
                let owner = n.replace("_rels/", "");
                let owner = owner.trim_end_matches(".rels");
                let mut ids = BTreeSet::new();
                for r in root
                    .children
                    .iter()
                    .filter(|c| c.name.ends_with("Relationship"))
                {
                    let id = r.attr("Id").unwrap_or("");
                    if !ids.insert(id.to_owned()) {
                        errors.push(format!("{n}: duplicate relationship id {id}"));
                    }
                    if r.attr("TargetMode") != Some("External") {
                        let t = pkg::resolve(owner, r.attr("Target").unwrap_or(""));
                        if !names.contains(&t) {
                            errors.push(format!("{n}: {id} targets missing part {t}"));
                        }
                    }
                }
            }
        }
    }
    // r:ids in each regenerated part exist in that part's relationships.
    for (n, data) in &pkg.parts {
        let is_ours = n == "word/document.xml"
            || n.starts_with("word/header")
            || n.starts_with("word/footer")
            || n == "word/footnotes.xml"
            || n == "word/endnotes.xml"
            || n == "word/comments.xml";
        if !is_ours || !n.ends_with(".xml") {
            continue;
        }
        let Ok(root) = dom::parse(&String::from_utf8_lossy(data)) else {
            continue;
        };
        let rels = pkg::read_rels(&pkg, n);
        let mut used = Vec::new();
        for a in ["r:id", "r:embed", "r:link"] {
            collect_attr(&root, a, &mut used);
        }
        for u in used {
            if !rels.iter().any(|r| r.id == u) {
                errors.push(format!("{n}: {u} has no relationship"));
            }
        }
        // Unique drawing and bookmark ids.
        let mut prs = Vec::new();
        collect_named(&root, "wp:docPr", &mut prs);
        let mut seen = BTreeSet::new();
        for p in prs {
            if !seen.insert(p.attr("id").unwrap_or("").to_owned()) {
                errors.push(format!(
                    "{n}: duplicate docPr id {}",
                    p.attr("id").unwrap_or("")
                ));
            }
        }
        let mut bms = Vec::new();
        collect_named(&root, "w:bookmarkStart", &mut bms);
        let mut seen = BTreeSet::new();
        for b in bms {
            if !seen.insert(b.attr("w:id").unwrap_or("").to_owned()) {
                errors.push(format!("{n}: duplicate bookmark id"));
            }
        }
    }
    // The main part ends its body with section properties, and its
    // footnote references have footnotes.
    if let Some(doc) = pkg.xml("word/document.xml").ok().flatten() {
        match doc.child("w:body").and_then(|b| b.children.last()) {
            Some(l) if l.name == "w:sectPr" => {}
            _ => errors.push("w:body does not end with w:sectPr".into()),
        }
        let mut refs = Vec::new();
        collect_named(&doc, "w:footnoteReference", &mut refs);
        if !refs.is_empty() {
            let have: BTreeSet<String> = pkg
                .xml("word/footnotes.xml")
                .ok()
                .flatten()
                .map(|f| {
                    f.children
                        .iter()
                        .filter_map(|c| c.attr("w:id").map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            for r in refs {
                if !have.contains(r.attr("w:id").unwrap_or("")) {
                    errors.push("footnote reference without a footnote".into());
                }
            }
        }
    }
    errors
}

/// Assert two fingerprints equal, naming the first line that differs.
pub fn assert_same(name: &str, a: &str, b: &str) {
    if a == b {
        return;
    }
    let (la, lb): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
    for i in 0..la.len().max(lb.len()) {
        if la.get(i) != lb.get(i) {
            panic!(
                "{name}: line {i} differs\n context: {}\n before: {}\n after:  {}",
                la[i.saturating_sub(2)..i].join(" | "),
                la.get(i).unwrap_or(&"(none)"),
                lb.get(i).unwrap_or(&"(none)")
            );
        }
    }
}
