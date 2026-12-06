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

use skriv_crdt::CrdtDoc;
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
const TITLE: &str = "Indholdsfortegnelse";
const LINK_STYLE: &str = "Index_20_Link";

/// A table of contents in the document: the paragraphs of its title and of
/// its entries, and what it was made from.
struct Toc {
    title: Vec<String>,
    entries: Vec<Para>,
    source: String,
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

/// One entry: the heading's text, a tab and the page, all one link.
fn entry_para(style: &str, text: &str, mark: &str, page: usize) -> Para {
    let marks = BTreeMap::from([("link".to_owned(), link_json(&format!("#{mark}")))]);
    let mut tab = marks.clone();
    tab.insert("obj".into(), crate::parafmt::tab_json());
    Para {
        id: NodeId::mint().0,
        props: Props::from([("text:style-name".to_owned(), style.to_owned())]),
        runs: vec![
            Run {
                text: text.to_owned(),
                marks: marks.clone(),
            },
            Run {
                text: OBJ.to_string(),
                marks: tab,
            },
            Run {
                text: (page + 1).to_string(),
                marks,
            },
        ],
    }
}

/// The part of the entry that decides whether it needs writing again.
/// (Its paragraph style is not compared: a file may give each entry its own
/// automatic style, which is as good.)
fn same(a: &Para, b: &Para) -> bool {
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
    a.text() == b.text() && href(a) == href(b)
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
    let v = (f64::from(pt) / 28.346_456_692_9 * 1000.0).round() / 1000.0;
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
                    id: _,
                    kind,
                    props,
                    children,
                } if kind == "section" && props.contains_key(TOC_SOURCE) => {
                    let mut title = Vec::new();
                    let mut entries = Vec::new();
                    for c in children {
                        if let LNode::Para(p) = c {
                            if p.props.contains_key(TOC_TITLE) {
                                title.push(p.id.clone());
                            } else {
                                entries.push(p.clone());
                            }
                        }
                    }
                    Some(Toc {
                        title,
                        entries,
                        source: props.get(TOC_SOURCE).cloned().unwrap_or_default(),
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
    fn entries_for(toc: &Toc, hs: &[Heading]) -> Vec<Para> {
        hs.iter()
            .map(|h| entry_para(&entry_style(&toc.source, h.level), &h.text, &h.mark, h.page))
            .collect()
    }

    /// Whether `toc`'s entries differ from what the headings and the layout
    /// give now.
    fn toc_stale(&self, toc: &Toc, skip: &HashSet<String>) -> bool {
        let hs = self.headings(source_levels(&toc.source), skip);
        let new = Self::entries_for(toc, &hs);
        new.len() != toc.entries.len() || new.iter().zip(&toc.entries).any(|(a, b)| !same(a, b))
    }

    /// Write `toc`'s entries again, and the bookmarks they point at.
    fn write_entries(&mut self, toc: &Toc, skip: &HashSet<String>) -> bool {
        let hs = self.headings(source_levels(&toc.source), skip);
        let new = Self::entries_for(toc, &hs);
        if new.len() == toc.entries.len() && new.iter().zip(&toc.entries).all(|(a, b)| same(a, b)) {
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
    fn ensure_toc_styles(&mut self) {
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
        for level in 1..=LEVELS {
            let name = format!("Contents_20_{level}");
            if self.styles.find("paragraph", &name).is_some() {
                continue;
            }
            let indent = f32::from(level - 1) * 14.17;
            let tabs = Slot::odf(
                Some("style:tab-stops"),
                format!(
                    "<style:tab-stops><style:tab-stop style:position=\"{}\" style:type=\"right\" style:leader-style=\"dotted\" style:leader-text=\".\"/></style:tab-stops>",
                    cm(width - indent)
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
    /// is still there.
    fn settle_tocs(&mut self, keep: Option<(String, usize)>, first: Option<usize>) -> Outcome {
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
                self.relayout(&hint);
            }
        }
        let caret = keep
            .as_ref()
            .and_then(|(id, off)| self.flat_of_text(id).map(|f| (f, *off)))
            .or(first.map(|f| (f, 0)))
            .unwrap_or(self.caret);
        self.finish(EditHint::Full, true, caret)
    }

    /// A new table of contents at `at`: before the paragraph if the caret
    /// is at its start, else after it. Its entries are the headings 1 to 3
    /// with their pages. One undo step.
    pub fn insert_toc(&mut self, at: Pos, now: f64) -> Outcome {
        let Some((pid, _)) = self.body_at(at.0) else {
            return self.refuse(LOCKED);
        };
        let l = self.crdt.read();
        let Some(anchor) = crate::tables::top_level_of(&l, &pid) else {
            return self.refuse(LOCKED);
        };
        let before = at.1 == 0;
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
        let mut sprops = Props::new();
        sprops.insert("text:name".into(), name.clone());
        sprops.insert("text:protected".into(), "true".into());
        sprops.insert(TOC_SOURCE.into(), skriv_model::toc_source(LEVELS, TITLE));
        sprops.insert(
            TOC_TITLE_ATTRS.into(),
            format!(" text:name=\"{name}_Head\""),
        );
        let title = Para {
            id: NodeId::mint().0,
            props: Props::from([
                (
                    "text:style-name".to_owned(),
                    "Contents_20_Heading".to_owned(),
                ),
                (TOC_TITLE.to_owned(), "1".to_owned()),
            ]),
            runs: vec![Run {
                text: TITLE.into(),
                marks: BTreeMap::new(),
            }],
        };
        let node = container("section", sprops, vec![LNode::Para(title)]);
        self.begin(Kind::Structure, at, now);
        self.ensure_toc_styles();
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
        self.relayout(&hint);
        self.settle_tocs(Some((pid, at.1)), None)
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
        self.settle_tocs(keep, first)
    }
}
