// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Spelling tests need `crates/proofing/fetch-dicts.sh` and skip, saying so,
//! when the dictionaries are absent.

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

#[test]
fn danish_compounds_and_typos() {
    let Some(s) = speller() else { return };
    for w in [
        "byggetilladelse",
        "klimatilpasningsplanen",
        "kommunalbestyrelsesmedlem",
        "affaldsindsamlingsordningen",
        "databehandleraftale",
        "f.eks.",
    ] {
        let dot = w.ends_with('.');
        assert!(s.check_word(w.trim_end_matches('.'), dot, Lang::Da), "{w}");
    }
    for w in ["komune", "byggetiladelse", "arbejdmiljø", "ansoegning"] {
        assert!(!s.check_word(w, false, Lang::Da), "{w}");
    }
    // Known limit: compounding accepts some misspellings as compounds.
    assert!(s.check_word("tidspunk", false, Lang::Da)); // tids + punk
    assert!(
        s.suggest("komune", Lang::Da)
            .iter()
            .take(3)
            .any(|w| w == "kommune")
    );
}

#[test]
fn english_typos_and_british_spellings_in_en_us() {
    let Some(s) = speller() else { return };
    assert!(!s.check_word("recieve", false, Lang::En));
    assert!(
        s.suggest("recieve", Lang::En)
            .iter()
            .take(3)
            .any(|w| w == "receive")
    );
    // en_US rejects British spellings that Danish organisations use.
    assert!(!s.check_word("centre", false, Lang::En));
}

#[test]
fn checking_a_mixed_paragraph() {
    let Some(s) = speller() else { return };
    let p =
        "Facilitatoren sagde: \"Today is about problems, not solutions.\" Det var en god ramme.";
    let danish_only = s.check_text(p, Lang::Da);
    assert!(danish_only.iter().any(|f| f.word == "Today"));
    let either = s.check_text_with(p, |_| &[Lang::Da, Lang::En]);
    assert!(either.is_empty(), "{either:?}");
}
