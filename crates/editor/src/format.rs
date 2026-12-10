// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Character formatting and paragraph styles, in the CRDT's own terms.
//!
//! Direct formatting is one mark per ODF property, keyed
//! `Δ<property-set>|<attribute>` (Spike 3); a paragraph's named style is its
//! `@style` property, and its own direct formatting is `Δ` properties next
//! to it. Applying a style changes the named style and keeps the direct
//! formatting, as LibreOffice does.

use serde::Serialize;
use skriv_crdt::logical::{Para, Props};
use skriv_model::{StyleEntry, Styles};

/// A character property the editor can switch on and off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharProp {
    Bold,
    Italic,
    Underline,
    /// Struck through: one solid line through the text.
    Strike,
    /// Raised and smaller (`style:text-position="super 58%"`).
    Superscript,
    /// Lowered and smaller (`style:text-position="sub 58%"`).
    Subscript,
}

impl CharProp {
    /// The ODF attributes that carry it (Western, Asian and complex
    /// scripts, set together as LibreOffice does).
    pub fn attrs(self) -> &'static [&'static str] {
        match self {
            CharProp::Bold => &[
                "fo:font-weight",
                "style:font-weight-asian",
                "style:font-weight-complex",
            ],
            CharProp::Italic => &[
                "fo:font-style",
                "style:font-style-asian",
                "style:font-style-complex",
            ],
            CharProp::Underline => &[
                "style:text-underline-style",
                "style:text-underline-width",
                "style:text-underline-color",
            ],
            CharProp::Strike => &[
                "style:text-line-through-style",
                "style:text-line-through-type",
            ],
            CharProp::Superscript | CharProp::Subscript => &["style:text-position"],
        }
    }

    pub fn keys(self) -> Vec<String> {
        self.attrs()
            .iter()
            .map(|a| format!("Δstyle:text-properties|{a}"))
            .collect()
    }

    /// The marks that switch it on, or, to override a style that sets it,
    /// off: key and value.
    pub fn marks(self, on: bool) -> Vec<(String, &'static str)> {
        let keys = self.keys();
        let vals: &[&str] = match (self, on) {
            (CharProp::Bold, true) => &["bold"; 3],
            (CharProp::Italic, true) => &["italic"; 3],
            (CharProp::Bold | CharProp::Italic, false) => &["normal"; 3],
            (CharProp::Underline, true) => &["solid", "auto", "font-color"],
            // Width and colour mean nothing without a line.
            (CharProp::Underline, false) => &["none"],
            // As LibreOffice writes a single solid line through the text.
            (CharProp::Strike, true) => &["solid", "single"],
            (CharProp::Strike, false) => &["none"],
            // As LibreOffice writes them; "0% 100%" overrides a style's.
            (CharProp::Superscript, true) => &["super 58%"],
            (CharProp::Subscript, true) => &["sub 58%"],
            (CharProp::Superscript | CharProp::Subscript, false) => &["0% 100%"],
        };
        keys.into_iter().zip(vals.iter().copied()).collect()
    }
}

/// A character property with a value: font size, text colour, the
/// background (highlight) colour or the font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueProp {
    Size,
    Color,
    Background,
    /// The font, by name (`style:font-name`; the writer declares the face).
    Font,
}

impl ValueProp {
    pub fn keys(self) -> Vec<String> {
        let attrs: &[&str] = match self {
            ValueProp::Size => &[
                "fo:font-size",
                "style:font-size-asian",
                "style:font-size-complex",
            ],
            ValueProp::Color => &["fo:color"],
            ValueProp::Background => &["fo:background-color"],
            ValueProp::Font => &[
                "style:font-name",
                "style:font-name-asian",
                "style:font-name-complex",
            ],
        };
        attrs
            .iter()
            .map(|a| format!("Δstyle:text-properties|{a}"))
            .collect()
    }

