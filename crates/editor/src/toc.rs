// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The table of contents (Indsæt › Indholdsfortegnelse, Opdater
//! indholdsfortegnelse).
//!
//! A table of contents is a `section` container in the CRDT (so it merges and
//! undoes like any paragraphs): its paragraphs are the index body, and its
//! props carry the definition it was made from (`skriv:toc-source`, the
//! source text of `text:table-of-content-source`), which the ODT writer puts
//! back as `text:table-of-content` with its `text:index-body`. The title's
//! paragraphs are marked (`skriv:toc-title`); the entries are one paragraph
//! per heading: the heading's text, a tab (right-aligned, dot leader, from the
//! entry style), and the page number, all one link to a bookmark at the
//! heading, so a click (Ctrl+click) goes there.
//!
//! Updating makes the entries again from the headings and the layout's
//! pagination. The table takes room, which moves the headings, so the page
//! numbers are read again from the layout with the new entries in: two passes
//! at most, in one undo step. An unchanged table is left alone: nothing is
//! written, nothing is undone.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use skriv_crdt::codec;
use skriv_crdt::logical::{LNode, OBJ, Para, Props, Run};
use skriv_layout::EditHint;
use skriv_model::{
    Attrs, Inline, MarkKind, NodeId, NodeMeta, PropertySet, Slot, Style, StyleChild, StyleEntry,
    TOC_SOURCE, TOC_TITLE, TOC_TITLE_ATTRS,
};

use crate::lists::container;
use crate::{Editor, Kind, LOCKED, Outcome, Pos};

/// The levels a new table has (the headings 1 to 3).
const LEVELS: u8 = 3;
const TITLE: &str = "Table of Contents";
const LINK_STYLE: &str = "Index_20_Link";
const TOC_STYLE: &str = "skriv:toc-style";
const EMPTY_HINT: &str = "Add headings to the document and click Update.";

fn default_leader() -> String {
    "dotted".to_owned()
}

fn default_spacing() -> String {
    "normal".to_owned()
}

fn default_true() -> bool {
    true
}

/// Configuration for a table of contents (Index).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TocSettings {
    pub title: String,
    /// Deepest heading level included, 1..=6.
    pub levels: u8,
    /// Whether entries show a tab leader and page number.
    pub show_pages: bool,
    /// Tab leader style: `"dotted"`, `"dashed"`, `"solid"`, or `"none"`.
    #[serde(default = "default_leader")]
    pub leader: String,
    /// Font family override (`""` = document default, `"Liberation Serif"`, `"Liberation Sans"`).
    #[serde(default)]
    pub font: String,
    /// Title font size in pt (`None` = default 16pt).
    #[serde(default)]
    pub title_size: Option<f32>,
    /// Entry font size in pt (`None` = document default).
    #[serde(default)]
    pub entry_size: Option<f32>,
    /// Entry text color override (`""` = automatic, e.g. `"#2a2f36"`).
    #[serde(default)]
    pub color: String,
    /// Title text color override (`""` = same as entry/automatic, e.g. `"#1f4f7a"`).
    #[serde(default)]
    pub title_color: String,
    /// Make top-level (Heading 1) entries bold.
    #[serde(default)]
    pub bold_top_level: bool,
    /// Vertical spacing between entries: `"compact"`, `"normal"`, or `"relaxed"`.
    #[serde(default = "default_spacing")]
    pub spacing: String,
}

