// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Two peers in one document: they converge, the derived state stays what a
//! fresh derivation gives (every import is checked in `finish`), undo stays
//! local, and cursors follow the text.

use super::*;

fn pair(name: &str) -> (Editor, Editor) {
    let bytes = std::fs::read(corpus_dir().join(name)).unwrap();
    let (mut a, mut b) = (open(&bytes), open(&bytes));
    a.sync_start();
    b.sync_start();
    (a, b)
}

/// What each peer sends the other when they meet: the updates the other
/// lacks, as the protocol's VERSION exchange does.
fn meet(a: &mut Editor, b: &mut Editor) {
    let (va, vb) = (a.sync_version(), b.sync_version());
    let for_b = a.sync_updates_since(&vb).unwrap();
    let for_a = b.sync_updates_since(&va).unwrap();
    let ob = b.sync_import(&for_b).unwrap();
    let oa = a.sync_import(&for_a).unwrap();
    assert!(oa.ok && ob.ok);
    a.sync_take();
    b.sync_take();
}

/// Each commit as it is made, carried at once to the other peer.
fn flush(from: &mut Editor, to: &mut Editor) {
    for u in from.sync_take() {
        let o = to.sync_import(&u).unwrap();
        assert!(o.ok);
    }
}

fn same_version(a: &mut Editor, b: &mut Editor) {
    use loro::VersionVector;
    let (x, y) = (a.sync_version(), b.sync_version());
    assert_eq!(
        VersionVector::decode(&x).unwrap(),
        VersionVector::decode(&y).unwrap()
    );
}

fn converged(a: &mut Editor, b: &mut Editor) {
    assert_eq!(texts(a), texts(b), "the text differs");
    assert_eq!(layout_view(a), layout_view(b), "what layout sees differs");
    assert_eq!(a.pages(), b.pages(), "the pages differ");
    same_version(a, b);
    let (sa, sb) = (a.save().unwrap(), b.save().unwrap());
    assert_eq!(sa.content_xml, sb.content_xml, "content.xml differs");
    assert_eq!(sa.styles_xml, sb.styles_xml, "styles.xml differs");
    assert_eq!(sa.bytes, sb.bytes, "the saved files differ");
    a.check_derived().unwrap();
    b.check_derived().unwrap();
}

#[test]
fn peers_opening_one_file_share_the_seed() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    assert_ne!(a.peer_id(), b.peer_id());
    same_version(&mut a, &mut b);
    let u = a.sync_updates_since(&b.sync_version()).unwrap();
    let o = b.sync_import(&u).unwrap();
    assert!(o.dirty.is_empty());
    assert!(!b.edited(), "nothing new is not an edit");
    converged(&mut a, &mut b);
}

#[test]
fn concurrent_typing_in_one_paragraph_converges() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 40);
    assert!(a.insert((f, 3), "AAA", 0.0).ok);
    assert!(b.insert((f, 3), "BBB", 0.0).ok);
    assert!(a.insert((f, 20), "[a]", 10.0).ok);
    assert!(b.delete((f, 25), (f, 30), 10.0).ok);
    meet(&mut a, &mut b);
    assert!(a.edited() && b.edited());
    converged(&mut a, &mut b);
    let t = &texts(&a)[f];
    assert!(t.contains("AAA") && t.contains("BBB") && t.contains("[a]"));
}

#[test]
fn typing_live_each_commit_sent_at_once() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 40);
    for (i, ch) in "hello".chars().enumerate() {
        assert!(a.insert((f, 2 + i), &ch.to_string(), i as f64).ok);
        flush(&mut a, &mut b);
        assert!(
            b.insert((f, 0), &ch.to_string().to_uppercase(), i as f64)
                .ok
        );
        flush(&mut b, &mut a);
    }
    converged(&mut a, &mut b);
}

#[test]
fn enter_in_the_same_paragraph_converges() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 60);
    let n = texts(&a).len();
    assert!(a.split((f, 10), 0.0).ok);
    assert!(b.split((f, 30), 0.0).ok);
    assert!(a.insert((f, 2), "x", 5000.0).ok);
    meet(&mut a, &mut b);
    assert_eq!(texts(&a).len(), n + 2);
    converged(&mut a, &mut b);
    // The same Enter, at the same place, twice: two breaks.
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    assert!(a.split((f, 10), 0.0).ok);
    assert!(b.split((f, 10), 0.0).ok);
    meet(&mut a, &mut b);
    converged(&mut a, &mut b);
}

