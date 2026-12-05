// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Formatting properties, as one neutral set read from either side: a
//! WordprocessingML `w:rPr`/`w:pPr` on one, ODF `style:*-properties`
//! attributes on the other. The reader fills them from OOXML and writes
//! ODF attributes; the writer does the reverse, so a property mapped here
//! round-trips by construction.

use crate::dom::{Node, Out};

// ------------------------------------------------------------------ units

/// Twips (1/20 pt) as an ODF length in cm, trimmed.
pub fn tw_to_len(tw: i64) -> String {
    let cm = tw as f64 * 2.54 / 1440.0;
    let mut s = format!("{cm:.4}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" {
        s = "0".into();
    }
    format!("{s}cm")
}

/// An ODF length in points.
pub fn len_to_pt(v: &str) -> Option<f64> {
    let v = v.trim();
    let split = v
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(v.len());
    let (num, unit) = v.split_at(split);
    let n: f64 = num.trim().parse().ok()?;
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

/// An ODF length in twips.
pub fn len_to_tw(v: &str) -> Option<i64> {
    len_to_pt(v).map(|pt| (pt * 20.0).round() as i64)
}

pub fn pt_str(pt: f64) -> String {
    let mut s = format!("{pt:.2}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    format!("{s}pt")
}

pub fn emu_to_len(emu: i64) -> String {
    let cm = emu as f64 / 360_000.0;
    // Six decimals keep every EMU (one is 0.0000028 cm).
    let mut s = format!("{cm:.6}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    format!("{s}cm")
}

pub fn len_to_emu(v: &str) -> Option<i64> {
    len_to_pt(v).map(|pt| (pt * 12700.0).round() as i64)
}

// ------------------------------------------------------------------- runs

const HIGHLIGHTS: &[(&str, &str)] = &[
    ("yellow", "FFFF00"),
    ("green", "00FF00"),
    ("cyan", "00FFFF"),
    ("magenta", "FF00FF"),
    ("blue", "0000FF"),
    ("red", "FF0000"),
    ("darkBlue", "000080"),
    ("darkCyan", "008080"),
    ("darkGreen", "008000"),
    ("darkMagenta", "800080"),
    ("darkRed", "800000"),
    ("darkYellow", "808000"),
    ("darkGray", "808080"),
    ("lightGray", "C0C0C0"),
    ("black", "000000"),
    ("white", "FFFFFF"),
];

/// (w:u value, ODF underline style, ODF underline type)
const UNDERLINES: &[(&str, &str, &str)] = &[
    ("single", "solid", "single"),
    ("double", "solid", "double"),
    ("dotted", "dotted", "single"),
    ("dash", "dash", "single"),
    ("dashLong", "long-dash", "single"),
    ("dotDash", "dot-dash", "single"),
    ("dotDotDash", "dot-dot-dash", "single"),
    ("wave", "wave", "single"),
];

fn hex6(v: &str) -> Option<String> {
    let v = v.trim().trim_start_matches('#');
    (v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit())).then(|| v.to_ascii_uppercase())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunProps {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// A `w:u` value; "none" turns an inherited underline off.
    pub underline: Option<String>,
    pub strike: Option<bool>,
    pub dstrike: Option<bool>,
    pub caps: Option<bool>,
    pub small_caps: Option<bool>,
    pub vanish: Option<bool>,
    /// Half-points.
    pub size: Option<u32>,
    /// `RRGGBB`, or "auto".
    pub color: Option<String>,
    pub font: Option<String>,
    /// `RRGGBB` behind the text (a highlight or a shading).
    pub background: Option<String>,
    /// superscript, subscript or baseline.
    pub vert: Option<String>,
    pub lang: Option<String>,
    /// Character spacing, twips.
    pub spacing: Option<i32>,
}

impl RunProps {
    pub fn is_empty(&self) -> bool {
        *self == RunProps::default()
    }

    /// Read a `w:rPr`. The style reference is not part of it.
    pub fn from_xml(n: &Node) -> RunProps {
        let mut p = RunProps {
            bold: n.flag("w:b"),
            italic: n.flag("w:i"),
            strike: n.flag("w:strike"),
            dstrike: n.flag("w:dstrike"),
            caps: n.flag("w:caps"),
            small_caps: n.flag("w:smallCaps"),
            vanish: n.flag("w:vanish"),
            ..RunProps::default()
        };
        if let Some(u) = n.child("w:u") {
            p.underline = Some(u.val().unwrap_or("single").to_owned());
        }
        p.size = n
            .child("w:sz")
            .and_then(|c| c.int("w:val"))
            .map(|v| v.max(0) as u32);
        if let Some(c) = n.child("w:color").and_then(Node::val) {
            p.color = if c.eq_ignore_ascii_case("auto") {
                Some("auto".into())
            } else {
                hex6(c)
            };
        }
        if let Some(f) = n.child("w:rFonts") {
            p.font = f
                .attr("w:ascii")
                .or_else(|| f.attr("w:hAnsi"))
                .or_else(|| f.attr("w:cs"))
                .or_else(|| f.attr("w:eastAsia"))
                .map(str::to_owned);
        }
        if let Some(h) = n.child_val("w:highlight") {
            p.background = if h == "none" {
                Some("none".into())
            } else {
                HIGHLIGHTS
                    .iter()
                    .find(|(k, _)| *k == h)
                    .map(|(_, v)| (*v).to_owned())
            };
        } else if let Some(s) = n.child("w:shd")
            && s.attr("w:val") != Some("nil")
        {
            if let Some(f) = s.attr("w:fill").and_then(hex6) {
                p.background = Some(f);
            } else if s.attr("w:fill") == Some("auto") && s.attr("w:val") == Some("clear") {
                p.background = Some("none".into());
            }
        }
        p.vert = n.child_val("w:vertAlign").map(str::to_owned);
        p.lang = n
            .child("w:lang")
            .and_then(|l| l.attr("w:val"))
            .map(str::to_owned);
        p.spacing = n
            .child("w:spacing")
            .and_then(|c| c.int("w:val"))
            .map(|v| v as i32);
        p
    }

    /// `over` wins where it has a value.
    pub fn merge(&mut self, over: &RunProps) {
        macro_rules! m {
            ($($f:ident),*) => {$(if over.$f.is_some() { self.$f = over.$f.clone(); })*};
        }
        m!(
            bold, italic, underline, strike, dstrike, caps, small_caps, vanish, size, color, font,
            background, vert, lang, spacing
        );
    }

    /// ODF `style:text-properties` attributes, in a stable order.
    pub fn to_odf(&self) -> Vec<(String, String)> {
        let mut a: Vec<(String, String)> = Vec::new();
        let mut put = |k: &str, v: String| a.push((k.to_owned(), v));
        if let Some(f) = &self.font {
            put("style:font-name", f.clone());
            put("fo:font-family", f.clone());
        }
        if let Some(s) = self.size {
            put("fo:font-size", pt_str(f64::from(s) / 2.0));
        }
        if let Some(b) = self.bold {
            put("fo:font-weight", if b { "bold" } else { "normal" }.into());
        }
        if let Some(b) = self.italic {
            put("fo:font-style", if b { "italic" } else { "normal" }.into());
        }
        if let Some(u) = &self.underline {
            if u == "none" {
                put("style:text-underline-style", "none".into());
            } else {
                let (s, t) = UNDERLINES
                    .iter()
                    .find(|(w, _, _)| w == u)
                    .map_or(("solid", "single"), |(_, s, t)| (s, t));
                put("style:text-underline-style", s.into());
                put("style:text-underline-type", t.into());
                put("style:text-underline-width", "auto".into());
                put("style:text-underline-color", "font-color".into());
            }
        }
        if let Some(true) = self.dstrike {
            put("style:text-line-through-style", "solid".into());
            put("style:text-line-through-type", "double".into());
        } else if let Some(s) = self.strike {
            put(
                "style:text-line-through-style",
                if s { "solid" } else { "none" }.into(),
            );
            if s {
                put("style:text-line-through-type", "single".into());
            }
        }
        if let Some(c) = &self.color {
            if c == "auto" {
                put("style:use-window-font-color", "true".into());
            } else {
                put("fo:color", format!("#{}", c.to_ascii_lowercase()));
            }
        }
        if let Some(b) = &self.background {
            put(
                "fo:background-color",
                if b == "none" {
                    "transparent".into()
                } else {
                    format!("#{}", b.to_ascii_lowercase())
                },
            );
        }
        if let Some(v) = &self.vert {
            put(
                "style:text-position",
                match v.as_str() {
                    "superscript" => "super 58%",
                    "subscript" => "sub 58%",
                    _ => "0% 100%",
                }
                .into(),
            );
        }
        if let Some(c) = self.caps {
            put(
                "fo:text-transform",
                if c { "uppercase" } else { "none" }.into(),
            );
        }
        if let Some(c) = self.small_caps {
            put(
                "fo:font-variant",
                if c { "small-caps" } else { "normal" }.into(),
            );
        }
        if let Some(v) = self.vanish {
            put("text:display", if v { "none" } else { "true" }.into());
        }
        if let Some(l) = &self.lang {
            let (lang, country) = l.split_once('-').unwrap_or((l.as_str(), ""));
            put("fo:language", lang.to_owned());
            if !country.is_empty() {
                put("fo:country", country.to_owned());
            }
        }
        if let Some(s) = self.spacing {
            put("fo:letter-spacing", tw_to_len(i64::from(s)));
        }
        a
    }

    /// Read ODF text properties; `get` looks an attribute up by name.
    #[allow(clippy::field_reassign_with_default)]
    pub fn from_odf<'a>(get: &dyn Fn(&str) -> Option<&'a str>) -> RunProps {
        let mut p = RunProps::default();
        p.font = get("style:font-name")
            .or_else(|| get("fo:font-family"))
            .map(|f| f.trim_matches('\'').trim_matches('"').to_owned());
        p.size = get("fo:font-size")
            .and_then(len_to_pt)
            .map(|pt| (pt * 2.0).round() as u32);
        p.bold =
            get("fo:font-weight").map(|w| w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600));
        p.italic = get("fo:font-style").map(|s| s == "italic" || s == "oblique");
        if let Some(s) = get("style:text-underline-style") {
            p.underline = Some(if s == "none" {
                "none".into()
            } else {
                let t = get("style:text-underline-type").unwrap_or("single");
                UNDERLINES
                    .iter()
                    .find(|(_, st, ty)| *st == s && *ty == t)
                    .or_else(|| UNDERLINES.iter().find(|(_, st, _)| *st == s))
                    .map_or("single", |(w, _, _)| w)
                    .to_owned()
            });
        }
        if let Some(s) = get("style:text-line-through-style") {
            if s == "none" {
                p.strike = Some(false);
            } else if get("style:text-line-through-type") == Some("double") {
                p.dstrike = Some(true);
            } else {
                p.strike = Some(true);
            }
        }
        if let Some(c) = get("fo:color") {
            p.color = hex6(c);
        } else if get("style:use-window-font-color") == Some("true") {
            p.color = Some("auto".into());
        }
        if let Some(b) = get("fo:background-color") {
            p.background = if b == "transparent" {
                Some("none".into())
            } else {
                hex6(b)
            };
        }
        if let Some(t) = get("style:text-position") {
            let first = t.split_whitespace().next().unwrap_or("");
            p.vert = Some(match first {
                "super" => "superscript".into(),
                "sub" => "subscript".into(),
                v if v.starts_with('-') => "subscript".into(),
                v if v
                    .trim_end_matches('%')
                    .parse::<f64>()
                    .is_ok_and(|n| n > 0.0) =>
                {
                    "superscript".into()
                }
                _ => "baseline".into(),
            });
        }
        p.caps = get("fo:text-transform").map(|t| t == "uppercase");
        p.small_caps = get("fo:font-variant").map(|t| t == "small-caps");
        p.vanish = get("text:display").map(|t| t == "none");
        if let Some(l) = get("fo:language") {
            p.lang = Some(match get("fo:country") {
                Some(c) if c != "none" => format!("{l}-{c}"),
                _ => l.to_owned(),
            });
        }
        p.spacing = get("fo:letter-spacing")
            .and_then(len_to_tw)
            .map(|v| v as i32);
        p
    }

    /// The `w:rPr` children in schema order (ECMA-376 17.3.2).
    pub fn write_children(&self, rstyle: Option<&str>, o: &mut Out) {
        if let Some(s) = rstyle {
            o.empty("w:rStyle", &[("w:val", s)]);
        }
        if let Some(f) = &self.font {
            o.empty(
                "w:rFonts",
                &[
                    ("w:ascii", f),
                    ("w:hAnsi", f),
                    ("w:eastAsia", f),
                    ("w:cs", f),
                ],
            );
        }
        let onoff = |o: &mut Out, name: &str, v: Option<bool>| match v {
            Some(true) => o.empty(name, &[]),
            Some(false) => o.empty(name, &[("w:val", "0")]),
            None => {}
        };
        onoff(o, "w:b", self.bold);
        if self.bold.is_some() {
            onoff(o, "w:bCs", self.bold);
        }
        onoff(o, "w:i", self.italic);
        if self.italic.is_some() {
            onoff(o, "w:iCs", self.italic);
        }
        onoff(o, "w:caps", self.caps);
        onoff(o, "w:smallCaps", self.small_caps);
        onoff(o, "w:strike", self.strike);
        onoff(o, "w:dstrike", self.dstrike);
        onoff(o, "w:vanish", self.vanish);
        if let Some(c) = &self.color {
            o.empty("w:color", &[("w:val", c)]);
        }
        if let Some(s) = self.spacing {
            o.empty("w:spacing", &[("w:val", &s.to_string())]);
        }
        if let Some(s) = self.size {
            let v = s.to_string();
            o.empty("w:sz", &[("w:val", &v)]);
            o.empty("w:szCs", &[("w:val", &v)]);
        }
        let mut shade = None;
        if let Some(b) = &self.background {
            if b == "none" {
                o.empty("w:highlight", &[("w:val", "none")]);
            } else if let Some((name, _)) = HIGHLIGHTS.iter().find(|(_, h)| h == b) {
                o.empty("w:highlight", &[("w:val", name)]);
            } else {
                shade = Some(b.clone());
            }
        }
        if let Some(u) = &self.underline {
            o.empty("w:u", &[("w:val", u)]);
        }
        if let Some(f) = shade {
            o.empty(
                "w:shd",
                &[("w:val", "clear"), ("w:color", "auto"), ("w:fill", &f)],
            );
        }
        if let Some(v) = &self.vert {
            o.empty("w:vertAlign", &[("w:val", v)]);
        }
        if let Some(l) = &self.lang {
            o.empty("w:lang", &[("w:val", l)]);
        }
    }
}

// ------------------------------------------------------------- paragraphs

#[derive(Clone, Debug, PartialEq)]
pub struct Border {
    /// `w:val`: single, double, dotted, dashed, none, ...
    pub val: String,
    /// Eighths of a point.
    pub sz: u32,
    /// Points of space between the border and the text.
    pub space: u32,
    /// `RRGGBB` or "auto".
    pub color: String,
}

impl Border {
    pub fn from_xml(n: &Node) -> Border {
        Border {
            val: n.val().unwrap_or("single").to_owned(),
            sz: n.int("w:sz").map_or(4, |v| v.max(0) as u32),
            space: n.int("w:space").map_or(0, |v| v.max(0) as u32),
            color: n
                .attr("w:color")
                .and_then(hex6)
                .unwrap_or_else(|| "auto".into()),
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self.val.as_str(), "none" | "nil")
    }

    /// `0.5pt solid #000000`, ODF's border shorthand.
    pub fn to_odf(&self) -> String {
        if self.is_none() {
            return "none".into();
        }
        let style = match self.val.as_str() {
            "double" => "double",
            "dotted" => "dotted",
            "dashed" | "dashSmallGap" => "dashed",
            _ => "solid",
        };
        let pt = f64::from(self.sz.max(2)) / 8.0;
        let color = if self.color == "auto" {
            "#000000".to_owned()
        } else {
            format!("#{}", self.color.to_ascii_lowercase())
        };
        format!("{} {style} {color}", pt_str(pt))
    }

    pub fn from_odf(v: &str) -> Option<Border> {
        let v = v.trim();
        if v.is_empty() {
            return None;
        }
        if v == "none" || v == "hidden" {
            return Some(Border {
                val: "none".into(),
                sz: 0,
                space: 0,
                color: "auto".into(),
            });
        }
        let mut width = 0.5;
        let mut style = "single";
        let mut color = "auto".to_owned();
        for part in v.split_whitespace() {
            if let Some(pt) = len_to_pt(part) {
                width = pt;
            } else if let Some(c) = hex6(part) {
                color = c;
            } else {
                style = match part {
                    "double" => "double",
                    "dotted" => "dotted",
                    "dashed" => "dashed",
                    _ => "single",
                };
            }
        }
        Some(Border {
            val: style.into(),
            sz: ((width * 8.0).round() as u32).clamp(2, 96),
            space: 0,
            color: if color == "000000" {
                "auto".into()
            } else {
                color
            },
        })
    }

    pub fn write(&self, name: &str, o: &mut Out) {
        let (sz, space) = (self.sz.to_string(), self.space.to_string());
        if self.is_none() {
            o.empty(name, &[("w:val", "nil")]);
        } else {
            o.empty(
                name,
                &[
                    ("w:val", &self.val),
                    ("w:sz", &sz),
                    ("w:space", &space),
                    ("w:color", &self.color),
                ],
            );
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub pos: i32,
    /// left, center, right, decimal
    pub val: String,
    pub leader: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParaProps {
    /// left, center, right, both
    pub jc: Option<String>,
    pub ind_left: Option<i32>,
    pub ind_right: Option<i32>,
    /// Twips: positive is a first-line indent, negative a hanging one.
    pub ind_first: Option<i32>,
    pub before: Option<i32>,
    pub after: Option<i32>,
    /// `w:line` and `w:lineRule` (auto, atLeast, exact).
    pub line: Option<(i32, String)>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub page_break_before: Option<bool>,
    pub widow: Option<bool>,
    pub background: Option<String>,
    /// top, left, bottom, right.
    pub borders: [Option<Border>; 4],
    pub tabs: Vec<Tab>,
    /// Zero-based outline level (`w:outlineLvl`), 9 and above is body text.
    pub outline: Option<u8>,
    /// `w:numPr`: list id and level; id 0 is "no list".
    pub num: Option<(i64, Option<u8>)>,
    pub contextual: Option<bool>,
}

impl ParaProps {
    pub fn from_xml(n: &Node) -> ParaProps {
        let mut p = ParaProps {
            keep_next: n.flag("w:keepNext"),
            keep_lines: n.flag("w:keepLines"),
            page_break_before: n.flag("w:pageBreakBefore"),
            widow: n.flag("w:widowControl"),
            contextual: n.flag("w:contextualSpacing"),
            ..ParaProps::default()
        };
        p.jc = n.child_val("w:jc").map(|j| {
            match j {
                "center" => "center",
                "right" | "end" => "right",
                "both" | "distribute" | "thaiDistribute" | "justify" => "both",
                _ => "left",
            }
            .to_owned()
        });
        if let Some(i) = n.child("w:ind") {
            p.ind_left = i
                .int("w:left")
                .or_else(|| i.int("w:start"))
                .map(|v| v as i32);
            p.ind_right = i
                .int("w:right")
                .or_else(|| i.int("w:end"))
                .map(|v| v as i32);
            if let Some(h) = i.int("w:hanging") {
                p.ind_first = Some(-(h as i32));
            } else if let Some(f) = i.int("w:firstLine") {
                p.ind_first = Some(f as i32);
            }
        }
        if let Some(s) = n.child("w:spacing") {
            p.before = s.int("w:before").map(|v| v as i32);
            p.after = s.int("w:after").map(|v| v as i32);
            if let Some(l) = s.int("w:line") {
                p.line = Some((l as i32, s.attr("w:lineRule").unwrap_or("auto").to_owned()));
            }
        }
        if let Some(sh) = n.child("w:shd")
            && let Some(f) = sh.attr("w:fill").and_then(hex6)
        {
            p.background = Some(f);
        }
        if let Some(b) = n.child("w:pBdr") {
            for (i, name) in ["w:top", "w:left", "w:bottom", "w:right"]
                .iter()
                .enumerate()
            {
                p.borders[i] = b.child(name).map(Border::from_xml);
            }
        }
        if let Some(t) = n.child("w:tabs") {
            for tab in t.children_named("w:tab") {
                let val = match tab.val() {
                    Some("clear") | Some("bar") | None => continue,
                    Some("center") => "center",
                    Some("right") | Some("end") => "right",
                    Some("decimal") => "decimal",
                    _ => "left",
                };
                let Some(pos) = tab.int("w:pos") else {
                    continue;
                };
                p.tabs.push(Tab {
                    pos: pos as i32,
                    val: val.to_owned(),
                    leader: tab
                        .attr("w:leader")
                        .filter(|l| *l != "none")
                        .map(str::to_owned),
                });
            }
        }
        p.outline = n
            .child("w:outlineLvl")
            .and_then(|c| c.int("w:val"))
            .map(|v| v as u8);
        if let Some(np) = n.child("w:numPr") {
            let id = np.child("w:numId").and_then(|c| c.int("w:val"));
            let lvl = np
                .child("w:ilvl")
                .and_then(|c| c.int("w:val"))
                .map(|v| v.clamp(0, 8) as u8);
            if let Some(id) = id {
                p.num = Some((id, lvl));
            } else if lvl.is_some() {
                p.num = Some((-1, lvl));
            }
        }
        p
    }

    pub fn merge(&mut self, over: &ParaProps) {
        macro_rules! m {
            ($($f:ident),*) => {$(if over.$f.is_some() { self.$f = over.$f.clone(); })*};
        }
        m!(
            jc,
            ind_left,
            ind_right,
            ind_first,
            before,
            after,
            line,
            keep_next,
            keep_lines,
            page_break_before,
            widow,
            background,
            outline,
            num,
            contextual
        );
        for i in 0..4 {
            if over.borders[i].is_some() {
                self.borders[i] = over.borders[i].clone();
            }
        }
        if !over.tabs.is_empty() {
            self.tabs = over.tabs.clone();
        }
    }

    /// ODF `style:paragraph-properties` attributes and its child elements
    /// (tab stops), as text. Numbering and outline level are not here.
    pub fn to_odf(&self) -> (Vec<(String, String)>, Vec<String>) {
        let mut a: Vec<(String, String)> = Vec::new();
        let mut put = |k: &str, v: String| a.push((k.to_owned(), v));
        if let Some(j) = &self.jc {
            put(
                "fo:text-align",
                match j.as_str() {
                    "center" => "center",
                    "right" => "end",
                    "both" => "justify",
                    _ => "start",
                }
                .into(),
            );
        }
        if let Some(v) = self.ind_left {
            put("fo:margin-left", tw_to_len(i64::from(v)));
        }
        if let Some(v) = self.ind_right {
            put("fo:margin-right", tw_to_len(i64::from(v)));
        }
        if let Some(v) = self.ind_first {
            put("fo:text-indent", tw_to_len(i64::from(v)));
        }
        if let Some(v) = self.before {
            put("fo:margin-top", tw_to_len(i64::from(v)));
        }
        if let Some(v) = self.after {
            put("fo:margin-bottom", tw_to_len(i64::from(v)));
        }
        if let Some((v, rule)) = &self.line {
            match rule.as_str() {
                "atLeast" => put("style:line-height-at-least", tw_to_len(i64::from(*v))),
                "exact" => put("fo:line-height", tw_to_len(i64::from(*v))),
                _ => put(
                    "fo:line-height",
                    format!("{}%", (f64::from(*v) * 100.0 / 240.0).round() as i64),
                ),
            }
        }
        if let Some(b) = self.keep_next {
            put(
                "fo:keep-with-next",
                if b { "always" } else { "auto" }.into(),
            );
        }
        if let Some(b) = self.keep_lines {
            put("fo:keep-together", if b { "always" } else { "auto" }.into());
        }
        if let Some(b) = self.page_break_before {
            put("fo:break-before", if b { "page" } else { "auto" }.into());
        }
        if let Some(b) = self.widow {
            put("fo:widows", if b { "2" } else { "0" }.into());
            put("fo:orphans", if b { "2" } else { "0" }.into());
        }
        if let Some(b) = &self.background {
            put(
                "fo:background-color",
                format!("#{}", b.to_ascii_lowercase()),
            );
        }
        for (i, side) in ["top", "left", "bottom", "right"].iter().enumerate() {
            if let Some(b) = &self.borders[i] {
                put(&format!("fo:border-{side}"), b.to_odf());
                if b.space > 0 {
                    put(&format!("fo:padding-{side}"), pt_str(f64::from(b.space)));
                }
            }
        }
        if let Some(c) = self.contextual {
            put(
                "style:contextual-spacing",
                if c { "true" } else { "false" }.into(),
            );
        }
        let mut kids = Vec::new();
        if !self.tabs.is_empty() {
            let mut s = String::from("<style:tab-stops>");
            for t in &self.tabs {
                s.push_str(&format!(
                    "<style:tab-stop style:position=\"{}\"",
                    tw_to_len(i64::from(t.pos))
                ));
                if t.val != "left" {
                    s.push_str(&format!(" style:type=\"{}\"", t.val));
                }
                match t.leader.as_deref() {
                    Some("dot") | Some("middleDot") => {
                        s.push_str(" style:leader-style=\"dotted\" style:leader-text=\".\"")
                    }
                    Some("hyphen") => {
                        s.push_str(" style:leader-style=\"dashed\" style:leader-text=\"-\"")
                    }
                    Some("underscore") | Some("heavy") => {
                        s.push_str(" style:leader-style=\"solid\" style:leader-text=\"_\"")
                    }
                    _ => {}
                }
                s.push_str("/>");
            }
            s.push_str("</style:tab-stops>");
            kids.push(s);
        }
        (a, kids)
    }

    /// Read ODF paragraph properties; `tabs` is the raw `style:tab-stops`.
    #[allow(clippy::field_reassign_with_default)]
    pub fn from_odf<'a>(get: &dyn Fn(&str) -> Option<&'a str>, tabs: Option<&str>) -> ParaProps {
        let mut p = ParaProps::default();
        p.jc = get("fo:text-align").map(|a| {
            match a {
                "center" => "center",
                "end" | "right" => "right",
                "justify" => "both",
                _ => "left",
            }
            .to_owned()
        });
        let tw = |n: &str| get(n).and_then(len_to_tw).map(|v| v as i32);
        p.ind_left = tw("fo:margin-left");
        p.ind_right = tw("fo:margin-right");
        p.ind_first = tw("fo:text-indent");
        p.before = tw("fo:margin-top");
        p.after = tw("fo:margin-bottom");
        if let Some(v) = get("fo:line-height") {
            if let Some(pct) = v
                .strip_suffix('%')
                .and_then(|n| n.trim().parse::<f64>().ok())
            {
                p.line = Some(((pct * 240.0 / 100.0).round() as i32, "auto".into()));
            } else if let Some(t) = len_to_tw(v) {
                p.line = Some((t as i32, "exact".into()));
            }
        }
        if p.line.is_none()
            && let Some(t) = tw("style:line-height-at-least")
        {
            p.line = Some((t, "atLeast".into()));
        }
        p.keep_next = get("fo:keep-with-next").map(|v| v == "always");
        p.keep_lines = get("fo:keep-together").map(|v| v == "always");
        p.page_break_before = get("fo:break-before").map(|v| v == "page");
        p.widow = get("fo:widows").map(|v| v != "0");
        p.background = get("fo:background-color").and_then(hex6);
        for (i, side) in ["top", "left", "bottom", "right"].iter().enumerate() {
            let v = get(&format!("fo:border-{side}")).or_else(|| get("fo:border"));
            p.borders[i] = v.and_then(Border::from_odf).map(|mut b| {
                b.space = get(&format!("fo:padding-{side}"))
                    .or_else(|| get("fo:padding"))
                    .and_then(len_to_pt)
                    .map_or(0, |pt| pt.round().max(0.0) as u32);
                b
            });
        }
        p.contextual = get("style:contextual-spacing").map(|v| v == "true");
        if let Some(t) = tabs {
            for chunk in t.split("<style:tab-stop").skip(1) {
                let tag = chunk.split('>').next().unwrap_or("");
                let a = |k: &str| {
                    let key = format!("{k}=\"");
                    let s = tag.find(&key)? + key.len();
                    let e = tag[s..].find('"')?;
                    Some(&tag[s..s + e])
                };
                let Some(pos) = a("style:position").and_then(len_to_tw) else {
                    continue;
                };
                p.tabs.push(Tab {
                    pos: pos as i32,
                    val: match a("style:type") {
                        Some("center") => "center",
                        Some("right") => "right",
                        Some("char") => "decimal",
                        _ => "left",
                    }
                    .into(),
                    leader: match a("style:leader-text") {
                        Some(".") => Some("dot".into()),
                        Some("-") => Some("hyphen".into()),
                        Some("_") => Some("underscore".into()),
                        _ => None,
                    },
                });
            }
        }
        p
    }

    /// `w:pPr` children in schema order (ECMA-376 17.3.1.26), up to but not
    /// including `w:rPr` and `w:sectPr`, which the caller adds.
    pub fn write_children(&self, pstyle: Option<&str>, num: Option<(i64, u8)>, o: &mut Out) {
        if let Some(s) = pstyle {
            o.empty("w:pStyle", &[("w:val", s)]);
        }
        let onoff = |o: &mut Out, name: &str, v: Option<bool>| match v {
            Some(true) => o.empty(name, &[]),
            Some(false) => o.empty(name, &[("w:val", "0")]),
            None => {}
        };
        onoff(o, "w:keepNext", self.keep_next);
        onoff(o, "w:keepLines", self.keep_lines);
        onoff(o, "w:pageBreakBefore", self.page_break_before);
        onoff(o, "w:widowControl", self.widow);
        if let Some((id, lvl)) = num {
            o.start("w:numPr", &[]);
            o.empty("w:ilvl", &[("w:val", &lvl.to_string())]);
            o.empty("w:numId", &[("w:val", &id.to_string())]);
            o.end("w:numPr");
        }
        if self.borders.iter().any(Option::is_some) {
            o.start("w:pBdr", &[]);
            for (i, name) in ["w:top", "w:left", "w:bottom", "w:right"]
                .iter()
                .enumerate()
            {
                if let Some(b) = &self.borders[i] {
                    b.write(name, o);
                }
            }
            o.end("w:pBdr");
        }
        if let Some(b) = &self.background {
            o.empty(
                "w:shd",
                &[("w:val", "clear"), ("w:color", "auto"), ("w:fill", b)],
            );
        }
        if !self.tabs.is_empty() {
            o.start("w:tabs", &[]);
            for t in &self.tabs {
                let pos = t.pos.to_string();
                let mut at = vec![("w:val", t.val.as_str()), ("w:pos", pos.as_str())];
                if let Some(l) = &t.leader {
                    at.insert(1, ("w:leader", l.as_str()));
                }
                o.empty("w:tab", &at);
            }
            o.end("w:tabs");
        }
        if self.before.is_some() || self.after.is_some() || self.line.is_some() {
            let (b, a) = (
                self.before.map(|v| v.to_string()),
                self.after.map(|v| v.to_string()),
            );
            let mut at: Vec<(&str, &str)> = Vec::new();
            if let Some(b) = &b {
                at.push(("w:before", b));
            }
            if let Some(a) = &a {
                at.push(("w:after", a));
            }
            let l = self.line.as_ref().map(|(v, r)| (v.to_string(), r.clone()));
            if let Some((v, r)) = &l {
                at.push(("w:line", v));
                at.push(("w:lineRule", r));
            }
            o.empty("w:spacing", &at);
        }
        if self.ind_left.is_some() || self.ind_right.is_some() || self.ind_first.is_some() {
            let (l, r) = (
                self.ind_left.map(|v| v.to_string()),
                self.ind_right.map(|v| v.to_string()),
            );
            let mut at: Vec<(&str, &str)> = Vec::new();
            if let Some(l) = &l {
                at.push(("w:left", l));
            }
            if let Some(r) = &r {
                at.push(("w:right", r));
            }
            let f = self
                .ind_first
                .map(|v| (v < 0, v.unsigned_abs().to_string()));
            if let Some((hang, v)) = &f {
                at.push((if *hang { "w:hanging" } else { "w:firstLine" }, v));
            }
            o.empty("w:ind", &at);
        }
        onoff(o, "w:contextualSpacing", self.contextual);
        if let Some(j) = &self.jc {
            o.empty("w:jc", &[("w:val", j)]);
        }
        if let Some(l) = self.outline {
            o.empty("w:outlineLvl", &[("w:val", &l.to_string())]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom;

    #[test]
    fn units_round_trip() {
        for tw in [0, 1, 20, 240, 720, 1134, 11906, 16838, -360] {
            assert_eq!(len_to_tw(&tw_to_len(tw)), Some(tw), "{tw}");
        }
        for emu in [0, 9525, 360000, 5_486_400] {
            assert_eq!(len_to_emu(&emu_to_len(emu)), Some(emu), "{emu}");
        }
        assert_eq!(tw_to_len(1440), "2.54cm");
    }

    #[test]
    fn run_props_round_trip_through_odf() {
        let n = dom::parse(
            r#"<w:rPr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:rFonts w:ascii="Arial"/><w:b/><w:i w:val="0"/><w:u w:val="double"/><w:strike/>
            <w:color w:val="FF0000"/><w:sz w:val="26"/><w:shd w:val="clear" w:fill="ABCDEF"/>
            <w:vertAlign w:val="superscript"/><w:lang w:val="da-DK"/></w:rPr>"#,
        )
        .unwrap();
        let p = RunProps::from_xml(&n);
        assert_eq!(p.bold, Some(true));
        assert_eq!(p.italic, Some(false));
        assert_eq!(p.size, Some(26));
        let odf = p.to_odf();
        let get = |k: &str| odf.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let q = RunProps::from_odf(&get);
        assert_eq!(p, q);
    }

    #[test]
    fn para_props_round_trip_through_odf() {
        let n = dom::parse(
            r#"<w:pPr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:keepNext/><w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9000"/></w:tabs>
            <w:spacing w:before="120" w:after="240" w:line="276" w:lineRule="auto"/>
            <w:ind w:left="720" w:hanging="360"/><w:jc w:val="both"/></w:pPr>"#,
        )
        .unwrap();
        let p = ParaProps::from_xml(&n);
        let (a, kids) = p.to_odf();
        let get = |k: &str| a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let q = ParaProps::from_odf(&get, kids.first().map(String::as_str));
        assert_eq!(p, q);
    }
}
