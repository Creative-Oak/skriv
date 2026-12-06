// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Suggestions: they are good for the typos people make, and their cost has
//! a bound (spellbook alone took seconds for a Danish compound, 20 s for one
//! of 37 letters). Needs `crates/proofing/fetch-dicts.sh`; skips, saying so,
//! when the dictionaries are absent.

use std::time::{Duration, Instant};

use skriv_proofing::Lang;
use skriv_proofing::spell::Speller;

fn speller() -> Option<Speller> {
    match Speller::from_default_dir() {
        Some(s) => Some(s.expect("dictionaries load")),
        None => {
            eprintln!("skipping: run crates/proofing/fetch-dicts.sh for the dictionaries");
            None
        }
    }
}

/// Danish typos, short and compound, each with the word meant.
const DANISH: &[(&str, &str)] = &[
    ("kommunne", "kommune"),
    ("komune", "kommune"),
    ("bestyrelsne", "bestyrelsen"),
    ("ansøgnig", "ansøgning"),
    ("arbejdmiljø", "arbejdsmiljø"),
    // Compounds: the slip is in one part.
    ("parkeringsplds", "parkeringsplads"),
    ("komunalbestyrelsen", "kommunalbestyrelsen"),
    ("byggesagsbehandlng", "byggesagsbehandling"),
    ("sagsbehandlngstid", "sagsbehandlingstid"),
    ("hjemmeplejeassistnt", "hjemmeplejeassistent"),
    ("fortovsbelægningsarbejdernx", "fortovsbelægningsarbejderne"),
    (
        "kommunalbestyrelsesmedlemmernex",
        "kommunalbestyrelsesmedlemmerne",
    ),
    ("tilgængelighedserklæringne", "tilgængelighedserklæringen"),
    // Capitals and accents.
    ("Parkeringsplds", "Parkeringsplads"),
    ("ide", "idé"),
];

const ENGLISH: &[(&str, &str)] = &[
    ("recieve", "receive"),
    ("untill", "until"),
    ("begining", "beginning"),
    ("adress", "address"),
    ("teh", "the"),
    ("definately", "definitely"),
    ("seperate", "separate"),
    ("occured", "occurred"),
    ("accomodate", "accommodate"),
    ("municipalty", "municipality"),
];

#[test]
fn danish_typos_get_the_word_meant() {
    let Some(s) = speller() else { return };
    for &(typo, meant) in DANISH {
        let got = s.suggest(typo, Lang::Da);
        assert!(got.iter().take(5).any(|w| w == meant), "{typo}: {got:?}");
    }
}

#[test]
fn english_typos_get_the_word_meant() {
    let Some(s) = speller() else { return };
    for &(typo, meant) in ENGLISH {
        let got = s.suggest(typo, Lang::En);
        assert!(got.iter().take(5).any(|w| w == meant), "{typo}: {got:?}");
    }
}

/// Every suggestion is a word the dictionary accepts, or two words.
#[test]
fn suggestions_are_words() {
    let Some(s) = speller() else { return };
    for (lang, list) in [(Lang::Da, DANISH), (Lang::En, ENGLISH)] {
        for &(typo, _) in list {
            for w in s.suggest(typo, lang) {
                assert!(
                    w.contains([' ', '-']) || s.check_word(&w, false, lang),
                    "{typo}: {w}"
                );
            }
        }
    }
}

/// The words that took seconds, and longer and odder ones; each is asked in
/// both languages, as the editor does. The bound is far above what it takes
/// (tens of milliseconds, native) so a loaded machine does not trip it, and
/// far below what the unbounded search took.
#[test]
fn suggestions_have_a_bound() {
    let Some(s) = speller() else { return };
    let words = [
        "parkeringsplads",
        "parkeringsplds",
        "telefonsamtalenerne",
        "vejledningsmaterialle",
        "byggesagsbehandlng",
        "fortovsbelægningsarbejdernx",
        "kommunalbestyrelsesmedlemmernex",
        "telefonsamtalenernexxxxxxxxxxxxxxxxxxxxxxxxx",
        "xqzvwkjhgfdsaqwertyuiopåasdfghjk",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "tilgængelighedserklæringsvejledningsmaterialle",
    ];
    for w in words {
        for lang in Lang::ALL {
            let t = Instant::now();
            let _ = s.suggest(w, lang);
            let took = t.elapsed();
            assert!(took < Duration::from_millis(1500), "{w} {lang}: {took:?}");
        }
    }
}
