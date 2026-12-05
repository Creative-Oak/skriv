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
