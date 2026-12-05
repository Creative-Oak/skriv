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
    if bytes.len() < 4 || &bytes[..2] != b"PK" {
        return None;
    }
    let pkg = pkg::Package::open(bytes).ok()?;
    if let Some(m) = pkg.get("mimetype")
        && m.starts_with(b"application/vnd.oasis.opendocument")
    {
        return Some(Format::Odt);
    }
    if pkg.has("[Content_Types].xml") && (pkg.has("word/document.xml") || main_part(&pkg).is_some())
    {
        return Some(Format::Docx);
    }
    if pkg.has("content.xml") {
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
