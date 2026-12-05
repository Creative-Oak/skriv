// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! ODT to DOCX.
//!
//! Reads the ODT the editor saved (`skriv_odf::read`) and writes
//! WordprocessingML. Given the DOCX the document came from, every part
//! skriv does not edit is carried through unchanged; `document.xml`, the
//! headers and footers, the notes and the comments are regenerated, and
//! `styles.xml` and `numbering.xml` are carried with what the document
//! needs added. Without an original, a fresh minimal package is written.

mod body;
mod parts;
mod sect;
mod styles;

use crate::Error;
use crate::names;
use crate::pkg::{self, Package};
use crate::read::StyleIndex;
use skriv_model::{Document, MasterPage};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const ROOT_NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" \
xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\" \
xmlns:v=\"urn:schemas-microsoft-com:vml\" \
xmlns:skriv=\"urn:skriv:xmlns:docx:1.0\" \
mc:Ignorable=\"skriv\"";

/// A relationship being built.
#[derive(Clone, Debug)]
pub(crate) struct WRel {
    pub id: String,
    pub kind: &'static str,
    pub target: String,
    pub external: bool,
}

/// What the original package tells the writer.
pub(crate) struct Orig {
    pub pkg: Package,
    pub main: String,
    pub styles: StyleIndex,
    /// numIds the original numbering defines.
    pub num_ids: Vec<i64>,
    pub max_abstract: i64,
    /// (numId, abstractNumId) of the original's nums.
    pub num_abs: Vec<(i64, i64)>,
}

pub(crate) struct W<'a> {
    pub doc: &'a Document,
    pub odt: &'a skriv_odf::Odt,
    pub masters: Vec<MasterPage>,
    pub orig: Option<Orig>,
    /// Relationships of the part being written.
    pub rels: Vec<WRel>,
    pub rid: usize,
    /// Pictures: ODT href → part name, and the bytes.
    pub media: BTreeMap<String, String>,
    pub media_data: Vec<(String, Vec<u8>)>,
    pub doc_pr: u32,
    pub bookmarks: HashMap<String, u32>,
    pub next_bookmark: u32,
    pub comments: Vec<(i64, skriv_model::Annotation)>,
    pub comment_ids: HashMap<String, i64>,
    pub ends_seen: BTreeSet<String>,
    pub footnotes: Vec<(i64, Vec<skriv_model::Block>)>,
    pub endnotes: Vec<(i64, Vec<skriv_model::Block>)>,
    pub next_note: [i64; 2],
    pub note_used: [BTreeSet<i64>; 2],
    /// Word style ids the output refers to, by ODF name.
    pub style_ids: HashMap<String, String>,
    pub used_style_ids: BTreeSet<String>,
    pub num: styles::NumState,
    /// Header and footer parts written: (part name, xml, its relationships).
    pub hf_parts: Vec<(String, String, Vec<WRel>)>,
    pub notes: Vec<String>,
    pub in_note: bool,
    pub fonts: BTreeSet<String>,
    pub title_pg_any: bool,
    pub even_odd: bool,
    pub note_ref_run: Option<String>,
    pub pending_break: bool,
    pub sect_cache: HashMap<String, String>,
    /// The tracked changes the document carries, by the id its marks use.
    pub regions: HashMap<String, body::Region>,
    /// Insertions whose range is open: runs written now belong to them.
    pub active_ins: Vec<String>,
    /// Writing the text of a deletion.
    pub in_del: bool,
    pub next_change: u32,
    /// What the cross-references point at: `ref-name`s of sequence and note
    /// references. Those targets get the `_Ref` bookmarks Word's REF fields
    /// use.
    pub ref_targets: BTreeSet<String>,
}

pub fn odt_to_docx(odt_bytes: &[u8], original: Option<&[u8]>) -> Result<Vec<u8>, Error> {
    let odt = skriv_odf::read(odt_bytes.to_vec()).map_err(|e| Error::Odf(e.to_string()))?;
    let masters = odt.masters();
    let orig = match original {
        Some(b) => {
            let pkg = Package::open(b)?;
            crate::main_part(&pkg).map(|main| Orig::new(pkg, main))
        }
        None => None,
    };
    let mut w = W {
        doc: &odt.doc,
        odt: &odt,
        masters,
        orig,
        rels: Vec::new(),
        rid: 0,
        media: BTreeMap::new(),
        media_data: Vec::new(),
        doc_pr: 0,
        bookmarks: HashMap::new(),
        next_bookmark: 0,
        ref_targets: body::ref_targets(&odt.doc),
        comments: Vec::new(),
        comment_ids: HashMap::new(),
        ends_seen: BTreeSet::new(),
        footnotes: Vec::new(),
        endnotes: Vec::new(),
        next_note: [1, 1],
        note_used: [BTreeSet::new(), BTreeSet::new()],
        style_ids: HashMap::new(),
        used_style_ids: BTreeSet::new(),
        num: styles::NumState::default(),
        hf_parts: Vec::new(),
        notes: Vec::new(),
        in_note: false,
        fonts: BTreeSet::new(),
        title_pg_any: false,
        even_odd: false,
        note_ref_run: None,
        pending_break: false,
        sect_cache: HashMap::new(),
        regions: HashMap::new(),
        active_ins: Vec::new(),
        in_del: false,
        next_change: 0,
    };
    w.assemble()
}

