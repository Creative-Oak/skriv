// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `styles.xml` and `numbering.xml`: carried from the original with what
//! the document needs added, or written fresh.

use super::body::{level_indent_of, para_props, run_props};
use super::{ROOT_NS, W, xml_decl};
use crate::dom::{self, Out};
use crate::names;
use skriv_model::{ListLevelKind, ListStyle, Style};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Numbering definitions the writer adds, and which numId each ODF list
/// style got.
#[derive(Default)]
pub struct NumState {
    by_style: HashMap<String, i64>,
    used: HashSet<String>,
    abs_of_style: HashMap<String, i64>,
    abstracts: Vec<String>,
    nums: Vec<String>,
    next_num: i64,
    next_abs: i64,
    started: bool,
}

fn num_format(f: Option<&str>) -> &'static str {
    match f {
        Some("a") => "lowerLetter",
        Some("A") => "upperLetter",
        Some("i") => "lowerRoman",
        Some("I") => "upperRoman",
        Some("") => "none",
        _ => "decimal",
    }
}

fn abstract_xml(id: i64, ls: Option<&ListStyle>) -> String {
    let mut o = Out::new();
    o.start("w:abstractNum", &[("w:abstractNumId", &id.to_string())]);
    o.empty("w:multiLevelType", &[("w:val", "hybridMultilevel")]);
    for lv in 1..=9u8 {
        let level = ls.and_then(|l| l.level(lv));
        let ilvl = (lv - 1).to_string();
        o.start("w:lvl", &[("w:ilvl", &ilvl)]);
        let (fmt, text, start, rfonts) = match level {
            Some(l) if matches!(l.kind, ListLevelKind::Bullet | ListLevelKind::Image) => {
                let ch = l.attrs.get("text:bullet-char").unwrap_or("\u{2022}");
                let pua = ch
                    .chars()
                    .next()
                    .is_some_and(|c| ('\u{F000}'..='\u{F0FF}').contains(&c));
                ("bullet".to_owned(), ch.to_owned(), 1, pua)
            }
            Some(l) => {
                let d = l.display_levels().clamp(1, lv);
                let nums: Vec<String> = (lv + 1 - d..=lv).map(|k| format!("%{k}")).collect();
                let text = format!(
                    "{}{}{}",
                    l.attrs.get("style:num-prefix").unwrap_or(""),
                    nums.join("."),
                    l.attrs.get("style:num-suffix").unwrap_or("")
                );
                let start = l
                    .attrs
                    .get("text:start-value")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
                (num_format(l.num_format()).to_owned(), text, start, false)
            }
            None => {
                let ch = ["\u{2022}", "\u{25E6}", "\u{25AA}"][usize::from((lv - 1) % 3)];
                ("bullet".to_owned(), ch.to_owned(), 1, false)
            }
        };
        o.empty("w:start", &[("w:val", &start.to_string())]);
        o.empty("w:numFmt", &[("w:val", &fmt)]);
        o.empty("w:lvlText", &[("w:val", &text)]);
        o.empty("w:lvlJc", &[("w:val", "left")]);
        let (ml, ti) = level
            .map(level_indent_of)
            .filter(|(m, t)| *m != 0 || *t != 0)
            .unwrap_or((720 * i64::from(lv), -360));
        o.start("w:pPr", &[]);
        let (l, k) = (ml.to_string(), ti.unsigned_abs().to_string());
        o.empty(
            "w:ind",
            &[
                ("w:left", &l),
                (if ti < 0 { "w:hanging" } else { "w:firstLine" }, &k),
            ],
        );
        o.end("w:pPr");
        if rfonts {
            o.start("w:rPr", &[]);
            o.empty(
                "w:rFonts",
                &[
                    ("w:ascii", "Symbol"),
                    ("w:hAnsi", "Symbol"),
                    ("w:hint", "default"),
                ],
            );
            o.end("w:rPr");
        }
        o.end("w:lvl");
    }
    o.end("w:abstractNum");
    o.s
}