#[test]
fn enter_in_a_list_item_converges() {
    let (mut a, mut b) = pair("lists-multilevel-numbering.odt");
    let f = a
        .input()
        .paras()
        .iter()
        .position(|p| p.style.label.as_deref() == Some("1.") && p.text.len() > 8)
        .expect("a numbered item");
    assert!(a.split((f, 4), 0.0).ok);
    assert!(b.split((f, 6), 0.0).ok);
    assert!(b.insert((f + 1, 0), "x", 5000.0).ok);
    meet(&mut a, &mut b);
    converged(&mut a, &mut b);
    let labels: Vec<_> = a
        .input()
        .paras()
        .iter()
        .map(|p| p.style.label.clone())
        .collect();
    assert_eq!(labels[f + 2].as_deref(), Some("3."));
}

#[test]
fn table_row_inserts_and_cell_typing_converge() {
    let (mut a, mut b) = pair("tables-widths-merged.odt");
    let (_, _, t) = first_table(&a);
    let rows = t.rows.len();
    let f0 = cell_flat(&a, 0, 0);
    let f1 = cell_flat(&a, 1, 0);
    assert!(a.insert_row(f0, true, 0.0).ok);
    assert!(b.insert_row(f1, false, 0.0).ok);
    assert!(b.insert((f1, 0), "cell", 10.0).ok);
    meet(&mut a, &mut b);
    let (_, _, t) = first_table(&a);
    assert_eq!(t.rows.len(), rows + 2);
    converged(&mut a, &mut b);
    // A column and a row at once.
    let (mut a, mut b) = pair("table-rows-split-across-pages.odt");
    let f = cell_flat(&a, 0, 0);
    assert!(a.insert_col(f, true, 0.0).ok);
    assert!(b.insert_row(f, true, 0.0).ok);
    meet(&mut a, &mut b);
    converged(&mut a, &mut b);
}

#[test]
fn overlapping_formatting_converges() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 40);
    assert!(a.format((f, 0), (f, 15), CharProp::Bold, true, 0.0).ok);
    assert!(b.format((f, 8), (f, 25), CharProp::Italic, true, 0.0).ok);
    assert!(b.format((f, 5), (f, 12), CharProp::Bold, false, 1.0).ok);
    assert!(
        a.format((f, 10), (f, 30), CharProp::Underline, true, 1.0)
            .ok
    );
    meet(&mut a, &mut b);
    converged(&mut a, &mut b);
}

#[test]
fn a_note_edit_and_a_header_edit_converge() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let n = noted(&a);
    assert!(a.set_note_text(n, 0, "Jf. byggelovens § 17.", 0.0).ok);
    let h = b.hf_base();
    assert!(b.in_header_footer(h));
    assert!(b.insert((h, 0), "Nyt ", 0.0).ok);
    assert!(a.insert((n, 0), "Ny ", 0.0).ok);
    meet(&mut a, &mut b);
    assert_eq!(
        b.note_text(noted(&b), 0).as_deref(),
        Some("Jf. byggelovens § 17.")
    );
    assert!(
        a.input().all_paras()[h..]
            .iter()
            .any(|p| p.text.starts_with("Nyt "))
    );
    converged(&mut a, &mut b);
    // A note inserted by one, the other types in the paragraph citing it.
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 40);
    assert!(a.insert_note((f, 10), false, 0.0).ok);
    assert!(b.insert((f, 30), "yy", 0.0).ok);
    meet(&mut a, &mut b);
    converged(&mut a, &mut b);
    assert_eq!(noted_label(&b, "ftn0"), "2");
}

#[test]
fn a_peer_offline_catches_up() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let mut r = Rng(0x5eed);
    let mut now = 0.0;
    for _ in 0..40 {
        random_edit_with(&mut a, &mut r, &mut now, false);
    }
    let f = long_para(&b, 40);
    assert!(b.insert((f, 1), "offline", 0.0).ok);
    // B comes back: both ways, in two exchanges.
    meet(&mut a, &mut b);
    converged(&mut a, &mut b);
    // B alone catches up from A's later work.
    for _ in 0..20 {
        random_edit_with(&mut a, &mut r, &mut now, false);
    }
    let vb = b.sync_version();
    let u = a.sync_updates_since(&vb).unwrap();
    assert!(b.sync_import(&u).unwrap().ok);
    converged(&mut a, &mut b);
    // An update arriving twice, or out of order, does no harm.
    assert!(b.sync_import(&u).unwrap().dirty.is_empty());
}

