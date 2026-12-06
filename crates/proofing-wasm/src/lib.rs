// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Spell checking for the browser (published as `@skriv/proofing`).
//!
//! ADR 0009: every word is checked against the Danish and the English
//! dictionary and is correct if either knows it. The dictionaries are
//! Hunspell-format files handed in as bytes; nothing is bundled. The
//! `proofing` crate does the work (spellbook underneath); this crate is the
//! JavaScript-facing shell: no language detection, offsets in characters
//! (what the editor's positions are), and bounded suggestions.

use std::collections::HashSet;

use skriv_proofing::lang::{Mode, mode_runs};
use skriv_proofing::spell::{self, Dictionary, Speller};
use skriv_proofing::{Lang, grammar, text};
use wasm_bindgen::prelude::*;

/// Words longer than this get no suggestions at all. (How long a word the
/// suggester searches whole is `skriv_proofing::spell::suggest_bounded`'s.)
const SUGGEST_MAX_CHARS: usize = 40;

/// The Danish and English dictionaries and what to do with them.
#[wasm_bindgen]
pub struct Proofer {
    pending: [Option<Dictionary>; 2],
    speller: Option<Speller>,
    /// The personal dictionary, lower case: words that are right.
    personal: HashSet<String>,
}

impl Default for Proofer {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl Proofer {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Proofer {
        Proofer {
            pending: [None, None],
            speller: None,
            personal: HashSet::new(),
        }
    }

    /// Load one language's dictionary (`"da"` or `"en"`) from the bytes of
    /// its `.aff` and `.dic` files (UTF-8). The checker is ready once both
    /// are loaded. `da_DK.dic`'s three lines with a bare slash are escaped
    /// in memory; the file is not touched.
    pub fn load(&mut self, lang: &str, aff: &[u8], dic: &[u8]) -> Result<(), String> {
        let lang = Lang::from_code(lang).ok_or_else(|| format!("unknown language {lang:?}"))?;
        let aff = std::str::from_utf8(aff).map_err(|e| format!("aff: {e}"))?;
        let dic = std::str::from_utf8(dic).map_err(|e| format!("dic: {e}"))?;
        self.pending[lang.index()] = Some(spell::load_dictionary(aff, dic)?);
        if self.pending.iter().all(Option::is_some) {
            let [da, en] = std::mem::take(&mut self.pending);
            if let (Some(da), Some(en)) = (da, en) {
                self.speller = Some(Speller::new(da, en));
            }
        }
        Ok(())
    }

    /// Both dictionaries are loaded.
    pub fn ready(&self) -> bool {
        self.speller.is_some()
    }

    /// Whether `word` is correct in Danish or English. True until ready.
    pub fn check(&self, word: &str) -> bool {
        let Some(s) = &self.speller else { return true };
        Lang::ALL.iter().any(|&l| s.check_word(word, false, l))
    }

    /// Whether `word` is correct in `lang` alone (tests).
    #[cfg(test)]
    fn check_in(&self, word: &str, lang: Lang) -> bool {
        self.speller
            .as_ref()
            .is_none_or(|s| s.check_word(word, false, lang))
    }

    /// The personal dictionary: words that are right whatever the
    /// dictionaries say (compared without regard to case). Replaces the
    /// earlier list.
    pub fn set_personal(&mut self, words: Vec<String>) {
        self.personal = words.iter().map(|w| w.to_lowercase()).collect();
    }

    /// Up to `n` suggestions for a misspelled word: Danish first, then
    /// English. Each language is asked once, in bounded time (a long Danish
    /// compound is searched in parts); very long words are not asked at all,
    /// and a word the dictionaries accept has nothing to suggest.
    pub fn suggest(&self, word: &str, n: u32) -> Vec<String> {
        self.suggest_in(word, n, 0)
    }