impl W<'_> {
    fn num_init(&mut self) {
        if self.num.started {
            return;
        }
        self.num.started = true;
        let (max_num, max_abs) = match &self.orig {
            Some(o) => (
                o.num_ids.iter().copied().max().unwrap_or(0),
                o.max_abstract + 1,
            ),
            None => (0, 0),
        };
        self.num.next_num = max_num + 1;
        self.num.next_abs = max_abs;
    }

    /// The numId for a paragraph in a list of this ODF list style. A list
    /// that continues numbering reuses the last numId; a list that starts
    /// afresh over a style already used gets a new one that restarts.
    pub fn num_id_for(&mut self, style: &str, cont: bool) -> i64 {
        self.num_init();
        if cont && let Some(&id) = self.num.by_style.get(style) {
            return id;
        }
        let first = self.num.used.insert(style.to_owned());
        let orig_id = style
            .strip_prefix("LN")
            .and_then(|k| k.parse::<i64>().ok())
            .filter(|k| self.orig.as_ref().is_some_and(|o| o.num_ids.contains(k)));
        if first {
            if let Some(k) = orig_id {
                self.num.by_style.insert(style.to_owned(), k);
                if let Some(a) = self
                    .orig
                    .as_ref()
                    .and_then(|o| o.num_abs.iter().find(|(n, _)| *n == k))
                {
                    self.num.abs_of_style.insert(style.to_owned(), a.1);
                }
                return k;
            }
            let abs = self.num.next_abs;
            self.num.next_abs += 1;
            let ls = self.doc.styles.list_style(style);
            self.num.abstracts.push(abstract_xml(abs, ls));
            self.num.abs_of_style.insert(style.to_owned(), abs);
            let id = self.num.next_num;
            self.num.next_num += 1;
            self.num.nums.push(format!(
                "<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{abs}\"/></w:num>"
            ));
            self.num.by_style.insert(style.to_owned(), id);
            return id;
        }
        // Restart: a new num over the same abstract numbering.
        let abs = self.num.abs_of_style.get(style).copied().unwrap_or(0);
        let id = self.num.next_num;
        self.num.next_num += 1;
        let mut x = format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{abs}\"/>");
        for l in 0..9 {
            x.push_str(&format!(
                "<w:lvlOverride w:ilvl=\"{l}\"><w:startOverride w:val=\"1\"/></w:lvlOverride>"
            ));
        }
        x.push_str("</w:num>");
        self.num.nums.push(x);
        self.num.by_style.insert(style.to_owned(), id);
        id
    }

    /// `numbering.xml` as it should be written, or None to leave the
    /// original's (or none at all).
    pub(super) fn numbering_xml(&self) -> Option<String> {
        if self.num.nums.is_empty() {
            return None;
        }
        let abs: String = self.num.abstracts.concat();
        let nums: String = self.num.nums.concat();
        if let Some(o) = &self.orig
            && let Some(src) = numbering_part(o)
        {
            let at_num = src.find("<w:num ").or_else(|| src.find("</w:numbering>"));
            let end = src.rfind("</w:numbering>");
            if let (Some(a), Some(e)) = (at_num, end) {
                let mut s = String::with_capacity(src.len() + abs.len() + nums.len());
                s.push_str(&src[..a]);
                s.push_str(&abs);
                s.push_str(&src[a..e]);
                s.push_str(&nums);
                s.push_str(&src[e..]);
                return Some(s);
            }
        }
        Some(format!(
            "{}<w:numbering {ROOT_NS}>{abs}{nums}</w:numbering>",
            xml_decl()
        ))
    }

    // ------------------------------------------------------------ styles

    fn style_def(&mut self, odf: &str, id: &str) -> String {
        let doc = self.doc;
        let found = doc
            .styles
            .find("paragraph", odf)
            .map(|(s, _)| (s, "paragraph"))
            .or_else(|| doc.styles.find("text", odf).map(|(s, _)| (s, "character")));
        let Some((s, ty)) = found else {
            return minimal_style(odf, id);
        };
        self.full_style(s, ty, odf, id)
    }

    fn full_style(&mut self, s: &Style, ty: &str, odf: &str, id: &str) -> String {
        let (wname, _) = names::word_names(odf, s.attrs.get("style:display-name"));
        let mut o = Out::new();
        let default = odf == "Standard" && ty == "paragraph";
        let mut at = vec![("w:type", ty), ("w:styleId", id)];
        if default {
            at.push(("w:default", "1"));
        }
        o.start("w:style", &at);
        o.empty("w:name", &[("w:val", &wname)]);
        if let Some(p) = s.parent().filter(|p| *p != odf) {
            let dn = doc_display(self, p);
            let pid = self.style_id(p, dn.as_deref());
            o.empty("w:basedOn", &[("w:val", &pid)]);
        }
        if ty == "paragraph"
            && let Some(n) = s.attrs.get("style:next-style-name").filter(|n| *n != odf)
        {
            let dn = doc_display(self, n);
            let nid = self.style_id(n, dn.as_deref());
            o.empty("w:next", &[("w:val", &nid)]);
        }
        o.empty("w:qFormat", &[]);
        if ty == "paragraph" {
            let mut pp = para_props(s);
            if let Some(l) = s
                .attrs
                .get("style:default-outline-level")
                .and_then(|v| v.parse::<u8>().ok())
            {
                pp.outline = Some(l.saturating_sub(1));
            }
            let num = s
                .list_style()
                .filter(|l| self.doc.styles.list_style(l).is_some())
                .map(|l| (self.num_id_for(l, true), 0u8));
            let mut x = Out::new();
            pp.write_children(None, num, &mut x);
            if !x.s.is_empty() {
                o.start("w:pPr", &[]);
                o.raw(&x.s);
                o.end("w:pPr");
            }
        }
        let rp = run_props(s);
        if let Some(f) = &rp.font {
            self.fonts.insert(f.clone());
        }
        let mut x = Out::new();
        rp.write_children(None, &mut x);
        if !x.s.is_empty() {
            o.start("w:rPr", &[]);
            o.raw(&x.s);
            o.end("w:rPr");
        }
        o.end("w:style");
        o.s
    }

    fn doc_defaults(&self) -> String {
        let doc = self.doc;
        let rp = doc
            .styles
            .default_style("paragraph")
            .map(run_props)
            .unwrap_or_default();
        let mut x = Out::new();
        rp.write_children(None, &mut x);
        let mut o = String::from("<w:docDefaults>");
        if !x.s.is_empty() {
            o.push_str(&format!(
                "<w:rPrDefault><w:rPr>{}</w:rPr></w:rPrDefault>",
                x.s
            ));
        }
        let pp = doc
            .styles
            .default_style("paragraph")
            .map(para_props)
            .unwrap_or_default();
        let mut y = Out::new();
        pp.write_children(None, None, &mut y);
        if !y.s.is_empty() {
            o.push_str(&format!(
                "<w:pPrDefault><w:pPr>{}</w:pPr></w:pPrDefault>",
                y.s
            ));
        }
        o.push_str("</w:docDefaults>");
        o
    }

    /// `styles.xml`: the original's text with the styles the document uses
    /// and the original lacks appended, or a fresh part.
    pub(super) fn styles_xml(&mut self) -> String {
        if self.orig.is_none() {
            self.style_id("Standard", None);
        }
        let mut done: BTreeSet<String> = BTreeSet::new();
        let mut added = String::new();
        loop {
            let pending: Vec<(String, String)> = self
                .style_ids
                .iter()
                .filter(|(o, _)| !done.contains(*o))
                .map(|(o, i)| (o.clone(), i.clone()))
                .collect();
            if pending.is_empty() {
                break;
            }
            for (odf, id) in pending {
                done.insert(odf.clone());
                if self.orig.as_ref().is_some_and(|o| o.styles.has(&id)) {
                    continue;
                }
                added.push_str(&self.style_def(&odf, &id));
            }
        }
        if !self.comments.is_empty()
            && !self
                .orig
                .as_ref()
                .is_some_and(|o| o.styles.has("CommentReference"))
        {
            added.push_str(
                "<w:style w:type=\"character\" w:styleId=\"CommentReference\"><w:name w:val=\"annotation reference\"/><w:basedOn w:val=\"DefaultParagraphFont\"/><w:semiHidden/><w:rPr><w:sz w:val=\"16\"/><w:szCs w:val=\"16\"/></w:rPr></w:style>",
            );
        }
        if let Some(o) = &self.orig
            && let Some(src) = styles_part(o)
            && let Some(e) = src.rfind("</w:styles>")
        {
            let mut s = String::with_capacity(src.len() + added.len());
            s.push_str(&src[..e]);
            s.push_str(&added);
            s.push_str(&src[e..]);
            return s;
        }
        let mut s = format!("{}<w:styles {ROOT_NS}>", xml_decl());
        s.push_str(&self.doc_defaults());
        s.push_str(
            "<w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\"><w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/><w:semiHidden/><w:unhideWhenUsed/></w:style>",
        );
        s.push_str(
            "<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>",
        );
        s.push_str(
            "<w:style w:type=\"numbering\" w:default=\"1\" w:styleId=\"NoList\"><w:name w:val=\"No List\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/></w:style>",
        );
        s.push_str(&added);
        s.push_str("</w:styles>");
        s
    }
}

