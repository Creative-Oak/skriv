// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A small rule-based grammar checker, written for high precision: it
//! says nothing unless it is nearly sure. Every rule works on the words
//! and marks of one paragraph, with no parser and no model.
//!
//! | id | what | language |
//! |---|---|---|
//! | `repeated-word` | "det det" | any |
//! | `double-space` | two or more spaces in a row | any |
//! | `space-before-punct` | a space before `,` `.` `;` `:` `!` `?` | any |
//! | `sentence-capital` | a small letter after a full stop | any |
//! | `en-lowercase-i` | "i" and "i'm" for "I" | English |
//! | `en-a-an` | "a event", "an dog" | English |
//! | `da-at-infinitive` | "at spiser" for "at spise" | Danish |
//! | `da-pronoun-infinitive` | "jeg spise" for "jeg spiser" | Danish |
//!
//! Text marked Danish or English gets that language's rules. Unmarked
//! text (ADR 0009's mix) gets the language-neutral ones everywhere, and a
//! language's own rules only in sentences whose function words are clearly
//! that language's ([`guess`]): a handful of stop words, not a detector.
//! A rule that misfires on the repository's own Danish text is dropped
//! (`docs/phase1/m4-proofing.md` has the measurement).

use std::ops::Range;

use crate::lang::{Lang, Mode};
use crate::text;

/// One problem: the characters it covers (the editor's positions), the
/// rule, a Danish message, and what could replace the covered text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Characters, end exclusive.
    pub start: usize,
    pub end: usize,
    pub rule: &'static str,
    pub message: String,
    /// Replacements for `start..end`, best first.
    pub suggestions: Vec<String>,
}

/// Every rule's id.
pub const RULES: [&str; 8] = [
    "repeated-word",
    "double-space",
    "space-before-punct",
    "sentence-capital",
    "en-lowercase-i",
    "en-a-an",
    "da-at-infinitive",
    "da-pronoun-infinitive",
];

// ---------------------------------------------------------------- tokens

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// Letters, joined by hyphens and apostrophes; `dotted` when it has an
    /// inner full stop ("bl.a", "U.S", "borger.dk").
    Word {
        dotted: bool,
    },
    /// Anything alphanumeric with a digit in it.
    Num,
    /// Whitespace (no line breaks: a paragraph has none).
    Space,
    Punct(char),
}

#[derive(Clone, Debug)]
struct Tok {
    s: usize,
    e: usize,
    kind: Kind,
}

fn tokens(t: &str) -> Vec<Tok> {
    let chars: Vec<(usize, char)> = t.char_indices().collect();
    let end_of = |k: usize| chars.get(k).map_or(t.len(), |c| c.0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (s, c) = chars[i];
        if c.is_whitespace() {
            let mut j = i + 1;
            while j < chars.len() && chars[j].1.is_whitespace() {
                j += 1;
            }
            out.push(Tok {
                s,
                e: end_of(j),
                kind: Kind::Space,
            });
            i = j;
        } else if c.is_alphanumeric() {
            let mut j = i + 1;
            let mut dotted = false;
            while j < chars.len() {
                let d = chars[j].1;
                let next_alnum = chars.get(j + 1).is_some_and(|n| n.1.is_alphanumeric());
                if d.is_alphanumeric() {
                    j += 1;
                } else if matches!(d, '-' | '\'' | '’' | '\u{00AD}') && next_alnum {
                    j += 2;
                } else if d == '.' && next_alnum && chars[j + 1].1.is_alphabetic() {
                    dotted = true;
                    j += 2;
                } else {
                    break;
                }
            }
            let w = &t[s..end_of(j)];
            let kind = if w.chars().any(|c| c.is_numeric()) {
                Kind::Num
            } else {
                Kind::Word { dotted }
            };
            out.push(Tok {
                s,
                e: end_of(j),
                kind,
            });
            i = j;
        } else {
            out.push(Tok {
                s,
                e: s + c.len_utf8(),
                kind: Kind::Punct(c),
            });
            i += 1;
        }
    }
    out
}

fn is_word(k: Kind) -> bool {
    matches!(k, Kind::Word { dotted: false })
}

fn is_plain_space(t: &str, k: &Tok) -> bool {
    k.kind == Kind::Space && &t[k.s..k.e] == " "
}

