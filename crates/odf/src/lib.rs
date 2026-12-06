// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! ODT reader/writer: "projection with preservation" (ADR 0006).
//!
//! [`read`] turns a `.odt` into a [`skriv_model::Document`] whose nodes
//! remember their source bytes. [`Odt::write`] projects the model back to ODT:
//! clean nodes are copied verbatim, dirty ones are regenerated, unknown
//! content rides in slots, and untouched package parts are copied raw.
//!
//! Assumption (recorded in the Spike 1 results): elements are recognised by
//! their conventional prefixes (`text:`, `table:`, `style:` …). We check that
//! each prefix we rely on is bound to the right namespace URI on the root
//! element, and refuse the file otherwise rather than misread it.

pub mod export;
pub mod import;
mod masters;
pub use masters::{LayoutEdit, MasterEdit, SLOTS};
pub mod package;
pub mod xml;

use std::collections::HashMap;
use std::ops::Range;

use skriv_model::{Document, PartKind};

pub use export::{WriteOptions, WriteStats};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("xml: {0}")]
    Xml(String),
    #[error("not a text document: {0}")]
    NotText(String),
    #[error("namespace prefix {prefix} is bound to {found}, expected {expected}")]
    Namespace {
        prefix: String,
        found: String,
        expected: String,
    },
    #[error("unsupported: {0}")]
    Unsupported(String),
}

const NAMESPACES: &[(&str, &str)] = &[
    ("office", "urn:oasis:names:tc:opendocument:xmlns:office:1.0"),
    ("style", "urn:oasis:names:tc:opendocument:xmlns:style:1.0"),
    ("text", "urn:oasis:names:tc:opendocument:xmlns:text:1.0"),
    ("table", "urn:oasis:names:tc:opendocument:xmlns:table:1.0"),
    ("draw", "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"),
    (
        "fo",
        "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0",
    ),
    ("xlink", "http://www.w3.org/1999/xlink"),
    ("dc", "http://purl.org/dc/elements/1.1/"),
    ("meta", "urn:oasis:names:tc:opendocument:xmlns:meta:1.0"),
    (
        "svg",
        "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0",
    ),
    // skriv's own attributes on frames (`skriv:float`, `skriv:wrap`):
    // foreign attributes, which ODF consumers ignore.
    ("skriv", "urn:skriv:xmlns:odf:1.0"),
];

fn check_namespaces(tree: &xml::Tree) -> Result<(), Error> {
    for (k, v) in tree.root().attrs() {
        if let Some(prefix) = k.strip_prefix("xmlns:")
            && let Some((_, expected)) = NAMESPACES.iter().find(|(p, _)| *p == prefix)
            && v != expected
        {
            return Err(Error::Namespace {
                prefix: prefix.to_owned(),
                found: v.clone(),
                expected: (*expected).to_owned(),
            });
        }
    }
    Ok(())
}

