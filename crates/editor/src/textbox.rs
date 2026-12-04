// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Text boxes: inserting one at the caret and the numbers the app needs to
//! draw and name them.
//!
//! A text box is a frame (`draw:frame` around a `draw:text-box`) anchored by
//! one inline object character, as a picture is; its paragraphs live in a
//! container of the notes container, under the text box's ID (see
//! `skriv_crdt::codec`), so they are edited, undone and merged like any text.
//! It is placed like a picture (a float `[ht]` by default, the Placering
//! choices, move, resize, delete, the chip) by the same calls: its `ord` is
//! [`skriv_layout::from_model::BOX_ORD`] plus its place among the paragraph's
//! text boxes.

use skriv_crdt::CrdtDoc;
use skriv_crdt::codec;
use skriv_crdt::logical::{LNode, OBJ, Para as LPara, Props};
use skriv_layout::EditHint;
use skriv_layout::from_model::BOX_ORD;
use skriv_layout::input::Snap;
use skriv_model::{
    Block as MBlock, Frame, FrameChild, Inline, NodeId, NodeMeta, Paragraph, PropertySet, Style,
    StyleChild, StyleEntry, TextBox,
};

use super::pictures::Placement;
use super::{Editor, Kind, LOCKED, Outcome, Pos};

/// The automatic graphic style every text box starts with: a thin outline and
/// some room between it and the text.
pub const BOX_STYLE: &str = "skrBox";

/// What a new text box looks like.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxOptions {
    /// Width and height in points; zero takes the default (half the text
    /// width, 72 pt).
    pub width: f32,
    pub height: f32,
    /// How it sits (default a float `[ht]`, as a picture does).
    pub placement: Placement,
    /// Text to start with (empty: one empty paragraph); line breaks make
    /// paragraphs.
    pub text: String,
}

impl Default for BoxOptions {
    fn default() -> Self {
        BoxOptions {
            width: 0.0,
            height: 0.0,
            placement: Placement::Ht,
            text: String::new(),
        }
    }
}

fn box_style_entry() -> StyleEntry {
    let mut attrs = skriv_model::Attrs::default();
    attrs.set("style:name", BOX_STYLE);
    attrs.set("style:family", "graphic");
    let mut gp = skriv_model::Attrs::default();
    for (k, v) in [
        ("fo:border", "0.5pt solid #000000"),
        ("fo:padding", "0.2cm"),
        ("draw:fill", "none"),
        ("style:wrap", "none"),
    ] {
        gp.set(k, v);
    }
    StyleEntry::Style(Style {
        meta: NodeMeta::new(),
        default: false,
        attrs,
        children: vec![StyleChild::Props(PropertySet {
            meta: NodeMeta::new(),
            name: "style:graphic-properties".into(),
            attrs: gp,
            children: Vec::new(),
        })],
    })
}

impl Editor {
    /// Make sure the document has the style new boxes use.
    fn ensure_box_style(&mut self) {
        if self.styles.find("graphic", BOX_STYLE).is_some() {
            return;
        }
        let entry = box_style_entry();
        let key = format!("auto:{:05}", 91_000 + self.styles.content_automatic.len());
        self.crdt.put_style(&key, &codec::style_json(&entry));
        self.styles.content_automatic.push(entry);
        self.styles_added = true;
    }

    /// How many text boxes the document has (the new one is named after it).
    fn box_count(&self) -> usize {
        self.input
            .paras()
            .iter()
            .flat_map(|p| p.images.iter())
            .filter(|i| i.look.boxed.as_ref().is_some_and(|b| b.live))
            .count()
    }

