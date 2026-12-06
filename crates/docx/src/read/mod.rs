// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! DOCX to ODT: OOXML mapped onto the ODF-shaped model.
//!
//! The reader builds an ODT package in memory (`content.xml`, `styles.xml`,
//! `meta.xml`, pictures) in the form LibreOffice would write for the same
//! document, and the editor opens that. Everything the model has a slot for
//! is mapped; what it has none for is counted in [`Converted::notes`].

mod body;
mod index;
mod numbering;
mod page;
mod styles;
mod table;

use crate::dom::{self, Node, Out};
use crate::pkg::{self, Package, Rel};
use crate::{Error, names};
pub use index::StyleIndex;
use numbering::Numbering;
use std::collections::{BTreeSet, HashMap};
use std::io::{Cursor, Write};
use styles::StyleSheet;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// The result of reading a DOCX.
pub struct Converted {
    /// An ODT package: open it with `skriv_odf::read`.
    pub odt: Vec<u8>,
    /// Things in the file the model has no place for, one line each.
    pub notes: Vec<String>,
}

/// One comment from `word/comments.xml`.
#[derive(Clone)]
pub(crate) struct Comment {
    pub node: Node,
}

pub(crate) struct Ctx {
    pub pkg: Package,
    /// `[Content_Types].xml`, parsed once.
    pub content_types: Option<Node>,
    /// The part being read, and its relationships (header parts have their own).
    pub part: String,
    pub rels: Vec<Rel>,
    pub sheet: StyleSheet,
    pub numbering: Numbering,
    /// Automatic styles of the content part and of the styles part.
    pub auto: [Vec<(String, String)>; 2],
    pub auto_keys: [HashMap<String, String>; 2],
    /// Which automatic styles a style is being made for: 0 content, 1 styles.
    pub scope: usize,
    pub counter: HashMap<&'static str, usize>,
    /// Pictures: ODT part name, bytes, media type.
    pub media: Vec<(String, Vec<u8>, String)>,
    pub media_map: HashMap<String, String>,
    pub footnotes: HashMap<i64, Node>,
    pub endnotes: HashMap<i64, Node>,
    pub comments: HashMap<i64, Comment>,
    pub comments_done: BTreeSet<i64>,
    pub comment_ended: BTreeSet<i64>,
    pub note_n: [usize; 2],
    /// The notes (endnote?, id) being expanded, to stop a note that refers
    /// to itself.
    pub notes_open: Vec<(bool, i64)>,
    pub notes: Vec<String>,
    pub fonts: Vec<String>,
    pub lists_used: BTreeSet<i64>,
    pub bookmarks: HashMap<String, String>,
    pub even_odd: bool,
    /// The sections of the body: master page name for each, in order.
    pub sections: Vec<page::Section>,
    pub next_section: usize,
    /// `text:changed-region`s of the tracked changes met so far.
    pub changes: Vec<String>,
}

impl Ctx {
    pub fn note(&mut self, s: &str) {
        if !self.notes.iter().any(|n| n == s) {
            self.notes.push(s.to_owned());
        }
    }

    pub fn font(&mut self, f: &str) {
        if !self.fonts.iter().any(|x| x == f) {
            self.fonts.push(f.to_owned());
        }
    }

    fn next(&mut self, prefix: &'static str) -> usize {
        let c = self.counter.entry(prefix).or_insert(0);
        *c += 1;
        *c
    }

    /// An automatic style, shared by everything that asks for the same one.
    /// `attrs` follow `style:family`; `body` is the style's children.
    pub fn auto_style(
        &mut self,
        family: &str,
        prefix: &'static str,
        attrs: &[(&str, &str)],
        body: &str,
    ) -> String {
        let mut o = Out::new();
        o.s.push_str("<style:style style:name=\"@@\"");
        o.s.push_str(&format!(" style:family=\"{family}\""));
        for (k, v) in attrs {
            o.s.push_str(&format!(" {k}=\"{}\"", dom::attr(v)));
        }
        if body.is_empty() {
            o.s.push_str("/>");
        } else {
            o.s.push('>');
            o.s.push_str(body);
            o.s.push_str("</style:style>");
        }
        let key = o.s;
        let scope = self.scope;
        if let Some(n) = self.auto_keys[scope].get(&key) {
            return n.clone();
        }
        let name = format!("{prefix}{}", self.next(prefix));
        self.auto[scope].push((name.clone(), key.replacen("@@", &name, 1)));
        self.auto_keys[scope].insert(key, name.clone());
        name
    }

    /// A date or time format as an automatic data style, shared by every
    /// field that asks for the same one.
    pub fn data_style(&mut self, ds: &skriv_model::datefmt::DataStyle) -> String {
        let key = ds.xml("@@");
        let scope = self.scope;
        if let Some(n) = self.auto_keys[scope].get(&key) {
            return n.clone();
        }
        let name = format!("NDS{}", self.next("NDS"));
        self.auto[scope].push((name.clone(), key.replacen("@@", &name, 1)));
        self.auto_keys[scope].insert(key, name.clone());
        name
    }

