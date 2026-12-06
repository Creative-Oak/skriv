// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `word/numbering.xml`: abstract numberings and the numberings that point
//! at them, as ODF list styles (one per `w:num`, named `LN<numId>`).

use crate::dom::{self, Node};
use crate::props::{ParaProps, RunProps, tw_to_len};
use std::borrow::Cow;
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Level {
    pub ilvl: u8,
    pub start: i64,
    pub fmt: String,
    pub text: String,
    pub suff: String,
    pub ppr: ParaProps,
    pub rpr: RunProps,
    /// The paragraph style linked to this level (`w:pStyle`).
    pub pstyle: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct AbstractNum {
    pub id: i64,
    pub levels: Vec<Level>,
}

#[derive(Clone, Debug, Default)]
pub struct Num {
    pub id: i64,
    pub abstract_id: i64,
    /// `w:lvlOverride`: level, start override, replacement level.
    pub overrides: Vec<(u8, Option<i64>, Option<Level>)>,
}

#[derive(Clone, Debug, Default)]
pub struct Numbering {
    pub abstracts: Vec<AbstractNum>,
    pub nums: Vec<Num>,
    /// Positions in `abstracts` and `nums` by id (the first of a repeated
    /// id), and the numbering each paragraph style is linked to; built by
    /// `parse`.
    abstract_ix: HashMap<i64, usize>,
    num_ix: HashMap<i64, usize>,
    linked: HashMap<String, (i64, u8)>,
}

fn level_from(n: &Node) -> Level {
    Level {
        ilvl: n.int("w:ilvl").map_or(0, |v| v.clamp(0, 8) as u8),
        start: n.child("w:start").and_then(|c| c.int("w:val")).unwrap_or(1),
        fmt: n.child_val("w:numFmt").unwrap_or("decimal").to_owned(),
        text: n.child_val("w:lvlText").unwrap_or("").to_owned(),
        suff: n.child_val("w:suff").unwrap_or("tab").to_owned(),
        ppr: n
            .child("w:pPr")
            .map(ParaProps::from_xml)
            .unwrap_or_default(),
        rpr: n.child("w:rPr").map(RunProps::from_xml).unwrap_or_default(),
        pstyle: n.child_val("w:pStyle").map(str::to_owned),
    }
}

impl Numbering {
    pub fn parse(root: &Node) -> Numbering {
        let mut out = Numbering::default();
        for c in &root.children {
            match c.name.as_str() {
                "w:abstractNum" => {
                    let mut a = AbstractNum {
                        id: c.int("w:abstractNumId").unwrap_or(-1),
                        levels: Vec::new(),
                    };
                    for l in c.children_named("w:lvl") {
                        a.levels.push(level_from(l));
                    }
                    out.abstract_ix.entry(a.id).or_insert(out.abstracts.len());
                    out.abstracts.push(a);
                }
                "w:num" => {
                    let mut n = Num {
                        id: c.int("w:numId").unwrap_or(-1),
                        abstract_id: c
                            .child("w:abstractNumId")
                            .and_then(|a| a.int("w:val"))
                            .unwrap_or(-1),
                        overrides: Vec::new(),
                    };
                    for o in c.children_named("w:lvlOverride") {
                        let il = o.int("w:ilvl").map_or(0, |v| v.clamp(0, 8) as u8);
                        let start = o.child("w:startOverride").and_then(|s| s.int("w:val"));
                        let lvl = o.child("w:lvl").map(level_from);
                        n.overrides.push((il, start, lvl));
                    }
                    out.num_ix.entry(n.id).or_insert(out.nums.len());
                    out.nums.push(n);
                }
                _ => {}
            }
        }
        // A style is linked to the first numbering (in file order) whose
        // abstract numbering has a level naming it.
        for n in &out.nums {
            let Some(abs) = out
                .abstract_ix
                .get(&n.abstract_id)
                .map(|i| &out.abstracts[*i])
            else {
                continue;
            };
            for l in &abs.levels {
                if let Some(ps) = &l.pstyle {
                    out.linked.entry(ps.clone()).or_insert((n.id, l.ilvl));
                }
            }
        }
        out
    }

    fn num(&self, num_id: i64) -> Option<&Num> {
        self.num_ix.get(&num_id).map(|i| &self.nums[*i])
    }

    fn abstract_of(&self, num: &Num) -> Option<&AbstractNum> {
        self.abstract_ix
            .get(&num.abstract_id)
            .map(|i| &self.abstracts[*i])
    }

    /// The level of numbering `num_id`, with the numbering's overrides.
    /// Borrowed unless a start override has to be applied.
    pub fn level(&self, num_id: i64, ilvl: u8) -> Option<Cow<'_, Level>> {
        let num = self.num(num_id)?;
        let abs = self.abstract_of(num)?;
        let mut lv = Cow::Borrowed(abs.levels.iter().find(|l| l.ilvl == ilvl)?);
        for (il, start, repl) in &num.overrides {
            if *il == ilvl {
                if let Some(r) = repl {
                    lv = Cow::Borrowed(r);
                }
                if let Some(s) = start {
                    lv.to_mut().start = *s;
                }
            }
        }
        Some(lv)
    }

    /// The numbering a paragraph style is linked to at some level
    /// (`w:lvl/w:pStyle`): (numId, ilvl).
    pub fn linked_style(&self, style_id: &str) -> Option<(i64, u8)> {
        self.linked.get(style_id).copied()
    }
}

