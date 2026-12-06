// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A small owned XML tree for the OOXML parts, and a string writer.
//!
//! Names are normalised to a fixed prefix per namespace (`w:p`, `r:id`,
//! `wp:inline`), whatever prefix the producer chose, so the readers match on
//! plain strings. Transitional and strict namespace URIs map to the same
//! prefix. Unknown namespaces keep their own prefix.

use crate::Error;
use quick_xml::Reader;
use quick_xml::events::Event;

/// (URI, canonical prefix). Strict variants are listed too.
const NAMESPACES: &[(&str, &str)] = &[
    (
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
        "w",
    ),
    ("http://purl.oclc.org/ooxml/wordprocessingml/main", "w"),
    (
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        "r",
    ),
    (
        "http://purl.oclc.org/ooxml/officeDocument/relationships",
        "r",
    ),
    (
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
        "wp",
    ),
    (
        "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing",
        "wp",
    ),
    ("http://schemas.openxmlformats.org/drawingml/2006/main", "a"),
    ("http://purl.oclc.org/ooxml/drawingml/main", "a"),
    (
        "http://schemas.openxmlformats.org/drawingml/2006/picture",
        "pic",
    ),
    ("http://purl.oclc.org/ooxml/drawingml/picture", "pic"),
    (
        "http://schemas.openxmlformats.org/markup-compatibility/2006",
        "mc",
    ),
    (
        "http://schemas.openxmlformats.org/package/2006/relationships",
        "rel",
    ),
    (
        "http://schemas.openxmlformats.org/package/2006/content-types",
        "ct",
    ),
    (
        "http://schemas.openxmlformats.org/package/2006/metadata/core-properties",
        "cp",
    ),
    ("http://purl.org/dc/elements/1.1/", "dc"),
    ("http://purl.org/dc/terms/", "dcterms"),
    (
        "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
        "wps",
    ),
    (
        "http://schemas.openxmlformats.org/officeDocument/2006/math",
        "m",
    ),
    ("urn:schemas-microsoft-com:vml", "v"),
    ("urn:schemas-microsoft-com:office:office", "o"),
    ("http://www.w3.org/XML/1998/namespace", "xml"),
];

/// A node's attribute: canonical name and decoded value.
pub type Attr = (String, String);

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
    /// Concatenated character data directly inside this element.
    pub text: String,
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// `w:val`, the attribute most property elements carry.
    pub fn val(&self) -> Option<&str> {
        self.attr("w:val")
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// An on/off property element: absent is `None`; present without a
    /// value, or with a true value, is on.
    pub fn flag(&self, name: &str) -> Option<bool> {
        let c = self.child(name)?;
        Some(!matches!(c.val(), Some("0" | "false" | "off" | "none")))
    }

    pub fn int(&self, attr: &str) -> Option<i64> {
        self.attr(attr).and_then(|v| v.trim().parse().ok())
    }

    pub fn child_val(&self, name: &str) -> Option<&str> {
        self.child(name).and_then(Node::val)
    }

    /// All text below this element.
    pub fn all_text(&self) -> String {
        let mut s = self.text.clone();
        for c in &self.children {
            s.push_str(&c.all_text());
        }
        s
    }

    /// First descendant (depth first) with this name.
    pub fn find(&self, name: &str) -> Option<&Node> {
        for c in &self.children {
            if c.name == name {
                return Some(c);
            }
            if let Some(f) = c.find(name) {
                return Some(f);
            }
        }
        None
    }
}

fn canonical(qname: &str, scope: &[(String, String)], is_attr: bool) -> String {
    let (prefix, local) = match qname.split_once(':') {
        Some((p, l)) => (p, l),
        None => ("", qname),
    };
    if prefix.is_empty() && is_attr {
        return local.to_owned();
    }
    let uri = scope
        .iter()
        .rev()
        .find(|(p, _)| p == prefix)
        .map(|(_, u)| u.as_str());
    match uri {
        Some(u) => match NAMESPACES.iter().find(|(n, _)| *n == u) {
            Some((_, p)) => format!("{p}:{local}"),
            None if prefix.is_empty() => local.to_owned(),
            None => qname.to_owned(),
        },
        None if prefix == "xml" => format!("xml:{local}"),
        None => qname.to_owned(),
    }
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        _ => return None,
    })
}

/// The deepest element nesting `parse` accepts. Word itself never nests past
/// a few dozen levels; the readers recurse on nesting (and so does dropping
/// the tree), and the wasm stack is about 1 MB, so this bounds all of them.
pub const MAX_DEPTH: usize = 200;

