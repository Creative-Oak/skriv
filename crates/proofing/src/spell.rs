// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Spell checking with Hunspell-format dictionaries, through spellbook
//! (a Rust port of Nuspell's checker and suggester, MPL-2.0).

use std::ops::Range;
use std::path::Path;

use crate::lang::Lang;
use crate::text::{self, Word};

pub type Dictionary = spellbook::Dictionary;

/// Load a Hunspell `.aff`/`.dic` pair.
///
/// `da_DK.dic` (Stavekontrolden 2.9.101) lists three words with an
/// unescaped slash (`"A/S"`, `"c/o"`, `"I/S"`); Hunspell reads `S"` as an
/// unknown flag and carries on, spellbook refuses the file. Slashes whose
/// "flags" aren't valid numeric flags are escaped before parsing. The
/// suggester's tables are cut down too, for a bounded search (see
/// [`limit_suggester`]).
pub fn load_dictionary(aff: &str, dic: &str) -> Result<Dictionary, String> {
    let numeric = aff
        .lines()
        .any(|l| l.split_whitespace().collect::<Vec<_>>() == ["FLAG", "num"]);
    let dic = if numeric {
        escape_bad_slashes(dic)
    } else {
        dic.to_string()
    };
    spellbook::Dictionary::new(&limit_suggester(aff), &dic).map_err(|e| format!("{e:?}"))
}

/// How many letters of the `TRY` line the suggester gets to insert and
/// substitute. `TRY` is only read by the suggester, which checks every
/// letter at every position of the word; da_DK lists over a hundred, most
/// of them accents and capitals nobody mistypes. The line is in order of
/// use, so its start is what matters.
const TRY_MAX_CHARS: usize = 26;
/// How many letters of each `MAP` group (letters taken for one another:
/// "eéèêë…") are kept: the plain letter and its commonest accent. The
/// suggester tries every combination of a word's letters in their groups,
/// and da_DK's groups of a dozen or more make that most of the time of a
/// suggestion, seconds for a long word; two keep "ide" to "idé".
const MAP_GROUP_MAX_CHARS: usize = 2;