    /// The ODT href of a picture part (copying it into the package on first use).
    pub fn picture(&mut self, target_part: &str) -> Option<String> {
        if let Some(n) = self.media_map.get(target_part) {
            return Some(n.clone());
        }
        let data = self.pkg.get(target_part)?.to_vec();
        let base = target_part.rsplit('/').next().unwrap_or("image");
        let mut name = format!("Pictures/{base}");
        let mut k = 1;
        while self.media.iter().any(|(n, _, _)| *n == name) {
            k += 1;
            name = format!("Pictures/{k}_{base}");
        }
        let mime = self
            .content_types
            .as_ref()
            .and_then(|t| pkg::content_type(t, target_part))
            .filter(|t| t.starts_with("image/"))
            .unwrap_or_else(|| pkg::image_type(base).to_owned());
        self.media.push((name.clone(), data, mime));
        self.media_map.insert(target_part.to_owned(), name.clone());
        Some(name)
    }

    pub fn rel(&self, id: &str) -> Option<&Rel> {
        self.rels.iter().find(|r| r.id == id)
    }
}

const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" \
xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
xmlns:skriv=\"urn:skriv:xmlns:odf:1.0\"";

fn font_decls(fonts: &[String]) -> String {
    if fonts.is_empty() {
        return String::new();
    }
    let mut o = Out::new();
    o.start("office:font-face-decls", &[]);
    for f in fonts {
        o.empty(
            "style:font-face",
            &[("style:name", f), ("svg:font-family", &format!("'{f}'"))],
        );
    }
    o.end("office:font-face-decls");
    o.s
}

fn read_notes(pkg: &Package, part: &str, item: &str) -> HashMap<i64, Node> {
    let mut out = HashMap::new();
    if let Ok(Some(root)) = pkg.xml(part) {
        for n in root.children_named(item) {
            if let Some(id) = n.int("w:id") {
                out.insert(id, n.clone());
            }
        }
    }
    out
}