pub fn parse(src: &str) -> Result<Node, Error> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut reader = Reader::from_str(src);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;
    let mut stack: Vec<Node> = Vec::new();
    // Namespace declarations in force: (prefix, uri), with a mark per element.
    let mut scope: Vec<(String, String)> = Vec::new();
    let mut marks: Vec<usize> = Vec::new();
    let mut root: Option<Node> = None;
    let bad = |e: &dyn std::fmt::Display| Error::Xml(e.to_string());

    fn close(
        stack: &mut Vec<Node>,
        scope: &mut Vec<(String, String)>,
        marks: &mut Vec<usize>,
        root: &mut Option<Node>,
    ) {
        if let Some(n) = stack.pop() {
            if let Some(m) = marks.pop() {
                scope.truncate(m);
            }
            match stack.last_mut() {
                Some(p) => p.children.push(n),
                None => {
                    if root.is_none() {
                        *root = Some(n);
                    }
                }
            }
        }
    }

    loop {
        let ev = reader.read_event().map_err(|e| bad(&e))?;
        match ev {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let mut raw: Vec<(String, String)> = Vec::new();
                for a in e.attributes().with_checks(false) {
                    let a = a.map_err(|e| bad(&e))?;
                    let k = a.key.as_ref().to_owned();
                    let v = a
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(|e| bad(&e))?
                        .into_owned();
                    raw.push((k, v));
                }
                if stack.len() >= MAX_DEPTH {
                    return Err(Error::Xml("elements nested too deeply".into()));
                }
                marks.push(scope.len());
                for (k, v) in &raw {
                    if k == "xmlns" {
                        scope.push((String::new(), v.clone()));
                    } else if let Some(p) = k.strip_prefix("xmlns:") {
                        scope.push((p.to_owned(), v.clone()));
                    }
                }
                let qn = e.name().as_ref().to_owned();
                stack.push(Node {
                    name: canonical(&qn, &scope, false),
                    attrs: raw
                        .iter()
                        .filter(|(k, _)| k != "xmlns" && !k.starts_with("xmlns:"))
                        .map(|(k, v)| (canonical(k, &scope, true), v.clone()))
                        .collect(),
                    children: Vec::new(),
                    text: String::new(),
                });
                if matches!(ev, Event::Empty(_)) {
                    close(&mut stack, &mut scope, &mut marks, &mut root);
                }
            }
            Event::End(_) => close(&mut stack, &mut scope, &mut marks, &mut root),
            Event::Text(t) => {
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(&t.xml10_content());
                }
            }
            Event::CData(t) => {
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(&t.xml10_content());
                }
            }
            Event::GeneralRef(r) => {
                if let Some(n) = stack.last_mut() {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        n.text.push(c);
                    } else if let name = r.xml10_content()
                        && let Some(c) = entity(&name)
                    {
                        n.text.push(c);
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(Error::Xml("unclosed element".into()));
    }
    root.ok_or_else(|| Error::Xml("no root element".into()))
}

// ---------------------------------------------------------------- writing

pub fn esc_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // Control characters other than tab, LF, CR are not XML.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
}

pub fn esc_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
}

pub fn text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    esc_text(s, &mut o);
    o
}

pub fn attr(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    esc_attr(s, &mut o);
    o
}

/// A streaming element writer into a string: `open`, `attr`, `close`.
/// Used for the parts we write, where order is ours to keep.
#[derive(Default)]
pub struct Out {
    pub s: String,
}

impl Out {
    pub fn new() -> Self {
        Out::default()
    }

    /// `<name a="v" .../>` or the start tag when `children` is true.
    pub fn el(&mut self, name: &str, attrs: &[(&str, &str)], children: bool) {
        self.s.push('<');
        self.s.push_str(name);
        for (k, v) in attrs {
            self.s.push(' ');
            self.s.push_str(k);
            self.s.push_str("=\"");
            esc_attr(v, &mut self.s);
            self.s.push('"');
        }
        self.s.push_str(if children { ">" } else { "/>" });
    }

    pub fn start(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.el(name, attrs, true);
    }

    pub fn empty(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.el(name, attrs, false);
    }

    pub fn end(&mut self, name: &str) {
        self.s.push_str("</");
        self.s.push_str(name);
        self.s.push('>');
    }

    pub fn text(&mut self, t: &str) {
        esc_text(t, &mut self.s);
    }

    pub fn raw(&mut self, r: &str) {
        self.s.push_str(r);
    }
}
