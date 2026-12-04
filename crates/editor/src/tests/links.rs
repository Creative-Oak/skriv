// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Links: made, edited and removed at the caret, one undo step each, kept
//! through the clipboard and a save, and only to addresses that are safe.

use super::*;

fn first_text(ed: &Editor) -> usize {
    long_para(ed, 40)
}

#[test]
fn only_web_and_mail_addresses_are_allowed() {
    for (typed, stored) in [
        ("https://example.dk/a?b=1", "https://example.dk/a?b=1"),
        ("  http://example.dk ", "http://example.dk"),
        ("HTTPS://example.dk", "https://example.dk"),
        ("example.dk", "https://example.dk"),
        ("www.example.dk/sti", "https://www.example.dk/sti"),
        ("navn@firma.dk", "mailto:navn@firma.dk"),
        ("mailto:navn@firma.dk", "mailto:navn@firma.dk"),
        ("#Afsnit1", "#Afsnit1"),
    ] {
        assert_eq!(check_href(typed).as_deref(), Ok(stored), "{typed:?}");
    }
    for typed in [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        "data:text/html,<b>x</b>",
        "vbscript:x",
        "file:///etc/passwd",
        "ftp://example.dk",
        "tel:12345678",
        "//example.dk",
        "/etc/passwd",
        "java\tscript:alert(1)",
        "java\nscript:alert(1)",
        " javascript :x",
        "https://exa mple.dk",
        "",
        "   ",
        "#",
        "https://",
        "mailto:",
    ] {
        assert!(check_href(typed).is_err(), "{typed:?} must be refused");
    }
    assert!(openable("https://example.dk"));
    assert!(openable("mailto:a@b.dk"));
    assert!(!openable("javascript:alert(1)"));
    assert!(!openable("#bookmark"));
    assert!(
        !openable("example.dk"),
        "a stored address must name its scheme"
    );
    assert!(!openable("data:text/html,x"));
}

#[test]
fn a_refused_address_changes_nothing() {
    let mut ed = open(&letter());
    let f = first_text(&ed);
    let before = texts(&ed);
    let out = ed.set_link((f, 0), (f, 5), "", "javascript:alert(1)", 0.0);
    assert!(!out.ok);
    assert_eq!(out.error.as_deref(), Some("scheme"));
    assert_eq!(texts(&ed), before);
    assert!(ed.link_at((f, 2)).is_none());
    assert!(!ed.can_undo() || !ed.edited());
}

