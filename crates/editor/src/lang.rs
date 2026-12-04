// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The language of text: a character property, `fo:language` and
//! `fo:country` in ODF, set on a selection or a whole paragraph and read
//! from the styles a file brings.
//!
//! In the CRDT it is two marks like any other character property
//! (`Δstyle:text-properties|fo:language` and `…|fo:country`), and on a
//! paragraph two properties of the same names. A character's language is,
//! in order: its own mark, its character style's, its paragraph's own
//! property, its paragraph style's (and that style's parents'). The
//! document's default style does not count: LibreOffice writes its UI
//! language there whatever the text is, so text with no other language is
//! left unmarked and proofed as ADR 0009 says (Danish and English
//! together).
//!
//! Only the Western attributes are read; Asian and complex scripts have
//! no proofing here.

use skriv_crdt::CrdtDoc;
use skriv_crdt::logical::Para;
use skriv_layout::input::ParaMap;
use skriv_model::Styles;

use crate::{EditHint, format};
use crate::{Editor, Kind, LOCKED, Outcome, Pos};

pub const LANG_KEY: &str = "Δstyle:text-properties|fo:language";
pub const COUNTRY_KEY: &str = "Δstyle:text-properties|fo:country";

/// What the person can choose for text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LangChoice {
    /// No direct language: the style's (or none).
    Auto,
    Danish,
    English,
    /// "Ingen korrektur": `zxx`, not proofed.
    None,
}

impl LangChoice {
    pub fn parse(s: &str) -> Option<LangChoice> {
        Some(match s {
            "auto" | "" => LangChoice::Auto,
            "da" => LangChoice::Danish,
            "en" => LangChoice::English,
            "zxx" | "none" => LangChoice::None,
            _ => return None,
        })
    }

    /// `fo:language` and `fo:country` as LibreOffice writes them.
    fn values(self) -> Option<(&'static str, &'static str)> {
        match self {
            LangChoice::Auto => None,
            LangChoice::Danish => Some(("da", "DK")),
            LangChoice::English => Some(("en", "US")),
            LangChoice::None => Some(("zxx", "none")),
        }
    }
}

/// The number the proofer is told for a language code: 1 Danish, 2
/// English, 3 not proofed (no language, or one there is no dictionary for).
pub fn proof_code(lang: &str) -> u32 {
    match lang {
        "da" => 1,
        "en" => 2,
        _ => 3,
    }
}

/// `fo:language` of a named style or the nearest parent that sets it.
fn style_lang(styles: &Styles, family: &str, name: &str) -> Option<String> {
    let mut cur = Some(name.to_owned());
    for _ in 0..64 {
        let n = cur?;
        let (s, _) = styles.find(family, &n)?;
        if let Some(v) = s
            .props("style:text-properties")
            .and_then(|p| p.attrs.get("fo:language"))
        {
            return Some(v.to_ascii_lowercase());
        }
        cur = s.parent().map(str::to_owned);
    }
    None
}

/// The language code (lower case: "da", "en", "zxx", …) each run of `p` has,
/// `None` where nothing sets one. "und" (undetermined) counts as unset.
fn run_langs(styles: &Styles, p: &Para) -> Vec<Option<String>> {
    let norm = |v: String| (v != "und" && !v.is_empty()).then_some(v);
    let para = p
        .props
        .get(LANG_KEY)
        .map(|v| v.to_ascii_lowercase())
        .or_else(|| format::style_of(&p.props).and_then(|s| style_lang(styles, "paragraph", s)))
        .and_then(norm);
    p.runs
        .iter()
        .map(|r| {
            r.marks
                .get(LANG_KEY)
                .map(|v| v.to_ascii_lowercase())
                .or_else(|| {
                    r.marks
                        .get("cs")
                        .and_then(|c| style_lang(styles, "text", c))
                })
                .and_then(norm)
                .or_else(|| para.clone())
        })
        .collect()
}

/// What is chosen for a stretch of text, for the status bar and the menu.
#[derive(serde::Serialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct LangValue {
    /// "da", "en", "zxx", another language's code, or none: not set (proofed
    /// as Danish and English together).
    pub lang: Option<String>,
    /// The stretch has several.
    pub mixed: bool,
    /// Set directly on the text or paragraph, not by a style.
    pub direct: bool,
}

impl Editor {
    /// The language runs of paragraph `flat` that have one, as `[start,
    /// end, code, …]` in layout characters ([`proof_code`]); text with no
    /// language is left out. Adjacent runs with one language are one.
    pub fn language_runs(&self, flat: usize) -> Vec<u32> {
        let Some((pid, map)) = self.para_at(flat) else {
            return Vec::new();
        };
        let Some(p) = self.crdt.para(&pid) else {
            return Vec::new();
        };
        runs_of(&self.styles, &p, &map)
    }