/// A part's source text and the byte ranges the model fills on write.
struct Source {
    text: String,
    holes: Vec<Hole>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HoleKind {
    ContentAutoStyles,
    Body,
    NamedStyles,
    StylesAutoStyles,
    Meta,
}

struct Hole {
    kind: HoleKind,
    range: Range<usize>,
    /// Set for a container that was an empty element in the file (`<office:text/>`):
    /// the range is the whole element, and anything written into it is
    /// wrapped in this start and end tag. If nothing is written the element
    /// is copied as it was.
    wrap: Option<(String, String)>,
}

fn inner(tree: &xml::Tree, i: usize) -> Option<Range<usize>> {
    let n = tree.node(i);
    (!n.is_empty_element()).then_some(n.start_tag_end..n.end_tag_start)
}

/// The place in `text` where the children of element `i` are written: between
/// its tags, or, for an empty element, the element itself, which then gets
/// opened up when something is written into it. Without this, a blank
/// document from a minimal generator would silently lose everything typed
/// into it.
fn hole_of(text: &str, tree: &xml::Tree, i: usize, kind: HoleKind) -> Hole {
    if let Some(range) = inner(tree, i) {
        return Hole {
            kind,
            range,
            wrap: None,
        };
    }
    let n = tree.node(i);
    let tag = &text[n.start..n.end];
    let name = n.name().unwrap_or_default();
    let open = format!("{}>", tag.trim_end_matches("/>").trim_end());
    Hole {
        kind,
        range: n.start..n.end,
        wrap: Some((open, format!("</{name}>"))),
    }
}

/// A read document: the model plus what is needed to write it back faithfully.
pub struct Odt {
    pub doc: Document,
    package: package::Package,
    content: Source,
    styles: Option<Source>,
    meta: Option<Source>,
    /// Parts to add on write (pictures put in by the editor): name, bytes,
    /// media type. See [`Odt::set_added_parts`].
    added: Vec<(String, Vec<u8>, String)>,
    /// Parts to leave out on write: see [`Odt::set_dropped_parts`].
    dropped: Vec<String>,
    /// Changes to the page styles of `styles.xml`: see
    /// [`Odt::set_page_edits`].
    master_edits: Vec<MasterEdit>,
    layout_edits: Vec<LayoutEdit>,
}

/// The result of a write.
pub struct Written {
    pub bytes: Vec<u8>,
    pub content_xml: String,
    pub styles_xml: Option<String>,
    pub meta_xml: Option<String>,
    pub stats: WriteStats,
}

const ENCRYPTED: &[u8] = b"manifest:encryption-data";

pub fn read(bytes: Vec<u8>) -> Result<Odt, Error> {
    let package = package::Package::open(bytes)?;
    if let Some(m) = package.read("META-INF/manifest.xml")?
        && m.windows(ENCRYPTED.len()).any(|w| w == ENCRYPTED)
    {
        return Err(Error::Unsupported("encrypted document".into()));
    }
    let content_text = package
        .read_string("content.xml")?
        .ok_or_else(|| Error::NotText("no content.xml".into()))?;
    let mut doc = Document::default();

    let tree = xml::parse(&content_text)?;
    check_namespaces(&tree)?;
    let body = tree
        .path(&["office:body", "office:text"])
        .ok_or_else(|| Error::NotText("no office:body/office:text".into()))?;
    let mut holes = Vec::new();
    {
        let imp = import::Importer::new(&content_text, &tree, PartKind::Content);
        if let Some(auto) = tree.child(tree.root, "office:automatic-styles")
            && let Some(r) = inner(&tree, auto)
        {
            doc.styles.content_automatic = imp.style_entries(auto);
            holes.push(Hole {
                kind: HoleKind::ContentAutoStyles,
                range: r,
                wrap: None,
            });
        }
        doc.body = imp.blocks(body);
        holes.push(hole_of(&content_text, &tree, body, HoleKind::Body));
    }
    let content = Source {
        text: content_text,
        holes,
    };

    let styles = match package.read_string("styles.xml")? {
        None => None,
        Some(text) => {
            let tree = xml::parse(&text)?;
            check_namespaces(&tree)?;
            let imp = import::Importer::new(&text, &tree, PartKind::Styles);
            let mut holes = Vec::new();
            if let Some(s) = tree.child(tree.root, "office:styles") {
                doc.styles.named = imp.style_entries(s);
                holes.push(hole_of(&text, &tree, s, HoleKind::NamedStyles));
            }
            if let Some(s) = tree.child(tree.root, "office:automatic-styles") {
                doc.styles.styles_automatic = imp.style_entries(s);
                holes.push(hole_of(&text, &tree, s, HoleKind::StylesAutoStyles));
            }
            Some(Source { text, holes })
        }
    };

    let meta = match package.read_string("meta.xml")? {
        None => None,
        Some(text) => {
            let tree = xml::parse(&text)?;
            let imp = import::Importer::new(&text, &tree, PartKind::Meta);
            let mut holes = Vec::new();
            if let Some(m) = tree.child(tree.root, "office:meta") {
                doc.meta.entries = imp.meta_entries(m);
                holes.push(hole_of(&text, &tree, m, HoleKind::Meta));
            }
            Some(Source { text, holes })
        }
    };

    Ok(Odt {
        doc,
        package,
        content,
        styles,
        meta,
        added: Vec::new(),
        dropped: Vec::new(),
        master_edits: Vec::new(),
        layout_edits: Vec::new(),
    })
}

impl Odt {
    pub fn part_names(&self) -> &[String] {
        self.package.names()
    }