    /// [`Proofer::suggest`] for text in a language mark (`mode`: 0 none, 1
    /// Danish, 2 English): only that language's dictionary is asked.
    pub fn suggest_in(&self, word: &str, n: u32, mode: u32) -> Vec<String> {
        let n = n as usize;
        let len = word.chars().count();
        let Some(s) = &self.speller else {
            return Vec::new();
        };
        if n == 0 || len == 0 || len > SUGGEST_MAX_CHARS {
            return Vec::new();
        }
        let langs = Mode::from_code(mode).langs();
        if langs.iter().any(|&l| s.check_word(word, false, l)) {
            return Vec::new();
        }
        let ask = |lang: Lang| {
            if langs.contains(&lang) {
                s.suggest(word, lang)
            } else {
                Vec::new()
            }
        };
        // Nearest first across both, Danish first on a tie.
        spell::rank(word, &[ask(Lang::Da), ask(Lang::En)], n)
    }

    /// The misspelled words of a paragraph as `[start, end, start, end, …]`
    /// in characters (code points, as the editor counts), end exclusive.
    /// Numbers, words with digits, ALL-CAPS abbreviations, single letters
    /// and addresses are not checked.
    pub fn misspelled(&self, paragraph: &str) -> Vec<u32> {
        self.misspelled_in(paragraph, &[])
    }

    /// [`Proofer::misspelled`] with language marks: `runs` is `[start, end,
    /// mode, …]` in characters, mode 1 Danish, 2 English, 3 not checked (no
    /// language, or one without a dictionary), 0 unmarked. Text no run
    /// covers is unmarked: checked against both languages. A Danish run is
    /// checked only against Danish, an English one only against English.
    pub fn misspelled_in(&self, paragraph: &str, runs: &[u32]) -> Vec<u32> {
        let Some(s) = &self.speller else {
            return Vec::new();
        };
        let modes = mode_runs(paragraph, runs);
        let mut out = Vec::new();
        // Words come in order: walk the characters once.
        let mut chars = 0u32;
        let mut at = 0usize;
        // The runs are in order too: a moving index, not a search per word.
        let mut run = 0usize;
        for w in text::words(paragraph) {
            if w.skip.is_some() {
                continue;
            }
            while run < modes.len() && modes[run].0.end <= w.range.start {
                run += 1;
            }
            let langs = modes
                .get(run)
                .filter(|(r, _)| r.contains(&w.range.start))
                .map_or(Mode::Mixed, |(_, m)| *m)
                .langs();
            if langs.is_empty()
                || s.check(paragraph, &w, langs)
                || (!self.personal.is_empty()
                    && self
                        .personal
                        .contains(&paragraph[w.range.clone()].to_lowercase()))
            {
                continue;
            }
            chars += paragraph[at..w.range.start].chars().count() as u32;
            let len = paragraph[w.range.clone()].chars().count() as u32;
            out.push(chars);
            out.push(chars + len);
            chars += len;
            at = w.range.end;
        }
        out
    }

    /// The grammar issues of a paragraph (language marks as in
    /// [`Proofer::misspelled_in`]) as JSON: `[{"a": start, "b": end, "rule":
    /// id, "msg": message, "sug": [replacements]}, …]`, in characters.
    pub fn grammar(&self, paragraph: &str, runs: &[u32]) -> String {
        let modes = mode_runs(paragraph, runs);
        let mut out = String::from("[");
        for (k, i) in grammar::check(paragraph, &modes).iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"a\":{},\"b\":{},\"rule\":{},\"msg\":{},\"sug\":[",
                i.start,
                i.end,
                quote(i.rule),
                quote(&i.message)
            ));
            for (j, s) in i.suggestions.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                out.push_str(&quote(s));
            }
            out.push_str("]}");
        }
        out.push(']');
        out
    }
}

