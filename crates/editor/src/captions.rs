// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Captions ("Billedtekst…") and cross-references ("Henvisning…").
//!
//! A caption is a paragraph with a `text:sequence` field: "Figur 3: tekst".
//! Its number is derived (see `skriv_layout::xref`), so two people adding
//! captions at once agree on the numbers whatever order the edits arrive in.
//!
//! * A picture gets LibreOffice's form: an outer frame holding a text box
//!   with the picture (a character) and the caption paragraph. The caption's
//!   text lives in the store like a text box's, the picture rides in the
//!   frame (see `skriv_crdt::codec`). The frame keeps the picture's placement
//!   (a float, a wrap mode), so the picture and its caption are one float.
//! * A text box gets the caption as a paragraph of its own text.
//! * A table gets a paragraph above or below it, in the body.
//!
//! A reference is a field (`text:sequence-ref`, `text:bookmark-ref`,
//! `text:note-ref`) that names its target; a heading is named by a bookmark
//! round its text, put there when the first reference to it is made.

use skriv_crdt::CrdtDoc;
use skriv_crdt::codec;
use skriv_crdt::logical::{LNode, OBJ, Para as LPara, Props, Run};
use skriv_layout::EditHint;
use skriv_layout::from_model::{BOX_ORD, CAPTION_ORD};
use skriv_layout::input::{Snap, XKind, XWhat};
use skriv_layout::xref::{self, TKind};
use skriv_model::{
    Attrs, Field, FieldKind, Frame, FrameChild, Inline, Mark, MarkKind, NodeId, NodeMeta, Slot,
    Style, StyleChild, StyleEntry, Text, TextBox,
};

use super::pictures::placement_of;
use super::{Editor, Kind, LOCKED, Outcome, Pos};

/// What a new caption looks like.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptionOptions {
    /// The word before the number ("Figur", "Tabel", "Illustration").
    pub label: String,
    /// The caption goes above the picture, box or table (the default for a
    /// table); below it otherwise.
    pub above: bool,
    /// The text after the number's colon.
    pub text: String,
}

impl CaptionOptions {
    pub fn figure() -> Self {
        CaptionOptions {
            label: "Figur".into(),
            above: false,
            text: String::new(),
        }
    }

    pub fn table() -> Self {
        CaptionOptions {
            label: "Tabel".into(),
            above: true,
            text: String::new(),
        }
    }
}

/// The name of the sequence a label counts: LibreOffice's "Figure" and
/// "Table" for the two everybody uses, else the label itself.
pub fn sequence_name(label: &str) -> String {
    match label.trim().to_lowercase().as_str() {
        "figur" | "figure" => "Figure".into(),
        "tabel" | "table" => "Table".into(),
        _ => label.trim().to_owned(),
    }
}

/// The paragraph style captions use.
pub const CAPTION_STYLE: &str = "Caption";

fn unique(prefix: &str) -> String {
    let id = NodeId::mint().0;
    let tail: String = id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .rev()
        .take(8)
        .collect();
    format!("{prefix}{tail}")
}

/// A `text:sequence` field of sequence `name`, caching `shown`.
pub fn sequence_field(name: &str, shown: &str) -> Field {
    let mut attrs = Attrs::default();
    attrs.set("text:ref-name", unique(&format!("ref{name}")));
    attrs.set("text:name", name);
    attrs.set("text:formula", format!("ooow:{name}+1"));
    attrs.set("style:num-format", "1");
    Field {
        meta: NodeMeta::new(),
        name: "text:sequence".into(),
        kind: FieldKind::Sequence,
        attrs,
        display: vec![Inline::Text(Text::new(shown))],
    }
}

