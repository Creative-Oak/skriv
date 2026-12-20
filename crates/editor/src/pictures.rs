// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Pictures: inserting one at the caret, resizing, alternative text and
//! removing.
//!
//! A picture is one inline object in its paragraph's text (an `obj` mark on
//! an object replacement character, as a note is), holding the typed model
//! `Frame` as JSON: a `draw:frame` anchored like a character around a
//! `draw:image` that names a part of the package (`Pictures/<hash>.png`).
//! The bytes are not in the CRDT: the editor keeps the pictures put in
//! since the file was opened ([`Editor::image`] serves them, a snapshot
//! carries them, a save writes the ones the document still uses and enters
//! them in the manifest). The same bytes put in twice are one part.
//!
//! Which picture of a paragraph is meant is its `ord`: its place among the
//! frames holding a `draw:image`, in document order (`skriv_layout::input::Img::ord`).

use skriv_crdt::codec;
use skriv_crdt::logical::OBJ;
use skriv_layout::EditHint;
use skriv_layout::from_model::{BOX_ORD, frame_rotation};
use skriv_layout::input::{Block, Snap};
use skriv_layout::{FloatEdge, PlacedImage};
use skriv_model::{
    Block as MBlock, Document, Frame, FrameChild, Inline, ListChild, NodeMeta, PropertySet, Style,
    StyleChild, StyleEntry,
};

use super::{Editor, Kind, Outcome, Pos};

/// A picture part to write: name, bytes, media type.
type AddedPart = (String, Vec<u8>, String);

/// The largest picture file accepted (bytes).
pub const MAX_PICTURE_BYTES: usize = 20 * 1024 * 1024;

/// The error an insertion that is refused for the kind of file carries.
pub const UNSUPPORTED: &str = "unsupported";
/// ... and for its size.
pub const TOO_LARGE: &str = "too-large";

/// What the first bytes of a picture file say about it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sniffed {
    pub mime: &'static str,
    pub ext: &'static str,
    /// Size in pixels (for SVG, in CSS pixels at 96 dpi).
    pub w: f32,
    pub h: f32,
    /// Pixels per inch the file states, if it does.
    pub dpi: Option<f32>,
}

impl Sniffed {
    /// The picture's own size in points: from the stored resolution
    /// where the file has one that makes sense, else 96 dpi.
    pub fn points(&self) -> (f32, f32) {
        let dpi = self
            .dpi
            .filter(|d| (24.0..=2400.0).contains(d))
            .map_or(96.0, |d| {
                // Pixels per metre, as PNG stores them, rarely come out whole.
                if (d - d.round()).abs() < 0.1 {
                    d.round()
                } else {
                    d
                }
            });
        (self.w * 72.0 / dpi, self.h * 72.0 / dpi)
    }
}

/// Which kind of picture `bytes` is (PNG, JPEG, GIF, WebP or SVG) and how
/// big, by reading its header. None for anything else or a header that
/// doesn't give a size.
pub fn sniff(bytes: &[u8]) -> Option<Sniffed> {
    let s = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        jpeg(bytes)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        let w = u16::from_le_bytes([*bytes.get(6)?, *bytes.get(7)?]);
        let h = u16::from_le_bytes([*bytes.get(8)?, *bytes.get(9)?]);
        Some(Sniffed {
            mime: "image/gif",
            ext: "gif",
            w: f32::from(w),
            h: f32::from(h),
            dpi: None,
        })
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        webp(bytes)
    } else {
        svg(bytes)
    }?;
    (s.w >= 1.0 && s.h >= 1.0 && s.w <= 65536.0 && s.h <= 65536.0).then_some(s)
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn png(b: &[u8]) -> Option<Sniffed> {
    if b.get(12..16)? != b"IHDR" {
        return None;
    }
    let (w, h) = (be32(b, 16)?, be32(b, 20)?);
    // Chunks up to the first IDAT: `pHYs` is the resolution.
    let mut dpi = None;
    let mut at = 8;
    while let (Some(len), Some(kind)) = (be32(b, at), b.get(at + 4..at + 8)) {
        if kind == b"IDAT" {
            break;
        }
        if kind == b"pHYs"
            && len >= 9
            && let (Some(x), Some(&unit)) = (be32(b, at + 8), b.get(at + 16))
            && unit == 1
            && x > 0
        {
            dpi = Some(x as f32 * 0.0254);
        }
        at = at.checked_add(len as usize)?.checked_add(12)?;
    }
    Some(Sniffed {
        mime: "image/png",
        ext: "png",
        w: w as f32,
        h: h as f32,
        dpi,
    })
}

fn jpeg(b: &[u8]) -> Option<Sniffed> {
    let mut dpi = None;
    let mut at = 2;
    loop {
        // Skip to the next marker.
        while *b.get(at)? != 0xff {
            at += 1;
        }
        while *b.get(at)? == 0xff {
            at += 1;
        }
        let m = *b.get(at)?;
        at += 1;
        if matches!(m, 0x01 | 0xd0..=0xd8) {
            continue;
        }
        let len = u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]) as usize;
        if len < 2 {
            return None;
        }
        let seg = b.get(at + 2..at + len)?;
        match m {
            // JFIF: units (1 per inch, 2 per cm) and the densities.
            0xe0 if seg.starts_with(b"JFIF\0") && seg.len() >= 12 => {
                let x = f32::from(u16::from_be_bytes([seg[8], seg[9]]));
                dpi = match seg[7] {
                    1 if x > 0.0 => Some(x),
                    2 if x > 0.0 => Some(x * 2.54),
                    _ => None,
                };
            }
            // Start of frame (not the table markers 0xc4, 0xc8, 0xcc).
            0xc0..=0xcf if !matches!(m, 0xc4 | 0xc8 | 0xcc) && seg.len() >= 5 => {
                let h = u16::from_be_bytes([seg[1], seg[2]]);
                let w = u16::from_be_bytes([seg[3], seg[4]]);
                return Some(Sniffed {
                    mime: "image/jpeg",
                    ext: "jpg",
                    w: f32::from(w),
                    h: f32::from(h),
                    dpi,
                });
            }
            0xda | 0xd9 => return None,
            _ => {}
        }
        at += len;
    }
}

fn webp(b: &[u8]) -> Option<Sniffed> {
    let le24 = |at: usize| -> Option<u32> {
        let s = b.get(at..at + 3)?;
        Some(u32::from(s[0]) | u32::from(s[1]) << 8 | u32::from(s[2]) << 16)
    };
    let (w, h) = match b.get(12..16)? {
        b"VP8 " => {
            if b.get(23..26)? != [0x9d, 0x01, 0x2a] {
                return None;
            }
            let w = u16::from_le_bytes([*b.get(26)?, *b.get(27)?]) & 0x3fff;
            let h = u16::from_le_bytes([*b.get(28)?, *b.get(29)?]) & 0x3fff;
            (u32::from(w), u32::from(h))
        }
        b"VP8L" => {
            if *b.get(20)? != 0x2f {
                return None;
            }
            let v = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
            ((v & 0x3fff) + 1, ((v >> 14) & 0x3fff) + 1)
        }
        b"VP8X" => (le24(24)? + 1, le24(27)? + 1),
        _ => return None,
    };
    Some(Sniffed {
        mime: "image/webp",
        ext: "webp",
        w: w as f32,
        h: h as f32,
        dpi: None,
    })
}

/// Reject SVGs containing active or scriptable constructs (`<script`,
/// `<foreignObject`, `on[a-z]+=` inside start tags, or `javascript:` URLs
/// including zero-padded entities and control-character obfuscation).
pub(crate) fn svg_is_safe(b: &[u8]) -> bool {
    let Ok(full) = std::str::from_utf8(b) else {
        return false;
    };
    let lower = full.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let n = bytes.len();

    // Check for `javascript:` after stripping ASCII control chars (\t, \r, \n, \0)
    // directly and after decoding XML character references (defends against
    // `&#0000000106;avascript:` and `java&#x09;script:`).
    if strip_scheme_noise(&lower).contains("javascript:") {
        return false;
    }
    if lower.contains("&#") {
        let decoded = decode_xml_char_refs(&lower);
        if strip_scheme_noise(&decoded).contains("javascript:") {
            return false;
        }
    }

    let mut i = 0;
    let mut in_tag = false;
    let mut quote: u8 = 0;
    while i < n {
        if !in_tag {
            if bytes[i..].starts_with(b"<!--") {
                if let Some(end) = lower[i + 4..].find("-->") {
                    i += 4 + end + 3;
                    continue;
                }
                return false;
            }
            if bytes[i..].starts_with(b"<![cdata[") {
                if let Some(end) = lower[i + 9..].find("]]>") {
                    i += 9 + end + 3;
                    continue;
                }
                return false;
            }
            if bytes[i] == b'<' {
                in_tag = true;
                quote = 0;
                // Skip `<` and optional `/` and namespace prefix `ns:`.
                let mut j = i + 1;
                if j < n && bytes[j] == b'/' {
                    j += 1;
                }
                let start = j;
                while j < n
                    && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b'_')
                {
                    j += 1;
                }
                let name_start = if j < n && bytes[j] == b':' {
                    j += 1;
                    let s = j;
                    while j < n
                        && (bytes[j].is_ascii_alphanumeric()
                            || bytes[j] == b'-'
                            || bytes[j] == b'_')
                    {
                        j += 1;
                    }
                    s
                } else {
                    start
                };
                let tag_name = &lower[name_start..j];
                if tag_name == "script" || tag_name == "foreignobject" {
                    return false;
                }
            }
            i += 1;
            continue;
        }

        let ch = bytes[i];
        if quote != 0 {
            if ch == quote {
                quote = 0;
            }
            i += 1;
            continue;
        }
        if ch == b'"' || ch == b'\'' {
            quote = ch;
            i += 1;
            continue;
        }
        if ch == b'>' {
            in_tag = false;
            i += 1;
            continue;
        }
        // Event handler attribute inside a start tag: whitespace or `/` followed by `on[a-z]+\s*=`.
        if (ch.is_ascii_whitespace() || ch == b'/')
            && i + 4 < n
            && bytes[i + 1] == b'o'
            && bytes[i + 2] == b'n'
            && bytes[i + 3].is_ascii_lowercase()
        {
            let mut j = i + 4;
            while j < n && bytes[j].is_ascii_lowercase() {
                j += 1;
            }
            while j < n && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < n && bytes[j] == b'=' {
                return false;
            }
        }
        i += 1;
    }
    true
}

