// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Build layout input from a skriv model document: resolve paragraph and
//! character styles through ODF inheritance, flatten sections, number
//! lists, and size table columns.
//!
//! Spike scope: what the Danish municipal letter and the generated corpus
//! use. Not handled: text frames (skipped; pictures are placed, see
//! `Builder::image`), multi-column sections (tab leaders are drawn).
//! Footnote and endnote bodies are built as paragraphs (`input::Note`).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use skriv_model::*;

use crate::fonts::family_for;
use crate::input::{self, Align, LineHeight, PageSpec, ParaStyle, Script, TabKind, TabStop};

/// An ODF length in points. Percentages return None.
pub fn length(v: &str) -> Option<f32> {
    let v = v.trim();
    let (num, unit) = v.split_at(
        v.find(|c: char| c.is_ascii_alphabetic() || c == '%')
            .unwrap_or(v.len()),
    );
    let n: f32 = num.trim().parse().ok()?;
    Some(match unit {
        "pt" | "" => n,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        "in" | "inch" => n * 72.0,
        "pc" => n * 12.0,
        "px" => n * 0.75,
        _ => return None,
    })
}

/// `#rrggbb` from an ODF colour; none for `transparent` and the rest.
fn color(v: &str) -> Option<String> {
    let v = v.trim();
    (v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| v.to_ascii_lowercase())
}

/// An ODF border, "0.5pt solid #000000"; none for "none" and "hidden", and
/// for a width of nothing.
fn border(v: &str) -> Option<input::Border> {
    let mut width = None;
    let mut style = None;
    let mut col = None;
    for part in v.split_whitespace() {
        if let Some(c) = color(part) {
            col = Some(c);
        } else if let Some(w) = length(part) {
            width = Some(w);
        } else {
            style = Some(part);
        }
    }
    let style = style.unwrap_or("solid");
    if matches!(style, "none" | "hidden") {
        return None;
    }
    let width = width.unwrap_or(0.75);
    (width > 0.0).then(|| input::Border {
        width,
        color: col.unwrap_or_else(|| "#000000".into()),
        style: style.to_owned(),
    })
}

fn percent(v: &str) -> Option<f32> {
    v.trim()
        .strip_suffix('%')?
        .trim()
        .parse::<f32>()
        .ok()
        .map(|p| p / 100.0)
}

/// A style and its ancestors, nearest first, then the family default.
fn chain<'a>(styles: &'a Styles, family: &str, name: Option<&str>) -> Vec<&'a Style> {
    let mut out = Vec::new();
    let mut cur = name.map(str::to_owned);
    while let Some(n) = cur {
        if out.len() > 32 {
            break;
        }
        match styles.find(family, &n) {
            Some((s, _)) => {
                out.push(s);
                cur = s.parent().map(str::to_owned);
            }
            None => break,
        }
    }
    if let Some(d) = styles.default_style(family) {
        out.push(d);
    }
    out
}

fn get<'a>(chain: &[&'a Style], set: &str, attr: &str) -> Option<&'a str> {
    chain
        .iter()
        .find_map(|s| s.props(set).and_then(|p| p.attrs.get(attr)))
}

/// Font size, following percentages up the chain.
fn font_size(chain: &[&Style], base: f32) -> f32 {
    for (i, s) in chain.iter().enumerate() {
        if let Some(v) = s
            .props("style:text-properties")
            .and_then(|p| p.attrs.get("fo:font-size"))
        {
            if let Some(pt) = length(v) {
                return pt;
            }
            if let Some(p) = percent(v) {
                return p * font_size(&chain[i + 1..], base);
            }
        }
    }
    base
}

#[derive(Clone)]
struct CharStyle {
    font: String,
    size: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    color: Option<String>,
    strike: bool,
    background: Option<String>,
    script: Script,
}

/// `style:text-position` ("super 58%", "sub 58%", "33% 58%", "0% 100%"):
/// how far the baseline moves (a share of the font size) and the share of
/// the size the text is drawn at.
pub fn text_position(v: &str) -> Script {
    let mut it = v.split_whitespace();
    let pct = |t: &str| percent(t);
    let (raise, default_scale) = match it.next() {
        Some("super") => (0.33, 0.58),
        Some("sub") => (-0.33, 0.58),
        Some(t) => match pct(t) {
            Some(r) => (r, 1.0),
            None => return Script::Normal,
        },
        None => return Script::Normal,
    };
    let scale = it.next().and_then(pct).unwrap_or(default_scale);
    if raise == 0.0 && scale == 1.0 || scale <= 0.0 {
        Script::Normal
    } else {
        Script::Shift { raise, scale }
    }
}

/// The tab stops in the source of a `style:tab-stops` element, in the order
/// they stand (positions in points; stops with no position are dropped).
pub fn parse_tab_stops(raw: &str) -> Vec<TabStop> {
    fn attr(tag: &str, name: &str) -> Option<String> {
        let mut from = 0;
        while let Some(i) = tag[from..].find(name) {
            let at = from + i;
            let before = tag[..at].chars().next_back();
            let rest = &tag[at + name.len()..];
            from = at + name.len();
            if !before.is_some_and(char::is_whitespace) {
                continue;
            }
            let rest = rest.trim_start().strip_prefix('=')?.trim_start();
            let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let body = &rest[1..];
            let end = body.find(q)?;
            return Some(
                body[..end]
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&quot;", "\"")
                    .replace("&apos;", "'")
                    .replace("&amp;", "&"),
            );
        }
        None
    }
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some(i) = rest.find("<style:tab-stop") {
        rest = &rest[i + "<style:tab-stop".len()..];
        // `<style:tab-stops>` is the container, not a stop.
        if rest.starts_with('s') {
            continue;
        }
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        let Some(pos) = attr(tag, "style:position").and_then(|v| length(&v)) else {
            continue;
        };
        let kind = match attr(tag, "style:type").as_deref() {
            Some("center") => TabKind::Center,
            Some("right") => TabKind::Right,
            Some("char") => TabKind::Decimal,
            _ => TabKind::Left,
        };
        let decimal = attr(tag, "style:char")
            .and_then(|c| c.chars().next())
            .unwrap_or('.');
        // `style:leader-text` is the character; otherwise the style names a
        // line: dots, dashes or a solid rule.
        let leader = attr(tag, "style:leader-text")
            .and_then(|t| t.chars().next())
            .or_else(|| match attr(tag, "style:leader-style").as_deref() {
                Some("dotted") => Some('.'),
                Some("dash" | "long-dash" | "dot-dash" | "dot-dot-dash") => Some('-'),
                Some("solid") => Some('_'),
                _ => None,
            });
        out.push(TabStop {
            pos,
            kind,
            decimal,
            leader,
        });
    }
    out
}

/// The tab stops a paragraph's style chain gives: those of the nearest style
/// that has any.
fn chain_tab_stops(chain: &[&Style]) -> Vec<TabStop> {
    for s in chain {
        let Some(set) = s.props("style:paragraph-properties") else {
            continue;
        };
        if let Some(slot) = set
            .children
            .iter()
            .find(|c| c.name.as_deref() == Some("style:tab-stops"))
        {
            let mut v = parse_tab_stops(&slot.raw);
            v.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            return v;
        }
    }
    Vec::new()
}

/// `fo:color` as `#rrggbb` (lower case); "transparent" and anything
/// else is the automatic colour.
fn colour(v: &str) -> Option<String> {
    let h = v.strip_prefix('#')?;
    (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", h.to_ascii_lowercase()))
}

/// A link looks like one even where its character style says nothing
/// about it (a file without the "Internet link" style, a link made by
/// another program): the link colour and an underline, unless the style
/// sets its own.
fn link_look(ch: &[&Style], cs: &mut CharStyle) {
    let says = |attr| get(ch, "style:text-properties", attr).is_some();
    if !says("fo:color") {
        cs.color = Some(LINK_COLOR.to_owned());
    }
    if !says("style:text-underline-style") {
        cs.underline = true;
    }
}

/// LibreOffice's colour for "Internet link".
pub const LINK_COLOR: &str = "#000080";

fn char_style(chain: &[&Style], parent: &CharStyle) -> CharStyle {
    let font = get(chain, "style:text-properties", "style:font-name")
        .map(|f| family_for(f).to_owned())
        .unwrap_or_else(|| parent.font.clone());
    let size = font_size(chain, parent.size);
    let bold = get(chain, "style:text-properties", "fo:font-weight").map_or(parent.bold, |w| {
        w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600)
    });
    let italic = get(chain, "style:text-properties", "fo:font-style")
        .map_or(parent.italic, |s| s == "italic" || s == "oblique");
    let underline = get(chain, "style:text-properties", "style:text-underline-style")
        .map_or(parent.underline, |u| u != "none");
    let color = match get(chain, "style:text-properties", "fo:color") {
        Some(c) => colour(c),
        None => parent.color.clone(),
    };
    let strike = get(
        chain,
        "style:text-properties",
        "style:text-line-through-style",
    )
    .map_or(parent.strike, |s| s != "none");
    // "transparent" (or anything but a colour) is no background.
    let background = match get(chain, "style:text-properties", "fo:background-color") {
        Some(c) => colour(c),
        None => parent.background.clone(),
    };
    let script = get(chain, "style:text-properties", "style:text-position")
        .map_or(parent.script, text_position);
    CharStyle {
        font,
        size,
        bold,
        italic,
        underline,
        color,
        strike,
        background,
        script,
    }
}