    /// `value` as ODF writes it, or none if it isn't one: a size in points
    /// ("14pt", 1 to 400), a colour as "#rrggbb", a font's name (1 to 64
    /// characters, no quotes, markup or control characters; outer quotes
    /// are taken off).
    pub fn parse(self, value: &str) -> Option<String> {
        match self {
            ValueProp::Size => {
                let n: f32 = value.trim_end_matches("pt").parse().ok()?;
                (n.is_finite() && (1.0..=400.0).contains(&n)).then(|| {
                    let r = (n * 10.0).round() / 10.0;
                    format!("{r}pt")
                })
            }
            ValueProp::Color | ValueProp::Background => {
                let h = value.strip_prefix('#')?;
                (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))
                    .then(|| format!("#{}", h.to_ascii_lowercase()))
            }
            ValueProp::Font => {
                let name = value.trim().trim_matches(|c| c == '\'' || c == '"').trim();
                let ok = !name.is_empty()
                    && name.chars().count() <= 64
                    && !name
                        .chars()
                        .any(|c| c.is_control() || matches!(c, '<' | '>' | '&' | '"' | '\''));
                ok.then(|| name.to_owned())
            }
        }
    }
}

/// One character formatting choice, for text typed at a caret.
#[derive(Clone, Debug, PartialEq)]
pub enum CharSet {
    Flag(CharProp, bool),
    /// A value, or none to remove the direct formatting.
    Value(ValueProp, Option<String>),
}

/// The alignments a paragraph can be given, as ODF spells them.
pub const ALIGNS: [&str; 4] = ["start", "center", "end", "justify"];

pub const ALIGN_KEY: &str = "Δstyle:paragraph-properties|fo:text-align";

/// Property keys that are bookkeeping, not formatting anyone chose.
fn noise(key: &str) -> bool {
    key.contains("rsid") || key.starts_with("Δ@")
}

