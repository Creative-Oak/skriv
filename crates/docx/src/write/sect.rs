// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The body, its sections (`w:sectPr`) and the header and footer parts.

use super::{ROOT_NS, W, xml_decl};
use crate::Error;
use crate::props::{len_to_tw, tw_to_len};
use skriv_model::{Block, HeaderFooter, ListChild, MasterPage};

impl W<'_> {
    /// The master page a block asks for with `style:master-page-name`.
    fn block_master(&self, b: &Block) -> Option<String> {
        let doc = self.doc;
        let from_style = |family: &str, name: Option<&str>| -> Option<String> {
            let mut cur = name?;
            for _ in 0..8 {
                let (s, _) = doc.styles.find(family, cur)?;
                if let Some(m) = s
                    .attrs
                    .get("style:master-page-name")
                    .filter(|m| !m.is_empty())
                {
                    return Some(m.to_owned());
                }
                cur = s.parent()?;
            }
            None
        };
        match b {
            Block::Paragraph(p) => from_style("paragraph", p.style_name()),
            Block::Table(t) => from_style("table", t.style_name()),
            Block::List(l) => l.children.iter().find_map(|c| match c {
                ListChild::Item(i) => i.blocks.first().and_then(|b| self.block_master(b)),
                _ => None,
            }),
            Block::Section(s) => s.blocks.first().and_then(|b| self.block_master(b)),
            _ => None,
        }
    }

    fn default_master(&self) -> String {
        self.masters
            .iter()
            .find(|m| m.name == "Standard")
            .or_else(|| self.masters.first())
            .map_or_else(|| "Standard".to_owned(), |m| m.name.clone())
    }

    pub(super) fn body_xml(&mut self) -> Result<String, Error> {
        let doc = self.doc;
        // Sections are told apart by master page; a section ends in the
        // last paragraph before the next one starts.
        let mut flat: Vec<&Block> = Vec::new();
        fn flatten<'b>(v: &'b [Block], out: &mut Vec<&'b Block>) {
            for b in v {
                match b {
                    Block::Section(s) if !s.is_toc() => flatten(&s.blocks, out),
                    other => out.push(other),
                }
            }
        }
        flatten(&doc.body, &mut flat);
        let mut cur = flat
            .first()
            .and_then(|b| self.block_master(b))
            .unwrap_or_else(|| self.default_master());
        let mut out = String::new();
        for (i, b) in flat.iter().enumerate() {
            let next = flat.get(i + 1).and_then(|n| self.block_master(n));
            let brk = next.filter(|m| *m != cur);
            match (b, &brk) {
                (Block::Paragraph(p), Some(_)) => {
                    let sect = self.sect_pr(&cur);
                    self.paragraph(p, None, None, false, &sect, &mut out);
                }
                _ => {
                    self.block(b, &mut out)?;
                    if brk.is_some() {
                        let sect = self.sect_pr(&cur);
                        out.push_str(&format!("<w:p><w:pPr>{sect}</w:pPr></w:p>"));
                    }
                }
            }
            if let Some(m) = brk {
                cur = m;
            }
        }
        if out.is_empty() || !out.ends_with("</w:p>") && !out.ends_with("</w:tbl>") {
            out.push_str("<w:p/>");
        }
        out.push_str(&self.sect_pr(&cur));
        Ok(out)
    }

    /// `w:sectPr` for a master page (cached: its header and footer parts
    /// are written once).
    fn sect_pr(&mut self, master: &str) -> String {
        if let Some(x) = self.sect_cache.get(master) {
            return x.clone();
        }
        let m = self
            .masters
            .iter()
            .find(|m| m.name == master)
            .cloned()
            .unwrap_or_default();
        let x = self.sect_xml(&m);
        self.sect_cache.insert(master.to_owned(), x.clone());
        x
    }

    fn sect_xml(&mut self, m: &MasterPage) -> String {
        let mut o = String::from("<w:sectPr>");
        let hdr = self.hf_refs("header", [&m.header, &m.header_first, &m.header_left]);
        let ftr = self.hf_refs("footer", [&m.footer, &m.footer_first, &m.footer_left]);
        o.push_str(&hdr.0);
        o.push_str(&ftr.0);
        let title_pg = hdr.1 || ftr.1;
        if hdr.2 || ftr.2 {
            self.even_odd = true;
        }
        self.title_pg_any |= title_pg;

        let layout = m.layout.clone().unwrap_or_default();
        let a = |k: &str| layout.attrs.get(k).and_then(len_to_tw);
        let w = a("fo:page-width").unwrap_or(11906);
        let h = a("fo:page-height").unwrap_or(16838);
        let landscape = layout.attrs.get("style:print-orientation") == Some("landscape") || w > h;
        let (pw, ph) = if landscape && w < h { (h, w) } else { (w, h) };
        let edge = |side: &str| {
            a(&format!("fo:margin-{side}"))
                .or_else(|| a("fo:margin"))
                .unwrap_or(1134)
        };
        let hf = |attrs: &Option<skriv_model::Attrs>, k: &str| {
            attrs
                .as_ref()
                .and_then(|x| x.get(k))
                .and_then(len_to_tw)
                .unwrap_or(0)
        };
        let has_h = layout.header.is_some() && m.header.is_some();
        let has_f = layout.footer.is_some() && m.footer.is_some();
        let (mut top, mut header) = (edge("top"), 708);
        if has_h {
            header = top;
            top = header
                + hf(&layout.header, "fo:min-height").max(hf(&layout.header, "svg:height"))
                + hf(&layout.header, "fo:margin-bottom");
        }
        let (mut bottom, mut footer) = (edge("bottom"), 708);
        if has_f {
            footer = bottom;
            bottom = footer
                + hf(&layout.footer, "fo:min-height").max(hf(&layout.footer, "svg:height"))
                + hf(&layout.footer, "fo:margin-top");
        }
        o.push_str(&format!(
            "<w:pgSz w:w=\"{pw}\" w:h=\"{ph}\"{}/>",
            if landscape {
                " w:orient=\"landscape\""
            } else {
                ""
            }
        ));
        o.push_str(&format!(
            "<w:pgMar w:top=\"{top}\" w:right=\"{}\" w:bottom=\"{bottom}\" w:left=\"{}\" w:header=\"{header}\" w:footer=\"{footer}\" w:gutter=\"0\"/>",
            edge("right"),
            edge("left")
        ));
        if title_pg {
            o.push_str("<w:titlePg/>");
        }
        o.push_str("</w:sectPr>");
        let _ = tw_to_len;
        o
    }

    /// The header or footer references of one master page: the XML, whether
    /// a first-page one exists, whether an even-page one does.
    fn hf_refs(
        &mut self,
        tag: &'static str,
        v: [&Option<HeaderFooter>; 3],
    ) -> (String, bool, bool) {
        let mut o = String::new();
        let mut first = false;
        let mut even = false;
        for (hf, ty) in v.iter().zip(["default", "first", "even"]) {
            let Some(h) = hf else { continue };
            if !h.display {
                continue;
            }
            first |= ty == "first";
            even |= ty == "even";
            let rid = self.hf_part(tag, &h.blocks);
            let el = if tag == "header" {
                "w:headerReference"
            } else {
                "w:footerReference"
            };
            o.push_str(&format!("<{el} w:type=\"{ty}\" r:id=\"{rid}\"/>"));
        }
        (o, first, even)
    }

    /// Write one header or footer part; its relationship id in the main part.
    fn hf_part(&mut self, tag: &'static str, blocks: &[Block]) -> String {
        let n = self
            .hf_parts
            .iter()
            .filter(|(p, ..)| p.contains(tag))
            .count()
            + 1;
        let name = format!("word/{tag}{n}.xml");
        let saved_rels = std::mem::take(&mut self.rels);
        let saved_rid = std::mem::replace(&mut self.rid, 0);
        let mut body = String::new();
        let _ = self.blocks(blocks, &mut body);
        if !body.contains("<w:p") {
            body.push_str("<w:p/>");
        }
        let root = if tag == "header" { "w:hdr" } else { "w:ftr" };
        let xml = format!("{}<{root} {ROOT_NS}>{body}</{root}>", xml_decl());
        let rels = std::mem::replace(&mut self.rels, saved_rels);
        self.rid = saved_rid;
        self.hf_parts.push((name.clone(), xml, rels));
        let target = format!("{tag}{n}.xml");
        self.add_rel(tag, target, false)
    }

    /// The directory of the part being written, for relative targets.
    pub fn dir(&self) -> &'static str {
        "word"
    }
}

#[allow(dead_code)]
fn _len(s: &str) -> Option<i64> {
    len_to_tw(s)
}