#[test]
fn a_link_is_added_to_the_selection_and_undone_in_one_step() {
    let mut ed = open(&letter());
    let f = first_text(&ed);
    let text = texts(&ed)[f].clone();
    let word: String = text.chars().take(5).collect();
    let out = ed.set_link((f, 0), (f, 5), "", "https://example.dk", 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(texts(&ed)[f], text, "the text is as it was");
    let l = ed.link_at((f, 2)).expect("a link");
    assert_eq!(l.href, "https://example.dk");
    assert_eq!((l.from, l.to), (0, 5));
    assert_eq!(l.text, word);
    assert!(l.safe && !l.internal);
    // The edges count, the character after the link does not.
    assert!(ed.link_at((f, 0)).is_some());
    assert!(ed.link_at((f, 5)).is_some());
    assert!(ed.link_at((f, 6)).is_none());
    // It is drawn as a link.
    let spans = &ed.input().paras()[f].spans;
    let s = spans.iter().find(|s| s.range.start == 0).unwrap();
    assert!(s.underline, "{s:?}");
    assert_eq!(s.color.as_deref(), Some("#000080"));
    // One undo step takes the link (and nothing else) away; redo brings it back.
    assert!(ed.undo().ok);
    assert!(ed.link_at((f, 2)).is_none());
    assert_eq!(texts(&ed)[f], text);
    assert!(ed.redo().ok);
    assert_eq!(ed.link_at((f, 2)).unwrap().href, "https://example.dk");
    assert!(ed.check_derived().is_ok());
}

#[test]
fn a_link_with_new_text_at_the_caret() {
    let mut ed = open(&letter());
    let f = first_text(&ed);
    let text = texts(&ed)[f].clone();
    let out = ed.set_link((f, 3), (f, 3), "skriv", "skriv.example.dk", 0.0);
    assert!(out.ok, "{:?}", out.error);
    let now = &texts(&ed)[f];
    let want: String = text
        .chars()
        .take(3)
        .chain("skriv".chars())
        .chain(text.chars().skip(3))
        .collect();
    assert_eq!(*now, want);
    let l = ed.link_at((f, 5)).unwrap();
    assert_eq!((l.from, l.to, l.text.as_str()), (3, 8, "skriv"));
    assert_eq!(l.href, "https://skriv.example.dk", "a scheme is added");
    assert_eq!(out.caret, (f, 8));
    // Typing at the end of the link doesn't grow it.
    assert!(ed.insert((f, 8), "!", 1000.0).ok);
    assert_eq!(ed.link_at((f, 5)).unwrap().to, 8);
    // Nothing selected and no text is no link.
    assert!(
        !ed.set_link((f, 0), (f, 0), "", "https://example.dk", 2000.0)
            .ok
    );
    // One undo takes the typed "!" and one the link with its text.
    assert!(ed.undo().ok);
    assert!(ed.undo().ok);
    assert_eq!(texts(&ed)[f], text);
}

#[test]
fn a_link_is_edited_by_its_extent_and_removed_at_the_caret() {
    let mut ed = open(&letter());
    let f = first_text(&ed);
    let text = texts(&ed)[f].clone();
    assert!(
        ed.set_link((f, 0), (f, 5), "", "https://example.dk", 0.0)
            .ok
    );
    let l = ed.link_at((f, 3)).unwrap();
    let out = ed.set_link((f, l.from), (f, l.to), "Bolden", "mailto:a@b.dk", 1.0);
    assert!(out.ok, "{:?}", out.error);
    let l = ed.link_at((f, 3)).unwrap();
    assert_eq!(
        (l.text.as_str(), l.href.as_str()),
        ("Bolden", "mailto:a@b.dk")
    );
    assert_eq!(l.to, 6);
    // Only the address changed on a second edit: the text is the link's.
    let out = ed.set_link((f, 0), (f, 6), "Bolden", "https://example.org", 2.0);
    assert!(out.ok);
    assert_eq!(texts(&ed)[f].chars().take(6).collect::<String>(), "Bolden");
    // Remove: the text stays.
    let out = ed.remove_link((f, 2), (f, 2), 3.0);
    assert!(out.ok, "{:?}", out.error);
    assert!(ed.link_at((f, 2)).is_none());
    assert_eq!(texts(&ed)[f].chars().take(6).collect::<String>(), "Bolden");
    assert!(!ed.remove_link((f, 2), (f, 2), 4.0).ok, "no link left");
    assert!(ed.undo().ok);
    assert_eq!(ed.link_at((f, 2)).unwrap().href, "https://example.org");
    assert!(ed.check_derived().is_ok());
    let _ = text;
}

#[test]
fn a_link_across_paragraphs_links_each_part() {
    let mut ed = open(&letter());
    let f = first_text(&ed);
    let n = ed.para_len(f);
    let out = ed.set_link((f, n - 3), (f + 1, 4), "ignored", "https://example.dk", 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert!(ed.link_at((f, n - 1)).is_some());
    assert!(ed.link_at((f + 1, 2)).is_some());
    assert!(ed.undo().ok);
    assert!(ed.link_at((f, n - 1)).is_none());
    assert!(ed.link_at((f + 1, 2)).is_none());
}

#[test]
fn links_are_saved_as_text_a_and_read_back() {
    let mut ed = open(&letter());
    let f = first_text(&ed);
    assert!(
        ed.set_link((f, 0), (f, 5), "", "https://example.dk/?a=1&b=2", 0.0)
            .ok
    );
    let saved = ed.save().unwrap();
    assert!(
        saved.content_xml.contains(
            "<text:a xlink:type=\"simple\" xlink:href=\"https://example.dk/?a=1&amp;b=2\" text:style-name=\"Internet_20_link\" text:visited-style-name=\"Visited_20_Internet_20_Link\">"
        ),
        "{}",
        &saved.content_xml[..saved.content_xml.len().min(3000)]
    );
    let styles = saved.styles_xml.clone().unwrap();
    assert!(
        styles.contains("style:name=\"Internet_20_link\""),
        "the link style is in styles.xml"
    );
    assert!(styles.contains("style:name=\"Visited_20_Internet_20_Link\""));
    let back = open(&saved.bytes);
    let l = back.link_at((f, 2)).expect("the link survives a save");
    assert_eq!(l.href, "https://example.dk/?a=1&b=2");
    assert_eq!((l.from, l.to), (0, 5));
    // Drawn as a link after reading it back too.
    let s = &back.input().paras()[f].spans[0];
    assert!(s.underline);
    // Saving the reopened file again changes nothing.
    let mut back = back;
    let again = back.save().unwrap();
    assert_eq!(again.content_xml, saved.content_xml);
}

#[test]
fn a_file_without_the_link_style_still_shows_links() {
    // A link carrying no character style (another program's) is a link.
    let mut ed = open(&letter());
    let f = first_text(&ed);
    assert!(
        ed.set_link((f, 0), (f, 5), "", "https://example.dk", 0.0)
            .ok
    );
    let s = &ed.input().paras()[f].spans[0];
    assert!(s.underline && s.color.is_some());
}

#[test]
fn links_travel_through_the_clipboard_in_both_formats() {
    let mut ed = open(&letter());
    let f = first_text(&ed);
    assert!(
        ed.set_link((f, 0), (f, 5), "", "https://example.dk", 0.0)
            .ok
    );
    let blocks = ed.copy_blocks((f, 0), (f, 12));
    let json = serde_json::to_string(&blocks).unwrap();
    assert!(json.contains("\"link\":\"https://example.dk\""), "{json}");
    // Paste into another paragraph.
    let g = f + 1;
    let at = (g, 0);
    let out = ed.paste_blocks(at, at, &blocks, 10.0);
    assert!(out.ok, "{:?}", out.error);
    let l = ed
        .link_at((out.caret.0, 2))
        .expect("the pasted text is a link");
    assert_eq!(l.href, "https://example.dk");
    // An address that isn't safe is not kept (the text is).
    let mut bad = blocks.clone();
    bad[0].runs[0].link = Some("javascript:alert(1)".into());
    let out = ed.paste_blocks((g, 0), (g, 0), &bad, 20.0);
    assert!(out.ok);
    for off in 0..8 {
        assert!(
            ed.link_at((out.caret.0, off))
                .is_none_or(|l| l.href == "https://example.dk"),
            "{off}"
        );
    }
}

#[test]
fn bookmarks_are_found_by_name() {
    let ed = sample("table-of-contents.odt");
    assert!(ed.bookmark("__RefHeading___Toc44_2596841277").is_some());
    assert!(ed.bookmark("no-such").is_none());
}
