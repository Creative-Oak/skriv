// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Caption numbers and cross-references: kept current after every edit.
//!
//! The numbers and the texts of references are derived (see
//! `skriv_layout::xref`): nothing is stored but the fields themselves. After
//! an edit the paragraphs whose fields show something else than the document
//! now says are derived again; once the layout knows the pages, references
//! to a page are settled the same way.

use std::collections::HashMap;
use std::rc::Rc;

use skriv_layout::input::{XKind, XWhat};
use skriv_layout::xref::{self, Analysis, Refs, TKind};

use super::*;

impl Editor {
    /// The paragraphs (flat indices) showing a field text other than `refs`
    /// gives.
    fn stale_refs(&self, refs: &Refs) -> Vec<usize> {
        let mut out = Vec::new();
        for (flat, p) in self.input.all_paras().into_iter().enumerate() {
            if self.stale_para(p, refs) {
                out.push(flat);
            }
        }
        out
    }

    fn stale_para(&self, p: &input::Para, refs: &Refs) -> bool {
        let differs = |q: &input::Para| {
            q.xf.iter().enumerate().any(|(i, f)| {
                let want = refs.texts.get(&q.id).and_then(|v| v.get(i));
                match want {
                    Some(xref::Shown { text: Some(t), .. }) => {
                        let shown: String = q.text.chars().skip(f.at).take(f.len).collect();
                        shown != *t
                    }
                    _ => false,
                }
            })
        };
        differs(p)
            || p.images.iter().any(|im| {
                im.look
                    .boxed
                    .as_ref()
                    .is_some_and(|b| b.paras.iter().any(&differs))
            })
            || p.notes.iter().any(|n| n.paras.iter().any(&differs))
    }

    fn has_derived(&self) -> bool {
        self.input.all_paras().iter().any(|p| {
            !p.xf.is_empty()
                || p.images.iter().any(|im| {
                    im.look
                        .boxed
                        .as_ref()
                        .is_some_and(|b| b.paras.iter().any(|q| !q.xf.is_empty()))
                })
                || p.notes
                    .iter()
                    .any(|n| n.paras.iter().any(|q| !q.xf.is_empty()))
        })
    }

    fn any_page_refs(&self) -> bool {
        let has = |q: &input::Para| {
            q.xf.iter()
                .any(|f| matches!(&f.kind, XKind::Ref { format, .. } if format == "page"))
        };
        self.input.all_paras().iter().any(|p| {
            has(p)
                || p.images.iter().any(|i| {
                    i.look
                        .boxed
                        .as_ref()
                        .is_some_and(|b| b.paras.iter().any(has))
                })
                || p.notes.iter().any(|n| n.paras.iter().any(has))
        })
    }

    /// Give every caption number and reference the text the document says it
    /// shows now, deriving the paragraphs that show something else. True if
    /// any did.
    pub(crate) fn renumber_refs(&mut self) -> bool {
        if !self.refs_dirty {
            return false;
        }
        self.refs_dirty = false;
        if self.refs.texts.is_empty() && !self.has_derived() {
            self.xan = Analysis::default();
            self.has_page_refs = false;
            return false;
        }
        let a = xref::analyse(&self.input.blocks);
        let mut want = a.refs(&self.refs.pages);
        // What the pages hold is settled after the layout; here the pages
        // stay as they were known.
        want.pages = self.refs.pages.clone();
        self.xan = a;
        let stale = self.stale_refs(&want);
        let changed = want != *self.refs;
        if changed {
            self.refs = Rc::new(want);
            from_model::set_refs(self.refs.clone());
        }
        for f in &stale {
            self.rederive_raw(*f);
        }
        self.refs_dirty = false;
        self.has_page_refs = self.any_page_refs();
        !stale.is_empty() || changed
    }

    /// The page (from 0) target `t` is on, by the layout.
    fn page_of(&self, t: &xref::Target) -> Option<usize> {
        let pages = self.pages();
        if let Some(ord) = t.ord {
            for (i, p) in pages.pages.iter().enumerate() {
                if p.images.iter().any(|im| im.para == t.flat && im.ord == ord) {
                    return Some(i);
                }
            }
        }
        skriv_layout::locate(pages, t.flat, t.at).map(|c| c.page)
    }