/// A reference to `target` (the target's name in the file) of kind `what`,
/// shown as `format`, caching `shown`.
pub fn reference_field(
    what: XWhat,
    target: &str,
    format: &str,
    shown: &str,
    endnote: bool,
) -> Field {
    let mut attrs = Attrs::default();
    let name = match what {
        XWhat::Seq => "text:sequence-ref",
        XWhat::Bookmark => "text:bookmark-ref",
        XWhat::Note => {
            attrs.set(
                "text:note-class",
                if endnote { "endnote" } else { "footnote" },
            );
            "text:note-ref"
        }
    };
    attrs.set("text:reference-format", format);
    attrs.set("text:ref-name", target);
    Field {
        meta: NodeMeta::new(),
        name: name.into(),
        kind: FieldKind::Reference,
        attrs,
        display: vec![Inline::Text(Text::new(shown))],
    }
}

/// What a reference field points at, by its element.
pub(crate) fn xwhat_of(f: &Field) -> Option<XWhat> {
    match f.name.as_str() {
        "text:sequence-ref" => Some(XWhat::Seq),
        "text:bookmark-ref" => Some(XWhat::Bookmark),
        "text:note-ref" => Some(XWhat::Note),
        _ => None,
    }
}

fn obj_run(i: &Inline) -> Run {
    let mut marks = std::collections::BTreeMap::new();
    marks.insert("obj".to_owned(), codec::object_json(i));
    Run {
        text: OBJ.to_string(),
        marks,
    }
}

fn plain_run(t: &str) -> Run {
    Run {
        text: t.to_owned(),
        marks: Default::default(),
    }
}

/// The runs of a caption paragraph: "Figur ", the number, ": text".
fn caption_runs(opts: &CaptionOptions, seq: &Field) -> Vec<Run> {
    let mut runs = vec![
        plain_run(&format!("{} ", opts.label.trim())),
        obj_run(&Inline::Field(seq.clone())),
    ];
    runs.push(plain_run(&format!(": {}", opts.text)));
    runs
}

fn style_entry(name: &str, display: &str, parent: Option<&str>) -> StyleEntry {
    let mut a = Attrs::default();
    a.set("style:name", name);
    a.set("style:display-name", display);
    a.set("style:family", "paragraph");
    if let Some(p) = parent {
        a.set("style:parent-style-name", p);
    }
    a.set("style:class", "extra");
    let mut pp = Attrs::default();
    pp.set("fo:margin-top", "0.2cm");
    pp.set("fo:margin-bottom", "0.2cm");
    let mut tp = Attrs::default();
    tp.set("fo:font-size", "10pt");
    tp.set("fo:font-style", "italic");
    tp.set("style:font-style-asian", "italic");
    tp.set("style:font-style-complex", "italic");
    StyleEntry::Style(Style {
        meta: NodeMeta::new(),
        default: false,
        attrs: a,
        children: vec![
            StyleChild::Props(skriv_model::PropertySet {
                meta: NodeMeta::new(),
                name: "style:paragraph-properties".into(),
                attrs: pp,
                children: Vec::new(),
            }),
            StyleChild::Props(skriv_model::PropertySet {
                meta: NodeMeta::new(),
                name: "style:text-properties".into(),
                attrs: tp,
                children: Vec::new(),
            }),
        ],
    })
}

impl Editor {
    /// The paragraph style a new caption gets: the document's own caption
    /// style (LibreOffice's "Caption" or "Illustration" or "Table" ones, Word's
    /// "Caption"), else a new "Caption" ("Billedtekst").
    fn ensure_caption_style(&mut self, label: &str) -> String {
        let seq = sequence_name(label);
        let wanted = match seq.as_str() {
            "Table" => ["Caption", "Table", "Tabel"],
            _ => ["Caption", "Illustration", "Figure"],
        };
        for n in wanted {
            if self.styles.find("paragraph", n).is_some() {
                return n.to_owned();
            }
        }
        let parent = self
            .styles
            .find("paragraph", "Standard")
            .is_some()
            .then_some("Standard");
        let entry = style_entry(CAPTION_STYLE, "Billedtekst", parent);
        let key = format!("named:{:05}", 90_000 + self.styles.named.len());
        self.crdt.put_style(&key, &codec::style_json(&entry));
        self.styles.named.push(entry);
        self.named_added = true;
        CAPTION_STYLE.to_owned()
    }

