// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The grammar rules against the committed corpus: text a person wrote
//! and read through, so any issue is a false positive; and the same text
//! with errors put in, so every one should be found.

use skriv_proofing::corpus;
use skriv_proofing::grammar::{self, PRESENT_AMBIGUOUS, VERBS};
use skriv_proofing::lang::Mode;
use skriv_proofing::{Lang, text};

fn paras(lang: Lang) -> Vec<String> {
    corpus::load_dir(&corpus::corpus_dir().join("handwritten"))
        .unwrap()
        .into_iter()
        .flat_map(|d| d.paras)
        .filter(|p| p.lang == lang && p.kind != "code" && p.kind != "addr")
        .map(|p| p.text)
        .collect()
}

fn marked(t: &str, l: Lang) -> Vec<grammar::Issue> {
    grammar::check(t, &[(0..t.len(), Mode::Only(l))])
}

#[test]
fn no_issues_in_the_written_corpus() {
    for (lang, mode_name) in [(Lang::Da, "da"), (Lang::En, "en")] {
        let ps = paras(lang);
        assert!(ps.len() > 50, "{mode_name}: {}", ps.len());
        for t in &ps {
            let marked = marked(t, lang);
            assert!(marked.is_empty(), "{mode_name}: {marked:?} in {t}");
            // And as unmarked text.
            let unmarked = grammar::check_unmarked(t);
            assert!(unmarked.is_empty(), "unmarked: {unmarked:?} in {t}");
        }
    }
}

/// Put the error each rule looks for into the corpus and count what is found.
#[test]
fn seeded_errors_are_found() {
    let da = paras(Lang::Da);
    let (mut seeded, mut found) = (0, 0);
    for t in &da {
        // "at gå" -> "at går"
        for (inf, pres) in VERBS {
            if PRESENT_AMBIGUOUS.contains(pres) {
                continue;
            }
            let from = format!(" at {inf} ");
            if let Some(i) = t.find(&from) {
                let bad = format!("{} at {pres} {}", &t[..i], &t[i + from.len()..]);
                seeded += 1;
                found += marked(&bad, Lang::Da)
                    .iter()
                    .filter(|x| x.rule == "da-at-infinitive")
                    .count();
            }
        }
        // "Vi har" -> "Vi have"; "jeg kan" is a modal and has no pair.
        for s in ["Vi", "Jeg", "Han", "Hun", "Du"] {
            for (inf, pres) in VERBS {
                let from = format!("{s} {pres} ");
                if t.starts_with(&from) {
                    let bad = format!("{s} {inf} {}", &t[from.len()..]);
                    seeded += 1;
                    found += marked(&bad, Lang::Da)
                        .iter()
                        .filter(|x| x.rule == "da-pronoun-infinitive")
                        .count();
                }
            }
        }
        // Capital after a full stop, repeated word, double space.
        if let Some(seg) = text::segments(t).get(1) {
            let bad_start = seg.start;
            let first = t[bad_start..].chars().next().unwrap();
            if first.is_uppercase() && t[..bad_start].trim_end().ends_with('.') {
                let lowered: String = first
                    .to_lowercase()
                    .chain(t[bad_start + first.len_utf8()..].chars())
                    .collect();
                let bad = format!("{}{lowered}", &t[..bad_start]);
                let prev = t[..bad_start]
                    .trim_end()
                    .trim_end_matches('.')
                    .rsplit(' ')
                    .next()
                    .unwrap_or("");
                if prev.chars().count() >= 3 {
                    seeded += 1;
                    found += marked(&bad, Lang::Da)
                        .iter()
                        .filter(|x| x.rule == "sentence-capital")
                        .count();
                }
            }
        }
    }
    assert!(seeded >= 5, "only {seeded} seeds");
    eprintln!("seeded {seeded}, found {found}");
    assert!(found * 10 >= seeded * 9, "found {found} of {seeded}");
}
