// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The zip package. Parts we don't rewrite are copied as raw compressed bytes,
//! so pictures, settings, thumbnails, `manifest.rdf` and any unknown parts are
//! preserved exactly, in their original order.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::Error;

/// The most one part may inflate to. A deflate stream can claim a thousand
/// times its size, and wasm has a 32-bit address space with no overcommit, so
/// a zip bomb would abort the tab. XML costs several times its size again in
/// the tree. Real documents are far below this: a part this large is a
/// 250 MB picture or a hostile file.
pub const MAX_PART_BYTES: u64 = 256 << 20;

type Archive = ZipArchive<Cursor<Arc<[u8]>>>;

pub struct Package {
    /// The parsed central directory, parsed once. Cloning shares it and the
    /// bytes, so each read gets its own cursor for the price of two `Arc`s.
    archive: Archive,
    names: Vec<String>,
    index: HashMap<String, usize>,
    /// Full path to media type, from `META-INF/manifest.xml`, read once.
    media: HashMap<String, String>,
}

impl Package {
    pub fn open(bytes: Vec<u8>) -> Result<Self, Error> {
        let mut archive = ZipArchive::new(Cursor::new(Arc::<[u8]>::from(bytes)))?;
        let mut names = Vec::with_capacity(archive.len());
        let mut index = HashMap::with_capacity(archive.len());
        for i in 0..archive.len() {
            let name = archive.by_index_raw(i)?.name()?.into_owned();
            // `by_name` finds the first of two entries with one name.
            index.entry(name.clone()).or_insert(i);
            names.push(name);
        }
        let mut pkg = Package {
            archive,
            names,
            index,
            media: HashMap::new(),
        };
        // A manifest that is missing, too big or not UTF-8 just gives no
        // media types; reading the rest of the package does not depend on it.
        if let Ok(Some(m)) = pkg.read_string("META-INF/manifest.xml") {
            pkg.media = media_types(&m);
        }
        Ok(pkg)
    }

    pub fn has(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The media type the manifest gives a part, if it gives one.
    pub fn media_type(&self, name: &str) -> Option<&str> {
        self.media.get(name).map(String::as_str)
    }

    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        self.read_capped(name, MAX_PART_BYTES)
    }

    /// [`Package::read`] with the size limit given. The declared size is
    /// checked first, and the stream is cut off a byte past the limit as well,
    /// because the declared size is the file's own claim and may lie.
    fn read_capped(&self, name: &str, cap: u64) -> Result<Option<Vec<u8>>, Error> {
        let Some(&i) = self.index.get(name) else {
            return Ok(None);
        };
        let mut archive = self.archive.clone();
        let f = archive.by_index(i)?;
        let too_big = || {
            Error::Unsupported(format!(
                "{name} is larger than {} MiB once unpacked",
                cap >> 20
            ))
        };
        if f.size() > cap {
            return Err(too_big());
        }
        let mut out = Vec::with_capacity(f.size() as usize);
        f.take(cap + 1).read_to_end(&mut out)?;
        if out.len() as u64 > cap {
            return Err(too_big());
        }
        Ok(Some(out))
    }

    pub fn read_string(&self, name: &str) -> Result<Option<String>, Error> {
        match self.read(name)? {
            Some(b) => Ok(Some(
                String::from_utf8(b).map_err(|_| Error::Xml(format!("{name} is not UTF-8")))?,
            )),
            None => Ok(None),
        }
    }