    /// The flat index of the paragraph with id `id`.
    pub(crate) fn flat_of_id(&self, id: &str) -> Option<usize> {
        self.input.all_paras().iter().position(|p| p.id == id)
    }

    /// What `Billedtekst…` offers for picture, box or table `ord` at `flat`:
    /// the label and whether the caption goes above, or None when it has one
    /// (or cannot have one).
    pub fn caption_defaults(&self, flat: usize, ord: Option<usize>) -> Option<CaptionOptions> {
        match ord {
            Some(o) if o >= CAPTION_ORD => None,
            Some(o) if Self::is_box_ord(o) => {
                // A text box, or a captioned picture (which has its caption).
                let im = self
                    .input
                    .paras()
                    .get(flat)?
                    .images
                    .iter()
                    .find(|i| i.ord == o)?;
                let b = im.look.boxed.as_ref()?;
                (b.pic.is_none() && !self.box_captioned(flat, o)).then(CaptionOptions::figure)
            }
            Some(_) => Some(CaptionOptions::figure()),
            None => {
                if !self.in_table(flat) {
                    return None;
                }
                (!self.table_captioned(flat)).then(CaptionOptions::table)
            }
        }
    }

    fn box_captioned(&self, flat: usize, ord: usize) -> bool {
        self.input.box_paras().iter().any(|(f, o, _, p)| {
            *f == flat && *o == ord && p.xf.iter().any(|x| matches!(x.kind, XKind::Seq { .. }))
        })
    }

    /// Whether the table holding paragraph `flat` has a caption paragraph
    /// next to it.
    fn table_captioned(&self, flat: usize) -> bool {
        let Some((pid, _)) = self.body_at(flat) else {
            return false;
        };
        let l = self.crdt.read();
        let Some(top) = super::tables::top_level_of(&l, &pid) else {
            return false;
        };
        let Some(i) = l.body.iter().position(|n| n.id() == top) else {
            return false;
        };
        let seq = |n: Option<&LNode>| {
            match n {
            Some(LNode::Para(p)) => p.runs.iter().any(|r| {
                r.marks.get("obj").is_some_and(|j| {
                    matches!(codec::parse_object(j), Some(Inline::Field(f)) if f.kind == FieldKind::Sequence)
                })
            }),
            _ => false,
        }
        };
        seq(i.checked_sub(1).and_then(|k| l.body.get(k))) || seq(l.body.get(i + 1))
    }

    /// Give picture, text box or table a caption (see the module). `ord` names
    /// the picture or box in paragraph `flat`; `None` means the table the
    /// paragraph `flat` is in. One undo step; the caret goes to the end of the
    /// new caption's text.
    pub fn add_caption(
        &mut self,
        flat: usize,
        ord: Option<usize>,
        opts: &CaptionOptions,
        now: f64,
    ) -> Outcome {
        if opts.label.trim().is_empty() {
            return self.refuse("a caption needs a label");
        }
        match ord {
            Some(o) if o >= CAPTION_ORD && !Self::is_box_ord(o) => {
                self.refuse("a picture with a caption from a file keeps its own")
            }
            Some(o) if Self::is_box_ord(o) => self.caption_box(flat, o, opts, now),
            Some(o) => self.caption_picture(flat, o, opts, now),
            None => self.caption_table(flat, opts, now),
        }
    }

