// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Page setup, headers and footers.
//!
//! A page style is a master page (`style:master-page`) and the page layout
//! it names (`style:page-layout`). **Layout properties** the person changes
//! (paper size, orientation, margins) are entries of the CRDT's style map,
//! `playout:<layout name>`: a JSON object of ODF attributes (null: taken
//! away), so the change is one undo step, merges with other changes and
//! survives a snapshot. The editor applies them to the master pages it read
//! ([`Editor::refresh_masters`]); the writer puts them in the layout's
//! `style:page-layout-properties` and leaves the rest of `styles.xml` alone.
//!
//! **Headers and footers** are paragraphs in a top-level `masters`
//! container, one `hf` container per slot of a master page (`header`,
//! `header-left`, `header-first`, `footer`, …), like the notes' bodies (see
//! `notes.rs`): their flat indices follow the body's and the notes' (see
//! `skriv_layout::input::Doc::hf_paras`), so typing, Enter, formatting,
//! paste, undo and redo work in them through the body's code. A slot that
//! is not all paragraphs (a table) stays in the file untouched and isn't
//! editable. A slot taken away has the container's `@removed` property; one
//! that is hidden has `@display` "0". Only a slot someone edited is written
//! back (in place of its element); the others are the file's bytes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use skriv_crdt::codec;
use skriv_crdt::logical::{LNode, Para, Props};
use skriv_layout::from_model;
use skriv_model::{Field, FieldKind, HeaderFooter, Inline, NodeId, NodeMeta, StyleEntry, Text};

use super::{Editor, Kind, Outcome, Pos};

/// Points in a centimetre.
const CM: f32 = 72.0 / 2.54;

/// The page setup of one page style, in centimetres, for the dialog.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PageSetup {
    /// The page style (master page): its name in the file and what people
    /// call it.
    pub style: String,
    pub name: String,
    /// The document's pages all have this page style: the setup is the
    /// whole document's.
    pub whole: bool,
    /// The page as it is (width and height already follow the orientation).
    pub width: f64,
    pub height: f64,
    pub landscape: bool,
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
    /// A header and a footer are on.
    pub header: bool,
    pub footer: bool,
    /// The first page has a header and footer of its own.
    pub first_different: bool,
    /// The header (footer) is in the file as something this editor can't
    /// edit (a table in it): it can't be switched on or off.
    #[serde(default)]
    pub locked: bool,
}

fn cm(points: f32) -> f64 {
    ((f64::from(points) / f64::from(CM)) * 1000.0).round() / 1000.0
}

fn cm_attr(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s}cm")
}

impl Editor {
    // ------------------------------------------------------ master pages

    /// Derive the master pages from what the file had and the CRDT holds
    /// now: the page layouts' edited properties, and the headers and
    /// footers' paragraphs.
    pub(crate) fn refresh_masters(&mut self) {
        let mut masters = self.masters_src.clone();
        for (name, json) in self.crdt.styles_with(codec::LAYOUT_KEY) {
            let Ok(edits) = serde_json::from_str::<BTreeMap<String, Option<String>>>(&json) else {
                continue;
            };
            for m in masters
                .iter_mut()
                .filter(|m| m.layout_name.as_deref() == Some(name.as_str()))
            {
                let Some(l) = &mut m.layout else { continue };
                for (k, v) in &edits {
                    match v {
                        Some(v) => l.attrs.set(k, v.clone()),
                        None => {
                            l.attrs.remove(k);
                        }
                    }
                }
            }
        }
        for (_, props, kids) in self.crdt.hf_containers() {
            let (Some(name), Some(slot)) = (props.get("@master"), props.get("@slot")) else {
                continue;
            };
            let Some(m) = masters.iter_mut().find(|m| &m.name == name) else {
                continue;
            };
            let target = match slot.as_str() {
                "header" => &mut m.header,
                "header-left" => &mut m.header_left,
                "header-first" => &mut m.header_first,
                "footer" => &mut m.footer,
                "footer-left" => &mut m.footer_left,
                "footer-first" => &mut m.footer_first,
                _ => continue,
            };
            if props.get("@removed").is_some_and(|v| v == "1") {
                *target = None;
                continue;
            }
            let (blocks, created) = self.exporter.nodes(&kids, &self.base, &|_| None);
            self.styles.content_automatic.extend(created);
            *target = Some(HeaderFooter {
                display: props.get("@display").is_none_or(|v| v != "0"),
                blocks,
            });
        }
        self.masters = masters;
    }