fn strip_scheme_noise(s: &str) -> String {
    s.bytes()
        .filter(|b| !matches!(b, b'\t' | b'\r' | b'\n' | 0))
        .map(char::from)
        .collect()
}

fn decode_xml_char_refs(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("&#") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        if let Some(semi) = after.find(';')
            && semi <= 32
        {
            let body = &after[..semi];
            let code = if let Some(hex) = body.strip_prefix('x') {
                let trimmed = hex.trim_start_matches('0');
                let trimmed = if trimmed.is_empty() { "0" } else { trimmed };
                (trimmed.len() <= 6)
                    .then(|| u32::from_str_radix(trimmed, 16).ok())
                    .flatten()
            } else {
                let trimmed = body.trim_start_matches('0');
                let trimmed = if trimmed.is_empty() { "0" } else { trimmed };
                (trimmed.len() <= 7)
                    .then(|| trimmed.parse::<u32>().ok())
                    .flatten()
            };
            if let Some(ch) = code.and_then(char::from_u32) {
                out.push(ch.to_ascii_lowercase());
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push_str("&#");
        rest = after;
    }
    out.push_str(rest);
    out
}

/// SVG: a document whose root element is `svg`, sized by its `width` and
/// `height` (or, lacking those, its `viewBox`). Dangerous active content
/// (`<script`, `<foreignObject`, `on*=`, `javascript:`) is rejected on ingest.
fn svg(b: &[u8]) -> Option<Sniffed> {
    if !svg_is_safe(b) {
        return None;
    }
    let text = std::str::from_utf8(b.get(..b.len().min(4096))?)
        .or_else(|_| std::str::from_utf8(b))
        .ok()
        .or_else(|| {
            // A cut in the middle of a character.
            let n = b.len().min(4096);
            (n.saturating_sub(3)..=n)
                .rev()
                .find_map(|k| std::str::from_utf8(&b[..k]).ok())
        })?;
    let text = text.trim_start_matches('\u{feff}');
    // The root element: the first start tag that is not a declaration,
    // comment or doctype.
    let mut rest = text;
    let tag = loop {
        let i = rest.find('<')?;
        rest = &rest[i..];
        if rest.starts_with("<?") || rest.starts_with("<!") {
            let skip = if rest.starts_with("<!--") {
                rest.find("-->")? + 3
            } else {
                rest.find('>')? + 1
            };
            rest = &rest[skip..];
            continue;
        }
        break &rest[..rest.find('>')?];
    };
    let name = tag[1..]
        .split(|c: char| c.is_whitespace() || c == '/')
        .next()?;
    if name != "svg" && !name.ends_with(":svg") {
        return None;
    }
    let attr = |n: &str| -> Option<&str> {
        let mut from = 0;
        while let Some(i) = tag[from..].find(n) {
            let at = from + i;
            from = at + n.len();
            let before = tag[..at].chars().next_back()?;
            if !before.is_whitespace() {
                continue;
            }
            let after = tag[from..].trim_start();
            let after = after.strip_prefix('=')?.trim_start();
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let body = &after[1..];
            return Some(&body[..body.find(quote)?]);
        }
        None
    };
    let length = |s: &str| -> Option<f32> {
        let s = s.trim();
        let end = s
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e'))
            .unwrap_or(s.len());
        let v: f32 = s[..end].parse().ok()?;
        let px = match s[end..].trim() {
            "" | "px" => 1.0,
            "pt" => 96.0 / 72.0,
            "pc" => 16.0,
            "mm" => 96.0 / 25.4,
            "cm" => 96.0 / 2.54,
            "in" => 96.0,
            _ => return None,
        };
        (v > 0.0).then_some(v * px)
    };
    let view = attr("viewBox").and_then(|v| {
        let n: Vec<f32> = v
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse().ok())
            .collect();
        (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| (n[2], n[3]))
    });
    let (w, h) = match (
        attr("width").and_then(length),
        attr("height").and_then(length),
    ) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, view.map_or(w / 2.0, |(vw, vh)| w * vh / vw)),
        (None, Some(h)) => (view.map_or(h * 2.0, |(vw, vh)| h * vw / vh), h),
        (None, None) => view.unwrap_or((300.0, 150.0)),
    };
    Some(Sniffed {
        mime: "image/svg+xml",
        ext: "svg",
        w,
        h,
        dpi: None,
    })
}

/// The origin of the commit that puts a picture's bytes into the document:
/// undo leaves it alone (the bytes are immutable and may be shared).
pub(crate) const BYTES_ORIGIN: &str = "skriv:picture-bytes";

/// The media type a stored name stands for (a snapshot keeps it as text).
pub(crate) fn mime_of(m: &[u8]) -> Option<&'static str> {
    [
        "image/png",
        "image/jpeg",
        "image/gif",
        "image/webp",
        "image/svg+xml",
    ]
    .into_iter()
    .find(|k| k.as_bytes() == m)
}

/// A name for a picture's bytes: 32 hex digits from two independent
/// FNV-1a runs, then the extension. The same bytes always give the same
/// name (the package holds them once).
pub fn part_name(bytes: &[u8], ext: &str) -> String {
    let mut a: u64 = 0xcbf2_9ce4_8422_2325;
    let mut b: u64 = 0x8422_2325_cbf2_9ce4 ^ (bytes.len() as u64);
    for &x in bytes {
        a ^= u64::from(x);
        a = a.wrapping_mul(0x0000_0100_0000_01b3);
        b = (b ^ u64::from(x))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(23);
    }
    format!("Pictures/{a:016x}{b:016x}.{ext}")
}

impl Editor {
    /// The width and height (points) the largest a picture can be at
    /// paragraph `flat`: the text width of its page (or table cell),
    /// less the paragraph's indents, and the page's body height.
    pub(crate) fn picture_room(&self, flat: usize) -> (f32, f32) {
        let pages = self.pages();
        let page = skriv_layout::locate(pages, flat, 0).map(|c| c.page);
        let width = page.map(|p| pages.pages[p].width);
        let spec = self
            .input
            .formats
            .iter()
            .map(|f| &f.spec)
            .find(|s| width.is_some_and(|w| (s.width - w).abs() < 0.5))
            .unwrap_or(&self.input.page);
        let (mut w, h) = (spec.body_width(), spec.body_height());
        if let Some(p) = self.input.paras().get(flat) {
            w -= p.style.indent_left.max(0.0) + p.style.indent_right.max(0.0);
        }
        if let Some((b, Some((r, c, _)))) = self.block_of(flat)
            && let Some(Block::Table(t)) = self.input.blocks.get(b)
            && let Some(row) = t.rows.get(r)
        {
            let col: usize = row[..c].iter().map(|x| x.colspan.max(1)).sum();
            let cell = &row[c];
            let start = cell.col.unwrap_or(col);
            let span = cell.colspan.max(1);
            let inner = t.cols.iter().skip(start).take(span).sum::<f32>()
                - cell.padding[1]
                - cell.padding[3];
            if inner > 0.0 {
                w = w.min(inner);
            }
        }
        (w.max(18.0), h.max(18.0))
    }

    /// The part name for `bytes` (`Pictures/<hash>.<ext>`), registered as
    /// one of the pictures put into the document. The same bytes are
    /// the same part; different bytes that happen to hash alike get a
    /// suffix.
    pub(crate) fn add_picture(&mut self, bytes: Vec<u8>, s: &Sniffed) -> String {
        let mut name = part_name(&bytes, s.ext);
        let mut n = 0;
        loop {
            let held = match self.crdt.picture(&name) {
                Some(b) => Some(b),
                None => self.odt.part(&name),
            };
            match held {
                Some(b) if b != bytes => {
                    n += 1;
                    name = part_name(&bytes, s.ext).replace('.', &format!("-{n}."));
                }
                _ => break,
            }
        }
        // A part the file has needs no copy; anything else goes into the
        // document, where co-editors and snapshots get it.
        if !self.odt.has_part(&name) {
            self.crdt.put_picture(&name, &bytes, BYTES_ORIGIN);
        }
        name
    }

    /// Insert a picture (the bytes of a PNG, JPEG, GIF, WebP or SVG file)
    /// at `at`, at its own size (its stored resolution, else 96 dpi) scaled
    /// down to fit the text width. It is a float like LaTeX's `[ht]`: it
    /// stays here if it fits, otherwise it goes to the top of the next page
    /// while the text fills this one (in a table or a list item it goes in
    /// the line). One undo step; the caret goes after its anchor. Refused
    /// with `UNSUPPORTED` for any other kind of file and `TOO_LARGE` over
    /// [`MAX_PICTURE_BYTES`].
    pub fn insert_picture(&mut self, at: Pos, bytes: Vec<u8>, now: f64) -> Outcome {
        self.insert_picture_as(at, bytes, Placement::Ht, now)
    }