/// Page size and margins from the first page layout in styles.xml (it is
/// carried in a slot; the model doesn't type page layouts yet).
fn page_spec(styles: &Styles) -> PageSpec {
    let mut spec = PageSpec::a4();
    for e in styles.styles_automatic.iter().chain(&styles.named) {
        let StyleEntry::Opaque(slot) = e else {
            continue;
        };
        let Some(i) = slot.raw.find("<style:page-layout-properties") else {
            continue;
        };
        let tag = &slot.raw[i..slot.raw[i..].find('>').map_or(slot.raw.len(), |e| i + e)];
        let attr = |name: &str| {
            let k = format!("{name}=\"");
            let s = tag.find(&k)? + k.len();
            let e = tag[s..].find('"')? + s;
            length(&tag[s..e])
        };
        if let Some(v) = attr("fo:page-width") {
            spec.width = v;
        }
        if let Some(v) = attr("fo:page-height") {
            spec.height = v;
        }
        if let Some(v) = attr("fo:margin-top") {
            spec.top = v;
        }
        if let Some(v) = attr("fo:margin-bottom") {
            spec.bottom = v;
        }
        if let Some(v) = attr("fo:margin-left") {
            spec.left = v;
        }
        if let Some(v) = attr("fo:margin-right") {
            spec.right = v;
        }
        // Header and footer: the area is its min-height (or one line of
        // 12 pt text, whichever is more) plus its spacing to the body.
        let area = |kind: &str| -> f32 {
            let open = format!("<style:{kind}-style>");
            let Some(i) = slot.raw.find(&open) else {
                return 0.0;
            };
            let rest = &slot.raw[i..];
            let Some(j) = rest.find("<style:header-footer-properties") else {
                return 0.0;
            };
            let tag = &rest[j..rest[j..].find('>').map_or(rest.len(), |e| j + e)];
            let get = |name: &str| {
                let k = format!("{name}=\"");
                let s = tag.find(&k)? + k.len();
                let e = tag[s..].find('"')? + s;
                length(&tag[s..e])
            };
            let min = get("fo:min-height").unwrap_or(0.0);
            let gap = get("fo:margin-bottom")
                .or_else(|| get("fo:margin-top"))
                .unwrap_or(0.0);
            min.max(13.8) + gap
        };
        spec.header = area("header");
        spec.footer = area("footer");
        break;
    }
    spec.sanitised()
}

/// What the layout input leaves out of a document. A view shows this, so
/// nobody mistakes a gap in our layout for a gap in their file.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Omissions {
    /// Frames holding an image we can't draw (linked, or no size).
    pub images: usize,
    /// Frames holding text, and other frames.
    pub frames: usize,
    pub comments: usize,
    /// The document records tracked changes (deleted text is not shown).
    pub tracked_changes: bool,
    /// Footnotes and endnotes the model could not read (kept verbatim): the
    /// text is shown as one plain paragraph.
    pub footnotes: usize,
    /// Sections or pages set in more than one column (laid out as one).
    pub columns: usize,
    /// Everything else not laid out, by ODF element name.
    pub other: BTreeMap<String, usize>,
}

impl Omissions {
    pub fn is_empty(&self) -> bool {
        *self == Omissions::default()
    }

    /// What `self` leaves out beyond `before` (an earlier state of the same
    /// count).
    pub fn minus(&self, before: &Omissions) -> Omissions {
        let mut other = BTreeMap::new();
        for (k, v) in &self.other {
            let n = v - before.other.get(k).copied().unwrap_or(0);
            if n > 0 {
                other.insert(k.clone(), n);
            }
        }
        Omissions {
            images: self.images - before.images,
            frames: self.frames - before.frames,
            comments: self.comments - before.comments,
            tracked_changes: self.tracked_changes && !before.tracked_changes,
            footnotes: self.footnotes - before.footnotes,
            columns: self.columns - before.columns,
            other,
        }
    }

    /// Stop counting `other`'s omissions (counted before with
    /// [`add`](Self::add)). `tracked_changes` is a flag, not a count, and
    /// stays.
    pub fn sub(&mut self, other: &Omissions) {
        self.images = self.images.saturating_sub(other.images);
        self.frames = self.frames.saturating_sub(other.frames);
        self.comments = self.comments.saturating_sub(other.comments);
        self.footnotes = self.footnotes.saturating_sub(other.footnotes);
        self.columns = self.columns.saturating_sub(other.columns);
        for (k, v) in &other.other {
            if let Some(n) = self.other.get_mut(k) {
                *n = n.saturating_sub(*v);
                if *n == 0 {
                    self.other.remove(k);
                }
            }
        }
    }

    /// Count `other`'s omissions too.
    pub fn add(&mut self, other: &Omissions) {
        self.images += other.images;
        self.frames += other.frames;
        self.comments += other.comments;
        self.tracked_changes |= other.tracked_changes;
        self.footnotes += other.footnotes;
        self.columns += other.columns;
        for (k, v) in &other.other {
            *self.other.entry(k.clone()).or_default() += v;
        }
    }

    fn other(&mut self, slot: &Slot) {
        // Declarations and settings that draw nothing.
        const INVISIBLE: &[&str] = &[
            "text:sequence-decls",
            "text:variable-decls",
            "text:user-field-decls",
            "text:dde-connection-decls",
            "text:alphabetical-index-auto-mark-file",
            "table:calculation-settings",
            "table:content-validations",
            "table:label-ranges",
            "office:forms",
        ];
        if let Some(n) = &slot.name
            && !INVISIBLE.contains(&n.as_str())
        {
            *self.other.entry(n.clone()).or_default() += 1;
        }
    }
}

/// `<style:columns fo:column-count="N">` with N > 1 somewhere in `raw`.
fn multi_column(raw: &str) -> bool {
    raw.match_indices("fo:column-count=\"").any(|(i, k)| {
        raw[i + k.len()..]
            .split('"')
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .is_some_and(|n| n > 1)
    })
}

/// The raw XML of the first page layout (the one [`page_spec`] reads).
fn first_page_layout(styles: &Styles) -> Option<&str> {
    styles
        .styles_automatic
        .iter()
        .chain(&styles.named)
        .find_map(|e| match e {
            StyleEntry::Opaque(slot) if slot.raw.contains("<style:page-layout-properties") => {
                Some(slot.raw.as_str())
            }
            _ => None,
        })
}

/// The citation each note shows, by `text:id`: its number in the
/// document's sequence ([`note_labels`]). A note not in it shows the
/// citation the file stored.
pub type NoteLabels = HashMap<String, String>;

/// How the document numbers its notes, from `text:notes-configuration`:
/// per class, `style:num-format` and the offset of the first number
/// (`text:start-value`; LibreOffice writes 0 for notes that start at 1).
/// `None` where numbering restarts on each page or chapter, which skriv
/// doesn't follow: those notes show their stored citations.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteNumbering {
    pub footnotes: Option<(String, usize)>,
    pub endnotes: Option<(String, usize)>,
}

impl NoteNumbering {
    /// The document's configuration, or LibreOffice's defaults ("1" for
    /// footnotes, "i" for endnotes, from the first) where it has none.
    pub fn of(styles: &Styles) -> NoteNumbering {
        let mut n = NoteNumbering {
            footnotes: Some(("1".into(), 0)),
            endnotes: Some(("i".into(), 0)),
        };
        for e in &styles.named {
            let StyleEntry::Opaque(slot) = e else {
                continue;
            };
            if slot.name.as_deref() != Some("text:notes-configuration") {
                continue;
            }
            let tag = slot.raw.split('>').next().unwrap_or("");
            let attr = |name: &str| {
                let key = format!("{name}=\"");
                tag.find(&key).and_then(|at| {
                    let v = &tag[at + key.len()..];
                    v.find('"').map(|end| v[..end].to_owned())
                })
            };
            let rule = match attr("text:start-numbering-at").as_deref() {
                None | Some("document") => Some((
                    attr("style:num-format").unwrap_or_else(|| "1".into()),
                    attr("text:start-value")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0),
                )),
                Some(_) => None,
            };
            match attr("text:note-class").as_deref() {
                Some("endnote") => n.endnotes = rule,
                _ => n.footnotes = rule,
            }
        }
        n
    }
}

/// What every automatically numbered note in `blocks` should show: its
/// place in the document's sequence of notes of its class (notes with a
/// citation of their own are not counted, as in LibreOffice), in the
/// document's number format. Notes that have no `text:id` count but get no
/// entry.
pub fn note_labels(blocks: &[input::Block], numbering: &NoteNumbering) -> NoteLabels {
    let mut out = NoteLabels::new();
    let (mut feet, mut ends) = (0usize, 0usize);
    for p in blocks.iter().flat_map(input::Block::paras) {
        for n in p.notes.iter().filter(|n| !n.custom) {
            let (count, rule) = if n.endnote {
                (&mut ends, &numbering.endnotes)
            } else {
                (&mut feet, &numbering.footnotes)
            };
            *count += 1;
            if let Some((format, start)) = rule
                && !n.id.is_empty()
            {
                out.insert(n.id.clone(), input::number_text(start + *count, format));
            }
        }
    }
    out
}

/// Whether some note in `blocks` shows another label than `labels` gives it.
fn labels_differ(blocks: &[input::Block], labels: &NoteLabels) -> bool {
    blocks
        .iter()
        .flat_map(input::Block::paras)
        .flat_map(|p| &p.notes)
        .any(|n| labels.get(&n.id).is_some_and(|l| *l != n.label))
}

struct Builder<'a> {
    styles: &'a Styles,
    /// The citations notes show, by ID; none: the stored ones.
    labels: Option<&'a NoteLabels>,
    body_width: f32,
    omitted: RefCell<Omissions>,
    /// Building a header or footer: page number and count fields are
    /// recorded ([`input::Para::fields`]).
    furniture: bool,
    /// Inside a section that sets up its own endnotes (a notes
    /// configuration in its style): LibreOffice collects those at the end
    /// of the section, which we don't place, so they are left out.
    end_section: std::cell::Cell<usize>,
    /// Inside a section with `text:display="none"`: nothing in it is shown.
    hidden_section: std::cell::Cell<usize>,
}

thread_local! {
    static REFS: RefCell<std::rc::Rc<crate::xref::Refs>> = RefCell::default();
}

/// The text caption numbers and cross-references show (see [`crate::xref`]),
/// for the paragraphs built from now on in this thread. Without any, a field
/// shows what its file cached.
pub fn set_refs(r: std::rc::Rc<crate::xref::Refs>) {
    REFS.with(|x| *x.borrow_mut() = r);
}

pub fn refs() -> std::rc::Rc<crate::xref::Refs> {
    REFS.with(|x| x.borrow().clone())
}

/// The muted colour of a reference whose target is gone.
pub const BROKEN_COLOR: &str = "#9a4a4a";