fn odf_format(fmt: &str) -> Option<&'static str> {
    Some(match fmt {
        "decimal" | "ordinal" | "cardinalText" | "ordinalText" | "decimalEnclosedCircle" => "1",
        "lowerLetter" => "a",
        "upperLetter" => "A",
        "lowerRoman" => "i",
        "upperRoman" => "I",
        "decimalZero" => "01",
        "none" => "",
        "bullet" => return None,
        _ => "1",
    })
}

/// Split `lvlText` ("%1.%2.") into prefix, suffix and how many levels it shows.
fn split_text(text: &str) -> (String, String, u8) {
    let b: Vec<char> = text.chars().collect();
    let mut first = None;
    let mut last_end = 0;
    let mut count = 0u8;
    let mut i = 0;
    while i < b.len() {
        if b[i] == '%' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
            if first.is_none() {
                first = Some(i);
            }
            count += 1;
            last_end = i + 2;
            i += 2;
        } else {
            i += 1;
        }
    }
    match first {
        None => (String::new(), text.to_owned(), 1),
        Some(f) => (
            b[..f].iter().collect(),
            b[last_end..].iter().collect(),
            count.max(1),
        ),
    }
}

/// A bullet character: the symbol fonts' private-use characters are kept as
/// they are (the writer wants them back), but an empty one becomes a dot.
fn bullet_char(text: &str) -> String {
    text.chars()
        .next()
        .map_or("\u{2022}".into(), |c| c.to_string())
}

impl Numbering {
    /// The ODF list style for numbering `num_id`.
    pub fn list_style_xml(&self, num_id: i64, fonts: &mut Vec<String>) -> Option<String> {
        let num = self.num(num_id)?;
        self.abstract_of(num)?;
        let mut o = dom::Out::new();
        let name = format!("LN{num_id}");
        o.start("text:list-style", &[("style:name", &name)]);
        for ilvl in 0..9u8 {
            let Some(l) = self.level(num_id, ilvl) else {
                continue;
            };
            let lvl = (ilvl + 1).to_string();
            let kind = odf_format(&l.fmt);
            let (el, mut at): (&str, Vec<(String, String)>) = match kind {
                None => (
                    "text:list-level-style-bullet",
                    vec![
                        ("text:level".into(), lvl.clone()),
                        ("text:bullet-char".into(), bullet_char(&l.text)),
                    ],
                ),
                Some(fmt) => {
                    let (prefix, suffix, shown) = split_text(&l.text);
                    let mut v = vec![("text:level".to_owned(), lvl.clone())];
                    if !prefix.is_empty() {
                        v.push(("style:num-prefix".into(), prefix));
                    }
                    if !suffix.is_empty() {
                        v.push(("style:num-suffix".into(), suffix));
                    }
                    v.push(("style:num-format".into(), fmt.to_owned()));
                    if shown > 1 {
                        v.push(("text:display-levels".into(), shown.to_string()));
                    }
                    v.push(("text:start-value".into(), l.start.to_string()));
                    ("text:list-level-style-number", v)
                }
            };
            at.dedup_by(|a, b| a.0 == b.0);
            let refs: Vec<(&str, &str)> =
                at.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            o.start(el, &refs);
            let left = l.ppr.ind_left.unwrap_or(0);
            let first = l.ppr.ind_first.unwrap_or(0);
            o.start(
                "style:list-level-properties",
                &[("text:list-level-position-and-space-mode", "label-alignment")],
            );
            let followed = match l.suff.as_str() {
                "space" => "space",
                "nothing" => "nothing",
                _ => "listtab",
            };
            let pos = tw_to_len(i64::from(left));
            let mut la = vec![("text:label-followed-by", followed)];
            if followed == "listtab" {
                la.push(("text:list-tab-stop-position", pos.as_str()));
            }
            let ti = tw_to_len(i64::from(first));
            let ml = tw_to_len(i64::from(left));
            la.push(("fo:text-indent", ti.as_str()));
            la.push(("fo:margin-left", ml.as_str()));
            o.empty("style:list-level-label-alignment", &la);
            o.end("style:list-level-properties");
            // Only what changes how the label looks and is stored.
            let mut ta = Vec::new();
            if let Some(f) = &l.rpr.font {
                if !fonts.contains(f) {
                    fonts.push(f.clone());
                }
                ta.push(("style:font-name".to_owned(), f.clone()));
            }
            if l.rpr.bold == Some(true) {
                ta.push(("fo:font-weight".into(), "bold".into()));
            }
            if !ta.is_empty() {
                let refs: Vec<(&str, &str)> =
                    ta.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                o.empty("style:text-properties", &refs);
            }
            o.end(el);
        }
        o.end("text:list-style");
        Some(o.s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_text_split() {
        assert_eq!(split_text("%1."), (String::new(), ".".into(), 1));
        assert_eq!(split_text("%1.%2."), (String::new(), ".".into(), 2));
        assert_eq!(split_text("(%1)"), ("(".into(), ")".into(), 1));
        assert_eq!(split_text("§"), (String::new(), "§".into(), 1));
    }
}