    /// Like `body_at`, but also permits header and footer paragraphs so logos
    /// and images can be inserted, resized, styled, and deleted in headers/footers.
    fn pic_para_at(&self, flat: usize) -> Option<(String, super::ParaMap)> {
        self.body_at(flat).or_else(|| {
            if self.input.hf_at(flat).is_some() {
                self.para_at(flat)
            } else {
                None
            }
        })
    }

    fn page_spec(&self, page: usize) -> skriv_layout::input::PageSpec {
        self.engine
            .page_format_of(page)
            .and_then(|fi| self.input.formats.get(fi))
            .map(|f| f.spec)
            .unwrap_or(self.input.page)
    }

    /// Like [`Editor::insert_picture`], placed as `placement`. A float
    /// (`Ht`, `Hb`) is only for paragraphs of the body (not in a table or
    /// a list item): elsewhere the picture goes in the line.
    pub fn insert_picture_as(
        &mut self,
        at: Pos,
        bytes: Vec<u8>,
        placement: Placement,
        now: f64,
    ) -> Outcome {
        if bytes.len() > MAX_PICTURE_BYTES {
            return self.refuse(TOO_LARGE);
        }
        let Some(s) = sniff(&bytes) else {
            return self.refuse(UNSUPPORTED);
        };
        let in_hf = self.input.hf_at(at.0).is_some();
        let Some((pid, map)) = self.pic_para_at(at.0) else {
            return self.refuse(super::LOCKED);
        };
        let (mut w, mut h) = s.points();
        let (mw, mh) = self.picture_room(at.0);
        // Header/footer logos fit cleanly in the margin band; body photos stay comfortable inside the page.
        let (max_w, max_h) = if in_hf {
            ((mw * 0.45).max(80.0), 38.0)
        } else {
            (mw, (mh * 0.65).max(120.0))
        };
        let k = (max_w / w).min(max_h / h).min(1.0);
        (w, h) = (w * k, h * k);
        let count: usize = self.input.paras().iter().map(|p| p.images.len()).sum();
        let href = self.add_picture(bytes, &s);
        let mut frame = Frame::picture(&format!("Image{}", count + 1), &href, w, h);
        let placement = if !in_hf && self.floats_allowed(at.0) {
            placement
        } else {
            Placement::Inline
        };
        // What names this picture across the document (and co-editors).
        frame.attrs.set("skriv:id", skriv_model::NodeId::mint().0);
        self.place_frame(&mut frame, placement, (mw, w));
        let json = codec::object_json(&Inline::Frame(frame));
        self.begin(Kind::Structure, at, now);
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        if !self.crdt.insert_text(&pid, pos, &OBJ.to_string()) {
            return self.refuse_begun("the document refused the picture");
        }
        self.textify(&pid);
        // What the character inherited from its neighbours (bold, a link)
        // doesn't belong to the object.
        if let Some(lp) = self.crdt.para(&pid) {
            let keys: std::collections::BTreeSet<String> = lp
                .runs
                .iter()
                .flat_map(|r| r.marks.keys().cloned())
                .filter(|k| k != "obj")
                .collect();
            for k in keys {
                self.crdt.mark(&pid, pos, pos + 1, &k, None);
            }
        }
        self.crdt.mark(&pid, pos, pos + 1, "obj", Some(&json));
        self.crdt.commit();
        if in_hf {
            self.refresh_hf();
        } else {
            self.rederive(at.0);
        }
        let caret = (at.0, self.map(at.0).to_offset(pos + 1));
        let hint = if in_hf {
            EditHint::Full
        } else {
            EditHint::Para(at.0)
        };
        self.finish(hint, false, caret)
    }

    /// Where the picture `ord` of paragraph `pid` sits among its CRDT
    /// positions, and its frame.
    pub(crate) fn picture_object(&self, pid: &str, ord: usize) -> Option<(usize, Frame)> {
        let lp = self.crdt.para(pid)?;
        // A text box has an `ord` of its own (`BOX_ORD` and its place among
        // the paragraph's text boxes), a picture its place among the pictures.
        let want_box = Self::is_box_ord(ord);
        let target = if want_box { ord - BOX_ORD } else { ord };
        let (mut pos, mut seen) = (0usize, 0usize);
        for r in &lp.runs {
            let n = r.text.chars().count();
            if r.text.starts_with(OBJ)
                && let Some(Inline::Frame(f)) =
                    r.marks.get("obj").and_then(|j| codec::parse_object(j))
            {
                let is_pic = f.children.iter().any(|c| matches!(c, FrameChild::Image(_)));
                let is_box = !is_pic && (f.stripped_box().is_some() || f.live_box().is_some());
                if (want_box && is_box) || (!want_box && is_pic) {
                    if seen == target {
                        return Some((pos, f));
                    }
                    seen += 1;
                }
            }
            pos += n;
        }
        None
    }

    /// Give picture `ord` of paragraph `flat` a new frame, as one undo step.
    fn rewrite_picture(
        &mut self,
        flat: usize,
        ord: usize,
        now: f64,
        change: impl FnOnce(&mut Frame) -> bool,
    ) -> Outcome {
        let in_hf = self.input.hf_at(flat).is_some();
        let Some((pid, _)) = self.pic_para_at(flat) else {
            return self.refuse(super::LOCKED);
        };
        let Some((pos, mut frame)) = self.picture_object(&pid, ord) else {
            return self.refuse("no such picture");
        };
        let was_page = frame.attrs.get("text:anchor-type") == Some("page");
        let was_float = frame.attrs.get("skriv:float").is_some();
        if !change(&mut frame) {
            return self.refuse("nothing changed");
        }
        let is_page = frame.attrs.get("text:anchor-type") == Some("page");
        let is_float = frame.attrs.get("skriv:float").is_some();
        frame.meta.dirty = true;
        let json = codec::object_json(&Inline::Frame(frame));
        let at = self.caret;
        self.begin(Kind::Structure, at, now);
        self.crdt.mark(&pid, pos, pos + 1, "obj", Some(&json));
        self.crdt.commit();
        if in_hf {
            self.refresh_hf();
        } else {
            self.rederive(flat);
        }
        let hint = if in_hf || was_page || is_page || was_float || is_float {
            EditHint::Full
        } else {
            EditHint::Para(flat)
        };
        self.finish(hint, false, at)
    }

    /// Make picture `ord` of paragraph `flat` `w` by `h` points. One undo
    /// step. Nothing else about the frame changes.
    pub fn resize_picture(&mut self, flat: usize, ord: usize, w: f32, h: f32, now: f64) -> Outcome {
        if !(w.is_finite() && h.is_finite()) {
            return self.refuse("not a size");
        }
        let (w, h) = (w.clamp(4.0, 5000.0), h.clamp(4.0, 5000.0));
        let cm = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
        self.rewrite_picture(flat, ord, now, |f| {
            // A captioned picture: the picture inside is scaled to the width,
            // the caption's lines follow.
            if let Some(inner) = f.caption_stub_mut() {
                let len = |a: &str| {
                    inner
                        .attrs
                        .get(a)
                        .and_then(skriv_layout::from_model::length)
                };
                let (Some(iw), Some(ih)) = (len("svg:width"), len("svg:height")) else {
                    return false;
                };
                let nh = w * ih / iw.max(1.0);
                if (iw - w).abs() < 0.01 {
                    return false;
                }
                inner.attrs.set("svg:width", cm(w));
                inner.attrs.set("svg:height", cm(nh));
                f.attrs.set("svg:width", cm(w));
                return true;
            }
            let (nw, nh) = (cm(w), cm(h));
            if f.attrs.get("svg:width") == Some(nw.as_str())
                && f.attrs.get("svg:height") == Some(nh.as_str())
            {
                return false;
            }
            f.attrs.set("svg:width", nw);
            f.attrs.set("svg:height", nh);
            // A size relative to the page or the frame's own (`style:rel-*`)
            // would override the one just set.
            f.attrs
                .0
                .retain(|a| !matches!(a.name.as_str(), "style:rel-width" | "style:rel-height"));
            true
        })
    }

    /// Set the alternative text of picture `ord` of paragraph `flat`
    /// (`svg:desc`, LibreOffice's "Alternative text"; empty removes it).
    /// One undo step.
    pub fn set_picture_alt(&mut self, flat: usize, ord: usize, text: &str, now: f64) -> Outcome {
        let clean: String = text
            .chars()
            .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
            .filter(|c| !c.is_control())
            .collect();
        let clean = clean.trim().to_owned();
        self.rewrite_picture(flat, ord, now, |f| {
            if f.alt_text().unwrap_or("") == clean {
                return false;
            }
            f.set_alt_text(&clean);
            true
        })
    }

    /// Take picture `ord` of paragraph `flat` out of the document: one undo
    /// step (the caret stays where the picture was).
    pub fn remove_picture(&mut self, flat: usize, ord: usize, now: f64) -> Outcome {
        let Some((pid, _)) = self.body_at(flat) else {
            return self.refuse(super::LOCKED);
        };
        let Some((pos, _)) = self.picture_object(&pid, ord) else {
            return self.refuse("no such picture");
        };
        let at = self.caret;
        self.begin(Kind::Structure, at, now);
        self.crdt.delete_text(&pid, pos, 1);
        self.textify(&pid);
        self.crdt.commit();
        self.rederive(flat);
        let caret = (flat, self.map(flat).to_offset(pos));
        self.finish(EditHint::Para(flat), false, caret)
    }

    /// The pictures put into the document since it was opened that its
    /// current state still uses, and the names of those it no longer uses
    /// that the package holds (put in, saved, then undone): the next save
    /// leaves them out.
    pub(crate) fn pictures_in_use(
        &self,
        doc: &skriv_model::Document,
    ) -> (Vec<AddedPart>, Vec<String>) {
        let names = self.crdt.picture_names();
        if names.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let json = serde_json::to_string(&doc.body).unwrap_or_default();
        let (mut used, mut unused) = (Vec::new(), Vec::new());
        for name in names {
            if json.contains(&format!("\"{name}\"")) {
                if let Some(bytes) = self.crdt.picture(&name)
                    && let Some(s) = sniff(&bytes)
                {
                    used.push((name, bytes, s.mime.to_owned()));
                }
            } else if self.odt.has_part(&name) {
                unused.push(name);
            }
        }
        (used, unused)
    }
}

