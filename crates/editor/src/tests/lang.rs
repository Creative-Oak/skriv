// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The language property: read from styles a file brings, set on a
//! selection or a paragraph, one undo step, kept through saving.

use super::*;

/// A document with named styles and automatic styles of our choosing.
fn odt(named: &str, automatic: &str, body: &str) -> Vec<u8> {
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    let ns = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0""#;
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content {ns} office:version="1.3"><office:automatic-styles>{automatic}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"#
    );
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles {ns} office:version="1.3"><office:styles><style:default-style style:family="paragraph"><style:text-properties fo:language="en" fo:country="US"/></style:default-style>{named}</office:styles></office:document-styles>"#
    );
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    w.start_file("mimetype", stored).unwrap();
    w.write_all(b"application/vnd.oasis.opendocument.text")
        .unwrap();
    for (name, data) in [("content.xml", content), ("styles.xml", styles)] {
        w.start_file(name, SimpleFileOptions::default()).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.start_file("META-INF/manifest.xml", SimpleFileOptions::default())
        .unwrap();
    w.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.4"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/></manifest:manifest>"#).unwrap();
    w.finish().unwrap().into_inner()
}

const NAMED: &str = r#"<style:style style:name="Standard" style:family="paragraph"/>
<style:style style:name="Citat" style:family="paragraph" style:parent-style-name="Standard"><style:text-properties fo:language="da" fo:country="DK"/></style:style>
<style:style style:name="Citat2" style:family="paragraph" style:parent-style-name="Citat"/>
<style:style style:name="Engelsk" style:family="text"><style:text-properties fo:language="en" fo:country="GB"/></style:style>"#;

const AUTO: &str = r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard"><style:text-properties fo:language="en" fo:country="US"/></style:style>
<style:style style:name="P2" style:family="paragraph" style:parent-style-name="Standard"><style:text-properties fo:language="zxx" fo:country="none"/></style:style>
<style:style style:name="T1" style:family="text"><style:text-properties fo:language="de" fo:country="DE"/></style:style>"#;

const BODY: &str = r#"<text:p text:style-name="Standard">Uden sprog</text:p>
<text:p text:style-name="Citat">Dansk i typografien</text:p>
<text:p text:style-name="Citat2">Arvet af en forælder</text:p>
<text:p text:style-name="P1">English by a direct paragraph property</text:p>
<text:p text:style-name="P2">Ingen korrektur</text:p>
<text:p text:style-name="Standard">Med <text:span text:style-name="Engelsk">engelsk tegntypografi</text:span> og <text:span text:style-name="T1">deutscher Text</text:span> i midten</text:p>"#;

fn lang_ed() -> Editor {
    open(&odt(NAMED, AUTO, BODY))
}

/// The runs of a paragraph that is all one language.
fn whole(ed: &Editor, flat: usize, code: u32) -> Vec<u32> {
    vec![0, texts(ed)[flat].chars().count() as u32, code]
}

fn codes(ed: &Editor, flat: usize) -> Vec<u32> {
    ed.language_runs(flat)
}

#[test]
fn reads_languages_from_styles_and_marks() {
    let ed = lang_ed();
    assert_eq!(texts(&ed).len(), 6);
    // The default style's English does not count: unmarked is mixed.
    assert!(codes(&ed, 0).is_empty());
    assert_eq!(ed.language_at((0, 2), (0, 2)).lang, None);
    // A paragraph style says Danish, and so does a child of it.
    assert_eq!(codes(&ed, 1), whole(&ed, 1, 1));
    assert_eq!(codes(&ed, 2), whole(&ed, 2, 1));
    // An automatic paragraph style, and "no language" (zxx).
    assert_eq!(codes(&ed, 3), whole(&ed, 3, 2));
    assert_eq!(codes(&ed, 4), whole(&ed, 4, 3));
    // A character style (English), a span with another language (German:
    // no dictionary, so not proofed), and text between with no language.
    let t = texts(&ed)[5].clone();
    let en = t.find("engelsk").unwrap();
    let de = t.find("deutscher").unwrap();
    assert_eq!(
        codes(&ed, 5),
        [
            en as u32,
            (en + "engelsk tegntypografi".chars().count()) as u32,
            2,
            de as u32,
            (de + "deutscher Text".chars().count()) as u32,
            3
        ]
    );
    let v = ed.language_at((1, 3), (1, 3));
    assert_eq!(v.lang.as_deref(), Some("da"));
    assert!(!v.direct, "from the style");
    assert!(ed.language_at((5, 0), (5, 40)).mixed);
}

