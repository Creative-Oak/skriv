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

use skriv_proofing::Lang;
use skriv_proofing::spell::{self, Dictionary, Speller};
use skriv_proofing::text;
use wasm_bindgen::prelude::*;

/// Words longer than this get no n-gram suggestions: the suggester's slow
/// cases are long compounds (Spike 6: up to 4 s per word in wasm).
const NGRAM_MAX_CHARS: usize = 18;
/// Words longer than this get no suggestions at all.
const SUGGEST_MAX_CHARS: usize = 40;

/// The Danish and English dictionaries and what to do with them.
#[wasm_bindgen]
pub struct Proofer {
    pending: [Option<Dictionary>; 2],
    speller: Option<Speller>,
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

    /// Up to `n` suggestions for a misspelled word: Danish first, then
    /// English. Each language is asked once; long words skip the slow
    /// n-gram search, very long ones are not asked at all.
    pub fn suggest(&self, word: &str, n: u32) -> Vec<String> {
        let n = n as usize;
        let len = word.chars().count();
        let Some(s) = &self.speller else {
            return Vec::new();
        };
        if n == 0 || len == 0 || len > SUGGEST_MAX_CHARS {
            return Vec::new();
        }
        let ask = |lang: Lang| {
            let mut out = Vec::new();
            s.dict(lang)
                .suggester()
                .with_ngram_suggestions(len <= NGRAM_MAX_CHARS)
                .suggest(word, &mut out);
            out
        };
        // Nearest first across both, Danish first on a tie.
        spell::rank(word, &[ask(Lang::Da), ask(Lang::En)], n)
    }

    /// The misspelled words of a paragraph as `[start, end, start, end, …]`
    /// in characters (code points, as the editor counts), end exclusive.
    /// Numbers, words with digits, ALL-CAPS abbreviations, single letters
    /// and addresses are not checked.
    pub fn misspelled(&self, paragraph: &str) -> Vec<u32> {
        let Some(s) = &self.speller else {
            return Vec::new();
        };
        let mut out = Vec::new();
        // Words come in order: walk the characters once.
        let mut chars = 0u32;
        let mut at = 0usize;
        for w in text::words(paragraph) {
            if w.skip.is_some() || s.check(paragraph, &w, &Lang::ALL) {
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
        // A flagged word after Danish letters has the right character range.
        let t = "Blåbærgrød og kommunne";
        assert_eq!(p.misspelled(t), [14, 22]);
    }
}
