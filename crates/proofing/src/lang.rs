// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The two proofing languages.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Lang {
    #[serde(rename = "da")]
    Da,
    #[serde(rename = "en")]
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Da, Lang::En];

    pub fn code(self) -> &'static str {
        match self {
            Lang::Da => "da",
            Lang::En => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        match code {
            "da" => Some(Lang::Da),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    pub fn other(self) -> Lang {
        match self {
            Lang::Da => Lang::En,
            Lang::En => Lang::Da,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

impl std::fmt::Display for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

/// What proofs a stretch of text: the document's language marks, as the
/// editor reads them. Unmarked text keeps ADR 0009's default (both
/// dictionaries); text marked Danish or English is checked against that
/// one only; "no language" (`zxx`) and languages there is no dictionary
/// for are not checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// No language set: both dictionaries, a word is right if either knows it.
    Mixed,
    /// One language.
    Only(Lang),
    /// Not checked.
    Off,
}

impl Mode {
    /// The numbers the editor hands over (`0` unmarked, `1` Danish, `2`
    /// English, anything else not checked).
    pub fn from_code(code: u32) -> Mode {
        match code {
            0 => Mode::Mixed,
            1 => Mode::Only(Lang::Da),
            2 => Mode::Only(Lang::En),
            _ => Mode::Off,
        }
    }

    /// The languages whose dictionaries check a word.
    pub fn langs(self) -> &'static [Lang] {
        match self {
            Mode::Mixed => &Lang::ALL,
            Mode::Only(Lang::Da) => &[Lang::Da],
            Mode::Only(Lang::En) => &[Lang::En],
            Mode::Off => &[],
        }
    }

    /// The marked language, if there is one.
    pub fn lang(self) -> Option<Lang> {
        match self {
            Mode::Only(l) => Some(l),
            _ => None,
        }
    }
}

/// A paragraph cut into stretches of one [`Mode`]: `runs` is
/// `[start, end, mode, …]` in characters (the editor's positions); what it
/// leaves out is [`Mode::Mixed`]. Returns byte ranges, in order, covering
/// the whole text.
pub fn mode_runs(text: &str, runs: &[u32]) -> Vec<(std::ops::Range<usize>, Mode)> {
    // Byte offset of each character index.
    let offsets: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    let at = |c: u32| offsets[(c as usize).min(offsets.len() - 1)];
    let mut out = Vec::new();
    let mut pos = 0usize;
    for r in runs.as_chunks::<3>().0 {
        let (a, b) = (at(r[0]).max(pos), at(r[1]));
        if b <= a {
            continue;
        }
        if a > pos {
            out.push((pos..a, Mode::Mixed));
        }
        out.push((a..b, Mode::from_code(r[2])));
        pos = b;
    }
    if pos < text.len() || out.is_empty() {
        out.push((pos..text.len(), Mode::Mixed));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_cover_the_text() {
        let t = "Hej æbler and apples";
        assert_eq!(mode_runs(t, &[]), [(0..t.len(), Mode::Mixed)]);
        // Characters 10.. are English; "Hej æbler " is 11 bytes for 10 chars.
        let r = mode_runs(t, &[10, 20, 2]);
        assert_eq!(r[0], (0..11, Mode::Mixed));
        assert_eq!(r[1], (11..t.len(), Mode::Only(Lang::En)));
        assert_eq!(Mode::from_code(3), Mode::Off);
        assert!(Mode::Off.langs().is_empty());
        assert_eq!(Mode::Only(Lang::Da).langs(), [Lang::Da]);
    }
}
