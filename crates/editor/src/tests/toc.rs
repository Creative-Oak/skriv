// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tables of contents: shown from a file, made from the headings, updated
//! from the layout's pages, one undo step, saved as `text:table-of-content`.

use super::*;

fn corpus(name: &str) -> Vec<u8> {
    std::fs::read(corpus_dir().join(name)).unwrap()
}

/// `text:table-of-content` ... its end tag, as a string.
fn toc_xml(content: &str) -> &str {
    let a = content.find("<text:table-of-content ").expect("a table");
    let b = content.find("</text:table-of-content>").unwrap() + "</text:table-of-content>".len();
    &content[a..b]
}

/// The text of the paragraphs of the table of contents (title first).
fn toc_texts(ed: &Editor) -> Vec<String> {
    ed.input()
        .paras()
        .iter()
        .enumerate()
        .filter(|(i, _)| ed.toc_at(*i))
        .map(|(_, p)| p.text.clone())
        .collect()
}

#[test]
fn a_libreoffice_toc_shows_its_stored_entries_and_is_saved_byte_for_byte() {
    let src = corpus("table-of-contents.odt");
    let orig = skriv_odf::read(src.clone()).unwrap();
    let mut ed = open(&src);
    assert!(ed.has_toc());
    assert_eq!(
        toc_texts(&ed),
        [
            "Table of Contents",
            "Indledning 1",
            "Baggrund 1",
            "Vurdering 1",
            "Konklusion 1"
        ]
    );
    let saved = ed.save().unwrap();
    assert_eq!(
        toc_xml(&saved.content_xml),
        toc_xml(orig.source(skriv_model::PartKind::Content).unwrap())
    );
    // Updating an up-to-date table writes nothing and is not an undo step.
    let before = ed.save().unwrap().content_xml;
    let out = ed.update_toc(0.0);
    assert!(out.ok);
    assert_eq!(ed.save().unwrap().content_xml, before);
}

#[test]
fn a_new_table_lists_the_headings_with_their_pages_in_one_undo_step() {
    let mut ed = open(&corpus("landscape-page-in-the-middle.odt"));
    let before = texts(&ed);
    assert!(!ed.has_toc());
    let heads: Vec<String> = ed
        .input()
        .paras()
        .iter()
        .filter(|p| p.style.heading.is_some())
        .map(|p| p.text.clone())
        .collect();
    assert_eq!(heads.len(), 3);
    let out = ed.insert_toc((0, 0), 0.0);
    assert!(out.ok, "{:?}", out.error);
    let t = toc_texts(&ed);
    assert_eq!(t.len(), 4, "{t:?}");
    assert_eq!(t[0], "Table of Contents");
    for (e, h) in t[1..].iter().zip(&heads) {
        assert!(e.starts_with(h.trim()), "{e:?} for {h:?}");
    }
    // Each page number is the page its heading is on (the table has taken
    // room, and the numbers were read after that).
    for (k, e) in t[1..].iter().enumerate() {
        let flat = ed
            .input()
            .paras()
            .iter()
            .position(|p| p.style.heading.is_some() && p.text.starts_with(heads[k].trim()))
            .unwrap();
        let page = skriv_layout::locate(ed.pages(), flat, 0).unwrap().page + 1;
        assert!(e.ends_with(&format!(" {page}")), "{e:?} should say {page}");
    }
    // Converged: updating changes nothing.
    let saved = ed.save().unwrap().content_xml;
    assert!(ed.update_toc(1.0).ok);
    assert_eq!(ed.save().unwrap().content_xml, saved);
    // One undo step removes the whole table, redo brings it back.
    assert!(ed.undo().ok);
    assert!(!ed.has_toc());
    assert_eq!(texts(&ed), before);
    assert!(ed.redo().ok);
    assert_eq!(toc_texts(&ed), t);
}

#[test]
fn update_follows_the_headings_and_the_layout() {
    let mut ed = open(&corpus("landscape-page-in-the-middle.odt"));
    assert!(ed.insert_toc((0, 0), 0.0).ok);
    let first = toc_texts(&ed);
    // Retitle a heading: the entry follows after an update.
    let flat = (0..ed.input().paras().len())
        .find(|f| ed.input().paras()[*f].style.heading.is_some() && !ed.toc_at(*f))
        .unwrap();
    let out = ed.insert((flat, 0), "Nyt ", 2.0);
    assert!(out.ok);
    let after_edit = toc_texts(&ed);
    assert_eq!(after_edit, first, "the table doesn't change by itself");
    assert!(ed.update_toc(3.0).ok);
    let now = toc_texts(&ed);
    assert!(now.iter().any(|e| e.starts_with("Nyt ")), "{now:?}");
    // Undo restores the stale table in one step.
    assert!(ed.undo().ok);
    assert_eq!(toc_texts(&ed), first);
}