/// Direct formatting on a paragraph: its own `Δ` properties, and the
/// character properties set directly anywhere in it.
pub fn direct(p: &Para) -> Vec<String> {
    let mut out: Vec<String> = p
        .props
        .keys()
        .filter(|k| k.starts_with('Δ') && !noise(k))
        .map(|k| short(k))
        .collect();
    for r in &p.runs {
        for k in r.marks.keys() {
            if k.starts_with('Δ') && !noise(k) {
                let s = short(k);
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
    }
    // Western, Asian and complex variants of one property count once.
    out.sort();
    out.dedup();
    out
}

/// `Δstyle:text-properties|style:font-weight-asian` → `font-weight`.
fn short(key: &str) -> String {
    let attr = key.rsplit('|').next().unwrap_or(key);
    let attr = attr.split_once(':').map_or(attr, |(_, a)| a);
    attr.trim_end_matches("-asian")
        .trim_end_matches("-complex")
        .to_owned()
}

/// The named paragraph style a paragraph uses.
pub fn style_of(props: &Props) -> Option<&str> {
    props
        .get("@style")
        .or_else(|| props.get("text:style-name"))
        .map(String::as_str)
}

/// A named paragraph style, for the style menu.
#[derive(Clone, Debug, Serialize)]
pub struct StyleInfo {
    pub name: String,
    /// The name people see (Danish for LibreOffice's built-in styles).
    pub display: String,
    /// Outline level, for heading styles.
    pub level: Option<u8>,
}

/// Danish names for LibreOffice's built-in paragraph styles (as
/// LibreOffice's Danish interface shows them).
fn danish(name: &str) -> Option<&'static str> {
    Some(match name {
        "Standard" => "Standard",
        "Text_20_body" | "Text body" | "Body_20_Text" => "Brødtekst",
        "Title" => "Titel",
        "Subtitle" => "Undertitel",
        "Heading" => "Overskrift",
        "Heading_20_1" => "Overskrift 1",
        "Heading_20_2" => "Overskrift 2",
        "Heading_20_3" => "Overskrift 3",
        "Heading_20_4" => "Overskrift 4",
        "Heading_20_5" => "Overskrift 5",
        "Heading_20_6" => "Overskrift 6",
        "List" => "Liste",
        "Quotations" => "Citater",
        "Caption" => "Billedtekst",
        "Figure" => "Figur",
        "Table_20_Contents" => "Tabelindhold",
        "Table_20_Heading" => "Tabeloverskrift",
        "Footnote" => "Fodnote",
        "Header" => "Sidehoved",
        "Header_20_and_20_Footer" => "Sidehoved og sidefod",
        "Index" => "Indeks",
        "Contents_20_Heading" => "Indholdsfortegnelse, overskrift",
        "Contents_20_1" => "Indholdsfortegnelse 1",
        "Contents_20_2" => "Indholdsfortegnelse 2",
        "Contents_20_3" => "Indholdsfortegnelse 3",
        "Numbering_20_1" => "Nummerering 1",
        "List_20_1" => "Liste 1",
        "List_20_Bullet" => "Punktopstilling",
        "List_20_Number" => "Nummereret liste",
        "Frame_20_contents" => "Rammeindhold",
        "Endnote" => "Slutnote",
        "Footer" => "Sidefod",
        "Signature" => "Underskrift",
        "Salutation" => "Hilsen",
        "Preformatted_20_Text" => "Præformateret tekst",
        _ => return None,
    })
}

/// Every named paragraph style: headings first by level, then the common
/// ones, then the rest by name.
pub fn styles(styles: &Styles) -> Vec<StyleInfo> {
    let mut out: Vec<StyleInfo> = styles
        .named
        .iter()
        .filter_map(|e| match e {
            StyleEntry::Style(s) if !s.default && s.family() == Some("paragraph") => {
                let name = s.name()?.to_owned();
                let level = s
                    .attrs
                    .get("style:default-outline-level")
                    .and_then(|v| v.parse().ok())
                    .filter(|l| *l > 0);
                let display = danish(&name)
                    .map(str::to_owned)
                    .or_else(|| s.display_name().map(str::to_owned))
                    .unwrap_or_else(|| name.replace("_20_", " "));
                Some(StyleInfo {
                    name,
                    display,
                    level,
                })
            }
            _ => None,
        })
        .collect();
    let rank = |s: &StyleInfo| match (s.level, s.name.as_str()) {
        (Some(l), _) => (0, l, String::new()),
        (None, "Text_20_body") => (1, 0, String::new()),
        (None, "Standard") => (1, 1, String::new()),
        (None, "Title") => (1, 2, String::new()),
        (None, "Subtitle") => (1, 3, String::new()),
        _ => (2, 0, s.display.to_lowercase()),
    };
    out.sort_by_key(rank);
    out
}

/// The name people see for style `name`.
pub fn display(styles: &Styles, name: &str) -> String {
    danish(name)
        .map(str::to_owned)
        .or_else(|| {
            styles
                .find("paragraph", name)
                .and_then(|(s, _)| s.display_name().map(str::to_owned))
        })
        .unwrap_or_else(|| name.replace("_20_", " "))
}

/// A style's attribute (`style:next-style-name`, say).
pub fn style_attr<'a>(styles: &'a Styles, name: &str, attr: &str) -> Option<&'a str> {
    styles
        .find("paragraph", name)
        .and_then(|(s, _)| s.attrs.get(attr))
}

/// A heading style's outline level.
pub fn outline_level(styles: &Styles, name: &str) -> Option<u8> {
    style_attr(styles, name, "style:default-outline-level")
        .and_then(|v| v.parse().ok())
        .filter(|l| *l > 0)
}

/// A paragraph's style, for the view: "Brødtekst +2".
#[derive(Serialize, Debug, Clone, Default)]
pub struct ParaStyle {
    /// The named style (`Text_20_body`), if any.
    pub name: Option<String>,
    /// What people see (`Brødtekst`).
    pub display: String,
    /// Direct formatting on top of the style, by property (`font-weight`).
    pub direct: Vec<String>,
}

