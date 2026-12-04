// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Hyperlinks: adding, editing and removing the link on a stretch of text,
//! reading the link at a caret, and which addresses are allowed.
//!
//! A link is a `link` mark on the characters it covers, in the CRDT: the
//! mark's value is the JSON of a `text:a` (its attributes, and the source
//! `xml:id` where the file had one), so it merges like bold does and is
//! written back as `text:a` (ODT) or `w:hyperlink` with a relationship
//! (DOCX). Marks don't grow when someone types at the edge of a link. A link
//! is one undo step.
//!
//! Only `http`, `https` and `mailto` addresses are made, plus `#name` for a
//! bookmark of the document. Anything else with a scheme (`javascript:`,
//! `data:`, `file:` and the rest) is refused, and the view only opens
//! addresses that pass [`openable`].

use serde::Serialize;
use skriv_crdt::CrdtDoc;
use skriv_crdt::logical::{OBJ, Para};
use skriv_layout::input::Snap;
use skriv_model::{Attrs, Inline, StyleChild, StyleEntry};

use super::{Editor, Kind, LOCKED, Outcome, Pos};

/// Why an address was refused: `empty`, `space` or `scheme`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    Empty,
    Space,
    Scheme,
}

impl LinkError {
    pub fn code(self) -> &'static str {
        match self {
            LinkError::Empty => "empty",
            LinkError::Space => "space",
            LinkError::Scheme => "scheme",
        }
    }
}

const MAX_HREF: usize = 2000;

/// The scheme of `s` (`https` in `https://x`), lower-cased, if it starts
/// with one.
fn scheme_of(s: &str) -> Option<String> {
    let colon = s.find(':')?;
    let head = &s[..colon];
    let mut chars = head.chars();
    let first = chars.next()?;
    (first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')))
    .then(|| head.to_ascii_lowercase())
}

/// The address to store for what someone typed: trimmed, with a missing
/// scheme added (`example.dk` is `https://example.dk`, `a@b.dk` is
/// `mailto:a@b.dk`). Only `http`, `https`, `mailto` and `#bookmark` are
/// allowed; white space and control characters (which can hide a scheme:
/// `java<tab>script:`) are not.
pub fn check_href(raw: &str) -> Result<String, LinkError> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(LinkError::Empty);
    }
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) || s.chars().count() > MAX_HREF {
        return Err(LinkError::Space);
    }
    if let Some(name) = s.strip_prefix('#') {
        return if name.is_empty() {
            Err(LinkError::Empty)
        } else {
            Ok(s.to_owned())
        };
    }
    match scheme_of(s) {
        Some(scheme) => {
            let rest = &s[scheme.len() + 1..];
            match scheme.as_str() {
                "http" | "https" => {
                    let host = rest.strip_prefix("//").unwrap_or("");
                    if host.is_empty() || host.starts_with('/') {
                        return Err(LinkError::Empty);
                    }
                    Ok(format!("{scheme}:{rest}"))
                }
                "mailto" => {
                    if rest.is_empty() || rest.starts_with('?') {
                        return Err(LinkError::Empty);
                    }
                    Ok(format!("mailto:{rest}"))
                }
                _ => Err(LinkError::Scheme),
            }
        }
        None if s.starts_with('/') || s.starts_with('\\') => Err(LinkError::Scheme),
        None if s.contains('@') && !s.contains('/') => Ok(format!("mailto:{s}")),
        None => Ok(format!("https://{s}")),
    }
}

/// Whether the view may open `href` in a new tab: `http`, `https` or
/// `mailto`, as stored (a file can hold anything).
pub fn openable(href: &str) -> bool {
    let s = href.trim();
    !s.chars().any(|c| c.is_whitespace() || c.is_control())
        && matches!(
            scheme_of(s).as_deref(),
            Some("http" | "https" | "mailto")
        )
        && check_href(s).is_ok()
}

/// Whether `href` may be stored as it is (pasted text carries addresses
/// nobody checked): openable, or a `#bookmark`.
pub(crate) fn storable(href: &str) -> bool {
    openable(href) || (href.len() > 1 && href.starts_with('#') && check_href(href).is_ok())
}

/// The link at a caret, with its extent.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct LinkInfo {
    pub href: String,
    /// The link's text.
    pub text: String,
    /// Where it starts and ends in the paragraph, in layout offsets.
    pub from: usize,
    pub to: usize,
    /// A `#bookmark` of the document.
    pub internal: bool,
    /// The view may open it in a new tab (see [`openable`]).
    pub safe: bool,
}