fn lower(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn all_caps(s: &str) -> bool {
    s.chars().any(char::is_alphabetic) && !s.chars().any(char::is_lowercase)
}

// ---------------------------------------------------------- language guess

/// Function words that only one of the two languages has. Words both
/// have, or that are common in the other as a loanword, are left out
/// ("i", "is", "to", "by", "man", "vi", "et", "er", "at", "for").
const DA_WORDS: &[&str] = &[
    "og", "ikke", "jeg", "det", "der", "som", "af", "til", "med", "på", "også", "eller", "hvis",
    "når", "kan", "skal", "vil", "blev", "fra", "om", "denne", "dette", "nogle", "meget", "efter",
    "mellem", "hvad", "hvor", "har", "du", "han", "hun", "mig", "dig", "ved",
];
const EN_WORDS: &[&str] = &[
    "the", "and", "of", "are", "was", "were", "with", "that", "this", "you", "not", "has", "will",
    "would", "which", "they", "their", "our", "your", "but", "does", "he", "she", "we", "been",
];

/// The language a sentence is clearly in, judged by its function words;
/// `None` when it can't tell (too few, or both). Short and blunt: it only
/// decides whether a language's own rules may speak.
pub fn guess(sentence: &str) -> Option<Lang> {
    let (mut da, mut en) = (0, 0);
    for w in sentence.split(|c: char| !c.is_alphabetic() && c != '\'' && c != '’') {
        if w.is_empty() {
            continue;
        }
        let w = lower(w);
        // "er", "at", "for" and the like are in both; only unique words count.
        let in_da = DA_WORDS.contains(&w.as_str());
        let in_en = EN_WORDS.contains(&w.as_str());
        match (in_da, in_en) {
            (true, false) => da += 1,
            (false, true) => en += 1,
            _ => {}
        }
    }
    if da >= 2 && en == 0 {
        Some(Lang::Da)
    } else if en >= 2 && da == 0 {
        Some(Lang::En)
    } else {
        None
    }
}

// --------------------------------------------------------------- word lists

/// Repeats that are right: emphatic or fixed ("ja ja", "had had").
const REPEAT_OK: &[&str] = &[
    // Danish
    "ja", "nej", "hej", "så", "nå", "ha", "ho", "ih", "åh", "av", "tak", "bare", "meget", "rigtig",
    "rigtigt", "lidt", "langt", "længe", "stille", "godt", "fint", "mange", "mere", "hurra", "bum",
    "dut", "tik", "tak", "pip", "mjav", "vov", "buh", "bøh", "nu", "ud", "ind", "op", "ned", "hen",
    "hvad", "dag", "gang", "uge", // English
    "had", "that", "is", "do", "did", "very", "really", "bye", "no", "so", "yes", "well", "there",
    "now", "far", "long", "many", "much", "more", "little", "knock", "choo", "blah", "yada", "pom",
    "ha", "what", "can", "will", "was", "out", "up", "down", "on", "off", "in",
];

/// Abbreviations that end in a full stop and are followed by a lower-case
/// word ("kl. fem", "f.eks. en", "etc. and").
const ABBREVIATIONS: &[&str] = &[
    "dvs", "pct", "mio", "mia", "evt", "tlf", "osv", "etc", "inkl", "ekskl", "vedr", "resp", "ifm",
    "jvf", "ibid", "mfl", "mht", "bilag", "ca", "jvnf", "str", "tel", "cirka", "approx", "dept",
    "prof", "vol", "fig", "inc", "ltd", "vs", "cf", "esq", "mrs", "mr", "dr", "jr", "sr", "stk",
    "nr", "kap", "afs", "ref", "max", "min", "mdr", "mdl", "ult", "primo", "ultimo", "gl", "sek",
    "sct", "kgl", "red", "ekspl", "bl", "fx", "jf", "fork", "kvm", "pga", "flg", "iflg", "iht",
    "tidl", "hhv", "eks", "ang", "jfr", "forf", "udg", "vha", "sing", "pl", "kgl", "hr", "fru",
    "frk", "cand",
];

/// Words after "a" that show it is not an article ("grade A and", "type a in").
const NOT_A_NOUN: &[&str] = &[
    "and", "are", "as", "at", "also", "all", "any", "about", "after", "is", "it", "if", "in", "on",
    "of", "or", "an", "are", "out", "over", "under", "up",
];

/// (infinitive, present). Used both ways.
pub const VERBS: &[(&str, &str)] = &[
    ("være", "er"),
    ("have", "har"),
    ("gøre", "gør"),
    ("gå", "går"),
    ("komme", "kommer"),
    ("se", "ser"),
    ("tage", "tager"),
    ("give", "giver"),
    ("få", "får"),
    ("sige", "siger"),
    ("stå", "står"),
    ("bruge", "bruger"),
    ("lave", "laver"),
    ("finde", "finder"),
    ("blive", "bliver"),
    ("skrive", "skriver"),
    ("læse", "læser"),
    ("spise", "spiser"),
    ("drikke", "drikker"),
    ("tro", "tror"),
    ("mene", "mener"),
    ("bo", "bor"),
    ("køre", "kører"),
    ("høre", "hører"),
    ("ringe", "ringer"),
    ("vente", "venter"),
    ("tale", "taler"),
    ("fortælle", "fortæller"),
    ("spørge", "spørger"),
    ("forstå", "forstår"),
    ("kende", "kender"),
    ("håbe", "håber"),
    ("glemme", "glemmer"),
    ("huske", "husker"),
    ("prøve", "prøver"),
    ("løbe", "løber"),
    ("sidde", "sidder"),
    ("ligge", "ligger"),
    ("falde", "falder"),
    ("hedde", "hedder"),
    ("tænke", "tænker"),
    ("betyde", "betyder"),
    ("handle", "handler"),
    ("åbne", "åbner"),
    ("lukke", "lukker"),
    ("sove", "sover"),
    ("hente", "henter"),
    ("flytte", "flytter"),
    ("ske", "sker"),
    ("passe", "passer"),
    ("koste", "koster"),
    ("skabe", "skaber"),
    ("gemme", "gemmer"),
    ("slette", "sletter"),
    ("beslutte", "beslutter"),
    ("ændre", "ændrer"),
    ("oprette", "opretter"),
    ("arbejde", "arbejder"),
    ("lære", "lærer"),
    ("rejse", "rejser"),
    ("vise", "viser"),
    ("sende", "sender"),
    ("starte", "starter"),
    ("vælge", "vælger"),
    ("hjælpe", "hjælper"),
    ("købe", "køber"),
];

/// Present forms that are also another word (a noun or the like): "at
/// bruger" can be right, so the "at" rule leaves them alone.
pub const PRESENT_AMBIGUOUS: &[&str] = &[
    "bruger", "læser", "spiser", "arbejder", "lærer", "rejser", "viser", "sender", "starter",
    "vælger", "hjælper", "køber", "er", "har",
];

/// Words that come right before a subject in a subordinate or joined
/// clause. Anything else before "jeg" (a modal, "får", …) can mean the
/// subject follows its verb ("Hvad skal jeg gøre"), where an infinitive is right.
const CLAUSE_STARTERS: &[&str] = &[
    "og", "men", "at", "fordi", "hvis", "når", "da", "som", "mens", "før", "eller", "idet",
    "indtil", "hvor",
];

const SUBJECTS: &[&str] = &["jeg", "du", "han", "hun", "vi"];

// ---------------------------------------------------------------- the rules

struct Ctx<'a> {
    text: &'a str,
    toks: Vec<Tok>,
    modes: &'a [(Range<usize>, Mode)],
    /// Sentence ranges and what each is guessed to be, computed on demand.
    sentences: Vec<(Range<usize>, Option<Lang>)>,
}