/// How a picture sits (the choices of the picture menu): in the line, as a
/// float with a LaTeX-like rule, or anchored with text wrapped around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// In the line, like a character ("I tekst").
    Inline,
    /// A float: here, else at the top of the next page (`[ht]`, the default).
    Ht,
    /// A float: here, else at the bottom of the next page (`[hb]`).
    Hb,
    /// Text on both sides ("Firkant").
    Square(Anchor),
    /// Text above and below ("Over og under").
    TopBottom(Anchor),
    /// Behind the text ("Bag tekst").
    Behind(Anchor),
    /// In front of the text ("Foran tekst").
    Front(Anchor),
}

/// What a floating picture is anchored to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// At a character of the paragraph (the chip).
    Char,
    /// At the paragraph.
    Para,
    /// At a place on the page.
    Page,
}

impl Placement {
    /// From the names the app uses: `inline`, `ht`, `hb`, `square`,
    /// `topbottom`, `behind`, `front`, and for the last four an anchor
    /// (`char`, `para`, `page`).
    pub fn parse(mode: &str, anchor: &str) -> Option<Placement> {
        let a = match anchor {
            "para" => Anchor::Para,
            "page" => Anchor::Page,
            _ => Anchor::Char,
        };
        Some(match mode {
            "inline" => Placement::Inline,
            "ht" => Placement::Ht,
            "hb" => Placement::Hb,
            "square" => Placement::Square(a),
            "topbottom" => Placement::TopBottom(a),
            "behind" => Placement::Behind(a),
            "front" => Placement::Front(a),
            _ => return None,
        })
    }

    /// The names [`Placement::parse`] takes.
    pub fn names(self) -> (&'static str, &'static str) {
        let an = |a: Anchor| match a {
            Anchor::Char => "char",
            Anchor::Para => "para",
            Anchor::Page => "page",
        };
        match self {
            Placement::Inline => ("inline", ""),
            Placement::Ht => ("ht", ""),
            Placement::Hb => ("hb", ""),
            Placement::Square(a) => ("square", an(a)),
            Placement::TopBottom(a) => ("topbottom", an(a)),
            Placement::Behind(a) => ("behind", an(a)),
            Placement::Front(a) => ("front", an(a)),
        }
    }
}

/// The placement a frame holds: what `skriv:float`, `skriv:wrap` and the
/// anchor say, or none for one placed by its style alone (a file's).
pub fn placement_of(f: &Frame) -> Option<Placement> {
    let anchor = match f.attrs.get("text:anchor-type") {
        Some("as-char") => return Some(Placement::Inline),
        Some("paragraph") => Anchor::Para,
        Some("page") => Anchor::Page,
        _ => Anchor::Char,
    };
    match f.attrs.get("skriv:float") {
        Some("ht") => return Some(Placement::Ht),
        Some("hb") => return Some(Placement::Hb),
        _ => {}
    }
    Some(match f.attrs.get("skriv:wrap")? {
        "square" => Placement::Square(anchor),
        "topbottom" => Placement::TopBottom(anchor),
        "behind" => Placement::Behind(anchor),
        "front" => Placement::Front(anchor),
        _ => return None,
    })
}

impl Editor {
    /// The picture `href` at its natural size in points (its pixels at the
    /// resolution it states, else 96 dpi: what LibreOffice takes it for).
    pub fn natural_size(&self, href: &str) -> Option<(f32, f32)> {
        let (bytes, _) = self.image(href)?;
        sniff(&bytes).map(|s| s.points())
    }

    /// What is cut off a picture as fractions of it (top, right, bottom,
    /// left), or none: skriv's own are fractions already, a file's `fo:clip`
    /// is lengths on the picture at its natural size.
    pub fn clip_fractions(
        &self,
        href: &str,
        clip: Option<skriv_layout::input::Clip>,
    ) -> Option<[f32; 4]> {
        use skriv_layout::input::Clip;
        let f = match clip? {
            Clip::Frac(f) => f,
            Clip::Len([t, r, b, l]) => {
                let (w, h) = self.natural_size(href)?;
                [t / h, r / w, b / h, l / w]
            }
        };
        let f = f.map(|v| {
            if v.is_finite() {
                v.clamp(0.0, 0.95)
            } else {
                0.0
            }
        });
        // Something has to be left of it.
        (f[0] + f[2] < 0.98 && f[1] + f[3] < 0.98).then_some(f)
    }

    /// Floats and wrapped pictures have their anchor in a paragraph of the
    /// body (the layout places them there), not in a table cell, which has
    /// no room for them.
    pub(crate) fn floats_allowed(&self, flat: usize) -> bool {
        matches!(self.block_of(flat), Some((_, None)))
    }

    /// Put `placement` on `frame`: the anchor, the skriv attributes the
    /// layout reads and the offsets. The saved file gets the standard ODF
    /// form of it (see `resolve_frames`). `(room, width)` is the room a
    /// picture of this size has across and its width, for a first offset.
    pub(crate) fn place_frame(
        &self,
        frame: &mut Frame,
        placement: Placement,
        (room, width): (f32, f32),
    ) {
        let cm = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
        // A text box keeps its own style (outline, padding, fill).
        let boxed = frame.stripped_box().is_some() || frame.live_box().is_some();
        let a = &mut frame.attrs;
        for n in [
            "skriv:float",
            "skriv:wrap",
            "skriv:pin",
            "svg:x",
            "svg:y",
            "draw:style-name",
            "text:anchor-page-number",
        ] {
            if boxed && n == "draw:style-name" {
                continue;
            }
            a.remove(n);
        }
        let (mode, anchor) = placement.names();
        match placement {
            Placement::Inline => a.set("text:anchor-type", "as-char"),
            Placement::Ht | Placement::Hb => {
                a.set("text:anchor-type", "char");
                a.set("skriv:float", mode);
            }
            Placement::Square(an)
            | Placement::TopBottom(an)
            | Placement::Behind(an)
            | Placement::Front(an) => {
                let _ = anchor;
                a.set(
                    "text:anchor-type",
                    match an {
                        Anchor::Char => "char",
                        Anchor::Para => "paragraph",
                        Anchor::Page => "page",
                    },
                );
                a.set("skriv:wrap", mode);
                // Square and the two through-the-text modes sit at the right
                // margin to start with; "over og under" is centred.
                let x = match placement {
                    Placement::TopBottom(_) => ((room - width) / 2.0).max(0.0),
                    _ => (room - width).max(0.0),
                };
                a.set("svg:x", cm(x));
                a.set("svg:y", cm(0.0));
            }
        }
    }

    /// Give picture `ord` of paragraph `flat` a new placement: one undo
    /// step. A float or a wrapped picture needs a paragraph of the body.
    pub fn set_picture_placement(
        &mut self,
        flat: usize,
        ord: usize,
        placement: Placement,
        now: f64,
    ) -> Outcome {
        if placement != Placement::Inline && !self.floats_allowed(flat) {
            return self.refuse("a picture in a table or a list stays in the line");
        }
        let (room, _) = self.picture_room(flat);
        let this = self.clone_frame(flat, ord);
        let width = this
            .as_ref()
            .and_then(|f| f.attrs.get("svg:width"))
            .and_then(|w| w.strip_suffix("cm"))
            .and_then(|w| w.parse::<f32>().ok())
            .map_or(0.0, |cm| cm / 2.54 * 72.0);
        let prev = this.as_ref().and_then(placement_of);
        if prev == Some(placement) {
            return self.refuse("nothing changed");
        }
        // When switching a full-width picture into Wrap text (Square), shrink it
        // to half the body width so text can actually wrap beside it right away.
        let shrink_for_wrap = matches!(placement, Placement::Square(_))
            && !matches!(prev, Some(Placement::Square(_)))
            && width > room * 0.72
            && room > 80.0;
        let effective_width = if shrink_for_wrap { room * 0.5 } else { width };
        // Fixed to the page, a picture stays where it is on it.
        let now_at = self.pid_of(flat).and_then(|pid| {
            self.pages().pages.iter().enumerate().find_map(|(pg, p)| {
                p.images
                    .iter()
                    .find(|i| i.id == pid && i.ord == ord)
                    .map(|i| (pg, i.x, i.y))
            })
        });
        self.rewrite_picture_ref(flat, ord, now, |ed, f| {
            if shrink_for_wrap {
                let cm_val = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
                let old_h = f
                    .attrs
                    .get("svg:height")
                    .and_then(|h| h.strip_suffix("cm"))
                    .and_then(|h| h.parse::<f32>().ok())
                    .map_or(0.0, |c| c / 2.54 * 72.0);
                if width > 0.0 && old_h > 0.0 {
                    let new_h = old_h * (effective_width / width);
                    f.attrs.set("svg:width", cm_val(effective_width));
                    f.attrs.set("svg:height", cm_val(new_h));
                }
            }
            ed.place_frame(f, placement, (room, effective_width));
            if let (
                Placement::Square(Anchor::Page)
                | Placement::TopBottom(Anchor::Page)
                | Placement::Behind(Anchor::Page)
                | Placement::Front(Anchor::Page),
                Some((pg, x, y)),
            ) = (placement, now_at)
            {
                let cm = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
                f.attrs.set("text:anchor-page-number", (pg + 1).to_string());
                f.attrs.set("svg:x", cm(x));
                f.attrs.set("svg:y", cm(y));
            }
            true
        })
    }