#[test]
fn undo_takes_back_only_my_edits() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 40);
    let before = texts(&a)[f].clone();
    assert!(a.insert((f, 0), "MINE ", 0.0).ok);
    flush(&mut a, &mut b);
    assert!(b.insert((f, 0), "THEIRS ", 10.0).ok);
    flush(&mut b, &mut a);
    assert!(b.split((f, 20), 20_000.0).ok);
    flush(&mut b, &mut a);
    assert!(texts(&a)[f].contains("MINE") && texts(&a)[f].contains("THEIRS"));
    // A undoes: its typing goes, B's typing and Enter stay.
    assert!(a.undo().ok);
    let t = texts(&a);
    assert!(!t[f].contains("MINE"), "{:?}", t[f]);
    assert!(t[f].starts_with("THEIRS "));
    assert_eq!(t.len(), texts(&b).len());
    flush(&mut a, &mut b);
    converged(&mut a, &mut b);
    // B undoes: its Enter goes, then its typing. A has nothing left to undo.
    assert!(b.undo().ok);
    flush(&mut b, &mut a);
    assert!(b.undo().ok);
    flush(&mut b, &mut a);
    assert!(!b.can_undo());
    assert!(!a.can_undo());
    assert_eq!(texts(&a)[f], before);
    converged(&mut a, &mut b);
    // Redo brings back only mine.
    assert!(a.can_redo() && b.can_redo());
    assert!(b.redo().ok);
    flush(&mut b, &mut a);
    assert!(texts(&a)[f].starts_with("THEIRS "));
    converged(&mut a, &mut b);
}

#[test]
fn undo_in_a_paragraph_the_other_peer_changed_around() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 60);
    assert!(a.insert((f, 30), "mine", 0.0).ok);
    flush(&mut a, &mut b);
    // B deletes the start of the paragraph and splits it.
    assert!(b.delete((f, 0), (f, 10), 0.0).ok);
    assert!(b.split((f, 5), 5000.0).ok);
    flush(&mut b, &mut a);
    assert!(a.undo().ok);
    flush(&mut a, &mut b);
    converged(&mut a, &mut b);
    assert!(texts(&a).iter().all(|t| !t.contains("mine")));
}

#[test]
fn a_caret_follows_the_text_while_others_edit() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 60);
    let c = a.cursor_of((f, 20)).expect("a cursor");
    assert_eq!(a.cursor_pos(&c), Some((f, 20)));
    // The same cursor, resolved by the other peer.
    assert!(a.insert((f, 0), "xx", 0.0).ok);
    flush(&mut a, &mut b);
    assert_eq!(
        b.cursor_pos(&c),
        Some((f, 22)),
        "after the text typed before"
    );
    // A paragraph inserted above: the flat index moves.
    assert!(b.split((f, 1), 5000.0).ok);
    flush(&mut b, &mut a);
    assert_eq!(a.cursor_pos(&c), Some((f + 1, 21)));
    assert_eq!(b.cursor_pos(&c), Some((f + 1, 21)));
    // Typing after it leaves it; typing right at it does too.
    assert!(a.insert((f + 1, 50), "yy", 9000.0).ok);
    flush(&mut a, &mut b);
    assert_eq!(b.cursor_pos(&c), Some((f + 1, 21)));
    // Garbage is no cursor.
    assert_eq!(a.cursor_pos(&[1, 2, 3]), None);
    // Every position of a paragraph round-trips, in a table cell too.
    let len = a.para_len(f + 1);
    for o in [0, 1, len / 2, len] {
        let c = a.cursor_of((f + 1, o)).unwrap();
        assert_eq!(a.cursor_pos(&c), Some((f + 1, o)));
    }
    let (_, _, _) = first_table(&a);
    let (mut a, _) = pair("tables-widths-merged.odt");
    let cf = cell_flat(&a, 1, 1);
    assert!(a.insert((cf, 0), "abc", 0.0).ok);
    let c = a.cursor_of((cf, 2)).unwrap();
    assert_eq!(a.cursor_pos(&c), Some((cf, 2)));
}

#[test]
fn the_caret_of_the_receiver_keeps_its_place() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 60);
    assert!(b.insert((f, 20), "b", 0.0).ok);
    flush(&mut b, &mut a);
    assert_eq!(a.input().paras().len(), b.input().paras().len());
    let caret = a.insert((f, 20), "a", 5000.0).caret;
    assert_eq!(caret, (f, 21));
    assert!(b.split((f, 0), 0.0).ok);
    let u = b.sync_take();
    let mut last = None;
    for x in u {
        last = Some(a.sync_import(&x).unwrap());
    }
    // A's caret was after its "a", one paragraph further down now.
    assert_eq!(last.unwrap().caret, (f + 1, 21));
}