impl Orig {
    fn new(pkg: Package, main: String) -> Orig {
        let styles = StyleIndex::from_package(&pkg, &main);
        let rels = pkg::read_rels(&pkg, &main);
        let numbering = rels
            .iter()
            .find(|r| r.kind == "numbering")
            .map(|r| pkg::resolve(&main, &r.target))
            .and_then(|p| pkg.xml(&p).ok().flatten());
        let mut num_ids = Vec::new();
        let mut max_abstract = 0;
        let mut num_abs = Vec::new();
        if let Some(n) = &numbering {
            for c in &n.children {
                if c.name == "w:num"
                    && let Some(id) = c.int("w:numId")
                {
                    num_ids.push(id);
                    if let Some(a) = c.child_val("w:abstractNumId").and_then(|v| v.parse().ok()) {
                        num_abs.push((id, a));
                    }
                }
                if c.name == "w:abstractNum"
                    && let Some(id) = c.int("w:abstractNumId")
                {
                    max_abstract = max_abstract.max(id);
                }
            }
        }
        Orig {
            pkg,
            main,
            styles,
            num_ids,
            max_abstract,
            num_abs,
        }
    }
}

impl W<'_> {
    pub fn note(&mut self, s: &str) {
        if !self.notes.iter().any(|n| n == s) {
            self.notes.push(s.to_owned());
        }
    }

    /// A new relationship id in the current part.
    pub fn add_rel(&mut self, kind: &'static str, target: String, external: bool) -> String {
        if let Some(r) = self
            .rels
            .iter()
            .find(|r| r.kind == kind && r.target == target && r.external == external)
        {
            return r.id.clone();
        }
        loop {
            self.rid += 1;
            let id = format!("rId{}", self.rid);
            if !self.rels.iter().any(|r| r.id == id) {
                self.rels.push(WRel {
                    id: id.clone(),
                    kind,
                    target,
                    external,
                });
                return id;
            }
        }
    }

    /// The part name of a picture, adding it to the package on first use.
    pub fn picture(&mut self, href: &str) -> Option<String> {
        if let Some(p) = self.media.get(href) {
            return Some(p.clone());
        }
        let data = self.odt.part(href)?;
        let base = href.rsplit('/').next().unwrap_or("image");
        let mut name = format!("word/media/{base}");
        let mut k = 1;
        while self.media_data.iter().any(|(n, _)| *n == name) {
            k += 1;
            name = format!("word/media/{k}_{base}");
        }
        self.media.insert(href.to_owned(), name.clone());
        self.media_data.push((name.clone(), data));
        Some(name)
    }

    /// The Word style id for an ODF style name.
    pub fn style_id(&mut self, odf: &str, display: Option<&str>) -> String {
        if let Some(i) = self.style_ids.get(odf) {
            self.used_style_ids.insert(i.clone());
            return i.clone();
        }
        let id = match &self.orig {
            Some(o) => o
                .styles
                .id_of(odf)
                .unwrap_or_else(|| names::word_names(odf, display).1),
            None => names::word_names(odf, display).1,
        };
        // Two ODF names must not share an id.
        let mut unique = id.clone();
        let mut k = 1;
        while self.style_ids.values().any(|v| *v == unique) {
            k += 1;
            unique = format!("{id}{k}");
        }
        self.style_ids.insert(odf.to_owned(), unique.clone());
        self.used_style_ids.insert(unique.clone());
        unique
    }

    fn assemble(&mut self) -> Result<Vec<u8>, Error> {
        let doc = self.doc;
        // Which comments have an end marker (the others get one at the start).
        fn ends(blocks: &[skriv_model::Block], out: &mut BTreeSet<String>) {
            use skriv_model::*;
            fn inl(v: &[Inline], out: &mut BTreeSet<String>) {
                for i in v {
                    match i {
                        Inline::AnnotationEnd(m) => {
                            if let Some(n) = m.mark_name() {
                                out.insert(n.to_owned());
                            }
                        }
                        Inline::Span(s) | Inline::Link(s) => inl(&s.content, out),
                        _ => {}
                    }
                }
            }
            for b in blocks {
                match b {
                    Block::Paragraph(p) => inl(&p.content, out),
                    Block::List(l) => {
                        for c in &l.children {
                            if let ListChild::Item(i) = c {
                                ends(&i.blocks, out);
                            }
                        }
                    }
                    Block::Table(t) => {
                        for r in t.rows() {
                            for c in &r.cells {
                                if let CellChild::Cell(c) = c {
                                    ends(&c.blocks, out);
                                }
                            }
                        }
                    }
                    Block::Section(s) => ends(&s.blocks, out),
                    _ => {}
                }
            }
        }
        let mut seen = BTreeSet::new();
        ends(&doc.body, &mut seen);
        self.ends_seen = seen;
        self.collect_regions(&doc.body);

        // The body, then the sections' own parts.
        let main_rels_start = self.main_rels_start();
        self.rels = main_rels_start;
        let body_xml = self.body_xml()?;
        let doc_rels = std::mem::take(&mut self.rels);

        // Notes and comments go in parts of their own; they may add
        // pictures and hyperlinks of their own, so write them against
        // their own relationship lists.
        let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
        let mut doc_rels = doc_rels;
        self.notes_and_comments(&mut parts, &mut doc_rels)?;

        // Document part.
        let mut d = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
        d.push_str(&format!("<w:document {ROOT_NS}><w:body>"));
        d.push_str(&body_xml);
        d.push_str("</w:body></w:document>");

        self.package(d, doc_rels, parts)
    }

    fn main_rels_start(&mut self) -> Vec<WRel> {
        // The rId counter starts above anything the original keeps.
        if let Some(o) = &self.orig {
            let max = pkg::read_rels(&o.pkg, &o.main)
                .iter()
                .filter_map(|r| {
                    r.id.strip_prefix("rId")
                        .and_then(|n| n.parse::<usize>().ok())
                })
                .max()
                .unwrap_or(0);
            self.rid = max;
        }
        Vec::new()
    }
}

pub(crate) fn xml_decl() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n"
}