    /// The bytes of a part of the package (a picture, say), if it has one.
    pub fn part(&self, name: &str) -> Option<Vec<u8>> {
        self.package.read(name).ok().flatten()
    }

    /// Whether the package has a part of this name.
    pub fn has_part(&self, name: &str) -> bool {
        self.package.has(name)
    }

    /// The parts [`Odt::write`] adds to the package, each with its media
    /// type (entered in `META-INF/manifest.xml`): pictures that were put
    /// into the document and are used by it. A part the package already
    /// has is left as it is. Replaces what an earlier call set.
    pub fn set_added_parts(&mut self, parts: Vec<(String, Vec<u8>, String)>) {
        self.added = parts;
    }

    /// Parts [`Odt::write`] leaves out of the package (and the manifest):
    /// pictures skriv put in and the document no longer uses. Replaces what
    /// an earlier call set.
    pub fn set_dropped_parts(&mut self, parts: Vec<String>) {
        self.dropped = parts;
    }

    /// The media type the manifest gives a part, if it gives one.
    pub fn media_type(&self, name: &str) -> Option<String> {
        self.package.media_type(name).map(str::to_owned)
    }

    /// Changes to make to the page styles on write: headers and footers
    /// that were edited (written in place of the element in the file, or
    /// added or removed), and page layout properties. Everything else in
    /// `styles.xml` is as it was.
    pub fn set_page_edits(&mut self, masters: Vec<MasterEdit>, layouts: Vec<LayoutEdit>) {
        self.master_edits = masters;
        self.layout_edits = layouts;
    }

    /// The master pages in `styles.xml` with their page layouts, headers
    /// and footers: read-only (the document model and the writer don't
    /// see them; they stay in the source bytes). Empty if there are none.
    pub fn masters(&self) -> Vec<skriv_model::MasterPage> {
        self.styles
            .as_ref()
            .map_or_else(Vec::new, |s| masters::read(&s.text))
    }

    /// The original text of a part as read.
    pub fn source(&self, part: PartKind) -> Option<&str> {
        match part {
            PartKind::Content => Some(&self.content.text),
            PartKind::Styles => self.styles.as_ref().map(|s| s.text.as_str()),
            PartKind::Meta => self.meta.as_ref().map(|s| s.text.as_str()),
        }
    }

    pub fn write(&mut self) -> Result<Written, Error> {
        self.write_with(WriteOptions::default())
    }