#[test]
fn random_edits_by_two_peers_converge_and_derive_alike() {
    for (seed, name) in [
        (1u64, "danish-municipal-letter.odt"),
        (2, "tables-widths-merged.odt"),
        (3, "lists-multilevel-numbering.odt"),
        (4, "danish-municipal-letter.odt"),
    ] {
        let (mut a, mut b) = pair(name);
        let mut r = Rng(0x9e37_79b9_7f4a_7c15 ^ seed);
        let mut now = 0.0;
        for round in 0..12 {
            for _ in 0..(1 + r.below(5)) {
                random_edit_with(&mut a, &mut r, &mut now, false);
                random_edit_with(&mut b, &mut r, &mut now, false);
            }
            if round % 3 == 2 {
                // Live: each commit crosses at once.
                flush(&mut a, &mut b);
                flush(&mut b, &mut a);
            } else if round % 3 == 0 {
                meet(&mut a, &mut b);
                assert_eq!(texts(&a), texts(&b), "seed {seed} round {round}");
            }
        }
        meet(&mut a, &mut b);
        converged(&mut a, &mut b);
    }
}

fn reopen(ed: &mut Editor, bytes: &[u8]) -> Editor {
    let snap = ed.snapshot();
    Editor::open_with(bytes.to_vec(), &snap, skriv_layout::fonts::test_fonts()).unwrap()
}

#[test]
fn undo_survives_a_reload() {
    let bytes = letter();
    let mut ed = open(&bytes);
    let f = long_para(&ed, 60);
    let start = texts(&ed);
    assert!(ed.insert((f, 0), "Først ", 0.0).ok);
    assert!(ed.split((f, 20), 5000.0).ok);
    let typed = texts(&ed);
    assert!(ed.format((f, 0), (f, 5), CharProp::Bold, true, 10_000.0).ok);
    let mut back = reopen(&mut ed, &bytes);
    assert_eq!(texts(&back), texts(&ed));
    assert!(back.can_undo());
    assert!(!back.can_redo());
    // Formatting, then the Enter, then the typing.
    assert!(back.undo().ok);
    assert!(!back.has((f, 0), (f, 5), CharProp::Bold));
    assert_eq!(texts(&back), typed);
    assert!(back.undo().ok);
    assert_eq!(texts(&back).len(), start.len());
    assert!(back.undo().ok);
    assert_eq!(texts(&back), start);
    assert!(!back.can_undo());
    assert!(!back.undo().ok);
    // And forwards again.
    assert!(back.can_redo());
    assert!(back.redo().ok);
    assert!(back.redo().ok);
    assert_eq!(texts(&back), typed);
    assert!(back.redo().ok);
    assert!(back.has((f, 0), (f, 5), CharProp::Bold));
    assert!(!back.can_redo());
    // Steps taken after the reload sit on top of the old ones, and a second
    // reload keeps all of them.
    assert!(back.insert((f, 2), "ny", 20_000.0).ok);
    let mut again = reopen(&mut back, &bytes);
    assert!(again.undo().ok);
    assert!(again.undo().ok);
    assert_eq!(texts(&again), typed);
}

#[test]
fn undo_after_a_reload_never_takes_back_anyone_elses_work() {
    let bytes = letter();
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 60);
    assert!(a.insert((f, 0), "MINE ", 0.0).ok);
    let mut a = reopen(&mut a, &bytes);
    a.sync_start();
    // Someone else types after A reloaded: their work arrives.
    meet(&mut a, &mut b);
    assert!(b.insert((f, 3), "THEIRS ", 0.0).ok);
    flush(&mut b, &mut a);
    let before = texts(&a);
    assert!(a.can_undo(), "offered");
    let out = a.undo();
    assert!(!out.ok, "refused: the document changed since");
    assert_eq!(texts(&a), before, "nothing was taken back");
    assert!(!a.can_undo(), "and the old steps are dropped");
    // The same when the other peer's edit came before the snapshot.
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    assert!(a.insert((f, 0), "MINE ", 0.0).ok);
    flush(&mut a, &mut b);
    assert!(b.insert((f, 3), "THEIRS ", 0.0).ok);
    flush(&mut b, &mut a);
    let mut a2 = reopen(&mut a, &bytes);
    let before = texts(&a2);
    assert!(!a2.undo().ok);
    assert_eq!(texts(&a2), before);
    // Steps made in this session still undo locally, others' work stays.
    assert!(a.insert((f + 1, 0), "later ", 30_000.0).ok);
    assert!(a.undo().ok);
    assert!(texts(&a)[f].contains("THEIRS"));
}

