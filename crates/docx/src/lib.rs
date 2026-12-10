// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! DOCX in and out, natively (ADR 0011).
//!
//! skriv's document model is ODF-shaped. The DOCX reader maps
//! WordprocessingML onto that model the way LibreOffice's writerfilter
//! does, and hands it over as an ODT package ([`docx_to_odt`]): the editor,
//! the layout engine, find, spelling and print then work on it unchanged.
//! The writer ([`odt_to_docx`]) projects the edited document back; given the
//! DOCX the document came from it carries every part skriv does not edit
//! (theme, settings, fonts, document properties, unknown parts) through
//! unchanged and regenerates the rest.

pub mod dom;
pub mod names;
pub mod pkg;
pub mod props;
pub mod read;
mod serialize;
pub mod write;

pub use read::{Converted, docx_to_odt};
pub use write::odt_to_docx;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("xml: {0}")]
    Xml(String),
    #[error("not a Word document: {0}")]
    NotWord(String),
    #[error("odf: {0}")]
    Odf(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
}

/// The format of a file, by content: a zip with `word/document.xml` (or a
/// main part the package relationships name) is DOCX; a zip with a
/// `mimetype` of an OpenDocument text is ODT. Anything else is unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Odt,
    Docx,
}

pub fn sniff(bytes: &[u8]) -> Option<Format> {
    use std::io::{Cursor, Read};
    if bytes.len() < 4 || &bytes[..2] != b"PK" {
        return None;
    }
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    if z.len() > pkg::MAX_PARTS {
        return None;
    }
    let mut mimetype_idx = None;
    let mut rels_idx = None;
    let mut has_content_types = false;
    let mut has_word_doc = false;
    let mut has_content_xml = false;
    for i in 0..z.len() {
        let Some(Ok(name)) = z.name_for_index(i) else {
            continue;
        };
        if name.eq_ignore_ascii_case("mimetype") && mimetype_idx.is_none() {
            mimetype_idx = Some(i);
        } else if name.eq_ignore_ascii_case("[content_types].xml") {
            has_content_types = true;
        } else if name.eq_ignore_ascii_case("word/document.xml") {
            has_word_doc = true;
        } else if name.eq_ignore_ascii_case("content.xml") {
            has_content_xml = true;
        } else if name.eq_ignore_ascii_case("_rels/.rels") && rels_idx.is_none() {
            rels_idx = Some(i);
        }
    }
    if let Some(i) = mimetype_idx
        && let Ok(mut f) = z.by_index(i)
    {
        let mut buf = Vec::new();
        let _ = (&mut f).take(128).read_to_end(&mut buf);
        if buf.starts_with(b"application/vnd.oasis.opendocument") {
            return Some(Format::Odt);
        }
    }
    if has_content_types {
        if has_word_doc {
            return Some(Format::Docx);
        }
        if let Some(i) = rels_idx {
            let buf = z.by_index(i).ok().and_then(|mut f| {
                let mut buf = Vec::new();
                (&mut f).take(1 << 20).read_to_end(&mut buf).ok()?;
                Some(buf)
            });
            if let Some(buf) = buf
                && let Ok(root) = dom::parse(&String::from_utf8_lossy(&buf))
            {
                for c in &root.children {
                    if (c.name == "rel:Relationship" || c.name == "Relationship")
                        && c.attr("Type").and_then(|t| t.rsplit('/').next())
                            == Some("officeDocument")
                        && let Some(target) = c.attr("Target")
                    {
                        let resolved = pkg::resolve("", target);
                        for j in 0..z.len() {
                            if z.name_for_index(j)
                                .is_some_and(|r| r.is_ok_and(|n| n.eq_ignore_ascii_case(&resolved)))
                            {
                                return Some(Format::Docx);
                            }
                        }
                    }
                }
            }
        }
    }
    if has_content_xml {
        return Some(Format::Odt);
    }
    None
}

/// The main document part: what `_rels/.rels` calls the office document.
pub fn main_part(pkg: &pkg::Package) -> Option<String> {
    pkg::read_rels(pkg, "")
        .into_iter()
        .find(|r| r.kind == "officeDocument")
        .map(|r| pkg::resolve("", &r.target))
        .filter(|p| pkg.has(p))
        .or_else(|| {
            pkg.has("word/document.xml")
                .then(|| "word/document.xml".into())
        })
}
