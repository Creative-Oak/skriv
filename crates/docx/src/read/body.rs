// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The body: paragraphs, runs, fields, lists, notes and pictures
//! (`w:p`, `w:r`, `w:numPr`, `w:footnoteReference`, `w:drawing`).

use super::styles::{Kind, emit_para_props, emit_text_props};
use super::{Comment, Ctx};
use crate::dom::{self, Node, Out};
use crate::names;
use crate::pkg;
use crate::props::{ParaProps, RunProps, emu_to_len, len_to_pt};

#[derive(Default)]
pub struct St {
    pub prev_space: bool,
    /// Open `text:list`s, outermost first: (numId, an item is open).
    pub lists: Vec<(i64, bool)>,
    /// Numberings opened before (a later list with one continues it).
    pub seen: Vec<i64>,
    pub pending_break: bool,
    pub pending_master: Option<String>,
    pub flds: Vec<Fld>,
    /// Paragraph and run properties the table style gives its cells.
    pub tbl: Option<(ParaProps, RunProps)>,
}

pub struct Fld {
    instr: String,
    in_result: bool,
    hide_result: bool,
    emitted: bool,
    style: Option<String>,
    /// Closing markup when the field ends (a hyperlink).
    closer: Option<&'static str>,
}

enum Item {
    Span(Option<String>, String),
    Raw(String),
    Break,
}

fn clear_run(a: &mut RunProps, by: &RunProps) {
    macro_rules! c {
        ($($f:ident),*) => {$(if by.$f.is_some() { a.$f = None; })*};
    }
    c!(
        bold, italic, underline, strike, dstrike, caps, small_caps, vanish, size, color, font,
        background, vert, lang, spacing
    );
}

fn clear_para(a: &mut ParaProps, by: &ParaProps) {
    macro_rules! c {
        ($($f:ident),*) => {$(if by.$f.is_some() { a.$f = None; })*};
    }
    c!(
        jc,
        ind_left,
        ind_right,
        ind_first,
        before,
        after,
        line,
        keep_next,
        keep_lines,
        page_break_before,
        widow,
        background,
        outline,
        num,
        contextual
    );
    for i in 0..4 {
        if by.borders[i].is_some() {
            a.borders[i] = None;
        }
    }
    if !by.tabs.is_empty() {
        a.tabs.clear();
    }
}

/// Split a paragraph's items at its page breaks. Returns the segments to
/// write, whether each starts a page, and whether the next block does.
fn split_segments(items: Vec<Item>, taken: bool) -> (Vec<Vec<Item>>, Vec<bool>, bool) {
    let blank = |seg: &[Item]| {
        !seg.iter().any(|i| match i {
            Item::Span(_, x) => !x.trim().is_empty(),
            _ => false,
        })
    };
    let mut segs: Vec<Vec<Item>> = vec![Vec::new()];
    for it in items {
        if matches!(it, Item::Break) {
            segs.push(Vec::new());
        } else {
            segs.last_mut().unwrap().push(it);
        }
    }
    let mut before = vec![taken];
    before.extend(std::iter::repeat_n(true, segs.len() - 1));
    let mut pending = false;
    if segs.len() > 1 {
        if segs.iter().all(|s| blank(s)) {
            segs.clear();
            before.clear();
            pending = true;
        } else {
            if blank(&segs[0]) {
                let mut f = segs.remove(0);
                before.remove(0);
                before[0] = true;
                f.append(&mut segs[0]);
                segs[0] = f;
            }
            if segs.len() > 1 && blank(&segs[segs.len() - 1]) {
                let l = segs.pop().unwrap();
                before.pop();
                pending = true;
                segs.last_mut().unwrap().extend(l);
            }
        }
    } else if blank(&segs[0]) && false {
        // unreachable: an ordinary empty paragraph stays
    }
    (segs, before, pending)
}

/// `office:change-info` from a `w:ins` / `w:del`'s author and date.
fn change_info(c: &Node) -> String {
    let mut o = Out::new();
    o.start("office:change-info", &[]);
    if let Some(a) = c.attr("w:author") {
        o.start("dc:creator", &[]);
        o.text(a);
        o.end("dc:creator");
    }
    if let Some(d) = c.attr("w:date") {
        o.start("dc:date", &[]);
        o.text(d.trim_end_matches('Z'));
        o.end("dc:date");
    }
    o.end("office:change-info");
    o.s
}

/// Whether a `w:sdt` is a table of contents: the "Table of Contents" building
/// block of the document-part gallery.
fn is_toc(sdt: &Node) -> bool {
    sdt.child("w:sdtPr")
        .and_then(|p| p.child("w:docPartObj"))
        .and_then(|o| o.child_val("w:docPartGallery"))
        .is_some_and(|g| g.eq_ignore_ascii_case("Table of Contents"))
}

/// The deepest heading level the `TOC` field of `sdt` lists (`\o "1-3"`).
fn toc_levels(sdt: &Node) -> u8 {
    fn walk(n: &Node, out: &mut Option<String>) {
        if out.is_some() {
            return;
        }
        if n.name == "w:instrText" && n.all_text().trim_start().starts_with("TOC") {
            *out = Some(n.all_text());
        } else if n.name == "w:fldSimple"
            && n.attr("w:instr")
                .is_some_and(|i| i.trim_start().starts_with("TOC"))
        {
            *out = n.attr("w:instr").map(str::to_owned);
        }
        for c in &n.children {
            walk(c, out);
        }
    }
    let mut instr = None;
    walk(sdt, &mut instr);
    instr
        .and_then(|i| {
            let at = i.find("\\o")?;
            let q = i[at..].split('"').nth(1)?.to_owned();
            q.rsplit('-').next()?.trim().parse::<u8>().ok()
        })
        .map_or(3, |l| l.clamp(1, 9))
}

/// The ODF element a Word `SEQ`, `REF`, `PAGEREF` or `NOTEREF` field is:
/// the opening tag and the closing one; what Word cached goes between them.
/// A `SEQ` is a `text:sequence` numbered by `ooow:<name>+1`; the others point
/// at a bookmark (`text:bookmark-ref`), as the page, as the text it holds,
/// as the paragraph number (`\r`, `\n`, `\w`) or as above or below (`\p`).
fn word_field(instr: &str) -> Option<(String, &'static str)> {
    let mut words = instr.split_whitespace();
    let kind = words.next()?.to_ascii_uppercase();
    let target = words.next()?.trim_matches('"');
    if target.is_empty() {
        return None;
    }
    let switches: Vec<&str> = words.collect();
    let has = |s: &str| switches.iter().any(|w| w.eq_ignore_ascii_case(s));
    let name = dom::attr(target);
    match kind.as_str() {
        "SEQ" => {
            let fmt = switches
                .iter()
                .position(|w| *w == "\\*")
                .and_then(|i| switches.get(i + 1))
                .map_or("1", |f| match *f {
                    "ROMAN" => "I",
                    "roman" => "i",
                    "ALPHABETIC" => "A",
                    "alphabetic" => "a",
                    _ => "1",
                });
            Some((
                format!(
                    "<text:sequence text:name=\"{name}\" text:formula=\"ooow:{name}+1\" style:num-format=\"{fmt}\">"
                ),
                "</text:sequence>",
            ))
        }
        "REF" | "PAGEREF" | "NOTEREF" => {
            let format = if kind == "PAGEREF" {
                "page"
            } else if has("\\p") {
                "direction"
            } else if has("\\r") || has("\\n") || has("\\w") {
                "number"
            } else {
                "text"
            };
            Some((
                format!(
                    "<text:bookmark-ref text:reference-format=\"{format}\" text:ref-name=\"{name}\">"
                ),
                "</text:bookmark-ref>",
            ))
        }
        _ => None,
    }
}