/// How a field of the model is derived, if it is.
fn xkind(f: &Field) -> Option<input::XKind> {
    use input::{XKind, XWhat};
    let at = |n: &str| f.attrs.get(n).map(str::to_owned);
    match f.name.as_str() {
        "text:sequence" => {
            let name = at("text:name")?;
            // `ooow:Figure+1` counts on; `ooow:Figure=5` sets the value.
            let set = at("text:formula").and_then(|fm| {
                let rest = fm.strip_prefix("ooow:")?;
                let v = rest.rsplit_once('=')?.1;
                v.trim().parse::<i64>().ok()
            });
            Some(XKind::Seq {
                name,
                ref_name: at("text:ref-name").unwrap_or_default(),
                num_format: at("style:num-format").unwrap_or_else(|| "1".into()),
                set,
            })
        }
        "text:sequence-ref" | "text:bookmark-ref" | "text:reference-ref" | "text:note-ref" => {
            let what = match f.name.as_str() {
                "text:sequence-ref" => XWhat::Seq,
                "text:note-ref" => XWhat::Note,
                _ => XWhat::Bookmark,
            };
            let default = if what == XWhat::Seq {
                "category-and-value"
            } else {
                "text"
            };
            Some(XKind::Ref {
                what,
                target: at("text:ref-name")?,
                format: at("text:reference-format").unwrap_or_else(|| default.into()),
            })
        }
        _ => None,
    }
}

thread_local! {
    static CLOCK: std::cell::Cell<Option<skriv_model::datefmt::Clock>> = const { std::cell::Cell::new(None) };
}

/// The date and time automatic date and time fields show (the host's local
/// time). Without one they show what the file stored, which is what the
/// fidelity harness and the tests that don't care about the clock see.
pub fn set_clock(c: Option<skriv_model::datefmt::Clock>) {
    CLOCK.with(|x| x.set(c));
}

pub fn clock() -> Option<skriv_model::datefmt::Clock> {
    CLOCK.with(std::cell::Cell::get)
}

/// What an automatic date or time field shows now: its format applied to
/// the clock. None for a fixed field, a field without a known format, or
/// no clock.
fn live_text(styles: &Styles, f: &Field) -> Option<String> {
    if f.attrs.get("text:fixed") == Some("true") {
        return None;
    }
    let c = clock()?;
    let name = f.attrs.get("style:data-style-name")?;
    let ds = skriv_model::datefmt::find(styles, name)?;
    Some(ds.format(&c))
}

/// One paragraph's layout input (with its [`input::ParaMap`]), resolved
/// against `styles`, as it would be built in place: `label` and
/// `list_indent` are what its list gave it (see [`input::ParaMap`]). For
/// re-deriving a paragraph after an edit, without rebuilding the document.
/// Its notes show the citations `labels` gives them.
pub fn para(
    styles: &Styles,
    p: &Paragraph,
    label: Option<String>,
    list_indent: f32,
    labels: &NoteLabels,
) -> input::Para {
    let b = Builder {
        styles,
        labels: Some(labels),
        body_width: 0.0,
        omitted: RefCell::default(),
        furniture: false,
        end_section: Default::default(),
        hidden_section: Default::default(),
    };
    b.para(p, label, list_indent)
}

pub fn build(doc: &Document) -> input::Doc {
    build_reporting(doc).0
}

/// The layout input, and what it leaves out.
pub fn build_reporting(doc: &Document) -> (input::Doc, Omissions) {
    build_with(doc, &[])
}

/// The layout input with the page styles of `masters` (see
/// `skriv_odf::Odt::masters`): pages get their own size, margins, header
/// and footer. Without master pages every page is the first page layout
/// in the styles, without header or footer.
///
/// Notes are numbered in document order ([`note_labels`]), as LibreOffice
/// does on opening, whatever citations the file stored.
pub fn build_with(doc: &Document, masters: &[MasterPage]) -> (input::Doc, Omissions) {
    build_with_pages(doc, masters, &HashMap::new())
}

/// [`build_with`], where the references to a page show `pages` (the page,
/// from 0, of each target key: see [`crate::xref::Refs::pages`]).
pub fn build_with_pages(
    doc: &Document,
    masters: &[MasterPage],
    pages: &HashMap<String, usize>,
) -> (input::Doc, Omissions) {
    let (mut out, mut omitted) = shell(&doc.styles, masters);
    let width = out.page.body_width();
    let (mut body, mut more) = blocks(&doc.styles, width, &doc.body, &NoteLabels::new());
    // Stored citations that are out of date (a note inserted before them):
    // built again with the numbers they have now.
    let labels = note_labels(&body, &NoteNumbering::of(&doc.styles));
    if labels_differ(&body, &labels) {
        (body, more) = blocks(&doc.styles, width, &doc.body, &labels);
    }
    // Caption numbers and cross-references show what the document works
    // out, not what the file cached.
    let any = body.iter().flat_map(input::Block::paras).any(|p| {
        !p.xf.is_empty()
            || p.images.iter().any(|i| {
                i.look
                    .boxed
                    .as_ref()
                    .is_some_and(|b| b.paras.iter().any(|q| !q.xf.is_empty()))
            })
    });
    if any {
        let r = crate::xref::analyse(&body).refs(pages);
        set_refs(std::rc::Rc::new(r));
        let labels = note_labels(&body, &NoteNumbering::of(&doc.styles));
        (body, more) = blocks(&doc.styles, width, &doc.body, &labels);
        set_refs(Default::default());
    }
    out.blocks = body;
    omitted.add(&more);
    (out, omitted)
}

/// A layout input with no blocks: the page styles of `masters` and the
/// page size, which don't depend on the body, and what they leave out. The
/// body goes in with [`blocks`], which can be called for the whole body or
/// for a few top-level blocks of it (an editor re-deriving only what an edit
/// changed).
pub fn shell(styles: &Styles, masters: &[MasterPage]) -> (input::Doc, Omissions) {
    let omitted = RefCell::new(Omissions::default());
    let mut formats = Vec::new();
    for m in masters {
        formats.push(page_format(styles, m, &omitted));
    }
    let first_format = masters
        .iter()
        .position(|m| m.name == "Standard")
        .unwrap_or(0);
    let page = formats
        .get(first_format)
        .map_or_else(|| page_spec(styles), |f: &input::PageFormat| f.spec);
    let mut omitted = omitted.into_inner();
    if first_page_layout(styles).is_some_and(multi_column) {
        omitted.columns += 1;
    }
    (
        input::Doc {
            page,
            blocks: Vec::new(),
            formats,
            first_format,
        },
        omitted,
    )
}

/// The layout input for top-level model blocks, and what it leaves out.
/// Each top-level block is converted on its own (a list's numbering starts
/// again in the next one), so the result for a few blocks is what the same
/// blocks give inside the whole body. `body_width` is the first page's
/// ([`shell`]'s `page.body_width()`). Notes show the citations `labels`
/// gives them (where it has none, the stored ones).
pub fn blocks(
    styles: &Styles,
    body_width: f32,
    body: &[Block],
    labels: &NoteLabels,
) -> (Vec<input::Block>, Omissions) {
    let b = Builder {
        styles,
        labels: Some(labels),
        body_width,
        omitted: RefCell::default(),
        furniture: false,
        end_section: Default::default(),
        hidden_section: Default::default(),
    };
    let mut out = Vec::new();
    b.blocks(body, &mut out, &mut ListCtx::default());
    (out, b.omitted.into_inner())
}

/// One master page as a layout page format.
fn page_format(styles: &Styles, m: &MasterPage, omitted: &RefCell<Omissions>) -> input::PageFormat {
    let mut spec = PageSpec::a4();
    let mut mirrored = false;
    let mut header = input::Area::default();
    let mut footer = input::Area::default();
    if let Some(l) = &m.layout {
        let at = |n: &str| l.attrs.get(n).and_then(length);
        let (w, h) = (at("fo:page-width"), at("fo:page-height"));
        if let (Some(w), Some(h)) = (w, h) {
            spec.width = w;
            spec.height = h;
        } else if l.attrs.get("style:print-orientation") == Some("landscape") {
            std::mem::swap(&mut spec.width, &mut spec.height);
        }
        let all = at("fo:margin");
        let side = |n: &str, d: f32| at(&format!("fo:margin-{n}")).or(all).unwrap_or(d);
        spec.top = side("top", spec.top);
        spec.bottom = side("bottom", spec.bottom);
        spec.left = side("left", spec.left);
        spec.right = side("right", spec.right);
        spec = spec.sanitised();
        mirrored = l.usage.as_deref() == Some("mirrored");
        let area = |a: &Attrs, gap: &str| {
            (
                a.get("fo:min-height")
                    .or_else(|| a.get("svg:height"))
                    .and_then(length)
                    .unwrap_or(0.0),
                a.get(gap).and_then(length).unwrap_or(0.0),
            )
        };
        if let Some(a) = &l.header {
            (header.min, header.gap) = area(a, "fo:margin-bottom");
        }
        if let Some(a) = &l.footer {
            (footer.min, footer.gap) = area(a, "fo:margin-top");
        }
    }
    let b = Builder {
        styles,
        labels: None,
        body_width: spec.body_width(),
        omitted: RefCell::new(Omissions::default()),
        furniture: true,
        end_section: Default::default(),
        hidden_section: Default::default(),
    };
    let content = |hf: &Option<HeaderFooter>| match hf {
        None => input::Content::Absent,
        Some(h) if !h.display => input::Content::Hidden,
        Some(h) => {
            let mut out = Vec::new();
            b.blocks(&h.blocks, &mut out, &mut ListCtx::default());
            input::Content::Blocks(out)
        }
    };
    header.normal = content(&m.header);
    header.left = content(&m.header_left);
    header.first = content(&m.header_first);
    footer.normal = content(&m.footer);
    footer.left = content(&m.footer_left);
    footer.first = content(&m.footer_first);
    // What the furniture leaves out is left out of the document too.
    let o = b.omitted.into_inner();
    let mut all = omitted.borrow_mut();
    all.images += o.images;
    all.frames += o.frames;
    all.comments += o.comments;
    all.footnotes += o.footnotes;
    for (k, v) in o.other {
        *all.other.entry(k).or_default() += v;
    }
    input::PageFormat {
        name: m.name.clone(),
        spec,
        mirrored,
        next: m.next.clone().filter(|n| !n.is_empty()),
        header,
        footer,
    }
}

#[derive(Default)]
struct ListCtx {
    /// (level, counter, bullet?) for the lists we are inside.
    stack: Vec<(u8, usize, bool)>,
    /// The list style in force at each level: a nested list without a
    /// style of its own uses the enclosing list's (ODF 1.3, 5.3.1).
    styles: Vec<Option<String>>,
}