impl Default for TocSettings {
    fn default() -> Self {
        Self {
            title: TITLE.to_owned(),
            levels: LEVELS,
            show_pages: true,
            leader: default_leader(),
            font: String::new(),
            title_size: None,
            entry_size: None,
            color: String::new(),
            title_color: String::new(),
            bold_top_level: false,
            spacing: default_spacing(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct TocStyle {
    #[serde(default = "default_leader")]
    leader: String,
    #[serde(default)]
    font: String,
    #[serde(default)]
    title_size: Option<f32>,
    #[serde(default)]
    entry_size: Option<f32>,
    #[serde(default)]
    color: String,
    #[serde(default)]
    title_color: String,
    #[serde(default)]
    bold_top_level: bool,
    #[serde(default = "default_spacing")]
    spacing: String,
    #[serde(default = "default_true")]
    explicit: bool,
}

impl Default for TocStyle {
    fn default() -> Self {
        Self {
            leader: default_leader(),
            font: String::new(),
            title_size: None,
            entry_size: None,
            color: String::new(),
            title_color: String::new(),
            bold_top_level: false,
            spacing: default_spacing(),
            explicit: false,
        }
    }
}

impl TocStyle {
    fn from_settings(cfg: &TocSettings) -> Self {
        Self {
            leader: match cfg.leader.as_str() {
                "dashed" | "solid" | "none" => cfg.leader.clone(),
                _ => "dotted".to_owned(),
            },
            font: cfg.font.trim().to_owned(),
            title_size: cfg
                .title_size
                .filter(|v| v.is_finite() && *v >= 8.0 && *v <= 48.0),
            entry_size: cfg
                .entry_size
                .filter(|v| v.is_finite() && *v >= 7.0 && *v <= 36.0),
            color: valid_hex_color(&cfg.color).unwrap_or("").to_owned(),
            title_color: valid_hex_color(&cfg.title_color).unwrap_or("").to_owned(),
            bold_top_level: cfg.bold_top_level,
            spacing: match cfg.spacing.as_str() {
                "compact" | "relaxed" => cfg.spacing.clone(),
                _ => "normal".to_owned(),
            },
            explicit: true,
        }
    }
}

fn valid_hex_color(s: &str) -> Option<&str> {
    let s = s.trim();
    if s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(s)
    } else {
        None
    }
}

fn apply_text_props(
    props: &mut Props,
    font: &str,
    size: Option<f32>,
    color: &str,
    bold: Option<bool>,
) {
    if !font.is_empty() {
        for k in crate::format::ValueProp::Font.keys() {
            props.insert(k, font.to_owned());
        }
    }
    if let Some(sz) = size {
        let s = format!("{sz}pt");
        for k in crate::format::ValueProp::Size.keys() {
            props.insert(k, s.clone());
        }
    }
    if !color.is_empty() {
        for k in crate::format::ValueProp::Color.keys() {
            props.insert(k, color.to_owned());
        }
    }
    if let Some(on) = bold {
        for (k, v) in crate::format::CharProp::Bold.marks(on) {
            props.insert(k, v.to_owned());
        }
    }
}

fn leader_tab_xml(pos_pt: f32, leader: &str) -> String {
    let attr = match leader {
        "dashed" => " style:leader-style=\"dash\" style:leader-text=\"-\"",
        "solid" => " style:leader-style=\"solid\" style:leader-text=\"_\"",
        "none" => "",
        _ => " style:leader-style=\"dotted\" style:leader-text=\".\"",
    };
    format!(
        "<style:tab-stops><style:tab-stop style:position=\"{}\" style:type=\"right\"{attr}/></style:tab-stops>",
        cm((pos_pt - 2.0).max(20.0))
    )
}

/// A table of contents in the document: the paragraphs of its title and of
/// its entries, and what it was made from.
struct Toc {
    id: String,
    title: Vec<String>,
    title_text: String,
    entries: Vec<Para>,
    source: String,
    style: TocStyle,
}

/// A heading the table lists.
struct Heading {
    pid: String,
    level: u8,
    text: String,
    page: usize,
    mark: String,
    /// The heading has no bookmark yet.
    needs_mark: bool,
}

/// The attribute `name` in the start tag `tag`.
fn attr(tag: &str, name: &str) -> Option<String> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let len = tag[at..].find('"')?;
    Some(tag[at..at + len].to_owned())
}

/// The deepest heading level a source definition lists (`text:outline-level`
/// on `text:table-of-content-source`), 1 to 10.
fn source_levels(source: &str) -> u8 {
    let head = &source[..source.find('>').unwrap_or(source.len())];
    attr(head, "text:outline-level")
        .and_then(|v| v.parse::<u8>().ok())
        .map_or(LEVELS, |l| l.clamp(1, 10))
}

/// The paragraph style the source's entry template gives `level`.
fn entry_style(source: &str, level: u8) -> String {
    let want = format!("text:outline-level=\"{level}\"");
    source
        .match_indices("<text:table-of-content-entry-template")
        .find_map(|(i, _)| {
            let tag = &source[i..i + source[i..].find('>')?];
            tag.contains(&want)
                .then(|| attr(tag, "text:style-name"))
                .flatten()
        })
        .unwrap_or_else(|| format!("Contents_20_{level}"))
}

fn link_json(href: &str) -> String {
    let mut attrs = Attrs::default();
    attrs.set("xlink:type", "simple");
    attrs.set("xlink:href", href);
    attrs.set("text:style-name", LINK_STYLE);
    attrs.set("text:visited-style-name", LINK_STYLE);
    serde_json::json!({"id": null, "attrs": attrs}).to_string()
}

/// Whether the source definition includes page numbers on entries.
fn source_show_pages(source: &str) -> bool {
    if source.contains("<text:table-of-content-entry-template") {
        source.contains("<text:index-entry-page-number")
    } else {
        true
    }
}

fn title_para(title_str: &str, style: &TocStyle) -> Para {
    let mut pprops = Props::from([
        (
            "text:style-name".to_owned(),
            "Contents_20_Heading".to_owned(),
        ),
        (TOC_TITLE.to_owned(), "1".to_owned()),
    ]);
    let color = if !style.title_color.is_empty() {
        style.title_color.as_str()
    } else {
        style.color.as_str()
    };
    apply_text_props(&mut pprops, &style.font, style.title_size, color, None);
    let (mt, mb) = match style.spacing.as_str() {
        "compact" => ("0.25cm", "0.14cm"),
        "relaxed" => ("0.5cm", "0.35cm"),
        _ => ("", ""),
    };
    if !mt.is_empty() {
        pprops.insert(
            "Δstyle:paragraph-properties|fo:margin-top".into(),
            mt.into(),
        );
        pprops.insert(
            "Δstyle:paragraph-properties|fo:margin-bottom".into(),
            mb.into(),
        );
    }
    Para {
        id: NodeId::mint().0,
        props: pprops,
        runs: vec![Run {
            text: title_str.to_owned(),
            marks: BTreeMap::new(),
        }],
    }
}

/// One entry: the heading's text, and optionally a tab and the page, all one link.
fn entry_para(
    style: &str,
    h: &Heading,
    show_pages: bool,
    width: f32,
    toc_style: &TocStyle,
) -> Para {
    let level = h.level;
    let marks = BTreeMap::from([("link".to_owned(), link_json(&format!("#{}", h.mark)))]);
    let mut runs = vec![Run {
        text: h.text.clone(),
        marks: marks.clone(),
    }];
    if show_pages {
        let mut tab = marks.clone();
        tab.insert("obj".into(), crate::parafmt::tab_json());
        runs.push(Run {
            text: OBJ.to_string(),
            marks: tab,
        });
        runs.push(Run {
            text: (h.page + 1).to_string(),
            marks,
        });
    }
    let mut pprops = Props::from([("text:style-name".to_owned(), style.to_owned())]);
    if toc_style.explicit {
        if show_pages {
            let indent = f32::from(level.saturating_sub(1)) * 14.17;
            pprops.insert(
                "Δstyle:paragraph-properties|style:tab-stops".into(),
                leader_tab_xml(width - indent, &toc_style.leader),
            );
        }
        let bold = Some(toc_style.bold_top_level && level == 1);
        apply_text_props(
            &mut pprops,
            &toc_style.font,
            toc_style.entry_size,
            &toc_style.color,
            bold,
        );
        match toc_style.spacing.as_str() {
            "compact" => {
                pprops.insert(
                    "Δstyle:paragraph-properties|fo:margin-top".into(),
                    if level == 1 { "0.06cm" } else { "0.01cm" }.into(),
                );
                pprops.insert(
                    "Δstyle:paragraph-properties|fo:margin-bottom".into(),
                    "0.02cm".into(),
                );
            }
            "relaxed" => {
                pprops.insert(
                    "Δstyle:paragraph-properties|fo:margin-top".into(),
                    if level == 1 { "0.24cm" } else { "0.09cm" }.into(),
                );
                pprops.insert(
                    "Δstyle:paragraph-properties|fo:margin-bottom".into(),
                    "0.1cm".into(),
                );
            }
            _ => {
                if toc_style.bold_top_level && level == 1 {
                    pprops.insert(
                        "Δstyle:paragraph-properties|fo:margin-top".into(),
                        "0.14cm".into(),
                    );
                }
            }
        }
    }
    Para {
        id: NodeId::mint().0,
        props: pprops,
        runs,
    }
}

fn empty_entry_para(style: &str) -> Para {
    Para {
        id: NodeId::mint().0,
        props: Props::from([("text:style-name".to_owned(), style.to_owned())]),
        runs: vec![Run {
            text: EMPTY_HINT.to_owned(),
            marks: BTreeMap::new(),
        }],
    }
}

fn delta_props(p: &Para) -> Vec<(&String, &String)> {
    p.props.iter().filter(|(k, _)| k.starts_with('Δ')).collect()
}

/// The part of the entry that decides whether it needs writing again.
/// (Its base paragraph style is not compared: a file may give each entry its
/// own automatic style, which is as good; direct `Δ` styling overrides are
/// compared so style reconfigurations always apply.)
fn same(a: &Para, b: &Para, check_style: bool) -> bool {
    // `attrs` in the link's JSON is a list of name and value pairs.
    let href = |p: &Para| {
        let j = p.runs.first()?.marks.get("link")?;
        let v: serde_json::Value = serde_json::from_str(j).ok()?;
        v["attrs"]
            .as_array()?
            .iter()
            .find(|a| a["name"] == "xlink:href")
            .map(|a| a["value"].clone())
    };
    a.text() == b.text() && href(a) == href(b) && (!check_style || delta_props(a) == delta_props(b))
}

fn style_of(name: &str, display: &str, family: &str, parent: Option<&str>) -> Style {
    let mut a = Attrs::default();
    a.set("style:name", name);
    a.set("style:display-name", display);
    a.set("style:family", family);
    if let Some(p) = parent {
        a.set("style:parent-style-name", p);
    }
    Style {
        meta: NodeMeta::new(),
        default: false,
        attrs: a,
        children: Vec::new(),
    }
}

fn props(name: &str, pairs: &[(&str, &str)], children: Vec<Slot>) -> StyleChild {
    let mut attrs = Attrs::default();
    for &(k, v) in pairs {
        attrs.set(k, v);
    }
    StyleChild::Props(PropertySet {
        meta: NodeMeta::new(),
        name: name.into(),
        attrs,
        children,
    })
}

fn cm(pt: f32) -> String {
    let v = (f64::from(pt) / 28.346_456_692_9 * 1000.0).floor() / 1000.0;
    format!("{v}cm")
}

impl Editor {
    /// The tables of contents of the body, in order.
    fn tocs(&self) -> Vec<Toc> {
        let l = self.crdt.read();
        l.body
            .iter()
            .filter_map(|n| match n {
                LNode::Container {
                    id,
                    kind,
                    props,
                    children,
                } if kind == "section" && props.contains_key(TOC_SOURCE) => {
                    let mut title = Vec::new();
                    let mut title_text = String::new();
                    let mut entries = Vec::new();
                    for c in children {
                        if let LNode::Para(p) = c {
                            if p.props.contains_key(TOC_TITLE) {
                                if title_text.is_empty() {
                                    title_text = p.text();
                                }
                                title.push(p.id.clone());
                            } else {
                                entries.push(p.clone());
                            }
                        }
                    }
                    let style = props
                        .get(TOC_STYLE)
                        .and_then(|j| serde_json::from_str::<TocStyle>(j).ok())
                        .unwrap_or_default();
                    Some(Toc {
                        id: id.clone(),
                        title,
                        title_text,
                        entries,
                        source: props.get(TOC_SOURCE).cloned().unwrap_or_default(),
                        style,
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// Whether the document has a table of contents.
    pub fn has_toc(&self) -> bool {
        !self.tocs().is_empty()
    }

    /// Settings of the document's first table of contents, if one exists.
    pub fn toc_settings(&self) -> Option<TocSettings> {
        let t = self.tocs().into_iter().next()?;
        Some(TocSettings {
            title: if t.title_text.trim().is_empty() {
                TITLE.to_owned()
            } else {
                t.title_text
            },
            levels: source_levels(&t.source).clamp(1, 6),
            show_pages: source_show_pages(&t.source),
            leader: t.style.leader,
            font: t.style.font,
            title_size: t.style.title_size,
            entry_size: t.style.entry_size,
            color: t.style.color,
            title_color: t.style.title_color,
            bold_top_level: t.style.bold_top_level,
            spacing: t.style.spacing,
        })
    }

    /// Whether any table of contents in the document is out of sync with the headings/pages.
    pub fn toc_is_stale(&self) -> bool {
        let tocs = self.tocs();
        if tocs.is_empty() {
            return false;
        }
        let skip = Self::toc_ids(&tocs);
        tocs.iter().any(|t| self.toc_stale(t, &skip))
    }

    /// Whether paragraph `flat` is in a table of contents.
    pub fn toc_at(&self, flat: usize) -> bool {
        let paras = self.input.paras();
        let Some(p) = paras.get(flat) else {
            return false;
        };
        let id = &p.id;
        self.tocs()
            .iter()
            .any(|t| t.title.contains(id) || t.entries.iter().any(|e| &e.id == id))
    }

    /// The headings to list, up to `levels`, outside the tables themselves.
    fn headings(&self, levels: u8, skip: &HashSet<String>) -> Vec<Heading> {
        let mut out = Vec::new();
        for (flat, p) in self.input.paras().iter().enumerate() {
            let Some(level) = p.style.heading.filter(|l| (1..=levels).contains(l)) else {
                continue;
            };
            if skip.contains(&p.id) {
                continue;
            }
            let body: String = p.text.chars().filter(|c| *c != OBJ).collect();
            let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
            if body.is_empty() {
                continue;
            }
            let text = match p.style.label.as_deref().filter(|l| !l.is_empty()) {
                Some(label) => format!("{label} {body}"),
                None => body,
            };
            let page = skriv_layout::locate(self.pages(), flat, 0).map_or(0, |c| c.page);
            let existing = self.crdt.para(&p.id).and_then(|lp| {
                lp.runs.iter().find_map(|r| {
                    let j = r.marks.get("obj")?;
                    if !(r.text.starts_with(OBJ) && j.starts_with("{\"Bookmark\"")) {
                        return None;
                    }
                    match codec::parse_object(j) {
                        Some(Inline::Bookmark(m)) => m
                            .mark_name()
                            .filter(|n| n.starts_with("_Toc") || n.starts_with("__RefHeading__"))
                            .map(str::to_owned),
                        _ => None,
                    }
                })
            });
            let needs_mark = existing.is_none();
            let mark = existing.unwrap_or_else(|| {
                let tail: String =
                    p.id.chars()
                        .filter(char::is_ascii_alphanumeric)
                        .take(12)
                        .collect();
                format!("_Toc{tail}")
            });
            out.push(Heading {
                pid: p.id.clone(),
                level,
                text,
                page,
                mark,
                needs_mark,
            });
        }
        out
    }

    /// The entries `toc` would have now.
    fn entries_for(&self, toc: &Toc, hs: &[Heading]) -> Vec<Para> {
        if hs.is_empty() {
            return vec![empty_entry_para(&entry_style(&toc.source, 1))];
        }
        let show_pages = source_show_pages(&toc.source);
        let width = self.input.page.body_width();
        hs.iter()
            .map(|h| {
                entry_para(
                    &entry_style(&toc.source, h.level),
                    h,
                    show_pages,
                    width,
                    &toc.style,
                )
            })
            .collect()
    }

    /// Whether `toc`'s entries differ from what the headings and the layout
    /// give now.
    fn toc_stale(&self, toc: &Toc, skip: &HashSet<String>) -> bool {
        let hs = self.headings(source_levels(&toc.source), skip);
        let new = self.entries_for(toc, &hs);
        new.len() != toc.entries.len()
            || new
                .iter()
                .zip(&toc.entries)
                .any(|(a, b)| !same(a, b, toc.style.explicit))
    }

    /// Write `toc`'s entries again, and the bookmarks they point at.
    fn write_entries(&mut self, toc: &Toc, skip: &HashSet<String>) -> bool {
        let hs = self.headings(source_levels(&toc.source), skip);
        let new = self.entries_for(toc, &hs);
        if new.len() == toc.entries.len()
            && new
                .iter()
                .zip(&toc.entries)
                .all(|(a, b)| same(a, b, toc.style.explicit))
        {
            return false;
        }
        for h in hs.iter().filter(|h| h.needs_mark) {
            let mut a = Attrs::default();
            a.set("text:name", &h.mark);
            let json = codec::object_json(&Inline::Bookmark(skriv_model::Mark {
                meta: NodeMeta::new(),
                name: "text:bookmark".into(),
                kind: MarkKind::Point,
                attrs: a,
            }));
            self.put_object(&h.pid, 0, &json);
        }
        // The new entries go in after the last paragraph of the table, then
        // the old ones go.
        let anchor = toc
            .entries
            .last()
            .map(|p| p.id.clone())
            .or_else(|| toc.title.last().cloned());
        let mut after = anchor;
        for p in &new {
            match &after {
                Some(a) => {
                    self.crdt.insert_para_after(a, p);
                }
                None => {
                    // A table with no paragraphs: they go in as its first.
                    break;
                }
            }
            after = Some(p.id.clone());
        }
        for old in &toc.entries {
            self.crdt.delete_block(&old.id);
        }
        true
    }

    /// The styles a table of contents uses, made where the document has none
    /// (a file from LibreOffice or Word already has them).
    fn ensure_toc_styles(&mut self, levels: u8) {
        let width = self.input.page.body_width();
        let standard = self.styles.find("paragraph", "Standard").is_some();
        let parent = standard.then_some("Standard");
        let mut entries: Vec<(String, Style)> = Vec::new();
        if self
            .styles
            .find("paragraph", "Contents_20_Heading")
            .is_none()
        {
            let heading = self.styles.find("paragraph", "Heading").is_some();
            let mut s = style_of(
                "Contents_20_Heading",
                "Contents Heading",
                "paragraph",
                if heading { Some("Heading") } else { parent },
            );
            s.children.push(props(
                "style:paragraph-properties",
                &[("fo:margin-top", "0.4cm"), ("fo:margin-bottom", "0.25cm")],
                Vec::new(),
            ));
            s.children.push(props(
                "style:text-properties",
                &[("fo:font-size", "16pt"), ("fo:font-weight", "bold")],
                Vec::new(),
            ));
            entries.push(("p".into(), s));
        }
        for level in 1..=levels.clamp(1, 6) {
            let name = format!("Contents_20_{level}");
            if self.styles.find("paragraph", &name).is_some() {
                continue;
            }
            let indent = f32::from(level - 1) * 14.17;
            let tabs = Slot::odf(
                Some("style:tab-stops"),
                format!(
                    "<style:tab-stops><style:tab-stop style:position=\"{}\" style:type=\"right\" style:leader-style=\"dotted\" style:leader-text=\".\"/></style:tab-stops>",
                    cm((width - indent - 2.0).max(20.0))
                ),
            );
            let mut s = style_of(&name, &format!("Contents {level}"), "paragraph", parent);
            s.children.push(props(
                "style:paragraph-properties",
                &[("fo:margin-left", &cm(indent))],
                vec![tabs],
            ));
            entries.push(("p".into(), s));
        }
        if self.styles.find("text", LINK_STYLE).is_none() {
            entries.push(("t".into(), style_of(LINK_STYLE, "Index Link", "text", None)));
        }
        for (_, s) in entries {
            let tag = format!(
                "{}:{}",
                s.attrs.get("style:family").unwrap_or("paragraph"),
                s.attrs.get("style:name").unwrap_or_default()
            );
            let entry = StyleEntry::Style(s);
            self.mint_style(&tag, entry);
        }
    }

    fn toc_ids(tocs: &[Toc]) -> HashSet<String> {
        tocs.iter()
            .flat_map(|t| {
                t.title
                    .iter()
                    .cloned()
                    .chain(t.entries.iter().map(|e| e.id.clone()))
            })
            .collect()
    }

    /// Run up to two passes: write the entries, lay out, read the pages
    /// again. The caret goes where `keep` says (a paragraph and offset) if it
    /// is still there. Any dirty pages produced by intermediate relayouts are
    /// merged into the returned outcome so views always redraw them.
    /// Apply `cfg` to the document's existing TOC(s) inside an open CRDT transaction.
    /// Returns true if a TOC was updated (caller should run `settle_tocs` after `sync()`).
    pub(crate) fn apply_toc_in_tx(&mut self, cfg: &TocSettings) -> bool {
        let tocs = self.tocs();
        let Some(first_toc) = tocs.first() else {
            return false;
        };
        let levels = cfg.levels.clamp(1, 6);
        let title_str = if cfg.title.trim().is_empty() {
            TITLE
        } else {
            cfg.title.trim()
        };
        let toc_style = TocStyle::from_settings(cfg);
        let new_source = skriv_model::toc_source_with(levels, title_str, cfg.show_pages);
        self.ensure_toc_styles(levels);
        self.crdt
            .set_container_prop(&first_toc.id, TOC_SOURCE, Some(&new_source));
        if let Ok(json) = serde_json::to_string(&toc_style) {
            self.crdt
                .set_container_prop(&first_toc.id, TOC_STYLE, Some(&json));
        }
        if (first_toc.title_text != title_str || first_toc.style != toc_style)
            && let Some(old_title_id) = first_toc.title.first()
        {
            let new_title = title_para(title_str, &toc_style);
            self.crdt.insert_para_after(old_title_id, &new_title);
            for tid in &first_toc.title {
                self.crdt.delete_block(tid);
            }
        }
        true
    }

    pub(crate) fn settle_toc_passes(&mut self) -> Vec<usize> {
        let mut prior_dirty = Vec::new();
        for pass in 0..2 {
            let tocs = self.tocs();
            let skip = Self::toc_ids(&tocs);
            let mut any = false;
            for t in &tocs {
                any |= self.write_entries(t, &skip);
            }
            if !any {
                break;
            }
            let hint = self.sync();
            if pass == 0 {
                prior_dirty.extend(self.relayout(&hint));
            }
        }
        prior_dirty
    }

    pub(crate) fn settle_tocs(
        &mut self,
        keep: Option<(String, usize)>,
        first: Option<usize>,
        mut prior_dirty: Vec<usize>,
    ) -> Outcome {
        for pass in 0..2 {
            let tocs = self.tocs();
            let skip = Self::toc_ids(&tocs);
            let mut any = false;
            for t in &tocs {
                any |= self.write_entries(t, &skip);
            }
            if !any {
                break;
            }
            let hint = self.sync();
            if pass == 0 {
                prior_dirty.extend(self.relayout(&hint));
            }
        }
        let caret = keep
            .as_ref()
            .and_then(|(id, off)| self.flat_of_text(id).map(|f| (f, *off)))
            .or(first.map(|f| (f, 0)))
            .unwrap_or(self.caret);
        let mut out = self.finish(EditHint::Full, true, caret);
        if !prior_dirty.is_empty() {
            out.dirty.extend(prior_dirty);
            out.dirty.retain(|p| *p < out.pages);
            out.dirty.sort_unstable();
            out.dirty.dedup();
        }
        out
    }

    /// A new table of contents at `at`: before the paragraph if the caret
    /// is at its start, else after it. Its entries are the headings 1 to 3
    /// with their pages. One undo step.
    pub fn insert_toc(&mut self, at: Pos, now: f64) -> Outcome {
        self.insert_toc_with(at, &TocSettings::default(), now)
    }

    /// A new table of contents at `at` with explicit title, heading depth, and
    /// page-number visibility. One undo step.
    pub fn insert_toc_with(&mut self, at: Pos, cfg: &TocSettings, now: f64) -> Outcome {
        let Some((pid, _)) = self.body_at(at.0) else {
            return self.refuse(LOCKED);
        };
        let l = self.crdt.read();
        let Some(anchor) = crate::tables::top_level_of(&l, &pid) else {
            return self.refuse(LOCKED);
        };
        let before = at.1 == 0;
        let levels = cfg.levels.clamp(1, 6);
        let title_str = if cfg.title.trim().is_empty() {
            TITLE
        } else {
            cfg.title.trim()
        };
        let mut names = Vec::new();
        for n in &l.body {
            if let LNode::Container { props, .. } = n
                && let Some(name) = props.get("text:name")
            {
                names.push(name.clone());
            }
        }
        let n = (1..)
            .find(|n| !names.contains(&format!("{TITLE}{n}")))
            .expect("a free name");
        let name = format!("{TITLE}{n}");
        let toc_style = TocStyle::from_settings(cfg);
        let mut sprops = Props::new();
        sprops.insert("text:name".into(), name.clone());
        sprops.insert("text:protected".into(), "true".into());
        sprops.insert(
            TOC_SOURCE.into(),
            skriv_model::toc_source_with(levels, title_str, cfg.show_pages),
        );
        if let Ok(json) = serde_json::to_string(&toc_style) {
            sprops.insert(TOC_STYLE.into(), json);
        }
        sprops.insert(
            TOC_TITLE_ATTRS.into(),
            format!(" text:name=\"{name}_Head\""),
        );
        let title = title_para(title_str, &toc_style);
        let node = container("section", sprops, vec![LNode::Para(title)]);
        self.begin(Kind::Structure, at, now);
        self.ensure_toc_styles(levels);
        let ok = if before {
            self.crdt.insert_before(&anchor, &node)
        } else {
            self.crdt.insert_after(&anchor, &node)
        };
        if !ok {
            self.end_group();
            return self.refuse(LOCKED);
        }
        let hint = self.sync();
        let dirty = self.relayout(&hint);
        self.settle_tocs(Some((pid, at.1)), None, dirty)
    }

    /// Reconfigure the document's table of contents (title, heading levels,
    /// page numbers) and refresh its entries in one undo step.
    pub fn configure_toc(&mut self, cfg: &TocSettings, now: f64) -> Outcome {
        let tocs = self.tocs();
        let Some(first_toc) = tocs.first() else {
            return self.refuse("there is no table of contents");
        };
        let levels = cfg.levels.clamp(1, 6);
        let title_str = if cfg.title.trim().is_empty() {
            TITLE
        } else {
            cfg.title.trim()
        };
        let toc_style = TocStyle::from_settings(cfg);
        let new_source = skriv_model::toc_source_with(levels, title_str, cfg.show_pages);
        let caret = self.caret;
        let skip = Self::toc_ids(&tocs);
        let keep = self
            .input
            .paras()
            .get(caret.0)
            .filter(|p| !skip.contains(&p.id))
            .map(|p| (p.id.clone(), caret.1));
        let first = self.input.paras().iter().position(|p| skip.contains(&p.id));

        self.begin(Kind::Structure, caret, now);
        self.ensure_toc_styles(levels);
        self.crdt
            .set_container_prop(&first_toc.id, TOC_SOURCE, Some(&new_source));
        if let Ok(json) = serde_json::to_string(&toc_style) {
            self.crdt
                .set_container_prop(&first_toc.id, TOC_STYLE, Some(&json));
        }
        // Update the title paragraph if title text or styling changed.
        if (first_toc.title_text != title_str || first_toc.style != toc_style)
            && let Some(old_title_id) = first_toc.title.first()
        {
            let new_title = title_para(title_str, &toc_style);
            self.crdt.insert_para_after(old_title_id, &new_title);
            for tid in &first_toc.title {
                self.crdt.delete_block(tid);
            }
        }
        let hint = self.sync();
        let dirty = self.relayout(&hint);
        self.settle_tocs(keep, first, dirty)
    }

    /// Remove the document's table of contents in one undo step.
    pub fn remove_toc(&mut self, now: f64) -> Outcome {
        let tocs = self.tocs();
        let Some(first_toc) = tocs.first() else {
            return self.refuse("there is no table of contents");
        };
        let caret = self.caret;
        let skip = Self::toc_ids(&tocs);
        let keep = self
            .input
            .paras()
            .get(caret.0)
            .filter(|p| !skip.contains(&p.id))
            .map(|p| (p.id.clone(), caret.1));
        self.begin(Kind::Structure, caret, now);
        self.crdt.delete_block(&first_toc.id);
        self.crdt.commit();
        let hint = self.sync();
        let target = keep
            .and_then(|(id, off)| self.flat_of_text(&id).map(|f| (f, off)))
            .unwrap_or((0, 0));
        self.finish(hint, true, target)
    }

    /// Make the entries of every table of contents again from the headings
    /// and the pages they are on now. An up-to-date table is left as it is.
    /// One undo step.
    pub fn update_toc(&mut self, now: f64) -> Outcome {
        let tocs = self.tocs();
        if tocs.is_empty() {
            return self.refuse("there is no table of contents");
        }
        let skip = Self::toc_ids(&tocs);
        if !tocs.iter().any(|t| self.toc_stale(t, &skip)) {
            return Outcome {
                ok: true,
                pages: self.pages().pages.len(),
                caret: self.caret,
                ..Outcome::default()
            };
        }
        let caret = self.caret;
        let keep = self
            .input
            .paras()
            .get(caret.0)
            .filter(|p| !skip.contains(&p.id))
            .map(|p| (p.id.clone(), caret.1));
        let first = self.input.paras().iter().position(|p| skip.contains(&p.id));
        self.begin(Kind::Structure, caret, now);
        self.settle_tocs(keep, first, Vec::new())
    }

    /// Move the heading at `heading_flat` and its entire section subtree (all
    /// following blocks up to the next heading of equal or higher level) to
    /// sit immediately before `before_flat` (or at the end of the body if
    /// `None`). One undo step.
    pub fn move_section(
        &mut self,
        heading_flat: usize,
        before_flat: Option<usize>,
        now: f64,
    ) -> Outcome {
        let Some(level) = self
            .input
            .paras()
            .get(heading_flat)
            .and_then(|p| p.style.heading)
        else {
            return self.refuse("not a heading");
        };
        let Some(start_top) = self.top_at(heading_flat) else {
            return self.refuse(super::LOCKED);
        };
        let mut flat_cursor: usize = self.tops[..start_top].iter().map(|t| t.paras).sum();
        let mut end_top = start_top + 1;
        flat_cursor += self.tops[start_top].paras;
        while end_top < self.tops.len() {
            let next_paras = self.tops[end_top].paras;
            let hit_heading = (flat_cursor..flat_cursor + next_paras).any(|f| {
                self.input
                    .paras()
                    .get(f)
                    .and_then(|p| p.style.heading)
                    .is_some_and(|l| l <= level)
            });
            if hit_heading {
                break;
            }
            flat_cursor += next_paras;
            end_top += 1;
        }
        let target_top = match before_flat {
            Some(bf) => self.top_at(bf).unwrap_or(self.tops.len()),
            None => self.tops.len(),
        };
        if target_top >= start_top && target_top <= end_top {
            return self.refuse("nothing changed");
        }
        let move_ids: Vec<String> = self.tops[start_top..end_top]
            .iter()
            .map(|t| t.id.clone())
            .collect();
        let anchor_after: Option<String> = if target_top == 0 {
            None
        } else {
            self.tops.get(target_top - 1).map(|t| t.id.clone())
        };
        let head_id = move_ids[0].clone();

        self.begin(Kind::Structure, (heading_flat, 0), now);
        let mut prev = anchor_after;
        for id in &move_ids {
            match &prev {
                None => {
                    self.crdt.move_first(None, id);
                }
                Some(after) => {
                    self.crdt.move_block_after(id, after);
                }
            }
            prev = Some(id.clone());
        }
        self.crdt.commit();
        let hint = self.sync();
        let new_flat = self
            .input
            .paras()
            .iter()
            .position(|p| p.id == head_id)
            .unwrap_or(0);
        self.finish(hint, true, (new_flat, 0))
    }
}
