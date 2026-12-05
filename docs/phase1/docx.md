# DOCX, natively

[ADR 0011](../adr/0011-native-docx.md). `crates/docx` (`skriv-docx`) reads a
.docx into the model and writes the model back as .docx, in Rust, in the
browser, with no conversion service.

## How it fits

```
.docx --docx_to_odt--> ODT (in memory) --skriv_odf::read--> model --editor, layout--> ...
.docx <--odt_to_docx(odt, original)-- ODT <--Editor::save-- model
```

The reader maps WordprocessingML the way LibreOffice's writerfilter does;
Word's built-in style names (always English in `w:name`) become LibreOffice's
ODF names (`heading 1` is `Heading_20_1`, `Normal` is `Standard`), so the
editor, the layout and find work unchanged. The writer keeps a style's
original `w:styleId` where there is one. The wasm `Session` sniffs the file
(`PK` and a `word/document.xml` is DOCX), remembers the format and the
original package, and saves in the same format (`save_docx`, `to_docx`);
the app's File menu has "Gem som Word-dokument (.docx)" and "Gem som ODT".

## What is mapped

| Area | Read | Write | Notes |
|---|---|---|---|
| Paragraphs, runs, direct formatting | yes | yes | bold, italic, underline, strike, caps, small caps, hidden, size, colour, highlight and shading, font, super/subscript, spacing, `w:lang` |
| Styles | yes | yes | `basedOn`, `next`, outline level, defaults and `docDefaults`; paragraph and character styles; table styles are resolved into the cells |
| Paragraph properties | yes | yes | alignment, indents (hanging, first line), spacing and line spacing, keep with next/lines, widow control, page break before, borders, shading, tab stops with leaders, outline level |
| Lists | yes | yes | one list style per `w:num`; levels by `ilvl`; bullet, decimal, letters, roman; restart overrides; levels with number format `none` are not lists |
| Tables | yes | yes | grid, widths, `gridSpan`, `vMerge`, borders, shading, cell margins, vertical alignment, header rows, row height, keep-together |
| Pictures | yes | yes | inline and anchored (position, wrap, distances, behind text); size, alt text and title; `mc:AlternateContent` |
| Footnotes and endnotes | yes | yes | separators regenerated |
| Comments | yes | yes | author, date, initials, ranges |
| Sections | yes | yes | page size, orientation, margins, header and footer distances, first-page and even/odd headers and footers, `titlePg`; section breaks become master pages |
| Page and line breaks, tabs | yes | yes | a page break in the middle of a paragraph splits it |
| Hyperlinks, bookmarks | yes | yes | external and internal |
| Fields | PAGE, NUMPAGES | PAGE, NUMPAGES | other fields (TOC, REF, SEQ, DATE, ...) are read and written as the text they showed |
| Document properties | title, creator, dates | fresh package only | a document from a DOCX keeps its own `docProps` unchanged |
| Tracked changes | `w:ins`, `w:del`, `w:moveTo`, `w:moveFrom` with author and date, as ODF change records; deleted text kept in the record | the same, with fresh ids | listed under "Ikke vist"; formatting and paragraph-mark changes are not carried, see below |

**Carried through unchanged** (a document that came from a .docx): theme,
settings (with `footnotePr`, `endnotePr` and `evenAndOddHeaders` added where
the document needs them), font table, web settings, custom XML, document
properties, glossary, people, comments extensions, unknown parts and
relationships; `styles.xml` and `numbering.xml` are the original's text with
the styles and numbering definitions the document needs appended. Media nothing
refers to any more is dropped.

**Regenerated:** `document.xml`, headers, footers, footnotes, endnotes,
comments (with their ids), `[Content_Types].xml`, the main part's
relationships.

A document that came from an ODT gets a fresh, minimal package: styles for
what is used, numbering, settings, core and app properties.

**Lost or flattened** (the model has no slot, or the reader does not look):

- Tracked changes: insertions and deletions are kept (see the table), so a
  reviewed file is not accepted by opening and saving it. Formatting changes
  (`w:rPrChange`, `w:pPrChange`) are read as the formatting they ended up with
  and not written; an inserted or deleted paragraph mark is not tracked (the
  runs in it are); a move is written back as a deletion and an insertion; a
  deletion that spans paragraphs is written into one paragraph with line
  breaks; changes in headers and footers are accepted (insertions) or dropped
  (deletions). Each is reported in the reader's notes.
