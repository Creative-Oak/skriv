// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `w:sectPr`: page size, margins, orientation, headers and footers, as ODF
//! page layouts and master pages.

use super::Ctx;
use crate::dom::{self, Node, Out};
use crate::pkg;
use crate::props::tw_to_len;

#[derive(Clone, Debug)]
pub struct Section {
    pub node: Node,
    /// False for a continuous section: it starts no new page.
    pub new_page: bool,
    pub master: String,
    /// Effective header and footer parts: default, first, even.
    pub header: [Option<String>; 3],
    pub footer: [Option<String>; 3],
    pub title_pg: bool,
}

const KINDS: [&str; 3] = ["default", "first", "even"];

fn sect_sig(
    s: &Node,
    header: &[Option<String>; 3],
    footer: &[Option<String>; 3],
    tp: bool,
) -> String {
    let g = |n: &str, a: &str| s.child(n).and_then(|c| c.attr(a)).unwrap_or("").to_owned();
    format!(
        "{}x{}{}|{}|{}|{}|{}|{}|{}|{:?}{:?}{tp}",
        g("w:pgSz", "w:w"),
        g("w:pgSz", "w:h"),
        g("w:pgSz", "w:orient"),
        g("w:pgMar", "w:top"),
        g("w:pgMar", "w:bottom"),
        g("w:pgMar", "w:left"),
        g("w:pgMar", "w:right"),
        g("w:pgMar", "w:header"),
        g("w:pgMar", "w:footer"),
        header,
        footer
    )
}

/// Every section of the body in order, each with its page style's name.
pub fn scan(body: &Node) -> Vec<Section> {
    fn collect(n: &Node, out: &mut Vec<Node>) {
        for c in &n.children {
            match c.name.as_str() {
                "w:p" => {
                    if let Some(s) = c.child("w:pPr").and_then(|p| p.child("w:sectPr")) {
                        out.push(s.clone());
                    }
                }
                "w:sdt" => {
                    if let Some(sc) = c.child("w:sdtContent") {
                        collect(sc, out);
                    }
                }
                "w:sectPr" => out.push(c.clone()),
                _ => {}
            }
        }
    }
    let mut nodes = Vec::new();
    collect(body, &mut nodes);
    if nodes.is_empty() {
        nodes.push(Node::default());
    }
    let mut out: Vec<Section> = Vec::new();
    let mut sigs: Vec<(String, String)> = Vec::new();
    for (i, s) in nodes.into_iter().enumerate() {
        let mut header: [Option<String>; 3] = Default::default();
        let mut footer: [Option<String>; 3] = Default::default();
        if let Some(prev) = out.last() {
            header = prev.header.clone();
            footer = prev.footer.clone();
        }
        for (k, kind) in KINDS.iter().enumerate() {
            for (el, dst) in [
                ("w:headerReference", &mut header),
                ("w:footerReference", &mut footer),
            ] {
                if let Some(r) = s
                    .children_named(el)
                    .find(|r| r.attr("w:type") == Some(kind))
                    && let Some(id) = r.attr("r:id")
                {
                    dst[k] = Some(id.to_owned());
                }
            }
        }
        let title_pg = s.flag("w:titlePg").unwrap_or(false);
        let new_page = !matches!(s.child_val("w:type"), Some("continuous")) || i == 0;
        let sig = sect_sig(&s, &header, &footer, title_pg);
        let master = match sigs.iter().find(|(g, _)| *g == sig) {
            Some((_, m)) => m.clone(),
            None => {
                let m = if sigs.is_empty() {
                    "Standard".to_owned()
                } else {
                    format!("MP{}", sigs.len() + 1)
                };
                sigs.push((sig, m.clone()));
                m
            }
        };
        out.push(Section {
            node: s,
            new_page,
            master,
            header,
            footer,
            title_pg,
        });
    }
    out
}

pub struct Masters {
    pub layouts: String,
    pub masters: String,
}

fn layout_xml(name: &str, s: &Section, has_header: bool, has_footer: bool) -> String {
    let int = |n: &str, a: &str, d: i64| s.node.child(n).and_then(|c| c.int(a)).unwrap_or(d);
    let (mut w, mut h) = (int("w:pgSz", "w:w", 12240), int("w:pgSz", "w:h", 15840));
    let landscape = s.node.child("w:pgSz").and_then(|c| c.attr("w:orient")) == Some("landscape");
    if landscape && w < h {
        std::mem::swap(&mut w, &mut h);
    }
    let top = int("w:pgMar", "w:top", 1440).abs();
    let bottom = int("w:pgMar", "w:bottom", 1440).abs();
    let left = int("w:pgMar", "w:left", 1440) + int("w:pgMar", "w:gutter", 0);
    let right = int("w:pgMar", "w:right", 1440);
    let hdr = int("w:pgMar", "w:header", 720);
    let ftr = int("w:pgMar", "w:footer", 720);
    let mut o = Out::new();
    o.start("style:page-layout", &[("style:name", name)]);
    let (mt, mb) = (
        tw_to_len(if has_header { hdr } else { top }),
        tw_to_len(if has_footer { ftr } else { bottom }),
    );
    o.empty(
        "style:page-layout-properties",
        &[
            ("fo:page-width", &tw_to_len(w)),
            ("fo:page-height", &tw_to_len(h)),
            ("style:num-format", "1"),
            (
                "style:print-orientation",
                if landscape { "landscape" } else { "portrait" },
            ),
            ("fo:margin-top", &mt),
            ("fo:margin-bottom", &mb),
            ("fo:margin-left", &tw_to_len(left)),
            ("fo:margin-right", &tw_to_len(right)),
            ("style:writing-mode", "lr-tb"),
        ],
    );
    if has_header {
        o.start("style:header-style", &[]);
        o.empty(
            "style:header-footer-properties",
            &[
                ("fo:min-height", &tw_to_len((top - hdr).max(0))),
                ("fo:margin-bottom", "0cm"),
            ],
        );
        o.end("style:header-style");
    }
    if has_footer {
        o.start("style:footer-style", &[]);
        o.empty(
            "style:header-footer-properties",
            &[
                ("fo:min-height", &tw_to_len((bottom - ftr).max(0))),
                ("fo:margin-top", "0cm"),
            ],
        );
        o.end("style:footer-style");
    }
    o.end("style:page-layout");
    o.s
}

