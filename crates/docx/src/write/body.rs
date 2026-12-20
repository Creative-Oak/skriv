// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The model's blocks and inlines as WordprocessingML.

use super::W;
use crate::Error;
use crate::dom::{self, Out};
use crate::props::{Border, ParaProps, RunProps, len_to_emu, len_to_tw, tw_to_len};
use skriv_model::*;

/// A graphic style's fill and outline, as DrawingML and as VML attributes.
struct Look {
    fill: String,
    ln: String,
    vml_fill: String,
    vml_stroke: String,
}

/// An attribute of a start tag as written (entities undone).
fn raw_attr(tag: &str, name: &str) -> Option<String> {
    skriv_model::parse::tag_attr(tag, name)
}

/// The character formatting in force while writing a run.
#[derive(Clone, Default)]
pub(crate) struct RunCtx {
    pub rstyle: Option<String>,
    pub props: RunProps,
}

/// A tracked change from `text:tracked-changes`.
#[derive(Clone)]
pub(crate) struct Region {
    pub kind: ChangeKind,
    pub author: String,
    pub date: Option<String>,
    pub blocks: Vec<Block>,
}

/// An ODF date-time has no zone; Word's are UTC with a `Z`.
fn word_date(d: &str) -> String {
    let zoned = d.ends_with('Z')
        || d.split_once('T')
            .is_some_and(|(_, t)| t.contains('+') || t.contains('-'));
    if zoned { d.to_owned() } else { format!("{d}Z") }
}

#[derive(Default)]
struct RunAcc {
    xml: String,
    text: String,
    /// The text is deleted text: `w:delText`.
    del: bool,
}

impl RunAcc {
    fn flush_text(&mut self) {
        if !self.text.is_empty() {
            let tag = if self.del { "w:delText" } else { "w:t" };
            self.xml
                .push_str(&format!("<{tag} xml:space=\"preserve\">"));
            dom::esc_text(&self.text, &mut self.xml);
            self.xml.push_str(&format!("</{tag}>"));
            self.text.clear();
        }
    }

    fn text(&mut self, t: &str) {
        self.text.push_str(t);
    }

    fn raw(&mut self, x: &str) {
        self.flush_text();
        self.xml.push_str(x);
    }

    fn take(&mut self) -> String {
        self.flush_text();
        std::mem::take(&mut self.xml)
    }
}

/// ODF collapses white space; an element's own text can carry the
/// indentation of a pretty-printed file.
fn collapse(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut prev = false;
    for c in s.chars() {
        if matches!(c, ' ' | '\t' | '\r' | '\n') {
            if !prev {
                o.push(' ');
            }
            prev = true;
        } else {
            o.push(c);
            prev = false;
        }
    }
    o
}

/// Attribute lookup over a style's property set.
fn attrs_of<'s>(st: &'s Style, set: &str) -> Option<&'s Attrs> {
    st.props(set).map(|p| &p.attrs)
}