    fn caption_picture(
        &mut self,
        flat: usize,
        ord: usize,
        opts: &CaptionOptions,
        now: f64,
    ) -> Outcome {
        let Some((pid, _)) = self.body_at(flat) else {
            return self.refuse(LOCKED);
        };
        let Some((pos, pic)) = self.picture_object(&pid, ord) else {
            return self.refuse("no such picture");
        };
        let style = self.ensure_caption_style(&opts.label);
        let name = sequence_name(&opts.label);
        let seq = sequence_field(&name, "1");
        let n = self
            .input
            .paras()
            .iter()
            .flat_map(|p| p.images.iter())
            .count()
            + 1;
        // The picture goes inside, as a character; the outer frame is where
        // the picture was, as wide as it is.
        let mut inner = pic.clone();
        for k in [
            "skriv:float",
            "skriv:wrap",
            "skriv:id",
            "svg:x",
            "svg:y",
            "text:anchor-page-number",
            "draw:style-name",
        ] {
            inner.attrs.remove(k);
        }
        inner.attrs.set("text:anchor-type", "as-char");
        inner.attrs.set("draw:z-index", "0");
        let mut outer_attrs = pic.attrs.clone();
        outer_attrs.set("draw:name", format!("Frame{n}"));
        outer_attrs.remove("svg:height");
        outer_attrs.set("fo:min-height", "0.5cm");
        let tb_id = NodeId::mint();
        let outer = Frame {
            meta: NodeMeta::new(),
            attrs: outer_attrs,
            children: vec![FrameChild::TextBox(TextBox {
                meta: NodeMeta {
                    id: tb_id.clone(),
                    ..NodeMeta::new()
                },
                attrs: Attrs::default(),
                blocks: vec![codec::caption_stub(
                    NodeMeta::new(),
                    Inline::Frame(inner),
                    opts.above,
                )],
            })],
        };
        let json = codec::object_json(&Inline::Frame(outer));
        let cap_id = NodeId::mint().0;
        let mut props = Props::new();
        props.insert("@style".into(), style);
        let body = LNode::Container {
            id: tb_id.0.clone(),
            kind: codec::NOTE_KIND.into(),
            props: Props::new(),
            children: vec![LNode::Para(LPara {
                id: cap_id.clone(),
                props,
                runs: caption_runs(opts, &seq),
            })],
        };
        let at = self.caret;
        self.begin(Kind::Structure, at, now);
        self.crdt.mark(&pid, pos, pos + 1, "obj", Some(&json));
        self.crdt.add_note(&body);
        self.crdt.commit();
        self.rederive(flat);
        self.finish_caption(&cap_id, flat, at)
    }

    /// Put the caret at the end of caption paragraph `id` and finish.
    fn finish_caption(&mut self, id: &str, flat: usize, fallback: Pos) -> Outcome {
        let hint = EditHint::Full;
        let out = self.finish(hint, true, fallback);
        let Some(f) = self.flat_of_id(id) else {
            return out;
        };
        let end = self.para_len(f);
        self.caret = (f, end);
        let _ = flat;
        Outcome {
            caret: (f, end),
            ..out
        }
    }

    fn caption_box(&mut self, flat: usize, ord: usize, opts: &CaptionOptions, now: f64) -> Outcome {
        let Some(first) = self.box_first_flat(flat, ord) else {
            return self.refuse("that box cannot have a caption");
        };
        if self.box_captioned(flat, ord) {
            return self.refuse("it has a caption already");
        }
        let style = self.ensure_caption_style(&opts.label);
        let name = sequence_name(&opts.label);
        let seq = sequence_field(&name, "1");
        let ids: Vec<String> = self
            .input
            .box_paras()
            .iter()
            .filter(|t| t.0 == flat && t.1 == ord)
            .map(|t| t.3.id.clone())
            .collect();
        let _ = first;
        let (Some(first_id), Some(last_id)) = (ids.first().cloned(), ids.last().cloned()) else {
            return self.refuse("that box cannot have a caption");
        };
        let at = self.caret;
        self.begin(Kind::Structure, at, now);
        let cap_id = if opts.above {
            // Split in front of the first paragraph: the first one is left
            // empty to hold the caption, and the text moves to the new one.
            let new_id = NodeId::mint().0;
            if !self.crdt.split_para(&first_id, 0, &new_id) {
                self.end_group();
                return self.refuse(LOCKED);
            }
            first_id
        } else {
            let id = NodeId::mint().0;
            let ok = self.crdt.insert_para_after(
                &last_id,
                &LPara {
                    id: id.clone(),
                    props: Props::new(),
                    runs: Vec::new(),
                },
            );
            if !ok {
                self.end_group();
                return self.refuse(LOCKED);
            }
            id
        };
        self.fill_caption_para(&cap_id, &style, opts, &seq);
        self.crdt.commit();
        self.rederive(flat);
        self.finish_caption(&cap_id, flat, at)
    }