/// `aff` with what only the suggester reads cut down to a size it can
/// search in a fixed time: the `TRY` line and the `MAP` groups.
fn limit_suggester(aff: &str) -> String {
    let mut out = String::with_capacity(aff.len());
    for line in aff.lines() {
        if let Some(letters) = line.strip_prefix("TRY ") {
            out.push_str("TRY ");
            out.extend(letters.chars().take(TRY_MAX_CHARS));
        } else if let Some(group) = line.strip_prefix("MAP ")
            && !group.starts_with(|c: char| c.is_ascii_digit() || c == '(')
        {
            // The group ends at a comment or at the end of the line.
            let group = group.split(['#', ' ', '\t']).next().unwrap_or("");
            out.push_str("MAP ");
            out.extend(group.chars().take(MAP_GROUP_MAX_CHARS));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn escape_bad_slashes(dic: &str) -> String {
    let mut out = String::with_capacity(dic.len() + 64);
    for line in dic.lines() {
        let end = line.find(['\t', ' ']).unwrap_or(line.len());
        let head = &line[..end];
        if let Some(i) = head.find('/') {
            let flags = &head[i + 1..];
            if !flags.chars().all(|c| c.is_ascii_digit() || c == ',') {
                out.push_str(&head[..i]);
                out.push_str("\\/");
                out.push_str(flags);
                out.push_str(&line[end..]);
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Load `<dir>/<name>.aff` and `<dir>/<name>.dic`.
pub fn load_from_dir(dir: &Path, name: &str) -> Result<Dictionary, String> {
    let aff =
        std::fs::read_to_string(dir.join(format!("{name}.aff"))).map_err(|e| e.to_string())?;
    let dic =
        std::fs::read_to_string(dir.join(format!("{name}.dic"))).map_err(|e| e.to_string())?;
    load_dictionary(&aff, &dic)
}

/// A misspelled word in a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    pub range: Range<usize>,
    pub word: String,
}

/// The Danish and English dictionaries.
pub struct Speller {
    dicts: [Dictionary; 2],
}

impl Speller {
    pub fn new(da: Dictionary, en: Dictionary) -> Self {
        Speller { dicts: [da, en] }
    }

    /// `da_DK` and `en_US` from [`crate::dicts_dir`], if fetched.
    pub fn from_default_dir() -> Option<Result<Self, String>> {
        let dir = crate::dicts_dir()?;
        Some((|| {
            Ok(Speller::new(
                load_from_dir(&dir, "da_DK")?,
                load_from_dir(&dir, "en_US")?,
            ))
        })())
    }

    pub fn dict(&self, lang: Lang) -> &Dictionary {
        &self.dicts[lang.index()]
    }

    /// Whether `word` is correct in `lang`. A word followed by a full stop
    /// is also tried with the stop, for abbreviations ("f.eks.", "jf.").
    pub fn check_word(&self, word: &str, dot: bool, lang: Lang) -> bool {
        let d = self.dict(lang);
        let word = word.trim_end_matches('\u{00AD}');
        if d.check(word) {
            return true;
        }
        if dot && d.check(&format!("{word}.")) {
            return true;
        }
        // Typographic apostrophe: en_US maps it with ICONV, da_DK doesn't.
        if word.contains('’') && d.check(&word.replace('’', "'")) {
            return true;
        }
        // Possessive of a name or abbreviation: "KL's", "Aarhus'".
        if lang == Lang::Da
            && let Some(stem) = word
                .strip_suffix("'s")
                .or_else(|| word.strip_suffix("’s"))
                .or_else(|| word.strip_suffix('\''))
            && !stem.is_empty()
            && d.check(stem)
        {
            return true;
        }
        false
    }

    /// Whether `w` (a word of `text`) is correct in any of `langs`.
    pub fn check(&self, text: &str, w: &Word, langs: &[Lang]) -> bool {
        let word = &text[w.range.clone()];
        langs.iter().any(|&l| self.check_word(word, w.dot, l))
    }

    /// Misspelled words of a paragraph, each word checked against the
    /// languages `langs_for(word)` returns (accepted if any accepts it).
    pub fn check_text_with<'a>(
        &self,
        text: &str,
        mut langs_for: impl FnMut(&Word) -> &'a [Lang],
    ) -> Vec<Flag> {
        text::words(text)
            .into_iter()
            .filter(|w| w.skip.is_none())
            .filter(|w| !self.check(text, w, langs_for(w)))
            .map(|w| Flag {
                word: text[w.range.clone()].to_string(),
                range: w.range,
            })
            .collect()
    }

    /// Misspelled words of a paragraph in one language.
    pub fn check_text(&self, text: &str, lang: Lang) -> Vec<Flag> {
        let langs = [lang];
        self.check_text_with(text, |_| &langs)
    }

    /// Suggestions for a misspelled word, best first, in bounded time: see
    /// [`suggest_bounded`].
    pub fn suggest(&self, word: &str, lang: Lang) -> Vec<String> {
        suggest_bounded(self.dict(lang), word, lang)
    }
}

/// Words up to this many characters get the suggester's full search.
const WHOLE_MAX_CHARS: usize = 10;
/// Words up to this many characters get the n-gram search, when the edits
/// of the word are no word. It walks the whole word list, tens of
/// milliseconds a time in Danish, and finds words several edits away: so
/// it is the last resort of a short word.
const NGRAM_MAX_CHARS: usize = 8;
/// The longest stretch of a long Danish word handed to the suggester.
const PART_MAX_CHARS: usize = 10;
/// What the stretches tried for one long word may cost in all, a stretch of
/// `n` characters costing `n * n / 4` (the suggester's work grows faster
/// than the length: more places to edit, each edit a longer word to check;
/// a unit is about a millisecond of Danish, native: 12 characters
/// cost 36).
const PART_BUDGET: usize = 48;
/// How long a valid beginning or end of a long word is looked for.
const SCAN_MAX_CHARS: usize = 20;
/// How many stretches of a long word are tried.
const SPLITS_MAX: usize = 6;
/// How many of the suggester's answers for one stretch are put back and
/// checked against the dictionary (it answers best first).
const VERIFY_PER_STRETCH: usize = 5;
/// How many recombined candidates are checked in all: the check of a long
/// word is the slow one.
const VERIFY_MAX: usize = 24;

/// Suggestions for a misspelled word whose cost has a fixed upper bound,
/// whatever the word: nothing here reads a clock, so it holds in wasm too.
///
/// spellbook's suggester has no budget, and on a Danish compound it runs
/// for seconds: every edit of the word is checked as a possible compound,
/// and the check of a long word is slow. So a short word gets the whole
/// search, and a long one is split: where its beginning and end are words
/// of their own, only the stretch between them can hold the slip. That
/// stretch is the suggester's input, and each answer is put back between
/// the beginning and the end and kept if the dictionary accepts the whole.
pub fn suggest_bounded(dict: &Dictionary, word: &str, lang: Lang) -> Vec<String> {
    let chars = word.chars().count();
    if chars <= WHOLE_MAX_CHARS || lang != Lang::Da {
        let mut out = Vec::new();
        dict.suggester()
            .with_ngram_suggestions(false)
            .suggest(word, &mut out);
        if out.is_empty() && chars <= NGRAM_MAX_CHARS {
            dict.suggester()
                .with_ngram_suggestions(true)
                .suggest(word, &mut out);
        }
        return out;
    }
    suggest_long(dict, word)
}

/// [`suggest_bounded`] for a word too long to search whole.
fn suggest_long(dict: &Dictionary, word: &str) -> Vec<String> {
    // Byte offset of each character, and of the end.
    let at: Vec<usize> = word
        .char_indices()
        .map(|(i, _)| i)
        .chain([word.len()])
        .collect();
    let n = at.len() - 1;
    let scan = SCAN_MAX_CHARS.min(n - 2);
    // A word of its own, or one with a linking `s` or `e` taken off
    // ("arbejds-"), at the end of a beginning or the start of an end.
    let is_word = |s: &str, link: Option<&str>| {
        dict.check(s) || link.is_some_and(|l| l.chars().count() > 1 && dict.check(l))
    };
    // Beginnings and ends, in characters; nothing is the empty beginning.
    let begins: Vec<usize> = std::iter::once(0)
        .chain((2..=scan).filter(|&k| {
            let s = &word[..at[k]];
            is_word(s, s.strip_suffix(['s', 'e']))
        }))
        .collect();
    let ends: Vec<usize> = std::iter::once(0)
        .chain((2..=scan).filter(|&k| {
            let s = &word[at[n - k]..];
            is_word(s, s.strip_prefix(['s', 'e']))
        }))
        .collect();
    // The stretches between a beginning and an end: those with only one of
    // them first (the slip is in the other half), then those with both (it
    // is in the middle); the shortest first, since the more of the word is
    // known to be right, the likelier the slip is in the rest. Little words
    // ("ko", "en") are in too many words to count as a beginning or an end
    // beside another.
    let mut stretches: Vec<(bool, bool, usize, usize, usize)> = Vec::new();
    for &b in &begins {
        for &e in &ends {
            let both = b > 0 && e > 0;
            if b + e + 2 <= n && n - b - e <= PART_MAX_CHARS && (!both || (b >= 3 && e >= 3)) {
                // A stretch of a letter or two is seldom the whole slip: last.
                let len = n - b - e;
                stretches.push((both, len < 3, len, b, e));
            }
        }
    }
    stretches.sort();
    let mut out: Vec<String> = Vec::new();
    let (mut budget, mut tried, mut verified) = (PART_BUDGET, 0, 0);
    for (_, _, _, b, e) in stretches {
        let (head, mid, tail) = (&word[..at[b]], &word[at[b]..at[n - e]], &word[at[n - e]..]);
        // The slip may be in the part before a linking `s` or `e` ("afdelig"
        // in "afdeligsleder"): which is no word of its own with the link.
        let link = mid
            .strip_suffix(['s', 'e'])
            .filter(|m| e > 0 && m.chars().count() >= 2);
        let parts = std::iter::once((mid, "")).chain(link.map(|m| (m, &mid[m.len()..])));
        for (part, link) in parts {
            let cost = (part.chars().count().pow(2) / 4).max(1);
            if tried == SPLITS_MAX || cost > budget {
                continue;
            }
            tried += 1;
            budget -= cost;
            let mut fixes = Vec::new();
            dict.suggester()
                .with_ngram_suggestions(false)
                .suggest(part, &mut fixes);
            // A space or a hyphen makes two words: the dictionary, which
            // checks one, would refuse what is not wrong.
            fixes.retain(|f| f != part && !f.contains([' ', '-']));
            for fix in fixes.into_iter().take(VERIFY_PER_STRETCH) {
                if verified == VERIFY_MAX {
                    return out;
                }
                verified += 1;
                let whole = format!("{head}{fix}{link}{tail}");
                if whole != word && dict.check(&whole) && !out.contains(&whole) {
                    out.push(whole);
                }
            }
        }
    }
    if out.len() < ENOUGH {
        // What the stretches spent comes off what the edits may spend, down
        // to half: the two together have a bound too.
        let checks = SLIP_CHECKS_TIMES_CHARS * (PART_BUDGET + budget) / (2 * PART_BUDGET);
        for w in common_slips(dict, word, checks / n) {
            if !out.contains(&w) {
                out.push(w);
            }
        }
    }
    out
}

/// The word's own slips are tried, when the stretches found fewer than this
/// many words: a long word of one piece has no stretches.
const ENOUGH: usize = 3;
/// The most checks of whole edits of a long word, times its length in
/// characters: the check of a long word is slow (a compound is looked for
/// in it), so the longer the word the fewer edits are tried.
const SLIP_CHECKS_TIMES_CHARS: usize = 4500;
/// The letters most often missing from a word, most often first.
const MISSING: &str = "eaoinrstdlkgmuvbhfpjyå";

/// Words one common slip from `word`, a few edits tried in order of how
/// likely they are, no more than `checks` of them: two letters swapped, one
/// left out, one doubled, one a neighbour key on the keyboard, one of the
/// common letters left out. The suggester does all the edits there are with
/// every letter of the alphabet, and takes seconds for a long word.
fn common_slips(dict: &Dictionary, word: &str, checks: usize) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    let n = chars.len();
    let mut budget = checks;
    let mut out: Vec<String> = Vec::new();
    let mut try_word = |cand: Vec<char>, out: &mut Vec<String>| {
        if budget == 0 {
            return false;
        }
        budget -= 1;
        let cand: String = cand.into_iter().collect();
        if cand != word && !out.contains(&cand) && dict.check(&cand) {
            out.push(cand);
        }
        true
    };
    // Two neighbouring letters swapped.
    for i in 0..n - 1 {
        if chars[i] != chars[i + 1] {
            let mut c = chars.clone();
            c.swap(i, i + 1);
            if !try_word(c, &mut out) {
                return out;
            }
        }
    }
    // A letter left out (it was typed twice or by mistake).
    for i in 0..n {
        let mut c = chars.clone();
        c.remove(i);
        if !try_word(c, &mut out) {
            return out;
        }
    }
    // A letter on a neighbouring key.
    for i in 0..n {
        for &k in key_neighbours(chars[i]) {
            let mut c = chars.clone();
            c[i] = k;
            if !try_word(c, &mut out) {
                return out;
            }
        }
    }
    // A letter missing: a doubled one first, then the common ones.
    for i in 0..n {
        let mut c = chars.clone();
        c.insert(i, chars[i]);
        if !try_word(c, &mut out) {
            return out;
        }
    }
    for m in MISSING.chars() {
        for i in 0..=n {
            let mut c = chars.clone();
            c.insert(i, m);
            if !try_word(c, &mut out) {
                return out;
            }
        }
    }
    out
}

/// The letters next to `c` on a Danish keyboard (the same as an English one
/// but for the three letters at the ends of the rows): on its row, and on
/// the rows above and below.
fn key_neighbours(c: char) -> &'static [char] {
    const ROWS: [&str; 3] = ["qwertyuiopå", "asdfghjklæø", "zxcvbnm"];
    // The neighbours of each lower-case letter, by building them once.
    static TABLE: std::sync::OnceLock<Vec<(char, Vec<char>)>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let rows: Vec<Vec<char>> = ROWS.iter().map(|r| r.chars().collect()).collect();
        let mut out = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (i, &k) in row.iter().enumerate() {
                let mut near = Vec::new();
                for (rr, other) in rows.iter().enumerate() {
                    if rr.abs_diff(r) > 1 {
                        continue;
                    }
                    // A row below is shifted a half key to the right.
                    let at = |j: isize| usize::try_from(j).ok().and_then(|j| other.get(j));
                    let i = i as isize;
                    let cols: &[isize] = match rr.cmp(&r) {
                        std::cmp::Ordering::Equal => &[-1, 1],
                        std::cmp::Ordering::Less => &[0, 1],
                        std::cmp::Ordering::Greater => &[-1, 0],
                    };
                    near.extend(cols.iter().filter_map(|d| at(i + d)).copied());
                }
                out.push((k, near));
            }
        }
        out
    });
    table
        .iter()
        .find(|(k, _)| *k == c)
        .map_or(&[][..], |(_, v)| v.as_slice())
}