#[test]
fn a_reloaded_documents_persisted_undo_is_exact_beside_a_second_peer_that_did_not_edit() {
    let bytes = letter();
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 60);
    assert!(a.insert((f, 0), "X", 0.0).ok);
    assert!(a.split((f, 10), 5000.0).ok);
    flush(&mut a, &mut b);
    let mut a2 = reopen(&mut a, &bytes);
    a2.sync_start();
    assert!(a2.undo().ok);
    assert!(a2.undo().ok);
    flush(&mut a2, &mut b);
    converged(&mut a2, &mut b);
    assert!(!texts(&b)[f].starts_with('X'));
}

/// FNV-1a, for pinning bytes in a test (stable across builds).
fn digest(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in bytes {
        h ^= u64::from(x);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Everything a freshly opened document holds is the seed: its ops, as one
/// update, hashed, with how many ops the seed peer made.
fn seed_digest(name: &str) -> (u64, i32) {
    let bytes = std::fs::read(corpus_dir().join(name)).unwrap();
    let mut ed = open(&bytes);
    let empty = loro::VersionVector::new().encode();
    let ops = ed.sync_updates_since(&empty).unwrap();
    (digest(&ops), ed.lineage.1)
}

#[test]
fn the_seed_is_pinned() {
    let (d, ops) = seed_digest("danish-municipal-letter.odt");
    assert_eq!(
        seed_digest("danish-municipal-letter.odt"),
        (d, ops),
        "unstable"
    );
    // If this fails you changed how documents are seeded: bump SEED_FORMAT
    // and update this digest. (Two builds that seed differently under one
    // lineage make the same op IDs with different content, and Loro takes
    // them for the same ops.)
    assert_eq!(
        (SEED_FORMAT, d, ops),
        (4, 0x25c2_4d60_0683_57ff, 2414),
        "digest {d:#018x}, {ops} ops"
    );
}

/// A document with a LibreOffice caption frame: its caption text is in the
/// seed and its picture in a stub paragraph (SEED_FORMAT 3, 4 for the seed in one delta).
#[test]
fn the_seed_of_a_document_with_a_caption_frame_is_pinned() {
    let (d, ops) = seed_digest("picture-with-caption.odt");
    assert_eq!(
        seed_digest("picture-with-caption.odt"),
        (d, ops),
        "unstable"
    );
    assert_eq!(
        (d, ops),
        (0xe8b0_9b8e_ed65_db40, 263),
        "digest {d:#018x}, {ops} ops"
    );
}

/// A document with a text box: its paragraphs are in the seed (SEED_FORMAT 2),
/// so this digest changes if the box's containers are made differently.
#[test]
fn the_seed_of_a_document_with_a_text_box_is_pinned() {
    let (d, ops) = seed_digest("text-box-and-shapes.odt");
    assert_eq!(seed_digest("text-box-and-shapes.odt"), (d, ops), "unstable");
    assert_eq!(
        (d, ops),
        (0x6ac6_4ed2_93b4_ee09, 482),
        "digest {d:#018x}, {ops} ops"
    );
}

#[test]
fn a_seed_format_has_its_own_lineage() {
    let bytes = letter();
    let ed = open(&bytes);
    let h = ed.source_hash;
    assert_eq!(ed.lineage.0, seed_peer(h));
    assert_ne!(seed_peer(h), legacy_seed_peer(h), "SEED_FORMAT is mixed in");
    assert_eq!(seed_peer(h) >> 63, 0, "a peer id Loro takes");
    assert!(seed_peer(h) >= 1);
    // A build from before SEED_FORMAT (the file's hash alone as the peer)
    // has the seed's ops under another peer: refused.
    let mut old = loro::VersionVector::new();
    old.insert(legacy_seed_peer(h), ed.lineage.1);
    assert!(!ed.sync_compatible(&old.encode()));
    let mut same = loro::VersionVector::new();
    same.insert(ed.lineage.0, ed.lineage.1);
    assert!(ed.sync_compatible(&same.encode()));
    assert!(ed.sync_compatible(&loro::VersionVector::new().encode()));
}

#[test]
fn a_snapshot_keeps_the_lineage_it_was_seeded_under() {
    let bytes = letter();
    let mut ed = open(&bytes);
    let lineage = ed.lineage;
    let again = reopen(&mut ed, &bytes);
    assert_eq!(again.lineage, lineage);
    // An older snapshot names its own lineage (SKS4 stores it): it matches
    // only peers on that lineage, whatever this build seeds under.
    let mut old = again;
    old.lineage.0 = 7;
    let snap = old.snapshot();
    let back = Editor::open_with(bytes, &snap, skriv_layout::fonts::test_fonts()).unwrap();
    assert_eq!(back.lineage.0, 7);
    let mut vv = loro::VersionVector::new();
    vv.insert(lineage.0, lineage.1);
    assert!(!back.sync_compatible(&vv.encode()));
}

// Pictures travel in the document (the Loro map `pictures`, keyed by the
// part name), so a peer that gets the update has the image.

#[test]
fn a_picture_reaches_the_other_peer_with_its_bytes() {
    use super::pictures::PNG;
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 40);
    assert!(a.insert_picture((f, 3), PNG.to_vec(), 0.0).ok);
    flush(&mut a, &mut b);
    let href = b.input().paras()[f].images[0].href.clone();
    let (bytes, mime) = b.image(&href).expect("the bytes came with the update");
    assert_eq!((bytes.as_slice(), mime.as_str()), (PNG, "image/png"));
    converged(&mut a, &mut b);
    // The receiver saves the picture into its file.
    let saved = b.save().unwrap();
    assert!(
        saved
            .bytes
            .windows(href.len())
            .any(|w| w == href.as_bytes()),
        "the part is in the receiver's package"
    );
}

#[test]
fn two_peers_adding_the_same_picture_hold_it_once() {
    use super::pictures::PNG;
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 40);
    assert!(a.insert_picture((f, 3), PNG.to_vec(), 0.0).ok);
    assert!(b.insert_picture((f, 9), PNG.to_vec(), 0.0).ok);
    meet(&mut a, &mut b);
    assert_eq!(a.input().paras()[f].images.len(), 2);
    converged(&mut a, &mut b);
    let names = a.snapshot();
    // One copy of the bytes in the snapshot, however often it is used.
    let n = names.windows(PNG.len()).filter(|w| *w == PNG).count();
    assert!(n <= 1, "the picture is stored {n} times");
}

