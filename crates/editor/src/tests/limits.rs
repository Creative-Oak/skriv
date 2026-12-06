// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the editor does with ranges and positions from a caller that is
//! stale or hostile: it finishes at once, instead of walking `0..=u32::MAX`.

use super::*;

/// Paragraph ranges ending far past the document, through every API that
/// walks one. A hang here is a failure of the test run itself.
#[test]
fn paragraph_ranges_far_past_the_end_return_at_once() {
    for end in [u32::MAX as usize, usize::MAX] {
        let mut ed = open(&letter());
        let f = long_para(&ed, 10);
        let (a, b) = ((f, 0), (end, 0));
        let started = std::time::Instant::now();
        assert!(ed.format(a, b, CharProp::Bold, true, 0.0).ok);
        let _ = ed.has(a, b, CharProp::Bold);
        let _ = ed.char_values(a, b);
        let _ = ed.language_at(a, b);
        assert!(ed.set_language(a, b, LangChoice::English, 1.0).ok);
        assert!(ed.set_align(f, end, "center", 2.0).ok);
        assert!(ed.set_style(f, end, "Standard", 3.0).ok);
        assert!(ed.toggle_list(f, end, ListKind::Bullet, 4.0).ok);
        let c: ParaChange = serde_json::from_str(r#"{"left": 1.0}"#).unwrap();
        assert!(ed.set_paragraph(f, end, &c, 5.0).ok);
        let _ = ed.clear_tab_stops(f, end, 6.0);
        assert!(ed.toggle_space(f, end, true, 7.0).ok);
        let _ = ed.set_link(a, b, "x", "https://example.org/", 8.0);
        let _ = ed.remove_link(a, b, 9.0);
        let _ = ed.copy_blocks(a, b);
        // Past the end altogether is refused, not walked.
        let past = (end - 1, 0);
        assert!(!ed.format(past, b, CharProp::Bold, true, 10.0).ok);
        assert!(!ed.set_align(end - 1, end, "center", 11.0).ok);
        assert!(!ed.toggle_list(end - 1, end, ListKind::Bullet, 12.0).ok);
        assert!(!ed.delete(past, b, 13.0).ok);
        ed.check_derived().unwrap();
        assert!(
            started.elapsed().as_secs() < 10,
            "took {:?}",
            started.elapsed()
        );
    }
}

/// An edit that opens its undo step and then finds it can't go on leaves no
/// step behind: the redo it would have cleared is still there, and the next
/// undo takes back the edit before it, not a ghost.
#[test]
fn a_refused_edit_leaves_the_undo_stack_as_it_was() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 10);
    let original = texts(&ed);
    assert!(ed.insert((f, 0), "A", 0.0).ok);
    assert!(ed.insert((f, 0), "B", 5000.0).ok);
    assert!(ed.undo().ok);
    assert!(ed.can_redo());
    let (steps, marks) = (ed.undo_steps.len(), ed.marks.len());
    ed.begin(Kind::Structure, (f, 0), 9000.0);
    assert!(!ed.refuse_begun("test").ok);
    assert_eq!(ed.undo_steps.len(), steps);
    assert_eq!(ed.marks.len(), marks);
    assert!(ed.can_redo(), "the refused edit must not clear redo");
    assert!(ed.redo().ok);
    assert!(texts(&ed)[f].starts_with("BA"));
    assert!(ed.undo().ok && ed.undo().ok);
    assert_eq!(texts(&ed), original);
    ed.check_derived().unwrap();
}

/// A refusal after a change was made (a deletion, then an insertion that
/// failed) says it didn't go through but brings the view in line.
#[test]
fn a_refusal_after_a_change_shows_what_is_there() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 10);
    let before = texts(&ed)[f].clone();
    let (pid, _) = ed.para_at(f).unwrap();
    ed.begin(Kind::Structure, (f, 0), 0.0);
    ed.crdt.delete_text(&pid, 0, 3);
    let out = ed.refuse_begun("the document refused the insertion");
    assert!(!out.ok && out.error.is_some());
    assert!(!out.dirty.is_empty());
    assert_eq!(texts(&ed)[f], before.chars().skip(3).collect::<String>());
    ed.check_derived().unwrap();
    // It is one undo step, and undoing it restores the text.
    assert!(ed.undo().ok);
    assert_eq!(texts(&ed)[f], before);
}