    /// The page formats (and with them every header and footer paragraph)
    /// derived again from the CRDT, after an edit in a header or footer.
    pub(crate) fn refresh_hf(&mut self) {
        self.refresh_masters();
        let (shell, omitted) = from_model::shell(&self.styles, &self.masters);
        self.input.formats = shell.formats;
        self.input.page = shell.page;
        self.input.first_format = shell.first_format;
        self.shell_omitted = omitted;
        self.sum_omitted();
        self.lock_hf();
        self.images_dirty = true;
        self.refs_dirty = true;
        self.boxes_dirty = true;
    }

    /// Header and footer paragraphs the CRDT doesn't hold (a slot with a
    /// table in it) are locked like the body's opaque ones.
    pub(crate) fn lock_hf(&mut self) {
        for p in self.input.hf_paras() {
            if p.hidden || self.crdt.para_len(&p.id).is_none() {
                self.locked.insert(p.id.clone());
            }
        }
    }

    /// The name of the page style page `page` (from 0) has, once laid out.
    pub fn page_style(&self, page: usize) -> Option<String> {
        let f = self.engine.page_format_of(page)?;
        self.masters.get(f).map(|m| m.name.clone())
    }

    /// The page styles the document's pages use, in the order they first
    /// appear.
    pub fn used_page_styles(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in 0..self.pages().pages.len() {
            if let Some(n) = self.page_style(p)
                && !out.contains(&n)
            {
                out.push(n);
            }
        }
        out
    }

    // ------------------------------------------------------------ setup

    /// The page setup of page style `style`, for the dialog.
    pub fn page_setup(&self, style: &str) -> Option<PageSetup> {
        let m = self.masters.iter().find(|m| m.name == style)?;
        let l = m.layout.as_ref()?;
        let len = |n: &str| l.attrs.get(n).and_then(from_model::length);
        let (mut w, mut h) = (len("fo:page-width"), len("fo:page-height"));
        if w.is_none() || h.is_none() {
            // A4, as the layout takes it.
            (w, h) = (Some(595.28), Some(841.89));
        }
        let (w, h) = (w.unwrap_or(0.0), h.unwrap_or(0.0));
        let all = len("fo:margin");
        let side = |n: &str| len(&format!("fo:margin-{n}")).or(all).unwrap_or(0.0);
        let on = |a: &Option<HeaderFooter>| a.as_ref().is_some_and(|x| x.display);
        let editable = |a: &Option<HeaderFooter>| {
            a.as_ref().is_none_or(|x| {
                x.blocks
                    .iter()
                    .any(|b| matches!(b, skriv_model::Block::Paragraph(_)))
            })
        };
        let used = self.used_page_styles();
        Some(PageSetup {
            style: m.name.clone(),
            name: m.display_name.clone().unwrap_or_else(|| m.name.clone()),
            whole: self.masters.len() == 1 || (used.len() <= 1 && used.first() == Some(&m.name)),
            width: cm(w),
            height: cm(h),
            landscape: l.attrs.get("style:print-orientation") == Some("landscape") || w > h,
            top: cm(side("top")),
            bottom: cm(side("bottom")),
            left: cm(side("left")),
            right: cm(side("right")),
            header: on(&m.header),
            footer: on(&m.footer),
            first_different: m.header_first.is_some() || m.footer_first.is_some(),
            locked: !editable(&m.header) || !editable(&m.footer),
        })
    }

