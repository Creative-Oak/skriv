// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `word/styles.xml`: document defaults and styles, as the ODF named styles
//! the editor knows, plus what the body reader needs to resolve a table
//! style or a paragraph's numbering.

use crate::dom::{self, Node};
use crate::names;
use crate::props::{ParaProps, RunProps};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Paragraph,
    Character,
    Table,
    Numbering,
}

#[derive(Clone, Debug)]
pub struct StyleDef {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub based_on: Option<String>,
    pub next: Option<String>,
    pub ppr: ParaProps,
    pub rpr: RunProps,
    /// Table styles: the `w:tblPr` and `w:tcPr` of the whole table, and each
    /// conditional part (`w:tblStylePr`) with its type.
    pub tbl_pr: Option<Node>,
    pub tc_pr: Option<Node>,
    pub parts: Vec<(String, StylePart)>,
}

#[derive(Clone, Debug, Default)]
pub struct StylePart {
    pub ppr: ParaProps,
    pub rpr: RunProps,
    pub tc_pr: Option<Node>,
}

#[derive(Clone, Debug, Default)]
pub struct StyleSheet {
    pub def_ppr: ParaProps,
    pub def_rpr: RunProps,
    pub styles: Vec<StyleDef>,
    /// Style id to position in `styles` (the first of a repeated id), and
    /// the first default style of each kind; built by `parse`.
    by_id: HashMap<String, usize>,
    defaults: HashMap<Kind, usize>,
}

impl StyleSheet {
    pub fn parse(root: &Node) -> StyleSheet {
        let mut s = StyleSheet::default();
        if let Some(d) = root.child("w:docDefaults") {
            if let Some(p) = d.child("w:pPrDefault").and_then(|p| p.child("w:pPr")) {
                s.def_ppr = ParaProps::from_xml(p);
            }
            if let Some(r) = d.child("w:rPrDefault").and_then(|p| p.child("w:rPr")) {
                s.def_rpr = RunProps::from_xml(r);
            }
        }
        for st in root.children_named("w:style") {
            let kind = match st.attr("w:type") {
                Some("character") => Kind::Character,
                Some("table") => Kind::Table,
                Some("numbering") => Kind::Numbering,
                _ => Kind::Paragraph,
            };
            let Some(id) = st.attr("w:styleId") else {
                continue;
            };
            let parts = st
                .children_named("w:tblStylePr")
                .filter_map(|p| {
                    Some((
                        p.attr("w:type")?.to_owned(),
                        StylePart {
                            ppr: p
                                .child("w:pPr")
                                .map(ParaProps::from_xml)
                                .unwrap_or_default(),
                            rpr: p.child("w:rPr").map(RunProps::from_xml).unwrap_or_default(),
                            tc_pr: p.child("w:tcPr").cloned(),
                        },
                    ))
                })
                .collect();
            let at = s.styles.len();
            s.by_id.entry(id.to_owned()).or_insert(at);
            if matches!(st.attr("w:default"), Some("1" | "true" | "on")) {
                s.defaults.entry(kind).or_insert(at);
            }
            s.styles.push(StyleDef {
                id: id.to_owned(),
                name: st.child_val("w:name").unwrap_or(id).to_owned(),
                kind,
                based_on: st.child_val("w:basedOn").map(str::to_owned),
                next: st.child_val("w:next").map(str::to_owned),
                ppr: st
                    .child("w:pPr")
                    .map(ParaProps::from_xml)
                    .unwrap_or_default(),
                rpr: st
                    .child("w:rPr")
                    .map(RunProps::from_xml)
                    .unwrap_or_default(),
                tbl_pr: st.child("w:tblPr").cloned(),
                tc_pr: st.child("w:tcPr").cloned(),
                parts,
            });
        }
        s
    }

    pub fn get(&self, id: &str) -> Option<&StyleDef> {
        self.by_id.get(id).map(|i| &self.styles[*i])
    }

    pub fn default_of(&self, kind: Kind) -> Option<&StyleDef> {
        self.defaults.get(&kind).map(|i| &self.styles[*i])
    }

    /// The style and its ancestors, nearest first.
    pub fn chain(&self, id: &str) -> Vec<&StyleDef> {
        let mut out = Vec::new();
        let mut cur = self.get(id);
        while let Some(s) = cur {
            if out.len() > 32 || out.iter().any(|o: &&StyleDef| o.id == s.id) {
                break;
            }
            out.push(s);
            cur = s.based_on.as_deref().and_then(|b| self.get(b));
        }
        out
    }