fn doc_display(w: &W<'_>, odf: &str) -> Option<String> {
    w.doc
        .styles
        .find("paragraph", odf)
        .or_else(|| w.doc.styles.find("text", odf))
        .and_then(|(s, _)| s.attrs.get("style:display-name").map(str::to_owned))
}

/// A style the document refers to but does not define.
fn minimal_style(odf: &str, id: &str) -> String {
    let (wname, _) = names::word_names(odf, None);
    let character =
        odf.ends_with("_Symbol") || odf == "Internet_20_link" || odf.ends_with("_20_Characters");
    let mut o = Out::new();
    o.start(
        "w:style",
        &[
            ("w:type", if character { "character" } else { "paragraph" }),
            ("w:styleId", id),
        ],
    );
    o.empty("w:name", &[("w:val", &wname)]);
    if odf == "Standard" {
        // handled by the caller's default
    }
    if character {
        o.start("w:rPr", &[]);
        match odf {
            "Internet_20_link" => {
                o.empty("w:color", &[("w:val", "0563C1")]);
                o.empty("w:u", &[("w:val", "single")]);
            }
            _ => o.empty("w:vertAlign", &[("w:val", "superscript")]),
        }
        o.end("w:rPr");
    } else {
        o.empty("w:qFormat", &[]);
    }
    o.end("w:style");
    let _ = dom::text;
    o.s
}

fn styles_part(o: &super::Orig) -> Option<String> {
    part_of(o, "styles")
}

fn numbering_part(o: &super::Orig) -> Option<String> {
    part_of(o, "numbering")
}

fn part_of(o: &super::Orig, kind: &str) -> Option<String> {
    let rel = crate::pkg::read_rels(&o.pkg, &o.main)
        .into_iter()
        .find(|r| r.kind == kind)?;
    o.pkg.get_str(&crate::pkg::resolve(&o.main, &rel.target))
}