impl Builder<'_> {
    /// The citation note `n` shows: its number in the sequence, or what the
    /// file stored.
    fn citation(&self, n: &Note) -> String {
        n.id()
            .and_then(|id| self.labels?.get(id))
            .cloned()
            .unwrap_or_else(|| n.citation.text.clone())
    }

    fn blocks(&self, v: &[Block], out: &mut Vec<input::Block>, lists: &mut ListCtx) {
        for b in v {
            match b {
                Block::Paragraph(p) => out.push(input::Block::Para(self.para(p, None, 0.0))),
                Block::Section(s) => {
                    let ch = chain(self.styles, "section", s.style_name());
                    if ch.iter().any(|st| {
                        st.props("style:section-properties")
                            .is_some_and(|p| p.children.iter().any(|c| multi_column(&c.raw)))
                    }) {
                        self.omitted.borrow_mut().columns += 1;
                    }
                    let own_endnotes = ch.iter().any(|st| {
                        st.props("style:section-properties").is_some_and(|p| {
                            p.children
                                .iter()
                                .any(|c| c.raw.contains("text:note-class=\"endnote\""))
                        })
                    });
                    self.end_section
                        .set(self.end_section.get() + usize::from(own_endnotes));
                    let hidden = s.attrs.get("text:display") == Some("none");
                    self.hidden_section
                        .set(self.hidden_section.get() + usize::from(hidden));
                    self.blocks(&s.blocks, out, lists);
                    self.hidden_section
                        .set(self.hidden_section.get() - usize::from(hidden));
                    self.end_section
                        .set(self.end_section.get() - usize::from(own_endnotes));
                }
                Block::List(l) => {
                    let level = lists.stack.len() as u8 + 1;
                    let style = l
                        .style_name()
                        .map(str::to_owned)
                        .or_else(|| lists.styles.last().cloned().flatten());
                    let bullet = style
                        .as_deref()
                        .and_then(|n| self.styles.list_style(n))
                        .and_then(|ls| ls.level(level))
                        .is_some_and(|lv| lv.kind == ListLevelKind::Bullet);
                    lists.stack.push((level, 0, bullet));
                    lists.styles.push(style);
                    for c in &l.children {
                        if let ListChild::Item(item) = c {
                            // A list header (`text:list-header`) is indented
                            // like an item but has no label and isn't counted.
                            if !item.header
                                && let Some(top) = lists.stack.last_mut()
                            {
                                top.1 += 1;
                            }
                            let (lvl, n, bullet) = *lists.stack.last().unwrap();
                            let label = if bullet {
                                "•".to_owned()
                            } else {
                                format!("{n}.")
                            };
                            let indent = lists
                                .styles
                                .last()
                                .cloned()
                                .flatten()
                                .and_then(|n| self.list_indent(&n, lvl))
                                .unwrap_or(f32::from(lvl) * 0.635 * 72.0 / 2.54);
                            let mut first = true;
                            for b in &item.blocks {
                                match b {
                                    Block::Paragraph(p) => {
                                        let lab = (first && !item.header).then(|| label.clone());
                                        first = false;
                                        out.push(input::Block::Para(self.para(p, lab, indent)));
                                    }
                                    other => self.blocks(std::slice::from_ref(other), out, lists),
                                }
                            }
                        }
                    }
                    lists.stack.pop();
                    lists.styles.pop();
                }
                Block::Table(t) => out.push(input::Block::Table(self.table(t))),
                Block::TrackedChanges(_) => self.omitted.borrow_mut().tracked_changes = true,
                Block::Opaque(slot) => self.omitted.borrow_mut().other(slot),
            }
        }
    }

    /// Where list level `level`'s text starts, from list style `name`: the
    /// label alignment's `fo:margin-left` (LibreOffice's mode since 3.x),
    /// or the older `text:space-before` + `text:min-label-width`.
    fn list_indent(&self, name: &str, level: u8) -> Option<f32> {
        let lv = self.styles.list_style(name)?.level(level)?;
        lv.children.iter().find_map(|c| {
            let StyleChild::Props(p) = c else {
                return None;
            };
            if p.name != "style:list-level-properties" {
                return None;
            }
            let margin = p.children.iter().find_map(|slot| {
                let raw = &slot.raw;
                let k = "fo:margin-left=\"";
                let i = raw.find(k)? + k.len();
                length(&raw[i..i + raw[i..].find('"')?])
            });
            margin.or_else(|| {
                let before = p.attrs.get("text:space-before").and_then(length);
                let width = p.attrs.get("text:min-label-width").and_then(length);
                (before.is_some() || width.is_some())
                    .then(|| before.unwrap_or(0.0) + width.unwrap_or(0.0))
            })
        })
    }

    fn table(&self, t: &Table) -> input::Table {
        let mut cols: Vec<f32> = t
            .columns()
            .iter()
            .map(|c| {
                c.style_name()
                    .and_then(|n| {
                        self.styles.resolve(
                            "table-column",
                            n,
                            "style:table-column-properties",
                            "style:column-width",
                        )
                    })
                    .and_then(|r| length(r.value))
                    .unwrap_or(0.0)
            })
            .collect();
        let known: f32 = cols.iter().sum();
        if known <= 0.0 || cols.contains(&0.0) {
            let n = cols.len().max(1) as f32;
            cols.iter_mut().for_each(|c| *c = self.body_width / n);
        }
        let rows: Vec<Vec<input::Cell>> = t
            .rows()
            .iter()
            .map(|r| {
                // The grid column each entry starts in: every cell takes a
                // column (a spanning cell is followed by covered ones).
                let mut grid = 0usize;
                r.cells
                    .iter()
                    .filter_map(|c| {
                        let col = grid;
                        grid += match c {
                            CellChild::Cell(c) => c
                                .attrs
                                .get("table:number-columns-repeated")
                                .and_then(|v| v.parse::<usize>().ok())
                                .unwrap_or(1)
                                .clamp(1, 1024),
                            // Whitespace between cells, annotations: no column.
                            CellChild::Opaque(_) => 0,
                        };
                        match c {
                            CellChild::Cell(c) if !c.covered => Some((col, c)),
                            _ => None,
                        }
                    })
                    .map(|(col, c)| input::Cell {
                        colspan: c.column_span(),
                        rowspan: c.row_span(),
                        col: Some(col),
                        padding: self.cell_padding(c),
                        borders: self.cell_borders(c),
                        background: self.cell_attr(c, "fo:background-color").and_then(color),
                        paras: {
                            let mut v = Vec::new();
                            self.blocks(&c.blocks, &mut v, &mut ListCtx::default());
                            v.into_iter()
                                .filter_map(|b| match b {
                                    input::Block::Para(p) => Some(p),
                                    input::Block::Table(_) => None,
                                })
                                .collect()
                        },
                    })
                    .collect()
            })
            .collect();
        let master = t
            .attrs
            .get("table:style-name")
            .and_then(|n| {
                chain(self.styles, "table", Some(n))
                    .iter()
                    .find_map(|st| st.attrs.get("style:master-page-name"))
            })
            .filter(|m| !m.is_empty())
            .map(str::to_owned);
        // Header rows: the leading rows in `table:table-header-rows`.
        fn header(children: &[TableChild]) -> usize {
            let mut n = 0;
            for c in children {
                match c {
                    TableChild::Group(g) if g.name == "table:table-header-rows" => {
                        n += g
                            .children
                            .iter()
                            .filter(|c| matches!(c, TableChild::Row(_)))
                            .count();
                    }
                    TableChild::Group(g) => n += header(&g.children),
                    _ => {}
                }
            }
            n
        }
        let no_split = t
            .attrs
            .get("table:style-name")
            .and_then(|n| {
                self.styles.resolve(
                    "table",
                    n,
                    "style:table-properties",
                    "style:may-break-between-rows",
                )
            })
            .is_some_and(|r| r.value == "false");
        let keep_rows: Vec<bool> = t
            .rows()
            .iter()
            .map(|r| {
                r.attrs
                    .get("table:style-name")
                    .and_then(|n| {
                        self.styles.resolve(
                            "table-row",
                            n,
                            "style:table-row-properties",
                            "fo:keep-together",
                        )
                    })
                    .is_some_and(|r| r.value == "always")
            })
            .collect();
        input::Table {
            id: t.meta.id.0.clone(),
            master,
            cols,
            header_rows: header(&t.children).min(rows.len()),
            rows,
            no_split,
            keep_rows: if keep_rows.contains(&true) {
                keep_rows
            } else {
                Vec::new()
            },
        }
    }

    /// A cell's own or inherited `style:table-cell-properties` attribute.
    fn cell_attr<'a>(&'a self, c: &'a TableCell, attr: &str) -> Option<&'a str> {
        let name = c.attrs.get("table:style-name")?;
        self.styles
            .resolve("table-cell", name, "style:table-cell-properties", attr)
            .map(|r| r.value)
    }

    /// Padding: top, right, bottom, left, in points.
    fn cell_padding(&self, c: &TableCell) -> [f32; 4] {
        let all = self.cell_attr(c, "fo:padding").and_then(length);
        let side = |n: &str| {
            self.cell_attr(c, &format!("fo:padding-{n}"))
                .and_then(length)
                .or(all)
                .unwrap_or(0.0)
                .max(0.0)
        };
        [side("top"), side("right"), side("bottom"), side("left")]
    }

    /// Borders: top, right, bottom, left. `fo:border-*` wins over `fo:border`.
    fn cell_borders(&self, c: &TableCell) -> [Option<input::Border>; 4] {
        let all = self.cell_attr(c, "fo:border");
        let side = |n: &str| {
            self.cell_attr(c, &format!("fo:border-{n}"))
                .or(all)
                .and_then(border)
        };
        [side("top"), side("right"), side("bottom"), side("left")]
    }

    /// The paragraph's layout input, with what its content leaves out in its
    /// map ([`input::ParaMap::omitted`]).
    fn para(&self, p: &Paragraph, label: Option<String>, list_indent: f32) -> input::Para {
        let before = self.omitted.borrow().clone();
        let mut out = self.para_content(p, label, list_indent);
        out.map.omitted = self.omitted.borrow().minus(&before);
        out
    }

    fn para_content(&self, p: &Paragraph, label: Option<String>, list_indent: f32) -> input::Para {
        let label_for_map = label.clone();
        let ch = chain(self.styles, "paragraph", p.style_name());
        // A page style named on a paragraph starts a new page with it (the
        // layout engine decides: on the first paragraph it only names the
        // first page's style).
        let master = ch
            .iter()
            .find_map(|st| st.attrs.get("style:master-page-name"))
            .filter(|m| !m.is_empty())
            .map(str::to_owned);
        let pp = |attr| get(&ch, "style:paragraph-properties", attr);
        let len = |attr| pp(attr).and_then(length).unwrap_or(0.0);
        let base = char_style(
            &ch,
            &CharStyle {
                font: "Liberation Serif".into(),
                size: 12.0,
                bold: false,
                italic: false,
                underline: false,
                color: None,
                strike: false,
                background: None,
                script: Script::Normal,
            },
        );
        let align = match pp("fo:text-align") {
            Some("justify") => Align::Justify,
            Some("center") => Align::Center,
            Some("end") | Some("right") => Align::End,
            _ => Align::Start,
        };
        // The nearest style that says anything about line height decides.
        let line_height = ch
            .iter()
            .find_map(|st| {
                let set = st.props("style:paragraph-properties")?;
                let exact = set.attrs.get("fo:line-height").and_then(|v| {
                    percent(v)
                        .map(LineHeight::Proportional)
                        .or_else(|| length(v).map(LineHeight::Exact))
                });
                exact.or_else(|| {
                    set.attrs
                        .get("style:line-height-at-least")
                        .and_then(length)
                        .map(LineHeight::AtLeast)
                })
            })
            .unwrap_or(LineHeight::Proportional(1.0));
        let style = ParaStyle {
            align,
            space_before: len("fo:margin-top"),
            space_after: len("fo:margin-bottom"),
            indent_left: len("fo:margin-left") + list_indent,
            indent_right: len("fo:margin-right"),
            first_line: len("fo:text-indent"),
            line_height,
            keep_with_next: match pp("fo:keep-with-next") {
                Some(v) => v == "always",
                None => p.heading,
            },
            page_break_before: pp("fo:break-before") == Some("page"),
            tab_stops: chain_tab_stops(&ch),
            tab_interval: pp("style:tab-stop-distance")
                .and_then(length)
                .filter(|d| *d > 0.5)
                .unwrap_or(input::DEFAULT_TAB),
            widows: pp("fo:widows").and_then(|v| v.parse().ok()).unwrap_or(2),
            // "Keep lines together": a paragraph that doesn't fit moves whole.
            orphans: if pp("fo:keep-together") == Some("always") {
                255
            } else {
                pp("fo:orphans").and_then(|v| v.parse().ok()).unwrap_or(2)
            },
            hyphenate: get(&ch, "style:text-properties", "fo:hyphenate") == Some("true")
                || align == Align::Justify,
            heading: p.outline_level(),
            label,
            font: base.font.clone(),
            size: base.size,
            lang: input::HyphLang::from_code(get(&ch, "style:text-properties", "fo:language")),
        };
        let mut acc = Acc {
            pid: p.meta.id.0.clone(),
            ..Acc::default()
        };
        acc.map.label = label_for_map;
        acc.map.list_indent = list_indent;
        self.inlines(&p.content, &base, &mut acc);
        // Hidden text (ODF 1.3, 20.376 `text:display`) in the paragraph's
        // own text properties hides the whole paragraph, as does text that
        // is all in hidden spans; LibreOffice lays out neither (an empty one
        // included). A paragraph style's `text:display="true"` undoes it.
        // LibreOffice still honours a page break and a page style named on a
        // hidden paragraph, but not those inside a hidden section.
        let in_hidden_section = self.hidden_section.get() > 0;
        let (mut style, master) = (style, master.filter(|_| !in_hidden_section));
        if in_hidden_section {
            style.page_break_before = false;
        }
        let hidden = in_hidden_section
            || get(&ch, "style:text-properties", "text:display") == Some("none")
            || self.all_hidden(&p.content, false) == Some(true);
        input::Para {
            hidden,
            tabs: acc.tabs,
            id: p.meta.id.0.clone(),
            text: acc.text,
            spans: acc.spans,
            style,
            notes: acc.notes,
            images: acc.images,
            master,
            fields: acc.fields,
            xf: acc.xf,
            xm: acc.xm,
            map: acc.map,
        }
    }

    /// Whether the inlines have text and all of it is hidden: `Some(true)`
    /// if all are, `Some(false)` if something shows, `None` if nothing
    /// carries text. `inherited` is the hiding of the enclosing span.
    fn all_hidden(&self, v: &[Inline], inherited: bool) -> Option<bool> {
        let mut seen = None;
        for i in v {
            let r = match i {
                Inline::Text(t) if t.text.is_empty() => None,
                Inline::Span(s) | Inline::Link(s) => {
                    let ch = chain(self.styles, "text", s.style_name());
                    let hid = match get(&ch, "style:text-properties", "text:display") {
                        Some("none") => true,
                        Some(_) => false,
                        None => inherited,
                    };
                    self.all_hidden(&s.content, hid)
                }
                Inline::Bookmark(_)
                | Inline::ChangeMark(_)
                | Inline::AnnotationEnd(_)
                | Inline::Annotation(_) => None,
                _ => Some(inherited),
            };
            match (seen, r) {
                (_, Some(false)) => return Some(false),
                (_, Some(true)) => seen = Some(true),
                _ => {}
            }
        }
        seen
    }

    fn push(acc: &mut Acc, s: &str, cs: &CharStyle) {
        if s.is_empty() {
            return;
        }
        let n = s.chars().count();
        let start = acc.len;
        acc.text.push_str(s);
        acc.len += n;
        let end = start + n;
        let spans = &mut acc.spans;
        if let Some(last) = spans.last_mut()
            && last.font == cs.font
            && last.size == cs.size
            && last.bold == cs.bold
            && last.italic == cs.italic
            && last.underline == cs.underline
            && last.color == cs.color
            && last.strike == cs.strike
            && last.background == cs.background
            && last.script == cs.script
            && last.range.end == start
        {
            last.range.end = end;
            return;
        }
        spans.push(input::Span {
            range: start..end,
            font: cs.font.clone(),
            size: cs.size,
            bold: cs.bold,
            italic: cs.italic,
            underline: cs.underline,
            color: cs.color.clone(),
            strike: cs.strike,
            background: cs.background.clone(),
            script: cs.script,
        });
    }

    /// Convert inlines, recording for each how it counts in the CRDT
    /// (`skriv-crdt`'s codec): plain text character for character; a span
    /// or link with content through its content; anything else (and text
    /// holding a newline or U+FFFC) as one inline object.
    fn inlines(&self, v: &[Inline], cs: &CharStyle, acc: &mut Acc) {
        for i in v {
            // Nested content may merge into the last segment: keep it as it was.
            let (len0, segs0) = (acc.len, acc.map.segs.len());
            let last0 = acc.map.segs.last().copied();
            let mut plain = false;
            match i {
                Inline::Text(t) if !t.text.contains(['\n', '\u{FFFC}']) => {
                    plain = true;
                    Self::push(acc, &t.text, cs);
                }
                // Pieces as the CRDT stores them (`text_pieces`): white space
                // with a line break shows as ODF collapses it, one space, or
                // none at the start of a paragraph or after a space.
                Inline::Text(t) => {
                    for (piece, object) in text_pieces(&t.text) {
                        let before = acc.len;
                        if !object {
                            Self::push(acc, piece, cs);
                            acc.map.text(acc.len - before);
                        } else {
                            if piece != "\u{FFFC}"
                                && acc.len > 0
                                && !acc.text.ends_with([' ', '\n'])
                            {
                                Self::push(acc, " ", cs);
                            }
                            acc.map.atom(acc.len - before);
                        }
                    }
                    continue;
                }
                Inline::Control(c) => match c.kind {
                    ControlKind::Space => Self::push(acc, &" ".repeat(c.count()), cs),
                    ControlKind::Tab => {
                        acc.tabs.push(acc.len);
                        Self::push(acc, " ", cs)
                    }
                    ControlKind::LineBreak => Self::push(acc, "\n", cs),
                    ControlKind::SoftPageBreak => {}
                },
                Inline::Span(s) | Inline::Link(s) => {
                    let ch = chain(self.styles, "text", s.style_name());
                    let mut inner = char_style(&ch, cs);
                    // A link with another character style of its own (the
                    // entries of a table of contents) looks as that says.
                    if matches!(i, Inline::Link(_))
                        && matches!(s.style_name(), None | Some("Internet_20_link"))
                    {
                        link_look(&ch, &mut inner);
                    }
                    self.inlines(&s.content, &inner, acc);
                    // Its content carries its own map; an empty span is an object.
                    plain = !s.content.is_empty();
                    if plain {
                        continue;
                    }
                }
                Inline::Field(f) if xkind(f).is_some() => {
                    let at = acc.len;
                    let idx = acc.xf.len();
                    let mut cached = String::new();
                    for i in &f.display {
                        i.push_plain_text(&mut cached);
                    }
                    let shown = REFS.with(|r| {
                        r.borrow()
                            .texts
                            .get(&acc.pid)
                            .and_then(|v| v.get(idx))
                            .cloned()
                    });
                    let (text, broken) = match shown {
                        Some(crate::xref::Shown {
                            text: Some(t),
                            broken,
                        }) => (t, broken),
                        _ => (cached.clone(), false),
                    };
                    if broken {
                        let muted = CharStyle {
                            color: Some(BROKEN_COLOR.to_owned()),
                            ..cs.clone()
                        };
                        Self::push(acc, &text, &muted);
                    } else {
                        Self::push(acc, &text, cs);
                    }
                    if let Some(kind) = xkind(f) {
                        acc.xf.push(input::XField {
                            at,
                            len: acc.len - at,
                            kind,
                            cached,
                        });
                    }
                }
                Inline::Field(f) => {
                    let at = acc.len;
                    match matches!(f.kind, FieldKind::Date | FieldKind::Time)
                        .then(|| live_text(self.styles, f))
                        .flatten()
                    {
                        Some(now) => Self::push(acc, &now, cs),
                        None => self.inlines(&f.display, cs, acc),
                    }
                    let kind = match f.kind {
                        FieldKind::PageNumber => Some(input::PageFieldKind::Number),
                        FieldKind::PageCount => Some(input::PageFieldKind::Count),
                        _ => None,
                    };
                    if let (true, Some(kind)) = (self.furniture, kind) {
                        let adjust = f
                            .attrs
                            .get("text:page-adjust")
                            .and_then(|v| v.parse::<i32>().ok())
                            .unwrap_or(0);
                        let select = match f.attrs.get("text:select-page") {
                            Some("previous") => -1,
                            Some("next") => 1,
                            _ => 0,
                        };
                        acc.fields.push(input::PageField {
                            at,
                            len: acc.len - at,
                            kind,
                            format: f.attrs.get("style:num-format").unwrap_or("1").to_owned(),
                            offset: adjust + select,
                        });
                    }
                }
                // A note the model understands: its paragraphs go through the
                // body's own paragraph conversion (their styles, spans and
                // fields), and the citation shows as a small figure.
                Inline::Note(n)
                    if n.class() == NoteClass::Endnote && self.end_section.get() > 0 =>
                {
                    *self
                        .omitted
                        .borrow_mut()
                        .other
                        .entry("text:note (slutnote samlet i afsnit)".into())
                        .or_default() += 1;
                    let small = CharStyle {
                        size: cs.size * 0.58,
                        ..cs.clone()
                    };
                    Self::push(acc, &self.citation(n), &small);
                }
                Inline::Note(n) => {
                    let mut blocks = Vec::new();
                    self.blocks(&n.body.blocks, &mut blocks, &mut ListCtx::default());
                    let paras = blocks
                        .into_iter()
                        .filter_map(|b| match b {
                            input::Block::Para(mut p) => {
                                p.notes.clear();
                                p.images.clear();
                                Some(p)
                            }
                            input::Block::Table(_) => None,
                        })
                        .collect();
                    let label = self.citation(n);
                    acc.notes.push(input::Note {
                        at: acc.len,
                        label: label.clone(),
                        custom: n.citation.attrs.get("text:label").is_some(),
                        id: n.id().unwrap_or_default().to_owned(),
                        endnote: n.class() == NoteClass::Endnote,
                        paras,
                    });
                    let small = CharStyle {
                        size: cs.size * 0.58,
                        ..cs.clone()
                    };
                    Self::push(acc, &label, &small);
                }
                // A note we could not read as one: the citation is shown, and
                // the note's text, tags removed, stands in for its body.
                Inline::Opaque(slot) if slot.name.as_deref() == Some("text:note") => {
                    let raw = &slot.raw;
                    let cit = raw
                        .find("<text:note-citation")
                        .and_then(|s| raw[s..].find('>').map(|e| s + e + 1))
                        .and_then(|s| raw[s..].find('<').map(|e| &raw[s..s + e]))
                        .unwrap_or("*");
                    let body = raw.find("<text:note-body").map_or("", |s| &raw[s..]);
                    let mut plain = String::new();
                    let mut in_tag = false;
                    for c in body.chars() {
                        match c {
                            '<' => in_tag = true,
                            '>' => in_tag = false,
                            c if !in_tag => plain.push(c),
                            _ => {}
                        }
                    }
                    let text = plain
                        .replace("&amp;", "&")
                        .replace("&lt;", "<")
                        .replace("&gt;", ">");
                    let p = Paragraph {
                        meta: NodeMeta::new(),
                        heading: false,
                        attrs: Attrs::from([("text:style-name", "Footnote")]),
                        content: vec![Inline::Text(Text::new(text))],
                    };
                    self.omitted.borrow_mut().footnotes += 1;
                    acc.notes.push(input::Note {
                        at: acc.len,
                        label: cit.to_owned(),
                        custom: raw
                            .find("<text:note-citation")
                            .and_then(|s| raw[s..].find('>').map(|e| &raw[s..s + e]))
                            .is_some_and(|tag| tag.contains("text:label=")),
                        id: String::new(),
                        endnote: raw.contains("text:note-class=\"endnote\""),
                        paras: vec![self.para(&p, None, 0.0)],
                    });
                    let small = CharStyle {
                        size: cs.size * 0.58,
                        ..cs.clone()
                    };
                    Self::push(acc, cit, &small);
                }
                Inline::Frame(f) => {
                    if f.children.iter().any(|c| matches!(c, FrameChild::Image(_))) {
                        let ord = acc.frames;
                        acc.frames += 1;
                        match self.image(f, acc.len).map(|i| input::Img { ord, ..i }) {
                            Some(img) if img.anchor == input::ImgAnchor::AsChar => {
                                // One character in the line, as wide as the
                                // picture; the CRDT still counts the frame as
                                // one object.
                                Self::push(acc, "\u{FFFC}", cs);
                                acc.images.push(img);
                            }
                            Some(img) if img.chip => {
                                // The anchor of a float: one zero-width
                                // character, shown as a chip on screen.
                                Self::push(acc, "\u{FFFC}", cs);
                                acc.images.push(img);
                            }
                            Some(img) => acc.images.push(img),
                            None => self.omitted.borrow_mut().images += 1,
                        }
                    } else if let Some(img) = self.caption_frame(f, acc.len) {
                        // A captioned picture whose caption is held by the
                        // store: one frame, with an `ord` of its own (the
                        // editor reaches it like a text box).
                        acc.text_boxes += 1;
                        let ord = BOX_ORD + acc.text_boxes - 1;
                        let chip = img.chip;
                        if img.anchor == input::ImgAnchor::AsChar || chip {
                            Self::push(acc, "\u{FFFC}", cs);
                        }
                        acc.images.push(input::Img { ord, chip, ..img });
                    } else {
                        // A picture with a caption (LibreOffice's "Insert
                        // Caption": an outer frame whose text box holds the
                        // picture frame and the caption's paragraph): the
                        // picture is drawn where the outer frame is placed;
                        // the caption's text is not drawn yet (it counts as
                        // omitted). The picture has no `ord` of an editable
                        // picture, so no edit reaches it.
                        let shown = caption_picture(f).and_then(|c| self.image(&c, acc.len));
                        if shown.is_none() {
                            // A text box of its own, or something we only mark.
                            let boxed = self.text_box(f, acc.len).or_else(|| {
                                let mut img = self.placed(
                                    f,
                                    acc.len,
                                    "",
                                    Some(self.boxed(None, input::ShapeKind::Placeholder)),
                                )?;
                                img.look.boxed.as_mut()?.kind = input::ShapeKind::Placeholder;
                                self.omitted.borrow_mut().frames += 1;
                                Some(img)
                            });
                            if let Some(img) = boxed {
                                // A text box the store holds has an `ord` of
                                // its own (the editor reaches it), and an
                                // anchor chip like a picture's.
                                let live = img.look.boxed.as_ref().is_some_and(|b| b.live);
                                let ord = if live {
                                    acc.text_boxes += 1;
                                    BOX_ORD + acc.text_boxes - 1
                                } else {
                                    acc.captions += 1;
                                    CAPTION_ORD + acc.captions - 1
                                };
                                let chip = live && img.chip;
                                if img.anchor == input::ImgAnchor::AsChar || chip {
                                    Self::push(acc, "\u{FFFC}", cs);
                                }
                                acc.images.push(input::Img { ord, chip, ..img });
                            } else {
                                self.omitted.borrow_mut().frames += 1;
                            }
                        } else {
                            self.omitted.borrow_mut().frames += 1;
                            if let Some(img) = shown {
                                let ord = CAPTION_ORD + acc.captions;
                                acc.captions += 1;
                                let img = input::Img {
                                    ord,
                                    chip: false,
                                    ..img
                                };
                                if img.anchor == input::ImgAnchor::AsChar {
                                    Self::push(acc, "\u{FFFC}", cs);
                                }
                                // The caption: the paragraphs of the text box that
                                // are not the picture, in a box under it (not for a
                                // picture in the line, which has no room of its own).
                                let cap = (img.anchor != input::ImgAnchor::AsChar)
                                    .then(|| self.caption_text(f, &img))
                                    .flatten();
                                acc.images.push(img);
                                if let Some(c) = cap {
                                    let ord = CAPTION_ORD + acc.captions;
                                    acc.captions += 1;
                                    acc.images.push(input::Img { ord, ..c });
                                }
                            }
                        }
                    }
                }
                Inline::Annotation(_) => self.omitted.borrow_mut().comments += 1,
                Inline::Opaque(slot) => match self.shape(slot, acc.len) {
                    Some(img) => {
                        if img
                            .look
                            .boxed
                            .as_ref()
                            .is_some_and(|b| b.kind == input::ShapeKind::Placeholder)
                        {
                            self.omitted.borrow_mut().other(slot);
                        }
                        let ord = CAPTION_ORD + acc.captions;
                        acc.captions += 1;
                        if img.anchor == input::ImgAnchor::AsChar {
                            Self::push(acc, "\u{FFFC}", cs);
                        }
                        acc.images.push(input::Img {
                            ord,
                            chip: false,
                            ..img
                        });
                    }
                    None => self.omitted.borrow_mut().other(slot),
                },
                Inline::Bookmark(m) => {
                    if let Some(name) = m.mark_name() {
                        match m.kind {
                            skriv_model::MarkKind::Start => {
                                acc.open_marks.push((name.to_owned(), acc.len))
                            }
                            skriv_model::MarkKind::End => {
                                if let Some(i) = acc.open_marks.iter().rposition(|o| o.0 == name) {
                                    let (name, at) = acc.open_marks.remove(i);
                                    acc.xm.push(input::XMark {
                                        name,
                                        at,
                                        end: acc.len,
                                    });
                                }
                            }
                            skriv_model::MarkKind::Point => acc.xm.push(input::XMark {
                                name: name.to_owned(),
                                at: acc.len,
                                end: acc.len,
                            }),
                        }
                    }
                }
                Inline::ChangeMark(_) | Inline::AnnotationEnd(_) => {}
            }
            acc.map.segs.truncate(segs0);
            if let (Some(l), Some(s)) = (last0, acc.map.segs.last_mut()) {
                *s = l;
            }
            if plain {
                acc.map.text(acc.len - len0);
            } else {
                acc.map.atom(acc.len - len0);
            }
        }
    }
}