    /// Write the caption's runs and style into the (empty) paragraph `id`.
    fn fill_caption_para(&mut self, id: &str, style: &str, opts: &CaptionOptions, seq: &Field) {
        self.crdt.set_para_prop(id, "@style", Some(style));
        self.crdt.set_para_prop(id, "@h", None);
        self.crdt.set_para_prop(id, "text:outline-level", None);
        let mut pos = 0;
        for r in caption_runs(opts, seq) {
            let n = r.text.chars().count();
            self.crdt.insert_text(id, pos, &r.text);
            // Whatever the neighbours' marks were, the new text has none but its own.
            if let Some(lp) = self.crdt.para(id) {
                let keys: std::collections::BTreeSet<String> = lp
                    .runs
                    .iter()
                    .flat_map(|x| x.marks.keys().cloned())
                    .collect();
                for k in keys {
                    self.crdt.mark(id, pos, pos + n, &k, None);
                }
            }
            for (k, v) in &r.marks {
                self.crdt.mark(id, pos, pos + n, k, Some(v));
            }
            pos += n;
        }
    }

    fn caption_table(&mut self, flat: usize, opts: &CaptionOptions, now: f64) -> Outcome {
        if !self.in_table(flat) {
            return self.refuse("not in a table");
        }
        let Some((pid, _)) = self.body_at(flat) else {
            return self.refuse(LOCKED);
        };
        let l = self.crdt.read();
        let Some(top) = super::tables::top_level_of(&l, &pid) else {
            return self.refuse(LOCKED);
        };
        let Some(i) = l.body.iter().position(|n| n.id() == top) else {
            return self.refuse(LOCKED);
        };
        let after = if opts.above {
            match i.checked_sub(1).and_then(|k| l.body.get(k)) {
                Some(n) => n.id().to_owned(),
                None => {
                    return self.refuse(
                        "the table is first in the document: put a paragraph before it first",
                    );
                }
            }
        } else {
            top
        };
        let style = self.ensure_caption_style(&opts.label);
        let name = sequence_name(&opts.label);
        let seq = sequence_field(&name, "1");
        let id = NodeId::mint().0;
        let mut props = Props::new();
        props.insert("@style".into(), style);
        // Above a table the caption stays with it.
        if opts.above {
            props.insert("fo:keep-with-next".into(), "always".into());
        }
        let para = LPara {
            id: id.clone(),
            props,
            runs: caption_runs(opts, &seq),
        };
        let at = self.caret;
        self.begin(Kind::Structure, at, now);
        if !self.crdt.insert_after(&after, &LNode::Para(para)) {
            self.end_group();
            return self.refuse(LOCKED);
        }
        let hint = self.sync();
        let _ = hint;
        self.finish_caption(&id, flat, at)
    }

    // ---- references ---------------------------------------------------