fn instr_kind(instr: &str) -> &str {
    instr.split_whitespace().next().unwrap_or("")
}

/// How deep notes may nest inside notes.
const MAX_NOTE_NESTING: usize = 4;

impl Ctx {
    // ------------------------------------------------------------ blocks

    /// A table of contents building block as `text:table-of-content`: the
    /// leading paragraphs in the heading style are the index title, the rest
    /// the body (the paragraph that only ends the field is dropped), with a
    /// source definition for the levels the field lists.
    fn toc(&mut self, st: &mut St, sdt: &Node, content: &Node, out: &mut String) {
        let mut title = String::new();
        let mut body = String::new();
        let mut title_text = String::new();
        let mut in_title = true;
        let paras: Vec<&Node> = content
            .children
            .iter()
            .filter(|c| c.name == "w:p")
            .collect();
        for (k, c) in paras.iter().enumerate() {
            // The paragraph that ends the field has no text of its own.
            if k + 1 == paras.len() && k > 0 && c.all_text().trim().is_empty() {
                continue;
            }
            let is_head = c
                .child("w:pPr")
                .and_then(|p| p.child_val("w:pStyle"))
                .is_some_and(|id| id.eq_ignore_ascii_case("TOCHeading"));
            if in_title && is_head {
                if title_text.is_empty() {
                    title_text = c.all_text().trim().to_owned();
                }
                self.para(st, c, &mut title);
            } else {
                in_title = false;
                self.para(st, c, &mut body);
            }
        }
        let n = self.next("TOC");
        let title_text = if title_text.is_empty() {
            "Indholdsfortegnelse"
        } else {
            &title_text
        };
        out.push_str(&format!(
            "<text:table-of-content text:protected=\"true\" text:name=\"Table of Contents{n}\">"
        ));
        out.push_str(&skriv_model::toc_source(toc_levels(sdt), title_text));
        out.push_str("<text:index-body>");
        if !title.is_empty() {
            out.push_str(&format!(
                "<text:index-title text:name=\"Table of Contents{n}_Head\">{title}</text:index-title>"
            ));
        }
        out.push_str(&body);
        out.push_str("</text:index-body></text:table-of-content>");
    }

