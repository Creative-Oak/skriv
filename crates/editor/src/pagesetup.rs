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
use skriv_crdt::logical::{LNode, OBJ, Para, Props, Run};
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

/// Page-number settings for one page style, for the Page numbers dialog.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PageNumberSettings {
    pub style: String,
    pub enabled: bool,
    /// `"footer"` or `"header"`.
    pub position: String,
    /// `"left"`, `"center"`, or `"right"`.
    pub align: String,
    /// `"plain"` (`1`), `"page"` (`Page 1`), `"of"` (`Page 1 of 5`), `"slash"` (`1 / 5`).
    pub template: String,
    /// `"1"`, `"i"`, `"I"`, `"a"`, `"A"`.
    pub format: String,
    /// Number shown on page 1 (default 1; e.g. 0 if page 1 is an unnumbered cover).
    pub start: i32,
    /// Hide the page number on the first page (`header-first` / `footer-first`).
    pub hide_first: bool,
    /// Font family override (`""` = document default, `"Liberation Serif"`, `"Liberation Sans"`).
    #[serde(default)]
    pub font: String,
    /// Font size in pt (`None` = document default).
    #[serde(default)]
    pub size: Option<f32>,
    /// Hex color override (`""` = automatic, e.g. `"#5a6270"`).
    #[serde(default)]
    pub color: String,
    /// Bold page number text.
    #[serde(default)]
    pub bold: bool,
    /// Italic page number text.
    #[serde(default)]
    pub italic: bool,
    /// Header/footer cannot be edited (contains a table or non-paragraph block).
    #[serde(default)]
    pub locked: bool,
}

struct PnInspect {
    align: String,
    template: String,
    format: String,
    start: i32,
    font: String,
    size: Option<f32>,
    color: String,
    bold: bool,
    italic: bool,
}

pub(crate) fn valid_hex_color(s: &str) -> Option<&str> {
    let s = s.trim();
    if s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(s)
    } else {
        None
    }
}

fn parse_pt(s: &str) -> Option<f32> {
    s.trim().strip_suffix("pt")?.trim().parse::<f32>().ok()
}

pub(crate) fn page_field_json(count: bool, format: &str, start: i32, total: usize) -> String {
    let shown = if count {
        skriv_layout::input::number_text(total.max(1), format)
    } else {
        skriv_layout::input::number_text(start.max(1) as usize, format)
    };
    let (name, kind) = if count {
        ("text:page-count", FieldKind::PageCount)
    } else {
        ("text:page-number", FieldKind::PageNumber)
    };
    let mut attrs = skriv_model::Attrs::default();
    if !count {
        attrs.set("text:select-page", "current");
        let adjust = start - 1;
        if adjust != 0 {
            attrs.set("text:page-adjust", adjust.to_string());
        }
    }
    if format != "1" {
        attrs.set("style:num-format", format);
    }
    codec::object_json(&Inline::Field(Field {
        meta: NodeMeta::new(),
        name: name.into(),
        kind,
        attrs,
        display: vec![Inline::Text(Text::new(shown))],
    }))
}

pub(crate) fn para_has_page_number(p: &Para) -> bool {
    p.runs.iter().any(|r| {
        r.marks
            .get("obj")
            .and_then(|j| codec::parse_object(j))
            .is_some_and(|i| matches!(i, Inline::Field(f) if f.kind == FieldKind::PageNumber))
    })
}

fn hf_has_page_number(hf: &Option<HeaderFooter>) -> bool {
    let Some(hf) = hf.as_ref().filter(|x| x.display) else {
        return false;
    };
    fn inlines_have_pn(inlines: &[Inline]) -> bool {
        inlines.iter().any(|i| match i {
            Inline::Field(f) => f.kind == FieldKind::PageNumber,
            Inline::Span(s) => inlines_have_pn(&s.content),
            _ => false,
        })
    }
    hf.blocks.iter().any(|b| match b {
        skriv_model::Block::Paragraph(p) => inlines_have_pn(&p.content),
        _ => false,
    })
}