/// The `link` mark's value for each CRDT position of a paragraph.
fn link_chars(lp: &Para) -> Vec<Option<&str>> {
    let mut v = Vec::with_capacity(lp.len());
    for r in &lp.runs {
        let m = r.marks.get("link").map(String::as_str);
        v.extend(r.text.chars().map(|_| m));
    }
    v
}

fn attrs_of(json: &str) -> Option<Attrs> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    serde_json::from_value(v["attrs"].clone()).ok()
}

pub(crate) fn href_of(json: &str) -> String {
    attrs_of(json)
        .and_then(|a| a.get("xlink:href").map(str::to_owned))
        .unwrap_or_default()
}

/// The mark value for a link to `href`: the attributes of `old` (the link
/// being edited) with the new address, or LibreOffice's own for a new link.
pub(crate) fn link_json(old: Option<&str>, href: &str) -> String {
    let mut attrs = old.and_then(attrs_of).unwrap_or_default();
    if attrs.get("xlink:type").is_none() {
        attrs.set("xlink:type", "simple");
    }
    attrs.set("xlink:href", href);
    if attrs.get("text:style-name").is_none() {
        attrs.set("text:style-name", LINK_STYLE);
        attrs.set("text:visited-style-name", VISITED_STYLE);
    }
    // A link cut in two is two links: the source ID stays with neither.
    serde_json::json!({"id": null, "attrs": attrs}).to_string()
}

const LINK_STYLE: &str = "Internet_20_link";
const VISITED_STYLE: &str = "Visited_20_Internet_20_Link";

fn char_style(name: &str, display: &str, color: &str) -> StyleEntry {
    let mut a = Attrs::default();
    a.set("style:name", name);
    a.set("style:display-name", display);
    a.set("style:family", "text");
    let mut p = Attrs::default();
    p.set("fo:color", color);
    p.set("style:text-underline-style", "solid");
    p.set("style:text-underline-width", "auto");
    p.set("style:text-underline-color", "font-color");
    StyleEntry::Style(skriv_model::Style {
        meta: skriv_model::NodeMeta::new(),
        default: false,
        attrs: a,
        children: vec![StyleChild::Props(skriv_model::PropertySet {
            meta: skriv_model::NodeMeta::new(),
            name: "style:text-properties".into(),
            attrs: p,
            children: Vec::new(),
        })],
    })
}

impl Editor {
    /// The link the caret is in or touches (the character after it, else
    /// the one before), with its whole extent. Also in paragraphs the
    /// editor can't change (a table of contents).
    pub fn link_at(&self, at: Pos) -> Option<LinkInfo> {
        let paras = self.input.all_paras();
        let p = paras.get(at.0)?;
        let lp = self.crdt.para(&p.id)?;
        let chars = link_chars(&lp);
        let pos = p.map.to_pos(at.1.min(p.map.len()), true, Snap::After);
        let i = if chars.get(pos).copied().flatten().is_some() {
            pos
        } else if pos > 0 && chars.get(pos - 1).copied().flatten().is_some() {
            pos - 1
        } else {
            return None;
        };
        let value = chars[i]?;
        let (mut s, mut e) = (i, i + 1);
        while s > 0 && chars[s - 1] == Some(value) {
            s -= 1;
        }
        while e < chars.len() && chars[e] == Some(value) {
            e += 1;
        }
        let (from, to) = (p.map.to_offset(s), p.map.to_offset(e));
        let href = href_of(value);
        Some(LinkInfo {
            text: p.text.chars().skip(from).take(to - from).collect(),
            internal: href.starts_with('#'),
            safe: openable(&href),
            href,
            from,
            to,
        })
    }

    /// Where the bookmark `name` is (flat paragraph and offset), if the
    /// document has it.
    pub fn bookmark(&self, name: &str) -> Option<Pos> {
        for (flat, p) in self.input.all_paras().iter().enumerate() {
            let Some(lp) = self.crdt.para(&p.id) else {
                continue;
            };
            let mut at = 0;
            for r in &lp.runs {
                let n = r.text.chars().count();
                if r.text.starts_with(OBJ)
                    && let Some(j) = r.marks.get("obj")
                    && j.starts_with("{\"Bookmark\"")
                    && let Some(Inline::Bookmark(m)) = skriv_crdt::codec::parse_object(j)
                    && m.mark_name() == Some(name)
                {
                    return Some((flat, p.map.to_offset(at)));
                }
                at += n;
            }
        }
        None
    }

