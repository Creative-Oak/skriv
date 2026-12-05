// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Style names across the two worlds. Word's built-in styles are named by
//! `w:name` ("heading 1", "footnote text"), in English whatever the user
//! interface language; LibreOffice, and so the editor and the layout, name
//! the same styles `Heading_20_1` and `Footnote`. Other styles keep their
//! `w:styleId` as the ODF name.

/// (w:name lower case, ODF name, default w:styleId, display name)
pub const BUILTIN: &[(&str, &str, &str, &str)] = &[
    ("normal", "Standard", "Normal", "Standard"),
    ("heading 1", "Heading_20_1", "Heading1", "Heading 1"),
    ("heading 2", "Heading_20_2", "Heading2", "Heading 2"),
    ("heading 3", "Heading_20_3", "Heading3", "Heading 3"),
    ("heading 4", "Heading_20_4", "Heading4", "Heading 4"),
    ("heading 5", "Heading_20_5", "Heading5", "Heading 5"),
    ("heading 6", "Heading_20_6", "Heading6", "Heading 6"),
    ("heading 7", "Heading_20_7", "Heading7", "Heading 7"),
    ("heading 8", "Heading_20_8", "Heading8", "Heading 8"),
    ("heading 9", "Heading_20_9", "Heading9", "Heading 9"),
    ("title", "Title", "Title", "Title"),
    ("subtitle", "Subtitle", "Subtitle", "Subtitle"),
    ("footnote text", "Footnote", "FootnoteText", "Footnote"),
    ("endnote text", "Endnote", "EndnoteText", "Endnote"),
    ("caption", "Caption", "Caption", "Caption"),
    ("header", "Header", "Header", "Header"),
    ("footer", "Footer", "Footer", "Footer"),
    ("body text", "Text_20_body", "BodyText", "Text body"),
    (
        "list paragraph",
        "List_20_Paragraph",
        "ListParagraph",
        "List Paragraph",
    ),
    (
        "hyperlink",
        "Internet_20_link",
        "Hyperlink",
        "Internet link",
    ),
    (
        "footnote reference",
        "Footnote_20_Symbol",
        "FootnoteReference",
        "Footnote Symbol",
    ),
    (
        "endnote reference",
        "Endnote_20_Symbol",
        "EndnoteReference",
        "Endnote Symbol",
    ),
    ("toc 1", "Contents_20_1", "TOC1", "Contents 1"),
    ("toc 2", "Contents_20_2", "TOC2", "Contents 2"),
    ("toc 3", "Contents_20_3", "TOC3", "Contents 3"),
    (
        "toc heading",
        "Contents_20_Heading",
        "TOCHeading",
        "Contents Heading",
    ),
];

/// A name that is safe as an ODF `style:name` and keeps its identity.
pub fn sanitize(id: &str) -> String {
    let mut s: String = id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() {
        s.push('S');
    }
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, 'S');
    }
    s
}

/// The ODF name of a Word style, from its id and `w:name`.
pub fn odf_name(id: &str, name: &str) -> String {
    let lower = name.to_lowercase();
    BUILTIN
        .iter()
        .find(|(n, ..)| *n == lower)
        .map_or_else(|| sanitize(id), |(_, o, _, _)| (*o).to_owned())
}

/// `Table_20_Contents` is "Table Contents".
pub fn decode(odf: &str) -> String {
    odf.replace("_20_", " ")
}

/// Word's name and default id for an ODF style name. `display` is the
/// style's `style:display-name`, if it has one.
pub fn word_names(odf: &str, display: Option<&str>) -> (String, String) {
    if let Some((n, _, id, _)) = BUILTIN.iter().find(|(_, o, _, _)| *o == odf) {
        return ((*n).to_owned(), (*id).to_owned());
    }
    let shown = display.map_or_else(|| decode(odf), str::to_owned);
    let lower = shown.to_lowercase();
    if let Some((n, _, id, _)) = BUILTIN.iter().find(|(n, ..)| *n == lower) {
        return ((*n).to_owned(), (*id).to_owned());
    }
    let id: String = shown
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let id = if id.is_empty() { sanitize(odf) } else { id };
    (shown, id)
}

pub fn display_name(id: &str, name: &str) -> String {
    let lower = name.to_lowercase();
    BUILTIN
        .iter()
        .find(|(n, ..)| *n == lower)
        .map_or_else(|| name.to_owned(), |(_, _, _, d)| (*d).to_owned())
        .replace("%ID%", id)
}
