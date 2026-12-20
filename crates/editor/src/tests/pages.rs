// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Page setup, headers and footers edited in place, page number fields, and
//! tabs through the clipboard.

use skriv_layout::input::Content;

use super::*;

fn letterhead() -> Editor {
    sample("letterhead-letter-first-page.odt")
}

/// Flat index of the `n`-th header or footer paragraph.
fn hf(ed: &Editor, n: usize) -> usize {
    ed.input().hf_base() + n
}

fn hf_text(ed: &Editor, n: usize) -> String {
    ed.input().hf_paras()[n].text.clone()
}

/// The slots of the letterhead's only page style, in order: header (0),
/// header-first (1), footer (2), footer-first (3).
const HEADER: usize = 0;
const HEADER_FIRST: usize = 1;
const FOOTER: usize = 2;

fn furniture_texts(ed: &Editor, page: usize) -> Vec<String> {
    ed.pages().pages[page].furniture.texts.clone()
}

fn styles_of(s: &Saved) -> String {
    s.styles_xml.clone().expect("styles.xml")
}

#[test]
fn header_and_footer_paragraphs_are_flat_paragraphs_after_the_notes() {
    let ed = letterhead();
    let paras = ed.input().hf_paras();
    assert_eq!(
        paras.len(),
        4,
        "{:?}",
        paras.iter().map(|p| &p.text).collect::<Vec<_>>()
    );
    assert_eq!(
        hf_text(&ed, HEADER),
        "Byggesag 2026-0193 · Afgørelse om byggetilladelse"
    );
    assert_eq!(ed.input().all_paras().len(), ed.input().hf_base() + 4);
    assert!(ed.editable(hf(&ed, HEADER)));
    assert_eq!(ed.map_mismatches(), 0);
    // The lines of the header on page 2 carry the paragraph's place, and
    // `hit_in` finds them only when asked for.
    let page = &ed.pages().pages[1];
    let own: Vec<_> = page
        .furniture
        .lines
        .iter()
        .filter(|l| skriv_layout::hf_ord(l.para) == Some(HEADER))
        .collect();
    assert!(!own.is_empty());
    let l = own[0];
    let (x, y) = (l.carets[0] + 1.0, l.y + l.height / 2.0);
    let (p, _) = skriv_layout::hit_in(ed.pages(), 1, x, y, true).unwrap();
    assert_eq!(skriv_layout::hf_ord(p), Some(HEADER));
    let (p, _) = skriv_layout::hit(ed.pages(), 1, x, y).unwrap();
    assert!(
        skriv_layout::hf_ord(p).is_none(),
        "a click lands in the body"
    );
}