/// The caret after a replacement of several matches in one paragraph is
/// after the last one, where the others' length changes have put it.
#[test]
fn replace_all_puts_the_caret_after_the_last_of_several_matches_in_a_paragraph() {
    let mut ed = open(&letter());
    let f = long_para(&ed, 10);
    assert!(ed.insert((f, 0), "xx yy xx ", 0.0).ok);
    let r = ed.replace_all(&[((f, 0), (f, 2)), ((f, 6), (f, 8))], "LONGER", 9000.0);
    assert!(r.outcome.ok && r.replaced == 2);
    assert!(texts(&ed)[f].starts_with("LONGER yy LONGER "));
    assert_eq!(r.outcome.caret, (f, "LONGER yy LONGER".chars().count()));
    // Shorter texts shift the other way.
    let r = ed.replace_all(&[((f, 0), (f, 6)), ((f, 10), (f, 16))], "", 19000.0);
    assert!(r.outcome.ok && r.replaced == 2);
    assert_eq!(r.outcome.caret, (f, " yy ".chars().count()));
}

/// A selection from before a table to after it deletes the table with the
/// rest (and so does pasting over one); one that starts or ends inside the
/// table still doesn't.
#[test]
fn a_selection_across_a_table_is_deleted_whole() {
    let mut ed = open(&letter());
    // Somewhere with text before and after it.
    let n = ed.input().paras().len();
    let f = (0..n)
        .filter(|g| ed.para_len(*g) > 2 && ed.place(*g).is_none())
        .nth(2)
        .unwrap();
    assert!(ed.insert_table(f, 2, 2, 0.0).ok);
    let cells: Vec<usize> = (0..ed.input().paras().len())
        .filter(|g| ed.place(*g).is_some())
        .collect();
    assert!(!cells.is_empty());
    // The letter has a table of its own; this is the new one, the last.
    let last = *cells.last().unwrap();
    let mine = ed.place(last).unwrap().0;
    let first = *cells
        .iter()
        .find(|g| ed.place(**g).unwrap().0 == mine)
        .unwrap();
    let a = (0..first)
        .rev()
        .find(|g| ed.para_len(*g) > 2 && ed.place(*g).is_none())
        .unwrap();
    let b = (last + 1..ed.input().paras().len())
        .find(|g| ed.para_len(*g) > 2 && ed.place(*g).is_none())
        .unwrap();
    // From inside the table out: still refused.
    assert!(!ed.delete((first, 0), (b, 1), 1.0).ok);
    assert!(!ed.delete((a, 1), (last, 0), 1.0).ok);
    let (ta, tb) = (texts(&ed)[a].clone(), texts(&ed)[b].clone());
    let before = texts(&ed);
    let o = ed.delete((a, 1), (b, 2), 2.0);
    assert!(o.ok, "{:?}", o.error);
    ed.check_derived().unwrap();
    assert!(
        (0..ed.input().paras().len()).all(|g| ed.place(g).is_none_or(|p| p.0 != mine)),
        "the table is gone"
    );
    let joined: String = ta.chars().take(1).chain(tb.chars().skip(2)).collect();
    assert_eq!(texts(&ed)[a], joined);
    assert!(ed.undo().ok);
    assert_eq!(texts(&ed), before);
    ed.check_derived().unwrap();
    // Pasting over the same selection.
    let blocks = ed.copy_blocks((a, 0), (a, 1));
    let o = ed.paste_blocks((a, 1), (b, 2), &blocks, 9000.0);
    assert!(o.ok, "{:?}", o.error);
    assert!((0..ed.input().paras().len()).all(|g| ed.place(g).is_none_or(|p| p.0 != mine)));
    ed.check_derived().unwrap();
}