    pub fn write_with(&mut self, opts: WriteOptions) -> Result<Written, Error> {
        skriv_model::propagate_dirty(&mut self.doc);
        let styles_src = self.styles.as_ref().map_or("", |s| s.text.as_str());
        let meta_src = self.meta.as_ref().map_or("", |s| s.text.as_str());
        let mut stats = WriteStats::default();

        let mut part = |src: &Source| -> Result<String, Error> {
            let mut w = export::Writer::new(&self.content.text, styles_src, meta_src, opts);
            w.dialect = xml::Dialect::detect(&src.text);
            let mut pos = 0;
            for h in &src.holes {
                w.out.push_str(&src.text[pos..h.range.start]);
                let before = w.out.len();
                if let Some((open, _)) = &h.wrap {
                    w.out.push_str(open);
                }
                let opened = w.out.len();
                match h.kind {
                    HoleKind::ContentAutoStyles => {
                        w.style_entries(&self.doc.styles.content_automatic)
                    }
                    HoleKind::Body => w.blocks(&self.doc.body),
                    HoleKind::NamedStyles => w.style_entries(&self.doc.styles.named),
                    HoleKind::StylesAutoStyles => {
                        w.style_entries(&self.doc.styles.styles_automatic)
                    }
                    HoleKind::Meta => w.meta_entries(&self.doc.meta.entries),
                }
                if let Some((_, close)) = &h.wrap {
                    if w.out.len() == opened {
                        // Nothing to put in: the empty element stays as it was.
                        w.out.truncate(before);
                        w.out.push_str(&src.text[h.range.clone()]);
                    } else {
                        w.out.push_str(close);
                    }
                }
                pos = h.range.end;
            }
            w.out.push_str(&src.text[pos..]);
            merge(&mut stats, w.stats);
            Ok(w.out)
        };

        let has = |s: &Source, k: HoleKind| s.holes.iter().any(|h| h.kind == k);
        let unplaced = |cond: bool, what: &str| -> Result<(), Error> {
            if cond {
                Err(Error::Unsupported(format!(
                    "{what} added to a document that had no place for it"
                )))
            } else {
                Ok(())
            }
        };
        // A file without automatic styles (or with an empty element for
        // them) gets an `office:automatic-styles` where ODF puts it.
        let content = if !self.doc.styles.content_automatic.is_empty()
            && !has(&self.content, HoleKind::ContentAutoStyles)
        {
            auto_styles_hole(&self.content)
        } else {
            None
        };
        let content_src = content.as_ref().unwrap_or(&self.content);
        unplaced(
            !self.doc.styles.content_automatic.is_empty()
                && !has(content_src, HoleKind::ContentAutoStyles),
            "automatic styles",
        )?;
        unplaced(
            !self.doc.meta.entries.is_empty() && self.meta.is_none(),
            "metadata",
        )?;

        let mut content_xml = part(content_src)?;
        declare_namespaces(&mut content_xml);
        if content_xml != self.content.text {
            declare_fonts(&mut content_xml);
        }
        let mut styles_xml = self.styles.as_ref().map(&mut part).transpose()?;
        if let (Some(x), Some(src)) = (styles_xml.take(), &self.styles) {
            styles_xml = Some(
                if self.master_edits.is_empty() && self.layout_edits.is_empty() {
                    x
                } else {
                    let mut w = export::Writer::new(&self.content.text, styles_src, meta_src, opts);
                    w.dialect = xml::Dialect::detect(&src.text);
                    masters::apply(
                        x,
                        &self.master_edits,
                        &self.layout_edits,
                        &self.doc.styles.content_automatic,
                        w,
                    )
                },
            );
        }
        let meta_xml = self.meta.as_ref().map(&mut part).transpose()?;

        let mut replace: HashMap<&str, Vec<u8>> = HashMap::new();
        if content_xml != self.content.text {
            replace.insert("content.xml", content_xml.clone().into_bytes());
        }
        if let (Some(s), Some(src)) = (&styles_xml, &self.styles)
            && *s != src.text
        {
            replace.insert("styles.xml", s.clone().into_bytes());
        }
        if let (Some(s), Some(src)) = (&meta_xml, &self.meta)
            && *s != src.text
        {
            replace.insert("meta.xml", s.clone().into_bytes());
        }
        let mut append: Vec<(String, Vec<u8>)> = Vec::new();
        let fresh: Vec<&(String, Vec<u8>, String)> = self
            .added
            .iter()
            .filter(|(n, _, _)| !self.package.has(n))
            .collect();
        let dropped: Vec<String> = self
            .dropped
            .iter()
            .filter(|n| self.package.has(n))
            .cloned()
            .collect();
        if !dropped.is_empty()
            && let Ok(Some(mut m)) = self.package.read_string("META-INF/manifest.xml")
        {
            for n in &dropped {
                remove_manifest_entry(&mut m, n);
            }
            replace.insert("META-INF/manifest.xml", m.into_bytes());
        }
        if !fresh.is_empty() {
            let entries: Vec<(&str, &str)> = fresh
                .iter()
                .map(|(n, _, mime)| (n.as_str(), mime.as_str()))
                .collect();
            let current = match replace.get("META-INF/manifest.xml") {
                Some(b) => String::from_utf8(b.clone()).ok(),
                None => self.package.read_string("META-INF/manifest.xml")?,
            };
            match current {
                Some(m) => {
                    let out = add_manifest_entries(&m, &entries).ok_or_else(|| {
                        Error::Unsupported("cannot enter pictures in META-INF/manifest.xml".into())
                    })?;
                    replace.insert("META-INF/manifest.xml", out.into_bytes());
                }
                None if self.package.has("META-INF/manifest.xml") => {
                    return Err(Error::Unsupported(
                        "cannot enter pictures in META-INF/manifest.xml".into(),
                    ));
                }
                None => {
                    // A package without a manifest gets a minimal one, so the
                    // pictures are known to whoever opens it.
                    let root = self
                        .package
                        .read_string("mimetype")?
                        .unwrap_or_else(|| "application/vnd.oasis.opendocument.text".into());
                    let m = format!(
                        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{}\"/></manifest:manifest>",
                        xml_attr(root.trim())
                    );
                    let out = add_manifest_entries(&m, &entries).unwrap_or(m);
                    append.push(("META-INF/manifest.xml".into(), out.into_bytes()));
                }
            }
        }
        for (n, b, _) in fresh {
            append.push((n.clone(), b.clone()));
        }
        let bytes = self.package.write(&replace, &append, &dropped)?;
        Ok(Written {
            bytes,
            content_xml,
            styles_xml,
            meta_xml,
            stats,
        })
    }
}

/// `manifest` with a `file-entry` for each (path, media type), in
/// LibreOffice's form, one per line and indented like the file's own entries,
/// before the closing tag of the root. Handles the prefix being something
/// other than `manifest:` and a root written as an empty element. None if the
/// root cannot be found.
fn add_manifest_entries(manifest: &str, entries: &[(&str, &str)]) -> Option<String> {
    let file_entries = |prefix: &str, lines: bool| {
        let mut out = String::new();
        for (n, mime) in entries {
            if lines {
                out.push(' ');
            }
            out.push_str(&format!(
                "<{prefix}file-entry {prefix}full-path=\"{}\" {prefix}media-type=\"{}\"/>",
                xml_attr(n),
                xml_attr(mime)
            ));
            if lines {
                out.push('\n');
            }
        }
        out
    };
    let m = manifest;
    // The usual form: a closing tag, whose prefix the entries borrow.
    if let Some(at) = m.rfind("</") {
        let name = m[at + 2..].trim_end().strip_suffix('>')?.trim_end();
        if let Some(prefix) = name.strip_suffix("manifest") {
            let lines = m[..at].ends_with('\n');
            let mut out = String::with_capacity(m.len() + 160 * entries.len());
            out.push_str(&m[..at]);
            out.push_str(&file_entries(prefix, lines));
            out.push_str(&m[at..]);
            return Some(out);
        }
    }
    // A root that is an empty element: open it up.
    let start = m.char_indices().find_map(|(i, c)| {
        (c == '<' && !matches!(m[i + 1..].chars().next(), Some('?' | '!'))).then_some(i)
    })?;
    let end = start + m[start..].find('>')?;
    let tag = m[start..end].strip_suffix('/')?;
    let name = tag[1..].split_whitespace().next()?;
    let prefix = name.strip_suffix("manifest")?;
    Some(format!(
        "{}>{}</{name}>{}",
        tag.trim_end(),
        file_entries(prefix, false),
        &m[end + 1..]
    ))
}

/// `src` with a place for automatic styles: an empty
/// `<office:automatic-styles/>` opened up, or a new element just before
/// `<office:body>` (ODF's order: scripts, font declarations, automatic
/// styles, body). None if neither can be found.
fn auto_styles_hole(src: &Source) -> Option<Source> {
    const OPEN: &str = "<office:automatic-styles>";
    const CLOSE: &str = "</office:automatic-styles>";
    let text = &src.text;
    let (at, removed, insert) = match text.find("<office:automatic-styles") {
        Some(i) => {
            let end = i + text[i..].find('>')? + 1;
            if !text[i..end].ends_with("/>") {
                return None;
            }
            (i, end - i, format!("{OPEN}{CLOSE}"))
        }
        None => (text.find("<office:body")?, 0, format!("{OPEN}{CLOSE}")),
    };
    let mut out = String::with_capacity(text.len() + insert.len());
    out.push_str(&text[..at]);
    out.push_str(&insert);
    out.push_str(&text[at + removed..]);
    let shift = insert.len() as isize - removed as isize;
    let moved = |p: usize| {
        if p >= at + removed {
            (p as isize + shift) as usize
        } else {
            p
        }
    };
    let mut holes: Vec<Hole> = src
        .holes
        .iter()
        .map(|h| Hole {
            kind: h.kind,
            range: moved(h.range.start)..moved(h.range.end),
            wrap: h.wrap.clone(),
        })
        .collect();
    let inner = at + OPEN.len();
    holes.push(Hole {
        kind: HoleKind::ContentAutoStyles,
        range: inner..inner,
        wrap: None,
    });
    holes.sort_by_key(|h| h.range.start);
    Some(Source { text: out, holes })
}

/// Elements and attributes a picture frame needs: a file that never had one
/// may not declare their prefixes on the root element.
fn declare_namespaces(xml: &mut String) {
    let Some(end) = xml
        .find("<office:document-content")
        .and_then(|s| xml[s..].find('>').map(|e| s + e))
    else {
        return;
    };
    let start = xml[..end].rfind("<office:document-content").unwrap_or(0);
    let tag = xml[start..end].to_owned();
    let mut add = String::new();
    for (prefix, uri) in NAMESPACES {
        if matches!(*prefix, "xlink" | "svg" | "draw" | "skriv")
            && !tag.contains(&format!("xmlns:{prefix}="))
            && (xml[end..].contains(&format!("<{prefix}:"))
                || xml[end..].contains(&format!(" {prefix}:")))
        {
            add.push_str(&format!(" xmlns:{prefix}=\"{uri}\""));
        }
    }
    if !add.is_empty() {
        let at = if xml[..end].ends_with('/') {
            end - 1
        } else {
            end
        };
        xml.insert_str(at, &add);
    }
}

/// Every font a style in `xml` names (`style:font-name`, and its Asian
/// and complex forms) gets a `style:font-face` declaration, which ODF asks
/// for and without which LibreOffice ignores the font. Names come as the
/// attribute holds them (escaped), and declarations already there stay.
fn declare_fonts(xml: &mut String) {
    let mut used: Vec<String> = Vec::new();
    for key in [
        " style:font-name=\"",
        " style:font-name-asian=\"",
        " style:font-name-complex=\"",
    ] {
        let mut from = 0;
        while let Some(at) = xml[from..].find(key) {
            let start = from + at + key.len();
            let Some(len) = xml[start..].find('"') else {
                break;
            };
            let name = &xml[start..start + len];
            if !name.is_empty() && !used.iter().any(|u| u == name) {
                used.push(name.to_owned());
            }
            from = start + len;
        }
    }
    // The names declared: each `style:font-face` element's `style:name`.
    let mut declared: Vec<&str> = Vec::new();
    let mut from = 0;
    while let Some(at) = xml[from..].find("<style:font-face") {
        let start = from + at;
        let end = xml[start..].find('>').map_or(xml.len(), |e| start + e);
        let tag = &xml[start..end];
        if let Some(n) = tag
            .find(" style:name=\"")
            .or_else(|| tag.find("\tstyle:name=\""))
            .or_else(|| tag.find("\nstyle:name=\""))
        {
            let v = &tag[n + " style:name=\"".len()..];
            declared.push(v.split('"').next().unwrap_or(""));
        }
        from = end;
    }
    let missing: Vec<String> = used
        .iter()
        .filter(|n| !declared.contains(&n.as_str()))
        .cloned()
        .collect();
    if missing.is_empty() {
        return;
    }
    let mut faces = String::new();
    for name in &missing {
        let lower = name.to_lowercase();
        let (generic, pitch) = if ["mono", "courier", "consol"]
            .iter()
            .any(|k| lower.contains(k))
        {
            ("modern", "fixed")
        } else if [
            "sans",
            "arial",
            "helvetica",
            "calibri",
            "carlito",
            "verdana",
            "tahoma",
            "segoe",
        ]
        .iter()
        .any(|k| lower.contains(k))
        {
            ("swiss", "variable")
        } else {
            ("roman", "variable")
        };
        faces.push_str(&format!(
            "<style:font-face style:name=\"{name}\" svg:font-family=\"&apos;{name}&apos;\" \
             style:font-family-generic=\"{generic}\" style:font-pitch=\"{pitch}\"/>"
        ));
    }
    if let Some(at) = xml.find("</office:font-face-decls>") {
        xml.insert_str(at, &faces);
    } else if let Some(at) = xml.find("<office:font-face-decls/>") {
        xml.replace_range(
            at..at + "<office:font-face-decls/>".len(),
            &format!("<office:font-face-decls>{faces}</office:font-face-decls>"),
        );
    } else if let Some(at) = xml
        .find("<office:automatic-styles")
        .or_else(|| xml.find("<office:body"))
    {
        xml.insert_str(
            at,
            &format!("<office:font-face-decls>{faces}</office:font-face-decls>"),
        );
    } else {
        return;
    }
    // `svg:font-family` needs its prefix on the root.
    declare_namespaces(xml);
}

/// Take the `file-entry` of part `name` out of a manifest (a one-line
/// self-closing entry, with the line break before it).
fn remove_manifest_entry(m: &mut String, name: &str) {
    let key = format!("manifest:full-path=\"{}\"", xml_attr(name));
    let Some(at) = m.find(&key) else { return };
    let Some(start) = m[..at].rfind("<manifest:file-entry") else {
        return;
    };
    let Some(close) = m[at..].find('>') else {
        return;
    };
    let end = at + close + 1;
    if !m[..end].ends_with("/>") {
        return;
    }
    // The indentation and line break in front of it go too.
    let mut from = start;
    while from > 0 && matches!(m.as_bytes()[from - 1], b' ' | b'\t') {
        from -= 1;
    }
    if from > 0 && m.as_bytes()[from - 1] == b'\n' {
        from -= 1;
        if from > 0 && m.as_bytes()[from - 1] == b'\r' {
            from -= 1;
        }
    }
    m.replace_range(from..end, "");
}

fn xml_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

fn merge(into: &mut WriteStats, from: WriteStats) {
    into.verbatim_nodes += from.verbatim_nodes;
    into.verbatim_bytes += from.verbatim_bytes;
    into.regenerated_nodes += from.regenerated_nodes;
    into.passthrough_nodes += from.passthrough_nodes;
    into.stamped_nodes += from.stamped_nodes;
    into.slot_nodes += from.slot_nodes;
    into.slot_bytes += from.slot_bytes;
    for (k, v) in from.slot_names {
        *into.slot_names.entry(k).or_insert(0) += v;
    }
}

/// Mark every node dirty, so the whole document is regenerated from the model.
/// Combined with `WriteOptions { regenerate_text: true }` this tests how much
/// the model actually understands.
pub fn touch_all(doc: &mut Document) {
    skriv_model::for_each_node_mut(doc, &mut |_, m| m.dirty = true);
}

/// Give every paragraph, heading and section that lacks one an `xml:id`, by
/// patching start tags only. (Tables and frames also accept `xml:id` in ODF
/// 1.2+, but their child elements share a feature bucket, so they are left
/// out until the stamping is per element name.)
pub fn stamp_ids(doc: &mut Document) {
    use skriv_model::Feature::*;
    skriv_model::for_each_node_mut(doc, &mut |f, m| {
        if matches!(f, Paragraph | Heading | Section) && !m.id_from_source {
            m.stamp_id = true;
        }
    });
}

#[cfg(test)]
mod tests;