    /// After a layout: references to a page show the page their target is
    /// on. Returns true if a paragraph changed (the layout is then done
    /// again, up to a few times, by the caller).
    pub(crate) fn settle_pages(&mut self) -> bool {
        if !self.has_page_refs && self.refs.pages.is_empty() {
            return false;
        }
        // Only the targets some reference asks the page of.
        let mut keys: Vec<String> = Vec::new();
        for p in self.input.all_paras() {
            for q in std::iter::once(p)
                .chain(
                    p.images
                        .iter()
                        .filter_map(|i| i.look.boxed.as_ref())
                        .flat_map(|b| b.paras.iter()),
                )
                .chain(p.notes.iter().flat_map(|n| n.paras.iter()))
            {
                for f in &q.xf {
                    if let XKind::Ref {
                        what,
                        target,
                        format,
                    } = &f.kind
                        && format == "page"
                        && let Some(t) = self.xan.find(*what, target)
                    {
                        let key = if t.kind == TKind::Heading {
                            t.bookmark
                                .as_ref()
                                .map_or_else(|| t.key.clone(), |b| format!("bm:{b}"))
                        } else {
                            t.key.clone()
                        };
                        keys.push(key);
                    }
                }
            }
        }
        if keys.is_empty() && self.refs.pages.is_empty() {
            return false;
        }
        let mut pages: HashMap<String, usize> = HashMap::new();
        for key in keys {
            if let Some(t) = self.xan.targets.iter().find(|t| {
                t.key == key
                    || t.bookmark
                        .as_ref()
                        .is_some_and(|b| format!("bm:{b}") == key)
            }) && let Some(pg) = self.page_of(t)
            {
                pages.insert(key, pg);
            }
        }
        if pages == self.refs.pages {
            return false;
        }
        let mut want = self.xan.refs(&pages);
        want.pages = pages;
        let stale = self.stale_refs(&want);
        self.refs = Rc::new(want);
        from_model::set_refs(self.refs.clone());
        for f in &stale {
            self.rederive_raw(*f);
        }
        self.refs_dirty = false;
        true
    }

    /// The targets a reference can point at, in document order, for the
    /// picker.
    pub fn xref_targets(&self) -> Vec<xref::Target> {
        let a = xref::analyse(&self.input.blocks);
        a.targets
    }

    /// What kind a target is, as the picker groups them.
    pub fn xref_group(t: &xref::Target) -> &'static str {
        match t.kind {
            TKind::Seq => match t.category.as_str() {
                "Table" | "Tabel" => "tables",
                _ => "figures",
            },
            TKind::Heading => "headings",
            TKind::Note => "notes",
            TKind::Bookmark => "bookmarks",
        }
    }

    /// Whether `what` and `target` name something that is there.
    pub fn xref_exists(&self, what: XWhat, target: &str) -> bool {
        self.xan.find(what, target).is_some()
    }
}

// ---- what a saved file caches -------------------------------------------

use skriv_model::{
    Block as MBlock, CellChild, Document, Field, Inline, ListChild, Paragraph, Slot, TableChild,
};

fn derived(f: &Field) -> bool {
    matches!(
        f.name.as_str(),
        "text:sequence"
            | "text:sequence-ref"
            | "text:bookmark-ref"
            | "text:reference-ref"
            | "text:note-ref"
    )
}

/// Every paragraph of `blocks`, in document order, those inside frames and
/// notes as well.
fn visit_paras(blocks: &mut [MBlock], f: &mut dyn FnMut(&mut Paragraph)) {
    for b in blocks {
        match b {
            MBlock::Paragraph(p) => visit_para(p, f),
            MBlock::List(l) => {
                for c in &mut l.children {
                    if let ListChild::Item(i) = c {
                        visit_paras(&mut i.blocks, f);
                    }
                }
            }
            MBlock::Section(s) => visit_paras(&mut s.blocks, f),
            MBlock::Table(t) => {
                fn rows(children: &mut [TableChild], f: &mut dyn FnMut(&mut Paragraph)) {
                    for c in children {
                        match c {
                            TableChild::Row(r) => {
                                for cell in &mut r.cells {
                                    if let CellChild::Cell(c) = cell {
                                        visit_paras(&mut c.blocks, f);
                                    }
                                }
                            }
                            TableChild::Group(g) => rows(&mut g.children, f),
                            _ => {}
                        }
                    }
                }
                rows(&mut t.children, f);
            }
            _ => {}
        }
    }
}