    pub fn blocks(&mut self, st: &mut St, parent: &Node, out: &mut String) {
        for c in &parent.children {
            match c.name.as_str() {
                "w:p" => self.para(st, c, out),
                "w:tbl" => {
                    self.close_lists(st, out);
                    self.table(st, c, out);
                }
                "w:sdt" => {
                    if let Some(sc) = c.child("w:sdtContent") {
                        if is_toc(c) {
                            self.toc(st, c, sc, out);
                        } else {
                            self.blocks(st, sc, out);
                        }
                    }
                }
                "w:customXml" | "w:ins" | "w:moveTo" | "w:smartTag" => self.blocks(st, c, out),
                "mc:AlternateContent" => {
                    // The choice if it holds block content, else the fallback.
                    let pick = c
                        .child("mc:Choice")
                        .filter(|ch| ch.find("w:p").is_some() || ch.find("w:tbl").is_some())
                        .or_else(|| c.child("mc:Fallback"));
                    if let Some(p) = pick {
                        self.blocks(st, p, out);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn close_lists(&mut self, st: &mut St, out: &mut String) {
        while let Some((_, item)) = st.lists.pop() {
            if item {
                out.push_str("</text:list-item>");
            }
            out.push_str("</text:list>");
        }
    }

    /// Open or close lists so a paragraph at `target` (numId, level) can go
    /// in a new item.
    fn set_list(&mut self, st: &mut St, target: Option<(i64, usize)>, out: &mut String) {
        let Some((id, lvl)) = target else {
            self.close_lists(st, out);
            return;
        };
        if st.lists.first().is_some_and(|(n, _)| *n != id) {
            self.close_lists(st, out);
        }
        while st.lists.len() > lvl + 1 {
            let (_, item) = st.lists.pop().unwrap();
            if item {
                out.push_str("</text:list-item>");
            }
            out.push_str("</text:list>");
        }
        if st.lists.len() == lvl + 1 {
            let top = st.lists.last_mut().unwrap();
            if top.1 {
                out.push_str("</text:list-item>");
                top.1 = false;
            }
        } else {
            while st.lists.len() < lvl + 1 {
                if let Some(parent) = st.lists.last_mut()
                    && !parent.1
                {
                    out.push_str("<text:list-item>");
                    parent.1 = true;
                }
                let first = st.lists.is_empty();
                if first {
                    let cont = st.seen.contains(&id);
                    out.push_str(&format!("<text:list text:style-name=\"LN{id}\""));
                    if cont {
                        out.push_str(" text:continue-numbering=\"true\"");
                    }
                    out.push('>');
                    if !cont {
                        st.seen.push(id);
                    }
                    self.lists_used.insert(id);
                } else {
                    out.push_str("<text:list>");
                }
                st.lists.push((id, false));
            }
        }
        out.push_str("<text:list-item>");
        st.lists.last_mut().unwrap().1 = true;
    }

    // -------------------------------------------------------- paragraphs

    fn para(&mut self, st: &mut St, p: &Node, out: &mut String) {
        let ppr = p.child("w:pPr");
        let mut direct = ppr.map(ParaProps::from_xml).unwrap_or_default();
        let sid = ppr
            .and_then(|x| x.child_val("w:pStyle"))
            .filter(|id| {
                self.sheet
                    .get(id)
                    .is_some_and(|s| s.kind == Kind::Paragraph)
            })
            .map(str::to_owned)
            .or_else(|| self.sheet.default_of(Kind::Paragraph).map(|d| d.id.clone()));
        let odf_style = sid
            .as_deref()
            .and_then(|id| self.sheet.get(id))
            .map(|d| names::odf_name(&d.id, &d.name));
        let style_pp = sid
            .as_deref()
            .map(|id| self.sheet.para_props(id))
            .unwrap_or_default();

        // Numbering: direct, else through the style, else a level linked
        // to the style.
        let linked = sid
            .as_deref()
            .and_then(|id| self.numbering.linked_style(id));
        let mut num = direct.num;
        let direct_num = num.is_some();
        if num.is_none() {
            num = style_pp.num;
        }
        let list = match num {
            Some((id, lvl)) if id > 0 => {
                let lvl = lvl
                    .or_else(|| linked.filter(|(n, _)| *n == id).map(|(_, l)| l))
                    .unwrap_or(0);
                // A level with no number (LibreOffice numbers headings this
                // way) is no list item.
                let visible = self
                    .numbering
                    .level(id, lvl)
                    .is_none_or(|l| l.fmt != "none");
                visible.then_some((id, lvl))
            }
            Some(_) => None,
            None => linked.filter(|(n, _)| *n > 0),
        };
        let outline = direct
            .outline
            .or_else(|| sid.as_deref().and_then(|id| self.sheet.outline(id)))
            .filter(|l| *l < 9);

        // Table style defaults that the paragraph's own style does not set.
        let mut tbl_ppr = ParaProps::default();
        let mut run_base = RunProps::default();
        if let Some((tp, tr)) = &st.tbl {
            tbl_ppr = tp.clone();
            clear_para(&mut tbl_ppr, &style_pp);
            run_base = tr.clone();
            if let Some(id) = sid.as_deref() {
                clear_run(&mut run_base, &self.sheet.run_props(id));
            }
        }
        direct.num = None;
        direct.outline = None;
        let mut props = tbl_ppr;
        props.merge(&direct);

        // List items: the list level brings its own indent; the paragraph's
        // margin is what is left over.
        if let Some((id, lvl)) = list {
            let lv = self.numbering.level(id, lvl);
            let (ll, lf) = lv.as_ref().map_or((0, 0), |l| {
                (l.ppr.ind_left.unwrap_or(0), l.ppr.ind_first.unwrap_or(0))
            });
            let eff_left = direct.ind_left.or(if direct_num {
                Some(ll)
            } else {
                style_pp.ind_left.or(Some(ll))
            });
            let eff_first = direct.ind_first.or(if direct_num {
                Some(lf)
            } else {
                style_pp.ind_first.or(Some(lf))
            });
            props.ind_left = Some(eff_left.unwrap_or(ll) - ll);
            props.ind_first = Some(eff_first.unwrap_or(lf) - lf);
        }

        if let Some(pp) = ppr {
            if pp.child("w:pPrChange").is_some() {
                self.note("tracked changes: formatting changes are not tracked; the formatting is shown as it stands");
            }
            if pp
                .child("w:rPr")
                .is_some_and(|r| r.child("w:ins").is_some() || r.child("w:del").is_some())
            {
                self.note("tracked changes: inserted or deleted paragraph marks are not tracked");
            }
        }
        st.prev_space = true;
        let mut items: Vec<Item> = Vec::new();
        let rbase = run_base;
        self.items(st, p, &mut items, &rbase);

        // Page breaks inside the paragraph: a break at the very start
        // belongs to the paragraph, one at the very end to whatever comes
        // next, one in the middle splits it. A paragraph that held nothing
        // but a break is dropped.
        let section_end = ppr.and_then(|x| x.child("w:sectPr")).is_some();
        let taken = st.pending_break;
        st.pending_break = false;
        let (segs, breaks_before, pending_after) = split_segments(items, taken);
        st.pending_break = pending_after;
        let master = if segs.is_empty() {
            None
        } else {
            st.pending_master.take()
        };
        if !segs.is_empty() {
            self.set_list(st, list.map(|(id, l)| (id, l as usize)), out);
        }
        let _ = section_end;
        for (k, seg) in segs.into_iter().enumerate() {
            let mut pp = props.clone();
            if breaks_before.get(k).copied().unwrap_or(false) {
                pp.page_break_before = Some(true);
            }
            let mut body = Out::new();
            emit_para_props(&pp, &mut body);
            let mut attrs: Vec<(&str, &str)> = Vec::new();
            if let Some(par) = &odf_style {
                attrs.push(("style:parent-style-name", par));
            }
            let m = if k == 0 { master.clone() } else { None };
            if let Some(m) = &m {
                attrs.push(("style:master-page-name", m));
            }
            let style = if body.s.is_empty() && m.is_none() {
                odf_style.clone()
            } else {
                Some(self.auto_style("paragraph", "P", &attrs, &body.s))
            };
            let mut o = String::new();
            let tag = match outline {
                Some(l) => format!("text:h text:outline-level=\"{}\"", l + 1),
                None => "text:p".to_owned(),
            };
            let close = if outline.is_some() {
                "text:h"
            } else {
                "text:p"
            };
            o.push('<');
            o.push_str(&tag);
            if let Some(s) = &style {
                o.push_str(&format!(" text:style-name=\"{}\"", dom::attr(s)));
            }
            o.push('>');
            o.push_str(&coalesce(seg));
            o.push_str(&format!("</{close}>"));
            out.push_str(&o);
        }
        if let Some(sp) = ppr.and_then(|x| x.child("w:sectPr")) {
            let _ = sp;
            self.next_section += 1;
            if let Some(s) = self.sections.get(self.next_section)
                && s.new_page
            {
                st.pending_master = Some(s.master.clone());
            }
        }
    }

    // ------------------------------------------------------ paragraph content

    fn change_id(&mut self) -> String {
        format!("ct{}", self.next("ct"))
    }

    fn run_style(&mut self, rpr: Option<&Node>, base: &RunProps) -> Option<String> {
        let rstyle = rpr
            .and_then(|r| r.child_val("w:rStyle"))
            .and_then(|id| self.sheet.get(id))
            .filter(|s| s.kind == Kind::Character)
            .map(|s| names::odf_name(&s.id, &s.name));
        let mut rp = base.clone();
        if let Some(r) = rpr {
            rp.merge(&RunProps::from_xml(r));
        }
        if let Some(f) = &rp.font {
            self.font(f);
        }
        if rp.is_empty() && rstyle.is_none() {
            return None;
        }
        let mut body = Out::new();
        emit_text_props(&rp, &mut body);
        let mut attrs: Vec<(&str, &str)> = Vec::new();
        if let Some(p) = &rstyle {
            attrs.push(("style:parent-style-name", p));
        }
        Some(self.auto_style("text", "T", &attrs, &body.s))
    }

    fn items(&mut self, st: &mut St, parent: &Node, items: &mut Vec<Item>, base: &RunProps) {
        for c in &parent.children {
            match c.name.as_str() {
                "w:r" => self.run(st, c, items, base),
                "w:hyperlink" => {
                    let href = if let Some(id) = c.attr("r:id") {
                        self.rel(id).map(|r| r.target.clone())
                    } else {
                        c.attr("w:anchor").map(|a| format!("#{a}"))
                    };
                    match href {
                        Some(h) => {
                            items.push(Item::Raw(format!(
                                "<text:a xlink:type=\"simple\" xlink:href=\"{}\">",
                                dom::attr(&h)
                            )));
                            self.items(st, c, items, base);
                            items.push(Item::Raw("</text:a>".into()));
                        }
                        None => self.items(st, c, items, base),
                    }
                }
                "w:fldSimple" => {
                    let instr = c.attr("w:instr").unwrap_or("").to_owned();
                    match instr_kind(&instr) {
                        "PAGE" | "NUMPAGES" | "DATE" | "TIME" => {
                            let style = c
                                .child("w:r")
                                .and_then(|r| self.run_style(r.child("w:rPr"), base));
                            let shown = c.all_text();
                            items.push(Item::Span(style, self.field_xml(&instr, Some(&shown))));
                        }
                        "HYPERLINK" => {
                            let href = hyperlink_target(&instr);
                            items.push(Item::Raw(format!(
                                "<text:a xlink:type=\"simple\" xlink:href=\"{}\">",
                                dom::attr(&href)
                            )));
                            self.items(st, c, items, base);
                            items.push(Item::Raw("</text:a>".into()));
                        }
                        "SEQ" | "REF" | "PAGEREF" | "NOTEREF" => match word_field(&instr) {
                            Some((open, close)) => {
                                items.push(Item::Raw(open));
                                self.items(st, c, items, base);
                                items.push(Item::Raw(close.into()));
                            }
                            None => self.items(st, c, items, base),
                        },
                        _ => self.items(st, c, items, base),
                    }
                }
                "w:ins" | "w:moveTo" if self.scope == 0 => {
                    let mut inner = Vec::new();
                    self.items(st, c, &mut inner, base);
                    if inner.is_empty() {
                        continue;
                    }
                    let id = self.change_id();
                    let info = change_info(c);
                    self.changes.push(format!(
                        "<text:changed-region text:id=\"{id}\" xml:id=\"{id}\"><text:insertion>{info}</text:insertion></text:changed-region>"
                    ));
                    items.push(Item::Raw(format!(
                        "<text:change-start text:change-id=\"{id}\"/>"
                    )));
                    items.extend(inner);
                    items.push(Item::Raw(format!(
                        "<text:change-end text:change-id=\"{id}\"/>"
                    )));
                }
                "w:del" | "w:moveFrom" if self.scope == 0 => {
                    // The deleted text lives inside the change record, as
                    // ODF has it; the flow keeps a point mark where it was.
                    let saved = st.prev_space;
                    st.prev_space = true;
                    let mut inner = Vec::new();
                    self.items(st, c, &mut inner, base);
                    st.prev_space = saved;
                    if inner.is_empty() {
                        continue;
                    }
                    let id = self.change_id();
                    let info = change_info(c);
                    let body = coalesce(inner);
                    self.changes.push(format!(
                        "<text:changed-region text:id=\"{id}\" xml:id=\"{id}\"><text:deletion>{info}<text:p>{body}</text:p></text:deletion></text:changed-region>"
                    ));
                    items.push(Item::Raw(format!("<text:change text:change-id=\"{id}\"/>")));
                }
                // Right-to-left overrides and Asian phonetic guides: the text
                // is kept (a guide's own text is not).
                "w:bdo" | "w:dir" | "w:rubyBase" => self.items(st, c, items, base),
                "w:ruby" => {
                    if c.child("w:rt").is_some() {
                        self.note("text: phonetic guide text (ruby) is left out");
                    }
                    self.items(st, c, items, base)
                }
                "m:oMath" | "m:oMathPara" => {
                    self.note("equations: Word equations are left out");
                }
                "w:ins" | "w:moveTo" | "w:smartTag" | "w:customXml" | "w:sdtContent" => {
                    if c.name == "w:ins" {
                        self.note("tracked changes: insertions in headers and footers are shown as ordinary text");
                    }
                    self.items(st, c, items, base)
                }
                "w:sdt" => {
                    if let Some(sc) = c.child("w:sdtContent") {
                        self.items(st, sc, items, base);
                    }
                }
                "w:del" | "w:moveFrom" => {
                    self.note("tracked changes: deletions in headers and footers are dropped");
                }
                "w:bookmarkStart" => {
                    if let (Some(id), Some(name)) = (c.attr("w:id"), c.attr("w:name"))
                        && name != "_GoBack"
                    {
                        self.bookmarks.insert(id.to_owned(), name.to_owned());
                        items.push(Item::Raw(format!(
                            "<text:bookmark-start text:name=\"{}\"/>",
                            dom::attr(name)
                        )));
                    }
                }
                "w:bookmarkEnd" => {
                    if let Some(id) = c.attr("w:id")
                        && let Some(name) = self.bookmarks.get(id)
                    {
                        items.push(Item::Raw(format!(
                            "<text:bookmark-end text:name=\"{}\"/>",
                            dom::attr(name)
                        )));
                    }
                }
                "w:commentRangeStart" => {
                    if let Some(id) = c.int("w:id") {
                        self.comment_start(st, id, items);
                    }
                }
                "w:commentRangeEnd" => {
                    if let Some(id) = c.int("w:id")
                        && self.comments_done.contains(&id)
                        && self.comment_ended.insert(id)
                    {
                        items.push(Item::Raw(format!(
                            "<office:annotation-end office:name=\"cmt{id}\"/>"
                        )));
                    }
                }
                "mc:AlternateContent" => {
                    let pick = c
                        .child("mc:Choice")
                        .filter(|ch| {
                            ch.find("w:drawing").is_some()
                                || ch.find("wp:inline").is_some()
                                || ch.find("wp:anchor").is_some()
                                || ch.find("w:r").is_some()
                        })
                        .or_else(|| c.child("mc:Fallback"));
                    if let Some(p) = pick {
                        self.items(st, p, items, base);
                    }
                }
                _ => {}
            }
        }
    }

    fn comment_start(&mut self, st: &mut St, id: i64, items: &mut Vec<Item>) {
        if self.comments_done.contains(&id) {
            return;
        }
        let Some(Comment { node }) = self.comments.get(&id).cloned() else {
            return;
        };
        self.comments_done.insert(id);
        let mut o = Out::new();
        o.start("office:annotation", &[("office:name", &format!("cmt{id}"))]);
        if let Some(a) = node.attr("w:author") {
            o.start("dc:creator", &[]);
            o.text(a);
            o.end("dc:creator");
        }
        if let Some(d) = node.attr("w:date") {
            o.start("dc:date", &[]);
            o.text(d.trim_end_matches('Z'));
            o.end("dc:date");
        }
        if let Some(i) = node.attr("w:initials") {
            o.start("meta:creator-initials", &[]);
            o.text(i);
            o.end("meta:creator-initials");
        }
        let mut inner = St::default();
        let mut body = String::new();
        let saved = st.prev_space;
        self.blocks(&mut inner, &node, &mut body);
        self.close_lists(&mut inner, &mut body);
        st.prev_space = saved;
        o.raw(&body);
        o.end("office:annotation");
        items.push(Item::Raw(o.s));
    }

    fn text(&mut self, st: &mut St, s: &str, buf: &mut String) {
        let mut extra = 0usize;
        let flush = |extra: &mut usize, buf: &mut String| {
            match *extra {
                0 => {}
                1 => buf.push_str("<text:s/>"),
                n => buf.push_str(&format!("<text:s text:c=\"{n}\"/>")),
            }
            *extra = 0;
        };
        for ch in s.chars() {
            match ch {
                ' ' | '\n' | '\r' => {
                    if st.prev_space {
                        extra += 1;
                    } else {
                        buf.push(' ');
                        st.prev_space = true;
                    }
                }
                '\t' => {
                    flush(&mut extra, buf);
                    buf.push_str("<text:tab/>");
                    st.prev_space = true;
                }
                c => {
                    flush(&mut extra, buf);
                    dom::esc_text(&c.to_string(), buf);
                    st.prev_space = false;
                }
            }
        }
        flush(&mut extra, buf);
    }

    fn hidden(st: &St) -> bool {
        st.flds.iter().any(|f| !f.in_result || f.hide_result)
    }

    fn run(&mut self, st: &mut St, r: &Node, items: &mut Vec<Item>, base: &RunProps) {
        if r.child("w:rPr")
            .is_some_and(|x| x.child("w:rPrChange").is_some())
        {
            self.note("tracked changes: formatting changes are not tracked; the formatting is shown as it stands");
        }
        let style = self.run_style(r.child("w:rPr"), base);
        let mut buf = String::new();
        macro_rules! flush {
            () => {
                if !buf.is_empty() {
                    items.push(Item::Span(style.clone(), std::mem::take(&mut buf)));
                }
            };
        }
        for c in &r.children {
            match c.name.as_str() {
                "w:t" | "w:delText" => {
                    if !Self::hidden(st) {
                        let t = c.all_text();
                        self.text(st, &t, &mut buf);
                    }
                }
                "w:instrText" => {
                    if let Some(f) = st.flds.last_mut()
                        && !f.in_result
                    {
                        f.instr.push_str(&c.all_text());
                    }
                }
                "w:tab" | "w:ptab" => {
                    if !Self::hidden(st) {
                        buf.push_str("<text:tab/>");
                        st.prev_space = true;
                    }
                }
                "w:br" | "w:cr" => {
                    if Self::hidden(st) {
                        continue;
                    }
                    // A column break ends the page here: columns are not modelled.
                    if c.name == "w:br" && matches!(c.attr("w:type"), Some("page" | "column")) {
                        flush!();
                        items.push(Item::Break);
                    } else {
                        buf.push_str("<text:line-break/>");
                        st.prev_space = true;
                    }
                }
                "w:noBreakHyphen" => {
                    if !Self::hidden(st) {
                        buf.push('\u{2011}');
                        st.prev_space = false;
                    }
                }
                "w:softHyphen" => {
                    if !Self::hidden(st) {
                        buf.push('\u{00AD}');
                    }
                }
                "w:sym" => {
                    if !Self::hidden(st)
                        && let Some(ch) = c
                            .attr("w:char")
                            .and_then(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok())
                            .and_then(char::from_u32)
                    {
                        dom::esc_text(&ch.to_string(), &mut buf);
                        st.prev_space = false;
                    }
                }
                "w:drawing" => {
                    if !Self::hidden(st)
                        && let Some(x) = self.drawing(c)
                    {
                        buf.push_str(&x);
                        st.prev_space = false;
                    }
                }
                "w:pict" => {
                    if !Self::hidden(st)
                        && let Some(x) = self.pict(c)
                    {
                        buf.push_str(&x);
                        st.prev_space = false;
                    }
                }
                "mc:AlternateContent" => {
                    let pick = c
                        .child("mc:Choice")
                        .filter(|ch| ch.find("a:blip").is_some() || ch.find("wps:wsp").is_some())
                        .or_else(|| c.child("mc:Fallback"));
                    if let Some(p) = pick {
                        for d in p.children.iter() {
                            let x = match d.name.as_str() {
                                "w:drawing" => self.drawing(d),
                                "w:pict" => self.pict(d),
                                _ => None,
                            };
                            if let Some(x) = x {
                                buf.push_str(&x);
                            }
                        }
                    }
                }
                "w:footnoteReference" | "w:endnoteReference" => {
                    if !Self::hidden(st)
                        && let Some(x) = self.note_ref(c)
                    {
                        buf.push_str(&x);
                        st.prev_space = false;
                    }
                }
                "w:commentReference" => {
                    if let Some(id) = c.int("w:id") {
                        flush!();
                        self.comment_start(st, id, items);
                        if self.comments_done.contains(&id) && self.comment_ended.insert(id) {
                            items.push(Item::Raw(format!(
                                "<office:annotation-end office:name=\"cmt{id}\"/>"
                            )));
                        }
                    }
                }
                "w:fldChar" => match c.attr("w:fldCharType") {
                    Some("begin") => st.flds.push(Fld {
                        instr: String::new(),
                        in_result: false,
                        hide_result: false,
                        emitted: false,
                        style: style.clone(),
                        closer: None,
                    }),
                    Some("separate") => {
                        let mut open: Option<String> = None;
                        let mut raw_open: Option<String> = None;
                        if let Some(f) = st.flds.last_mut() {
                            f.in_result = true;
                            match instr_kind(&f.instr) {
                                "PAGE" | "NUMPAGES" | "DATE" | "TIME" => {
                                    let x = self.field_xml(&f.instr, None);
                                    f.hide_result = true;
                                    f.emitted = true;
                                    let fs = f.style.clone();
                                    flush!();
                                    items.push(Item::Span(fs, x));
                                }
                                "HYPERLINK" => {
                                    open = Some(hyperlink_target(&f.instr));
                                    f.closer = Some("</text:a>");
                                }
                                "SEQ" | "REF" | "PAGEREF" | "NOTEREF" => {
                                    if let Some((o, cl)) = word_field(&f.instr) {
                                        raw_open = Some(o);
                                        f.closer = Some(cl);
                                    }
                                }
                                _ => {}
                            }
                        }
                        if let Some(o) = raw_open {
                            flush!();
                            items.push(Item::Raw(o));
                        }
                        if let Some(h) = open {
                            flush!();
                            items.push(Item::Raw(format!(
                                "<text:a xlink:type=\"simple\" xlink:href=\"{}\">",
                                dom::attr(&h)
                            )));
                        }
                    }
                    Some("end") => {
                        if let Some(f) = st.flds.pop() {
                            if !f.emitted
                                && matches!(
                                    instr_kind(&f.instr),
                                    "PAGE" | "NUMPAGES" | "DATE" | "TIME"
                                )
                            {
                                flush!();
                                items.push(Item::Span(
                                    f.style.clone(),
                                    self.field_xml(&f.instr, None),
                                ));
                            }
                            if let Some(cl) = f.closer {
                                flush!();
                                items.push(Item::Raw(cl.into()));
                            }
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        flush!();
    }

    // ------------------------------------------------------------- notes

    fn note_ref(&mut self, c: &Node) -> Option<String> {
        let endnote = c.name == "w:endnoteReference";
        let id = c.int("w:id")?;
        let node = if endnote {
            self.endnotes.get(&id)
        } else {
            self.footnotes.get(&id)
        }?
        .clone();
        // A note that (directly or through others) refers to itself would
        // expand for ever; Word does not nest notes, so a shallow bound
        // loses nothing real.
        if self.notes_open.contains(&(endnote, id)) || self.notes_open.len() >= MAX_NOTE_NESTING {
            self.note("notes: a note that refers to itself was left out");
            return None;
        }
        let k = usize::from(endnote);
        self.note_n[k] += 1;
        let n = self.note_n[k];
        let mut inner = St::default();
        let mut body = String::new();
        self.notes_open.push((endnote, id));
        self.blocks(&mut inner, &node, &mut body);
        self.close_lists(&mut inner, &mut body);
        self.notes_open.pop();
        if body.is_empty() {
            body.push_str("<text:p/>");
        }
        let (class, prefix) = if endnote {
            ("endnote", "edn")
        } else {
            ("footnote", "ftn")
        };
        Some(format!(
            "<text:note text:id=\"{prefix}{id}\" text:note-class=\"{class}\"><text:note-citation>{n}</text:note-citation><text:note-body>{body}</text:note-body></text:note>"
        ))
    }

    // ---------------------------------------------------------- pictures

    fn media_for(&mut self, rid: &str) -> Option<String> {
        let rel = self.rel(rid)?.clone();
        if rel.external {
            return None;
        }
        let part = pkg::resolve(&self.part, &rel.target);
        self.picture(&part)
    }

    fn drawing(&mut self, d: &Node) -> Option<String> {
        let holder = d
            .children
            .iter()
            .find(|c| c.name == "wp:inline" || c.name == "wp:anchor")?;
        let anchored = holder.name == "wp:anchor";
        let ext = holder.child("wp:extent")?;
        let (cx, cy) = (ext.int("cx")?, ext.int("cy")?);
        // A shape or a text box (`wps:wsp`) instead of a picture.
        let wsp = holder.find("wps:wsp");
        let href = match (holder.find("a:blip"), wsp) {
            (Some(blip), _) => {
                let rid = blip.attr("r:embed").or_else(|| blip.attr("r:link"))?;
                let Some(href) = self.media_for(rid) else {
                    self.note("pictures: linked or missing pictures are dropped");
                    return None;
                };
                Some(href)
            }
            (None, Some(_)) => None,
            _ => {
                self.note(
                    "drawings: charts, diagrams and other drawings without a picture are left out",
                );
                return None;
            }
        };
        let doc_pr = holder.child("wp:docPr");
        let id = doc_pr.and_then(|p| p.int("id")).unwrap_or(0);
        let name = doc_pr
            .and_then(|p| p.attr("name"))
            .map_or_else(|| format!("Image{id}"), str::to_owned);
        // A turned picture: `wp:extent` and the shape's `a:ext` are its own (unturned)
        // size; the room the turn takes is `wp:effectExtent`.
        let xfrm = holder.find("a:xfrm");
        let (cx, cy) = xfrm
            .and_then(|x| x.child("a:ext"))
            .and_then(|e| Some((e.int("cx")?, e.int("cy")?)))
            .filter(|(x, y)| *x > 0 && *y > 0)
            .unwrap_or((cx, cy));
        let (w, h) = (emu_to_len(cx), emu_to_len(cy));
        let mut at: Vec<(String, String)> = Vec::new();
        let mut gprops: Vec<(String, String)> = Vec::new();
        if anchored {
            let rel_h = holder
                .child("wp:positionH")
                .and_then(|p| p.attr("relativeFrom"))
                .unwrap_or("column");
            let rel_v = holder
                .child("wp:positionV")
                .and_then(|p| p.attr("relativeFrom"))
                .unwrap_or("paragraph");
            let pos = |n: &Node| -> (Option<String>, Option<i64>) {
                let a = n.child("wp:align").map(|a| a.all_text().trim().to_owned());
                let o = n
                    .child("wp:posOffset")
                    .and_then(|o| o.all_text().trim().parse::<i64>().ok());
                (a, o)
            };
            let (ha, ho) = holder.child("wp:positionH").map_or((None, None), pos);
            let (va, vo) = holder.child("wp:positionV").map_or((None, None), pos);
            let hrel = match rel_h {
                "page" => "page",
                "margin" => "page-content",
                "character" => "char",
                "leftMargin" | "insideMargin" => "page-start-margin",
                "rightMargin" | "outsideMargin" => "page-end-margin",
                _ => "paragraph",
            };
            let vrel = match rel_v {
                "page" => "page",
                "margin" | "topMargin" | "bottomMargin" | "insideMargin" | "outsideMargin" => {
                    "page-content"
                }
                "line" => "line",
                _ => "paragraph",
            };
            gprops.push(("style:horizontal-rel".into(), hrel.into()));
            gprops.push(("style:vertical-rel".into(), vrel.into()));
            match ha.as_deref() {
                Some("center") => gprops.push(("style:horizontal-pos".into(), "center".into())),
                Some("right") | Some("outside") => {
                    gprops.push(("style:horizontal-pos".into(), "right".into()))
                }
                Some("left") | Some("inside") => {
                    gprops.push(("style:horizontal-pos".into(), "left".into()))
                }
                _ => {
                    gprops.push(("style:horizontal-pos".into(), "from-left".into()));
                    at.push(("svg:x".into(), emu_to_len(ho.unwrap_or(0))));
                }
            }
            match va.as_deref() {
                Some("center") => gprops.push(("style:vertical-pos".into(), "middle".into())),
                Some("bottom") => gprops.push(("style:vertical-pos".into(), "bottom".into())),
                Some("top") => gprops.push(("style:vertical-pos".into(), "top".into())),
                _ => {
                    gprops.push(("style:vertical-pos".into(), "from-top".into()));
                    at.push(("svg:y".into(), emu_to_len(vo.unwrap_or(0))));
                }
            }
            let behind = holder.attr("behindDoc") == Some("1");
            let wrap = if holder.child("wp:wrapTopAndBottom").is_some() {
                "none"
            } else if let Some(w) = holder
                .child("wp:wrapSquare")
                .or_else(|| holder.child("wp:wrapTight"))
                .or_else(|| holder.child("wp:wrapThrough"))
            {
                match w.attr("wrapText") {
                    Some("left") => "left",
                    Some("right") => "right",
                    Some("largest") => "biggest",
                    _ => "parallel",
                }
            } else {
                "run-through"
            };
            gprops.push(("style:wrap".into(), wrap.into()));
            if behind {
                gprops.push(("style:run-through".into(), "background".into()));
            }
            let dist = |a: &str| holder.int(a).map_or("0cm".to_owned(), emu_to_len);
            gprops.push(("fo:margin-top".into(), dist("distT")));
            gprops.push(("fo:margin-bottom".into(), dist("distB")));
            gprops.push(("fo:margin-left".into(), dist("distL")));
            gprops.push(("fo:margin-right".into(), dist("distR")));
        }
        let mut o = Out::new();
        let mut attrs: Vec<(String, String)> = Vec::new();
        if let Some(w) = wsp {
            gprops.extend(shape_look(w));
        }
        if anchored || wsp.is_some() {
            let refs: Vec<(&str, &str)> = gprops
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            let mut b = Out::new();
            b.empty("style:graphic-properties", &refs);
            let s = self.auto_style("graphic", "fr", &[], &b.s);
            attrs.push(("draw:style-name".into(), s));
        }
        attrs.push(("draw:name".into(), name));
        attrs.push((
            "text:anchor-type".into(),
            if anchored { "paragraph" } else { "as-char" }.into(),
        ));
        // skriv's own intent, where a file of skriv's kept it.
        for k in ["skriv:float", "skriv:wrap"] {
            if anchored && let Some(v) = holder.attr(k) {
                attrs.push((k.into(), v.to_owned()));
                if k == "skriv:float"
                    && let Some(a) = attrs.iter_mut().find(|(n, _)| n == "text:anchor-type")
                {
                    a.1 = "char".into();
                }
            }
        }
        // Trimmed (`a:srcRect`, thousandths of a percent of the picture: left, top,
        // right, bottom) and turned (`a:xfrm rot`, sixty-thousandths of a degree,
        // clockwise): skriv's own attributes, which the layout reads before any ODF
        // form (the picture's natural size isn't known here).
        if let Some(r) = holder.find("a:srcRect") {
            let f = |a: &str| (r.int(a).unwrap_or(0).clamp(0, 95_000) as f64) / 100_000.0;
            let (l, t, rr, b) = (f("l"), f("t"), f("r"), f("b"));
            if l + t + rr + b > 0.0 && l + rr < 0.98 && t + b < 0.98 {
                attrs.push(("skriv:crop".into(), format!("{t} {rr} {b} {l}")));
            }
        }
        if let Some(rot) = xfrm.and_then(|x| x.int("rot")) {
            let deg = (rot as f64 / 60_000.0).rem_euclid(360.0);
            if deg != 0.0 {
                attrs.push(("skriv:rotate".into(), format!("{deg}")));
            }
        }
        attrs.extend(at);
        attrs.push(("svg:width".into(), w));
        attrs.push(("svg:height".into(), h));
        attrs.push(("draw:z-index".into(), "0".into()));
        if let Some(w) = wsp {
            return Some(self.shape(w, attrs, doc_pr));
        }
        let href = href?;
        let refs: Vec<(&str, &str)> = attrs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        o.start("draw:frame", &refs);
        o.empty(
            "draw:image",
            &[
                ("xlink:href", &href),
                ("xlink:type", "simple"),
                ("xlink:show", "embed"),
                ("xlink:actuate", "onLoad"),
            ],
        );
        if let Some(t) = doc_pr
            .and_then(|p| p.attr("title"))
            .filter(|t| !t.is_empty())
        {
            o.start("svg:title", &[]);
            o.text(t);
            o.end("svg:title");
        }
        if let Some(t) = doc_pr
            .and_then(|p| p.attr("descr"))
            .filter(|t| !t.is_empty())
        {
            o.start("svg:desc", &[]);
            o.text(t);
            o.end("svg:desc");
        }
        o.end("draw:frame");
        Some(o.s)
    }

    /// A shape or text box (`wps:wsp`) as ODF: a frame with a text box when it has
    /// text, else a line or a custom shape of the preset geometry. `attrs` are the
    /// placement the picture code worked out (name, anchor, offsets, size).
    fn shape(
        &mut self,
        w: &Node,
        mut attrs: Vec<(String, String)>,
        doc_pr: Option<&Node>,
    ) -> String {
        let mut o = Out::new();
        let prst = w
            .find("a:prstGeom")
            .and_then(|g| g.attr("prst"))
            .unwrap_or("rect");
        if let Some(tb) = w.child("wps:txbx").and_then(|t| t.child("w:txbxContent")) {
            let mut st = St::default();
            let mut inner = String::new();
            self.blocks(&mut st, tb, &mut inner);
            self.close_lists(&mut st, &mut inner);
            let refs: Vec<(&str, &str)> = attrs
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            o.start("draw:frame", &refs);
            o.start("draw:text-box", &[]);
            o.s.push_str(&inner);
            o.end("draw:text-box");
            o.end("draw:frame");
            return o.s;
        }
        let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let anchor = if get("text:anchor-type").as_deref() == Some("as-char") {
            "as-char"
        } else {
            "paragraph"
        };
        let _ = doc_pr;
        if matches!(prst, "line" | "straightConnector1") {
            let flip = w
                .find("a:xfrm")
                .is_some_and(|x| x.attr("flipV") == Some("1"));
            let width = get("svg:width").unwrap_or_default();
            let height = get("svg:height").unwrap_or_default();
            let (y1, y2) = if flip {
                (height.as_str(), "0cm")
            } else {
                ("0cm", height.as_str())
            };
            let mut keep: Vec<(String, String)> = Vec::new();
            for (k, v) in attrs.drain(..) {
                if k == "draw:style-name" || k == "draw:name" {
                    keep.push((k, v));
                }
            }
            keep.push(("text:anchor-type".into(), anchor.into()));
            keep.push(("svg:x1".into(), "0cm".into()));
            keep.push(("svg:y1".into(), y1.to_owned()));
            keep.push(("svg:x2".into(), width));
            keep.push(("svg:y2".into(), y2.to_owned()));
            let refs: Vec<(&str, &str)> =
                keep.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            o.empty("draw:line", &refs);
            return o.s;
        }
        let ty = match prst {
            "ellipse" => "ellipse",
            "roundRect" => "round-rectangle",
            "rect" => "rectangle",
            _ => {
                self.note(
                    "shapes: only rectangles, rounded rectangles, ellipses and lines are drawn",
                );
                "non-primitive"
            }
        };
        let refs: Vec<(&str, &str)> = attrs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        o.start("draw:custom-shape", &refs);
        o.empty("draw:enhanced-geometry", &[("draw:type", ty)]);
        o.end("draw:custom-shape");
        o.s
    }

    /// Legacy VML pictures (`w:pict/v:shape/v:imagedata`).
    fn pict(&mut self, p: &Node) -> Option<String> {
        let img = p.find("v:imagedata")?;
        let rid = img.attr("r:id")?;
        let href = self.media_for(rid)?;
        let shape = p.find("v:shape")?;
        let style = shape.attr("style").unwrap_or("");
        let get = |k: &str| {
            style.split(';').find_map(|kv| {
                let (a, b) = kv.split_once(':')?;
                (a.trim() == k).then(|| b.trim().to_owned())
            })
        };
        let (w, h) = (
            get("width").and_then(|v| len_to_pt(&v))?,
            get("height").and_then(|v| len_to_pt(&v))?,
        );
        let mut o = Out::new();
        o.start(
            "draw:frame",
            &[
                ("draw:name", &format!("Image{}", self.media.len())),
                ("text:anchor-type", "as-char"),
                ("svg:width", &crate::props::pt_str(w)),
                ("svg:height", &crate::props::pt_str(h)),
                ("draw:z-index", "0"),
            ],
        );
        o.empty(
            "draw:image",
            &[
                ("xlink:href", &href),
                ("xlink:type", "simple"),
                ("xlink:show", "embed"),
                ("xlink:actuate", "onLoad"),
            ],
        );
        o.end("draw:frame");
        Some(o.s)
    }

    // ------------------------------------------------------------ tables

    fn table(&mut self, st: &mut St, tbl: &Node, out: &mut String) {
        super::table::table(self, st, tbl, out);
    }
}

fn hyperlink_target(instr: &str) -> String {
    let mut url = String::new();
    let mut anchor = None;
    let mut it = instr.split_whitespace().skip(1).peekable();
    // Quoted arguments may hold spaces: re-split on quotes.
    let rest: String = instr
        .trim_start()
        .trim_start_matches("HYPERLINK")
        .trim()
        .to_owned();
    let mut chars = rest.chars().peekable();
    let mut args: Vec<String> = Vec::new();
    while let Some(&c) = chars.peek() {
        if c == '"' {
            chars.next();
            let mut s = String::new();
            for d in chars.by_ref() {
                if d == '"' {
                    break;
                }
                s.push(d);
            }
            args.push(s);
        } else if c.is_whitespace() {
            chars.next();
        } else {
            let mut s = String::new();
            while let Some(&d) = chars.peek() {
                if d.is_whitespace() {
                    break;
                }
                s.push(d);
                chars.next();
            }
            args.push(s);
        }
    }
    let _ = it.next();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "\\l" && i + 1 < args.len() {
            anchor = Some(args[i + 1].clone());
            i += 2;
        } else if args[i].starts_with('\\') {
            i += 1;
        } else {
            if url.is_empty() {
                url = args[i].clone();
            }
            i += 1;
        }
    }
    match anchor {
        Some(a) => format!("{url}#{a}"),
        None => url,
    }
}

/// The picture of a `DATE` or `TIME` field: what follows `\@`, in quotes or
/// not.
fn picture_of(instr: &str) -> Option<String> {
    let at = instr.find("\\@")?;
    let rest = instr[at + 2..].trim_start();
    if let Some(q) = rest.strip_prefix('"') {
        Some(q[..q.find('"').unwrap_or(q.len())].to_owned())
    } else {
        rest.split_whitespace().next().map(str::to_owned)
    }
}

impl Ctx {
    /// The ODT field a Word field instruction stands for. `DATE` and `TIME`
    /// become `text:date` and `text:time` that update themselves, with the
    /// format of the field's picture as a data style; `shown` is the result
    /// Word cached, kept as what the field shows until the host's clock
    /// replaces it.
    fn field_xml(&mut self, instr: &str, shown: Option<&str>) -> String {
        use skriv_model::datefmt::{DataStyle, Kind};
        let num_fmt = |s: &str| -> &'static str {
            let mut it = s.split_whitespace();
            while let Some(tok) = it.next() {
                if tok.eq_ignore_ascii_case("\\*")
                    && let Some(kind) = it.next()
                {
                    match kind {
                        "roman" => return " style:num-format=\"i\"",
                        "ROMAN" => return " style:num-format=\"I\"",
                        "alphabetic" => return " style:num-format=\"a\"",
                        "ALPHABETIC" => return " style:num-format=\"A\"",
                        _ => {}
                    }
                }
            }
            ""
        };
        let (kind, tag) = match instr_kind(instr) {
            "NUMPAGES" => return format!("<text:page-count{}>1</text:page-count>", num_fmt(instr)),
            "DATE" => (Kind::Date, "text:date"),
            "TIME" => (Kind::Time, "text:time"),
            _ => {
                return format!(
                    "<text:page-number text:select-page=\"current\"{}>1</text:page-number>",
                    num_fmt(instr)
                );
            }
        };
        let default = if kind == Kind::Date {
            "dd-MM-yyyy"
        } else {
            "HH:mm"
        };
        let pic = picture_of(instr).unwrap_or_else(|| default.to_owned());
        let ds = DataStyle::from_picture(&pic, kind);
        let name = self.data_style(&ds);
        // Shown as of the reference moment until the host's clock is known.
        let c = skriv_model::datefmt::Clock {
            year: 2000,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        };
        let value = if kind == Kind::Date {
            format!("text:date-value=\"{}\"", c.date_value())
        } else {
            format!("text:time-value=\"{}\"", c.time_value())
        };
        format!(
            "<{tag} style:data-style-name=\"{}\" {value} text:fixed=\"false\">{}</{tag}>",
            dom::attr(&name),
            dom::attr(
                &shown
                    .filter(|t| !t.trim().is_empty())
                    .map_or_else(|| ds.format(&c), str::to_owned)
            )
        )
    }
}

/// Merge neighbouring runs that have the same style into one span.
fn coalesce(items: Vec<Item>) -> String {
    let mut merged: Vec<Item> = Vec::new();
    for it in items {
        match (merged.last_mut(), it) {
            (Some(Item::Span(a, x)), Item::Span(b, y)) if *a == b => x.push_str(&y),
            (_, it) => merged.push(it),
        }
    }
    let mut s = String::new();
    for it in merged {
        match it {
            Item::Span(None, x) => s.push_str(&x),
            Item::Span(Some(n), x) => s.push_str(&format!(
                "<text:span text:style-name=\"{}\">{x}</text:span>",
                dom::attr(&n)
            )),
            Item::Raw(x) => s.push_str(&x),
            Item::Break => {}
        }
    }
    s
}

/// Fill, outline and text padding of a `wps:wsp`, as ODF graphic properties.
fn shape_look(w: &Node) -> Vec<(String, String)> {
    let mut g: Vec<(String, String)> = Vec::new();
    let sp = w.child("wps:spPr");
    let colour = |n: &Node| {
        n.child("a:solidFill")
            .and_then(|f| f.child("a:srgbClr"))
            .and_then(|c| c.attr("val"))
            .filter(|v| v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()))
            .map(|v| format!("#{v}"))
    };
    if let Some(sp) = sp {
        if let Some(c) = colour(sp) {
            g.push(("draw:fill".into(), "solid".into()));
            g.push(("draw:fill-color".into(), c));
        } else if sp.child("a:noFill").is_some() {
            g.push(("draw:fill".into(), "none".into()));
        }
        if let Some(ln) = sp.child("a:ln") {
            if ln.child("a:noFill").is_some() {
                g.push(("draw:stroke".into(), "none".into()));
            } else if let Some(c) = colour(ln) {
                g.push(("draw:stroke".into(), "solid".into()));
                g.push(("svg:stroke-color".into(), c));
                g.push((
                    "svg:stroke-width".into(),
                    emu_to_len(ln.int("w").unwrap_or(9525)),
                ));
            }
        }
    }
    // Word's defaults: 0.1 in at the sides, 0.05 in above and below.
    let ins =
        |k: &str, d: i64| emu_to_len(w.child("wps:bodyPr").and_then(|b| b.int(k)).unwrap_or(d));
    g.push(("fo:padding-left".into(), ins("lIns", 91_440)));
    g.push(("fo:padding-right".into(), ins("rIns", 91_440)));
    g.push(("fo:padding-top".into(), ins("tIns", 45_720)));
    g.push(("fo:padding-bottom".into(), ins("bIns", 45_720)));
    g
}