    /// The placement of picture `ord` of paragraph `flat`, if skriv placed it
    /// (a picture of a file placed by its own graphic style has none).
    pub fn picture_placement(&self, flat: usize, ord: usize) -> Option<Placement> {
        self.clone_frame(flat, ord).as_ref().and_then(placement_of)
    }

    /// Move picture `ord` of paragraph `flat` to `to`: its anchor character
    /// goes there (the picture moves with the text it is anchored to). A
    /// float or wrapped picture put in a table or list keeps to the line.
    /// One undo step. Positions in the paragraph the picture is in are those
    /// before it moved.
    pub fn move_picture(&mut self, flat: usize, ord: usize, to: Pos, now: f64) -> Outcome {
        let Some((pid, _)) = self.body_at(flat) else {
            return self.refuse(super::LOCKED);
        };
        let Some((pos, mut frame)) = self.picture_object(&pid, ord) else {
            return self.refuse("no such picture");
        };
        let Some((tid, tmap)) = self.body_at(to.0) else {
            return self.refuse(super::LOCKED);
        };
        let to_off = to.1.min(self.para_len(to.0));
        let target = tmap.to_pos(to_off, true, Snap::After);
        if tid == pid && (target == pos || target == pos + 1) {
            return self.refuse("nothing changed");
        }
        if !self.floats_allowed(to.0)
            && let Some(p) = placement_of(&frame)
            && p != Placement::Inline
        {
            let (room, w) = (self.picture_room(to.0).0, 0.0);
            self.place_frame(&mut frame, Placement::Inline, (room, w));
        }
        frame.meta.dirty = true;
        let json = codec::object_json(&Inline::Frame(frame));
        let at = self.caret;
        self.begin(Kind::Structure, at, now);
        // Insert first, so the old position stays valid while it is used.
        if !self.crdt.insert_text(&tid, target, &OBJ.to_string()) {
            self.end_group();
            return self.refuse("the document refused the picture");
        }
        self.textify(&tid);
        let old = if tid == pid && target <= pos {
            pos + 1
        } else {
            pos
        };
        self.crdt.delete_text(&pid, old, 1);
        self.textify(&pid);
        // Where the character is now.
        let at_new = if tid == pid && target > pos {
            target - 1
        } else {
            target
        };
        if let Some(lp) = self.crdt.para(&tid) {
            let keys: std::collections::BTreeSet<String> = lp
                .runs
                .iter()
                .flat_map(|r| r.marks.keys().cloned())
                .filter(|k| k != "obj")
                .collect();
            for k in keys {
                self.crdt.mark(&tid, at_new, at_new + 1, &k, None);
            }
            self.crdt.mark(&tid, at_new, at_new + 1, "obj", Some(&json));
        }
        self.crdt.commit();
        self.rederive(flat);
        if tid != pid {
            self.rederive(to.0);
        }
        let caret = (to.0, self.map(to.0).to_offset(at_new + 1));
        let hint = if tid == pid {
            EditHint::Para(flat)
        } else {
            EditHint::Full
        };
        self.finish(hint, false, caret)
    }

    /// Move a floating picture (the wrap modes) by `dx`, `dy` points from
    /// where it is: its offset from the anchor. One undo step. Floats and
    /// pictures in the line have no offset.
    pub fn nudge_picture(
        &mut self,
        flat: usize,
        ord: usize,
        dx: f32,
        dy: f32,
        now: f64,
    ) -> Outcome {
        if !(dx.is_finite() && dy.is_finite()) {
            return self.refuse("not a distance");
        }
        let pt = |a: Option<&str>| {
            a.and_then(|v| v.strip_suffix("cm"))
                .and_then(|v| v.parse::<f32>().ok())
                .map_or(0.0, |cm| cm / 2.54 * 72.0)
        };
        let cm = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
        self.rewrite_picture(flat, ord, now, |f| {
            let Some(wrap) = f.attrs.get("skriv:wrap") else {
                return false;
            };
            let is_page = f.attrs.get("text:anchor-type") == Some("page");
            let x = pt(f.attrs.get("svg:x")) + dx;
            let raw_y = pt(f.attrs.get("svg:y")) + dy;
            // Text-wrapping modes anchored to a paragraph cannot wrap earlier
            // paragraphs above their anchor; keep y >= 0 so they never float
            // backward over text that was already laid out.
            let y = if !is_page && matches!(wrap, "square" | "topbottom") {
                raw_y.max(0.0)
            } else {
                raw_y
            };
            f.attrs.remove("skriv:pin");
            f.attrs.set("svg:x", cm(x));
            f.attrs.set("svg:y", cm(y));
            true
        })
    }

    /// Set or clear the visual frame style preset on picture `ord` of paragraph
    /// `flat` (`"shadow"`, `"elevated"`, `"rounded"`, `"card"`, `"frame"`, or `None`).
    pub fn set_picture_style(
        &mut self,
        flat: usize,
        ord: usize,
        style: Option<&str>,
        now: f64,
    ) -> Outcome {
        let clean = style.map(str::trim).filter(|s| !s.is_empty());
        self.rewrite_picture(flat, ord, now, |f| {
            let cur = f.attrs.get("skriv:style");
            if cur == clean {
                return false;
            }
            match clean {
                Some(v) => f.attrs.set("skriv:style", v),
                None => {
                    f.attrs.remove("skriv:style");
                }
            }
            true
        })
    }

    /// Snap a picture immediately to the `"top"` or `"bottom"` edge of its
    /// current page (centered horizontally, fixed to the page so surrounding
    /// text flows cleanly below/above it). One undo step.
    pub fn snap_picture_page(&mut self, flat: usize, ord: usize, edge: &str, now: f64) -> Outcome {
        if !self.floats_allowed(flat) {
            return self.refuse("a picture in a table or a list stays in the line");
        }
        let Some((pg, cur_w, cur_h)) = self.pid_of(flat).and_then(|pid| {
            self.pages().pages.iter().enumerate().find_map(|(pg, p)| {
                p.images
                    .iter()
                    .find(|i| i.id == pid && i.ord == ord)
                    .map(|i| (pg, i.w, i.h))
            })
        }) else {
            return self.refuse("no such picture");
        };
        let spec = self.page_spec(pg);
        let body_w = spec.body_width();
        let body_h = spec.body_height();
        let top = spec.body_top();
        let bottom_limit = spec.body_top() + body_h;
        let x = spec.left + ((body_w - cur_w) / 2.0).max(0.0);
        let y = if edge == "bottom" {
            (bottom_limit - cur_h).max(top)
        } else {
            top
        };
        let pin = if edge == "bottom" { "bottom" } else { "top" };
        let cm = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
        self.rewrite_picture_ref(flat, ord, now, |ed, f| {
            ed.place_frame(f, Placement::TopBottom(Anchor::Page), (body_w, cur_w));
            f.attrs.set("text:anchor-page-number", (pg + 1).to_string());
            f.attrs.set("skriv:pin", pin);
            f.attrs.set("svg:x", cm(x));
            f.attrs.set("svg:y", cm(y));
            true
        })
    }