    /// The paragraph properties a style chain sets (nearest wins), without
    /// the document defaults.
    pub fn para_props(&self, id: &str) -> ParaProps {
        let mut p = ParaProps::default();
        for s in self.chain(id).iter().rev() {
            p.merge(&s.ppr);
        }
        p
    }

    pub fn run_props(&self, id: &str) -> RunProps {
        let mut p = RunProps::default();
        for s in self.chain(id).iter().rev() {
            p.merge(&s.rpr);
        }
        p
    }

    /// The outline level (0-based) a paragraph style carries, through its
    /// ancestors.
    pub fn outline(&self, id: &str) -> Option<u8> {
        self.chain(id)
            .iter()
            .find_map(|s| s.ppr.outline)
            .filter(|l| *l < 9)
    }
}

/// Named ODF styles and the default styles, as the content of
/// `office:styles` (without list styles and notes configuration).
pub fn named_styles_xml(
    sheet: &StyleSheet,
    numbering: &super::numbering::Numbering,
    fonts: &mut Vec<String>,
) -> String {
    let mut o = dom::Out::new();
    // Document defaults.
    let mut note_font = |f: &Option<String>| {
        if let Some(f) = f
            && !fonts.contains(f)
        {
            fonts.push(f.clone());
        }
    };
    let mut run = sheet.def_rpr.clone();
    if run.size.is_none() {
        run.size = Some(20);
    }
    note_font(&run.font);
    o.start("style:default-style", &[("style:family", "paragraph")]);
    emit_para_props(&sheet.def_ppr, &mut o);
    emit_text_props(&run, &mut o);
    o.end("style:default-style");
    for s in &sheet.styles {
        let family = match s.kind {
            Kind::Paragraph => "paragraph",
            Kind::Character => "text",
            _ => continue,
        };
        if s.kind == Kind::Character && s.name.eq_ignore_ascii_case("default paragraph font") {
            continue;
        }
        let name = names::odf_name(&s.id, &s.name);
        let disp = names::display_name(&s.id, &s.name);
        let mut at: Vec<(String, String)> = vec![("style:name".into(), name.clone())];
        if disp != names::decode(&name) && disp != name {
            at.push(("style:display-name".into(), disp));
        }
        at.push(("style:family".into(), family.into()));
        if let Some(b) = &s.based_on
            && let Some(bs) = sheet.get(b)
        {
            at.push((
                "style:parent-style-name".into(),
                names::odf_name(&bs.id, &bs.name),
            ));
        }
        if let Some(nx) = &s.next
            && s.kind == Kind::Paragraph
            && let Some(ns) = sheet.get(nx)
            && ns.id != s.id
        {
            at.push((
                "style:next-style-name".into(),
                names::odf_name(&ns.id, &ns.name),
            ));
        }
        if s.kind == Kind::Paragraph
            && let Some(l) = s.ppr.outline.filter(|l| *l < 9)
        {
            at.push(("style:default-outline-level".into(), (l + 1).to_string()));
        }
        if s.kind == Kind::Paragraph
            && let Some((id, lvl)) = s.ppr.num
            && id > 0
            && numbering
                .level(id, lvl.unwrap_or(0))
                .is_none_or(|l| l.fmt != "none")
        {
            at.push(("style:list-style-name".into(), format!("LN{id}")));
        }
        at.push(("style:class".into(), "text".into()));
        let refs: Vec<(&str, &str)> = at.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        o.start("style:style", &refs);
        if s.kind == Kind::Paragraph {
            emit_para_props(&s.ppr, &mut o);
        }
        note_font(&s.rpr.font);
        emit_text_props(&s.rpr, &mut o);
        o.end("style:style");
    }
    o.s
}

pub fn emit_para_props(p: &ParaProps, o: &mut dom::Out) {
    let (at, kids) = p.to_odf();
    if at.is_empty() && kids.is_empty() {
        return;
    }
    let refs: Vec<(&str, &str)> = at.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    if kids.is_empty() {
        o.empty("style:paragraph-properties", &refs);
    } else {
        o.start("style:paragraph-properties", &refs);
        for k in kids {
            o.raw(&k);
        }
        o.end("style:paragraph-properties");
    }
}

pub fn emit_text_props(r: &RunProps, o: &mut dom::Out) {
    let at = r.to_odf();
    if at.is_empty() {
        return;
    }
    let refs: Vec<(&str, &str)> = at.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    o.empty("style:text-properties", &refs);
}