#[test]
fn a_selection_gets_a_language_in_one_undo_step() {
    let mut ed = lang_ed();
    let before = texts(&ed);
    assert!(ed.set_language((0, 0), (0, 4), LangChoice::English, 0.0).ok);
    assert_eq!(codes(&ed, 0), [0, 4, 2]);
    let v = ed.language_at((0, 0), (0, 4));
    assert_eq!(
        (v.lang.as_deref(), v.direct, v.mixed),
        (Some("en"), true, false)
    );
    assert!(ed.language_at((0, 0), (0, 10)).mixed);
    // Across two paragraphs, Danish.
    assert!(
        ed.set_language((0, 2), (1, 5), LangChoice::Danish, 5000.0)
            .ok
    );
    assert_eq!(codes(&ed, 0), [0, 2, 2, 2, 10, 1]);
    assert_eq!(codes(&ed, 1), whole(&ed, 1, 1));
    // One undo step each; the text never changes.
    assert!(ed.undo().ok);
    assert_eq!(codes(&ed, 0), [0, 4, 2]);
    assert!(ed.undo().ok);
    assert!(codes(&ed, 0).is_empty());
    assert_eq!(texts(&ed), before);
    assert!(ed.redo().ok);
    assert_eq!(codes(&ed, 0), [0, 4, 2]);
    ed.check_derived().unwrap();
}

#[test]
fn a_caret_sets_the_whole_paragraph() {
    let mut ed = lang_ed();
    // Words in it already have their own language.
    assert!(ed.set_language((5, 0), (5, 3), LangChoice::Danish, 0.0).ok);
    assert!(
        ed.set_language((5, 7), (5, 7), LangChoice::English, 5000.0)
            .ok
    );
    let n = texts(&ed)[5].chars().count() as u32;
    assert_eq!(
        codes(&ed, 5),
        [0, n, 2],
        "one language, the marks under it cleared"
    );
    assert!(ed.undo().ok);
    assert_eq!(codes(&ed, 5)[..3], [0, 3, 1]);
    // "Automatisk" on the paragraph takes the direct language off: the
    // style's (Danish) shows through for a paragraph that has one.
    assert!(
        ed.set_language((1, 4), (1, 4), LangChoice::English, 9000.0)
            .ok
    );
    assert_eq!(codes(&ed, 1), whole(&ed, 1, 2));
    assert!(
        ed.set_language((1, 4), (1, 4), LangChoice::Auto, 14000.0)
            .ok
    );
    assert_eq!(codes(&ed, 1), whole(&ed, 1, 1));
    // "Ingen korrektur" on text.
    assert!(
        ed.set_language((2, 0), (2, 5), LangChoice::None, 20000.0)
            .ok
    );
    assert_eq!(
        codes(&ed, 2)[..6],
        [0, 5, 3, 5, texts(&ed)[2].chars().count() as u32, 1]
    );
    ed.check_derived().unwrap();
}

#[test]
fn an_empty_paragraph_and_typed_text_keep_the_language() {
    let mut ed = lang_ed();
    assert!(ed.insert((0, 10), "\n", 0.0).ok);
    assert_eq!(texts(&ed)[1], "");
    assert!(
        ed.set_language((1, 0), (1, 0), LangChoice::English, 5000.0)
            .ok
    );
    assert_eq!(ed.language_at((1, 0), (1, 0)).lang.as_deref(), Some("en"));
    assert!(ed.insert((1, 0), "typed", 9000.0).ok);
    assert_eq!(codes(&ed, 1), [0, 5, 2]);
}

#[test]
fn survives_saving_and_reopening() {
    let mut ed = lang_ed();
    assert!(ed.set_language((0, 0), (0, 4), LangChoice::English, 0.0).ok);
    assert!(ed.set_language((2, 3), (2, 3), LangChoice::None, 5000.0).ok);
    assert!(
        ed.set_language((3, 0), (3, 7), LangChoice::Danish, 9000.0)
            .ok
    );
    let s = ed.save().unwrap();
    // As LibreOffice writes them: language before country.
    assert!(
        s.content_xml
            .contains(r#"fo:language="en" fo:country="US""#),
        "{}",
        s.content_xml
    );
    assert!(
        s.content_xml
            .contains(r#"fo:language="zxx" fo:country="none""#)
    );
    assert!(
        s.content_xml
            .contains(r#"fo:language="da" fo:country="DK""#)
    );
    let back = save_and_reopen(&mut ed);
    assert_eq!(codes(&back, 0), [0, 4, 2]);
    let n2 = texts(&back)[2].chars().count() as u32;
    assert_eq!(codes(&back, 2), [0, n2, 3]);
    assert_eq!(codes(&back, 3)[..3], [0, 7, 1]);
    // What the file brought stays.
    assert_eq!(codes(&back, 1), whole(&back, 1, 1));
    back.check_derived().unwrap();
}

#[test]
fn locked_text_is_refused() {
    let mut ed = lang_ed();
    assert!(
        !ed.set_language((99, 0), (99, 0), LangChoice::Danish, 0.0)
            .ok
    );
    assert!(LangChoice::parse("fr").is_none());
    assert_eq!(LangChoice::parse("zxx"), Some(LangChoice::None));
}