    /// Live-drag a picture to page coordinates `(page_x, page_y)` on `page`,
    /// re-anchoring to `target_flat` if needed for paragraph-anchored wrapping
    /// modes. Coalesces all frames of one drag into a single undo step until
    /// [`Editor::end_picture_drag`] is called.
    #[allow(clippy::too_many_arguments)]
    pub fn drag_picture(
        &mut self,
        flat: usize,
        ord: usize,
        target_flat: usize,
        page_x: f32,
        page_y: f32,
        page: usize,
        now: f64,
    ) -> Outcome {
        if !(page_x.is_finite() && page_y.is_finite()) {
            return self.refuse("not a distance");
        }
        let Some((pid, _)) = self.body_at(flat) else {
            return self.refuse(super::LOCKED);
        };
        let Some((pos, mut frame)) = self.picture_object(&pid, ord) else {
            return self.refuse("no such picture");
        };
        let Some(pl) = placement_of(&frame) else {
            return self.refuse("nothing changed");
        };
        if pl == Placement::Inline {
            return self.refuse("nothing changed");
        }
        let spec = self.page_spec(page);
        let body_w = spec.body_width();
        let body_h = spec.body_height();
        let body_top = spec.body_top();
        frame.attrs.remove("skriv:pin");
        let cm = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
        let read_cm = |a: Option<&str>| {
            a.and_then(|v| v.strip_suffix("cm"))
                .and_then(|v| v.parse::<f32>().ok())
                .map_or(0.0, |c| c / 2.54 * 72.0)
        };
        let mut width = read_cm(frame.attrs.get("svg:width"));
        let mut height = read_cm(frame.attrs.get("svg:height"));

        // Dragging an Auto (ht/hb) float converts it seamlessly to Wrap text.
        if matches!(pl, Placement::Ht | Placement::Hb) {
            if width > body_w * 0.72 && body_w > 80.0 && height > 0.0 {
                let new_w = body_w * 0.5;
                height *= new_w / width;
                width = new_w;
                frame.attrs.set("svg:width", cm(width));
                frame.attrs.set("svg:height", cm(height));
            }
            self.place_frame(&mut frame, Placement::Square(Anchor::Char), (body_w, width));
        }

        let wrap = frame.attrs.get("skriv:wrap").unwrap_or("square").to_owned();
        let is_page = frame.attrs.get("text:anchor-type") == Some("page");
        let reanchor_flat = if !is_page
            && matches!(wrap.as_str(), "square" | "topbottom")
            && target_flat != flat
            && self.floats_allowed(target_flat)
            && self.body_at(target_flat).is_some()
        {
            target_flat
        } else {
            flat
        };

        // Compute svg:x / svg:y from desired page coordinates in Rust so there
        // is zero coordinate drift between JS and layout.
        if is_page {
            let header_bot = self.pages().pages.get(page).and_then(|p| {
                p.furniture
                    .lines
                    .iter()
                    .filter(|l| l.y < spec.height / 2.0)
                    .map(|l| l.y + l.height)
                    .reduce(f32::max)
            });
            let min_y = header_bot.map_or(body_top, |hb| (hb + 6.0).max(body_top));
            let clamped_x = page_x.clamp(spec.left, (spec.left + body_w - width).max(spec.left));
            let clamped_y = page_y.clamp(min_y, (body_top + body_h - height).max(min_y));
            frame
                .attrs
                .set("text:anchor-page-number", (page + 1).to_string());
            frame.attrs.set("svg:x", cm(clamped_x));
            frame.attrs.set("svg:y", cm(clamped_y));
        } else {
            // Find the target paragraph's exact vertical anchor origin.
            // When staying on the same paragraph, `cur_y - old_svg_y` cancels
            // out any `lead` (e.g. Break text) so dragging never stalls.
            let old_rel_y = read_cm(frame.attrs.get("svg:y"));
            let cur_img_y = self.pages().pages.iter().find_map(|p| {
                p.images
                    .iter()
                    .find(|i| i.id == pid && i.ord == ord)
                    .map(|i| i.y)
            });
            let para_top = if reanchor_flat == flat
                && let Some(cy) = cur_img_y
            {
                cy - old_rel_y
            } else {
                self.pages()
                    .pages
                    .iter()
                    .find_map(|p| {
                        p.lines
                            .iter()
                            .find(|l| l.para == reanchor_flat)
                            .map(|l| l.y)
                    })
                    .unwrap_or(body_top)
            };
            let rel_x = (page_x - spec.left).clamp(0.0, (body_w - width).max(0.0));
            let raw_y = page_y - para_top;
            let rel_y = if matches!(wrap.as_str(), "square" | "topbottom") {
                raw_y.max(0.0)
            } else {
                raw_y
            };
            frame.attrs.set("svg:x", cm(rel_x));
            frame.attrs.set("svg:y", cm(rel_y));
        }

        frame.meta.dirty = true;
        let json = codec::object_json(&Inline::Frame(frame));
        let at = self.caret;
        self.begin(Kind::Drag, at, now);
        let final_caret = if reanchor_flat != flat {
            let Some((tid, tmap)) = self.body_at(reanchor_flat) else {
                self.end_group();
                return self.refuse(super::LOCKED);
            };
            let target = tmap.to_pos(0, true, Snap::After);
            if !self.crdt.insert_text(&tid, target, &OBJ.to_string()) {
                self.end_group();
                return self.refuse("the document refused the picture");
            }
            self.textify(&tid);
            self.crdt.delete_text(&pid, pos, 1);
            self.textify(&pid);
            if let Some(lp) = self.crdt.para(&tid) {
                let keys: std::collections::BTreeSet<String> = lp
                    .runs
                    .iter()
                    .flat_map(|r| r.marks.keys().cloned())
                    .filter(|k| k != "obj")
                    .collect();
                for k in keys {
                    self.crdt.mark(&tid, target, target + 1, &k, None);
                }
                self.crdt.mark(&tid, target, target + 1, "obj", Some(&json));
            }
            self.crdt.commit();
            self.rederive(flat);
            self.rederive(reanchor_flat);
            (reanchor_flat, self.map(reanchor_flat).to_offset(target + 1))
        } else {
            self.crdt.mark(&pid, pos, pos + 1, "obj", Some(&json));
            self.crdt.commit();
            self.rederive(flat);
            (flat, self.map(flat).to_offset(pos + 1))
        };
        self.finish(EditHint::Full, false, final_caret)
    }

    /// Close an active live picture drag so the entire drag is one undo step.
    pub fn end_picture_drag(&mut self) {
        if matches!(
            self.group,
            Some(super::Group {
                kind: Kind::Drag,
                ..
            })
        ) {
            self.end_group();
        }
    }

    /// What is cut off picture `ord` of paragraph `flat` now, as fractions of
    /// the picture (top, right, bottom, left); none if nothing is.
    pub fn picture_crop(&self, flat: usize, ord: usize) -> Option<[f32; 4]> {
        let pid = self.pid_of(flat)?;
        let im = self
            .pages()
            .pages
            .iter()
            .flat_map(|p| p.images.iter())
            .find(|i| i.id == pid && i.ord == ord)?;
        self.clip_fractions(&im.href, im.look.clip)
    }

    /// Trim picture `ord` of paragraph `flat` to `crop` (top, right, bottom,
    /// left, as fractions of the whole picture). The picture keeps its scale:
    /// the frame shrinks (or grows back) by what the visible part does, and a
    /// frame with an offset from its anchor keeps the picture's untrimmed
    /// part where it was. One undo step.
    pub fn crop_picture(&mut self, flat: usize, ord: usize, crop: [f32; 4], now: f64) -> Outcome {
        if Self::is_box_ord(ord) {
            return self.refuse("a text box can't be cropped");
        }
        if crop.iter().any(|v| !v.is_finite()) {
            return self.refuse("not a crop");
        }
        let c = crop.map(|v| v.clamp(0.0, 0.9));
        if c[0] + c[2] > 0.9 || c[1] + c[3] > 0.9 {
            return self.refuse("not a crop");
        }
        let cur = self.picture_crop(flat, ord).unwrap_or([0.0; 4]);
        if cur.iter().zip(&c).all(|(a, b)| (a - b).abs() < 1e-4) {
            return self.refuse("nothing changed");
        }
        self.rewrite_picture(flat, ord, now, |f| {
            let len = |a: &str| f.attrs.get(a).and_then(skriv_layout::from_model::length);
            let (Some(w), Some(h)) = (len("svg:width"), len("svg:height")) else {
                return false;
            };
            let (ow, oh) = (1.0 - cur[1] - cur[3], 1.0 - cur[0] - cur[2]);
            let (nw, nh) = (1.0 - c[1] - c[3], 1.0 - c[0] - c[2]);
            let (new_w, new_h) = ((w * nw / ow).max(4.0), (h * nh / oh).max(4.0));
            let cm = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
            let turned = frame_rotation(f) != 0.0;
            let mut shifted = Vec::new();
            if !turned {
                // The left and top edges move with what is trimmed there.
                for (attr, now, was, size, vis) in [
                    ("svg:x", c[3], cur[3], w, ow),
                    ("svg:y", c[0], cur[0], h, oh),
                ] {
                    if let Some(v) = len(attr) {
                        shifted.push((attr, cm(v + size * (now - was) / vis)));
                    }
                }
            }
            for (attr, v) in shifted {
                f.attrs.set(attr, v);
            }
            f.attrs.set("svg:width", cm(new_w));
            f.attrs.set("svg:height", cm(new_h));
            f.attrs
                .0
                .retain(|a| !matches!(a.name.as_str(), "style:rel-width" | "style:rel-height"));
            let v = c.map(|x| trim_float(f64::from(x)));
            f.attrs
                .set("skriv:crop", format!("{} {} {} {}", v[0], v[1], v[2], v[3]));
            true
        })
    }

    /// Take the crop off picture `ord` of paragraph `flat`: the frame grows
    /// back to the whole picture at the scale it has. One undo step.
    pub fn reset_crop(&mut self, flat: usize, ord: usize, now: f64) -> Outcome {
        self.crop_picture(flat, ord, [0.0; 4], now)
    }

    /// Turn picture `ord` of paragraph `flat` to `deg` degrees clockwise (0 to
    /// 360; any number is taken modulo that). One undo step.
    pub fn rotate_picture(&mut self, flat: usize, ord: usize, deg: f32, now: f64) -> Outcome {
        if Self::is_box_ord(ord) {
            return self.refuse("a text box can't be turned");
        }
        if !deg.is_finite() {
            return self.refuse("not an angle");
        }
        let mut d = (f64::from(deg) * 1000.0).round() / 1000.0;
        d = d.rem_euclid(360.0);
        self.rewrite_picture(flat, ord, now, |f| {
            if (f64::from(frame_rotation(f)) - d).abs() < 0.0005
                || d == 0.0 && frame_rotation(f) == 0.0
            {
                return false;
            }
            if d == 0.0 && f.attrs.get("draw:transform").is_none() {
                f.attrs.remove("skriv:rotate");
            } else {
                f.attrs.set("skriv:rotate", trim_float(d));
            }
            true
        })
    }

    /// Turn picture `ord` of paragraph `flat` by `delta` degrees clockwise
    /// ("Rotér 90° til højre" is 90, "til venstre" -90). One undo step.
    pub fn rotate_picture_by(&mut self, flat: usize, ord: usize, delta: f32, now: f64) -> Outcome {
        let Some(f) = self.clone_frame(flat, ord) else {
            return self.refuse("no such picture");
        };
        self.rotate_picture(flat, ord, frame_rotation(&f) + delta, now)
    }

    /// How far picture `ord` of paragraph `flat` is turned, degrees clockwise.
    pub fn picture_rotation(&self, flat: usize, ord: usize) -> f32 {
        self.clone_frame(flat, ord)
            .map_or(0.0, |f| frame_rotation(&f))
    }

    fn pid_of(&self, flat: usize) -> Option<String> {
        self.pic_para_at(flat).map(|(pid, _)| pid)
    }

    fn clone_frame(&self, flat: usize, ord: usize) -> Option<Frame> {
        let (pid, _) = self.pic_para_at(flat)?;
        self.picture_object(&pid, ord).map(|(_, f)| f)
    }