    /// Insert a floating text box at `at` (a paragraph of the body): by
    /// default a float like LaTeX's `[ht]`, as pictures are (in a table or a
    /// list item it goes in the line). Its text is one empty paragraph, or
    /// `opts.text`. One undo step; the caret goes after the anchor.
    pub fn insert_text_box(&mut self, at: Pos, opts: &BoxOptions, now: f64) -> Outcome {
        let Some((pid, map)) = self.body_at(at.0) else {
            return self.refuse(LOCKED);
        };
        self.ensure_box_style();
        let (mw, _) = self.picture_room_pub(at.0);
        let w = if opts.width > 0.0 { opts.width } else { (mw / 2.0).max(72.0) };
        let w = w.clamp(24.0, mw.max(24.0));
        let h = if opts.height > 0.0 { opts.height } else { 72.0 };
        let cm = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
        let n = self.box_count() + 1;
        let mut attrs = skriv_model::Attrs::default();
        attrs.set("draw:name", format!("Tekstboks{n}"));
        attrs.set("text:anchor-type", "as-char");
        attrs.set("svg:width", cm(w));
        attrs.set("svg:height", cm(h));
        attrs.set("draw:z-index", "0");
        attrs.set("draw:style-name", BOX_STYLE);
        attrs.set("skriv:id", NodeId::mint().0);
        let tb_id = NodeId::mint();
        let mut kids = Vec::new();
        let texts: Vec<&str> = if opts.text.is_empty() {
            vec![""]
        } else {
            opts.text.split('\n').collect()
        };
        for t in texts {
            let mut runs = Vec::new();
            if !t.is_empty() {
                runs.push(skriv_crdt::logical::Run {
                    text: t.to_owned(),
                    marks: Default::default(),
                });
            }
            kids.push(LNode::Para(LPara {
                id: NodeId::mint().0,
                props: Props::new(),
                runs,
            }));
        }
        let mut frame = Frame {
            meta: NodeMeta::new(),
            attrs,
            children: vec![FrameChild::TextBox(TextBox {
                meta: NodeMeta {
                    id: tb_id.clone(),
                    ..NodeMeta::new()
                },
                attrs: skriv_model::Attrs::default(),
                blocks: Vec::new(),
            })],
        };
        let placement = if self.floats_allowed_pub(at.0) {
            opts.placement
        } else {
            Placement::Inline
        };
        self.place_frame_sized(&mut frame, placement, (mw, w));
        let json = codec::object_json(&Inline::Frame(frame));
        let body = LNode::Container {
            id: tb_id.0.clone(),
            kind: codec::NOTE_KIND.into(),
            props: Props::new(),
            children: kids,
        };
        self.begin(Kind::Structure, at, now);
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        if !self.crdt.insert_text(&pid, pos, &OBJ.to_string()) {
            return self.refuse("the document refused the text box");
        }
        self.textify(&pid);
        if let Some(lp) = self.crdt.para(&pid) {
            let keys: std::collections::BTreeSet<String> = lp
                .runs
                .iter()
                .flat_map(|r| r.marks.keys().cloned())
                .filter(|k| k != "obj")
                .collect();
            for k in keys {
                self.crdt.mark(&pid, pos, pos + 1, &k, None);
            }
        }
        self.crdt.mark(&pid, pos, pos + 1, "obj", Some(&json));
        self.crdt.add_note(&body);
        self.crdt.commit();
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos + 1));
        self.finish(EditHint::Para(at.0), false, caret)
    }

    /// The flat index of the first paragraph of text box `ord` of paragraph
    /// `flat`, if the store holds its text.
    pub fn box_first_flat(&self, flat: usize, ord: usize) -> Option<usize> {
        let base = self.input.body_len() + self.input.note_paras().len();
        self.input
            .box_paras()
            .iter()
            .position(|t| t.0 == flat && t.1 == ord && t.2 == 0)
            .map(|i| base + i)
    }

    /// Whether `ord` names a text box (see `BOX_ORD`).
    pub fn is_box_ord(ord: usize) -> bool {
        ord >= BOX_ORD && ord < BOX_ORD * 2
    }

    /// The layout `para` of flat paragraph `flat`: its flat index, or for a
    /// text box's paragraph the number its lines carry.
    pub fn layout_para(&self, flat: usize) -> usize {
        let base = self.input.body_len() + self.input.note_paras().len();
        if flat >= base && flat < self.input.hf_base() {
            skriv_layout::box_para(flat - base)
        } else {
            flat
        }
    }

    /// The flat index of a layout `para` ([`Editor::layout_para`] the other
    /// way); text box lines have one, everything else is its own.
    pub fn flat_of_layout(&self, para: usize) -> usize {
        match skriv_layout::box_ord(para) {
            Some(k) => self.input.body_len() + self.input.note_paras().len() + k,
            None => para,
        }
    }

    /// The text boxes of the body, for the app's tree and the reading order:
    /// `(flat of the anchoring paragraph, ord, flat of the first paragraph,
    /// paragraphs)`.
    pub fn text_boxes(&self) -> Vec<(usize, usize, usize, usize)> {
        let base = self.input.body_len() + self.input.note_paras().len();
        let mut out: Vec<(usize, usize, usize, usize)> = Vec::new();
        for (i, (f, ord, j, _)) in self.input.box_paras().into_iter().enumerate() {
            if j == 0 {
                out.push((f, ord, base + i, 1));
            } else if let Some(l) = out.last_mut() {
                l.3 += 1;
            }
        }
        out
    }

    /// The blocks a text box holds, for the clipboard: its paragraphs'
    /// text, one per line.
    pub fn box_text(&self, flat: usize, ord: usize) -> Option<String> {
        let first = self.box_first_flat(flat, ord)?;
        let paras = self.input.all_paras();
        let n = self
            .input
            .box_paras()
            .iter()
            .filter(|t| t.0 == flat && t.1 == ord)
            .count();
        Some(
            (first..first + n)
                .filter_map(|f| paras.get(f).map(|p| p.text.as_str()))
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }
}

#[allow(dead_code)]
fn _unused(_: &MBlock, _: &Paragraph) {}