#[test]
fn a_saved_table_is_text_table_of_content_with_its_source_and_links() {
    let mut ed = open(&corpus("landscape-page-in-the-middle.odt"));
    assert!(ed.insert_toc((0, 0), 0.0).ok);
    let saved = ed.save().unwrap();
    let x = toc_xml(&saved.content_xml);
    assert!(x.contains("<text:table-of-content-source text:outline-level=\"3\">"));
    assert!(
        x.contains("<text:index-body><text:index-title text:name=\"Table of Contents1_Head\">")
    );
    assert!(x.contains("text:index-entry-tab-stop style:type=\"right\" style:leader-char=\".\""));
    assert_eq!(x.matches("<text:a ").count(), 3, "{x}");
    assert!(x.contains("<text:tab/>"));
    assert!(
        !x.contains("skriv:"),
        "model-only names never reach the file"
    );
    // The bookmarks the links point at are at the headings.
    for href in x.split("xlink:href=\"#").skip(1) {
        let name = &href[..href.find('"').unwrap()];
        assert!(
            saved
                .content_xml
                .contains(&format!("<text:bookmark text:name=\"{name}\"/>")),
            "{name}"
        );
    }
    // The styles of the table are in styles.xml with the dotted tab stop.
    let styles = saved.styles_xml.clone().unwrap();
    assert!(styles.contains("style:name=\"Contents_20_1\""));
    assert!(styles.contains("style:leader-style=\"dotted\""));
    // Reading it back gives the same table, and saving again changes nothing.
    let mut back = open(&saved.bytes);
    assert!(back.has_toc());
    assert_eq!(toc_texts(&back), toc_texts(&ed));
    let again = back.save().unwrap();
    assert_eq!(toc_xml(&again.content_xml), x);
}

#[test]
fn no_table_no_update_and_not_in_a_note() {
    let mut ed = open(&letter());
    let out = ed.update_toc(0.0);
    assert!(!out.ok);
}

#[test]
fn the_dot_leader_is_laid_out() {
    let mut ed = open(&corpus("landscape-page-in-the-middle.odt"));
    assert!(ed.insert_toc((0, 0), 0.0).ok);
    let flat = (0..ed.input().paras().len())
        .find(|f| ed.toc_at(*f) && *f > 0)
        .unwrap();
    let leader = ed
        .pages()
        .pages
        .iter()
        .flat_map(|p| &p.lines)
        .filter(|l| l.para == flat)
        .flat_map(|l| &l.runs)
        .find_map(|r| r.leader);
    assert_eq!(leader, Some('.'));
}

#[test]
fn toc_settings_configure_staleness_and_remove() {
    let mut ed = open(&corpus("landscape-page-in-the-middle.odt"));
    let cfg = crate::TocSettings {
        title: "Contents".into(),
        levels: 2,
        show_pages: false,
        ..crate::TocSettings::default()
    };
    let out = ed.insert_toc_with((0, 0), &cfg, 0.0);
    assert!(out.ok, "{:?}", out.error);
    assert!(
        !out.dirty.is_empty(),
        "inserting a TOC must mark affected pages dirty for the view"
    );
    assert!(!ed.toc_is_stale());
    let read = ed.toc_settings().unwrap();
    assert_eq!(read, cfg);
    let t = toc_texts(&ed);
    assert_eq!(t[0], "Contents");
    assert!(t.len() > 1);

    // Reconfigure with page numbers, custom styling (dashed leader, sans font, colors, bold L1, relaxed spacing).
    let next = crate::TocSettings {
        title: "Overview".into(),
        levels: 4,
        show_pages: true,
        leader: "dashed".into(),
        font: "Liberation Sans".into(),
        title_size: Some(18.0),
        entry_size: Some(10.0),
        color: "#2a2f36".into(),
        title_color: "#1f4f7a".into(),
        bold_top_level: true,
        spacing: "relaxed".into(),
    };
    let cfg_out = ed.configure_toc(&next, 1.0);
    assert!(cfg_out.ok, "{:?}", cfg_out.error);
    assert!(!cfg_out.dirty.is_empty());
    assert_eq!(ed.toc_settings().unwrap(), next);
    assert_eq!(toc_texts(&ed)[0], "Overview");
    let flat = (0..ed.input().paras().len())
        .find(|f| ed.toc_at(*f) && *f > 0)
        .unwrap();
    let leader = ed
        .pages()
        .pages
        .iter()
        .flat_map(|p| &p.lines)
        .filter(|l| l.para == flat)
        .flat_map(|l| &l.runs)
        .find_map(|r| r.leader);
    assert_eq!(leader, Some('-'));

    // Edit a heading: staleness is reported until updated, and update preserves style.
    let flat = (0..ed.input().paras().len())
        .find(|f| ed.input().paras()[*f].style.heading.is_some() && !ed.toc_at(*f))
        .unwrap();
    assert!(ed.insert((flat, 0), "Updated ", 2.0).ok);
    assert!(ed.toc_is_stale());
    assert!(ed.update_toc(3.0).ok);
    assert!(!ed.toc_is_stale());
    assert_eq!(ed.toc_settings().unwrap(), next);

    // Removing the TOC works and undoes cleanly.
    assert!(ed.remove_toc(4.0).ok);
    assert!(!ed.has_toc());
    assert!(ed.undo().ok);
    assert!(ed.has_toc());
}