#[test]
fn undo_of_a_picture_leaves_the_bytes_for_a_peer_that_uses_them() {
    use super::pictures::PNG;
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 40);
    assert!(a.insert_picture((f, 3), PNG.to_vec(), 0.0).ok);
    flush(&mut a, &mut b);
    // B puts the same picture in too (the bytes are there already).
    assert!(b.insert_picture((f, 9), PNG.to_vec(), 5000.0).ok);
    flush(&mut b, &mut a);
    assert!(a.undo().ok);
    flush(&mut a, &mut b);
    let href = b.input().paras()[f].images[0].href.clone();
    assert!(b.image(&href).is_some(), "B's picture still has its bytes");
    assert_eq!(a.input().paras()[f].images.len(), 1);
    converged(&mut a, &mut b);
}

#[test]
fn a_snapshot_keeps_a_remote_picture() {
    use super::pictures::PNG;
    let bytes = letter();
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = long_para(&a, 40);
    assert!(a.insert_picture((f, 3), PNG.to_vec(), 0.0).ok);
    flush(&mut a, &mut b);
    let mut c = reopen(&mut b, &bytes);
    let href = c.input().paras()[f].images[0].href.clone();
    assert!(c.image(&href).is_some());
    let snap = c.snapshot();
    // Pictures are in the Loro state once: the snapshot is not much larger
    // than the picture plus the document.
    let plain = open(&bytes).snapshot().len();
    assert!(
        snap.len() < plain + PNG.len() * 2 + 4096,
        "{} vs {}",
        snap.len(),
        plain
    );
}

// ---------------------------------------------------------------- the cost

/// What a remote edit made the layout do: paragraphs laid out, blocks
/// paginated and pages rebuilt, from the engine's counters.
fn work(ed: &Editor) -> (usize, usize, usize) {
    let s = &ed.engine.stats;
    (s.paras_laid_out, s.blocks_paginated, s.pages_rebuilt)
}

fn long_pair(copies: usize, shape: longdoc::Shape) -> (Editor, Editor) {
    let bytes = longdoc::letter(&letter(), copies, shape);
    let (mut a, mut b) = (open(&bytes), open(&bytes));
    a.sync_start();
    b.sync_start();
    (a, b)
}