/// Merge suggestion lists from several dictionaries, best first, at most
/// `n`, without repeats. Each list is in its dictionary's own order (best
/// first); across lists the nearer word wins: by [`distance`] to `word`,
/// then by its place in its own list, then by the order of `lists` (Danish
/// first). So an English typo's English fix is not put after Danish
/// near-misses, nor after the compounds Danish makes one letter away.
pub fn rank(word: &str, lists: &[Vec<String>], n: usize) -> Vec<String> {
    let target: Vec<char> = word.chars().flat_map(char::to_lowercase).collect();
    let mut all: Vec<(u32, usize, usize, &String)> = Vec::new();
    for (l, list) in lists.iter().enumerate() {
        for (i, w) in list.iter().enumerate() {
            if all.iter().any(|(.., x)| *x == w) {
                continue;
            }
            let cand: Vec<char> = w.chars().flat_map(char::to_lowercase).collect();
            all.push((distance(&target, &cand), i, l, w));
        }
    }
    all.sort_by_key(|&(d, i, l, _)| (d, i, l));
    all.into_iter().take(n).map(|(.., w)| w.clone()).collect()
}

/// A full edit (a letter put in, taken out or changed).
const EDIT: u32 = 10;
/// Two neighbouring letters swapped ("recieve").
const SWAP: u32 = 6;
/// A letter doubled or undoubled ("adress", "untill").
const DOUBLE: u32 = 5;
/// Added to an edit of the first letter, which is seldom mistyped.
const FIRST: u32 = 5;