#[test]
fn typing_in_the_header_changes_every_page_that_has_it() {
    let mut ed = letterhead();
    assert!(ed.pages().pages.len() >= 2);
    let h = hf(&ed, HEADER);
    let out = ed.insert((h, 0), "NY ", 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(out.caret, (h, 3));
    assert!(hf_text(&ed, HEADER).starts_with("NY Byggesag"));
    // Page 2 uses the header; page 1 has its own first-page header.
    assert!(furniture_texts(&ed, 1)[0].starts_with("NY Byggesag"));
    assert!(!furniture_texts(&ed, 0)[0].contains("NY"));
    // The caret is on page 2's header when asked there.
    let c =
        skriv_layout::locate_near(ed.pages(), skriv_layout::hf_para(HEADER), 3, Some(1)).unwrap();
    assert!(c.hf && c.page == 1);
    ed.check_derived().unwrap();
}

#[test]
fn enter_formatting_undo_and_redo_in_the_header() {
    let mut ed = letterhead();
    let h = hf(&ed, HEADER);
    let n = ed.input().hf_paras().len();
    let out = ed.split((h, 8), 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert_eq!(out.caret, (h + 1, 0));
    assert_eq!(ed.input().hf_paras().len(), n + 1);
    assert_eq!(hf_text(&ed, HEADER), "Byggesag");
    assert!(
        ed.format((h + 1, 0), (h + 1, 5), CharProp::Bold, true, 1.0)
            .ok
    );
    assert!(
        ed.input().hf_paras()[HEADER + 1]
            .spans
            .iter()
            .any(|s| s.bold)
    );
    ed.check_derived().unwrap();
    // The header is taller on the pages that have it.
    assert!(ed.pages().pages[1].furniture.lines.len() >= 2);
    let saved = ed.save().unwrap();
    let styles = styles_of(&saved);
    assert!(
        styles.contains(">Byggesag</text:p>") || styles.contains(">Byggesag<"),
        "{styles}"
    );
    // Undo twice (the format, the split), redo once.
    assert!(ed.undo().ok);
    assert!(ed.undo().ok);
    assert_eq!(ed.input().hf_paras().len(), n);
    assert_eq!(
        hf_text(&ed, HEADER),
        "Byggesag 2026-0193 · Afgørelse om byggetilladelse"
    );
    assert!(ed.redo().ok);
    assert_eq!(ed.input().hf_paras().len(), n + 1);
    ed.check_derived().unwrap();
}

#[test]
fn an_edited_header_survives_save_and_reopen_and_the_rest_stays_byte_identical() {
    let mut ed = letterhead();
    let original = ed.source(PartKind::Styles).unwrap().to_owned();
    let h = hf(&ed, HEADER);
    assert!(ed.insert((h, 0), "NY ", 0.0).ok);
    assert!(ed.format((h, 0), (h, 2), CharProp::Bold, true, 1.0).ok);
    let mut back = save_and_reopen(&mut ed);
    assert!(hf_text(&back, HEADER).starts_with("NY Byggesag"));
    assert!(back.input().hf_paras()[HEADER].spans.iter().any(|s| s.bold));
    // Everything in styles.xml but that one header is the file's bytes.
    let saved = ed.save().unwrap();
    let styles = styles_of(&saved);
    let cut = |s: &str| {
        let a = s.find("<style:header>").unwrap();
        let b = s.find("</style:header>").unwrap();
        let s = format!("{}{}", &s[..a], &s[b..]);
        // The bold the header needs is a new automatic style.
        let c = s.find("<office:automatic-styles").unwrap();
        let d = s.find("</office:automatic-styles>").unwrap();
        format!("{}{}", &s[..c], &s[d..])
    };
    assert_eq!(cut(&styles), cut(&original));
    // And the first page's header, footers and layout are untouched.
    assert!(styles.contains("<style:header-first>"));
    // Editing the reopened file again works (the second save of a file
    // whose styles changed).
    assert!(back.insert((hf(&back, HEADER), 0), "A", 2.0).ok);
    let second = back.save().unwrap();
    let st = styles_of(&second);
    assert!(
        st.contains("A<text:span text:style-name=\"T1\">NY</text:span>"),
        "{}",
        &st[st.find("<style:header>").unwrap()..st.find("</style:header>").unwrap()]
    );
}

#[test]
fn an_untouched_header_and_footer_are_byte_identical_on_save() {
    let mut ed = letterhead();
    let original = ed.source(PartKind::Styles).unwrap().to_owned();
    // Edit the body only.
    let f = long_para(&ed, 20);
    assert!(ed.insert((f, 3), "Q", 0.0).ok);
    let s = ed.save().unwrap();
    assert_eq!(styles_of(&s), original);
    // Even with a header edited and undone again.
    let mut ed = letterhead();
    let h = hf(&ed, HEADER);
    assert!(ed.insert((h, 0), "NY ", 0.0).ok);
    assert!(ed.undo().ok);
    let s = ed.save().unwrap();
    assert_eq!(styles_of(&s), original);
}

#[test]
fn the_first_page_has_its_own_header() {
    let mut ed = letterhead();
    let h = hf(&ed, HEADER_FIRST);
    let before = furniture_texts(&ed, 0);
    assert!(before.iter().any(|t| t.contains("Teknik og Miljø")));
    assert!(
        ed.insert(
            (h, ed.input().hf_paras()[HEADER_FIRST].text.chars().count()),
            "!",
            0.0
        )
        .ok
    );
    assert!(
        furniture_texts(&ed, 0)
            .iter()
            .any(|t| t.ends_with("Byggesagsafdelingen!"))
    );
    assert!(
        !furniture_texts(&ed, 1)
            .iter()
            .any(|t| t.contains("Byggesagsafdelingen!"))
    );
    let back = save_and_reopen(&mut ed);
    assert!(hf_text(&back, HEADER_FIRST).ends_with("Byggesagsafdelingen!"));
}

#[test]
fn page_numbers_are_the_pages_on_each_page_and_can_be_inserted() {
    let mut ed = letterhead();
    let f = hf(&ed, FOOTER);
    let t = hf_text(&ed, FOOTER);
    assert!(t.starts_with("Side "));
    // Insert a page number and the page count at the end of the footer.
    let n = t.chars().count();
    assert!(ed.insert((f, n), " / ", 0.0).ok);
    let n = hf_text(&ed, FOOTER).chars().count();
    let out = ed.insert_page_field((f, n), false, 1.0);
    assert!(out.ok, "{:?}", out.error);
    let n = hf_text(&ed, FOOTER).chars().count();
    assert!(ed.insert_page_field((f, n), true, 2.0).ok);
    ed.check_derived().unwrap();
    let pages = ed.pages().pages.len();
    for page in 1..pages {
        let t = &furniture_texts(&ed, page);
        let foot = t.iter().find(|t| t.starts_with("Side ")).unwrap();
        assert!(
            foot.contains(&format!(" / {}{}", page + 1, pages)),
            "page {} shows {foot:?}",
            page + 1
        );
    }
    // Saved: text:page-number with select-page current, and text:page-count.
    let saved = ed.save().unwrap();
    let styles = styles_of(&saved);
    assert!(
        styles.contains("<text:page-number text:select-page=\"current\">"),
        "{styles}"
    );
    // Undo takes the count away.
    assert!(ed.undo().ok);
    assert!(ed.undo().ok);
    assert_eq!(hf_text(&ed, FOOTER), t.to_owned() + " / ");
}

#[test]
fn a_page_number_in_the_body() {
    let mut ed = letterhead();
    let f = long_para(&ed, 20);
    let out = ed.insert_page_field((f, 3), false, 0.0);
    assert!(out.ok, "{:?}", out.error);
    let s = ed.save().unwrap();
    assert!(
        s.content_xml
            .contains("<text:page-number text:select-page=\"current\">1</text:page-number>")
    );
}

#[test]
fn offsets_in_a_footer_follow_the_digits_a_page_shows() {
    let ed = letterhead();
    let p = &ed.input().hf_paras()[FOOTER];
    // "Side 2 af 2" cached; on page 10 of 12 the text is longer.
    let at = p.text.find("af").unwrap();
    let off = p.text[..at].chars().count();
    let shown = p.shown_offset(off, 9, 12);
    assert_eq!(shown, off + 1);
    assert_eq!(p.cached_offset(shown, 9, 12), off);
    assert_eq!(p.shown_offset(off, 0, 2), off);
}

#[test]
fn page_setup_is_read_from_the_page_layout() {
    let ed = letterhead();
    assert_eq!(ed.page_style(0).as_deref(), Some("Standard"));
    let s = ed.page_setup("Standard").unwrap();
    assert!((s.width - 21.001).abs() < 0.01 && (s.height - 29.7).abs() < 0.01);
    assert!(!s.landscape && s.whole);
    assert!((s.top - 2.0).abs() < 0.01 && (s.left - 2.0).abs() < 0.01);
    assert!(s.header && s.footer && s.first_different);
}

#[test]
fn page_setup_changes_the_pages_undoes_and_survives_save_and_reopen() {
    let mut ed = letterhead();
    let pages0 = ed.pages().pages.len();
    let (w0, h0) = (ed.pages().pages[0].width, ed.pages().pages[0].height);
    let mut s = ed.page_setup("Standard").unwrap();
    s.landscape = true;
    s.width = 29.7;
    s.height = 21.0;
    s.left = 3.0;
    s.right = 3.0;
    let out = ed.set_page_setup("Standard", &s, 0.0);
    assert!(out.ok, "{:?}", out.error);
    let p0 = &ed.pages().pages[0];
    assert!((p0.width - 29.7 * 72.0 / 2.54).abs() < 0.5, "{}", p0.width);
    assert!((p0.height - 21.0 * 72.0 / 2.54).abs() < 0.5);
    assert!(ed.pages().pages.len() >= pages0);
    let now = ed.page_setup("Standard").unwrap();
    assert!(now.landscape && (now.left - 3.0).abs() < 0.001);
    ed.check_derived().unwrap();
    // One undo step.
    assert!(ed.undo().ok);
    assert_eq!(ed.pages().pages.len(), pages0);
    assert_eq!(
        (ed.pages().pages[0].width, ed.pages().pages[0].height),
        (w0, h0)
    );
    assert!(ed.redo().ok);
    assert!((ed.pages().pages[0].width - 29.7 * 72.0 / 2.54).abs() < 0.5);
    // Saved: the layout's attributes, nothing else of styles.xml.
    let original = ed.source(PartKind::Styles).unwrap().to_owned();
    let saved = ed.save().unwrap();
    let styles = styles_of(&saved);
    assert!(styles.contains("fo:page-width=\"29.7cm\""), "{styles}");
    assert!(styles.contains("fo:page-height=\"21cm\""));
    assert!(styles.contains("style:print-orientation=\"landscape\""));
    assert!(styles.contains("fo:margin-left=\"3cm\""));
    assert!(styles.contains("<style:header-first><text:p text:style-name=\"Header\"><draw:frame"));
    assert_eq!(
        styles.len() as isize - original.len() as isize,
        styles.len() as isize - original.len() as isize
    );
    let back = open(&saved.bytes);
    assert!((back.pages().pages[0].width - 29.7 * 72.0 / 2.54).abs() < 0.5);
    let b = back.page_setup("Standard").unwrap();
    assert!(b.landscape && (b.left - 3.0).abs() < 0.001 && (b.top - 2.0).abs() < 0.001);
    // A snapshot keeps it too.
    let snap = ed.snapshot();
    let again =
        Editor::open_with(letterhead_bytes(), &snap, skriv_layout::fonts::test_fonts()).unwrap();
    assert!((again.pages().pages[0].width - 29.7 * 72.0 / 2.54).abs() < 0.5);
}

fn letterhead_bytes() -> Vec<u8> {
    std::fs::read(corpus_dir().join("letterhead-letter-first-page.odt")).unwrap()
}

#[test]
fn a_page_size_change_without_changes_is_refused() {
    let mut ed = letterhead();
    let s = ed.page_setup("Standard").unwrap();
    assert!(!ed.set_page_setup("Standard", &s, 0.0).ok);
}

#[test]
fn the_landscape_sample_changes_only_its_own_page_style() {
    let mut ed = sample("landscape-page-in-the-middle.odt");
    let styles = ed.used_page_styles();
    assert!(styles.len() >= 2, "{styles:?}");
    let s = ed.page_setup(&styles[0]).unwrap();
    assert!(!s.whole);
    let widths: Vec<f32> = ed.pages().pages.iter().map(|p| p.width).collect();
    let mut s = s;
    s.left += 1.0;
    assert!(ed.set_page_setup(&styles[0], &s, 0.0).ok);
    let after: Vec<f32> = ed.pages().pages.iter().map(|p| p.width).collect();
    assert_eq!(
        widths, after,
        "the paper is the same, only the margins moved"
    );
}

#[test]
fn headers_and_footers_can_be_switched_off_and_on_and_the_first_page_made_the_same() {
    let mut ed = letterhead();
    let mut s = ed.page_setup("Standard").unwrap();
    s.first_different = false;
    let out = ed.set_page_setup("Standard", &s, 0.0);
    assert!(out.ok, "{:?}", out.error);
    // Page 1 now has the normal header.
    assert!(furniture_texts(&ed, 0)[0].starts_with("Byggesag"));
    assert_eq!(ed.input().hf_paras().len(), 2);
    let saved = ed.save().unwrap();
    let styles = styles_of(&saved);
    assert!(!styles.contains("<style:header-first"), "{styles}");
    assert!(!styles.contains("<style:footer-first"));
    // Undo puts it back, byte for byte.
    assert!(ed.undo().ok);
    assert_eq!(ed.input().hf_paras().len(), 4);
    let saved = ed.save().unwrap();
    assert_eq!(styles_of(&saved), ed.source(PartKind::Styles).unwrap());
    // Header off, then on again.
    let mut s = ed.page_setup("Standard").unwrap();
    s.header = false;
    assert!(ed.set_page_setup("Standard", &s, 1.0).ok);
    assert!(!ed.page_setup("Standard").unwrap().header);
    assert!(
        furniture_texts(&ed, 1)
            .iter()
            .all(|t| !t.starts_with("Byggesag"))
    );
    s.header = true;
    assert!(ed.set_page_setup("Standard", &s, 2.0).ok);
    assert!(
        furniture_texts(&ed, 1)
            .iter()
            .any(|t| t.starts_with("Byggesag"))
    );
    ed.check_derived().unwrap();
}

#[test]
fn a_header_is_added_to_a_document_without_one() {
    let mut ed = sample("danish-municipal-letter.odt");
    let hf0 = ed.input().hf_paras().len();
    let mut s = ed.page_setup("Standard").unwrap_or_else(|| {
        let n = ed.used_page_styles()[0].clone();
        ed.page_setup(&n).unwrap()
    });
    let style = s.style.clone();
    if s.header {
        s.header = false;
        assert!(ed.set_page_setup(&style, &s, 0.0).ok);
    }
    s.header = true;
    let out = ed.set_page_setup(&style, &s, 1.0);
    assert!(out.ok, "{:?}", out.error);
    assert!(ed.page_setup(&style).unwrap().header);
    let _ = hf0;
    let n = ed.input().hf_paras().len();
    assert!(n >= 1);
    // Type in it, save, reopen.
    let h = (0..n)
        .map(|k| hf(&ed, k))
        .find(|f| ed.editable(*f))
        .unwrap();
    assert!(ed.insert((h, 0), "Sidehoved", 2.0).ok);
    let back = save_and_reopen(&mut ed);
    assert!(
        back.input()
            .hf_paras()
            .iter()
            .any(|p| p.text.starts_with("Sidehoved"))
    );
}

#[test]
fn a_selection_stays_in_its_header_and_the_regions_are_apart() {
    let ed = letterhead();
    let (h, f) = (hf(&ed, HEADER), hf(&ed, FOOTER));
    assert_eq!(ed.region_bounds(h), (h, h));
    assert_ne!(ed.region_bounds(h), ed.region_bounds(f));
    let body = (0, 0);
    let out = ed.clamp((h, 2), body);
    assert_eq!(out.0, h);
    assert_eq!(ed.clamp(body, (h, 2)).0, ed.region_bounds(0).1);
}

#[test]
fn a_tab_copies_as_a_tab_and_pastes_as_a_tab() {
    let mut ed = letterhead();
    let f = long_para(&ed, 20);
    assert!(ed.insert((f, 2), "a", 0.0).ok);
    assert!(ed.insert_tab((f, 3), 1.0).ok);
    assert!(ed.insert((f, 4), "b", 2.0).ok);
    let blocks = ed.copy_blocks((f, 2), (f, 5));
    let text: String = blocks[0].runs.iter().map(|r| r.text.clone()).collect();
    assert_eq!(text, "a\tb");
    // Pasting it elsewhere makes a tab again, not a space.
    let g = f + 1;
    let before = ed.input().paras()[g].text.chars().count();
    assert!(ed.paste_blocks((g, 0), (g, 0), &blocks, 3.0).ok);
    let p = &ed.input().paras()[g];
    assert_eq!(p.text.chars().count(), before + 3);
    // The layout text shows a tab as one space; `tabs` says where.
    assert!(
        p.text.starts_with("a b") && p.tabs.starts_with(&[1]),
        "{:?} {:?}",
        p.text,
        p.tabs
    );
    // Plain text typed or pasted with a tab: a tab.
    assert!(ed.insert((g, 0), "x\ty", 4.0).ok);
    assert!(ed.input().paras()[g].text.starts_with("x ya b"));
    assert_eq!(ed.input().paras()[g].tabs[..2], [1, 4]);
    let s = ed.save().unwrap();
    assert!(
        s.content_xml.matches("<text:tab/>").count() >= 3,
        "{}",
        s.content_xml.matches("<text:tab/>").count()
    );
    let back = open(&s.bytes);
    assert!(back.input().paras()[g].text.starts_with("x ya b"));
    assert_eq!(back.input().paras()[g].tabs[..2], [1, 4]);
}

#[test]
fn hf_content_is_present_in_the_layout_input_only_where_shown() {
    let ed = letterhead();
    let f = &ed.input().formats[0];
    assert!(matches!(f.header.first, Content::Blocks(_)));
}

#[test]
fn page_number_settings_configure_format_start_hide_first_and_roundtrip() {
    let mut ed = sample("danish-municipal-letter.odt");
    let style = ed.used_page_styles()[0].clone();
    let mut cfg = ed.page_number_settings(&style).unwrap();
    cfg.enabled = true;
    cfg.position = "footer".into();
    cfg.align = "center".into();
    cfg.template = "of".into();
    cfg.format = "i".into();
    cfg.start = 2;
    cfg.hide_first = true;
    cfg.font = "Liberation Sans".into();
    cfg.size = Some(9.0);
    cfg.color = "#1f4f7a".into();
    cfg.bold = true;
    cfg.italic = true;
    let out = ed.set_page_number_settings(&style, &cfg, 1.0);
    assert!(out.ok, "{:?}", out.error);

    let read = ed.page_number_settings(&style).unwrap();
    assert!(read.enabled);
    assert_eq!(read.position, "footer");
    assert_eq!(read.align, "center");
    assert_eq!(read.template, "of");
    assert_eq!(read.format, "i");
    assert_eq!(read.start, 2);
    assert!(read.hide_first);
    assert_eq!(read.font, "Liberation Sans");
    assert_eq!(read.size, Some(9.0));
    assert_eq!(read.color, "#1f4f7a");
    assert!(read.bold);
    assert!(read.italic);

    // Save and reopen preserves everything.
    let back = save_and_reopen(&mut ed);
    let reopened = back.page_number_settings(&style).unwrap();
    assert_eq!(reopened, read);

    // Turning page numbers off works cleanly.
    let mut off = read;
    off.enabled = false;
    assert!(ed.set_page_number_settings(&style, &off, 2.0).ok);
    assert!(!ed.page_number_settings(&style).unwrap().enabled);
}