    /// Set the page setup of page style `style` (paper, orientation,
    /// margins, a header and a footer on or off, a different first page) as
    /// one undo step. What `setup` leaves as it is stays as it is in the
    /// file.
    pub fn set_page_setup(&mut self, style: &str, setup: &PageSetup, now: f64) -> Outcome {
        let Some(now_setup) = self.page_setup(style) else {
            return self.refuse("no such page style");
        };
        let Some(layout) = self
            .masters
            .iter()
            .find(|m| m.name == style)
            .and_then(|m| m.layout_name.clone())
        else {
            return self.refuse("the page style has no page layout");
        };
        if now_setup == *setup {
            return self.refuse("nothing changed");
        }
        let near = |a: f64, b: f64| (a - b).abs() < 0.0005;
        let mut edits: BTreeMap<String, Option<String>> = self
            .crdt
            .style(&format!("{}{layout}", codec::LAYOUT_KEY))
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        let mut changed = false;
        let (w, h) = (
            setup.width.clamp(1.0, 500.0),
            setup.height.clamp(1.0, 500.0),
        );
        let landscape = setup.landscape;
        // The orientation decides which side is the width.
        let (w, h) = if (w > h) == landscape || near(w, h) {
            (w, h)
        } else {
            (h, w)
        };
        for (key, v, old) in [
            ("fo:page-width", w, now_setup.width),
            ("fo:page-height", h, now_setup.height),
        ] {
            if !near(v, old) {
                edits.insert(key.into(), Some(cm_attr(v)));
                changed = true;
            }
        }
        if landscape != now_setup.landscape || changed {
            edits.insert(
                "style:print-orientation".into(),
                Some(if landscape { "landscape" } else { "portrait" }.into()),
            );
            changed = true;
        }
        let max = (w.min(h) / 2.0 - 0.1).max(0.0);
        let mut margins = false;
        for (key, v, old) in [
            ("fo:margin-top", setup.top, now_setup.top),
            ("fo:margin-bottom", setup.bottom, now_setup.bottom),
            ("fo:margin-left", setup.left, now_setup.left),
            ("fo:margin-right", setup.right, now_setup.right),
        ] {
            let v = v.clamp(0.0, max);
            if !near(v, old) {
                edits.insert(key.into(), Some(cm_attr(v)));
                margins = true;
            }
        }
        if margins {
            // A shorthand beside the sides would be read in some order.
            edits.insert("fo:margin".into(), None);
            changed = true;
        }
        let layout_json = changed.then(|| serde_json::to_string(&edits).unwrap_or_default());

        // Headers and footers.
        let want = [
            ("header", setup.header, now_setup.header),
            ("footer", setup.footer, now_setup.footer),
        ];
        let first_change = setup.first_different != now_setup.first_different;
        let hf_change = want.iter().any(|(_, w, n)| w != n) || first_change;
        if !changed && !hf_change {
            return self.refuse("nothing changed");
        }
        if hf_change && now_setup.locked {
            return self.refuse("the header or footer can't be switched yet");
        }

        self.end_group();
        let caret = self.caret;
        self.begin(Kind::Structure, caret, now);
        if let Some(j) = layout_json {
            self.crdt
                .put_style(&format!("{}{layout}", codec::LAYOUT_KEY), &j);
        }
        if hf_change {
            let present: Vec<(String, Props, Vec<LNode>)> = self.crdt.hf_containers();
            for (kind, want_on, was_on) in want {
                if want_on != was_on {
                    self.switch_hf(&present, style, kind, "", want_on);
                }
            }
            // Which of them are on now.
            let on = |kind: &str| {
                want.iter()
                    .find(|(k, ..)| *k == kind)
                    .map(|(_, w, _)| *w)
                    .unwrap_or(false)
            };
            if first_change {
                for kind in ["header", "footer"] {
                    if on(kind) || setup.first_different {
                        self.switch_hf(
                            &present,
                            style,
                            kind,
                            "-first",
                            setup.first_different && on(kind),
                        );
                    }
                }
            } else if setup.first_different {
                // A header that was just switched on gets a first page's too.
                for (kind, w, n) in want {
                    if w && !n {
                        self.switch_hf(&present, style, kind, "-first", true);
                    }
                }
            }
            // Off means the whole header, every variant of it.
            for (kind, w, n) in want {
                if !w && n {
                    self.switch_hf(&present, style, kind, "-left", false);
                    self.switch_hf(&present, style, kind, "-first", false);
                }
            }
        }
        self.crdt.commit();
        let hint = self.sync();
        self.finish(hint, true, caret)
    }