/// A remote edit inside a paragraph costs the work of a local one: one
/// paragraph read and laid out, the pagination stopping on the page where
/// it came back to what it was, however long the document is. Counts, not
/// time. (On a 120-page document the same edit took 178 ms when every
/// remote edit read its whole flow again and laid out every page after it.)
#[test]
fn a_remote_character_does_the_work_of_a_local_one_on_a_long_document() {
    for (name, shape) in [
        ("sections", longdoc::Shape::default()),
        (
            "one flow",
            longdoc::Shape {
                text_only: true,
                ..Default::default()
            },
        ),
    ] {
        let mut worked = Vec::new();
        for copies in [10, 40] {
            let (mut a, mut b) = long_pair(copies, shape);
            #[cfg(debug_assertions)]
            {
                a.set_verify(false);
                b.set_verify(false);
            }
            let n = a.input().paras().len();
            let mid = (n / 2..n)
                .find(|f| a.para_len(*f) > 30 && a.place(*f).is_none())
                .unwrap();
            let pages = a.pages().pages.len();
            // Typed locally, for what an edit costs.
            let l0 = work(&a);
            assert!(a.insert((mid, 1), "q", 0.0).ok);
            let l1 = work(&a);
            let local = (l1.0 - l0.0, l1.1 - l0.1, l1.2 - l0.2);
            // The same typed by the other peer.
            assert!(b.insert((mid, 2), "x", 5000.0).ok);
            let (pieces, whole) = a.derivations();
            let mut done = 0;
            for u in b.sync_take() {
                let w0 = work(&a);
                let o = a.sync_import(&u).unwrap();
                let w1 = work(&a);
                let remote = (w1.0 - w0.0, w1.1 - w0.1, w1.2 - w0.2);
                assert!(o.ok);
                assert!(!o.structural, "{name}: a typed character is not structural");
                assert!(o.dirty.len() <= 2, "{name}: {:?}", o.dirty);
                assert_eq!(o.pages, pages);
                // One paragraph read and laid out; blocks paginated and pages
                // rebuilt as a local edit's, never the rest of the document.
                assert!(
                    remote.0 <= local.0.max(1) + 1,
                    "{name}: {remote:?} vs local {local:?}"
                );
                assert!(remote.1 <= 40, "{name}: {remote:?} on {copies} copies");
                assert!(remote.2 <= 2, "{name}: {remote:?} on {copies} copies");
                worked.push(remote);
                done += 1;
            }
            assert!(done > 0);
            // Derived in pieces, not the whole document again.
            let (p2, w2) = a.derivations();
            assert_eq!((p2 - pieces, w2 - whole), (1, 0), "{name}");
            // And what was derived is what a fresh derivation gives.
            a.check_derived().unwrap();
            assert!(texts(&a)[mid].contains('x'));
        }
        // The cost does not grow with the document: four times the copies,
        // the same paragraphs laid out and blocks paginated.
        assert_eq!(worked[0].0, worked[1].0, "{name}: {worked:?}");
        assert!(worked[1].1 <= worked[0].1 + 2, "{name}: {worked:?}");
    }
}

/// Several edits arriving as one update (a catch-up), in several paragraphs
/// of one flow: only those paragraphs are derived again.
#[test]
fn a_remote_catch_up_derives_only_the_paragraphs_it_touched() {
    let shape = longdoc::Shape {
        text_only: true,
        ..Default::default()
    };
    let (mut a, mut b) = long_pair(40, shape);
    #[cfg(debug_assertions)]
    {
        a.set_verify(false);
        b.set_verify(false);
    }
    let n = a.input().paras().len();
    let first = (n / 2..n).find(|f| a.para_len(*f) > 30).unwrap();
    for i in 0..30 {
        assert!(b.insert((first + i * 3, 1), "z", 1000.0 * i as f64).ok);
        b.end_group();
    }
    let all = b.sync_updates_since(&a.sync_version()).unwrap();
    let w0 = work(&a);
    let o = a.sync_import(&all).unwrap();
    let w1 = work(&a);
    assert!(o.ok && !o.structural);
    assert!(w1.0 - w0.0 <= 31, "{} paragraphs laid out", w1.0 - w0.0);
    a.check_derived().unwrap();
    for i in 0..30 {
        assert!(texts(&a)[first + i * 3].contains('z'), "{i}");
    }
    converged(&mut a, &mut b);
}