/// A frame's rotation in degrees clockwise, 0 to 360 (0 for none): skriv's
/// `skriv:rotate`, or the angle of the `rotate` in ODF's `draw:transform`
/// (radians, counter-clockwise: LibreOffice writes `translate (-cx -cy) rotate
/// (a) translate (cx cy)`, turning the frame about its centre).
pub fn frame_rotation(f: &Frame) -> f32 {
    let deg = if let Some(v) = f.attrs.get("skriv:rotate") {
        v.trim().parse::<f32>().unwrap_or(0.0)
    } else if let Some(t) = f.attrs.get("draw:transform") {
        t.find("rotate")
            .and_then(|i| {
                let rest = t[i + 6..].trim_start().strip_prefix('(')?;
                let num = rest.split(')').next()?.trim();
                num.parse::<f32>().ok()
            })
            .map_or(0.0, |rad| -rad.to_degrees())
    } else {
        0.0
    };
    if !deg.is_finite() {
        return 0.0;
    }
    let d = deg.rem_euclid(360.0);
    // Within a thousandth of a degree of none is none.
    if d < 0.001 || d > 359.999 { 0.0 } else { d }
}

/// What a frame trims off its picture: `skriv:crop` (four fractions, top right
/// bottom left) wins over the graphic style's `fo:clip="rect(top, right,
/// bottom, left)"` (lengths on the picture at its natural size).
pub fn frame_clip<'a>(f: &Frame, gp: impl Fn(&str) -> Option<&'a str>) -> Option<input::Clip> {
    let nonzero = |v: [f32; 4]| v.iter().any(|x| x.abs() > 1e-6);
    if let Some(c) = f.attrs.get("skriv:crop") {
        let v: Vec<f32> = c
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        return match v[..] {
            [t, r, b, l] if nonzero([t, r, b, l]) => Some(input::Clip::Frac([t, r, b, l])),
            _ => None,
        };
    }
    let c = gp("fo:clip")?;
    let inner = c
        .trim()
        .strip_prefix("rect")?
        .trim()
        .strip_prefix('(')?
        .strip_suffix(')')?;
    let v: Vec<f32> = inner
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|x| !x.is_empty())
        .map(|x| {
            if x == "auto" {
                0.0
            } else {
                length(x).unwrap_or(0.0)
            }
        })
        .collect();
    match v[..] {
        [t, r, b, l] if nonzero([t, r, b, l]) => Some(input::Clip::Len([t, r, b, l])),
        _ => None,
    }
}

