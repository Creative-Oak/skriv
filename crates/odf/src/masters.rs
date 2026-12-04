// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A read-only parse of `styles.xml`'s page styles: master pages with
//! their headers and footers as model blocks, and the page layouts they
//! name. See [`skriv_model::MasterPage`].

use skriv_model::{HeaderFooter, MasterPage, PageLayout, PartKind};

use crate::import::Importer;
use crate::xml;

pub(crate) fn read(text: &str) -> Vec<MasterPage> {
    let Ok(tree) = xml::parse(text) else {
        return Vec::new();
    };
    let imp = Importer {
        src: text,
        tree: &tree,
        part: PartKind::Styles,
    };
    // Page layouts live in the automatic styles (and, in some writers, in
    // the named ones).
    let mut layouts = Vec::new();
    for holder in ["office:automatic-styles", "office:styles"] {
        let Some(h) = tree.child(tree.root, holder) else {
            continue;
        };
        for &c in tree.node(h).children() {
            let n = tree.node(c);
            if n.name() != Some("style:page-layout") {
                continue;
            }
            let props = |kind: &str| {
                tree.child(c, kind)
                    .and_then(|s| tree.child(s, "style:header-footer-properties"))
                    .map(|p| imp.attrs(p))
            };
            layouts.push(PageLayout {
                name: n.attr("style:name").unwrap_or("").to_owned(),
                usage: n.attr("style:page-usage").map(str::to_owned),
                attrs: tree
                    .child(c, "style:page-layout-properties")
                    .map(|p| imp.attrs(p))
                    .unwrap_or_default(),
                header: props("style:header-style"),
                footer: props("style:footer-style"),
            });
        }
    }
    let Some(ms) = tree.child(tree.root, "office:master-styles") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &m in tree.node(ms).children() {
        let n = tree.node(m);
        if n.name() != Some("style:master-page") {
            continue;
        }
        let part = |name: &str| {
            tree.child(m, name).map(|e| HeaderFooter {
                display: tree.node(e).attr("style:display") != Some("false"),
                blocks: imp.blocks(e),
            })
        };
        let layout_name = n.attr("style:page-layout-name").map(str::to_owned);
        out.push(MasterPage {
            name: n.attr("style:name").unwrap_or("").to_owned(),
            display_name: n.attr("style:display-name").map(str::to_owned),
            next: n.attr("style:next-style-name").map(str::to_owned),
            layout: layout_name
                .as_deref()
                .and_then(|l| layouts.iter().find(|p| p.name == l))
                .cloned(),
            layout_name,
            header: part("style:header"),
            header_left: part("style:header-left"),
            header_first: part("style:header-first"),
            footer: part("style:footer"),
            footer_left: part("style:footer-left"),
            footer_first: part("style:footer-first"),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Writing: edits to the page styles in a written `styles.xml`.

use std::ops::Range;

use skriv_model::{Block, StyleEntry};

use crate::export::Writer;
use crate::xml::{Dialect, escape_attr};

/// The `style:master-page` children that hold header and footer content,
/// in the order ODF gives them.
pub const SLOTS: [&str; 6] = [
    "header",
    "header-left",
    "header-first",
    "footer",
    "footer-left",
    "footer-first",
];

/// A change to one header or footer of a master page.
#[derive(Clone, Debug, PartialEq)]
pub struct MasterEdit {
    /// `style:name` of the master page.
    pub master: String,
    /// One of [`SLOTS`].
    pub slot: String,
    /// The element is there but not shown (`style:display="false"`).
    pub display: bool,
    /// The content; `None`: the element is not in the file.
    pub blocks: Option<Vec<Block>>,
}

/// Attributes of `style:page-layout-properties` to set (or, with `None`,
/// remove), for the page layout `layout`.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutEdit {
    pub layout: String,
    pub attrs: Vec<(String, Option<String>)>,
}

fn attr_range(tag: &str, name: &str) -> Option<Range<usize>> {
    let pat = format!(" {name}=");
    let at = tag.find(&pat)?;
    let q = tag[at + pat.len()..].chars().next()?;
    let vs = at + pat.len() + 1;
    let ve = tag[vs..].find(q)? + vs;
    Some(at..ve + 1)
}

/// A start tag with attribute `name` set to `value`, or removed.
fn with_attr(tag: &str, name: &str, value: Option<&str>, d: Dialect) -> String {
    let (body, close) = match tag.strip_suffix("/>") {
        Some(b) => (b, "/>"),
        None => (tag.strip_suffix('>').unwrap_or(tag), ">"),
    };
    let mut body = body.trim_end().to_owned();
    if let Some(r) = attr_range(&body, name) {
        body.replace_range(r, "");
    }
    if let Some(v) = value {
        body.push_str(&format!(" {name}=\""));
        escape_attr(v, d, &mut body);
        body.push('"');
    }
    body.push_str(close);
    body
}

/// Apply `edits` and `layouts` to the written `styles.xml` `xml`. `blocks`
/// are written with `w` (whose sources are the file as read, so a paragraph
/// nobody touched is copied from there); the automatic styles they name
/// that `styles.xml` doesn't have yet come from `autos` (the content's).
pub(crate) fn apply(
    xml: String,
    edits: &[MasterEdit],
    layouts: &[LayoutEdit],
    autos: &[StyleEntry],
    mut w: Writer,
) -> String {
    let d = w.dialect;
    let mut xml = xml;
    for l in layouts {
        xml = apply_layout(&xml, l, d);
    }
    let mut needed: Vec<String> = Vec::new();
    for e in edits {
        let Ok(tree) = xml::parse(&xml) else { continue };
        let Some(ms) = tree.child(tree.root, "office:master-styles") else {
            continue;
        };
        let Some(m) = tree.node(ms).children().iter().copied().find(|&c| {
            let n = tree.node(c);
            n.name() == Some("style:master-page") && n.attr("style:name") == Some(&e.master)
        }) else {
            continue;
        };
        let tag = format!("style:{}", e.slot);
        let existing = tree.child(m, &tag);
        // The element's text.
        let render = |w: &mut Writer, start_tag: &str| -> Option<String> {
            let blocks = e.blocks.as_ref()?;
            w.out.clear();
            w.blocks(blocks);
            let inner = std::mem::take(&mut w.out);
            Some(format!("{start_tag}{inner}</{tag}>"))
        };
        let start = with_attr(
            &format!("<{tag}>"),
            "style:display",
            (!e.display).then_some("false"),
            d,
        );
        let (range, text) = match existing {
            Some(i) => {
                let n = tree.node(i);
                let st = if n.is_empty_element() {
                    start.clone()
                } else {
                    with_attr(
                        &xml[n.start..n.start_tag_end],
                        "style:display",
                        (!e.display).then_some("false"),
                        d,
                    )
                };
                (n.start..n.end, render(&mut w, &st).unwrap_or_default())
            }
            None => {
                let Some(text) = render(&mut w, &start) else {
                    continue;
                };
                // Before the first later slot, else after the last earlier one.
                let rank = SLOTS.iter().position(|s| *s == e.slot).unwrap_or(0);
                let later = SLOTS[rank + 1..]
                    .iter()
                    .find_map(|s| tree.child(m, &format!("style:{s}")));
                let earlier = SLOTS[..rank]
                    .iter()
                    .rev()
                    .find_map(|s| tree.child(m, &format!("style:{s}")));
                let at = match (later, earlier) {
                    (Some(i), _) => tree.node(i).start,
                    (None, Some(i)) => tree.node(i).end,
                    _ => {
                        let n = tree.node(m);
                        if n.is_empty_element() {
                            // `<style:master-page …/>`: open it up.
                            let open = xml[n.start..n.end].trim_end_matches("/>").to_owned();
                            let whole = format!("{open}>{text}</style:master-page>");
                            xml.replace_range(n.start..n.end, &whole);
                            collect_names(&text, &mut needed);
                            xml =
                                ensure_area_style(&xml, &e.master, e.slot.starts_with("footer"), d);
                            continue;
                        }
                        n.start_tag_end
                    }
                };
                (at..at, text)
            }
        };
        collect_names(&text, &mut needed);
        xml.replace_range(range, &text);
        // A header needs its space in the page layout.
        if e.blocks.is_some() && existing.is_none() {
            xml = ensure_area_style(&xml, &e.master, e.slot.starts_with("footer"), d);
        }
    }
    // Automatic styles the new content names that this part lacks.
    needed.sort();
    needed.dedup();
    let mut add = String::new();
    for name in needed {
        let have = xml.contains(&format!("style:name=\"{name}\""));
        if have {
            continue;
        }
        if let Some(e) = autos.iter().find(|e| match e {
            StyleEntry::Style(s) => s.name() == Some(name.as_str()),
            _ => false,
        }) {
            w.out.clear();
            w.style_entries(std::slice::from_ref(e));
            add.push_str(&std::mem::take(&mut w.out));
        }
    }
    if !add.is_empty() {
        xml = put_automatic(xml, &add);
    }
    xml
}

/// The style names a piece of text content refers to.
fn collect_names(text: &str, out: &mut Vec<String>) {
    for key in ["text:style-name=\"", "text:class-names=\""] {
        let mut rest = text;
        while let Some(i) = rest.find(key) {
            rest = &rest[i + key.len()..];
            if let Some(j) = rest.find('"') {
                out.push(rest[..j].to_owned());
                rest = &rest[j..];
            }
        }
    }
}

/// `add` at the end of `office:automatic-styles` (made if there is none).
fn put_automatic(mut xml: String, add: &str) -> String {
    if let Some(at) = xml.find("</office:automatic-styles>") {
        xml.insert_str(at, add);
    } else if let Some(at) = xml.find("<office:automatic-styles/>") {
        xml.replace_range(
            at..at + "<office:automatic-styles/>".len(),
            &format!("<office:automatic-styles>{add}</office:automatic-styles>"),
        );
    } else if let Some(at) = xml.find("<office:master-styles") {
        xml.insert_str(
            at,
            &format!("<office:automatic-styles>{add}</office:automatic-styles>"),
        );
    }
    xml
}

fn find_layout(tree: &xml::Tree, name: &str) -> Option<usize> {
    for holder in ["office:automatic-styles", "office:styles"] {
        let Some(h) = tree.child(tree.root, holder) else {
            continue;
        };
        for &c in tree.node(h).children() {
            let n = tree.node(c);
            if n.name() == Some("style:page-layout") && n.attr("style:name") == Some(name) {
                return Some(c);
            }
        }
    }
    None
}

fn apply_layout(xml: &str, l: &LayoutEdit, d: Dialect) -> String {
    let Ok(tree) = xml::parse(xml) else {
        return xml.to_owned();
    };
    let Some(pl) = find_layout(&tree, &l.layout) else {
        return xml.to_owned();
    };
    let mut out = xml.to_owned();
    match tree.child(pl, "style:page-layout-properties") {
        Some(p) => {
            let n = tree.node(p);
            let mut tag = xml[n.start..n.start_tag_end].to_owned();
            for (k, v) in &l.attrs {
                tag = with_attr(&tag, k, v.as_deref(), d);
            }
            out.replace_range(n.start..n.start_tag_end, &tag);
        }
        None => {
            let mut tag = "<style:page-layout-properties/>".to_owned();
            for (k, v) in &l.attrs {
                tag = with_attr(&tag, k, v.as_deref(), d);
            }
            let n = tree.node(pl);
            if n.is_empty_element() {
                let open = xml[n.start..n.end].trim_end_matches("/>").to_owned();
                out.replace_range(n.start..n.end, &format!("{open}>{tag}</style:page-layout>"));
            } else {
                out.insert_str(n.start_tag_end, &tag);
            }
        }
    }
    out
}

/// Give the page layout of master page `master` a `style:header-style` (or
/// footer style) with room for its content, if it has none.
fn ensure_area_style(xml: &str, master: &str, footer: bool, d: Dialect) -> String {
    let _ = d;
    let Ok(tree) = xml::parse(xml) else {
        return xml.to_owned();
    };
    let Some(ms) = tree.child(tree.root, "office:master-styles") else {
        return xml.to_owned();
    };
    let Some(layout) = tree.node(ms).children().iter().copied().find_map(|c| {
        let n = tree.node(c);
        (n.name() == Some("style:master-page") && n.attr("style:name") == Some(master))
            .then(|| n.attr("style:page-layout-name").map(str::to_owned))
            .flatten()
    }) else {
        return xml.to_owned();
    };
    let Some(pl) = find_layout(&tree, &layout) else {
        return xml.to_owned();
    };
    let kind = if footer {
        "style:footer-style"
    } else {
        "style:header-style"
    };
    if tree.child(pl, kind).is_some() {
        return xml.to_owned();
    }
    let add = format!(
        "<{kind}><style:header-footer-properties fo:min-height=\"0cm\" fo:margin-{}=\"0.2cm\"/></{kind}>",
        if footer { "top" } else { "bottom" }
    );
    let mut out = xml.to_owned();
    let n = tree.node(pl);
    if n.is_empty_element() {
        // `<style:page-layout …/>`: open it up.
        let open = xml[n.start..n.end].trim_end_matches("/>").to_owned();
        out.replace_range(n.start..n.end, &format!("{open}>{add}</style:page-layout>"));
        return out;
    }
    // Header style after the properties, footer style last.
    let at = if footer {
        tree.node(pl).end_tag_start
    } else {
        tree.child(pl, "style:footer-style")
            .map(|i| tree.node(i).start)
            .unwrap_or(tree.node(pl).end_tag_start)
    };
    out.insert_str(at, &add);
    out
}