/// Read a `.docx` and build the ODT the editor opens.
pub fn docx_to_odt(bytes: &[u8]) -> Result<Converted, Error> {
    let pkg = Package::open(bytes)?;
    let main =
        crate::main_part(&pkg).ok_or_else(|| Error::NotWord("no word/document.xml".into()))?;
    let doc = pkg
        .xml(&main)?
        .ok_or_else(|| Error::NotWord("no main document part".into()))?;
    if doc.name != "w:document" {
        return Err(Error::NotWord(format!("root element is {}", doc.name)));
    }
    let body = doc
        .child("w:body")
        .ok_or_else(|| Error::NotWord("no w:body".into()))?;
    let rels = pkg::read_rels(&pkg, &main);
    let find = |kind: &str| {
        rels.iter()
            .find(|r| r.kind == kind && !r.external)
            .map(|r| pkg::resolve(&main, &r.target))
    };
    let sheet = match find("styles").and_then(|p| pkg.xml(&p).ok().flatten()) {
        Some(root) => StyleSheet::parse(&root),
        None => StyleSheet::default(),
    };
    let numbering = match find("numbering").and_then(|p| pkg.xml(&p).ok().flatten()) {
        Some(root) => Numbering::parse(&root),
        None => Numbering::default(),
    };
    let settings = find("settings").and_then(|p| pkg.xml(&p).ok().flatten());
    let even_odd = settings
        .as_ref()
        .and_then(|s| s.flag("w:evenAndOddHeaders"))
        .unwrap_or(false);
    let footnotes = find("footnotes")
        .map(|p| read_notes(&pkg, &p, "w:footnote"))
        .unwrap_or_default();
    let endnotes = find("endnotes")
        .map(|p| read_notes(&pkg, &p, "w:endnote"))
        .unwrap_or_default();
    let mut comments = HashMap::new();
    if let Some(p) = find("comments")
        && let Ok(Some(root)) = pkg.xml(&p)
    {
        for c in root.children_named("w:comment") {
            if let Some(id) = c.int("w:id") {
                comments.insert(id, Comment { node: c.clone() });
            }
        }
    }

    let content_types = pkg.xml("[Content_Types].xml").ok().flatten();
    let mut cx = Ctx {
        pkg,
        content_types,
        part: main.clone(),
        rels,
        sheet,
        numbering,
        auto: [Vec::new(), Vec::new()],
        auto_keys: [HashMap::new(), HashMap::new()],
        scope: 0,
        counter: HashMap::new(),
        media: Vec::new(),
        media_map: HashMap::new(),
        footnotes,
        endnotes,
        comments,
        comments_done: BTreeSet::new(),
        comment_ended: BTreeSet::new(),
        note_n: [0, 0],
        notes_open: Vec::new(),
        notes: Vec::new(),
        fonts: Vec::new(),
        lists_used: BTreeSet::new(),
        bookmarks: HashMap::new(),
        even_odd,
        sections: Vec::new(),
        next_section: 0,
        changes: Vec::new(),
    };

    // The sections first: a paragraph that ends one names the page style
    // of the next.
    cx.sections = page::scan(body);
    let mut text = String::new();
    let mut st = body::St::default();
    cx.blocks(&mut st, body, &mut text);
    cx.close_lists(&mut st, &mut text);

    // Page styles, with their headers and footers (styles.xml).
    cx.scope = 1;
    let masters = cx.masters(&main);
    cx.scope = 0;

    // Named styles and list styles (styles.xml).
    let mut fonts = std::mem::take(&mut cx.fonts);
    let named = styles::named_styles_xml(&cx.sheet, &cx.numbering, &mut fonts);
    cx.fonts = fonts;
    // Every list style any paragraph style or paragraph named.
    for s in &cx.sheet.styles {
        if let Some((id, _)) = s.ppr.num
            && id > 0
        {
            cx.lists_used.insert(id);
        }
    }
    let mut lists = String::new();
    let used: Vec<i64> = cx.lists_used.iter().copied().collect();
    let mut fonts = std::mem::take(&mut cx.fonts);
    for id in used {
        if let Some(x) = cx.numbering.list_style_xml(id, &mut fonts) {
            lists.push_str(&x);
        }
    }
    cx.fonts = fonts;

    let mut styles_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles {NS} office:version=\"1.3\">"
    );
    styles_xml.push_str(&font_decls(&cx.fonts));
    styles_xml.push_str("<office:styles>");
    styles_xml.push_str(&named);
    styles_xml.push_str(&lists);
    styles_xml.push_str(&page::notes_configuration(settings.as_ref()));
    styles_xml.push_str("</office:styles><office:automatic-styles>");
    styles_xml.push_str(&masters.layouts);
    for (_, x) in &cx.auto[1] {
        styles_xml.push_str(x);
    }
    styles_xml.push_str("</office:automatic-styles><office:master-styles>");
    styles_xml.push_str(&masters.masters);
    styles_xml.push_str("</office:master-styles></office:document-styles>");

    let mut content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-content {NS} office:version=\"1.3\">"
    );
    content.push_str("<office:automatic-styles>");
    for (_, x) in &cx.auto[0] {
        content.push_str(x);
    }
    content.push_str("</office:automatic-styles><office:body><office:text>");
    if !cx.changes.is_empty() {
        content.push_str("<text:tracked-changes>");
        for r in &cx.changes {
            content.push_str(r);
        }
        content.push_str("</text:tracked-changes>");
    }
    content.push_str(&text);
    content.push_str("</office:text></office:body></office:document-content>");

    let meta = meta_xml(&cx.pkg);

    // The package.
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflate = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    z.start_file("mimetype", stored)?;
    z.write_all(b"application/vnd.oasis.opendocument.text")?;
    let mut manifest = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">",
    );
    manifest.push_str("<manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.3\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/>");
    for (n, t) in [
        ("content.xml", "text/xml"),
        ("styles.xml", "text/xml"),
        ("meta.xml", "text/xml"),
    ] {
        manifest.push_str(&format!(
            "<manifest:file-entry manifest:full-path=\"{n}\" manifest:media-type=\"{t}\"/>"
        ));
    }
    for (n, _, m) in &cx.media {
        manifest.push_str(&format!(
            "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{m}\"/>",
            dom::attr(n)
        ));
    }
    manifest.push_str("</manifest:manifest>");
    z.start_file("META-INF/manifest.xml", deflate)?;
    z.write_all(manifest.as_bytes())?;
    for (n, data) in [
        ("content.xml", content.as_bytes()),
        ("styles.xml", styles_xml.as_bytes()),
        ("meta.xml", meta.as_bytes()),
    ] {
        z.start_file(n, deflate)?;
        z.write_all(data)?;
    }
    for (n, data, _) in &cx.media {
        z.start_file(n.as_str(), deflate)?;
        z.write_all(data)?;
    }
    let odt = z.finish()?.into_inner();
    let _ = names::BUILTIN.len();
    Ok(Converted {
        odt,
        notes: cx.notes,
    })
}

fn meta_xml(pkg: &Package) -> String {
    let mut o = Out::new();
    o.raw(&format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta {NS} office:version=\"1.3\"><office:meta>"
    ));
    if let Ok(Some(core)) = pkg.xml("docProps/core.xml") {
        let field = |name: &str, el: &str, o: &mut Out| {
            if let Some(c) = core.child(name) {
                let t = c.all_text();
                if !t.trim().is_empty() {
                    o.start(el, &[]);
                    o.text(t.trim());
                    o.end(el);
                }
            }
        };
        field("dc:title", "dc:title", &mut o);
        field("dc:subject", "dc:subject", &mut o);
        field("dc:creator", "meta:initial-creator", &mut o);
        field("dcterms:created", "meta:creation-date", &mut o);
        field("dc:description", "dc:description", &mut o);
    }
    o.raw("</office:meta></office:document-meta>");
    o.s
}