    /// Switch slot `kind``suffix` ("header", "-first") of page style
    /// `style` on or off in the CRDT. On: its container is there again (or
    /// made: a copy of the normal one's paragraphs, or one empty paragraph);
    /// off: its container is marked removed.
    fn switch_hf(
        &mut self,
        present: &[(String, Props, Vec<LNode>)],
        style: &str,
        kind: &str,
        suffix: &str,
        on: bool,
    ) {
        let slot = format!("{kind}{suffix}");
        let id = codec::hf_id(style, &slot);
        let have = present.iter().find(|(i, ..)| *i == id);
        match (have, on) {
            (Some((_, props, _)), true) => {
                if props.contains_key("@removed") {
                    self.crdt.set_container_prop(&id, "@removed", None);
                }
                if props.contains_key("@display") {
                    self.crdt.set_container_prop(&id, "@display", None);
                }
            }
            (Some((_, props, _)), false) => {
                if props.get("@removed").is_none_or(|v| v != "1") {
                    self.crdt.set_container_prop(&id, "@removed", Some("1"));
                }
            }
            (None, true) => {
                // Like the normal one if there is one.
                let normal = present
                    .iter()
                    .find(|(i, p, _)| {
                        *i == codec::hf_id(style, kind) && p.get("@removed").is_none()
                    })
                    .map(|(_, _, k)| k.clone());
                let style_name = self.hf_style(kind == "footer");
                let kids: Vec<LNode> = match normal {
                    Some(k) if !suffix.is_empty() => k
                        .into_iter()
                        .map(|n| match n {
                            LNode::Para(p) => LNode::Para(Para {
                                id: NodeId::mint().0,
                                ..p
                            }),
                            other => other,
                        })
                        .collect(),
                    _ => {
                        let mut props = Props::new();
                        if let Some(s) = style_name {
                            props.insert("@style".into(), s);
                        }
                        vec![LNode::Para(Para {
                            id: NodeId::mint().0,
                            props,
                            runs: Vec::new(),
                        })]
                    }
                };
                let mut props = Props::new();
                props.insert("@master".into(), style.to_owned());
                props.insert("@slot".into(), slot);
                self.crdt.add_hf(&LNode::Container {
                    id,
                    kind: codec::HF_KIND.into(),
                    props,
                    children: kids,
                });
            }
            (None, false) => {}
        }
    }

    /// The paragraph style new headers and footers use, if the document has
    /// one ("Header", "Footer": LibreOffice's names).
    fn hf_style(&self, footer: bool) -> Option<String> {
        let names: &[&str] = if footer {
            &["Footer", "Sidefod"]
        } else {
            &["Header", "Sidehoved"]
        };
        self.styles.named.iter().find_map(|e| match e {
            StyleEntry::Style(s)
                if s.family() == Some("paragraph")
                    && (s.name().is_some_and(|n| names.contains(&n))
                        || s.display_name().is_some_and(|n| names.contains(&n))) =>
            {
                s.name().map(str::to_owned)
            }
            _ => None,
        })
    }

    // ------------------------------------------------------------ fields

    /// Insert a page number (`count` false: `text:page-number`, the current
    /// page) or the page count (`text:page-count`) at `at`: in a header or
    /// footer it shows the right number on each page, in the body the number
    /// of the page it was put on. One undo step.
    pub fn insert_page_field(&mut self, at: Pos, count: bool, now: f64) -> Outcome {
        let Some((pid, map)) = self.para_at(at.0) else {
            return self.refuse(super::LOCKED);
        };
        if self.input.note_at(at.0).is_some() {
            return self.refuse("a page number can't go in a note");
        }
        let total = self.pages().pages.len();
        let page = skriv_layout::locate(self.pages(), at.0, at.1).map_or(0, |c| c.page);
        let shown = if count { total } else { page + 1 };
        let (name, kind) = if count {
            ("text:page-count", FieldKind::PageCount)
        } else {
            ("text:page-number", FieldKind::PageNumber)
        };
        let mut attrs = skriv_model::Attrs::default();
        if !count {
            attrs.set("text:select-page", "current");
        }
        let json = codec::object_json(&Inline::Field(Field {
            meta: NodeMeta::new(),
            name: name.into(),
            kind,
            attrs,
            display: vec![Inline::Text(Text::new(shown.to_string()))],
        }));
        self.begin(Kind::Structure, at, now);
        let pos = map.to_pos(
            at.1.min(self.para_len(at.0)),
            true,
            skriv_layout::input::Snap::After,
        );
        if !self.put_object(&pid, pos, &json) {
            return self.refuse("the document refused the field");
        }
        self.textify(&pid);
        self.crdt.commit();
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos + 1));
        self.finish(self.hint(at.0), false, caret)
    }

    /// Whether a header or footer is being edited: the flat index of the
    /// first of its paragraphs, if `flat` is one.
    pub fn in_header_footer(&self, flat: usize) -> bool {
        self.input.hf_at(flat).is_some()
    }

    /// Where the paragraphs of the headers and footers start (the flat
    /// index of the first), for views that draw them.
    pub fn hf_base(&self) -> usize {
        self.input.hf_base()
    }
}
