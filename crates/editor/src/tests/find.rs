// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Find and replace beyond the body: replacing with a text for each range
//! (regular-expression groups), and in note paragraphs, as one undo step.

use super::*;

/// The first two occurrences of `word` in the body, as ranges.
fn two(ed: &Editor, word: &str) -> Vec<(Pos, Pos)> {
    let v = occurrences(ed, word);
    assert!(v.len() >= 2, "{word}");
    v[..2].to_vec()
}

#[test]
fn replace_each_gives_every_range_its_own_text_in_one_undo_step() {
    let mut ed = open(&letter());
    let before = texts(&ed);
    let word = common_word(&ed);
    let n = word.chars().count();
    let ranges = occurrences(&ed, &word);
    assert!(ranges.len() > 2);
    let (full, _) = ed.derivations();
    // Each match becomes its own number ("$1" of a group, say).
    let each: Vec<String> = (0..ranges.len()).map(|i| format!("«{i}»")).collect();
    let refs: Vec<&str> = each.iter().map(String::as_str).collect();
    let r = ed.replace_each(&ranges, &refs, 0.0);
    assert!(r.outcome.ok, "{:?}", r.outcome.error);
    assert_eq!((r.replaced, r.skipped), (ranges.len(), 0));
    let after = texts(&ed);
    // Read back in order: the k-th replacement is "«k»".
    let mut k = 0;
    for (b, a) in before.iter().zip(&after) {
        let mut want = String::new();
        let mut rest = b.as_str();
        while let Some(i) = rest.find(&word) {
            want.push_str(&rest[..i]);
            want.push_str(&format!("«{k}»"));
            k += 1;
            rest = &rest[i + word.len()..];
        }
        want.push_str(rest);
        assert_eq!(a, &want);
    }
    assert_eq!(k, ranges.len());
    assert_eq!(ed.derivations().1, full, "no full derivation");
    #[cfg(debug_assertions)]
    ed.check_derived().unwrap();
    assert!(ed.undo().ok);
    assert_eq!(texts(&ed), before, "one undo puts them all back");
    assert!(n > 0);
    // Texts and ranges must match up, and a control character is refused.
    assert!(!ed.replace_each(&ranges, &["x"], 1.0).outcome.ok);
    let two = two(&ed, &word);
    assert!(!ed.replace_each(&two, &["a", "b\n"], 1.0).outcome.ok);
    assert_eq!(texts(&ed), before);
}

#[test]
fn replace_each_with_empty_and_swapped_texts() {
    let mut ed = open(&letter());
    let before = texts(&ed);
    let word = common_word(&ed);
    let rs = two(&ed, &word);
    let r = ed.replace_each(&rs, &["", "ÆØÅ"], 0.0);
    assert!(r.outcome.ok && r.replaced == 2);
    let after = texts(&ed);
    let (a, b) = (rs[0].0, rs[1].0);
    if a.0 == b.0 {
        // Both in one paragraph: the first deleted, the second replaced.
        let chars: Vec<char> = before[a.0].chars().collect();
        let mut want: String = chars[..a.1].iter().collect();
        want.extend(&chars[rs[0].1.1..b.1]);
        want.push_str("ÆØÅ");
        want.extend(&chars[rs[1].1.1..]);
        assert_eq!(after[a.0], want);
    } else {
        assert!(!after[a.0].is_empty() || before[a.0] == word);
        assert!(after[b.0].contains("ÆØÅ"));
    }
    assert!(ed.undo().ok);
    assert_eq!(texts(&ed), before);
}

/// The letter's footnote ("Jf. byggelovens § 16.") and a body paragraph are replaced in one call, which is one undo step.
#[test]
fn replace_in_a_note_and_the_body_is_one_undo_step() {
    let mut ed = open(&letter());
    let note = ed.input().body_len();
    let note_text = ed.input().all_paras()[note].text.clone();
    assert_eq!(note_text, "Jf. byggelovens § 16.");
    // A body paragraph and the note in one call.
    let cite = long_para(&ed, 40);
    let body_before = texts(&ed);
    let r = ed.replace_all(
        &[((note, 0), (note, 3)), ((cite, 0), (cite, 2))],
        "Se",
        0.0,
    );
    assert!(r.outcome.ok, "{:?}", r.outcome.error);
    assert_eq!((r.replaced, r.skipped), (2, 0));
    assert_eq!(ed.input().all_paras()[note].text, "Se byggelovens § 16.");
    assert!(texts(&ed)[cite].starts_with("Se"));
    #[cfg(debug_assertions)]
    ed.check_derived().unwrap();
    assert!(ed.undo().ok);
    assert_eq!(ed.input().all_paras()[note].text, note_text);
    assert_eq!(texts(&ed), body_before);
    assert!(ed.redo().ok);
    assert_eq!(ed.input().all_paras()[note].text, "Se byggelovens § 16.");
    // Saved and reopened, the note has the new text.
    let back = save_and_reopen(&mut ed);
    assert_eq!(
        back.input().all_paras()[back.input().body_len()].text,
        "Se byggelovens § 16."
    );
}

/// Per-range texts in a note too, and an endnote (made here) is replaced.
#[test]
fn replace_each_in_notes_and_endnotes() {
    let mut ed = open(&letter());
    let flat = long_para(&ed, 40);
    assert!(ed.insert_note((flat, 10), true, 0.0).ok);
    // The notes are numbered in the order of their citations: find each by its text.
    let all: Vec<usize> = (ed.input().body_len()..ed.input().all_paras().len()).collect();
    assert_eq!(all.len(), 2, "the letter's footnote and the new endnote");
    let at = |ed: &Editor, f: usize| ed.input().all_paras()[f].text.clone();
    let foot_flat = *all.iter().find(|&&f| at(&ed, f).starts_with("Jf.")).unwrap();
    let end = *all.iter().find(|&&f| f != foot_flat).unwrap();
    let notes = [foot_flat, end];
    assert!(ed.insert((end, 0), "alfa beta", 1.0).ok);
    let (foot, endt) = (at(&ed, notes[0]), at(&ed, end));
    assert_eq!(endt, "alfa beta");
    let r = ed.replace_each(
        &[
            ((notes[0], 0), (notes[0], 3)),
            ((end, 0), (end, 4)),
            ((end, 5), (end, 9)),
        ],
        &["Jævnfør", "beta", "alfa"],
        2.0,
    );
    assert!(r.outcome.ok, "{:?}", r.outcome.error);
    assert_eq!(r.replaced, 3);
    assert_eq!(at(&ed, notes[0]), foot.replacen("Jf.", "Jævnfør", 1));
    assert_eq!(at(&ed, end), "beta alfa");
    #[cfg(debug_assertions)]
    ed.check_derived().unwrap();
    assert!(ed.undo().ok);
    assert_eq!(at(&ed, notes[0]), foot);
    assert_eq!(at(&ed, end), endt);
}