/// `s` as a JSON string.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DA_AFF: &str =
        "SET UTF-8\nFLAG num\nTRY esrntliadkogmufbvphæøå\nSFX 1 Y 1\nSFX 1 0 n .\n";
    const DA_DIC: &str = "5\nkommune/1\nhus\n\"A/S\"\nf.eks.\nåbent\n";
    const EN_AFF: &str = "SET UTF-8\nTRY esianrtolcdugmphbyfvkwzESIANRTOLCDUGMPHBYFVKWZ'\n";
    const EN_DIC: &str = "3\nhouse\nreceive\nmunicipality\n";

    fn toy() -> Proofer {
        let mut p = Proofer::new();
        assert!(!p.ready());
        p.load("da", DA_AFF.as_bytes(), DA_DIC.as_bytes()).unwrap();
        assert!(!p.ready());
        p.load("en", EN_AFF.as_bytes(), EN_DIC.as_bytes()).unwrap();
        assert!(p.ready());
        p
    }

    fn words_of(t: &str, r: &[u32]) -> Vec<String> {
        let chars: Vec<char> = t.chars().collect();
        r.chunks(2)
            .map(|c| chars[c[0] as usize..c[1] as usize].iter().collect())
            .collect()
    }

    #[test]
    fn either_language_accepts_a_word() {
        let p = toy();
        assert!(p.check("kommunen")); // Danish
        assert!(p.check("house")); // English
        assert!(!p.check("kommmune"));
    }

    #[test]
    fn ranges_are_in_characters_with_danish_letters() {
        let p = toy();
        // "åbent" is known; "æblr" and "Øster" are not. Characters, not bytes.
        let t = "Det åbent hus æblr og Øster huss";
        assert_eq!(
            words_of(t, &p.misspelled(t)),
            ["Det", "æblr", "og", "Øster", "huss"]
        );
    }

    #[test]
    fn skips_numbers_acronyms_addresses() {
        let p = toy();
        assert!(
            p.misspelled("BR18 GDPR 12 http://xx.dk a@b.dk hus")
                .is_empty()
        );
    }

    #[test]
    fn language_marks_pick_the_dictionary() {
        let p = toy();
        let t = "hus house hus house";
        // Unmarked: either dictionary is enough.
        assert!(p.misspelled(t).is_empty());
        // Characters 0..9 Danish: "house" is not Danish. 10..19 English.
        let runs = [0, 9, 1, 10, 19, 2];
        assert_eq!(words_of(t, &p.misspelled_in(t, &runs)), ["house", "hus"]);
        // Not checked at all.
        assert!(p.misspelled_in("xyzzy qqq", &[0, 9, 3]).is_empty());
        assert_eq!(p.misspelled_in("xyzzy", &[]).len(), 2);
        // Suggestions come from the marked language only.
        assert!(p.suggest_in("huss", 5, 1).contains(&"hus".to_string()));
        assert!(!p.suggest_in("huss", 5, 2).contains(&"hus".to_string()));
        assert!(p.suggest_in("huss", 5, 3).is_empty());
    }

    #[test]
    fn personal_words_are_right() {
        let mut p = toy();
        assert_eq!(words_of("Birk hus", &p.misspelled("Birk hus")), ["Birk"]);
        p.set_personal(vec!["birk".into()]);
        assert!(p.misspelled("Birk hus birk").is_empty());
        // Removing the word brings the flag back; the list is replaced.
        p.set_personal(vec![]);
        assert_eq!(p.misspelled("Birk").len(), 2);
    }

    #[test]
    fn grammar_is_json_in_characters() {
        let p = toy();
        let g = p.grammar("Æble  og \"x\" x", &[]);
        assert_eq!(
            g,
            r#"[{"a":4,"b":6,"rule":"double-space","msg":"To mellemrum i træk.","sug":[" "]}]"#
        );
        assert_eq!(p.grammar("Det er fint.", &[]), "[]");
        // Language marks route the rules: "i" is English only.
        let t = "then i went";
        assert_eq!(p.grammar(t, &[]), "[]");
        assert!(p.grammar(t, &[0, 11, 2]).contains("en-lowercase-i"));
        assert_eq!(p.grammar(t, &[0, 11, 3]), "[]");
    }

    #[test]
    fn bad_input_is_an_error() {
        let mut p = Proofer::new();
        assert!(p.load("fr", b"", b"").is_err());
        assert!(p.load("da", &[0xff], b"").is_err());
    }

    #[test]
    fn suggestions_are_bounded_and_ranked() {
        let p = toy();
        let s = p.suggest("komune", 5);
        assert_eq!(s.first().map(String::as_str), Some("kommune"));
        assert!(p.suggest("komune", 0).is_empty());
        assert!(p.suggest(&"x".repeat(41), 5).is_empty());
        // A word the dictionaries accept has nothing to suggest, in the
        // language that accepts it or by the marks that allow it.
        assert!(p.suggest("kommunen", 5).is_empty());
        assert!(p.suggest("house", 5).is_empty());
        assert!(p.suggest_in("house", 5, 2).is_empty());
    }

    /// The moving index over the language runs gives what a search of them
    /// for each word would: the words of a paragraph of many short runs.
    #[test]
    fn many_runs_mark_each_word() {
        let p = toy();
        // "hus house" repeated; runs alternate Danish, English, not checked
        // and unmarked, with gaps between them.
        let t = "hus house huss housee ".repeat(40);
        let mut runs = Vec::new();
        let (mut at, mut k) = (0u32, 0u32);
        let n = t.chars().count() as u32;
        while at + 7 < n {
            runs.extend([at, at + 5 + k % 3, [1, 2, 3, 0][(k % 4) as usize]]);
            at += 7 + k % 2;
            k += 1;
        }
        let got = p.misspelled_in(&t, &runs);
        // The reference: each word looked up in the runs on its own.
        let chars: Vec<char> = t.chars().collect();
        let mut want = Vec::new();
        let mut i = 0usize;
        while i < chars.len() {
            if !chars[i].is_alphabetic() {
                i += 1;
                continue;
            }
            let start = i;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            let w: String = chars[start..i].iter().collect();
            let mode = runs
                .chunks(3)
                .find(|r| (r[0] as usize) <= start && start < r[1] as usize)
                .map_or(0, |r| r[2]);
            let ok = match mode {
                1 => p.check_in(&w, Lang::Da),
                2 => p.check_in(&w, Lang::En),
                3 => true,
                _ => p.check(&w),
            };
            if !ok {
                want.extend([start as u32, i as u32]);
            }
        }
        assert!(!want.is_empty());
        assert_eq!(got, want);
    }

    /// The real dictionaries, when fetched (`crates/proofing/fetch-dicts.sh`).
    fn real() -> Option<Proofer> {
        let dir = skriv_proofing::dicts_dir()?;
        let mut p = Proofer::new();
        for (lang, name) in [("da", "da_DK"), ("en", "en_US")] {
            let aff = std::fs::read(dir.join(format!("{name}.aff"))).ok()?;
            let dic = std::fs::read(dir.join(format!("{name}.dic"))).ok()?;
            p.load(lang, &aff, &dic).unwrap();
        }
        Some(p)
    }

    #[test]
    fn real_dictionaries() {
        let Some(p) = real() else {
            eprintln!("skipped: dictionaries not fetched");
            return;
        };
        assert!(p.check("kommunen"));
        assert!(p.check("sagsbehandlingstid")); // Danish compound
        assert!(p.check("municipality"));
        assert!(!p.check("kommunne"));
        let s = p.suggest("kommunne", 5);
        assert_eq!(s.first().map(String::as_str), Some("kommune"), "{s:?}");
        let s = p.suggest("recieve", 5);
        assert!(s.len() <= 5);
        // Ranked across both: an English typo's fix comes first, ahead of
        // the Danish compounds one letter away ("redieve", "tuntill").
        for (typo, fix) in [
            ("recieve", "receive"),
            ("untill", "until"),
            ("begining", "beginning"),
            ("adress", "address"),
            ("teh", "the"),
            ("sagsbehandlng", "sagsbehandling"),
        ] {
            let s = p.suggest(typo, 5);
            assert_eq!(s.first().map(String::as_str), Some(fix), "{typo}: {s:?}");
        }
        assert!(s.len() <= 5);
        // Mixed text with Danish letters: the typo is the only flag.
        let t = "Kommunen i København har åbnet på Østerbro, med blåbærgrød og a deadlne.";
        assert_eq!(words_of(t, &p.misspelled(t)), ["deadlne"]);
        // A language mark makes the check strict: an English word in Danish
        // text is flagged, a Danish word in English text too.
        let t = "Kommunen has a municipality";
        let n = t.chars().count() as u32;
        assert!(p.misspelled(t).is_empty());
        assert_eq!(
            words_of(t, &p.misspelled_in(t, &[0, n, 1])),
            ["municipality"]
        );
        assert_eq!(words_of(t, &p.misspelled_in(t, &[0, n, 2])), ["Kommunen"]);
        // A flagged word after Danish letters has the right character range.
        let t = "Blåbærgrød og kommunne";
        assert_eq!(p.misspelled(t), [14, 22]);
    }
}