impl Ctx<'_> {
    fn mode_at(&self, byte: usize) -> Mode {
        self.modes
            .iter()
            .find(|(r, _)| r.contains(&byte))
            .map_or(Mode::Mixed, |(_, m)| *m)
    }

    /// The language the rules for a language may use at `byte`.
    fn lang_at(&self, byte: usize) -> Option<Lang> {
        match self.mode_at(byte) {
            Mode::Only(l) => Some(l),
            Mode::Off => None,
            Mode::Mixed => self
                .sentences
                .iter()
                .find(|(r, _)| r.contains(&byte))
                .and_then(|(_, l)| *l),
        }
    }

    fn word(&self, i: usize) -> &str {
        &self.text[self.toks[i].s..self.toks[i].e]
    }

    fn is_plain_space_at(&self, i: usize) -> bool {
        self.toks
            .get(i)
            .is_some_and(|t| is_plain_space(self.text, t))
    }
}

/// Check one paragraph. `modes` cover it in order (see
/// [`crate::lang::mode_runs`]); text in [`Mode::Off`] gets nothing.
/// Issues come in order of position and never overlap.
pub fn check(text: &str, modes: &[(Range<usize>, Mode)]) -> Vec<Issue> {
    if modes.iter().all(|(_, m)| *m == Mode::Off) || text.trim().is_empty() {
        return Vec::new();
    }
    let sentences = text::segments(text)
        .into_iter()
        .map(|r| {
            let g = guess(&text[r.clone()]);
            (r, g)
        })
        .collect();
    let cx = Ctx {
        text,
        toks: tokens(text),
        modes,
        sentences,
    };
    let mut found: Vec<(Range<usize>, &'static str, String, Vec<String>)> = Vec::new();
    repeated_word(&cx, &mut found);
    double_space(&cx, &mut found);
    space_before_punct(&cx, &mut found);
    sentence_capital(&cx, &mut found);
    en_lowercase_i(&cx, &mut found);
    en_a_an(&cx, &mut found);
    da_at_infinitive(&cx, &mut found);
    da_pronoun_infinitive(&cx, &mut found);
    found.retain(|(r, ..)| cx.mode_at(r.start) != Mode::Off);
    found.sort_by_key(|(r, ..)| (r.start, r.end));
    let mut out: Vec<Issue> = Vec::new();
    let mut at = 0usize;
    let mut chars = 0usize;
    for (r, rule, message, suggestions) in found {
        if let Some(last) = out.last()
            && cx.text[..r.start].chars().count() < last.end
        {
            continue;
        }
        chars += text[at..r.start].chars().count();
        at = r.start;
        let len = text[r.clone()].chars().count();
        out.push(Issue {
            start: chars,
            end: chars + len,
            rule,
            message,
            suggestions,
        });
    }
    out
}

/// [`check`] on text with no language marks.
pub fn check_unmarked(text: &str) -> Vec<Issue> {
    check(text, &[(0..text.len(), Mode::Mixed)])
}

type Found = Vec<(Range<usize>, &'static str, String, Vec<String>)>;

fn repeated_word(cx: &Ctx, out: &mut Found) {
    let t = &cx.toks;
    for i in 0..t.len().saturating_sub(2) {
        if !is_word(t[i].kind) || !is_word(t[i + 2].kind) || t[i + 1].kind != Kind::Space {
            continue;
        }
        // Joined by spaces only, not a tab or a line.
        if !cx.text[t[i + 1].s..t[i + 1].e].chars().all(|c| c == ' ') {
            continue;
        }
        let (a, b) = (cx.word(i), cx.word(i + 2));
        if lower(a) != lower(b) || a.chars().count() < 2 || all_caps(a) {
            continue;
        }
        if REPEAT_OK.contains(&lower(a).as_str()) {
            continue;
        }
        out.push((
            t[i].s..t[i + 2].e,
            "repeated-word",
            format!("Ordet \"{a}\" står to gange."),
            vec![a.to_owned()],
        ));
    }
}

fn double_space(cx: &Ctx, out: &mut Found) {
    let t = &cx.toks;
    for (i, k) in t.iter().enumerate() {
        if k.kind != Kind::Space || i == 0 || i + 1 == t.len() {
            continue;
        }
        let s = &cx.text[k.s..k.e];
        if s.chars().count() >= 2 && s.chars().all(|c| c == ' ') {
            out.push((
                k.s..k.e,
                "double-space",
                "To mellemrum i træk.".to_owned(),
                vec![" ".to_owned()],
            ));
        }
    }
}

fn space_before_punct(cx: &Ctx, out: &mut Found) {
    let t = &cx.toks;
    for i in 1..t.len().saturating_sub(1) {
        if !cx.is_plain_space_at(i) {
            continue;
        }
        let Kind::Punct(p) = t[i + 1].kind else {
            continue;
        };
        if !matches!(p, ',' | '.' | ';' | ':' | '!' | '?') {
            continue;
        }
        // What comes before must be a word or a closing quote or bracket.
        let before_ok = match t[i - 1].kind {
            Kind::Word { .. } => true,
            Kind::Punct(c) => matches!(c, ')' | '"' | '”' | '»' | '’') && p != '.',
            _ => false,
        };
        if !before_ok {
            continue;
        }
        // And what follows: a space or the end, or (not after ";", ".", ":")
        // a closing quote or bracket.
        let after_ok = match t.get(i + 2) {
            None => true,
            Some(n) => match n.kind {
                Kind::Space => true,
                Kind::Punct(c) => {
                    matches!(p, ',' | '!' | '?') && matches!(c, ')' | '"' | '”' | '»')
                }
                _ => false,
            },
        };
        if !after_ok {
            continue;
        }
        out.push((
            t[i].s..t[i + 1].e,
            "space-before-punct",
            format!("Mellemrum før \"{p}\" skal fjernes."),
            vec![p.to_string()],
        ));
    }
}

fn sentence_capital(cx: &Ctx, out: &mut Found) {
    let t = &cx.toks;
    for i in 3..t.len() {
        if !is_word(t[i].kind) || !cx.is_plain_space_at(i - 1) {
            continue;
        }
        let Kind::Punct(p) = t[i - 2].kind else {
            continue;
        };
        if !matches!(p, '.' | '!' | '?') || !is_word(t[i - 3].kind) {
            continue;
        }
        let (w, prev) = (cx.word(i), cx.word(i - 3));
        let first = w.chars().next().unwrap_or(' ');
        // A small letter, and nothing else cased in the word ("iPhone").
        if !first.is_lowercase() || w.chars().skip(1).any(char::is_uppercase) {
            continue;
        }
        // The word before must look like the end of a sentence, not of an
        // abbreviation: 3 letters or more, not all capitals (Roman
        // numerals, acronyms), not in the list.
        // A word with no vowel is an abbreviation too ("pga", "kvm", "hhv").
        let no_vowel = !prev.chars().any(|c| "aeiouyæøåAEIOUYÆØÅ".contains(c));
        if prev.chars().count() < 3
            || no_vowel
            || all_caps(prev)
            || ABBREVIATIONS.contains(&lower(prev).as_str())
        {
            continue;
        }
        // "Hvad? ja" is chat; "!" and "?" are surer than a full stop only
        // in being rarer after abbreviations; the same checks apply.
        out.push((
            t[i].s..t[i].e,
            "sentence-capital",
            "Der skal stort begyndelsesbogstav efter punktum.".to_owned(),
            vec![capitalise(w)],
        ));
    }
}

fn en_lowercase_i(cx: &Ctx, out: &mut Found) {
    let t = &cx.toks;
    for i in 0..t.len() {
        if !is_word(t[i].kind) {
            continue;
        }
        let w = cx.word(i);
        let contraction = ["i'm", "i've", "i'll", "i'd", "i’m", "i’ve", "i’ll", "i’d"];
        let is_i = w == "i";
        if !is_i && !contraction.contains(&w) {
            continue;
        }
        if cx.lang_at(t[i].s) != Some(Lang::En) {
            continue;
        }
        let start_ok = i == 0
            || cx.is_plain_space_at(i - 1)
            || matches!(t[i - 1].kind, Kind::Punct('"' | '“' | '‘'));
        if !start_ok {
            continue;
        }
        if is_i {
            // "i, ii, iii", "(i)", "i." are list markers; "i" before a
            // letter or a number is a variable or a numeral.
            let end_ok = match t.get(i + 1) {
                None => true,
                Some(n) => match n.kind {
                    Kind::Space => true,
                    Kind::Punct(c) => matches!(c, ',' | ';' | ':' | '!' | '?'),
                    _ => false,
                },
            };
            if !end_ok {
                continue;
            }
            // A Roman numeral list or an index ("i, j, k"): another one-letter
            // word or a numeral next to it.
            let next_word = t
                .get(i + 2)
                .filter(|n| is_word(n.kind))
                .map(|n| &cx.text[n.s..n.e]);
            if next_word.is_some_and(|n| matches!(n, "ii" | "iii" | "iv" | "j" | "k" | "v")) {
                continue;
            }
            if matches!(t.get(i + 1).map(|n| n.kind), Some(Kind::Punct(','))) {
                continue;
            }
            out.push((
                t[i].s..t[i].e,
                "en-lowercase-i",
                "Det engelske \"I\" skrives med stort.".to_owned(),
                vec!["I".to_owned()],
            ));
        } else {
            out.push((
                t[i].s..t[i].e,
                "en-lowercase-i",
                "Det engelske \"I\" skrives med stort.".to_owned(),
                vec![capitalise(w)],
            ));
        }
    }
}

fn en_a_an(cx: &Ctx, out: &mut Found) {
    let t = &cx.toks;
    for i in 0..t.len().saturating_sub(2) {
        if !is_word(t[i].kind) || !cx.is_plain_space_at(i + 1) || !is_word(t[i + 2].kind) {
            continue;
        }
        let art = cx.word(i);
        let la = lower(art);
        if la != "a" && la != "an" {
            continue;
        }
        if cx.lang_at(t[i].s) != Some(Lang::En) {
            continue;
        }
        // The article stands alone: not "PDF/A", "plan-a", "1a" or a grade
        // in mid-sentence ("Plan A and").
        let alone = i == 0
            || cx.is_plain_space_at(i - 1)
            || matches!(t[i - 1].kind, Kind::Punct('"' | '“' | '‘' | '(' | '['));
        let capital = art.chars().next().is_some_and(char::is_uppercase);
        let sentence_start = i == 0
            || (i >= 2
                && cx.is_plain_space_at(i - 1)
                && matches!(t[i - 2].kind, Kind::Punct('.' | '!' | '?' | ':')));
        if !alone || (capital && !sentence_start) {
            continue;
        }
        let w = cx.word(i + 2);
        let first = w.chars().next().unwrap_or(' ');
        if !first.is_lowercase()
            || w.chars().skip(1).any(char::is_uppercase)
            || w.chars().count() < 3
            || NOT_A_NOUN.contains(&lower(w).as_str())
        {
            continue;
        }
        // "a" and the word before it: "type a in" is a variable, not an article.
        let wl = lower(w);
        let vowel_sound = match first {
            'a' | 'i' => true,
            'e' => !(wl.starts_with("eu") || wl.starts_with("ew")),
            'o' => !(wl.starts_with("one") || wl.starts_with("once") || wl.starts_with("ou")),
            _ => false,
        };
        let consonant_sound = matches!(
            first,
            'b' | 'c' | 'd' | 'g' | 'j' | 'k' | 'p' | 'q' | 't' | 'v' | 'w' | 'y' | 'z'
        );
        let wrong = if la == "a" {
            vowel_sound
        } else {
            consonant_sound
        };
        if !wrong {
            continue;
        }
        let right = if la == "a" { "an" } else { "a" };
        let right = if art.chars().next().is_some_and(char::is_uppercase) {
            capitalise(right)
        } else {
            right.to_owned()
        };
        out.push((
            t[i].s..t[i].e,
            "en-a-an",
            format!("Brug \"{right}\" foran \"{w}\"."),
            vec![right],
        ));
    }
}

fn da_at_infinitive(cx: &Ctx, out: &mut Found) {
    let t = &cx.toks;
    for i in 0..t.len().saturating_sub(2) {
        if !is_word(t[i].kind) || !cx.is_plain_space_at(i + 1) || !is_word(t[i + 2].kind) {
            continue;
        }
        if lower(cx.word(i)) != "at" || cx.lang_at(t[i].s) != Some(Lang::Da) {
            continue;
        }
        let v = cx.word(i + 2);
        if v.chars().next().is_some_and(char::is_uppercase) || PRESENT_AMBIGUOUS.contains(&v) {
            continue;
        }
        let Some((inf, _)) = VERBS.iter().find(|(_, pres)| *pres == v) else {
            continue;
        };
        out.push((
            t[i + 2].s..t[i + 2].e,
            "da-at-infinitive",
            format!("Efter \"at\" bruges navnemåde: \"{inf}\"."),
            vec![(*inf).to_owned()],
        ));
    }
}

fn da_pronoun_infinitive(cx: &Ctx, out: &mut Found) {
    let t = &cx.toks;
    for i in 0..t.len().saturating_sub(2) {
        if !is_word(t[i].kind) || !cx.is_plain_space_at(i + 1) || !is_word(t[i + 2].kind) {
            continue;
        }
        let p = lower(cx.word(i));
        if !SUBJECTS.contains(&p.as_str()) || cx.lang_at(t[i].s) != Some(Lang::Da) {
            continue;
        }
        // The subject opens a sentence or a clause; anything else before it
        // may be a verb that has its subject after it ("Hvad skal jeg gøre").
        let opens = match i.checked_sub(1).map(|k| (k, t[k].kind)) {
            None => true,
            Some((_, Kind::Punct(c))) => {
                matches!(c, ',' | ';' | ':' | '.' | '!' | '?' | '"' | '“' | '(')
            }
            Some((k, Kind::Space)) => match k.checked_sub(1).map(|j| (j, t[j].kind)) {
                None => true,
                Some((_, Kind::Punct(c))) => {
                    matches!(c, ',' | ';' | ':' | '.' | '!' | '?' | '"' | '“' | '(')
                }
                Some((j, Kind::Word { .. })) => {
                    CLAUSE_STARTERS.contains(&lower(cx.word(j)).as_str())
                }
                _ => false,
            },
            _ => false,
        };
        if !opens {
            continue;
        }
        let v = cx.word(i + 2);
        let Some((_, pres)) = VERBS.iter().find(|(inf, _)| *inf == v) else {
            continue;
        };
        out.push((
            t[i + 2].s..t[i + 2].e,
            "da-pronoun-infinitive",
            format!(
                "Efter \"{}\" bruges udsagnsordets nutid: \"{pres}\".",
                cx.word(i)
            ),
            vec![(*pres).to_owned()],
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DA: Mode = Mode::Only(Lang::Da);
    const EN: Mode = Mode::Only(Lang::En);

    fn run(text: &str, mode: Mode) -> Vec<(&'static str, String, Vec<String>)> {
        check(text, &[(0..text.len(), mode)])
            .into_iter()
            .map(|i| {
                let covered: String = text.chars().skip(i.start).take(i.end - i.start).collect();
                (i.rule, covered, i.suggestions)
            })
            .collect()
    }

    fn rules(text: &str, mode: Mode) -> Vec<&'static str> {
        run(text, mode).into_iter().map(|r| r.0).collect()
    }

    fn fix(text: &str, mode: Mode) -> String {
        // Apply every first suggestion from the end.
        let mut chars: Vec<char> = text.chars().collect();
        let mut issues = check(text, &[(0..text.len(), mode)]);
        issues.reverse();
        for i in issues {
            let s: Vec<char> = i.suggestions[0].chars().collect();
            chars.splice(i.start..i.end, s);
        }
        chars.into_iter().collect()
    }

    #[test]
    fn repeated_word() {
        assert_eq!(
            run("Vi har det det samme.", DA),
            [("repeated-word", "det det".into(), vec!["det".into()])]
        );
        assert_eq!(fix("Det det er sandt.", DA), "Det er sandt.");
        assert_eq!(fix("This is the the end", EN), "This is the end");
        // Not repeats: emphasis, fixed phrases, a comma between, numbers, one letter.
        assert!(rules("Hun sagde ja ja og gik.", DA).is_empty());
        assert!(rules("He said that that was fine.", EN).is_empty());
        assert!(rules("Det er det, det handler om.", DA).is_empty());
        assert!(rules("Side 2 2 af 4.", DA).is_empty());
        assert!(rules("Vi vælger A A B.", DA).is_empty());
        assert!(rules("Brug GDPR GDPR som mærke.", DA).is_empty());
        // Unmarked text is checked too.
        assert_eq!(rules("og og", Mode::Mixed), ["repeated-word"]);
    }

    #[test]
    fn double_space() {
        assert_eq!(
            run("Det  er  sandt.", DA),
            [
                ("double-space", "  ".into(), vec![" ".into()]),
                ("double-space", "  ".into(), vec![" ".into()])
            ]
        );
        assert_eq!(fix("Ét  mellemrum.", DA), "Ét mellemrum.");
        // Indentation and trailing spaces are not this rule's business; a
        // single space and a tab are fine.
        assert!(rules("   Indrykket tekst.", DA).is_empty());
        assert!(rules("Slut.  ", DA).is_empty());
        assert!(rules("Ét mellemrum.", DA).is_empty());
        assert!(rules("Navn\tAdresse", DA).is_empty());
    }

    #[test]
    fn space_before_punct() {
        assert_eq!(
            run("Hvad nu , sagde hun .", DA),
            [
                ("space-before-punct", " ,".into(), vec![",".into()]),
                ("space-before-punct", " .".into(), vec![".".into()])
            ]
        );
        assert_eq!(fix("Er det sandt ? Ja !", DA), "Er det sandt? Ja!");
        assert_eq!(fix("Note : tekst", EN), "Note: tekst");
        // Not: ellipses, extensions, smileys, numbers, listings.
        for ok in [
            "Og så ... videre",
            "Gem som .odt eller .docx",
            "Hej ;) og :)",
            "Kl. 12 : 30",
            "Se bilag 3 .",
            "Det var godt :D",
            "x - , y",
            "Hej .NET og .com",
        ] {
            assert!(!rules(ok, DA).contains(&"space-before-punct"), "{ok}");
        }
    }

    #[test]
    fn sentence_capital() {
        assert_eq!(
            run("Han kom hjem. han spiste.", DA),
            [("sentence-capital", "han".into(), vec!["Han".into()])]
        );
        assert_eq!(
            fix("It works. it is fine! really? yes", EN),
            "It works. It is fine! Really? Yes"
        );
        // Abbreviations, numbers, initials, names with a small letter inside,
        // addresses, ellipses and Roman numerals are not sentence ends.
        for ok in [
            "Vi mødes kl. tolv i dag.",
            "Se f.eks. side 4.",
            "Den 3. januar kommer de.",
            "Medtag bl.a. hammer.",
            "Jf. stk. 2. afsnit",
            "Brug inkl. moms og ekskl. fragt.",
            "Vi købte en iPhone. iPhone er dyr.",
            "Gå til borger.dk. se der.",
            "Han sagde ... og gik.",
            "Kapitel XII. kapitlet slutter.",
            "Mr. smith kom.",
            "Etc. og så videre",
            "H. c. Andersen",
        ] {
            assert!(!rules(ok, DA).contains(&"sentence-capital"), "{ok}");
        }
    }

    #[test]
    fn english_lowercase_i() {
        assert_eq!(
            run("Then i went home and i slept.", EN),
            [
                ("en-lowercase-i", "i".into(), vec!["I".into()]),
                ("en-lowercase-i", "i".into(), vec!["I".into()])
            ]
        );
        assert_eq!(fix("i'm sure i'll go", EN), "I'm sure I'll go");
        // Danish "i" is a preposition; roman numerals and parentheses are lists.
        assert!(rules("Vi bor i København.", DA).is_empty());
        assert!(rules("Items (i) and (ii) apply; see i. below.", EN).is_empty());
        assert!(rules("The loop runs i, j and k.", EN).is_empty());
        assert!(rules("Use i for the index", EN).len() == 1);
        // Unmarked text: only in a sentence that is clearly English.
        assert!(rules("Vi bor i København og det er fint.", Mode::Mixed).is_empty());
        assert_eq!(
            rules("The cat and the dog said that i am here.", Mode::Mixed),
            ["en-lowercase-i"]
        );
    }

    #[test]
    fn english_a_an() {
        assert_eq!(
            run("It is a event and an dog.", EN),
            [
                ("en-a-an", "a".into(), vec!["an".into()]),
                ("en-a-an", "an".into(), vec!["a".into()])
            ]
        );
        assert_eq!(fix("A error and a email", EN), "An error and an email");
        // Right already, or not decidable by the first letter.
        for ok in [
            "a university and a European union",
            "a one-time offer, a unit",
            "an hour, an honest man, an MBA, an FBI agent",
            "a user and a useful tool",
            "an apple, an egg, an idea, an orange",
            "a dog, a cat",
            "Type a in the box",
            "a Apple",
        ] {
            assert!(rules(ok, EN).is_empty(), "{ok}: {:?}", run(ok, EN));
        }
        // Not Danish.
        assert!(rules("Det er a event", DA).is_empty());
    }

    #[test]
    fn danish_at_infinitive() {
        assert_eq!(
            run("Det er svært at går der.", DA),
            [("da-at-infinitive", "går".into(), vec!["gå".into()])]
        );
        assert_eq!(
            fix("Han begyndte at skriver. At tager tid.", DA),
            "Han begyndte at skrive. At tage tid."
        );
        for ok in [
            "Det er svært at gå der.",
            "Han sagde, at han kommer.",
            "Vi ved, at brugerne kommer.",
            "Han siger, at bruger og administrator skal logge ind.",
            "at the end of the day",
            "Det betyder, at der er en lærer.",
        ] {
            assert!(!rules(ok, DA).contains(&"da-at-infinitive"), "{ok}");
        }
        // English "at" in unmarked text is left alone.
        assert!(rules("Look at gets what it needs, and the rest", Mode::Mixed).is_empty());
        // Unmarked but clearly Danish: the rule speaks.
        assert_eq!(
            rules("Det er ikke nemt at kommer og vi ved det.", Mode::Mixed),
            ["da-at-infinitive"]
        );
        assert!(rules("They said at kommer", EN).is_empty());
    }

    #[test]
    fn danish_pronoun_infinitive() {
        assert_eq!(
            run("Jeg gå hjem, og vi spise nu.", DA),
            [
                ("da-pronoun-infinitive", "gå".into(), vec!["går".into()]),
                (
                    "da-pronoun-infinitive",
                    "spise".into(),
                    vec!["spiser".into()]
                )
            ]
        );
        assert_eq!(
            fix("Hvis du komme, så ring.", DA),
            "Hvis du kommer, så ring."
        );
        for ok in [
            "Hvad skal jeg gøre?",
            "Kan vi se det?",
            "Det vil jeg gerne se.",
            "Må jeg bede om ro.",
            "Vil du blive?",
            "Så får jeg se.",
            "Jeg vil gerne gå.",
            "Han kan komme i morgen.",
            "Nu skal vi spise.",
            "De fleste gå hjem.",
        ] {
            assert!(!rules(ok, DA).contains(&"da-pronoun-infinitive"), "{ok}");
        }
    }

    #[test]
    fn language_routing() {
        let t = "Det er et fint hus. i went to a event. Han gå.";
        // Marked as no language: nothing.
        assert!(rules(t, Mode::Off).is_empty());
        // Danish text gets no English rules, English no Danish ones.
        assert_eq!(rules(t, DA), ["sentence-capital", "da-pronoun-infinitive"]);
        assert_eq!(rules(t, EN), ["sentence-capital", "en-a-an"]);
        // A run in the middle is routed by its own mode; Off is silent.
        let text = "Han gå hjem. i am a event. Han gå.";
        let split = text.find("i am").unwrap();
        let end = text.find(" Han gå.").unwrap() + 1;
        let modes = [
            (0..split, DA),
            (split..end, EN),
            (end..text.len(), Mode::Off),
        ];
        let got: Vec<&str> = check(text, &modes).iter().map(|i| i.rule).collect();
        assert_eq!(
            got,
            ["da-pronoun-infinitive", "sentence-capital", "en-a-an"]
        );
    }

    #[test]
    fn offsets_are_characters() {
        // "æble" is 5 bytes, 4 characters: the range counts characters.
        let t = "Æble  og æble";
        let i = check_unmarked(t);
        assert_eq!((i[0].start, i[0].end), (4, 6));
        assert_eq!(guess("Vi har det og jeg kan ikke"), Some(Lang::Da));
        assert_eq!(guess("The cat is on the mat"), Some(Lang::En));
        assert_eq!(guess("Hello"), None);
    }
}
