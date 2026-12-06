// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The OPC package: a zip of parts, relationships and content types.

use crate::Error;
use crate::dom;
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The most parts a package may hold. Word documents have hundreds at most.
pub const MAX_PARTS: usize = 20_000;
/// The most one part may inflate to (a very large picture fits).
pub const MAX_PART_BYTES: usize = 128 << 20;
/// The most all parts together may inflate to; bounds a zip bomb.
pub const MAX_TOTAL_BYTES: usize = 384 << 20;

/// Every part of a package in its original order, in memory (a document is
/// small next to the editor's own state).
#[derive(Clone, Debug, Default)]
pub struct Package {
    /// Read it freely; change it only through `put` and `remove`, which
    /// keep the index in step.
    pub parts: Vec<(String, Vec<u8>)>,
    /// Lower-cased part name to its position in `parts` (the first of
    /// names that differ only in case), so lookups do not scan.
    index: HashMap<String, usize>,
}

impl Package {
    /// Read every part. Hostile archives are bounded: see [`MAX_PARTS`],
    /// [`MAX_PART_BYTES`] and [`MAX_TOTAL_BYTES`]. A part the zip reader
    /// cannot decode (an unsupported compression method, say) or one that
    /// inflates past the per-part limit is skipped rather than failing the
    /// whole document, unless it is XML, which the readers need.
    pub fn open(bytes: &[u8]) -> Result<Package, Error> {
        let mut z = ZipArchive::new(Cursor::new(bytes))?;
        if z.len() > MAX_PARTS {
            return Err(Error::Unsupported(format!(
                "more than {MAX_PARTS} parts in the package"
            )));
        }
        let mut parts = Vec::with_capacity(z.len());
        let mut total = 0usize;
        for i in 0..z.len() {
            let Ok(mut f) = z.by_index(i) else { continue };
            if f.is_dir() {
                continue;
            }
            let Ok(name) = f.name().map(|n| n.into_owned()) else {
                continue;
            };
            let is_xml = name.ends_with(".xml") || name.ends_with(".rels");
            // The claimed size is not trusted: read at most one byte past
            // the limit, which is enough to tell it was exceeded.
            let mut data = Vec::new();
            let read = (&mut f)
                .take(MAX_PART_BYTES as u64 + 1)
                .read_to_end(&mut data);
            if read.is_err() || data.len() > MAX_PART_BYTES {
                if is_xml {
                    return Err(Error::Unsupported(format!(
                        "part {name} is unreadable or too large"
                    )));
                }
                continue;
            }
            total += data.len();
            if total > MAX_TOTAL_BYTES {
                return Err(Error::Unsupported("the package is too large".into()));
            }
            parts.push((name, data));
        }
        let mut p = Package {
            parts,
            index: HashMap::new(),
        };
        p.reindex();
        Ok(p)
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (i, (n, _)) in self.parts.iter().enumerate() {
            self.index.entry(n.to_ascii_lowercase()).or_insert(i);
        }
    }

    /// The parts in their original order: (name, bytes).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.parts.iter().map(|(n, d)| (n.as_str(), d.as_slice()))
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.index
            .get(&name.to_ascii_lowercase())
            .map(|i| self.parts[*i].1.as_slice())
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub fn get_str(&self, name: &str) -> Option<String> {
        self.get(name)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }

    pub fn xml(&self, name: &str) -> Result<Option<dom::Node>, Error> {
        match self.get_str(name) {
            Some(s) => Ok(Some(dom::parse(&s)?)),
            None => Ok(None),
        }
    }

    pub fn put(&mut self, name: &str, data: Vec<u8>) {
        match self.index.get(&name.to_ascii_lowercase()) {
            Some(i) => self.parts[*i].1 = data,
            None => {
                self.index
                    .insert(name.to_ascii_lowercase(), self.parts.len());
                self.parts.push((name.to_owned(), data));
            }
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.parts.retain(|(n, _)| n != name);
        self.reindex();
    }

    /// Write the package. `[Content_Types].xml` goes first, as Word writes it.
    pub fn write(&self) -> Result<Vec<u8>, Error> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut order: Vec<&(String, Vec<u8>)> = self.parts.iter().collect();
        order.sort_by_key(|(n, _)| match n.as_str() {
            "[Content_Types].xml" => 0,
            "_rels/.rels" => 1,
            _ => 2,
        });
        for (name, data) in order {
            w.start_file(name.as_str(), opts)?;
            w.write_all(data)?;
        }
        Ok(w.finish()?.into_inner())
    }
}

#[derive(Clone, Debug)]
pub struct Rel {
    pub id: String,
    /// The last path component of the relationship type (`styles`, `image`).
    pub kind: String,
    pub target: String,
    pub external: bool,
}

/// The relationships of `part` ("" for the package's own).
pub fn read_rels(pkg: &Package, part: &str) -> Vec<Rel> {
    let name = rels_name(part);
    let Ok(Some(root)) = pkg.xml(&name) else {
        return Vec::new();
    };
    root.children
        .iter()
        .filter(|c| c.name == "rel:Relationship" || c.name == "Relationship")
        .filter_map(|c| {
            Some(Rel {
                id: c.attr("Id")?.to_owned(),
                kind: c.attr("Type")?.rsplit('/').next().unwrap_or("").to_owned(),
                target: c.attr("Target")?.to_owned(),
                external: c.attr("TargetMode") == Some("External"),
            })
        })
        .collect()
}

pub fn rels_name(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None if part.is_empty() => "_rels/.rels".to_owned(),
        None => format!("_rels/{part}.rels"),
    }
}

/// A relationship target resolved against the part that owns it.
pub fn resolve(owner: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_owned();
    }
    let mut parts: Vec<&str> = match owner.rsplit_once('/') {
        Some((dir, _)) => dir.split('/').collect(),
        None => Vec::new(),
    };
    for seg in target.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// The media type of a part from `[Content_Types].xml` (parsed once by the
/// caller): an override, else the default for its extension.
pub fn content_type(types: &dom::Node, part: &str) -> Option<String> {
    let want = format!("/{part}");
    for c in &types.children {
        if c.name.ends_with("Override") && c.attr("PartName") == Some(want.as_str()) {
            return c.attr("ContentType").map(str::to_owned);
        }
    }
    let ext = part.rsplit('.').next()?.to_ascii_lowercase();
    for c in &types.children {
        if c.name.ends_with("Default")
            && c.attr("Extension")
                .is_some_and(|e| e.eq_ignore_ascii_case(&ext))
        {
            return c.attr("ContentType").map(str::to_owned);
        }
    }
    None
}

/// The media type for a picture by extension, for parts the package does
/// not describe.
pub fn image_type(name: &str) -> &'static str {
    match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        "emf" => "image/x-emf",
        "wmf" => "image/x-wmf",
        _ => "application/octet-stream",
    }
}