impl W<'_> {
    // ------------------------------------------------------------ styles

    /// A paragraph style reference resolved for Word: the named style's id,
    /// the direct formatting an automatic style adds, and its text properties.
    fn resolve_para(
        &mut self,
        name: Option<&str>,
    ) -> (Option<String>, ParaProps, RunProps, Option<String>) {
        let doc = self.doc;
        let Some(name) = name else {
            return (None, ParaProps::default(), RunProps::default(), None);
        };
        let Some((st, automatic)) = doc.styles.find("paragraph", name) else {
            return (None, ParaProps::default(), RunProps::default(), None);
        };
        if !automatic {
            let id = self.style_id(name, st.attrs.get("style:display-name"));
            return (Some(id), ParaProps::default(), RunProps::default(), None);
        }
        let mut cur = st;
        let mut chain = vec![st];
        let mut named: Option<&Style> = None;
        for _ in 0..8 {
            match cur.parent().and_then(|p| doc.styles.find("paragraph", p)) {
                Some((p, true)) => {
                    chain.push(p);
                    cur = p;
                }
                Some((p, false)) => {
                    named = Some(p);
                    break;
                }
                None => break,
            }
        }
        let mut pp = ParaProps::default();
        let mut rp = RunProps::default();
        let mut master = None;
        for s in chain.iter().rev() {
            pp.merge(&para_props(s));
            rp.merge(&run_props(s));
            if let Some(m) = s
                .attrs
                .get("style:master-page-name")
                .filter(|m| !m.is_empty())
            {
                master = Some(m.to_owned());
            }
        }
        let id = named.and_then(|n| {
            n.name().map(|nm| {
                (
                    nm.to_owned(),
                    n.attrs.get("style:display-name").map(str::to_owned),
                )
            })
        });
        let id = id.map(|(nm, d)| self.style_id(&nm, d.as_deref()));
        (id, pp, rp, master)
    }

    fn named_outline(&self, style: Option<&str>) -> Option<u8> {
        let doc = self.doc;
        let mut cur = style;
        for _ in 0..16 {
            let (s, _) = doc.styles.find("paragraph", cur?)?;
            if let Some(l) = s
                .attrs
                .get("style:default-outline-level")
                .and_then(|v| v.parse().ok())
            {
                return Some(l);
            }
            cur = s.parent();
        }
        None
    }

    /// The character style context a span's style gives.
    fn span_ctx(&mut self, style: Option<&str>, parent: &RunCtx) -> RunCtx {
        let doc = self.doc;
        let mut ctx = parent.clone();
        let Some(name) = style else {
            return ctx;
        };
        // Some producers put a paragraph style name on a span; only a text
        // style counts.
        let Some((st, automatic)) = doc.styles.find("text", name) else {
            return ctx;
        };
        if !automatic {
            ctx.rstyle = Some(self.style_id(name, st.attrs.get("style:display-name")));
            return ctx;
        }
        if let Some(p) = st.parent()
            && let Some((ps, false)) = doc.styles.find("text", p)
        {
            ctx.rstyle = Some(self.style_id(p, ps.attrs.get("style:display-name")));
        }
        ctx.props.merge(&run_props(st));
        if let Some(f) = &ctx.props.font {
            self.fonts.insert(f.clone());
        }
        ctx
    }

    // ------------------------------------------------------------- blocks

    pub fn blocks(&mut self, v: &[Block], out: &mut String) -> Result<(), Error> {
        for b in v {
            self.block(b, out)?;
        }
        Ok(())
    }

    pub(super) fn block(&mut self, b: &Block, out: &mut String) -> Result<(), Error> {
        match b {
            Block::Paragraph(p) => self.paragraph(p, None, None, false, "", out),
            Block::List(l) => self.list(l, 0, None, None, out)?,
            Block::Table(t) => self.table(t, out)?,
            Block::Section(s) if s.is_toc() => self.toc(s, out)?,
            Block::Section(s) => self.blocks(&s.blocks, out)?,
            // The records are written where their marks stand.
            Block::TrackedChanges(_) => {}
            Block::Opaque(_) => self.note("unknown block elements are not written"),
        }
        Ok(())
    }

    /// A table of contents: a `w:sdt` of the "Table of Contents" gallery
    /// holding the title's paragraphs and the entries, with the `TOC` field
    /// that Word updates (F9) begun in the first entry's paragraph and ended
    /// in a paragraph of its own after the last.
    fn toc(&mut self, s: &Section, out: &mut String) -> Result<(), Error> {
        let source = s.attrs.get(TOC_SOURCE).unwrap_or("");
        let head = &source[..source.find('>').unwrap_or(source.len())];
        let levels = head
            .split("text:outline-level=\"")
            .nth(1)
            .and_then(|v| v.split('"').next())
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(3)
            .clamp(1, 9);
        let mut field = String::from(
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> TOC \\o &quot;1-",
        );
        field.push_str(&format!(
            "{levels}&quot; \\h \\z \\u </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>"
        ));
        out.push_str("<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val=\"Table of Contents\"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent>");
        let is_title =
            |b: &Block| matches!(b, Block::Paragraph(p) if p.attrs.get(TOC_TITLE).is_some());
        let n = s.blocks.iter().take_while(|b| is_title(b)).count();
        self.blocks(&s.blocks[..n], out)?;
        let mut first = true;
        for b in &s.blocks[n..] {
            if first && let Block::Paragraph(_) = b {
                let mut x = String::new();
                self.block(b, &mut x)?;
                // The field starts in the paragraph's first run, after its properties.
                let at = x
                    .find("</w:pPr>")
                    .map(|i| i + "</w:pPr>".len())
                    .or_else(|| x.find('>').map(|i| i + 1))
                    .unwrap_or(0);
                x.insert_str(at, &field);
                out.push_str(&x);
                first = false;
            } else {
                self.block(b, out)?;
            }
        }
        if first {
            out.push_str(&format!(
                "<w:p>{field}<w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>"
            ));
        } else {
            out.push_str("<w:p><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>");
        }
        out.push_str("</w:sdtContent></w:sdt>");
        Ok(())
    }

    /// The list style's level indent in twips: (margin-left, text-indent).
    fn level_indent(&self, style: &str, level: usize) -> (i64, i64) {
        let Some(ls) = self.doc.styles.list_style(style) else {
            return (0, 0);
        };
        let Some(lv) = ls.level(level as u8) else {
            return (0, 0);
        };
        level_indent_of(lv)
    }

    fn list(
        &mut self,
        l: &List,
        depth: usize,
        inherited: Option<(String, i64)>,
        _unused: Option<()>,
        out: &mut String,
    ) -> Result<(), Error> {
        let (style, num) = match (l.style_name(), inherited) {
            (Some(s), Some((is, id))) if s == is => (is, id),
            (Some(s), _) => {
                let cont = l.attrs.get("text:continue-numbering") == Some("true")
                    || l.attrs.get("text:continue-list").is_some();
                let id = self.num_id_for(s, cont);
                (s.to_owned(), id)
            }
            (None, Some((s, id))) => (s, id),
            (None, None) => {
                // A list with no style at all: no numbering; keep the text.
                for c in &l.children {
                    if let ListChild::Item(i) = c {
                        self.blocks(&i.blocks, out)?;
                    }
                }
                return Ok(());
            }
        };
        let (ll, lf) = self.level_indent(&style, depth + 1);
        for c in &l.children {
            let ListChild::Item(item) = c else { continue };
            let mut first = true;
            for b in &item.blocks {
                match b {
                    Block::Paragraph(p) => {
                        let numpr = (first && !item.header).then_some((num, depth as u8));
                        first = false;
                        self.paragraph(p, numpr, Some((ll, lf)), false, "", out);
                    }
                    Block::List(inner) => {
                        self.list(inner, depth + 1, Some((style.clone(), num)), None, out)?;
                    }
                    other => self.block(other, out)?,
                }
            }
        }
        Ok(())
    }

    /// One paragraph. `numpr` is (numId, level); `list_indent` the level's
    /// indent, which the paragraph's own margin is relative to.
    pub(super) fn paragraph(
        &mut self,
        p: &Paragraph,
        numpr: Option<(i64, u8)>,
        list_indent: Option<(i64, i64)>,
        page_break: bool,
        sect: &str,
        out: &mut String,
    ) {
        let (pstyle, mut pp, base_run, _master) = self.resolve_para(p.style_name());
        // Normal is what a paragraph without a style is.
        let normal = self.style_id("Standard", None);
        let pstyle = pstyle.filter(|id| *id != normal);
        if let Some(l) = p.outline_level() {
            let from_style = self.named_outline(p.style_name().map(|n| {
                // The named style an automatic one builds on.
                self.doc
                    .styles
                    .find("paragraph", n)
                    .and_then(|(s, auto)| if auto { s.parent() } else { Some(n) })
                    .unwrap_or(n)
            }));
            if from_style != Some(l) {
                pp.outline = Some(l.saturating_sub(1));
            }
        }
        if let Some((ll, lf)) = list_indent {
            if let Some(d) = pp.ind_left {
                pp.ind_left = Some(d + ll as i32);
            }
            if let Some(d) = pp.ind_first {
                pp.ind_first = Some(d + lf as i32);
            }
        }
        if page_break {
            pp.page_break_before = Some(true);
        }
        let mut ppr = Out::new();
        pp.write_children(pstyle.as_deref(), numpr, &mut ppr);
        ppr.raw(sect);
        out.push_str("<w:p>");
        if !ppr.s.is_empty() {
            out.push_str("<w:pPr>");
            out.push_str(&ppr.s);
            out.push_str("</w:pPr>");
        }
        if let Some(note_ref) = self.note_ref_run.take() {
            out.push_str(&note_ref);
            let starts_space = p.content.first().is_some_and(|i| match i {
                Inline::Text(t) => t.text.starts_with(char::is_whitespace),
                Inline::Control(c) => matches!(
                    c.kind,
                    ControlKind::Space | ControlKind::Tab | ControlKind::LineBreak
                ),
                _ => false,
            });
            if !starts_space {
                out.push_str("<w:r><w:t xml:space=\"preserve\"> </w:t></w:r>");
            }
        }
        let rs = RunCtx {
            rstyle: None,
            props: base_run,
        };
        self.inlines(&p.content, &rs, out);
        out.push_str("</w:p>");
    }

    // ------------------------------------------------------------ inlines

    fn run(&mut self, rs: &RunCtx, content: &str, out: &mut String) {
        if content.is_empty() {
            return;
        }
        let ins = if self.in_del {
            None
        } else {
            self.active_ins
                .last()
                .and_then(|id| self.regions.get(id))
                .cloned()
        };
        if let Some(r) = &ins {
            out.push_str(&self.change_open("w:ins", r));
        }
        out.push_str("<w:r>");
        let mut o = Out::new();
        rs.props.write_children(rs.rstyle.as_deref(), &mut o);
        if !o.s.is_empty() {
            out.push_str("<w:rPr>");
            out.push_str(&o.s);
            out.push_str("</w:rPr>");
        }
        out.push_str(content);
        out.push_str("</w:r>");
        if ins.is_some() {
            out.push_str("</w:ins>");
        }
    }

    /// The opening tag of a `w:ins` or `w:del` with a fresh id.
    fn change_open(&mut self, tag: &str, r: &Region) -> String {
        // Clear of the ids bookmarks and comments use.
        let id = 100_000 + self.next_change;
        self.next_change += 1;
        let mut s = format!("<{tag} w:id=\"{id}\" w:author=\"{}\"", dom::attr(&r.author));
        if let Some(d) = &r.date {
            s.push_str(&format!(" w:date=\"{}\"", dom::attr(&word_date(d))));
        }
        s.push('>');
        s
    }

    pub(super) fn collect_regions(&mut self, v: &[Block]) {
        for b in v {
            match b {
                Block::TrackedChanges(t) => {
                    for c in &t.children {
                        let RegionChild::Region(r) = c else { continue };
                        let Some(id) = r.change_id() else { continue };
                        if r.change.kind == ChangeKind::FormatChange {
                            self.note("tracked changes: formatting changes are not written");
                            continue;
                        }
                        self.regions.insert(
                            id.to_owned(),
                            Region {
                                kind: r.change.kind,
                                author: r
                                    .change
                                    .info
                                    .author
                                    .clone()
                                    .unwrap_or_else(|| "Unknown".into()),
                                date: r.change.info.date.clone(),
                                blocks: r.change.blocks.clone(),
                            },
                        );
                    }
                }
                Block::Section(s) => self.collect_regions(&s.blocks),
                _ => {}
            }
        }
    }

    fn change_mark(&mut self, m: &Mark, rs: &RunCtx, out: &mut String) {
        let Some(id) = m.mark_name() else { return };
        let Some(r) = self.regions.get(id).cloned() else {
            return;
        };
        match (r.kind, m.kind) {
            (ChangeKind::Insertion, MarkKind::Start) => self.active_ins.push(id.to_owned()),
            (ChangeKind::Insertion, MarkKind::End) => self.active_ins.retain(|x| x != id),
            (ChangeKind::Deletion, MarkKind::Point | MarkKind::Start) => {
                let saved = std::mem::replace(&mut self.in_del, true);
                let mut inner = String::new();
                for (k, b) in r.blocks.iter().enumerate() {
                    if let Block::Paragraph(p) = b {
                        if k > 0 {
                            inner.push_str("<w:r><w:br/></w:r>");
                        }
                        self.inlines(&p.content, rs, &mut inner);
                    }
                }
                self.in_del = saved;
                if !inner.is_empty() {
                    out.push_str(&self.change_open("w:del", &r));
                    out.push_str(&inner);
                    out.push_str("</w:del>");
                }
            }
            _ => {}
        }
    }

    pub(super) fn inlines(&mut self, v: &[Inline], rs: &RunCtx, out: &mut String) {
        if let Some(b) = self.bracket_targets(v) {
            return self.inlines_plain(&b, rs, out);
        }
        self.inlines_plain(v, rs, out)
    }

    /// The inlines with the bookmarks Word's REF fields point at put in:
    /// round a caption's label and number (`_Ref…`) and round the number
    /// alone, so a reference can show either. None when nothing in `v` is
    /// the target of a reference.
    fn bracket_targets(&self, v: &[Inline]) -> Option<Vec<Inline>> {
        let targeted = |i: &Inline| match i {
            Inline::Field(f) => {
                f.name == "text:sequence"
                    && f.attrs
                        .get("text:ref-name")
                        .is_some_and(|n| self.ref_targets.contains(n))
            }
            _ => false,
        };
        if !v.iter().any(targeted) {
            return None;
        }
        let mark = |kind: MarkKind, name: &str| {
            Inline::Bookmark(skriv_model::Mark {
                meta: skriv_model::NodeMeta::new(),
                name: match kind {
                    MarkKind::Start => "text:bookmark-start",
                    MarkKind::End => "text:bookmark-end",
                    MarkKind::Point => "text:bookmark",
                }
                .into(),
                kind,
                attrs: skriv_model::Attrs::from([("text:name", name)]),
            })
        };
        let mut out: Vec<Inline> = Vec::new();
        for i in v {
            if !targeted(i) {
                out.push(i.clone());
                continue;
            }
            let Inline::Field(f) = i else { continue };
            let target = f.attrs.get("text:ref-name").unwrap_or("");
            let (all, num) = (ref_bookmark(target, ""), ref_bookmark(target, "n"));
            // The label: the last word of the text before the number.
            let mut at = out.len();
            if let Some(Inline::Text(t)) = out.last() {
                let body = t.text.trim_end();
                let cut = body.rfind(char::is_whitespace).map_or(0, |k| {
                    k + body[k..].chars().next().map_or(1, char::len_utf8)
                });
                if !body.is_empty() && cut < t.text.len() {
                    let mut head = t.clone();
                    let mut label = t.clone();
                    head.text = t.text[..cut].to_owned();
                    label.text = t.text[cut..].to_owned();
                    out.pop();
                    if !head.text.is_empty() {
                        out.push(Inline::Text(head));
                    }
                    at = out.len();
                    out.push(Inline::Text(label));
                }
            }
            out.insert(at, mark(MarkKind::Start, &all));
            out.push(mark(MarkKind::Start, &num));
            out.push(i.clone());
            out.push(mark(MarkKind::End, &num));
            out.push(mark(MarkKind::End, &all));
        }
        Some(out)
    }

    /// The complex field `instr` with `shown` as its cached result.
    fn complex_field(&mut self, instr: &str, shown: &str, rs: &RunCtx, out: &mut String) {
        let mut i = String::from("<w:instrText xml:space=\"preserve\">");
        dom::esc_text(instr, &mut i);
        i.push_str("</w:instrText>");
        let mut t = String::from("<w:t xml:space=\"preserve\">");
        dom::esc_text(shown, &mut t);
        t.push_str("</w:t>");
        for x in [
            "<w:fldChar w:fldCharType=\"begin\"/>".to_owned(),
            i,
            "<w:fldChar w:fldCharType=\"separate\"/>".to_owned(),
            t,
            "<w:fldChar w:fldCharType=\"end\"/>".to_owned(),
        ] {
            self.run(rs, &x, out);
        }
    }

    /// `SEQ`, `REF`, `PAGEREF` and `NOTEREF` for the fields of numbered
    /// captions and cross-references. Word writes the number of a caption as
    /// a simple field and a cross-reference as a complex one.
    fn xref_field(
        &mut self,
        f: &skriv_model::Field,
        shown: &str,
        rs: &RunCtx,
        out: &mut String,
    ) -> bool {
        if f.name == "text:sequence" {
            let name = f.attrs.get("text:name").unwrap_or("Figure");
            let fmt = match f.attrs.get("style:num-format") {
                Some("I") => "ROMAN",
                Some("i") => "roman",
                Some("A") => "ALPHABETIC",
                Some("a") => "alphabetic",
                _ => "ARABIC",
            };
            out.push_str(&format!(
                "<w:fldSimple w:instr=\" SEQ {} \\* {fmt} \">",
                dom::attr(name)
            ));
            let mut x = String::from("<w:rPr><w:noProof/></w:rPr><w:t>");
            dom::esc_text(shown, &mut x);
            x.push_str("</w:t>");
            out.push_str(&format!("<w:r>{x}</w:r>"));
            out.push_str("</w:fldSimple>");
            return true;
        }
        let (Some(target), Some(format)) = (
            f.attrs.get("text:ref-name"),
            f.attrs.get("text:reference-format"),
        ) else {
            return false;
        };
        let (bm, switch) = match f.name.as_str() {
            "text:sequence-ref" => match format {
                "value" | "number" | "number-no-superior" | "number-all-superior" | "chapter" => {
                    (ref_bookmark(target, "n"), "")
                }
                _ => (ref_bookmark(target, ""), ""),
            },
            "text:note-ref" => (ref_bookmark(target, ""), ""),
            "text:bookmark-ref" | "text:reference-ref" => (
                target.to_owned(),
                match format {
                    "number" | "number-no-superior" | "number-all-superior" | "chapter" => " \\r",
                    _ => "",
                },
            ),
            _ => return false,
        };
        let word = match (f.name.as_str(), format) {
            (_, "page") => "PAGEREF",
            ("text:note-ref", _) => "NOTEREF",
            _ => "REF",
        };
        let dir = if format == "direction" { " \\p" } else { "" };
        let instr = format!(" {word} {bm}{switch}{dir} \\h ");
        self.complex_field(&instr, shown, rs, out);
        true
    }

    fn inlines_plain(&mut self, v: &[Inline], rs: &RunCtx, out: &mut String) {
        let mut acc = RunAcc {
            del: self.in_del,
            ..Default::default()
        };
        macro_rules! flush {
            () => {{
                let x = acc.take();
                self.run(rs, &x, out);
            }};
        }
        for i in v {
            match i {
                Inline::Text(t) => acc.text(&collapse(&t.text)),
                Inline::Control(c) => match c.kind {
                    ControlKind::Space => acc.text(&" ".repeat(c.count())),
                    ControlKind::Tab => acc.raw("<w:tab/>"),
                    ControlKind::LineBreak => acc.raw("<w:br/>"),
                    ControlKind::SoftPageBreak => {}
                },
                Inline::Span(s) => {
                    flush!();
                    let ctx = self.span_ctx(s.style_name(), rs);
                    self.inlines(&s.content, &ctx, out);
                }
                Inline::Link(s) => {
                    flush!();
                    let ctx = self.span_ctx(s.style_name(), rs);
                    let href = s.href().unwrap_or("");
                    if let Some(a) = href.strip_prefix('#') {
                        out.push_str(&format!(
                            "<w:hyperlink w:anchor=\"{}\" w:history=\"1\">",
                            dom::attr(a)
                        ));
                    } else if !href.is_empty() {
                        let id = self.add_rel("hyperlink", href.to_owned(), true);
                        out.push_str(&format!("<w:hyperlink r:id=\"{id}\" w:history=\"1\">"));
                    } else {
                        out.push_str("<w:hyperlink>");
                    }
                    self.inlines(&s.content, &ctx, out);
                    out.push_str("</w:hyperlink>");
                }
                Inline::Field(f) => {
                    flush!();
                    let mut disp = String::new();
                    for d in &f.display {
                        d.push_plain_text(&mut disp);
                    }
                    match f.kind {
                        FieldKind::PageNumber | FieldKind::PageCount => {
                            let base = if f.kind == FieldKind::PageNumber {
                                "PAGE"
                            } else {
                                "NUMPAGES"
                            };
                            let fmt_switch = match f.attrs.get("style:num-format") {
                                Some("i") => " \\* roman",
                                Some("I") => " \\* ROMAN",
                                Some("a") => " \\* alphabetic",
                                Some("A") => " \\* ALPHABETIC",
                                _ => "",
                            };
                            let instr = format!(" {base}{fmt_switch} ");
                            let shown = if disp.trim().is_empty() {
                                "1".to_owned()
                            } else {
                                disp
                            };
                            out.push_str(&format!("<w:fldSimple w:instr=\"{instr}\">"));
                            let mut x = String::new();
                            x.push_str("<w:t>");
                            dom::esc_text(&shown, &mut x);
                            x.push_str("</w:t>");
                            self.run(rs, &x, out);
                            out.push_str("</w:fldSimple>");
                        }
                        // Automatic dates and times: `DATE` and `TIME` with
                        // the format as a picture. A fixed one is its text.
                        FieldKind::Date | FieldKind::Time
                            if f.attrs.get("text:fixed") != Some("true")
                                && let Some(ds) =
                                    f.attrs.get("style:data-style-name").and_then(|n| {
                                        skriv_model::datefmt::find(&self.doc.styles, n)
                                    }) =>
                        {
                            let word = if f.kind == FieldKind::Date {
                                "DATE"
                            } else {
                                "TIME"
                            };
                            out.push_str(&format!(
                                "<w:fldSimple w:instr=\" {word} \\@ &quot;{}&quot; \">",
                                dom::attr(&ds.picture())
                            ));
                            let mut x = String::from("<w:t xml:space=\"preserve\">");
                            dom::esc_text(&disp, &mut x);
                            x.push_str("</w:t>");
                            self.run(rs, &x, out);
                            out.push_str("</w:fldSimple>");
                        }
                        FieldKind::Sequence | FieldKind::Reference
                            if self.xref_field(f, &disp, rs, out) => {}
                        _ => self.inlines(&f.display, rs, out),
                    }
                }
                Inline::Bookmark(m) => {
                    flush!();
                    let Some(name) = m.mark_name() else { continue };
                    let q = dom::attr(name);
                    match m.kind {
                        MarkKind::Start | MarkKind::Point => {
                            let id = self.bookmark_id(name);
                            out.push_str(&format!(
                                "<w:bookmarkStart w:id=\"{id}\" w:name=\"{q}\"/>"
                            ));
                            if m.kind == MarkKind::Point {
                                out.push_str(&format!("<w:bookmarkEnd w:id=\"{id}\"/>"));
                            }
                        }
                        MarkKind::End => {
                            if let Some(&id) = self.bookmarks.get(name) {
                                out.push_str(&format!("<w:bookmarkEnd w:id=\"{id}\"/>"));
                            }
                        }
                    }
                }
                Inline::Annotation(a) => {
                    flush!();
                    let name = a.name().unwrap_or("").to_owned();
                    let id = self.comment_id(&name, a);
                    out.push_str(&format!("<w:commentRangeStart w:id=\"{id}\"/>"));
                    if !self.ends_seen.contains(&name) {
                        out.push_str(&format!("<w:commentRangeEnd w:id=\"{id}\"/>"));
                        out.push_str(&comment_ref(id));
                    }
                }
                Inline::AnnotationEnd(m) => {
                    flush!();
                    if let Some(n) = m.mark_name()
                        && let Some(&id) = self.comment_ids.get(n)
                    {
                        out.push_str(&format!("<w:commentRangeEnd w:id=\"{id}\"/>"));
                        out.push_str(&comment_ref(id));
                    }
                }
                Inline::Note(n) => {
                    flush!();
                    let id = self.note_id(n);
                    let (tag, sty) = if n.class() == NoteClass::Endnote {
                        ("w:endnoteReference", "Endnote_20_Symbol")
                    } else {
                        ("w:footnoteReference", "Footnote_20_Symbol")
                    };
                    let rid = self.style_id(sty, None);
                    // A note a reference points at is bookmarked, as Word does.
                    let bm = n
                        .id()
                        .filter(|i| self.ref_targets.contains(*i))
                        .map(|i| ref_bookmark(i, ""));
                    if let Some(b) = &bm {
                        let bid = self.bookmark_id(b);
                        out.push_str(&format!("<w:bookmarkStart w:id=\"{bid}\" w:name=\"{b}\"/>"));
                    }
                    out.push_str(&format!(
                        "<w:r><w:rPr><w:rStyle w:val=\"{rid}\"/></w:rPr><{tag} w:id=\"{id}\"/></w:r>"
                    ));
                    if let Some(b) = &bm {
                        let bid = self.bookmark_id(b);
                        out.push_str(&format!("<w:bookmarkEnd w:id=\"{bid}\"/>"));
                    }
                }
                Inline::Frame(f) => {
                    flush!();
                    if let Some(x) = self.frame(f) {
                        self.run(rs, &x, out);
                    }
                }
                Inline::ChangeMark(m) => {
                    flush!();
                    self.change_mark(m, rs, out);
                }
                Inline::Opaque(slot) => {
                    flush!();
                    if let Some(x) = self.shape(slot) {
                        self.run(rs, &x, out);
                    }
                }
            }
        }
        flush!();
    }

    fn bookmark_id(&mut self, name: &str) -> u32 {
        if let Some(&i) = self.bookmarks.get(name) {
            return i;
        }
        let id = self.next_bookmark;
        self.next_bookmark += 1;
        self.bookmarks.insert(name.to_owned(), id);
        id
    }

    fn comment_id(&mut self, name: &str, a: &Annotation) -> i64 {
        if let Some(&i) = self.comment_ids.get(name) {
            return i;
        }
        let wanted = name.strip_prefix("cmt").and_then(|n| n.parse::<i64>().ok());
        let id = match wanted {
            Some(n) if !self.comments.iter().any(|(i, _)| *i == n) => n,
            _ => self.comments.iter().map(|(i, _)| *i + 1).max().unwrap_or(0),
        };
        self.comment_ids.insert(name.to_owned(), id);
        self.comments.push((id, a.clone()));
        id
    }

    fn note_id(&mut self, n: &Note) -> i64 {
        let k = usize::from(n.class() == NoteClass::Endnote);
        let wanted = n
            .id()
            .and_then(|s| s.strip_prefix(if k == 1 { "edn" } else { "ftn" }))
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|i| *i >= 1);
        let id = match wanted {
            Some(i) if !self.note_used[k].contains(&i) => i,
            _ => {
                while self.note_used[k].contains(&self.next_note[k]) {
                    self.next_note[k] += 1;
                }
                self.next_note[k]
            }
        };
        self.note_used[k].insert(id);
        let blocks = n.body.blocks.clone();
        if k == 1 {
            self.endnotes.push((id, blocks));
        } else {
            self.footnotes.push((id, blocks));
        }
        id
    }

    // ------------------------------------------------------------ frames

    fn frame(&mut self, f: &Frame) -> Option<String> {
        let img = f.children.iter().find_map(|c| match c {
            FrameChild::Image(i) => i.href(),
            _ => None,
        });
        let Some(href) = img else {
            let tb = f.children.iter().find_map(|c| match c {
                FrameChild::TextBox(t) => Some(t),
                _ => None,
            });
            if let Some(tb) = tb {
                return Some(self.text_box(f, tb));
            }
            self.note("drawn objects other than text boxes are not written");
            return None;
        };
        let part = self.picture(href.strip_prefix("./").unwrap_or(href))?;
        let rid = {
            let base = &part;
            let dir = self.dir();
            let target = base
                .strip_prefix(&format!("{dir}/"))
                .unwrap_or(base)
                .to_owned();
            self.add_rel("image", target, false)
        };
        let (w, h) = f.size();
        let cx = w.and_then(len_to_emu).unwrap_or(1_440_000).max(1);
        let cy = h.and_then(len_to_emu).unwrap_or(1_080_000).max(1);
        self.doc_pr += 1;
        let id = self.doc_pr;
        let name = f.attrs.get("draw:name").unwrap_or("Picture");
        let alt = f
            .children
            .iter()
            .find_map(|c| match c {
                FrameChild::Desc(t) => Some(t.text.as_str()),
                _ => None,
            })
            .unwrap_or("");
        let title = f.children.iter().find_map(|c| match c {
            FrameChild::Title(t) => Some(t.text.as_str()),
            _ => None,
        });
        let mut doc_pr = format!(
            "<wp:docPr id=\"{id}\" name=\"{}\" descr=\"{}\"",
            dom::attr(name),
            dom::attr(alt)
        );
        if let Some(t) = title {
            doc_pr.push_str(&format!(" title=\"{}\"", dom::attr(t)));
        }
        doc_pr.push_str("/>");
        // Trimmed: `a:srcRect` between the picture and `a:stretch` (ECMA-376 20.1.8.55,
        // CT_BlipFillProperties: blip, srcRect, then tile or stretch), thousandths of a
        // percent of the picture. Turned: `rot` on `a:xfrm`, sixty-thousandths of a degree.
        let src_rect = match f.attrs.get("skriv:crop").map(parse_crop) {
            Some(Some([t, r, b, l])) => {
                let p = |v: f64| (v * 100_000.0).round() as i64;
                let mut a = String::new();
                for (k, v) in [("l", l), ("t", t), ("r", r), ("b", b)] {
                    if p(v) != 0 {
                        a.push_str(&format!(" {k}=\"{}\"", p(v)));
                    }
                }
                if a.is_empty() {
                    String::new()
                } else {
                    format!("<a:srcRect{a}/>")
                }
            }
            _ => String::new(),
        };
        let rot = frame_rotation(f);
        let rot_attr = if rot == 0.0 {
            String::new()
        } else {
            format!(" rot=\"{}\"", (rot * 60_000.0).round() as i64 % 21_600_000)
        };
        // The room the turn takes round the picture (`wp:effectExtent`: left, top, right, bottom).
        let effect = if rot == 0.0 {
            "l=\"0\" t=\"0\" r=\"0\" b=\"0\"".to_owned()
        } else {
            let a = f64::from(rot).to_radians();
            let (s, c) = (a.sin().abs(), a.cos().abs());
            let (cxf, cyf) = (cx as f64, cy as f64);
            let ex = (((cxf * c + cyf * s) - cxf) / 2.0).max(0.0).round() as i64;
            let ey = (((cxf * s + cyf * c) - cyf) / 2.0).max(0.0).round() as i64;
            format!("l=\"{ex}\" t=\"{ey}\" r=\"{ex}\" b=\"{ey}\"")
        };
        let graphic = format!(
            "<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"{}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{rid}\"/>{src_rect}<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm{rot_attr}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>",
            dom::attr(name)
        );
        let frame_pr = "<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>";
        Some(self.placed_drawing(f, (cx, cy), &effect, &doc_pr, frame_pr, &graphic))
    }

    /// The fill and outline of a graphic style, as DrawingML (`a:solidFill` or `a:noFill`,
    /// `a:ln`) and as VML attributes. `line`: a line with no outline named is black.
    fn graphic_look(&self, style: Option<&str>, line: bool) -> Look {
        let g = |a: &str| {
            style.and_then(|n| {
                self.doc
                    .styles
                    .resolve("graphic", n, "style:graphic-properties", a)
                    .map(|r| r.value.to_owned())
            })
        };
        let hex = |c: Option<String>| {
            c.map(|c| c.trim_start_matches('#').to_uppercase())
                .filter(|c| c.len() == 6 && c.chars().all(|d| d.is_ascii_hexdigit()))
        };
        let solid = |c: &str| format!("<a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill>");
        let (fill, vml_fill) = match (g("draw:fill").as_deref(), hex(g("draw:fill-color"))) {
            (Some("solid"), Some(c)) => (solid(&c), format!(" fillcolor=\"#{c}\"")),
            _ => ("<a:noFill/>".to_owned(), " filled=\"f\"".to_owned()),
        };
        let border = g("fo:border").or_else(|| g("fo:border-top"));
        let outline = if g("draw:stroke").is_some_and(|v| v != "none")
            && let Some(c) = hex(g("svg:stroke-color"))
        {
            let w = g("svg:stroke-width")
                .and_then(|v| len_to_emu(&v))
                .unwrap_or(9525);
            Some((c, w))
        } else if let Some(b) = border.filter(|b| !b.starts_with("none")) {
            let mut it = b.split_whitespace();
            let w = it.next().and_then(len_to_emu).unwrap_or(9525);
            let c = hex(it.nth(1).map(str::to_owned)).unwrap_or_else(|| "000000".into());
            Some((c, w))
        } else if line && g("draw:stroke").as_deref() != Some("none") {
            Some(("000000".to_owned(), 9525))
        } else {
            None
        };
        let pt = |e: i64| format!("{:.2}pt", e as f64 / 12_700.0);
        let (ln, vml_stroke) = match outline {
            Some((c, w)) => (
                format!("<a:ln w=\"{w}\">{}</a:ln>", solid(&c)),
                format!(" strokecolor=\"#{c}\" strokeweight=\"{}\"", pt(w)),
            ),
            None => (
                "<a:ln><a:noFill/></a:ln>".to_owned(),
                " stroked=\"f\"".to_owned(),
            ),
        };
        Look {
            fill,
            ln,
            vml_fill,
            vml_stroke,
        }
    }

    /// A drawn shape without text (`draw:rect`, `draw:ellipse`, `draw:line`, a custom
    /// shape of the rectangle, round rectangle or ellipse type) as Word writes one:
    /// `mc:AlternateContent` with `wps:wsp` (`prstGeom`, fill, `a:ln`) in a `w:drawing`,
    /// and a VML shape (`v:rect`, `v:roundrect`, `v:oval`, `v:line`) as the fallback.
    /// Element order is that of ECMA-376 (CT_WordprocessingShape: `cNvSpPr` or
    /// `cNvCnPr`, `spPr`, `bodyPr`; CT_ShapeProperties: `xfrm`, geometry, fill, `ln`).
    fn shape(&mut self, slot: &Slot) -> Option<String> {
        let name = slot.name.as_deref()?;
        if !name.starts_with("draw:") {
            return None;
        }
        let tag = &slot.raw[..slot.raw.find('>').unwrap_or(slot.raw.len())];
        let at = |n: &str| raw_attr(tag, n);
        let emu = |n: &str| at(n).as_deref().and_then(len_to_emu);
        let mut attrs = Attrs::default();
        for k in [
            "draw:style-name",
            "draw:name",
            "text:anchor-type",
            "text:anchor-page-number",
            "svg:x",
            "svg:y",
        ] {
            if let Some(v) = at(k) {
                attrs.set(k, v);
            }
        }
        // Geometry (`prst`), VML element, and whether a line runs up to the right.
        let (prst, vml) = match name {
            "draw:rect" if at("draw:corner-radius").is_some() || at("svg:rx").is_some() => {
                ("roundRect", "roundrect")
            }
            "draw:rect" => ("rect", "rect"),
            "draw:ellipse" | "draw:circle" => ("ellipse", "oval"),
            "draw:custom-shape" => {
                let ty = slot.raw.find("draw:type=\"").map(|i| {
                    let r = &slot.raw[i + 11..];
                    &r[..r.find('"').unwrap_or(0)]
                });
                match ty {
                    Some("rectangle") => ("rect", "rect"),
                    Some("round-rectangle") => ("roundRect", "roundrect"),
                    Some("ellipse") => ("ellipse", "oval"),
                    _ => {
                        self.note("drawn shapes other than rectangles, rounded rectangles, ellipses and lines are not written");
                        return None;
                    }
                }
            }
            "draw:line" => ("line", "line"),
            _ => {
                self.note("drawn objects other than text boxes and simple shapes are not written");
                return None;
            }
        };
        let line = prst == "line";
        let (cx, cy, flip);
        if line {
            let (x1, y1, x2, y2) = (
                emu("svg:x1").unwrap_or(0),
                emu("svg:y1").unwrap_or(0),
                emu("svg:x2").unwrap_or(0),
                emu("svg:y2").unwrap_or(0),
            );
            (cx, cy) = ((x2 - x1).abs(), (y2 - y1).abs());
            flip = (x1 < x2) != (y1 < y2);
            attrs.set("svg:x", format!("{}pt", x1.min(x2) as f64 / 12_700.0));
            attrs.set("svg:y", format!("{}pt", y1.min(y2) as f64 / 12_700.0));
        } else {
            (cx, cy, flip) = (emu("svg:width")?, emu("svg:height")?, false);
        }
        let (cx, cy) = (cx.max(1), cy.max(1));
        attrs.set("svg:width", format!("{}pt", cx as f64 / 12_700.0));
        attrs.set("svg:height", format!("{}pt", cy as f64 / 12_700.0));
        let f = Frame {
            meta: NodeMeta::new(),
            attrs,
            children: Vec::new(),
        };
        self.doc_pr += 1;
        let id = self.doc_pr;
        let shape_name = f.attrs.get("draw:name").unwrap_or("Form").to_owned();
        let doc_pr = format!(
            "<wp:docPr id=\"{id}\" name=\"{}\"/>",
            dom::attr(&shape_name)
        );
        let look = self.graphic_look(f.attrs.get("draw:style-name"), line);
        let c_nv = if line {
            "<wps:cNvCnPr/>"
        } else {
            "<wps:cNvSpPr/>"
        };
        let flip_attr = if flip { " flipV=\"1\"" } else { "" };
        let geom = if prst == "roundRect" {
            "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val 16667\"/></a:avLst></a:prstGeom>".to_owned()
        } else {
            format!("<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>")
        };
        // A line has no fill.
        let fill = if line { "" } else { look.fill.as_str() };
        let graphic = format!(
            "<a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp>{c_nv}<wps:spPr><a:xfrm{flip_attr}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>{geom}{fill}{}</wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>",
            look.ln
        );
        let drawing = self.placed_drawing(
            &f,
            (cx, cy),
            "l=\"0\" t=\"0\" r=\"0\" b=\"0\"",
            &doc_pr,
            "<wp:cNvGraphicFramePr/>",
            &graphic,
        );
        let pt = |e: i64| format!("{:.2}pt", e as f64 / 12_700.0);
        let size = format!("position:absolute;width:{};height:{}", pt(cx), pt(cy));
        let pict = match vml {
            "line" => {
                let (from, to) = if flip {
                    (format!("0,{}", pt(cy)), format!("{},0", pt(cx)))
                } else {
                    ("0,0".to_owned(), format!("{},{}", pt(cx), pt(cy)))
                };
                format!(
                    "<w:pict><v:line id=\"sp{id}\" style=\"position:absolute\" from=\"{from}\" to=\"{to}\"{}/></w:pict>",
                    look.vml_stroke
                )
            }
            "roundrect" => format!(
                "<w:pict><v:roundrect id=\"sp{id}\" style=\"{size}\" arcsize=\"10923f\"{}{}/></w:pict>",
                look.vml_fill, look.vml_stroke
            ),
            tag => format!(
                "<w:pict><v:{tag} id=\"sp{id}\" style=\"{size}\"{}{}/></w:pict>",
                look.vml_fill, look.vml_stroke
            ),
        };
        Some(format!(
            "<mc:AlternateContent><mc:Choice Requires=\"wps\">{drawing}</mc:Choice><mc:Fallback>{pict}</mc:Fallback></mc:AlternateContent>"
        ))
    }

    /// A text box as Word writes it: `wps:wsp` with `wps:txbx` in a `w:drawing`, and
    /// a VML text box (`v:rect`, `v:textbox`) as the fallback for readers that do not
    /// know `wps`. Element order is that of ECMA-376 (CT_WordprocessingShape:
    /// `cNvSpPr`, `spPr`, `txbx`, `bodyPr`; CT_ShapeProperties: `xfrm`, geometry,
    /// fill, `ln`).
    fn text_box(&mut self, f: &Frame, tb: &TextBox) -> String {
        let (w, h) = f.size();
        let cx = w.and_then(len_to_emu).unwrap_or(1_800_000).max(1);
        // A box with no height of its own (a caption frame grows with its
        // text) is as high as the pictures in it and a line or two; Word and
        // LibreOffice grow it to its text (`spAutoFit`).
        let grows = h.is_none();
        let nested = {
            let mut m = 0i64;
            skriv_model::visit_inlines(&tb.blocks, &mut |i| {
                if let Inline::Frame(n) = i
                    && let (_, Some(nh)) = n.size()
                    && let Some(e) = len_to_emu(nh)
                {
                    m = m.max(e);
                }
            });
            m
        };
        let cy = h
            .and_then(len_to_emu)
            .unwrap_or(if nested > 0 {
                nested + 457_200
            } else {
                720_000
            })
            .max(1);
        self.doc_pr += 1;
        let id = self.doc_pr;
        let name = f.attrs.get("draw:name").unwrap_or("Tekstboks");
        let doc_pr = format!("<wp:docPr id=\"{id}\" name=\"{}\"/>", dom::attr(name));
        let style = f.attrs.get("draw:style-name");
        let look = self.graphic_look(style, false);
        let g = |a: &str| {
            style.and_then(|n| {
                self.doc
                    .styles
                    .resolve("graphic", n, "style:graphic-properties", a)
                    .map(|r| r.value.to_owned())
            })
        };
        let all = g("fo:padding");
        let pad = |side: &str, d: i64| {
            g(&format!("fo:padding-{side}"))
                .or_else(|| all.clone())
                .and_then(|v| len_to_emu(&v))
                .unwrap_or(d)
        };
        let (l, t, r, b) = (
            pad("left", 0),
            pad("top", 0),
            pad("right", 0),
            pad("bottom", 0),
        );
        let mut inner = String::new();
        // The paragraphs of the box; Word needs at least one.
        let _ = self.blocks(&tb.blocks, &mut inner);
        if inner.is_empty() {
            inner.push_str("<w:p/>");
        }
        let graphic = format!(
            "<a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp><wps:cNvSpPr txBox=\"1\"/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>{}{}</wps:spPr><wps:txbx><w:txbxContent>{inner}</w:txbxContent></wps:txbx><wps:bodyPr rot=\"0\" vert=\"horz\" wrap=\"square\" lIns=\"{l}\" tIns=\"{t}\" rIns=\"{r}\" bIns=\"{b}\" anchor=\"t\" anchorCtr=\"0\">{}</wps:bodyPr></wps:wsp></a:graphicData></a:graphic>",
            look.fill,
            look.ln,
            if grows {
                "<a:spAutoFit/>"
            } else {
                "<a:noAutofit/>"
            }
        );
        let drawing = self.placed_drawing(
            f,
            (cx, cy),
            "l=\"0\" t=\"0\" r=\"0\" b=\"0\"",
            &doc_pr,
            "<wp:cNvGraphicFramePr/>",
            &graphic,
        );
        let pt = |e: i64| format!("{:.2}pt", e as f64 / 12_700.0);
        let (fill_attr, stroke_attr) = (look.vml_fill.as_str(), look.vml_stroke.as_str());
        // The fallback has its own copy of the content (pictures in it get ids of their own).
        let mut fallback = String::new();
        let _ = self.blocks(&tb.blocks, &mut fallback);
        // Bookmarks belong to the drawing's copy; ids are unique in the part.
        let fallback = strip_bookmarks(&fallback);
        let mut fallback = fallback;
        if fallback.is_empty() {
            fallback.push_str("<w:p/>");
        }
        let pict = format!(
            "<w:pict><v:rect id=\"tb{id}\" style=\"position:absolute;width:{};height:{}\"{fill_attr}{stroke_attr}><v:textbox inset=\"{},{},{},{}\"><w:txbxContent>{fallback}</w:txbxContent></v:textbox></v:rect></w:pict>",
            pt(cx),
            pt(cy),
            pt(l),
            pt(t),
            pt(r),
            pt(b),
        );
        format!(
            "<mc:AlternateContent><mc:Choice Requires=\"wps\">{drawing}</mc:Choice><mc:Fallback>{pict}</mc:Fallback></mc:AlternateContent>"
        )
    }

    /// The `w:drawing` that puts `graphic` where the frame `f` is: in the line, or
    /// anchored with its position and wrap.
    fn placed_drawing(
        &self,
        f: &Frame,
        (cx, cy): (i64, i64),
        effect: &str,
        doc_pr: &str,
        frame_pr: &str,
        graphic: &str,
    ) -> String {
        let anchor = f.anchor().unwrap_or("as-char");
        if anchor == "as-char" {
            return format!(
                "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:effectExtent {effect}/>{doc_pr}{frame_pr}{graphic}</wp:inline></w:drawing>"
            );
        }
        // Anchored: where it sits and how text goes round it.
        let gp = |a: &str| {
            f.attrs.get("draw:style-name").and_then(|n| {
                self.doc
                    .styles
                    .resolve("graphic", n, "style:graphic-properties", a)
                    .map(|r| r.value)
            })
        };
        let hrel = match (gp("style:horizontal-rel"), anchor) {
            (Some("page"), _) | (None, "page") => "page",
            (Some("page-content"), _) => "margin",
            (Some("char"), _) => "character",
            (Some("page-start-margin"), _) => "leftMargin",
            (Some("page-end-margin"), _) => "rightMargin",
            _ => "column",
        };
        let vrel = match (gp("style:vertical-rel"), anchor) {
            (Some("page"), _) | (None, "page") => "page",
            (Some("page-content"), _) => "margin",
            (Some("line"), _) => "line",
            _ => "paragraph",
        };
        let off = |a: &str| f.attrs.get(a).and_then(len_to_emu).unwrap_or(0).to_string();
        let ph = match gp("style:horizontal-pos") {
            Some("center") => "<wp:align>center</wp:align>".to_owned(),
            Some("right") | Some("outside") => "<wp:align>right</wp:align>".to_owned(),
            Some("left") | Some("inside") => "<wp:align>left</wp:align>".to_owned(),
            _ => format!("<wp:posOffset>{}</wp:posOffset>", off("svg:x")),
        };
        let pv = match gp("style:vertical-pos") {
            Some("middle") => "<wp:align>center</wp:align>".to_owned(),
            Some("bottom") => "<wp:align>bottom</wp:align>".to_owned(),
            Some("top") => "<wp:align>top</wp:align>".to_owned(),
            _ => format!("<wp:posOffset>{}</wp:posOffset>", off("svg:y")),
        };
        let wrap = match gp("style:wrap") {
            Some("none") => "<wp:wrapTopAndBottom/>".to_owned(),
            Some("left") => "<wp:wrapSquare wrapText=\"left\"/>".to_owned(),
            Some("right") => "<wp:wrapSquare wrapText=\"right\"/>".to_owned(),
            Some("biggest") => "<wp:wrapSquare wrapText=\"largest\"/>".to_owned(),
            Some("parallel") | Some("dynamic") => {
                "<wp:wrapSquare wrapText=\"bothSides\"/>".to_owned()
            }
            _ => "<wp:wrapNone/>".to_owned(),
        };
        let behind = gp("style:run-through") == Some("background");
        let dist = |side: &str| {
            gp(&format!("fo:margin-{side}"))
                .and_then(len_to_emu)
                .unwrap_or(0)
                .max(0)
        };
        // What skriv means by the placement (a float rule, a wrap), in
        // attributes of its own namespace, declared ignorable (`mc:Ignorable`
        // on the root): Word reads past them; skriv reads them back.
        let mut intent = String::new();
        for k in ["skriv:float", "skriv:wrap"] {
            if let Some(v) = f.attrs.get(k) {
                intent.push_str(&format!(" {k}=\"{}\"", dom::attr(v)));
            }
        }
        format!(
            "<w:drawing><wp:anchor{intent} distT=\"{}\" distB=\"{}\" distL=\"{}\" distR=\"{}\" simplePos=\"0\" relativeHeight=\"251658240\" behindDoc=\"{}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"{hrel}\">{ph}</wp:positionH><wp:positionV relativeFrom=\"{vrel}\">{pv}</wp:positionV><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:effectExtent {effect}/>{wrap}{doc_pr}{frame_pr}{graphic}</wp:anchor></w:drawing>",
            dist("top"),
            dist("bottom"),
            dist("left"),
            dist("right"),
            u8::from(behind)
        )
    }

    // ------------------------------------------------------------ tables

    fn cell_attr(&self, c: &TableCell, attr: &str) -> Option<String> {
        let n = c.attrs.get("table:style-name")?;
        self.doc
            .styles
            .resolve("table-cell", n, "style:table-cell-properties", attr)
            .map(|r| r.value.to_owned())
    }

    pub(super) fn table(&mut self, t: &Table, out: &mut String) -> Result<(), Error> {
        let doc = self.doc;
        let tp = |a: &str| {
            t.style_name().and_then(|n| {
                doc.styles
                    .resolve("table", n, "style:table-properties", a)
                    .map(|r| r.value.to_owned())
            })
        };
        let widths: Vec<i64> = t
            .columns()
            .iter()
            .map(|c| {
                c.style_name()
                    .and_then(|n| {
                        doc.styles.resolve(
                            "table-column",
                            n,
                            "style:table-column-properties",
                            "style:column-width",
                        )
                    })
                    .and_then(|r| len_to_tw(r.value))
                    .unwrap_or(2000)
            })
            .collect();
        let ncols = widths.len();
        let total: i64 = widths.iter().sum();
        let page_break = tp("fo:break-before").as_deref() == Some("page");

        // Rows, with which are header rows.
        fn collect<'t>(ch: &'t [TableChild], header: bool, out: &mut Vec<(&'t TableRow, bool)>) {
            for c in ch {
                match c {
                    TableChild::Row(r) => out.push((r, header)),
                    TableChild::Group(g) => collect(
                        &g.children,
                        header || g.name == "table:table-header-rows",
                        out,
                    ),
                    _ => {}
                }
            }
        }
        let mut rows: Vec<(&TableRow, bool)> = Vec::new();
        collect(&t.children, false, &mut rows);

        out.push_str("<w:tbl><w:tblPr>");
        out.push_str(&format!("<w:tblW w:w=\"{total}\" w:type=\"dxa\"/>"));
        match tp("table:align").as_deref() {
            Some("center") => out.push_str("<w:jc w:val=\"center\"/>"),
            Some("right") => out.push_str("<w:jc w:val=\"right\"/>"),
            _ => {}
        }
        if let Some(ml) = tp("fo:margin-left").and_then(|v| len_to_tw(&v))
            && ml != 0
        {
            out.push_str(&format!("<w:tblInd w:w=\"{ml}\" w:type=\"dxa\"/>"));
        }
        out.push_str("<w:tblLayout w:type=\"fixed\"/>");
        out.push_str("<w:tblLook w:val=\"0000\" w:firstRow=\"0\" w:lastRow=\"0\" w:firstColumn=\"0\" w:lastColumn=\"0\" w:noHBand=\"1\" w:noVBand=\"1\"/>");
        out.push_str("</w:tblPr><w:tblGrid>");
        for w in &widths {
            out.push_str(&format!("<w:gridCol w:w=\"{w}\"/>"));
        }
        out.push_str("</w:tblGrid>");

        // Vertical merges still running: remaining rows, and the horizontal span.
        let mut vrem: Vec<(usize, usize)> = vec![(0, 1); ncols.max(1)];
        let mut first_para = page_break;
        for (r, header) in &rows {
            let prev = vrem.clone();
            out.push_str("<w:tr>");
            let rp = r
                .attrs
                .get("table:style-name")
                .and_then(|n| doc.styles.find("table-row", n).map(|(s, _)| s));
            let mut trpr = String::new();
            if let Some(s) = rp {
                let get = |a: &str| {
                    s.props("style:table-row-properties")
                        .and_then(|p| p.attrs.get(a))
                };
                if get("fo:keep-together") == Some("always") {
                    trpr.push_str("<w:cantSplit/>");
                }
                if let Some(h) = get("style:row-height").and_then(len_to_tw) {
                    trpr.push_str(&format!("<w:trHeight w:val=\"{h}\" w:hRule=\"exact\"/>"));
                } else if let Some(h) = get("style:min-row-height").and_then(len_to_tw)
                    && h > 0
                {
                    trpr.push_str(&format!("<w:trHeight w:val=\"{h}\" w:hRule=\"atLeast\"/>"));
                }
            }
            if *header {
                trpr.push_str("<w:tblHeader/>");
            }
            if !trpr.is_empty() {
                out.push_str("<w:trPr>");
                out.push_str(&trpr);
                out.push_str("</w:trPr>");
            }
            let mut col = 0usize;
            let mut skip_cover = 0usize;
            let mut emitted_cells = 0;
            for c in &r.cells {
                let CellChild::Cell(cell) = c else { continue };
                if cell.covered {
                    if skip_cover > 0 {
                        skip_cover -= 1;
                        col += 1;
                        continue;
                    }
                    // Covered by a cell above?
                    if let Some(&(rem, span)) = prev.get(col)
                        && rem > 0
                    {
                        let w: i64 = widths[col..(col + span).min(ncols)].iter().sum();
                        out.push_str("<w:tc><w:tcPr>");
                        out.push_str(&format!("<w:tcW w:w=\"{w}\" w:type=\"dxa\"/>"));
                        if span > 1 {
                            out.push_str(&format!("<w:gridSpan w:val=\"{span}\"/>"));
                        }
                        out.push_str("<w:vMerge/></w:tcPr><w:p/></w:tc>");
                        emitted_cells += 1;
                        for v in vrem.iter_mut().take((col + span).min(ncols)).skip(col) {
                            *v = (v.0.saturating_sub(1), span);
                        }
                        skip_cover = span - 1;
                    }
                    col += 1;
                    continue;
                }
                let span = cell.column_span().max(1);
                let rspan = cell.row_span().max(1);
                let w: i64 = widths[col.min(ncols)..(col + span).min(ncols)].iter().sum();
                out.push_str("<w:tc><w:tcPr>");
                out.push_str(&format!("<w:tcW w:w=\"{w}\" w:type=\"dxa\"/>"));
                if span > 1 {
                    out.push_str(&format!("<w:gridSpan w:val=\"{span}\"/>"));
                }
                if rspan > 1 {
                    out.push_str("<w:vMerge w:val=\"restart\"/>");
                    for v in vrem.iter_mut().take((col + span).min(ncols)).skip(col) {
                        *v = (rspan - 1, span);
                    }
                } else {
                    for v in vrem.iter_mut().take((col + span).min(ncols)).skip(col) {
                        *v = (0, 1);
                    }
                }
                // Borders, shading, margins, alignment.
                let mut tb = String::new();
                for (side, tag) in [
                    ("top", "w:top"),
                    ("left", "w:left"),
                    ("bottom", "w:bottom"),
                    ("right", "w:right"),
                ] {
                    let v = self
                        .cell_attr(cell, &format!("fo:border-{side}"))
                        .or_else(|| self.cell_attr(cell, "fo:border"));
                    if let Some(b) = v.as_deref().and_then(Border::from_odf)
                        && !b.is_none()
                    {
                        let mut o = Out::new();
                        b.write(tag, &mut o);
                        tb.push_str(&o.s);
                    }
                }
                if !tb.is_empty() {
                    out.push_str("<w:tcBorders>");
                    out.push_str(&tb);
                    out.push_str("</w:tcBorders>");
                }
                if let Some(bg) = self.cell_attr(cell, "fo:background-color")
                    && bg.len() == 7
                    && bg.starts_with('#')
                    && bg[1..].bytes().all(|b| b.is_ascii_hexdigit())
                {
                    out.push_str(&format!(
                        "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>",
                        bg[1..].to_ascii_uppercase()
                    ));
                }
                let pad = |side: &str| {
                    self.cell_attr(cell, &format!("fo:padding-{side}"))
                        .or_else(|| self.cell_attr(cell, "fo:padding"))
                        .and_then(|v| len_to_tw(&v))
                };
                let (pt, pl, pb, pr) = (pad("top"), pad("left"), pad("bottom"), pad("right"));
                if pt.is_some() || pl.is_some() || pb.is_some() || pr.is_some() {
                    out.push_str("<w:tcMar>");
                    for (tag, v) in [
                        ("w:top", pt),
                        ("w:left", pl),
                        ("w:bottom", pb),
                        ("w:right", pr),
                    ] {
                        if let Some(v) = v {
                            out.push_str(&format!("<{tag} w:w=\"{v}\" w:type=\"dxa\"/>"));
                        }
                    }
                    out.push_str("</w:tcMar>");
                }
                match self.cell_attr(cell, "style:vertical-align").as_deref() {
                    Some("middle") => out.push_str("<w:vAlign w:val=\"center\"/>"),
                    Some("bottom") => out.push_str("<w:vAlign w:val=\"bottom\"/>"),
                    _ => {}
                }
                out.push_str("</w:tcPr>");
                let mut inner = String::new();
                if first_para {
                    self.pending_break = true;
                    first_para = false;
                }
                self.blocks(&cell.blocks, &mut inner)?;
                self.pending_break = false;
                if !inner.ends_with("</w:p>") && !inner.ends_with("<w:p/>") {
                    inner.push_str("<w:p/>");
                }
                out.push_str(&inner);
                out.push_str("</w:tc>");
                emitted_cells += 1;
                // The covered cells that follow are this cell's columns.
                skip_cover = span - 1;
                col += 1;
            }
            if emitted_cells == 0 {
                // A row needs at least one cell.
                out.push_str("<w:tc><w:p/></w:tc>");
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
        let _ = tw_to_len;
        Ok(())
    }
}

fn comment_ref(id: i64) -> String {
    format!(
        "<w:r><w:rPr><w:rStyle w:val=\"CommentReference\"/></w:rPr><w:commentReference w:id=\"{id}\"/></w:r>"
    )
}

/// A list level's indent (margin-left, text-indent) in twips.
pub(crate) fn level_indent_of(lv: &ListLevel) -> (i64, i64) {
    for c in &lv.children {
        let StyleChild::Props(p) = c else { continue };
        if p.name != "style:list-level-properties" {
            continue;
        }
        for slot in &p.children {
            let raw = &slot.raw;
            let get = |k: &str| {
                let key = format!("{k}=\"");
                let s = raw.find(&key)? + key.len();
                let e = raw[s..].find('"')?;
                len_to_tw(&raw[s..s + e])
            };
            let (ml, ti) = (get("fo:margin-left"), get("fo:text-indent"));
            if ml.is_some() || ti.is_some() {
                return (ml.unwrap_or(0), ti.unwrap_or(0));
            }
        }
        let before = p
            .attrs
            .get("text:space-before")
            .and_then(len_to_tw)
            .unwrap_or(0);
        let width = p
            .attrs
            .get("text:min-label-width")
            .and_then(len_to_tw)
            .unwrap_or(0);
        return (before + width, -width);
    }
    (0, 0)
}

pub(crate) fn para_props(s: &Style) -> ParaProps {
    let ps = s.props("style:paragraph-properties");
    let tabs = ps.and_then(|p| {
        p.children
            .iter()
            .find(|c| c.name.as_deref() == Some("style:tab-stops"))
            .map(|c| c.raw.as_str())
    });
    match ps {
        Some(p) => ParaProps::from_odf(&|k| p.attrs.get(k), tabs),
        None => ParaProps::default(),
    }
}

pub(crate) fn run_props(s: &Style) -> RunProps {
    match attrs_of(s, "style:text-properties") {
        Some(a) => RunProps::from_odf(&|k| a.get(k)),
        None => RunProps::default(),
    }
}

/// `skriv:crop`: top, right, bottom, left as fractions of the picture.
fn parse_crop(v: &str) -> Option<[f64; 4]> {
    let v: Vec<f64> = v
        .split_whitespace()
        .filter_map(|x| x.parse().ok())
        .collect();
    <[f64; 4]>::try_from(v).ok()
}

/// A frame's rotation, degrees clockwise: `skriv:rotate`, or the angle of the
/// `rotate` in ODF's `draw:transform` (radians, counter-clockwise).
fn frame_rotation(f: &Frame) -> f32 {
    let deg = if let Some(v) = f.attrs.get("skriv:rotate") {
        v.trim().parse::<f32>().unwrap_or(0.0)
    } else if let Some(t) = f.attrs.get("draw:transform") {
        t.find("rotate")
            .and_then(|i| {
                let rest = t[i + 6..].trim_start().strip_prefix('(')?;
                rest.split(')').next()?.trim().parse::<f32>().ok()
            })
            .map_or(0.0, |rad| -rad.to_degrees())
    } else {
        0.0
    };
    if !deg.is_finite() {
        return 0.0;
    }
    let d = deg.rem_euclid(360.0);
    if !(0.001..=359.999).contains(&d) {
        0.0
    } else {
        d
    }
}

/// The `_Ref<digits>` bookmark Word's REF field uses for `target`: one name
/// for the label and number, another (`salt` "n") for the number alone.
pub(crate) fn ref_bookmark(target: &str, salt: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in target.bytes().chain(salt.bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("_Ref{:09}", h % 1_000_000_000)
}

/// The names the document's sequence and note references point at.
pub(crate) fn ref_targets(doc: &Document) -> std::collections::BTreeSet<String> {
    let mut set = std::collections::BTreeSet::new();
    skriv_model::visit_inlines(&doc.body, &mut |i| {
        if let Inline::Field(f) = i
            && matches!(f.name.as_str(), "text:sequence-ref" | "text:note-ref")
            && let Some(n) = f.attrs.get("text:ref-name")
        {
            set.insert(n.to_owned());
        }
    });
    set
}

/// `xml` without its `w:bookmarkStart` and `w:bookmarkEnd` elements.
fn strip_bookmarks(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(at) = rest.find("<w:bookmark") {
        out.push_str(&rest[..at]);
        match rest[at..].find("/>") {
            Some(end) => rest = &rest[at + end + 2..],
            None => {
                rest = &rest[at..];
                break;
            }
        }
    }
    out.push_str(rest);
    out
}