/// The character formatting at a caret or over a selection, for the UI.
#[derive(Serialize, Debug, Clone, Default)]
pub struct CharValues {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Size in points; none where the selection has several.
    pub size: Option<f32>,
    pub mixed_size: bool,
    /// Whether a size is set directly (not just by the style).
    pub direct_size: bool,
    /// `#rrggbb`; none is automatic (or several: see `mixed_color`).
    pub color: Option<String>,
    pub mixed_color: bool,
    pub direct_color: bool,
    pub strike: bool,
    pub superscript: bool,
    pub subscript: bool,
    /// Background (highlight) `#rrggbb`; none is no background (or several).
    pub background: Option<String>,
    pub mixed_background: bool,
    pub direct_background: bool,
    /// The family drawn (`Liberation Sans`); none where there are several.
    pub font: Option<String>,
    pub mixed_font: bool,
    /// Whether a font is set directly (not just by the style).
    pub direct_font: bool,
    /// The first paragraph's alignment: start, center, end or justify.
    pub align: Option<&'static str>,
}

impl crate::Editor {
    /// Switch `prop` on or off from `a` to `b`. Switching off removes the
    /// direct formatting; where the style itself sets the property, it is
    /// overridden ("normal").
    pub fn format(
        &mut self,
        a: crate::Pos,
        b: crate::Pos,
        prop: CharProp,
        on: bool,
        now: f64,
    ) -> crate::Outcome {
        let (a, b) = self.span(a, b);
        if a == b {
            return self.refuse("nothing selected");
        }
        let ranges = self.ranges(a, b);
        if ranges.is_empty() {
            return self.refuse(crate::LOCKED);
        }
        self.begin(crate::Kind::Format, b, now);
        for (_, pid, s, e) in &ranges {
            if on {
                for (k, v) in prop.marks(true) {
                    self.crdt.mark(pid, *s, *e, &k, Some(v));
                }
            } else {
                for k in prop.keys() {
                    self.crdt.mark(pid, *s, *e, &k, None);
                }
            }
        }
        self.crdt.commit();
        self.rederive_all(ranges.iter().map(|r| r.0));
        if !on && self.has(a, b, prop) {
            // The style sets it: override.
            for (_, pid, s, e) in &ranges {
                for (k, v) in prop.marks(false) {
                    self.crdt.mark(pid, *s, *e, &k, Some(v));
                }
            }
            self.crdt.commit();
            self.rederive_all(ranges.iter().map(|r| r.0));
        }
        let hint = if a.0 == b.0 {
            self.hint(a.0)
        } else {
            skriv_layout::EditHint::Full
        };
        self.finish(hint, false, b)
    }