    /// A bookmark round the text of heading `pid`, made if it has none.
    /// Returns its name.
    fn ensure_heading_bookmark(&mut self, pid: &str, existing: Option<&str>) -> Option<String> {
        if let Some(n) = existing {
            return Some(n.to_owned());
        }
        let len = self.crdt.para_len(pid)?;
        let digits: String = NodeId::mint()
            .0
            .chars()
            .filter(char::is_ascii_digit)
            .take(9)
            .collect();
        let name = format!("_Ref{digits:0>9}");
        let mk = |kind: MarkKind| {
            Inline::Bookmark(Mark {
                meta: NodeMeta::new(),
                name: match kind {
                    MarkKind::Start => "text:bookmark-start",
                    MarkKind::End => "text:bookmark-end",
                    MarkKind::Point => "text:bookmark",
                }
                .into(),
                kind,
                attrs: Attrs::from([("text:name", name.as_str())]),
            })
        };
        // The end first, so the start's position does not move it.
        for (pos, kind) in [(len, MarkKind::End), (0, MarkKind::Start)] {
            self.crdt.insert_text(pid, pos, &OBJ.to_string());
            if let Some(lp) = self.crdt.para(pid) {
                let keys: std::collections::BTreeSet<String> = lp
                    .runs
                    .iter()
                    .flat_map(|r| r.marks.keys().cloned())
                    .filter(|k| k != "obj")
                    .collect();
                for k in keys {
                    self.crdt.mark(pid, pos, pos + 1, &k, None);
                }
            }
            self.crdt.mark(
                pid,
                pos,
                pos + 1,
                "obj",
                Some(&codec::object_json(&mk(kind))),
            );
        }
        Some(name)
    }

