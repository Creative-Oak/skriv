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

use skriv_crdt::CrdtDoc;
use skriv_crdt::codec;
use skriv_crdt::logical::OBJ;
use skriv_layout::EditHint;
use skriv_layout::input::{Block, Snap};
use skriv_model::{Frame, FrameChild, Inline};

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

/// SVG: a document whose root element is `svg`, sized by its `width` and
/// `height` (or, lacking those, its `viewBox`). It is drawn by the browser
/// through an `<img>` (see `packages/app`), where a script never runs.
fn svg(b: &[u8]) -> Option<Sniffed> {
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
    fn picture_room(&self, flat: usize) -> (f32, f32) {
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
    fn add_picture(&mut self, bytes: Vec<u8>, s: &Sniffed) -> String {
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
    /// at `at`, anchored like a character, at its own size (its stored
    /// resolution, else 96 dpi) scaled down to fit the text width. One undo
    /// step; the caret goes after it. Refused with `UNSUPPORTED` for any
    /// other kind of file and `TOO_LARGE` over [`MAX_PICTURE_BYTES`].
    pub fn insert_picture(&mut self, at: Pos, bytes: Vec<u8>, now: f64) -> Outcome {
        if bytes.len() > MAX_PICTURE_BYTES {
            return self.refuse(TOO_LARGE);
        }
        let Some(s) = sniff(&bytes) else {
            return self.refuse(UNSUPPORTED);
        };
        let Some((pid, map)) = self.body_at(at.0) else {
            return self.refuse(super::LOCKED);
        };
        let (mut w, mut h) = s.points();
        let (mw, mh) = self.picture_room(at.0);
        let k = (mw / w).min(mh / h).min(1.0);
        (w, h) = (w * k, h * k);
        let count: usize = self.input.paras().iter().map(|p| p.images.len()).sum();
        let href = self.add_picture(bytes, &s);
        let frame = Frame::picture(&format!("Image{}", count + 1), &href, w, h);
        let json = codec::object_json(&Inline::Frame(frame));
        self.begin(Kind::Structure, at, now);
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        if !self.crdt.insert_text(&pid, pos, &OBJ.to_string()) {
            return self.refuse("the document refused the picture");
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
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos + 1));
        self.finish(EditHint::Para(at.0), false, caret)
    }

    /// Where the picture `ord` of paragraph `pid` sits among its CRDT
    /// positions, and its frame.
    fn picture_object(&self, pid: &str, ord: usize) -> Option<(usize, Frame)> {
        let lp = self.crdt.para(pid)?;
        let (mut pos, mut seen) = (0usize, 0usize);
        for r in &lp.runs {
            let n = r.text.chars().count();
            if r.text.starts_with(OBJ)
                && let Some(Inline::Frame(f)) =
                    r.marks.get("obj").and_then(|j| codec::parse_object(j))
                && f.children.iter().any(|c| matches!(c, FrameChild::Image(_)))
            {
                if seen == ord {
                    return Some((pos, f));
                }
                seen += 1;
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
        let Some((pid, _)) = self.body_at(flat) else {
            return self.refuse(super::LOCKED);
        };
        let Some((pos, mut frame)) = self.picture_object(&pid, ord) else {
            return self.refuse("no such picture");
        };
        if !change(&mut frame) {
            return self.refuse("nothing changed");
        }
        frame.meta.dirty = true;
        let json = codec::object_json(&Inline::Frame(frame));
        let at = self.caret;
        self.begin(Kind::Structure, at, now);
        self.crdt.mark(&pid, pos, pos + 1, "obj", Some(&json));
        self.crdt.commit();
        self.rederive(flat);
        self.finish(EditHint::Para(flat), false, at)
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