/// The `ord` of the first captioned picture of a paragraph: past any real one,
/// so it names no picture the editor can change.
pub const CAPTION_ORD: usize = 1 << 20;

/// The `ord` of the first text box of a paragraph that the document store
/// holds (see `Frame::live_box`): the editor moves, resizes and edits it
/// like a picture, with this base in place of the pictures' 0.
pub const BOX_ORD: usize = 1 << 21;

/// The picture inside an outer frame with a text box, as a frame of its own
/// placed like the outer one (its anchor, wrap and offsets) and as big as the
/// picture: what LibreOffice's "Insert Caption" writes.
fn caption_picture(outer: &Frame) -> Option<Frame> {
    let tb = outer.children.iter().find_map(|c| match c {
        FrameChild::TextBox(tb) => Some(tb),
        _ => None,
    })?;
    let inner = tb.blocks.iter().find_map(|b| match b {
        Block::Paragraph(p) => p.content.iter().find_map(|i| match i {
            Inline::Frame(f) if f.children.iter().any(|c| matches!(c, FrameChild::Image(_))) => {
                Some(f)
            }
            _ => None,
        }),
        _ => None,
    })?;
    let mut f = outer.clone();
    f.children = inner
        .children
        .iter()
        .filter(|c| matches!(c, FrameChild::Image(_)))
        .cloned()
        .collect();
    for a in ["svg:width", "svg:height"] {
        f.attrs.set(a, inner.attrs.get(a)?);
    }
    Some(f)
}