    /// Put a reference to the target `key` (a [`xref::Target::key`]) at `at`,
    /// shown as `format` ("category-and-value", "value", "page", "direction",
    /// "text", "number"). For `with_word`, the word "side " goes before a page
    /// number. One undo step; the caret goes after it.
    pub fn insert_reference(
        &mut self,
        at: Pos,
        key: &str,
        format: &str,
        with_word: bool,
        now: f64,
    ) -> Outcome {
        let Some((pid, map)) = self.para_at(at.0) else {
            return self.refuse(LOCKED);
        };
        if self.locked.contains(&pid) {
            return self.refuse(LOCKED);
        }
        let targets = xref::analyse(&self.input.blocks).targets;
        let Some(t) = targets.iter().find(|t| t.key == key) else {
            return self.refuse("the target is gone");
        };
        let t = t.clone();
        self.begin(Kind::Structure, at, now);
        let (what, name) = match t.kind {
            TKind::Seq => (XWhat::Seq, t.ref_name.clone()),
            TKind::Note => (XWhat::Note, t.ref_name.clone()),
            TKind::Bookmark => (XWhat::Bookmark, t.ref_name.clone()),
            TKind::Heading => {
                let Some(bm) = self.ensure_heading_bookmark(&t.para, t.bookmark.as_deref()) else {
                    self.end_group();
                    return self.refuse("the heading is gone");
                };
                (XWhat::Bookmark, bm)
            }
        };
        // The bookmark may have been put in the paragraph the caret is in.
        let at_off =
            if t.para == pid && t.kind == TKind::Heading && t.bookmark.is_none() && at.1 > 0 {
                at.1 + 1
            } else {
                at.1
            };
        let endnote = t.category == "Endnote";
        let field = reference_field(what, &name, format, "…", endnote);
        let mut pos = map.to_pos(at_off.min(self.para_len(at.0)), true, Snap::After);
        // The map is of the paragraph as it was: a bookmark put in front of
        // the caret moved it one place along.
        if t.para == pid && t.kind == TKind::Heading && t.bookmark.is_none() {
            pos += 1;
        }
        let mut pieces: Vec<Run> = Vec::new();
        if with_word && format == "page" {
            pieces.push(plain_run("side "));
        }
        pieces.push(obj_run(&Inline::Field(field)));
        for r in pieces {
            let n = r.text.chars().count();
            if !self.crdt.insert_text(&pid, pos, &r.text) {
                self.end_group();
                return self.refuse("the document refused the reference");
            }
            if let Some(lp) = self.crdt.para(&pid) {
                let keys: std::collections::BTreeSet<String> = lp
                    .runs
                    .iter()
                    .flat_map(|x| x.marks.keys().cloned())
                    .filter(|k| k != "obj")
                    .collect();
                for k in keys {
                    self.crdt.mark(&pid, pos, pos + n, &k, None);
                }
            }
            for (k, v) in &r.marks {
                self.crdt.mark(&pid, pos, pos + n, k, Some(v));
            }
            pos += n;
        }
        self.crdt.commit();
        if t.para != pid
            && let Some(hf) = self.flat_of_id(&t.para)
        {
            self.rederive(hf);
        }
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos));
        self.finish(EditHint::Full, true, caret)
    }

    /// The references whose target is gone: `(flat, offset, text)`.
    pub fn broken_references(&self) -> Vec<(usize, usize, String)> {
        let a = xref::analyse(&self.input.blocks);
        let mut out = Vec::new();
        for (flat, p) in self.input.all_paras().into_iter().enumerate() {
            for f in &p.xf {
                if let XKind::Ref { what, target, .. } = &f.kind
                    && a.find(*what, target).is_none()
                {
                    out.push((flat, f.at, p.text.chars().skip(f.at).take(f.len).collect()));
                }
            }
        }
        out
    }

    /// The reference at `(flat, offset)` (the caret in or at it), if there is
    /// one: where its target is, as `(flat, offset)`; None when it is broken.
    /// The outer `Option` says whether a reference is there at all.
    pub fn reference_target(&self, flat: usize, offset: usize) -> Option<Option<Pos>> {
        let p = *self.input.all_paras().get(flat)?;
        let f = p.xf.iter().find(|f| {
            matches!(f.kind, XKind::Ref { .. }) && offset >= f.at && offset <= f.at + f.len.max(1)
        })?;
        let XKind::Ref { what, target, .. } = &f.kind else {
            return None;
        };
        let a = xref::analyse(&self.input.blocks);
        let Some(t) = a.find(*what, target) else {
            return Some(None);
        };
        // A caption in a box: the box's own paragraph; a heading: its first.
        let pos = match self.flat_of_id(&t.para) {
            Some(f) => {
                let off = match t.kind {
                    TKind::Seq | TKind::Heading => 0,
                    _ => t.at,
                };
                // Past a caption's label, on its number: the start of the line.
                (f, off.min(self.para_len(f)))
            }
            None => (t.flat, t.at),
        };
        Some(Some(pos))
    }

    /// The text of the reference at `(flat, offset)` for the clipboard
    /// token `%ref{…}`.
    pub fn reference_token(&self, flat: usize, offset: usize) -> Option<String> {
        let p = *self.input.all_paras().get(flat)?;
        let f = p.xf.iter().find(|f| {
            matches!(f.kind, XKind::Ref { .. }) && offset >= f.at && offset < f.at + f.len.max(1)
        })?;
        let shown: String = p.text.chars().skip(f.at).take(f.len).collect();
        Some(format!("%ref{{{shown}}}"))
    }

    /// Paste of a `%ref{label}` token at `at`: where the label names one
    /// target (its "Figur 3", its number or its heading text) a reference to
    /// it is made; with none, or several, nothing is done and the caller
    /// pastes the text.
    pub fn paste_reference_token(&mut self, at: Pos, label: &str, now: f64) -> Option<Outcome> {
        let label = label.trim();
        let targets = xref::analyse(&self.input.blocks).targets;
        let matches: Vec<&xref::Target> = targets
            .iter()
            .filter(|t| match t.kind {
                TKind::Seq => t.label == label,
                TKind::Heading => t.text == label || (!t.number.is_empty() && t.number == label),
                TKind::Note => t.number == label,
                TKind::Bookmark => false,
            })
            .collect();
        let [t] = matches.as_slice() else {
            return None;
        };
        let key = t.key.clone();
        let format = match t.kind {
            TKind::Seq => "category-and-value",
            TKind::Heading if t.text == label => "text",
            _ => "value",
        };
        Some(self.insert_reference(at, &key, format, false, now))
    }

    /// For `placement_of`: whether this picture frame is placed by skriv (so
    /// the caption's outer frame keeps that).
    #[allow(dead_code)]
    fn placed_by_skriv(f: &Frame) -> bool {
        placement_of(f).is_some()
    }

    #[allow(dead_code)]
    fn slot_marker(_: &Slot) {}
}

#[allow(dead_code)]
const _BOX: usize = BOX_ORD;