    /// Like `rewrite_picture`, with the editor lent to the change.
    fn rewrite_picture_ref(
        &mut self,
        flat: usize,
        ord: usize,
        now: f64,
        change: impl FnOnce(&Self, &mut Frame) -> bool,
    ) -> Outcome {
        let Some((pid, _)) = self.pic_para_at(flat) else {
            return self.refuse(super::LOCKED);
        };
        let Some((_, mut frame)) = self.picture_object(&pid, ord) else {
            return self.refuse("no such picture");
        };
        let copy = {
            let mut tmp = frame.clone();
            if !change(self, &mut tmp) {
                return self.refuse("nothing changed");
            }
            tmp
        };
        frame = copy;
        self.rewrite_picture(flat, ord, now, move |f| {
            *f = frame;
            true
        })
    }
}

/// The graphic properties of the ODF form of a placement, with the name of
/// the automatic style that holds them, for a frame anchored to `anchor`
/// (`paragraph`, `char` or `page`).
fn graphic_style(name: &str, props: &[(&str, &str)]) -> StyleEntry {
    let mut attrs = skriv_model::Attrs::default();
    attrs.set("style:name", name);
    attrs.set("style:family", "graphic");
    let mut gp = skriv_model::Attrs::default();
    for (k, v) in props {
        gp.set(k, *v);
    }
    StyleEntry::Style(Style {
        meta: NodeMeta::new(),
        default: false,
        attrs,
        children: vec![StyleChild::Props(PropertySet {
            meta: NodeMeta::new(),
            name: "style:graphic-properties".into(),
            attrs: gp,
            children: Vec::new(),
        })],
    })
}

impl Editor {
    /// The standard ODF form of every placement skriv holds as its own
    /// attributes (`skriv:float`, `skriv:wrap`), written into the exported
    /// model before saving: the anchor, an automatic graphic style
    /// (`skrFloatHere` and so on: one for each kind, shared) and for a float
    /// the place the layout gave it. The intent stays in the `skriv:`
    /// attributes. A frame that already says all of it is left alone, so
    /// saving a file again changes nothing. Returns whether styles were added.
    pub(crate) fn resolve_frames(&self, doc: &mut Document) -> bool {
        // Where the layout put each picture: (paragraph ID, ord) → page, edge.
        let mut seen: std::collections::HashMap<(String, usize), (usize, Option<FloatEdge>)> =
            std::collections::HashMap::new();
        for (pg, page) in self.pages().pages.iter().enumerate() {
            for im in &page.images {
                let PlacedImage { id, ord, float, .. } = im;
                seen.insert((id.clone(), *ord), (pg, float.map(|f| f.edge)));
            }
        }
        let nat = |href: &str| self.natural_size(href);
        let wanted = {
            let Document { body, styles, .. } = &mut *doc;
            let mut cx = Resolve {
                seen: &seen,
                wanted: Vec::new(),
                nat: &nat,
                styles,
            };
            for b in body.iter_mut() {
                resolve_block(b, &mut cx);
            }
            cx.wanted
        };
        // A picture anchored twice (two co-editors moved it at once) is
        // saved once: the first anchor in document order.
        let mut keys = std::collections::HashSet::new();
        for b in &mut doc.body {
            drop_duplicate_frames(b, &mut keys);
        }
        let mut added = false;
        for e in wanted {
            let StyleEntry::Style(s) = &e else { continue };
            let name = s.name().unwrap_or("");
            if doc.styles.find("graphic", name).is_none() {
                doc.styles.content_automatic.push(e);
                added = true;
            }
        }
        added
    }
}

type Seen = std::collections::HashMap<(String, usize), (usize, Option<FloatEdge>)>;

/// What `resolve_frames` carries down the document.
struct Resolve<'a> {
    seen: &'a Seen,
    wanted: Vec<StyleEntry>,
    /// A picture's natural size in points.
    nat: &'a dyn Fn(&str) -> Option<(f32, f32)>,
    styles: &'a skriv_model::Styles,
}

fn resolve_block(b: &mut MBlock, cx: &mut Resolve) {
    match b {
        MBlock::Paragraph(p) => {
            let id = p.meta.id.0.clone();
            let (mut ord, mut boxes) = (0usize, 0usize);
            for i in &mut p.content {
                let Inline::Frame(f) = i else { continue };
                let is_pic = f.children.iter().any(|c| matches!(c, FrameChild::Image(_)));
                let is_box = !is_pic && f.live_box().is_some();
                if !is_pic && !is_box {
                    continue;
                }
                let this = if is_box {
                    boxes += 1;
                    BOX_ORD + boxes - 1
                } else {
                    ord += 1;
                    ord - 1
                };
                let at = cx.seen.get(&(id.clone(), this)).copied();
                let before = f.attrs.clone();
                resolve_frame(f, at, cx);
                if f.attrs != before {
                    f.meta.dirty = true;
                }
            }
        }
        MBlock::List(l) => {
            for c in &mut l.children {
                if let ListChild::Item(i) = c {
                    for b in &mut i.blocks {
                        resolve_block(b, cx);
                    }
                }
            }
        }
        MBlock::Section(s) => {
            for b in &mut s.blocks {
                resolve_block(b, cx);
            }
        }
        _ => {}
    }
}

/// The attributes `skriv:crop` holds: top, right, bottom, left, as fractions.
pub(crate) fn crop_of(f: &Frame) -> Option<[f32; 4]> {
    let v: Vec<f32> = f
        .attrs
        .get("skriv:crop")?
        .split_whitespace()
        .filter_map(|x| x.parse().ok())
        .collect();
    <[f32; 4]>::try_from(v).ok()
}

/// A style name without the `Clip<8 hex digits>` that crops add.
fn without_clip(name: &str) -> &str {
    match name.rfind("Clip") {
        Some(i) if name.len() == i + 12 && name[i + 4..].chars().all(|c| c.is_ascii_hexdigit()) => {
            &name[..i]
        }
        _ => name,
    }
}

/// `fo:clip` for lengths in points: what LibreOffice reads and writes.
fn clip_value(pt: [f32; 4]) -> String {
    let cm = |v: f32| format!("{:.3}cm", f64::from(v) / 72.0 * 2.54);
    format!(
        "rect({}, {}, {}, {})",
        cm(pt[0]),
        cm(pt[1]),
        cm(pt[2]),
        cm(pt[3])
    )
}

/// ODF's form of a rotation about the frame's centre, as LibreOffice writes
/// it: `translate (-cx -cy) rotate (a) translate (cx cy)`, `a` in radians
/// counter-clockwise, 0 to 2 pi.
fn transform_value(deg_cw: f32, x: f32, y: f32, w: f32, h: f32) -> String {
    let cm = |v: f32| format!("{:.4}cm", f64::from(v) / 72.0 * 2.54);
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let ccw = (360.0 - deg_cw).rem_euclid(360.0);
    format!(
        "translate (-{} -{}) rotate ({}) translate ({} {})",
        cm(cx),
        cm(cy),
        trim_float(f64::from(ccw).to_radians()),
        cm(cx),
        cm(cy)
    )
}