impl Builder<'_> {
    /// A graphic property of the style `name`.
    fn gfx(&self, name: Option<&str>, attr: &str) -> Option<String> {
        self.styles
            .resolve("graphic", name?, "style:graphic-properties", attr)
            .map(|r| r.value.to_owned())
    }

    /// Fill, outline and padding of a box or shape, from its graphic style.
    fn boxed(&self, style: Option<&str>, kind: input::ShapeKind) -> input::Boxed {
        let g = |a: &str| self.gfx(style, a);
        let fill = (g("draw:fill").as_deref() == Some("solid"))
            .then(|| g("draw:fill-color"))
            .flatten();
        let mut stroke = (g("draw:stroke").as_deref().is_some_and(|v| v != "none"))
            .then(|| g("svg:stroke-color").unwrap_or_else(|| "#000000".into()));
        let mut stroke_w = g("svg:stroke-width")
            .and_then(|v| length(&v))
            .unwrap_or(0.0);
        // A text box's border is a `fo:border` ("0.5pt solid #000000").
        if stroke.is_none() {
            let b = g("fo:border")
                .or_else(|| g("fo:border-top"))
                .filter(|b| !b.starts_with("none") && !b.starts_with("0 "));
            if let Some(b) = b {
                let mut it = b.split_whitespace();
                stroke_w = it.next().and_then(length).unwrap_or(0.5);
                stroke = Some(it.nth(1).unwrap_or("#000000").to_owned());
            }
        }
        let all = g("fo:padding").and_then(|v| length(&v));
        let side = |n: &str| {
            g(&format!("fo:padding-{n}"))
                .and_then(|v| length(&v))
                .or(all)
                .unwrap_or(0.0)
                .max(0.0)
        };
        input::Boxed {
            kind,
            fill,
            stroke,
            stroke_w: if kind == input::ShapeKind::Placeholder {
                0.0
            } else {
                stroke_w.max(0.0)
            },
            pad: [side("top"), side("right"), side("bottom"), side("left")],
            paras: Vec::new(),
            live: false,
            pic: None,
        }
    }

    /// A frame with a text box (not a picture with a caption): the box and its
    /// paragraphs.
    fn text_box(&self, f: &Frame, at: usize) -> Option<input::Img> {
        let tb = f.children.iter().find_map(|c| match c {
            FrameChild::TextBox(tb) => Some(tb),
            _ => None,
        })?;
        let mut b = self.boxed(f.attrs.get("draw:style-name"), input::ShapeKind::Rect);
        b.live = f.live_box().is_some();
        for blk in &tb.blocks {
            if let Block::Paragraph(p) = blk {
                let mut para = self.para(p, None, 0.0);
                para.notes.clear();
                para.images.clear();
                b.paras.push(para);
            } else {
                self.omitted.borrow_mut().frames += 1;
            }
        }
        self.placed(f, at, "", Some(b))
    }

    /// A captioned picture whose caption the store holds (a frame with a text
    /// box whose first paragraph holds the picture as a character): one frame
    /// as wide as the picture and as high as the picture and its caption's
    /// text. It is placed, floated and kept as one: the caption goes with the
    /// picture. The text's height here is an estimate (the lines are broken
    /// when the page is made).
    fn caption_frame(&self, f: &Frame, at: usize) -> Option<input::Img> {
        f.live_box()?;
        let (_, above) = f.caption_inner()?;
        let tb = f.children.iter().find_map(|c| match c {
            FrameChild::TextBox(tb) => Some(tb),
            _ => None,
        })?;
        let pic = caption_picture(f)?;
        let mut img = self.image(&pic, at)?;
        let mut b = self.boxed(None, input::ShapeKind::Rect);
        b.live = true;
        b.pic = Some(input::CapPic { h: img.h, above });
        for blk in &tb.blocks {
            let Block::Paragraph(p) = blk else { continue };
            if p.attrs.get("skriv:stub").is_some() {
                continue;
            }
            let mut p = p.clone();
            if let Some(i) = Frame::caption_slot(&p) {
                p.content.remove(i);
            }
            let mut para = self.para(&p, None, 0.0);
            para.notes.clear();
            para.images.clear();
            b.paras.push(para);
        }
        let mut text_h = 0.0;
        for p in &b.paras {
            let size = p.spans.first().map_or(p.style.size, |s| s.size);
            let chars = p.text.chars().count().max(1) as f32;
            let lines = (chars * size * 0.5 / img.w.max(20.0)).ceil().max(1.0);
            text_h += lines * size * 1.2 + p.style.space_before + p.style.space_after;
        }
        // The frame is as high as its picture and the lines of its caption.
        img.h += text_h;
        img.look.boxed = Some(Box::new(b));
        Some(img)
    }

    /// The caption of a LibreOffice caption frame (`outer`, whose picture is `pic`):
    /// the text box's other paragraphs, in an unframed box that starts where the
    /// picture ends and is as wide as the outer frame.
    fn caption_text(&self, outer: &Frame, pic: &input::Img) -> Option<input::Img> {
        let tb = outer.children.iter().find_map(|c| match c {
            FrameChild::TextBox(tb) => Some(tb),
            _ => None,
        })?;
        let mut b = self.boxed(None, input::ShapeKind::Rect);
        for blk in &tb.blocks {
            let Block::Paragraph(p) = blk else { continue };
            // The picture sits in the first paragraph, as a character: what is left
            // of the paragraph is the caption ("Figur 1: ...").
            let mut p = p.clone();
            p.content.retain(|i| !matches!(i, Inline::Frame(_)));
            if p.content.is_empty() {
                continue;
            }
            let mut para = self.para(&p, None, 0.0);
            para.notes.clear();
            para.images.clear();
            b.paras.push(para);
        }
        if b.paras.is_empty() {
            return None;
        }
        let mut f = outer.clone();
        f.children.clear();
        let total = outer
            .attrs
            .get("svg:height")
            .or_else(|| outer.attrs.get("fo:min-height"))
            .and_then(length)
            .unwrap_or(0.0);
        let rest = (total - pic.h).max(14.0);
        f.attrs.set("svg:height", format!("{rest}pt"));
        let mut img = self.placed(&f, pic.at, "", Some(b))?;
        img.float = None;
        img.chip = false;
        match img.y {
            input::YPos::From(v) => img.y = input::YPos::From(v + pic.h),
            _ => return None,
        }
        // The picture's own box is the one that keeps the text out of the way.
        img.reserve = pic.reserve;
        Some(img)
    }

    /// A drawing element of a paragraph (`draw:rect`, `draw:ellipse`,
    /// `draw:line`, `draw:custom-shape`) as a box; one we do not draw
    /// (`draw:g`, `draw:path`, a connector, ...) as a placeholder.
    fn shape(&self, slot: &Slot, at: usize) -> Option<input::Img> {
        let name = slot.name.as_deref()?;
        if !name.starts_with("draw:") {
            return None;
        }
        let tag = &slot.raw[..slot.raw.find('>').unwrap_or(slot.raw.len())];
        let at_ = |n: &str| raw_attr(tag, n);
        let mut attrs = Attrs::default();
        for k in [
            "draw:style-name",
            "draw:name",
            "text:anchor-type",
            "text:anchor-page-number",
            "svg:width",
            "svg:height",
            "svg:x",
            "svg:y",
        ] {
            if let Some(v) = at_(k) {
                attrs.set(k, v);
            }
        }
        let kind = match name {
            "draw:rect" if at_("draw:corner-radius").is_some() || at_("svg:rx").is_some() => {
                input::ShapeKind::RoundRect
            }
            "draw:rect" => input::ShapeKind::Rect,
            "draw:ellipse" | "draw:circle" => input::ShapeKind::Ellipse,
            "draw:custom-shape" => {
                let ty = slot.raw.find("draw:type=\"").map(|i| {
                    let r = &slot.raw[i + 11..];
                    &r[..r.find('"').unwrap_or(0)]
                });
                match ty {
                    Some("rectangle" | "diamond-rect") => input::ShapeKind::Rect,
                    Some("round-rectangle") => input::ShapeKind::RoundRect,
                    Some("ellipse") => input::ShapeKind::Ellipse,
                    _ => input::ShapeKind::Placeholder,
                }
            }
            "draw:line" => {
                let n = |k: &str| at_(k).and_then(|v| length(&v)).unwrap_or(0.0);
                let (x1, y1, x2, y2) = (n("svg:x1"), n("svg:y1"), n("svg:x2"), n("svg:y2"));
                attrs.set("svg:x", format!("{}pt", x1.min(x2)));
                attrs.set("svg:y", format!("{}pt", y1.min(y2)));
                attrs.set("svg:width", format!("{}pt", (x2 - x1).abs()));
                attrs.set("svg:height", format!("{}pt", (y2 - y1).abs()));
                input::ShapeKind::Line((x1 < x2) != (y1 < y2))
            }
            _ => input::ShapeKind::Placeholder,
        };
        // Sizeless shapes (groups, paths, connectors) have nothing to place by.
        if attrs.get("svg:width").is_none() || attrs.get("svg:height").is_none() {
            return None;
        }
        let f = Frame {
            meta: NodeMeta::new(),
            attrs,
            children: Vec::new(),
        };
        let b = self.boxed(f.attrs.get("draw:style-name"), kind);
        self.placed(&f, at, "", Some(b))
    }

    /// A frame around a picture, placed as the file anchors it; none if we
    /// can't draw it (a linked file, no size, anchored to another frame).
    ///
    /// Text goes around a picture in the body (`style:wrap` left, right,
    /// parallel, dynamic, biggest: [`input::Wrap`]) as a rectangle, with the
    /// frame's margins kept clear. Without that (`none`, or no wrap named)
    /// a picture anchored to a paragraph or character takes the full width:
    /// the paragraph's text starts below it. One running through the text
    /// (`run-through`) or fixed to the page takes no room. Contour wrap
    /// (`style:wrap-contour`) is not followed.
    fn image(&self, f: &Frame, at: usize) -> Option<input::Img> {
        let href = f.children.iter().find_map(|c| match c {
            FrameChild::Image(i) => i.href(),
            _ => None,
        })?;
        // Pictures in the package only: not linked files.
        if href.is_empty() || href.contains(':') || href.starts_with("../") || href.starts_with('/')
        {
            return None;
        }
        let href = href.strip_prefix("./").unwrap_or(href);
        self.placed(f, at, href, None)
    }

    /// A frame placed on the page: a picture (`href`), or a text box or shape
    /// (`boxed`, with no `href`).
    fn placed(
        &self,
        f: &Frame,
        at: usize,
        href: &str,
        boxed: Option<input::Boxed>,
    ) -> Option<input::Img> {
        use input::{ImgAnchor, XPos, YPos};
        let w = f.attrs.get("svg:width").and_then(length)?;
        let h = f
            .attrs
            .get("svg:height")
            .or_else(|| f.attrs.get("fo:min-height"))
            .and_then(length)
            .or(boxed.as_ref().map(|_| 18.0))?;
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let mut anchor = match f.anchor()? {
            "as-char" => ImgAnchor::AsChar,
            "paragraph" | "char" => ImgAnchor::Para,
            "page" => ImgAnchor::Page,
            _ => return None,
        };
        let gp = |attr: &str| {
            f.attrs
                .get("draw:style-name")
                .and_then(|n| {
                    self.styles
                        .resolve("graphic", n, "style:graphic-properties", attr)
                })
                .map(|r| r.value)
        };
        let (hpos, hrel) = (gp("style:horizontal-pos"), gp("style:horizontal-rel"));
        let (vpos, vrel) = (gp("style:vertical-pos"), gp("style:vertical-rel"));
        let wrap = gp("style:wrap");
        let off = |attr| f.attrs.get(attr).and_then(length).unwrap_or(0.0);
        // A float rule (`skriv:float`): placed by the layout, whatever the
        // anchor and style say (they hold the placement last worked out).
        let float = match f.attrs.get("skriv:float") {
            Some("ht") if anchor != ImgAnchor::AsChar => Some(input::Float::Ht),
            Some("hb") if anchor != ImgAnchor::AsChar => Some(input::Float::Hb),
            _ => None,
        };
        if float.is_some() {
            anchor = ImgAnchor::Para;
        }
        // A wrap skriv put on the frame (`skriv:wrap`): the file gets it as
        // a graphic style when saved; until then the frame says it itself.
        let skriv_wrap = f.attrs.get("skriv:wrap");
        let wrap = match skriv_wrap {
            Some("square") => Some("parallel"),
            Some("topbottom") => Some("none"),
            Some("behind" | "front") => Some("run-through"),
            _ => wrap,
        };
        let front = skriv_wrap == Some("front")
            || skriv_wrap.is_none() && gp("style:run-through") == Some("foreground");
        let chip = float.is_some() || skriv_wrap.is_some();
        // Set against the page rather than the paragraph: fixed to the page.
        if float.is_none()
            && anchor == ImgAnchor::Para
            && matches!(vrel, Some("page" | "page-content"))
        {
            anchor = ImgAnchor::Page;
        }
        let x = if float.is_some() {
            XPos::Center
        } else {
            match hpos {
                Some("center") => XPos::Center,
                Some("right" | "outside") => XPos::End,
                Some("left" | "inside") => XPos::From(0.0),
                _ => XPos::From(off("svg:x")),
            }
        };
        let y = if float.is_some() {
            YPos::From(0.0)
        } else {
            match vpos {
                Some("middle") => YPos::Middle,
                Some("bottom") => YPos::End,
                Some("top") => YPos::From(0.0),
                _ => YPos::From(off("svg:y")),
            }
        };
        // Turned: the layout works with the bounding box of the turned picture, the
        // way LibreOffice does (measured: the frame's centre stays where the unturned
        // frame stood, and the text goes round the box).
        let rot = if boxed.is_some() {
            0.0
        } else {
            frame_rotation(f)
        };
        let mut look = input::Look {
            clip: if boxed.is_some() {
                None
            } else {
                frame_clip(f, |a| gp(a))
            },
            boxed: boxed.map(Box::new),
            ..input::Look::default()
        };
        let (mut w, mut h) = (w, h);
        let (mut x, mut y) = (x, y);
        if rot != 0.0 {
            let (bw, bh) = input::Look::bounds(rot, w, h);
            look.rot = rot;
            look.pw = w;
            look.ph = h;
            if let XPos::From(v) = x {
                x = XPos::From(v + (w - bw) / 2.0);
            }
            if let YPos::From(v) = y {
                y = YPos::From(v + (h - bh) / 2.0);
            }
            (w, h) = (bw, bh);
        }
        let x_page = float.is_none()
            && (matches!(hrel, Some("page" | "page-start-margin" | "page-end-margin"))
                || anchor == ImgAnchor::Page && hrel != Some("page-content"));
        let y_page = float.is_none() && vrel != Some("page-content") && anchor == ImgAnchor::Page;
        Some(input::Img {
            float,
            chip,
            front,
            anchor,
            at,
            w,
            h,
            x,
            x_page,
            y,
            y_page,
            reserve: anchor == ImgAnchor::Para && (float.is_some() || wrap != Some("run-through")),
            wrap: if float.is_some() {
                input::Wrap::None
            } else {
                match wrap {
                    Some("left") => input::Wrap::Left,
                    Some("right") => input::Wrap::Right,
                    Some("parallel") => input::Wrap::Parallel,
                    Some("dynamic") => input::Wrap::Dynamic,
                    Some("biggest") => input::Wrap::Biggest,
                    Some("run-through") => input::Wrap::RunThrough,
                    _ => input::Wrap::None,
                }
            },
            margin: if skriv_wrap == Some("square") {
                [0.0, input::WRAP_MARGIN, 0.0, input::WRAP_MARGIN]
            } else if skriv_wrap.is_some() || float.is_some() {
                [0.0; 4]
            } else {
                let all = gp("fo:margin").and_then(length);
                let side = |n: &str| {
                    gp(&format!("fo:margin-{n}"))
                        .and_then(length)
                        .or(all)
                        .unwrap_or(0.0)
                        .max(0.0)
                };
                [side("top"), side("right"), side("bottom"), side("left")]
            },
            page: f
                .attrs
                .get("text:anchor-page-number")
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1)),
            key: match f.attrs.get("skriv:id") {
                Some(id) => id.to_owned(),
                None => format!("{href}|{}", f.attrs.get("draw:name").unwrap_or("")),
            },
            hidden: false,
            look,
            href: href.to_owned(),
            alt: f.alt_text().unwrap_or("").to_owned(),
            ord: 0,
        })
    }
}

/// A paragraph's text, runs, notes and map as they are built.
#[derive(Default)]
struct Acc {
    text: String,
    /// Characters in `text`.
    len: usize,
    spans: Vec<input::Span>,
    notes: Vec<input::Note>,
    images: Vec<input::Img>,
    /// Frames holding a picture seen so far (see `input::Img::ord`).
    frames: usize,
    /// Captioned pictures seen so far (see [`CAPTION_ORD`]).
    captions: usize,
    /// Text boxes the store holds seen so far (see [`BOX_ORD`]).
    text_boxes: usize,
    fields: Vec<input::PageField>,
    /// Where tabs stand in `text`.
    tabs: Vec<usize>,
    /// Derived fields and bookmarks (see [`input::Para::xf`]).
    xf: Vec<input::XField>,
    xm: Vec<input::XMark>,
    open_marks: Vec<(String, usize)>,
    /// The paragraph's ID, which the texts of derived fields are found by.
    pid: String,
    map: input::ParaMap,
}

/// The value of attribute `name` in the start tag `tag` (text of `<...`).
fn raw_attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    let v = &tag[i..];
    let v = &v[..v.find('"')?];
    Some(
        v.replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}