/// An Enter, a joined pair and a deleted paragraph from the other peer are
/// structural: they are derived by the run of blocks that differs, and the
/// result is the fresh one.
#[test]
fn remote_structural_edits_on_one_long_flow_converge() {
    let shape = longdoc::Shape {
        text_only: true,
        ..Default::default()
    };
    let (mut a, mut b) = long_pair(20, shape);
    #[cfg(debug_assertions)]
    {
        a.set_verify(false);
        b.set_verify(false);
    }
    let n = a.input().paras().len();
    let f = (n / 2..n).find(|f| a.para_len(*f) > 30).unwrap();
    assert!(b.split((f, 5), 0.0).ok);
    let u = b.sync_updates_since(&a.sync_version()).unwrap();
    let o = a.sync_import(&u).unwrap();
    assert!(o.ok && o.structural);
    converged(&mut a, &mut b);
    assert!(b.delete((f, 0), (f + 2, 3), 9000.0).ok);
    let u = b.sync_updates_since(&a.sync_version()).unwrap();
    let o = a.sync_import(&u).unwrap();
    assert!(o.ok && o.structural);
    converged(&mut a, &mut b);
}

#[test]
fn peers_making_different_standard_styles_both_keep_theirs() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let longs: Vec<usize> = (0..a.input().paras().len())
        .filter(|&f| a.input().paras()[f].text.chars().count() >= 20 && a.place(f).is_none())
        .collect();
    let (fa, fb, c, d) = (longs[0], longs[1], longs[2], longs[3]);
    assert!(a.styles().iter().all(|s| s.level != Some(3)));
    // Each makes a style the file lacks, before they have met.
    assert!(a.set_style(fa, fa, "Heading_20_3", 0.0).ok);
    assert!(b.set_style(fb, fb, "Heading_20_4", 0.0).ok);
    meet(&mut a, &mut b);
    for ed in [&a, &b] {
        let level = |n: u8| ed.styles().iter().any(|s| s.level == Some(n));
        assert!(level(3) && level(4), "a style was lost");
        assert_eq!(ed.input().paras()[fa].style.heading, Some(3));
        assert_eq!(ed.input().paras()[fb].style.heading, Some(4));
    }
    converged(&mut a, &mut b);
    // The same style made by both is one style, not two.
    assert!(a.set_style(c, c, "Heading_20_5", 5.0).ok);
    assert!(b.set_style(d, d, "Heading_20_5", 5.0).ok);
    meet(&mut a, &mut b);
    converged(&mut a, &mut b);
    assert_eq!(a.styles().iter().filter(|s| s.level == Some(5)).count(), 1);
    // And it survives a save.
    let back = open(&a.save().unwrap().bytes);
    assert_eq!(back.input().paras()[fa].style.heading, Some(3));
    assert_eq!(back.input().paras()[fb].style.heading, Some(4));
}

/// A damaged update in the middle of a batch: the ones before it stay
/// applied and the outcome still says what they changed, so the view can
/// draw it; the outcome is not `ok` and says how many went in.
#[test]
fn a_bad_update_mid_batch_keeps_what_came_before() {
    let (mut a, mut b) = pair("danish-municipal-letter.odt");
    let f = (0..b.input().paras().len())
        .find(|f| b.para_len(*f) > 3)
        .unwrap();
    let mut ups = Vec::new();
    let mut vb = a.sync_version();
    for k in 0..3 {
        assert!(b.insert((f, 0), "x", 100.0 + 5000.0 * k as f64).ok);
        ups.push(b.sync_updates_since(&vb).unwrap());
        vb = b.sync_version();
    }
    let before = texts(&a);
    ups.insert(2, vec![0xde, 0xad, 0xbe, 0xef, 1, 2, 3]);
    let o = a.sync_import_batch(&ups);
    assert!(!o.ok);
    assert!(o.error.is_some());
    assert_eq!(o.applied, Some(2));
    assert!(
        !o.dirty.is_empty(),
        "the applied updates' pages are reported"
    );
    assert_ne!(texts(&a), before);
    assert!(texts(&a)[f].starts_with("xx"));
    let json = serde_json::to_string(&o).unwrap();
    assert!(json.contains("\"applied\":2"), "{json}");
    // A clean batch is ok and `pending` stays out of the JSON.
    let (mut c, mut d) = pair("danish-municipal-letter.odt");
    assert!(d.insert((f, 0), "y", 100.0).ok);
    let u = d.sync_updates_since(&c.sync_version()).unwrap();
    let o = c.sync_import_batch(&[u]);
    assert!(o.ok && o.applied == Some(1) && !o.pending);
    assert!(!serde_json::to_string(&o).unwrap().contains("pending"));
    let o = c.sync_import_batch(&[]);
    assert!(o.ok && o.applied == Some(0));
}