    /// Type `text` at `at` with `prop` set as given: formatting chosen at a
    /// caret applies to what is typed next.
    pub fn insert_formatted(
        &mut self,
        at: crate::Pos,
        text: &str,
        props: &[CharSet],
        now: f64,
    ) -> crate::Outcome {
        if props.is_empty() || text.contains('\n') {
            return self.insert(at, text, now);
        }
        let clean: String = text
            .chars()
            .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
            .collect::<String>()
            .replace("\r\n", "\n");
        if clean.is_empty() {
            return self.refuse("nothing to insert");
        }
        if clean.contains('\n') {
            return self.paste(at, &clean, now);
        }
        let Some((pid, map)) = self.para_at(at.0) else {
            return self.refuse(crate::LOCKED);
        };
        self.begin(crate::Kind::Type, at, now);
        let pos = map.to_pos(
            at.1.min(self.para_len(at.0)),
            true,
            skriv_layout::input::Snap::After,
        );
        let took = self.put_text(&pid, pos, &clean);
        if took == 0 {
            return self.refuse_begun("the document refused the insertion");
        }
        self.textify(&pid);
        let (s, e) = (pos, pos + took);
        for set in props {
            match set {
                CharSet::Flag(prop, on) => {
                    let marks = prop.marks(*on);
                    for (k, v) in &marks {
                        self.crdt.mark(&pid, s, e, k, Some(v));
                    }
                    // What the text around passed on and these don't set.
                    for k in prop.keys() {
                        if !marks.iter().any(|(m, _)| *m == k) {
                            self.crdt.mark(&pid, s, e, &k, None);
                        }
                    }
                }
                CharSet::Value(prop, v) => {
                    let v = v.as_deref().and_then(|v| prop.parse(v));
                    for k in prop.keys() {
                        self.crdt.mark(&pid, s, e, &k, v.as_deref());
                    }
                }
            }
        }
        self.crdt.commit();
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(e));
        self.finish(self.hint(at.0), false, caret)
    }

    /// Whether every character from `a` to `b` has `prop` (with `a == b`,
    /// the character before the caret, or after it at a paragraph's start).
    pub fn has(&self, a: crate::Pos, b: crate::Pos, prop: CharProp) -> bool {
        let (a, b) = self.span(a, b);
        let paras = self.input.all_paras();
        let test = |s: &skriv_layout::input::Span| match prop {
            CharProp::Bold => s.bold,
            CharProp::Italic => s.italic,
            CharProp::Underline => s.underline,
            CharProp::Strike => s.strike,
            CharProp::Superscript => {
                matches!(s.script, skriv_layout::input::Script::Shift { raise, .. } if raise > 0.0)
            }
            CharProp::Subscript => {
                matches!(s.script, skriv_layout::input::Script::Shift { raise, .. } if raise < 0.0)
            }
        };
        if a == b {
            let Some(p) = paras.get(a.0) else {
                return false;
            };
            let at = if a.1 > 0 { a.1 - 1 } else { 0 };
            return p
                .spans
                .iter()
                .find(|s| s.range.contains(&at))
                .or(p.spans.last())
                .is_some_and(test);
        }
        let mut any = false;
        for f in a.0..=b.0 {
            let Some(p) = paras.get(f) else { continue };
            let lo = if f == a.0 { a.1 } else { 0 };
            let hi = if f == b.0 { b.1 } else { usize::MAX };
            for s in &p.spans {
                if s.range.end > lo && s.range.start < hi && !s.range.is_empty() {
                    any = true;
                    if !test(s) {
                        return false;
                    }
                }
            }
        }
        any
    }

    /// Set a font size ("14pt" from `value` 14) or colour from `a` to `b`;
    /// `None` removes the direct formatting (the style's value shows).
    pub fn format_value(
        &mut self,
        a: crate::Pos,
        b: crate::Pos,
        prop: ValueProp,
        value: Option<&str>,
        now: f64,
    ) -> crate::Outcome {
        let (a, b) = self.span(a, b);
        if a == b {
            return self.refuse("nothing selected");
        }
        let v = match value {
            Some(v) => match prop.parse(v) {
                Some(v) => Some(v),
                None => return self.refuse("not a valid value"),
            },
            None => None,
        };
        let ranges = self.ranges(a, b);
        if ranges.is_empty() {
            return self.refuse(crate::LOCKED);
        }
        self.begin(crate::Kind::Format, b, now);
        for (_, pid, s, e) in &ranges {
            for k in prop.keys() {
                self.crdt.mark(pid, *s, *e, &k, v.as_deref());
            }
        }
        self.crdt.commit();
        self.rederive_all(ranges.iter().map(|r| r.0));
        let hint = if a.0 == b.0 {
            self.hint(a.0)
        } else {
            skriv_layout::EditHint::Full
        };
        self.finish(hint, false, b)
    }

    /// Align paragraphs `a` to `b`: `start`, `center`, `end` or `justify`.
    pub fn set_align(&mut self, a: usize, b: usize, align: &str, now: f64) -> crate::Outcome {
        let (a, b) = self.rows(a, b);
        if !ALIGNS.contains(&align) {
            return self.refuse("no such alignment");
        }
        let region = self.region(a);
        let ids: Vec<(usize, String)> = (a..=b)
            .filter(|f| self.region(*f) == region)
            .filter_map(|f| self.para_at(f).map(|(id, _)| (f, id)))
            .collect();
        if ids.is_empty() {
            return self.refuse(crate::LOCKED);
        }
        self.begin(crate::Kind::Format, (a, 0), now);
        for (_, id) in &ids {
            self.crdt.set_para_prop(id, ALIGN_KEY, Some(align));
        }
        self.crdt.commit();
        self.rederive_all(ids.iter().map(|r| r.0));
        let hint = if a == b {
            self.hint(a)
        } else {
            skriv_layout::EditHint::Full
        };
        let caret = self.caret;
        self.finish(hint, false, caret)
    }

    /// The formatting from `a` to `b` (at a caret: before it), for the UI.
    pub fn char_values(&self, a: crate::Pos, b: crate::Pos) -> CharValues {
        let (a, b) = self.span(a, b);
        let mut v = CharValues::default();
        // Single-paragraph caret or selection avoids allocating `all_paras()`.
        let mut spans: Vec<&skriv_layout::input::Span> = Vec::new();
        let first_align: Option<skriv_layout::input::Align>;
        if a.0 == b.0 {
            let p = self.input.para_at_flat(a.0);
            first_align = p.map(|p| p.style.align);
            if let Some(p) = p {
                if a == b {
                    let at = a.1.saturating_sub(1);
                    spans.extend(
                        p.spans
                            .iter()
                            .find(|s| s.range.contains(&at))
                            .or(p.spans.last()),
                    );
                } else {
                    spans.extend(p.spans.iter().filter(|s| {
                        s.range.end > a.1 && s.range.start < b.1 && !s.range.is_empty()
                    }));
                }
            }
        } else {
            let paras = self.input.all_paras();
            first_align = paras.get(a.0).map(|p| p.style.align);
            for f in a.0..=b.0 {
                let Some(p) = paras.get(f) else { continue };
                let lo = if f == a.0 { a.1 } else { 0 };
                let hi = if f == b.0 { b.1 } else { usize::MAX };
                spans.extend(
                    p.spans
                        .iter()
                        .filter(|s| s.range.end > lo && s.range.start < hi && !s.range.is_empty()),
                );
            }
        }
        if let Some(first) = spans.first() {
            v.bold = true;
            v.italic = true;
            v.underline = true;
            v.strike = true;
            v.superscript = true;
            v.subscript = true;
            v.size = Some(first.size);
            v.color = first.color.clone();
            v.background = first.background.clone();
            v.font = Some(first.font.clone());
            for s in &spans {
                v.bold &= s.bold;
                v.italic &= s.italic;
                v.underline &= s.underline;
                v.strike &= s.strike;
                v.superscript &= matches!(
                    s.script,
                    skriv_layout::input::Script::Shift { raise, .. } if raise > 0.0
                );
                v.subscript &= matches!(
                    s.script,
                    skriv_layout::input::Script::Shift { raise, .. } if raise < 0.0
                );
                v.mixed_size |= s.size != first.size;
                v.mixed_color |= s.color != first.color;
                v.mixed_background |= s.background != first.background;
                v.mixed_font |= s.font != first.font;
            }
            if v.mixed_size {
                v.size = None;
            }
            if v.mixed_color {
                v.color = None;
            }
            if v.mixed_background {
                v.background = None;
            }
            if v.mixed_font {
                v.font = None;
            }
        }
        let direct = self.has_direct(
            a,
            b,
            [
                &ValueProp::Size.keys()[0],
                &ValueProp::Color.keys()[0],
                &ValueProp::Background.keys()[0],
                &ValueProp::Font.keys()[0],
            ],
        );
        [
            v.direct_size,
            v.direct_color,
            v.direct_background,
            v.direct_font,
        ] = direct;
        v.align = first_align.map(|al| match al {
            skriv_layout::input::Align::Start => "start",
            skriv_layout::input::Align::Center => "center",
            skriv_layout::input::Align::End => "end",
            skriv_layout::input::Align::Justify => "justify",
        });
        v
    }

    /// Whether any character from `a` to `b` (at a caret: the one before
    /// it) has the direct mark `key`.
    fn has_direct<const N: usize>(
        &self,
        a: crate::Pos,
        b: crate::Pos,
        keys: [&str; N],
    ) -> [bool; N] {
        let (a, b) = if a == b {
            let lo = a.1.saturating_sub(1);
            ((a.0, lo), (a.0, (lo + 1).min(self.para_len(a.0))))
        } else {
            (a, b)
        };
        // Each paragraph is read once for all the keys, and no more once
        // they all have been found.
        let mut found = [false; N];
        for (_, pid, s, e) in self.ranges(a, b) {
            if found.iter().all(|f| *f) {
                break;
            }
            let Some(p) = self.crdt.para(&pid) else {
                continue;
            };
            let mut at = 0;
            for r in &p.runs {
                let (rs, re) = (at, at + r.text.chars().count());
                at = re;
                if rs < e && re > s {
                    for (f, key) in found.iter_mut().zip(keys) {
                        *f |= r.marks.contains_key(key);
                    }
                }
            }
        }
        found
    }

    /// The style of paragraph `flat`, and its direct formatting.
    pub fn para_style(&self, flat: usize) -> ParaStyle {
        let Some(p) = self.para_at(flat).and_then(|(id, _)| self.crdt.para(&id)) else {
            return ParaStyle::default();
        };
        let name = style_of(&p.props).map(str::to_owned);
        ParaStyle {
            display: name
                .as_deref()
                .map(|n| display(&self.styles, n))
                .unwrap_or_default(),
            name,
            direct: direct(&p),
        }
    }

    /// Every named paragraph style, for the style menu.
    pub fn styles(&self) -> Vec<StyleInfo> {
        styles(&self.styles)
    }

    /// Give paragraphs `a` to `b` the named style `name`. Their direct
    /// formatting stays; headings follow the style's outline level.
    pub fn set_style(&mut self, a: usize, b: usize, name: &str, now: f64) -> crate::Outcome {
        let (a, b) = self.rows(a, b);
        if !self.is_known_style(name) {
            return self.refuse("no such style");
        }
        let region = self.region(a);
        let ids: Vec<String> = (a..=b)
            .filter(|f| self.region(*f) == region)
            .filter_map(|f| self.para_at(f).map(|(id, _)| id))
            .collect();
        if ids.is_empty() {
            return self.refuse(crate::LOCKED);
        }
        self.ensure_standard_style(name);
        self.begin(crate::Kind::Format, (a, 0), now);
        for id in &ids {
            self.apply_style(id, name);
        }
        let hint = self.sync();
        let caret = self.caret;
        self.finish(hint, true, caret)
    }

    pub(crate) fn apply_style(&mut self, id: &str, name: &str) {
        self.crdt.set_para_prop(id, "@style", Some(name));
        match outline_level(&self.styles, name) {
            Some(level) => {
                self.crdt.set_para_prop(id, "@h", Some("1"));
                self.crdt
                    .set_para_prop(id, "text:outline-level", Some(&level.to_string()));
            }
            None => {
                self.crdt.set_para_prop(id, "@h", None);
                self.crdt.set_para_prop(id, "text:outline-level", None);
            }
        }
    }

    /// For a range: each editable paragraph's flat index, ID and CRDT range.
    pub(crate) fn ranges(
        &self,
        a: crate::Pos,
        b: crate::Pos,
    ) -> Vec<(usize, String, usize, usize)> {
        let region = self.region(a.0);
        (a.0..=b.0)
            .filter_map(|f| {
                if self.region(f) != region {
                    return None;
                }
                let (id, map) = self.para_at(f)?;
                let lo = if f == a.0 { a.1 } else { 0 };
                let hi = if f == b.0 { b.1 } else { self.para_len(f) };
                let s = map.to_pos(lo, true, skriv_layout::input::Snap::Before);
                let e = map.to_pos(hi, false, skriv_layout::input::Snap::After);
                (e > s).then_some((f, id, s, e))
            })
            .collect()
    }
}