fn inspect_hf_page_number(hf: &HeaderFooter, styles: &skriv_model::Styles) -> Option<PnInspect> {
    fn walk<'a>(inlines: &'a [Inline], out: &mut Vec<&'a Field>, text: &mut String) {
        for i in inlines {
            match i {
                Inline::Text(t) => text.push_str(&t.text),
                Inline::Field(f) => {
                    out.push(f);
                    text.push('{');
                    text.push_str(if f.kind == FieldKind::PageNumber {
                        "N"
                    } else if f.kind == FieldKind::PageCount {
                        "T"
                    } else {
                        "?"
                    });
                    text.push('}');
                }
                Inline::Span(s) => walk(&s.content, out, text),
                _ => {}
            }
        }
    }
    for b in &hf.blocks {
        let skriv_model::Block::Paragraph(p) = b else {
            continue;
        };
        let mut fields = Vec::new();
        let mut text = String::new();
        walk(&p.content, &mut fields, &mut text);
        let Some(pn) = fields.iter().find(|f| f.kind == FieldKind::PageNumber) else {
            continue;
        };
        let has_count = fields.iter().any(|f| f.kind == FieldKind::PageCount);
        let fmt = pn
            .attrs
            .get("style:num-format")
            .filter(|f| matches!(*f, "1" | "i" | "I" | "a" | "A"))
            .unwrap_or("1")
            .to_owned();
        let adjust = pn
            .attrs
            .get("text:page-adjust")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0);
        let start = 1 + adjust;
        let trimmed = text.trim();
        let lower = trimmed.to_lowercase();
        let template = if has_count {
            if trimmed.contains('/') { "slash" } else { "of" }
        } else if lower.contains("page") || lower.contains("side") {
            "page"
        } else {
            "plain"
        };
        let sn = p.attrs.get("text:style-name");
        let align_raw = sn.and_then(|sn| {
            styles
                .resolve(
                    "paragraph",
                    sn,
                    "style:paragraph-properties",
                    "fo:text-align",
                )
                .map(|r| r.value)
        });
        let align = match align_raw {
            Some("center") => "center",
            Some("end" | "right") => "right",
            _ => "left",
        };
        let auto_tp = |attr: &str| {
            sn.and_then(|sn| {
                styles
                    .resolve("paragraph", sn, "style:text-properties", attr)
                    .filter(|r| r.automatic)
                    .map(|r| r.value)
            })
        };
        let font = auto_tp("style:font-name").unwrap_or("").to_owned();
        let size = auto_tp("fo:font-size").and_then(parse_pt);
        let color = auto_tp("fo:color")
            .and_then(valid_hex_color)
            .unwrap_or("")
            .to_owned();
        let bold = auto_tp("fo:font-weight").is_some_and(|v| v == "bold" || v == "700");
        let italic = auto_tp("fo:font-style").is_some_and(|v| v == "italic" || v == "oblique");
        return Some(PnInspect {
            align: align.into(),
            template: template.into(),
            format: fmt,
            start,
            font,
            size,
            color,
            bold,
            italic,
        });
    }
    None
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
    /// Rebuild master page layouts (`pmaster:` and `playout:` edits) without
    /// exporting header/footer paragraphs yet.
    pub(crate) fn refresh_masters_layouts(&mut self) {
        let mut masters = self.masters_src.clone();
        // Custom section master pages created by `insert_section_break`.
        for (mname, json) in self.crdt.styles_with("pmaster:") {
            if masters.iter().any(|m| m.name == mname) {
                continue;
            }
            #[derive(Deserialize)]
            struct CustomMaster {
                layout_name: String,
                width: String,
                height: String,
                orientation: String,
                top: String,
                bottom: String,
                left: String,
                right: String,
            }
            if let Ok(cm) = serde_json::from_str::<CustomMaster>(&json) {
                let mut attrs = skriv_model::Attrs::default();
                attrs.set("fo:page-width", cm.width);
                attrs.set("fo:page-height", cm.height);
                attrs.set("style:print-orientation", cm.orientation);
                attrs.set("fo:margin-top", cm.top);
                attrs.set("fo:margin-bottom", cm.bottom);
                attrs.set("fo:margin-left", cm.left);
                attrs.set("fo:margin-right", cm.right);
                masters.push(skriv_model::MasterPage {
                    name: mname.clone(),
                    display_name: Some(mname),
                    layout_name: Some(cm.layout_name.clone()),
                    next: None,
                    layout: Some(skriv_model::PageLayout {
                        name: cm.layout_name,
                        usage: Some("all".into()),
                        attrs,
                        header: None,
                        footer: None,
                    }),
                    header: None,
                    header_left: None,
                    header_first: None,
                    footer: None,
                    footer_left: None,
                    footer_first: None,
                });
            }
        }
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
        self.masters = masters;
    }

    /// Export CRDT header/footer slots into `self.masters`.
    pub(crate) fn refresh_masters_hf(&mut self) {
        let mut masters = std::mem::take(&mut self.masters);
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

    pub(crate) fn refresh_masters(&mut self) {
        self.refresh_masters_layouts();
        self.refresh_masters_hf();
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
    pub(crate) fn hf_style(&self, footer: bool) -> Option<String> {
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

    // ------------------------------------------------------ page numbers

    /// Read the active page-number configuration for page style `style`.
    pub fn page_number_settings(&self, style: &str) -> Option<PageNumberSettings> {
        let setup = self.page_setup(style)?;
        let m = self.masters.iter().find(|m| m.name == style)?;
        let footer_pn = m
            .footer
            .as_ref()
            .filter(|h| h.display)
            .and_then(|h| inspect_hf_page_number(h, &self.styles));
        let header_pn = m
            .header
            .as_ref()
            .filter(|h| h.display)
            .and_then(|h| inspect_hf_page_number(h, &self.styles));
        if let Some(info) = footer_pn {
            let hide_first = m.footer_first.is_some() && !hf_has_page_number(&m.footer_first);
            return Some(PageNumberSettings {
                style: m.name.clone(),
                enabled: true,
                position: "footer".into(),
                align: info.align,
                template: info.template,
                format: info.format,
                start: info.start,
                hide_first,
                font: info.font,
                size: info.size,
                color: info.color,
                bold: info.bold,
                italic: info.italic,
                locked: setup.locked,
            });
        }
        if let Some(info) = header_pn {
            let hide_first = m.header_first.is_some() && !hf_has_page_number(&m.header_first);
            return Some(PageNumberSettings {
                style: m.name.clone(),
                enabled: true,
                position: "header".into(),
                align: info.align,
                template: info.template,
                format: info.format,
                start: info.start,
                hide_first,
                font: info.font,
                size: info.size,
                color: info.color,
                bold: info.bold,
                italic: info.italic,
                locked: setup.locked,
            });
        }
        Some(PageNumberSettings {
            style: m.name.clone(),
            enabled: false,
            position: "footer".into(),
            align: "center".into(),
            template: "plain".into(),
            format: "1".into(),
            start: 1,
            hide_first: false,
            font: String::new(),
            size: None,
            color: String::new(),
            bold: false,
            italic: false,
            locked: setup.locked,
        })
    }

    fn build_page_number_para(&self, cfg: &PageNumberSettings) -> Para {
        let mut props = Props::new();
        if let Some(s) = self.hf_style(cfg.position == "footer") {
            props.insert("@style".into(), s);
        }
        let align = match cfg.align.as_str() {
            "left" => "start",
            "right" => "end",
            _ => "center",
        };
        props.insert(crate::format::ALIGN_KEY.into(), align.into());

        if !cfg.font.trim().is_empty() {
            let f = cfg.font.trim().to_owned();
            for k in crate::format::ValueProp::Font.keys() {
                props.insert(k, f.clone());
            }
        }
        if let Some(sz) = cfg
            .size
            .filter(|v| v.is_finite() && *v >= 6.0 && *v <= 72.0)
        {
            let s = format!("{sz}pt");
            for k in crate::format::ValueProp::Size.keys() {
                props.insert(k, s.clone());
            }
        }
        if let Some(c) = valid_hex_color(&cfg.color) {
            for k in crate::format::ValueProp::Color.keys() {
                props.insert(k, c.to_owned());
            }
        }
        if cfg.bold {
            for (k, v) in crate::format::CharProp::Bold.marks(true) {
                props.insert(k, v.to_owned());
            }
        }
        if cfg.italic {
            for (k, v) in crate::format::CharProp::Italic.marks(true) {
                props.insert(k, v.to_owned());
            }
        }

        let fmt = match cfg.format.as_str() {
            "i" | "I" | "a" | "A" => cfg.format.as_str(),
            _ => "1",
        };
        let start = cfg.start.clamp(-100, 9999);
        let total = self.pages().pages.len().max(1);
        let pn = Run {
            text: OBJ.to_string(),
            marks: BTreeMap::from([("obj".into(), page_field_json(false, fmt, start, total))]),
        };
        let pc = || Run {
            text: OBJ.to_string(),
            marks: BTreeMap::from([("obj".into(), page_field_json(true, fmt, start, total))]),
        };
        let txt = |s: &str| Run {
            text: s.to_owned(),
            marks: BTreeMap::new(),
        };
        let runs = match cfg.template.as_str() {
            "page" => vec![txt("Page "), pn],
            "of" => vec![txt("Page "), pn, txt(" of "), pc()],
            "slash" => vec![pn, txt(" / "), pc()],
            _ => vec![pn],
        };
        Para {
            id: NodeId::mint().0,
            props,
            runs,
        }
    }

    /// Replace or append a page-number paragraph inside an existing or new HF container.
    fn put_hf_page_number(
        &mut self,
        present: &[(String, Props, Vec<LNode>)],
        style: &str,
        slot: &str,
        para: Para,
    ) {
        let id = codec::hf_id(style, slot);
        if let Some((_, props, kids)) = present.iter().find(|(i, ..)| *i == id) {
            if props.contains_key("@removed") {
                self.crdt.set_container_prop(&id, "@removed", None);
            }
            if props.contains_key("@display") {
                self.crdt.set_container_prop(&id, "@display", None);
            }
            let paras: Vec<&Para> = kids
                .iter()
                .filter_map(|n| match n {
                    LNode::Para(p) => Some(p),
                    _ => None,
                })
                .collect();
            if let Some(old) = paras.iter().find(|p| para_has_page_number(p)) {
                self.crdt.insert_para_after(&old.id, &para);
                self.crdt.delete_block(&old.id);
            } else if paras.len() == 1 && paras[0].text().trim().is_empty() {
                self.crdt.insert_para_after(&paras[0].id, &para);
                self.crdt.delete_block(&paras[0].id);
            } else if let Some(last) = paras.last() {
                self.crdt.insert_para_after(&last.id, &para);
            }
        } else {
            let mut props = Props::new();
            props.insert("@master".into(), style.to_owned());
            props.insert("@slot".into(), slot.to_owned());
            self.crdt.add_hf(&LNode::Container {
                id,
                kind: codec::HF_KIND.into(),
                props,
                children: vec![LNode::Para(para)],
            });
        }
    }

    /// Remove page-number paragraphs from `slot`; if nothing else remains, hide the slot.
    fn clear_hf_page_number(
        &mut self,
        present: &[(String, Props, Vec<LNode>)],
        style: &str,
        slot: &str,
    ) {
        let id = codec::hf_id(style, slot);
        let Some((_, _, kids)) = present.iter().find(|(i, ..)| *i == id) else {
            return;
        };
        let paras: Vec<&Para> = kids
            .iter()
            .filter_map(|n| match n {
                LNode::Para(p) => Some(p),
                _ => None,
            })
            .collect();
        let pn_ids: Vec<&str> = paras
            .iter()
            .filter(|p| para_has_page_number(p))
            .map(|p| p.id.as_str())
            .collect();
        if pn_ids.is_empty() {
            return;
        }
        let remaining_non_empty = paras
            .iter()
            .filter(|p| !pn_ids.contains(&p.id.as_str()) && !p.text().trim().is_empty())
            .count();
        if remaining_non_empty == 0 {
            self.crdt.set_container_prop(&id, "@removed", Some("1"));
        } else {
            for pid in pn_ids {
                self.crdt.delete_block(pid);
            }
        }
    }

    /// Apply page-number settings to page style `style` in one undo step.
    pub fn set_page_number_settings(
        &mut self,
        style: &str,
        cfg: &PageNumberSettings,
        now: f64,
    ) -> Outcome {
        let Some(setup) = self.page_setup(style) else {
            return self.refuse("no such page style");
        };
        if setup.locked {
            return self.refuse("the header or footer can't be switched yet");
        }
        let pos = if cfg.position == "header" {
            "header"
        } else {
            "footer"
        };
        let other = if pos == "header" { "footer" } else { "header" };

        self.end_group();
        let caret = self.caret;
        self.begin(Kind::Structure, caret, now);
        let present: Vec<(String, Props, Vec<LNode>)> = self.crdt.hf_containers();

        if !cfg.enabled {
            self.clear_hf_page_number(&present, style, "footer");
            self.clear_hf_page_number(&present, style, "header");
            self.clear_hf_page_number(&present, style, "footer-first");
            self.clear_hf_page_number(&present, style, "header-first");
        } else {
            let para = self.build_page_number_para(cfg);
            self.clear_hf_page_number(&present, style, other);
            self.clear_hf_page_number(&present, style, &format!("{other}-first"));
            self.put_hf_page_number(&present, style, pos, para);

            let first_slot = format!("{pos}-first");
            let first_id = codec::hf_id(style, &first_slot);
            if cfg.hide_first {
                // Ensure the first page has a clean slot without a page number.
                if let Some((_, props, kids)) = present.iter().find(|(i, ..)| *i == first_id) {
                    if props.contains_key("@removed") {
                        self.crdt.set_container_prop(&first_id, "@removed", None);
                    }
                    if props.contains_key("@display") {
                        self.crdt.set_container_prop(&first_id, "@display", None);
                    }
                    let paras: Vec<&Para> = kids
                        .iter()
                        .filter_map(|n| match n {
                            LNode::Para(p) => Some(p),
                            _ => None,
                        })
                        .collect();
                    let pn_ids: Vec<&str> = paras
                        .iter()
                        .filter(|p| para_has_page_number(p))
                        .map(|p| p.id.as_str())
                        .collect();
                    if pn_ids.len() == paras.len() && !paras.is_empty() {
                        let empty = Para {
                            id: NodeId::mint().0,
                            props: Props::new(),
                            runs: Vec::new(),
                        };
                        self.crdt.insert_para_after(&paras[0].id, &empty);
                    }
                    for pid in pn_ids {
                        self.crdt.delete_block(pid);
                    }
                } else {
                    let mut pprops = Props::new();
                    if let Some(s) = self.hf_style(pos == "footer") {
                        pprops.insert("@style".into(), s);
                    }
                    let empty = Para {
                        id: NodeId::mint().0,
                        props: pprops,
                        runs: Vec::new(),
                    };
                    let mut cprops = Props::new();
                    cprops.insert("@master".into(), style.to_owned());
                    cprops.insert("@slot".into(), first_slot);
                    self.crdt.add_hf(&LNode::Container {
                        id: first_id,
                        kind: codec::HF_KIND.into(),
                        props: cprops,
                        children: vec![LNode::Para(empty)],
                    });
                }
            } else if let Some((_, _, kids)) = present.iter().find(|(i, ..)| *i == first_id) {
                let all_empty_or_pn = kids.iter().all(|n| match n {
                    LNode::Para(p) => p.text().trim().is_empty() || para_has_page_number(p),
                    _ => false,
                });
                if all_empty_or_pn {
                    self.crdt
                        .set_container_prop(&first_id, "@removed", Some("1"));
                }
            }
        }

        self.crdt.commit();
        let hint = self.sync();
        self.finish(hint, true, caret)
    }

    /// Insert a section break after paragraph `flat` switching to Portrait or
    /// Landscape orientation (and optionally restarting page numbering at
    /// `restart_page`). One undo step.
    pub fn insert_section_break(
        &mut self,
        flat: usize,
        landscape: bool,
        restart_page: Option<u32>,
        now: f64,
    ) -> Outcome {
        let Some((pid, _)) = self.body_at(flat) else {
            return self.refuse(super::LOCKED);
        };
        let cur_page = skriv_layout::locate(self.pages(), flat, 0).map_or(0, |c| c.page);
        let cur_style = self
            .page_style(cur_page)
            .unwrap_or_else(|| "Standard".to_owned());
        let base_setup = self.page_setup(&cur_style);
        let (base_w, base_h, top, bottom, left, right) = base_setup
            .as_ref()
            .map(|s| (s.width, s.height, s.top, s.bottom, s.left, s.right))
            .unwrap_or((21.0, 29.7, 2.0, 2.0, 2.0, 2.0));
        let short_side = base_w.min(base_h);
        let long_side = base_w.max(base_h);
        let (target_w, target_h) = if landscape {
            (long_side, short_side)
        } else {
            (short_side, long_side)
        };
        let target_master = if landscape {
            "Landscape".to_owned()
        } else if !self.masters.is_empty() && base_setup.as_ref().is_some_and(|s| !s.landscape) {
            cur_style.clone()
        } else {
            "Portrait".to_owned()
        };

        self.begin(Kind::Structure, (flat, 0), now);
        if !self.masters.iter().any(|m| m.name == target_master) {
            #[derive(Serialize)]
            struct CustomMaster {
                layout_name: String,
                width: String,
                height: String,
                orientation: String,
                top: String,
                bottom: String,
                left: String,
                right: String,
            }
            let cm_str = |v: f64| format!("{v:.3}cm");
            let spec = CustomMaster {
                layout_name: format!("skrMpm{target_master}"),
                width: cm_str(target_w),
                height: cm_str(target_h),
                orientation: if landscape { "landscape" } else { "portrait" }.into(),
                top: cm_str(top),
                bottom: cm_str(bottom),
                left: cm_str(left),
                right: cm_str(right),
            };
            if let Ok(j) = serde_json::to_string(&spec) {
                self.crdt.put_style(&format!("pmaster:{target_master}"), &j);
            }
        }
        let new_id = NodeId::mint().0;
        let mut props = Props::new();
        if let Some(st) = self
            .styles
            .find("paragraph", "Text_20_body")
            .map(|_| "Text_20_body")
            .or_else(|| {
                self.styles
                    .find("paragraph", "Standard")
                    .map(|_| "Standard")
            })
        {
            props.insert("@style".into(), st.into());
        }
        props.insert("Δ@style:master-page-name".into(), target_master);
        if let Some(n) = restart_page.filter(|&n| n >= 1) {
            props.insert(
                "Δstyle:paragraph-properties|style:page-number".into(),
                n.to_string(),
            );
        }
        let para = Para {
            id: new_id.clone(),
            props,
            runs: Vec::new(),
        };
        let l = self.crdt.read();
        let anchor = crate::tables::top_level_of(&l, &pid).unwrap_or(pid);
        if !self.crdt.insert_para_after(&anchor, &para) {
            self.end_group();
            return self.refuse(super::LOCKED);
        }
        self.crdt.commit();
        self.rebuild();
        let new_flat = self
            .input
            .paras()
            .iter()
            .position(|p| p.id == new_id)
            .unwrap_or(flat);
        self.finish(skriv_layout::EditHint::Full, true, (new_flat, 0))
    }
}