    /// The language at `a`..`b` (at a caret: of the character before it, or
    /// after it at a paragraph's start; an empty paragraph has its own).
    pub fn language_at(&self, a: Pos, b: Pos) -> LangValue {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let mut seen: Vec<(Option<String>, bool)> = Vec::new();
        for f in a.0..=b.0 {
            let Some((pid, map)) = self.para_at(f) else {
                continue;
            };
            let Some(p) = self.crdt.para(&pid) else {
                continue;
            };
            let langs = run_langs(&self.styles, &p);
            let (lo, hi) = if a == b {
                let at = a.1.saturating_sub(1);
                (at, at + 1)
            } else {
                (
                    if f == a.0 { a.1 } else { 0 },
                    if f == b.0 { b.1 } else { usize::MAX },
                )
            };
            let mut any = false;
            let mut at = 0usize;
            for (r, lang) in p.runs.iter().zip(&langs) {
                let n = r.text.chars().count();
                let (s, e) = (map.to_offset(at), map.to_offset(at + n));
                at += n;
                // A caret takes the run it touches.
                let touches = if a == b {
                    s <= lo && lo < e.max(s + 1)
                } else {
                    e > lo && s < hi && e > s
                };
                if touches {
                    any = true;
                    let direct = r.marks.contains_key(LANG_KEY) || p.props.contains_key(LANG_KEY);
                    seen.push((lang.clone(), direct));
                }
            }
            if !any && (a == b || p.runs.is_empty()) {
                // An empty paragraph, or a caret past the end of the text.
                let direct = p.props.contains_key(LANG_KEY);
                let l = langs.last().cloned().unwrap_or_else(|| {
                    run_langs(
                        &self.styles,
                        &Para {
                            runs: vec![Default::default()],
                            ..p.clone()
                        },
                    )
                    .pop()
                    .flatten()
                });
                seen.push((l, direct));
            }
        }
        let Some((first, _)) = seen.first().cloned() else {
            return LangValue::default();
        };
        LangValue {
            mixed: seen.iter().any(|(l, _)| *l != first),
            direct: seen.iter().any(|(_, d)| *d),
            lang: first,
        }
    }

    /// Give the text from `a` to `b` a language; with a caret (`a == b`) the
    /// whole paragraph. One undo step. `Auto` takes the direct language off,
    /// so the style's shows.
    pub fn set_language(&mut self, a: Pos, b: Pos, choice: LangChoice, now: f64) -> Outcome {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let vals = choice.values();
        let set = |e: &mut Editor, pid: &str, s: usize, t: usize| {
            e.crdt.mark(pid, s, t, LANG_KEY, vals.map(|v| v.0));
            e.crdt.mark(pid, s, t, COUNTRY_KEY, vals.map(|v| v.1));
        };
        if a == b {
            let Some((pid, _)) = self.para_at(a.0) else {
                return self.refuse(LOCKED);
            };
            self.begin(Kind::Format, a, now);
            let len = self.crdt.para_len(&pid).unwrap_or(0);
            // The paragraph's own property carries the language of an empty
            // paragraph and of text typed later; marks on the text over it
            // are cleared so the whole paragraph is one language.
            self.crdt.set_para_prop(&pid, LANG_KEY, vals.map(|v| v.0));
            self.crdt
                .set_para_prop(&pid, COUNTRY_KEY, vals.map(|v| v.1));
            if len > 0 {
                self.crdt.mark(&pid, 0, len, LANG_KEY, None);
                self.crdt.mark(&pid, 0, len, COUNTRY_KEY, None);
            }
            self.crdt.commit();
            self.rederive(a.0);
            let hint = self.hint(a.0);
            return self.finish(hint, false, self.caret);
        }
        let ranges = self.ranges(a, b);
        if ranges.is_empty() {
            return self.refuse(LOCKED);
        }
        self.begin(Kind::Format, b, now);
        for (_, pid, s, e) in &ranges {
            set(self, pid, *s, *e);
        }
        self.crdt.commit();
        for (flat, ..) in &ranges {
            self.rederive(*flat);
        }
        let hint = if a.0 == b.0 {
            self.hint(a.0)
        } else {
            EditHint::Full
        };
        self.finish(hint, false, b)
    }
}

fn runs_of(styles: &Styles, p: &Para, map: &ParaMap) -> Vec<u32> {
    let langs = run_langs(styles, p);
    let mut out: Vec<u32> = Vec::new();
    let mut at = 0usize;
    for (r, lang) in p.runs.iter().zip(&langs) {
        let n = r.text.chars().count();
        let (s, e) = (map.to_offset(at), map.to_offset(at + n));
        at += n;
        let Some(l) = lang else { continue };
        if e <= s {
            continue;
        }
        let code = proof_code(l);
        match out.as_mut_slice() {
            [.., _, end, c] if *end == s as u32 && *c == code => *end = e as u32,
            _ => out.extend([s as u32, e as u32, code]),
        }
    }
    out
}