fn trim_float(v: f64) -> String {
    let s = format!("{v:.12}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() { "0".into() } else { s.into() }
}

fn fnv(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn graphic_props_mut(e: &mut StyleEntry) -> Option<&mut skriv_model::Attrs> {
    let StyleEntry::Style(s) = e else { return None };
    s.children.iter_mut().find_map(|c| match c {
        StyleChild::Props(p) if p.name == "style:graphic-properties" => Some(&mut p.attrs),
        _ => None,
    })
}

/// The ODF form of one picture frame: its placement (anchor and automatic
/// style), crop (`fo:clip` in the style, one per distinct crop) and rotation
/// (`draw:transform`). Whatever skriv holds as `skriv:` attributes is
/// written; a frame that has none and is a file's own is left as it was.
fn resolve_frame(f: &mut Frame, at: Option<(usize, Option<FloatEdge>)>, cx: &mut Resolve) {
    let rot = frame_rotation(f);
    let turned = f.attrs.get("skriv:rotate").is_some();
    let (w, h) = f.size();
    let len = |v: Option<&str>| v.and_then(skriv_layout::from_model::length).unwrap_or(0.0);
    let (w, h) = (len(w), len(h));
    // The style the frame will have: the placement's, or the file's own.
    let mut style: Option<(String, StyleEntry)> = None;
    let mut pl = placement_of(f).filter(|p| *p != Placement::Inline);
    if f.attrs.get("text:anchor-type") == Some("as-char") {
        pl = None;
    }
    if let Some(pl) = pl {
        let (name, anchor, page, mut props) = standard_form(pl, at);
        f.attrs.set("text:anchor-type", anchor);
        match page {
            Some(n) => f.attrs.set("text:anchor-page-number", n.to_string()),
            None => {
                f.attrs.remove("text:anchor-page-number");
            }
        }
        // A turned float: LibreOffice puts the unturned frame where the style says
        // and turns it about its centre, so the turned box would stick out above;
        // the frame is put (h' - h) / 2 lower so the box starts where skriv's does.
        let turned_float = rot != 0.0
            && matches!(pl, Placement::Ht | Placement::Hb)
            && at.and_then(|a| a.1) != Some(FloatEdge::Bottom);
        if turned_float {
            let (_, bh) = skriv_layout::input::Look::bounds(rot, w, h);
            for p in &mut props {
                if p.0 == "style:vertical-pos" {
                    p.1 = "from-top";
                }
            }
            f.attrs.set(
                "svg:y",
                format!("{:.3}cm", f64::from((bh - h) / 2.0) / 72.0 * 2.54),
            );
        }
        style = Some(if f.live_box().is_some() {
            // A text box keeps its outline, padding and fill: the placement's
            // properties and the box's own, in one style.
            let own = f
                .attrs
                .get("draw:style-name")
                .and_then(|n| cx.styles.find("graphic", n))
                .and_then(|(s, _)| {
                    s.children.iter().find_map(|c| match c {
                        StyleChild::Props(p) if p.name == "style:graphic-properties" => {
                            Some(p.attrs.clone())
                        }
                        _ => None,
                    })
                })
                .unwrap_or_default();
            let mut all: Vec<(String, String)> = props
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            let mut mine = Vec::new();
            for a in own.iter() {
                if !PLACEMENT_KEYS.contains(&a.name.as_str()) {
                    mine.push(format!("{}={}", a.name, a.value));
                    all.push((a.name.clone(), a.value.clone()));
                }
            }
            mine.sort();
            let composite = format!("{name}Box{:08x}", fnv(&mine.join(";")));
            let refs: Vec<(&str, &str)> =
                all.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            // LibreOffice reads a frame as a text frame (fields and pictures
            // inside it work) only when its style descends from "Frame";
            // without it the box becomes a drawing shape with plain text.
            let mut entry = graphic_style(&composite, &refs);
            if let StyleEntry::Style(s) = &mut entry {
                s.attrs.set("style:parent-style-name", "Frame");
            }
            (composite.clone(), entry)
        } else {
            (name.to_owned(), graphic_style(name, &props))
        });
    } else if let Some(n) = f.attrs.get("draw:style-name") {
        let base = without_clip(n);
        if let Some((s, _)) = cx.styles.find("graphic", base) {
            style = Some((base.to_owned(), StyleEntry::Style(s.clone())));
        }
    }
    // Crop.
    if let Some(c) = crop_of(f)
        && let Some(href) = frame_href(f).map(str::to_owned)
        && let Some((nw, nh)) = (cx.nat)(&href)
    {
        let has_clip = |e: &mut StyleEntry| {
            graphic_props_mut(e)
                .and_then(|a| a.get("fo:clip").map(str::to_owned))
                .is_some_and(|v| v.chars().any(|c| c.is_ascii_digit() && c != '0'))
        };
        let nonzero = c.iter().any(|v| *v > 1e-6);
        let (name, mut entry) = style
            .take()
            .unwrap_or_else(|| (String::new(), graphic_style("", &[])));
        if nonzero || has_clip(&mut entry) {
            let value = clip_value([c[0] * nh, c[1] * nw, c[2] * nh, c[3] * nw]);
            let base = if name.is_empty() {
                "skr".to_owned()
            } else {
                name
            };
            let name = format!("{base}Clip{:08x}", fnv(&value));
            if let StyleEntry::Style(s) = &mut entry {
                s.attrs.set("style:name", name.as_str());
                if graphic_props_mut(&mut StyleEntry::Style(s.clone())).is_none() {
                    s.children.push(StyleChild::Props(PropertySet {
                        meta: NodeMeta::new(),
                        name: "style:graphic-properties".into(),
                        attrs: skriv_model::Attrs::default(),
                        children: Vec::new(),
                    }));
                }
            }
            if let Some(a) = graphic_props_mut(&mut entry) {
                a.set("fo:clip", value);
            }
            style = Some((name, entry));
        } else {
            style = Some((name, entry)).filter(|(n, _)| !n.is_empty());
        }
    }
    if let Some((name, entry)) = style {
        f.attrs.set("draw:style-name", name.as_str());
        cx.wanted.push(entry);
    }
    // Rotation.
    if turned {
        if rot == 0.0 {
            f.attrs.remove("draw:transform");
        } else {
            let (x, y) = (len(f.attrs.get("svg:x")), len(f.attrs.get("svg:y")));
            f.attrs
                .set("draw:transform", transform_value(rot, x, y, w, h));
        }
    }
}

/// The graphic properties a placement sets itself (the rest of a text box's
/// style is its own: outline, padding, fill).
const PLACEMENT_KEYS: &[&str] = &[
    "style:wrap",
    "style:run-through",
    "style:vertical-pos",
    "style:vertical-rel",
    "style:horizontal-pos",
    "style:horizontal-rel",
    "fo:margin-top",
    "fo:margin-bottom",
    "fo:margin-left",
    "fo:margin-right",
];

/// The ODF form of a placement: style name, anchor type, anchor page number
/// (1-based; a frame fixed to a page) and graphic properties, given where
/// the layout put the picture (its page and, for a float, how it resolved).
fn standard_form(
    pl: Placement,
    at: Option<(usize, Option<FloatEdge>)>,
) -> (
    &'static str,
    &'static str,
    Option<usize>,
    Vec<(&'static str, &'static str)>,
) {
    let page_no = at.map(|(p, _)| p + 1);
    let centred = |vpos: &'static str, vrel: &'static str| {
        vec![
            ("style:wrap", "none"),
            ("style:vertical-pos", vpos),
            ("style:vertical-rel", vrel),
            ("style:horizontal-pos", "center"),
            ("style:horizontal-rel", "page-content"),
        ]
    };
    match pl {
        Placement::Inline => unreachable!("an inline picture has no graphic style"),
        Placement::Ht | Placement::Hb => match at.and_then(|a| a.1) {
            Some(FloatEdge::Top) => (
                "skrFloatTop",
                "page",
                page_no,
                centred("top", "page-content"),
            ),
            Some(FloatEdge::Bottom) => (
                "skrFloatBottom",
                "page",
                page_no,
                centred("bottom", "page-content"),
            ),
            _ => (
                "skrFloatHere",
                "paragraph",
                None,
                centred("top", "paragraph"),
            ),
        },
        Placement::Square(an)
        | Placement::TopBottom(an)
        | Placement::Behind(an)
        | Placement::Front(an) => {
            let (anchor, rel, page, tag) = match an {
                Anchor::Char => ("char", "paragraph", None, "Char"),
                Anchor::Para => ("paragraph", "paragraph", None, "Para"),
                Anchor::Page => ("page", "page", page_no, "Page"),
            };
            let (kind, wrap, run): (&str, &str, Option<&str>) = match pl {
                Placement::Square(_) => ("Square", "parallel", None),
                Placement::TopBottom(_) => ("TopBottom", "none", None),
                Placement::Behind(_) => ("Behind", "run-through", Some("background")),
                _ => ("Front", "run-through", Some("foreground")),
            };
            let name: &'static str = match (kind, tag) {
                ("Square", "Char") => "skrSquareChar",
                ("Square", "Para") => "skrSquarePara",
                ("Square", _) => "skrSquarePage",
                ("TopBottom", "Char") => "skrTopBottomChar",
                ("TopBottom", "Para") => "skrTopBottomPara",
                ("TopBottom", _) => "skrTopBottomPage",
                ("Behind", "Char") => "skrBehindChar",
                ("Behind", "Para") => "skrBehindPara",
                ("Behind", _) => "skrBehindPage",
                ("Front", "Char") => "skrFrontChar",
                ("Front", "Para") => "skrFrontPara",
                _ => "skrFrontPage",
            };
            let mut props = vec![
                ("style:wrap", wrap),
                ("style:horizontal-pos", "from-left"),
                ("style:horizontal-rel", rel),
                ("style:vertical-pos", "from-top"),
                ("style:vertical-rel", rel),
            ];
            if let Some(r) = run {
                props.push(("style:run-through", r));
            }
            if kind == "Square" {
                // Measured: LibreOffice puts a frame at its offset whatever its
                // top margin, so skriv's wrap frames keep none above and below.
                props.push(("fo:margin-top", "0cm"));
                props.push(("fo:margin-bottom", "0cm"));
                props.push(("fo:margin-left", "0.300cm"));
                props.push(("fo:margin-right", "0.300cm"));
            }
            (name, anchor, page, props)
        }
    }
}

/// The part a picture frame shows.
pub(crate) fn frame_href(f: &Frame) -> Option<&str> {
    f.children.iter().find_map(|c| match c {
        FrameChild::Image(i) => i.href(),
        _ => None,
    })
}

/// What a picture is called in the plain-text flavour of the clipboard
/// (`%fig{...}`): its alternative text, else the name of its frame, on one
/// line and without braces.
pub(crate) fn picture_label(f: &Frame) -> String {
    let raw = f
        .alt_text()
        .filter(|a| !a.trim().is_empty())
        .or_else(|| f.attrs.get("draw:name"))
        .unwrap_or("Billede");
    let clean: String = raw
        .chars()
        .map(|c| match c {
            '{' => '(',
            '}' => ')',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    clean.trim().to_owned()
}

/// What names a picture frame across the document: its `skriv:id`, or (a
/// picture of a file) its part and name. As `skriv_layout::input::Img::key`.
pub(crate) fn frame_key(f: &Frame) -> Option<String> {
    let href = f.children.iter().find_map(|c| match c {
        FrameChild::Image(i) => i.href(),
        _ => None,
    })?;
    Some(match f.attrs.get("skriv:id") {
        Some(id) => id.to_owned(),
        None => format!(
            "{}|{}",
            href.strip_prefix("./").unwrap_or(href),
            f.attrs.get("draw:name").unwrap_or("")
        ),
    })
}

fn drop_duplicate_frames(b: &mut MBlock, seen: &mut std::collections::HashSet<String>) {
    match b {
        MBlock::Paragraph(p) => p.content.retain(|i| match i {
            Inline::Frame(f) => frame_key(f).is_none_or(|k| seen.insert(k)),
            _ => true,
        }),
        MBlock::List(l) => {
            for c in &mut l.children {
                if let ListChild::Item(i) = c {
                    for b in &mut i.blocks {
                        drop_duplicate_frames(b, seen);
                    }
                }
            }
        }
        MBlock::Section(s) => {
            for b in &mut s.blocks {
                drop_duplicate_frames(b, seen);
            }
        }
        _ => {}
    }
}