#[test]
fn blank_doc_toc_presets_stay_on_one_line_and_restyle() {
    let blank = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/app/public/blank.odt"),
    )
    .unwrap();
    let mut ed = open(&blank);
    assert!(ed.set_style(0, 0, "Heading_20_1", 0.0).ok);
    assert!(ed.insert((0, 0), "Index", 1.0).ok);
    assert!(ed.split((0, 5), 2.0).ok);
    assert!(ed.set_style(1, 1, "Heading_20_2", 3.0).ok);
    assert!(ed.insert((1, 0), "Details", 4.0).ok);

    let modern = crate::TocSettings {
        title: "Table of Contents".into(),
        levels: 3,
        show_pages: true,
        leader: "none".into(),
        font: "Liberation Sans".into(),
        title_size: Some(16.0),
        entry_size: Some(10.0),
        color: "#374151".into(),
        title_color: "#1f4f7a".into(),
        bold_top_level: true,
        spacing: "relaxed".into(),
    };
    let out = ed.insert_toc_with((0, 0), &modern, 5.0);
    assert!(out.ok, "{:?}", out.error);

    let assert_single_line =
        |ed: &Editor, want_leader: Option<char>, want_l1_bold: bool, label: &str| {
            let toc_entries: Vec<usize> = (0..ed.input().paras().len())
                .filter(|f| ed.toc_at(*f))
                .skip(1)
                .collect();
            assert_eq!(toc_entries.len(), 2, "{label}");
            for (idx, flat) in toc_entries.into_iter().enumerate() {
                let lines: Vec<_> = ed
                    .pages()
                    .pages
                    .iter()
                    .flat_map(|p| &p.lines)
                    .filter(|l| l.para == flat)
                    .collect();
                assert_eq!(
                    lines.len(),
                    1,
                    "{label}: TOC entry flat={flat} wrapped onto {} lines!",
                    lines.len()
                );
                let leader = lines[0].runs.iter().find_map(|r| r.leader);
                assert_eq!(leader, want_leader, "{label}: wrong leader");
                if idx == 0 {
                    let first_run = lines[0].runs.first().expect("entry run");
                    assert_eq!(
                        first_run.bold, want_l1_bold,
                        "{label}: expected L1 bold={want_l1_bold}"
                    );
                }
            }
        };

    assert_single_line(&ed, None, true, "modern");

    // Reconfigure to Classic (dotted leader, serif, bold L1).
    let classic = crate::TocSettings {
        leader: "dotted".into(),
        font: "Liberation Serif".into(),
        title_size: Some(16.0),
        entry_size: Some(11.0),
        color: String::new(),
        title_color: String::new(),
        bold_top_level: true,
        spacing: "normal".into(),
        ..modern.clone()
    };
    assert!(ed.configure_toc(&classic, 6.0).ok);
    assert_single_line(&ed, Some('.'), true, "classic");

    // Reconfigure to Minimal (solid underline leader, non-bold L1).
    let minimal = crate::TocSettings {
        leader: "solid".into(),
        font: "Liberation Sans".into(),
        title_size: Some(14.0),
        entry_size: Some(10.0),
        color: "#5a6270".into(),
        title_color: "#1a1d21".into(),
        bold_top_level: false,
        spacing: "normal".into(),
        ..modern
    };
    assert!(ed.configure_toc(&minimal, 7.0).ok);
    assert_single_line(&ed, Some('_'), false, "minimal");
}