/// How far apart two words are as typing goes, in tenths of an edit: an
/// optimal string alignment distance in which a swap and a doubled or
/// undoubled letter cost less than a full edit, and an edit of the first
/// letter costs more. Letter case is the caller's to fold.
pub fn distance(a: &[char], b: &[char]) -> u32 {
    let w = b.len() + 1;
    let at = |i: usize, j: usize| i * w + j;
    let first = |k: usize| if k == 1 { FIRST } else { 0 };
    // Is the letter at `k` (0-based) of `s` one of a doubled pair?
    let doubled = |s: &[char], k: usize| {
        (k > 0 && s[k - 1] == s[k]) || s.get(k + 1).is_some_and(|c| *c == s[k])
    };
    let mut d = vec![0u32; (a.len() + 1) * w];
    for j in 1..w {
        d[at(0, j)] = d[at(0, j - 1)] + if doubled(b, j - 1) { DOUBLE } else { EDIT } + first(j);
    }
    for i in 1..=a.len() {
        d[at(i, 0)] = d[at(i - 1, 0)] + if doubled(a, i - 1) { DOUBLE } else { EDIT } + first(i);
        for j in 1..=b.len() {
            let del = d[at(i - 1, j)] + if doubled(a, i - 1) { DOUBLE } else { EDIT } + first(i);
            let ins = d[at(i, j - 1)] + if doubled(b, j - 1) { DOUBLE } else { EDIT } + first(j);
            let change = if a[i - 1] == b[j - 1] {
                0
            } else {
                EDIT + first(i.max(j))
            };
            let mut v = del.min(ins).min(d[at(i - 1, j - 1)] + change);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[at(i - 2, j - 2)] + SWAP + first(i - 1));
            }
            d[at(i, j)] = v;
        }
    }
    d[at(a.len(), b.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn suggestions_are_ranked_across_dictionaries_by_distance() {
        let da = strings(&["recive", "receptive", "Rice"]);
        let en = strings(&["receive", "relieve", "recive"]);
        // A swap is nearer than a letter taken out.
        assert_eq!(
            rank("recieve", &[da.clone(), en.clone()], 3),
            ["receive", "recive", "relieve"]
        );
        assert_eq!(rank("recieve", &[da, en], 1), ["receive"]);
        // Case is not an edit; a tie keeps each list's order, then Danish first.
        let da = strings(&["Kommune", "kommunen"]);
        let en = strings(&["commune"]);
        assert_eq!(
            rank("kommunne", &[da, en], 5),
            ["Kommune", "kommunen", "commune"]
        );
        assert!(rank("x", &[vec![], vec![]], 5).is_empty());
        // A doubled letter is a small slip; a first letter a big one.
        let d = |a: &str, b: &str| {
            distance(
                &a.chars().collect::<Vec<_>>(),
                &b.chars().collect::<Vec<_>>(),
            )
        };
        assert_eq!(d("hus", "hus"), 0);
        assert!(d("untill", "until") < d("untill", "tuntill"));
        assert!(d("adress", "address") < d("adress", "adresse"));
        assert!(d("adress", "adresse") < d("adress", "dress"));
        assert!(d("teh", "the") < d("teh", "te"));
    }

    const AFF: &str = "SET UTF-8\nFLAG num\nTRY esrntliadkogmufbvphæøå\nSFX 1 Y 1\nSFX 1 0 n .\n";
    const DIC: &str = "4\nkommune/1\nhus\n\"A/S\"\nf.eks.\n";

    #[test]
    fn loads_a_dictionary_with_a_bare_slash() {
        let d = load_dictionary(AFF, DIC).expect("escaped");
        assert!(d.check("kommunen"));
        assert!(d.check("\"A/S\""));
        let en = load_dictionary("SET UTF-8\n", "1\nhouse\n").unwrap();
        let s = Speller::new(d, en);
        assert!(s.check_word("f.eks", true, Lang::Da));
        assert!(!s.check_word("f.eks", false, Lang::Da));
        assert!(s.check_word("house", false, Lang::En));
        let flags = s.check_text("Kommunen har et hus.", Lang::Da);
        assert_eq!(flags.len(), 2); // "har", "et": not in this toy dictionary
        assert!(
            s.suggest("komune", Lang::Da)
                .contains(&"kommune".to_string())
        );
    }
}