- Unknown in-paragraph XML: the model's `Slot` is ODF-only, so run-level
  elements without a mapping (smart tags, `w:sdt` content controls other than
  their content, custom XML markup, `w:proofErr`, rsids) are dropped.
- Fields other than the page number and count become fixed text (a table of
  contents is plain paragraphs after a save).
- Text boxes, shapes, charts, SmartArt, equations (`m:oMath`), VML.
- Multi-column sections (the section is read as one column).
- Line numbering, page borders, footnote numbering restart per section,
  document protection.
- Edits to a named style are not written back to a carried `styles.xml` (the
  editor does not edit styles yet); styles the document gains are appended.

## Fixtures and tests

`crates/docx/tests/fixtures` (about 135 KB, 16 files): the 13 documents of
`fidelity/corpus/generated` converted by LibreOffice
(`soffice --headless --convert-to docx`), `handwritten-minimal.docx` (one of
everything, plus a theme and a custom XML part to carry) and
`google-docs-style.docx` (explicit run properties everywhere, nil borders,
nine-level numbering, table style `a`), both made by
`fidelity/scripts/make_docx_fixtures.py`; `tracked-changes-pending.docx` (a
LibreOffice-written file with a deletion, a formatting change and an
insertion) and `tracked-changes-two-authors.docx` (insertions and deletions by
two authors, built by hand on the first one's package).

- `tests/mapping.rs`: one test per mapping area (11), tracked changes among them.
- `tests/tracked.rs`: a fixture with insertions and deletions by two authors:
  open (the changes are in the model, not accepted), save, reopen (same
  changes, authors, dates), type elsewhere then save (kept), and LibreOffice
  converts the saved .docx to ODT with the same tracked changes (skipped
  without `soffice`) (4). `crates/wasm` has the same through the editor
  session.
- `tests/roundtrip.rs`: every fixture, docx to model to docx to model equal
  (carried and fresh), a second round stable, ODT corpus to fresh docx with
  the same words and tables, carried parts byte-identical, an edit reaches the
  file (6).
- `tests/order.rs` and `validate()` in `tests/common`: ECMA-376 element order
  for `pPr`, `rPr`, `tblPr`, `tcPr`, `sectPr`, `lvl`, `style`, `tbl`, `tr`,
  `tc`, `wp:anchor`, `wp:inline`, borders; content types for every part;
  relationships resolve; `r:id`s exist; unique `docPr` and bookmark ids; the
  body ends in `sectPr` (4).
- `fidelity/scripts/docx_roundtrip.py <dir>`: each file through `skriv-docx
  roundtrip` (the same code as the browser), then LibreOffice converts the
  original and the saved file to ODT and PDF, and the script compares
  paragraphs, words, tables, images, notes, comments and pages.
- `packages/app/e2e/docx.spec.ts`: open a .docx, type, save as .docx, reopen,
  the text is there; the File menu's two save commands; a reviewed .docx lists
  its tracked changes under "Ikke vist" and Gem keeps them.

## Numbers

`python3 -I fidelity/scripts/docx_roundtrip.py crates/docx/tests/fixtures`
on the final code, 16 fixtures: 14 of 16 open in LibreOffice with the same
words after the round trip. Paragraphs 201 to 203, words 3138 to 3131, tables
6 to 6, images 5 to 5, notes 2 to 2, comments 1 to 1.

The two that differ, both known losses that are not tracked changes:
`figures-captions-fields.docx` (30 to 29 words: LibreOffice's field markup
around a caption number) and `table-of-contents.docx` (202 to 199: the
contents title is dropped with the table of contents, which becomes plain
paragraphs). `tracked-changes-pending.docx` is exempt from the word count in
the script: it carries a formatting change, which is not written, and its
author and date count as words in LibreOffice's record. `tracked-changes-two-authors.docx`
(insertions and deletions by two authors) round-trips with 54 words before and
after. `sections-columns.docx` goes from 4 to 6 paragraphs (a column break is read as a page break, which splits a paragraph).

Wasm, gzipped: 2,164,332 B at the base commit, 2,368,082 B with DOCX
(+203,750 B, about 200 KB; `packages/core/build.sh`). Splitting DOCX into a
lazily loaded wasm module is the planned remedy if this matters; the decision
is deferred to the embed bundle work.