    /// Write the package back, replacing the named parts and copying every other
    /// entry raw. `mimetype` stays first and stored, as ODF requires.
    pub fn write(
        &self,
        replace: &HashMap<&str, Vec<u8>>,
        append: &[(String, Vec<u8>)],
        remove: &[String],
    ) -> Result<Vec<u8>, Error> {
        let mut archive = self.archive.clone();
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (i, name) in self.names.iter().enumerate() {
            if remove.contains(name) {
                continue;
            }
            match replace.get(name.as_str()) {
                Some(data) => {
                    let method = archive.by_index_raw(i)?.compression();
                    let method = if name == "mimetype" {
                        CompressionMethod::Stored
                    } else {
                        method
                    };
                    w.start_file(
                        name.as_str(),
                        SimpleFileOptions::default().compression_method(method),
                    )?;
                    w.write_all(data)?;
                }
                None => {
                    let f = archive.by_index_raw(i)?;
                    w.raw_copy_file(f)?;
                }
            }
        }
        // New parts (pictures) go after everything the file had.
        for (name, data) in append {
            if self.has(name) {
                continue;
            }
            w.start_file(
                name.as_str(),
                SimpleFileOptions::default().compression_method(method_for(name)),
            )?;
            w.write_all(data)?;
        }
        Ok(w.finish()?.into_inner())
    }
}

/// How a new part is stored: pictures and media that are already compressed
/// are stored (deflating them costs time and gains nothing; LibreOffice does
/// the same), everything else is deflated.
fn method_for(name: &str) -> CompressionMethod {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "heic" | "mp3" | "mp4" | "ogg"
        | "webm" | "zip" => CompressionMethod::Stored,
        _ => CompressionMethod::Deflated,
    }
}

/// Every `file-entry` of a manifest as full path to media type, whatever
/// prefix the file binds the manifest namespace to.
fn media_types(manifest: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(tree) = crate::xml::parse(manifest) else {
        return out;
    };
    for n in &tree.nodes {
        if !n.name().is_some_and(|x| x.ends_with("file-entry")) {
            continue;
        }
        let get = |suffix: &str| {
            n.attrs()
                .iter()
                .find(|(k, _)| k.ends_with(suffix))
                .map(|(_, v)| v.clone())
        };
        if let (Some(path), Some(ty)) = (get(":full-path"), get(":media-type")) {
            out.entry(path).or_insert(ty);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_of(parts: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (n, d) in parts {
            w.start_file(
                *n,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
            w.write_all(d).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn a_deflate_bomb_is_refused_not_inflated() {
        // 8 MiB of spaces deflates to a few KiB.
        let bomb = vec![b' '; 8 << 20];
        let z = zip_of(&[("content.xml", &bomb), ("small.xml", b"<a/>")]);
        assert!(z.len() < 100_000);
        let p = Package::open(z).unwrap();
        let cap = 1 << 20;
        assert!(matches!(
            p.read_capped("content.xml", cap),
            Err(Error::Unsupported(m)) if m.contains("larger than 1 MiB")
        ));
        assert_eq!(p.read_capped("small.xml", cap).unwrap().unwrap(), b"<a/>");
        // Under the real limit it still reads.
        assert_eq!(p.read("content.xml").unwrap().unwrap().len(), 8 << 20);
    }

    #[test]
    fn the_manifest_is_read_once_into_a_map() {
        let m = br#"<manifest:manifest><manifest:file-entry manifest:full-path="/" manifest:media-type="application/x"/><manifest:file-entry manifest:media-type="image/png" manifest:full-path="Pictures/a.png"/></manifest:manifest>"#;
        let p = Package::open(zip_of(&[("META-INF/manifest.xml", m)])).unwrap();
        assert_eq!(p.media_type("Pictures/a.png"), Some("image/png"));
        assert_eq!(p.media_type("/"), Some("application/x"));
        assert_eq!(p.media_type("nope"), None);
    }

    #[test]
    fn compressed_media_is_stored_and_text_deflated() {
        assert_eq!(method_for("Pictures/a.PNG"), CompressionMethod::Stored);
        assert_eq!(method_for("Pictures/a.jpeg"), CompressionMethod::Stored);
        assert_eq!(method_for("Pictures/a.svg"), CompressionMethod::Deflated);
        assert_eq!(method_for("x/noext"), CompressionMethod::Deflated);
    }
}
