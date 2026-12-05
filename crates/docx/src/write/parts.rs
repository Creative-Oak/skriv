// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The notes and comments parts, and the package they go in: content
//! types, relationships, carried parts, settings, document properties.

use super::{ROOT_NS, W, WRel, xml_decl};
use crate::Error;
use crate::dom::{self, esc_attr, esc_text};
use crate::pkg::{self, Package};
use std::collections::{BTreeMap, BTreeSet};

const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const CT_MAIN: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
const WML: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.";

/// Relationship kinds of the main part that this writer regenerates.
const REGENERATED: [&str; 9] = [
    "header",
    "footer",
    "footnotes",
    "endnotes",
    "comments",
    "commentsExtended",
    "commentsIds",
    "commentsExtensible",
    "image",
];

fn rel_xml(rels: &[(String, String, String, bool)]) -> String {
    let mut s = format!(
        "{}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
        xml_decl()
    );
    for (id, ty, target, ext) in rels {
        s.push_str("<Relationship Id=\"");
        esc_attr(id, &mut s);
        s.push_str("\" Type=\"");
        esc_attr(ty, &mut s);
        s.push_str("\" Target=\"");
        esc_attr(target, &mut s);
        s.push('"');
        if *ext {
            s.push_str(" TargetMode=\"External\"");
        }
        s.push_str("/>");
    }
    s.push_str("</Relationships>");
    s
}

fn wrels(v: &[WRel]) -> Vec<(String, String, String, bool)> {
    v.iter()
        .map(|r| {
            (
                r.id.clone(),
                format!("{REL_BASE}{}", r.kind),
                r.target.clone(),
                r.external,
            )
        })
        .collect()
}

/// Insert `el` before the first of `successors` present in the document
/// text (or before the closing tag): where the schema's sequence puts it.
fn insert_in_order(xml: &mut String, el: &str, successors: &[&str], close: &str) {
    let at = successors
        .iter()
        .filter_map(|n| {
            let mut from = 0;
            while let Some(i) = xml[from..].find(&format!("<{n}")) {
                let end = from + i + n.len() + 1;
                if matches!(xml.as_bytes().get(end), Some(b' ' | b'/' | b'>')) {
                    return Some(from + i);
                }
                from = end;
            }
            None
        })
        .min()
        .or_else(|| xml.rfind(close));
    if let Some(i) = at {
        xml.insert_str(i, el);
    }
}

const AFTER_EVEN_ODD: [&str; 40] = [
    "w:bookFoldRevPrinting",
    "w:bookFoldPrinting",
    "w:bookFoldPrintingSheets",
    "w:drawingGridHorizontalSpacing",
    "w:drawingGridVerticalSpacing",
    "w:displayHorizontalDrawingGridEvery",
    "w:displayVerticalDrawingGridEvery",
    "w:doNotUseMarginsForDrawingGridOrigin",
    "w:drawingGridHorizontalOrigin",
    "w:drawingGridVerticalOrigin",
    "w:doNotShadeFormData",
    "w:noPunctuationKerning",
    "w:characterSpacingControl",
    "w:printTwoOnOne",
    "w:strictFirstAndLastChars",
    "w:noLineBreaksAfter",
    "w:noLineBreaksBefore",
    "w:savePreviewPicture",
    "w:doNotValidateAgainstSchema",
    "w:saveInvalidXml",
    "w:ignoreMixedContent",
    "w:alwaysShowPlaceholderText",
    "w:doNotDemarcateInvalidXml",
    "w:saveXmlDataOnly",
    "w:useXSLTWhenSaving",
    "w:saveThroughXslt",
    "w:showXMLTags",
    "w:alwaysMergeEmptyNamespace",
    "w:updateFields",
    "w:hdrShapeDefaults",
    "w:footnotePr",
    "w:endnotePr",
    "w:compat",
    "w:docVars",
    "w:rsids",
    "m:mathPr",
    "w:attachedSchema",
    "w:themeFontLang",
    "w:clrSchemeMapping",
    "w:shapeDefaults",
];

const AFTER_FOOTNOTE: [&str; 9] = [
    "w:endnotePr",
    "w:compat",
    "w:docVars",
    "w:rsids",
    "m:mathPr",
    "w:themeFontLang",
    "w:clrSchemeMapping",
    "w:shapeDefaults",
    "w:decimalSymbol",
];

