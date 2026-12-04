// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The OPC package: a zip of parts, relationships and content types.

use crate::Error;
use crate::dom;
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Every part of a package in its original order, in memory (a document is
/// small next to the editor's own state).
#[derive(Clone, Debug, Default)]
pub struct Package {
    pub parts: Vec<(String, Vec<u8>)>,
}

impl Package {
    pub fn open(bytes: &[u8]) -> Result<Package, Error> {
        let mut z = ZipArchive::new(Cursor::new(bytes))?;
        let mut parts = Vec::with_capacity(z.len());
        for i in 0..z.len() {
            let mut f = z.by_index(i)?;
            if f.is_dir() {
                continue;
            }
            let name = f.name()?.into_owned();
            let mut data = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut data)?;
            parts.push((name, data));
        }
        Ok(Package { parts })
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.parts
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, d)| d.as_slice())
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
        match self.parts.iter_mut().find(|(n, _)| n == name) {
            Some(p) => p.1 = data,
            None => self.parts.push((name.to_owned(), data)),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.parts.retain(|(n, _)| n != name);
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
                kind: c
                    .attr("Type")?
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .to_owned(),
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

/// The media type of a part from `[Content_Types].xml`: an override, else
/// the default for its extension.
pub fn content_type(pkg: &Package, part: &str) -> Option<String> {
    let root = pkg.xml("[Content_Types].xml").ok()??;
    let want = format!("/{part}");
    for c in &root.children {
        if c.name.ends_with("Override") && c.attr("PartName") == Some(want.as_str()) {
            return c.attr("ContentType").map(str::to_owned);
        }
    }
    let ext = part.rsplit('.').next()?.to_ascii_lowercase();
    for c in &root.children {
        if c.name.ends_with("Default")
            && c.attr("Extension").is_some_and(|e| e.eq_ignore_ascii_case(&ext))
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
