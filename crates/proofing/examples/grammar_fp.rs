// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Measure the grammar rules on text that is believed correct: every issue
//! is then a false positive until a person says otherwise.
//!
//! ```text
//! cargo run -p skriv-proofing --no-default-features --example grammar_fp -- MODE FILE...
//! ```
//!
//! `MODE` is `da`, `en` or `mixed` (how the text is marked); each `FILE` has
//! one paragraph per line. Prints every issue with its sentence, then a
//! count per rule.

use std::collections::BTreeMap;

use skriv_proofing::Lang;
use skriv_proofing::grammar;
use skriv_proofing::lang::Mode;

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = match args.next().as_deref() {
        Some("da") => Mode::Only(Lang::Da),
        Some("en") => Mode::Only(Lang::En),
        _ => Mode::Mixed,
    };
    let (mut paras, mut chars) = (0usize, 0usize);
    let mut per_rule: BTreeMap<&str, usize> = BTreeMap::new();
    for f in args {
        let text = std::fs::read_to_string(&f).expect("readable file");
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            paras += 1;
            chars += line.chars().count();
            for i in grammar::check(line, &[(0..line.len(), mode)]) {
                *per_rule.entry(i.rule).or_default() += 1;
                let covered: String = line.chars().skip(i.start).take(i.end - i.start).collect();
                let from = i.start.saturating_sub(30);
                let ctx: String = line.chars().skip(from).take(i.end - from + 30).collect();
                println!("{}\t[{covered}]\t{ctx}", i.rule);
            }
        }
    }
    println!("\n{paras} paragraphs, {chars} characters");
    for r in grammar::RULES {
        println!("{r}\t{}", per_rule.get(r).unwrap_or(&0));
    }
}