    /// Make the named link styles ("Internet link" and the visited one) if
    /// the document lacks them, so a link we make looks the same in
    /// LibreOffice and Word as it does here.
    fn ensure_link_styles(&mut self) {
        for (name, display, color) in [
            (LINK_STYLE, "Internet link", "#000080"),
            (VISITED_STYLE, "Visited Internet Link", "#800000"),
        ] {
            if self.styles.find("text", name).is_some() {
                continue;
            }
            let entry = char_style(name, display, color);
            let key = format!("named:{:05}", 90_000 + self.styles.named.len());
            self.crdt.put_style(&key, &skriv_crdt::codec::style_json(&entry));
            self.styles.named.push(entry);
            self.named_added = true;
        }
    }

    /// Link `a` to `b` to `href`, showing `text` (empty keeps the selected
    /// text; with nothing selected the text is typed at the caret, so it
    /// can't be empty). With the caret in a link and nothing selected, that
    /// link is edited: pass its extent from [`Editor::link_at`] as `a` and
    /// `b`. Across paragraphs the selection is linked as it is and `text`
    /// is not used. One undo step.
    pub fn set_link(&mut self, a: Pos, b: Pos, text: &str, href: &str, now: f64) -> Outcome {
        let href = match check_href(href) {
            Ok(h) => h,
            Err(e) => return self.refuse(e.code()),
        };
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if a.0 != b.0 {
            let ranges = self.ranges(a, b);
            if ranges.is_empty() {
                return self.refuse(LOCKED);
            }
            self.begin(Kind::Format, b, now);
            self.ensure_link_styles();
            for (_, pid, s, e) in &ranges {
                let old = self.link_mark_at(pid, *s);
                let json = link_json(old.as_deref(), &href);
                self.crdt.mark(pid, *s, *e, "link", Some(&json));
            }
            self.crdt.commit();
            for (flat, ..) in &ranges {
                self.rederive(*flat);
            }
            return self.finish(skriv_layout::EditHint::Full, true, b);
        }
        let Some((pid, map)) = self.para_at(a.0) else {
            return self.refuse(LOCKED);
        };
        let text: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .filter(|c| *c != OBJ)
            .collect();
        let (s, e) = if a == b {
            let at = map.to_pos(a.1.min(map.len()), true, Snap::After);
            (at, at)
        } else {
            (
                map.to_pos(a.1, true, Snap::Before),
                map.to_pos(b.1, false, Snap::After),
            )
        };
        let paras = self.input.all_paras();
        let current: String = paras
            .get(a.0)
            .map(|p| p.text.chars().skip(a.1).take(b.1 - a.1).collect())
            .unwrap_or_default();
        if text.is_empty() && e <= s {
            return self.refuse("a link needs text");
        }
        let retext = !text.is_empty() && text != current;
        let old = self.link_mark_at(&pid, s);
        self.begin(Kind::Structure, a, now);
        self.ensure_link_styles();
        let mut end = e;
        if retext {
            if e > s {
                self.crdt.delete_text(&pid, s, e - s);
            }
            if !self.crdt.insert_text(&pid, s, &text) {
                self.end_group();
                return self.refuse("the document refused the text");
            }
            end = s + text.chars().count();
        }
        let json = link_json(old.as_deref(), &href);
        self.crdt.mark(&pid, s, end, "link", Some(&json));
        self.crdt.commit();
        self.rederive(a.0);
        let caret = (a.0, self.map(a.0).to_offset(end));
        self.finish(self.hint(a.0), false, caret)
    }

    /// The `link` mark on the character at CRDT position `pos`.
    fn link_mark_at(&self, pid: &str, pos: usize) -> Option<String> {
        let lp = self.crdt.para(pid)?;
        lp.link_at(pos)
    }

    /// Take the link off `a` to `b`, or, with nothing selected, off the
    /// link at the caret (all of it). The text stays. One undo step.
    pub fn remove_link(&mut self, a: Pos, b: Pos, now: f64) -> Outcome {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let (a, b) = if a == b {
            match self.link_at(a) {
                Some(l) => ((a.0, l.from), (a.0, l.to)),
                None => return self.refuse("no link here"),
            }
        } else {
            (a, b)
        };
        let ranges = self.ranges(a, b);
        if ranges.is_empty() {
            return self.refuse(LOCKED);
        }
        self.begin(Kind::Format, b, now);
        for (_, pid, s, e) in &ranges {
            self.crdt.mark(pid, *s, *e, "link", None);
        }
        self.crdt.commit();
        for (flat, ..) in &ranges {
            self.rederive(*flat);
        }
        let hint = if a.0 == b.0 {
            self.hint(a.0)
        } else {
            skriv_layout::EditHint::Full
        };
        self.finish(hint, false, b)
    }
}