fn visit_para(p: &mut Paragraph, f: &mut dyn FnMut(&mut Paragraph)) {
    f(p);
    fn inner(content: &mut [Inline], f: &mut dyn FnMut(&mut Paragraph)) {
        for i in content {
            match i {
                Inline::Frame(fr) => {
                    for c in &mut fr.children {
                        if let skriv_model::FrameChild::TextBox(tb) = c {
                            visit_paras(&mut tb.blocks, f);
                        }
                    }
                }
                Inline::Note(n) => visit_paras(&mut n.body.blocks, f),
                Inline::Span(s) | Inline::Link(s) => inner(&mut s.content, f),
                _ => {}
            }
        }
    }
    inner(&mut p.content, f);
}

/// The derived fields of a paragraph's own text, in the order the layout
/// finds them.
fn own_fields<'a>(content: &'a mut [Inline], out: &mut Vec<&'a mut Field>) {
    for i in content {
        match i {
            Inline::Field(f) if derived(f) => out.push(f),
            Inline::Span(s) | Inline::Link(s) => own_fields(&mut s.content, out),
            _ => {}
        }
    }
}

impl Editor {
    /// Before saving: the text each caption number and reference caches in
    /// the file is what the document shows now, and the document declares
    /// the sequences it uses (`text:sequence-decls`). Returns whether the
    /// declarations changed (their container is then rewritten).
    pub(crate) fn resolve_fields(&self, doc: &mut Document) -> bool {
        let refs = &self.refs;
        let mut names: Vec<String> = Vec::new();
        visit_paras(&mut doc.body, &mut |p: &mut Paragraph| {
            let texts = refs.texts.get(&p.meta.id.0);
            let mut fields = Vec::new();
            own_fields(&mut p.content, &mut fields);
            for (k, f) in fields.into_iter().enumerate() {
                if f.name == "text:sequence"
                    && let Some(n) = f.attrs.get("text:name")
                    && !names.iter().any(|x| x == n)
                {
                    names.push(n.to_owned());
                }
                let Some(skriv_layout::xref::Shown { text: Some(t), .. }) =
                    texts.and_then(|v| v.get(k))
                else {
                    continue;
                };
                let mut cached = String::new();
                for i in &f.display {
                    i.push_plain_text(&mut cached);
                }
                if cached != *t {
                    f.display = vec![Inline::Text(skriv_model::Text::new(t.as_str()))];
                    f.meta.dirty = true;
                }
            }
        });
        if names.is_empty() {
            return false;
        }
        let decl = |n: &str| {
            format!("<text:sequence-decl text:display-outline-level=\"0\" text:name=\"{n}\"/>")
        };
        // The declarations, or a new block of them at the head of the text.
        let pos = doc.body.iter().position(
            |b| matches!(b, MBlock::Opaque(s) if s.name.as_deref() == Some("text:sequence-decls")),
        );
        match pos {
            Some(i) => {
                let MBlock::Opaque(slot) = &mut doc.body[i] else {
                    return false;
                };
                let missing: Vec<&String> = names
                    .iter()
                    .filter(|n| !slot.raw.contains(&format!("text:name=\"{n}\"")))
                    .collect();
                if missing.is_empty() {
                    return false;
                }
                let add: String = missing.iter().map(|n| decl(n)).collect();
                if let Some(at) = slot.raw.rfind("</text:sequence-decls>") {
                    slot.raw.insert_str(at, &add);
                } else if slot.raw.ends_with("/>") {
                    // An empty element: `<text:sequence-decls/>`.
                    slot.raw = format!(
                        "{}>{add}</text:sequence-decls>",
                        slot.raw.trim_end_matches("/>")
                    );
                } else {
                    return false;
                }
                true
            }
            None => {
                let raw: String = names.iter().map(|n| decl(n)).collect();
                let slot = Slot::odf(
                    Some("text:sequence-decls"),
                    format!("<text:sequence-decls>{raw}</text:sequence-decls>"),
                );
                // After tracked changes, if the file has them.
                let at = doc
                    .body
                    .iter()
                    .position(|b| !matches!(b, MBlock::TrackedChanges(_)))
                    .unwrap_or(0);
                doc.body.insert(at, MBlock::Opaque(slot));
                true
            }
        }
    }
}