impl W<'_> {
    /// Footnotes, endnotes and comments, each with relationships of its own.
    pub(super) fn notes_and_comments(
        &mut self,
        _parts: &mut Vec<(String, Vec<u8>)>,
        doc_rels: &mut Vec<WRel>,
    ) -> Result<(), Error> {
        let had = |s: &W<'_>, kind: &str| {
            s.orig.as_ref().is_some_and(|o| {
                pkg::read_rels(&o.pkg, &o.main)
                    .iter()
                    .any(|r| r.kind == kind)
            })
        };
        for (k, (tag, root, sep_id)) in
            [("footnote", "w:footnotes", 1), ("endnote", "w:endnotes", 1)]
                .iter()
                .enumerate()
        {
            let _ = sep_id;
            let notes = if k == 0 {
                std::mem::take(&mut self.footnotes)
            } else {
                std::mem::take(&mut self.endnotes)
            };
            let kind: &'static str = if k == 0 { "footnotes" } else { "endnotes" };
            if notes.is_empty() && !had(self, kind) {
                continue;
            }
            let saved = std::mem::take(&mut self.rels);
            let saved_rid = std::mem::replace(&mut self.rid, 0);
            let mut x = format!("{}<{root} {ROOT_NS}>", xml_decl());
            for (ty, id) in [("separator", -1), ("continuationSeparator", 0)] {
                let inner = if ty == "separator" {
                    "w:separator"
                } else {
                    "w:continuationSeparator"
                };
                x.push_str(&format!(
                    "<w:{tag} w:type=\"{ty}\" w:id=\"{id}\"><w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:r><{inner}/></w:r></w:p></w:{tag}>"
                ));
            }
            for (id, blocks) in &notes {
                let style = self.style_id(
                    if k == 0 {
                        "Footnote_20_Symbol"
                    } else {
                        "Endnote_20_Symbol"
                    },
                    None,
                );
                let refel = if k == 0 {
                    "w:footnoteRef"
                } else {
                    "w:endnoteRef"
                };
                self.note_ref_run = Some(format!(
                    "<w:r><w:rPr><w:rStyle w:val=\"{style}\"/></w:rPr><{refel}/></w:r>"
                ));
                x.push_str(&format!("<w:{tag} w:id=\"{id}\">"));
                let mut body = String::new();
                self.in_note = true;
                let _ = self.blocks(blocks, &mut body);
                self.in_note = false;
                if let Some(r) = self.note_ref_run.take() {
                    body = format!("<w:p>{r}</w:p>{body}");
                }
                if !body.contains("<w:p") {
                    body.push_str("<w:p/>");
                }
                x.push_str(&body);
                x.push_str(&format!("</w:{tag}>"));
            }
            x.push_str(&format!("</{root}>"));
            let rels = std::mem::replace(&mut self.rels, saved);
            self.rid = saved_rid;
            let name = format!("word/{kind}.xml");
            self.hf_parts.push((name, x, rels));
            doc_rels.push(WRel {
                id: self.fresh_rid(doc_rels),
                kind,
                target: format!("{kind}.xml"),
                external: false,
            });
        }

        if !self.comments.is_empty() {
            let comments = std::mem::take(&mut self.comments);
            let saved = std::mem::take(&mut self.rels);
            let saved_rid = std::mem::replace(&mut self.rid, 0);
            let mut x = format!("{}<w:comments {ROOT_NS}>", xml_decl());
            for (id, a) in &comments {
                x.push_str(&format!("<w:comment w:id=\"{id}\""));
                let mut at = |k: &str, v: &Option<String>| {
                    if let Some(v) = v {
                        x.push_str(&format!(" {k}=\"{}\"", dom::attr(v)));
                    }
                };
                at(
                    "w:author",
                    &Some(a.author.clone().unwrap_or_else(|| "Unknown".into())),
                );
                at(
                    "w:date",
                    &a.date
                        .clone()
                        .map(|d| d.split('.').next().unwrap_or("").to_owned()),
                );
                at("w:initials", &a.initials);
                x.push('>');
                let mut body = String::new();
                let _ = self.blocks(&a.body, &mut body);
                if !body.contains("<w:p") {
                    body.push_str("<w:p/>");
                }
                x.push_str(&body);
                x.push_str("</w:comment>");
            }
            x.push_str("</w:comments>");
            let rels = std::mem::replace(&mut self.rels, saved);
            self.rid = saved_rid;
            self.comments = comments;
            self.hf_parts.push(("word/comments.xml".into(), x, rels));
            doc_rels.push(WRel {
                id: self.fresh_rid(doc_rels),
                kind: "comments",
                target: "comments.xml".into(),
                external: false,
            });
        }
        Ok(())
    }

    fn fresh_rid(&mut self, existing: &[WRel]) -> String {
        loop {
            self.rid += 1;
            let id = format!("rId{}", self.rid);
            if !existing.iter().any(|r| r.id == id) {
                return id;
            }
        }
    }

    /// The finished package.
    pub(super) fn package(
        &mut self,
        document: String,
        doc_rels: Vec<WRel>,
        _parts: Vec<(String, Vec<u8>)>,
    ) -> Result<Vec<u8>, Error> {
        let styles = self.styles_xml();
        let numbering = self.numbering_xml();
        let has_footnotes = self
            .hf_parts
            .iter()
            .any(|(n, ..)| n == "word/footnotes.xml");
        let has_endnotes = self.hf_parts.iter().any(|(n, ..)| n == "word/endnotes.xml");

        let orig = self.orig.take();
        let mut out = Package::default();
        let mut main = "word/document.xml".to_owned();
        // (id, type uri, target, external) of the main part's relationships.
        let mut mrels: Vec<(String, String, String, bool)> = Vec::new();
        let mut ct_over: BTreeMap<String, String> = BTreeMap::new();
        let mut ct_def: BTreeMap<String, String> = BTreeMap::new();
        let mut styles_part = "word/styles.xml".to_owned();
        let mut numbering_part = "word/numbering.xml".to_owned();
        let mut settings_part = "word/settings.xml".to_owned();
        let mut have = (false, false, false);

        if let Some(o) = &orig {
            main = o.main.clone();
            out = o.pkg.clone();
            let orig_rels_xml = o.pkg.xml(&pkg::rels_name(&main)).ok().flatten();
            let mut removed: Vec<String> = vec![main.clone()];
            if let Some(root) = &orig_rels_xml {
                for c in root
                    .children
                    .iter()
                    .filter(|c| c.name.ends_with("Relationship"))
                {
                    let (Some(id), Some(ty), Some(target)) =
                        (c.attr("Id"), c.attr("Type"), c.attr("Target"))
                    else {
                        continue;
                    };
                    let kind = ty.rsplit('/').next().unwrap_or("");
                    let ext = c.attr("TargetMode") == Some("External");
                    if kind == "hyperlink" || REGENERATED.contains(&kind) {
                        if !ext {
                            removed.push(pkg::resolve(&main, target));
                        }
                        continue;
                    }
                    let abs = pkg::resolve(&main, target);
                    match kind {
                        "styles" => {
                            styles_part = abs;
                            have.0 = true;
                        }
                        "numbering" => {
                            numbering_part = abs;
                            have.1 = true;
                        }
                        "settings" => {
                            settings_part = abs;
                            have.2 = true;
                        }
                        _ => {}
                    }
                    mrels.push((id.to_owned(), ty.to_owned(), target.to_owned(), ext));
                }
            }
            for p in &removed {
                out.remove(p);
                out.remove(&pkg::rels_name(p));
            }
            if let Some(ct) = o.pkg.xml("[Content_Types].xml").ok().flatten() {
                for c in &ct.children {
                    if c.name.ends_with("Default") {
                        if let (Some(e), Some(t)) = (c.attr("Extension"), c.attr("ContentType")) {
                            ct_def.insert(e.to_owned(), t.to_owned());
                        }
                    } else if c.name.ends_with("Override")
                        && let (Some(p), Some(t)) = (c.attr("PartName"), c.attr("ContentType"))
                    {
                        ct_over.insert(p.to_owned(), t.to_owned());
                    }
                }
            }
        } else {
            out.put("_rels/.rels", {
                let r = vec![
                    ("rId1".to_owned(), format!("{REL_BASE}officeDocument"), "word/document.xml".to_owned(), false),
                    ("rId2".to_owned(), "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties".to_owned(), "docProps/core.xml".to_owned(), false),
                    ("rId3".to_owned(), format!("{REL_BASE}extended-properties"), "docProps/app.xml".to_owned(), false),
                ];
                rel_xml(&r).into_bytes()
            });
            out.put("docProps/core.xml", self.core_xml().into_bytes());
            out.put(
                "docProps/app.xml",
                format!("{}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>skriv</Application></Properties>", xml_decl()).into_bytes(),
            );
            ct_over.insert(
                "/docProps/core.xml".into(),
                "application/vnd.openxmlformats-package.core-properties+xml".into(),
            );
            ct_over.insert(
                "/docProps/app.xml".into(),
                "application/vnd.openxmlformats-officedocument.extended-properties+xml".into(),
            );
        }

        // Our relationships follow the carried ones.
        let mut next = mrels
            .iter()
            .filter_map(|(i, ..)| i.strip_prefix("rId").and_then(|n| n.parse::<usize>().ok()))
            .max()
            .unwrap_or(0)
            .max(
                doc_rels
                    .iter()
                    .filter_map(|r| {
                        r.id.strip_prefix("rId")
                            .and_then(|n| n.parse::<usize>().ok())
                    })
                    .max()
                    .unwrap_or(0),
            );
        let mut extra =
            |kind: &str, target: &str, mrels: &mut Vec<(String, String, String, bool)>| {
                next += 1;
                mrels.push((
                    format!("rId{next}"),
                    format!("{REL_BASE}{kind}"),
                    target.to_owned(),
                    false,
                ));
            };
        let rel_dir = |p: &str| {
            p.rsplit_once('/')
                .map_or(String::new(), |(d, _)| format!("{d}/"))
        };
        let rel_to = |p: &str, base: &str| p.strip_prefix(&rel_dir(base)).unwrap_or(p).to_owned();
        if !have.0 {
            extra("styles", &rel_to(&styles_part, &main), &mut mrels);
        }
        if numbering.is_some() && !have.1 {
            extra("numbering", &rel_to(&numbering_part, &main), &mut mrels);
        }
        if orig.is_none() {
            extra("settings", &rel_to(&settings_part, &main), &mut mrels);
        }
        mrels.extend(wrels(&doc_rels));

        // Parts.
        out.put(&main, document.into_bytes());
        out.put(&styles_part, styles.into_bytes());
        if let Some(n) = numbering {
            out.put(&numbering_part, n.into_bytes());
            ct_over.insert(format!("/{numbering_part}"), format!("{WML}numbering+xml"));
        }
        ct_over.insert(format!("/{main}"), CT_MAIN.to_owned());
        ct_over.insert(format!("/{styles_part}"), format!("{WML}styles+xml"));

        // Settings: carried, with what the new parts need.
        let mut settings = match (&orig, have.2) {
            (Some(o), true) => o.pkg.get_str(&settings_part),
            _ => None,
        }
        .unwrap_or_else(|| {
            format!(
                "{}<w:settings {ROOT_NS}><w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"720\"/><w:characterSpacingControl w:val=\"doNotCompress\"/><w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>",
                xml_decl()
            )
        });
        if self.even_odd && !settings.contains("<w:evenAndOddHeaders") {
            insert_in_order(
                &mut settings,
                "<w:evenAndOddHeaders/>",
                &AFTER_EVEN_ODD,
                "</w:settings>",
            );
        }
        if has_footnotes && !settings.contains("<w:footnotePr") {
            insert_in_order(
                &mut settings,
                "<w:footnotePr><w:footnote w:id=\"-1\"/><w:footnote w:id=\"0\"/></w:footnotePr>",
                &AFTER_FOOTNOTE,
                "</w:settings>",
            );
        }
        if has_endnotes && !settings.contains("<w:endnotePr") {
            insert_in_order(
                &mut settings,
                "<w:endnotePr><w:endnote w:id=\"-1\"/><w:endnote w:id=\"0\"/></w:endnotePr>",
                &AFTER_FOOTNOTE[1..],
                "</w:settings>",
            );
        }
        out.put(&settings_part, settings.into_bytes());
        ct_over.insert(format!("/{settings_part}"), format!("{WML}settings+xml"));

        // Headers, footers, notes, comments.
        let hf = std::mem::take(&mut self.hf_parts);
        for (name, xml, rels) in &hf {
            out.put(name, xml.clone().into_bytes());
            let ty = if name.contains("/header") {
                "header"
            } else if name.contains("/footer") {
                "footer"
            } else if name.contains("footnotes") {
                "footnotes"
            } else if name.contains("endnotes") {
                "endnotes"
            } else {
                "comments"
            };
            ct_over.insert(format!("/{name}"), format!("{WML}{ty}+xml"));
            if !rels.is_empty() {
                out.put(&pkg::rels_name(name), rel_xml(&wrels(rels)).into_bytes());
            }
        }

        // Pictures. Carried media nothing refers to any more goes.
        let media = std::mem::take(&mut self.media_data);
        for (name, data) in &media {
            out.put(name, data.clone());
            let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            ct_def
                .entry(ext)
                .or_insert_with(|| pkg::image_type(name).to_owned());
        }
        let mut referenced: BTreeSet<String> = media.iter().map(|(n, _)| n.clone()).collect();
        let rel_files: Vec<(String, Vec<u8>)> = out
            .parts
            .iter()
            .filter(|(n, _)| n.ends_with(".rels") && n.as_str() != "_rels/.rels")
            .cloned()
            .collect();
        for (n, data) in rel_files {
            let owner = n.replace("_rels/", "").trim_end_matches(".rels").to_owned();
            if let Ok(root) = dom::parse(&String::from_utf8_lossy(&data)) {
                for c in root
                    .children
                    .iter()
                    .filter(|c| c.name.ends_with("Relationship"))
                {
                    if c.attr("TargetMode") != Some("External")
                        && let Some(t) = c.attr("Target")
                    {
                        referenced.insert(pkg::resolve(&owner, t));
                    }
                }
            }
        }
        let stale: Vec<String> = out
            .parts
            .iter()
            .filter(|(n, _)| n.starts_with("word/media/") && !referenced.contains(n))
            .map(|(n, _)| n.clone())
            .collect();
        for n in stale {
            out.remove(&n);
        }

        // The main part's relationships, then the content types.
        out.put(&pkg::rels_name(&main), rel_xml(&mrels).into_bytes());
        ct_def
            .entry("rels".into())
            .or_insert_with(|| "application/vnd.openxmlformats-package.relationships+xml".into());
        ct_def
            .entry("xml".into())
            .or_insert_with(|| "application/xml".into());
        let names: BTreeSet<String> = out.parts.iter().map(|(n, _)| format!("/{n}")).collect();
        ct_over.retain(|p, _| names.contains(p));
        let mut ct = format!(
            "{}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
            xml_decl()
        );
        for (e, t) in &ct_def {
            ct.push_str(&format!(
                "<Default Extension=\"{}\" ContentType=\"{}\"/>",
                dom::attr(e),
                dom::attr(t)
            ));
        }
        for (p, t) in &ct_over {
            ct.push_str(&format!(
                "<Override PartName=\"{}\" ContentType=\"{}\"/>",
                dom::attr(p),
                dom::attr(t)
            ));
        }
        ct.push_str("</Types>");
        out.put("[Content_Types].xml", ct.into_bytes());
        self.orig = orig;
        out.write()
    }

    /// `docProps/core.xml` for a fresh package, from the document's metadata.
    fn core_xml(&self) -> String {
        let m = &self.doc.meta;
        let mut s = format!(
            "{}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
            xml_decl()
        );
        let mut field = |tag: &str, v: Option<&str>, w3c: bool| {
            if let Some(v) = v.filter(|v| !v.is_empty()) {
                s.push_str(&format!(
                    "<{tag}{}>",
                    if w3c {
                        " xsi:type=\"dcterms:W3CDTF\""
                    } else {
                        ""
                    }
                ));
                esc_text(v, &mut s);
                s.push_str(&format!("</{tag}>"));
            }
        };
        field("dc:title", m.get("dc:title"), false);
        field("dc:subject", m.get("dc:subject"), false);
        field(
            "dc:creator",
            m.get("meta:initial-creator")
                .or_else(|| m.get("dc:creator")),
            false,
        );
        field("dcterms:created", m.get("meta:creation-date"), true);
        field("dcterms:modified", m.get("dc:date"), true);
        s.push_str("</cp:coreProperties>");
        s
    }
}