impl Ctx {
    /// The content of a header or footer part, as blocks.
    fn hf_blocks(&mut self, rid: &str, owner: &str) -> Option<String> {
        let rel = self.rels.iter().find(|r| r.id == rid)?.clone();
        let part = pkg::resolve(owner, &rel.target);
        let root = self.pkg.xml(&part).ok()??;
        let saved = (
            std::mem::replace(&mut self.part, part.clone()),
            std::mem::replace(&mut self.rels, pkg::read_rels(&self.pkg, &part)),
        );
        let mut out = String::new();
        let mut st = super::body::St::default();
        self.blocks(&mut st, &root, &mut out);
        self.close_lists(&mut st, &mut out);
        self.part = saved.0;
        self.rels = saved.1;
        if out.is_empty() {
            out.push_str("<text:p/>");
        }
        Some(out)
    }

    pub fn masters(&mut self, main: &str) -> Masters {
        let mut layouts = String::new();
        let mut masters = String::new();
        let mut done: Vec<String> = Vec::new();
        let sections = self.sections.clone();
        for s in &sections {
            if done.contains(&s.master) {
                continue;
            }
            done.push(s.master.clone());
            let has_h = s.header.iter().any(Option::is_some);
            let has_f = s.footer.iter().any(Option::is_some);
            let lname = format!("Mpm{}", done.len());
            layouts.push_str(&layout_xml(&lname, s, has_h, has_f));
            let mut m = Out::new();
            m.start(
                "style:master-page",
                &[
                    ("style:name", &s.master),
                    ("style:page-layout-name", &lname),
                ],
            );
            for (refs, tag) in [(&s.header, "header"), (&s.footer, "footer")] {
                let any = refs.iter().any(Option::is_some);
                if !any {
                    continue;
                }
                let get = |this: &mut Ctx, k: usize| -> Option<String> {
                    refs[k].as_deref().and_then(|r| this.hf_blocks(r, main))
                };
                let normal = get(self, 0);
                // Even pages show the "even" header when the document
                // alternates; first pages the "first" one when the section
                // asks for it. A missing one is a blank, not the default.
                let left = if self.even_odd {
                    Some(get(self, 2).unwrap_or_else(|| "<text:p/>".into()))
                } else {
                    None
                };
                let first = if s.title_pg {
                    Some(get(self, 1).unwrap_or_else(|| "<text:p/>".into()))
                } else {
                    None
                };
                let tag_of = |suffix: &str| format!("style:{tag}{suffix}");
                if let Some(x) = normal {
                    m.raw(&format!("<{0}>{x}</{0}>", tag_of("")));
                } else if left.is_some() || first.is_some() {
                    m.raw(&format!("<{0}><text:p/></{0}>", tag_of("")));
                }
                if let Some(x) = left {
                    m.raw(&format!("<{0}>{x}</{0}>", tag_of("-left")));
                }
                if let Some(x) = first {
                    m.raw(&format!("<{0}>{x}</{0}>", tag_of("-first")));
                }
            }
            m.end("style:master-page");
            masters.push_str(&m.s);
        }
        Masters { layouts, masters }
    }
}

/// `text:notes-configuration` for footnotes and endnotes, from the
/// settings part (`w:footnotePr`, `w:endnotePr`).
pub fn notes_configuration(settings: Option<&Node>) -> String {
    let mut o = String::new();
    let Some(s) = settings else {
        return o;
    };
    for (el, class) in [("w:footnotePr", "footnote"), ("w:endnotePr", "endnote")] {
        let Some(p) = s.child(el) else { continue };
        let fmt = match p.child_val("w:numFmt") {
            Some("lowerRoman") => "i",
            Some("upperRoman") => "I",
            Some("lowerLetter") => "a",
            Some("upperLetter") => "A",
            Some("decimal") | None => "1",
            Some(_) => "1",
        };
        let start = p
            .child("w:numStart")
            .and_then(|c| c.int("w:val"))
            .unwrap_or(1);
        o.push_str(&format!(
            "<text:notes-configuration text:note-class=\"{class}\" style:num-format=\"{fmt}\" text:start-value=\"{}\" text:start-numbering-at=\"{}\"/>",
            start - 1,
            match p.child_val("w:numRestart") {
                Some("eachPage") => "page",
                Some("eachSect") => "chapter",
                _ => "document",
            }
        ));
    }
    let _ = dom::text;
    o
}
