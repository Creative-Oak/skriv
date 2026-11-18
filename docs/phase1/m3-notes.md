# Milestone 3: footnotes and endnotes

**Status: shown and insertable; text edited in a panel, not in place
(2026-11-18).** Footnotes are laid out at the foot of the page their
citation is on, under LibreOffice's short rule, with the note's own
paragraph styles and character formatting. Endnotes go on pages after the
body. A footnote or endnote can be inserted at the caret (Indsæt menu) and its
text edited (click on it, or Indsæt › Rediger note); one undo step each. Saving
writes an edited note regenerated and every other element byte for byte.
Editing a note's text *in place* (caret in the page's note area, typing,
Enter, Backspace, formatting) is not built; see "What editing in place needs".

## Design: a typed inline, `Inline::Note`

Two ways to get at a note's paragraphs were on the table: parse the opaque
slot's `text:note-body` at layout time, or make `text:note` a typed inline.
Typed won, because editing needs the body as model blocks, and because it is
the same route comments (`Inline::Annotation`) took.

| | |
|---|---|
| **Model** | `skriv_model::Note { meta, attrs (text:id, text:note-class), citation: Leaf, body: NoteBody { meta, attrs, blocks } }`, `Note::class()` (`NoteClass::Footnote` or `Endnote`), `Note::new(...)`. The body holds real blocks, so a note's paragraphs carry their own named and automatic styles and spans. `Feature::Note` for the fidelity counts. |
| **ODF reader** | `text:note` with a `text:note-citation` holding only text and a `text:note-body`, in that order, with nothing but white space around them (pretty-printed files too), becomes `Inline::Note`. Anything else (extra children, another order, a citation with markup) stays an opaque slot, as before: shown with the plain text of its body in one paragraph, and counted in "Ikke vist". |
| **ODF writer** | A clean note is copied from its source bytes. One whose body was edited is regenerated (`<text:note ...><text:note-citation>…`), its children visited like any dirty node. |
| **CRDT** | Unchanged in shape: a note is one inline object (an `obj` mark on an object replacement character, so one position, as before), now holding the typed `Note` as JSON. The JSON carries no source origin, so the codec's `Baseline` remembers each note as read (`notes`, by node ID, with its JSON); `export` gives back the source element for a note whose JSON is the one read, and regenerates (and counts as touched) any other. That is what keeps a note byte-identical when only the paragraph around it is edited. |
| **Why not note paragraphs as paragraphs of the CRDT** | The editor's positions (flat paragraph index, offset), hit testing, the caret, the offset maps and undo all assume the body's paragraphs. Making each note body a set of real CRDT paragraphs (a container the codec round-trips) would give typing, Enter, Backspace and formatting in notes for free, but touches the codec, `ParaMap`, `Places`, the flat index and the layout's `Doc::paras()` at once. It is the right next step (below); the typed inline, the baseline and the layout are all ready for it. |

## What works

| | How |
|---|---|
| **Layout input** | `input::Note { at, label, id, endnote, paras }`: `paras` are built by the body's own paragraph conversion (`Builder::blocks`), against the document's styles (the "Footnote" style: 10 pt, 0.6 cm hanging indent in the municipal letter). The stored citation text is kept (`label`); the citation in the text is still drawn small. |
| **Footnote area** | The paginator reserves the note area's real height: the laid-out paragraphs of every note cited on the page, plus LibreOffice's separator (0.101 + 0.018 + 0.101 cm). The notes are placed in the same code: `Page.notes: Furniture { lines, texts, rule }`, ending at the foot of the body area (above a footer). The rule is 25 % of the body width, 0.5 pt thick, at the left margin. Line IDs are `fn:{paragraph}.{note}.{n}`, their `para` is `FURNITURE`, so `locate`, `hit` and the caret never see them. |
| **The citation in the note area** | The label is a line of its own (so the view draws it as any text) at the note's hanging indent, and the first line of text starts at the indent, as LibreOffice does it. A style without a hanging indent gets label, space, text. The number is plain, not superscript, as LibreOffice draws it in the note area. Checked against LibreOffice's own PDF of the municipal letter: label x 56.7 (LibreOffice 56.8), text x 73.7 (73.8), 10 pt. |
| **A note that doesn't fit** | The line holding the citation moves to the next page with its note if the note area would not fit under it (as LibreOffice does for a note that fits on a page of its own). A note taller than the page overflows the page like any line taller than the body does. **LibreOffice splits a long note over two pages instead; skriv doesn't yet.** |
| **Notes in tables** | A row group reserves the heights of the notes of its cells; notes are placed on the page of the line that cites them. |
| **Endnotes** | Collected after the body on pages of their own, in the style of the last body page, from the top margin, each note whole (a page is filled, then the next). Checked against LibreOffice (`text:note-class="endnote"` in the letter): one more page, notes at the top margin, text at the Endnote indent. LibreOffice numbers them from the file's configuration (the municipal letter's endnotes would read i, ii); skriv shows the **stored** citation. Endnotes in a section whose style has its own notes configuration (LibreOffice: collected at the end of the section) are not placed; they are listed in "Ikke vist" (`text:note (slutnote samlet i afsnit)`). |
| **Incremental layout** | The note area is in the pagination state (`Flow.notes`) as before; the notes of a page are derived from its placed lines when pages are rebuilt, so splices and single-paragraph edits give the same pages as a fresh layout (tested with typing in and around cited paragraphs and with splits between them). Endnote pages are recomputed after every layout (they are few). `layout_hash` and the editor's page hash cover the notes. |
| **The view** | `Session::page_notes(i)` (lines as `page_furniture`, plus the rule); `Doc.notes`, drawn in the page's paper layer next to headers and footers (`flow.ts`, `style.css`). Like furniture they are hidden from assistive technology as part of the paper layer: **the note panel is the accessible way to read a note for now.** |
| **Inserting a note** | Indsæt menu (next to Tabel): Fodnote, Slutnote, Rediger note (enabled with the caret at a citation). `Editor::insert_note(at, endnote, now)`: an object character at the caret with a new `Note` (citation: the next number after the highest in the document, `text:id` `ftnN` or `ednN` not yet used, body: one empty paragraph in the "Footnote" or "Endnote" style if the document has one), the caret after the citation, one undo step. The app then opens the note panel on the new note. |
| **Editing a note's text** | A panel above the status row (`#note-editor`): the note's text, one note paragraph per line; Ctrl/Cmd+Enter or Gem saves, Escape or Annullér closes. A click on a note's text in the page opens it too. `Editor::set_note_text(flat, k, text, now)` rewrites the note object (a new value for its mark): one undo step, the number stays, each paragraph keeps its style, **the new text is plain** (character formatting inside the note is lost on edit). Refused for a note holding a list or a table. |
| **Saving** | An untouched note: its source bytes, also when the paragraph around it is edited (checked). An edited or new one: regenerated, `text:note-citation` kept. LibreOffice opens the result and its text export has the note text (see below). |

## What editing in place needs

Click in the note area, type, Enter, Backspace, formatting, caret keys:

1. **Note bodies as CRDT paragraphs.** In the logical document (`LDoc`) a note
   would be a container (`note`, with the class and citation) of paragraphs,
   referenced by the object mark in the citing paragraph (`obj` = the Note
   without its body). `codec::import`/`export` then use the normal paragraph
   baseline for the body, so untouched note paragraphs stay verbatim and a
   dirty note wrapper is regenerated around them.
2. **Flat indices.** Note paragraphs get flat indices after the body's (or
   `Doc::paras()` lists them in a notes section), so `Editor::para_at`,
   `rederive`, `insert`, `split`, `format` and the offset maps work on them
   without changes; Enter at the end of a note stays inside it.
3. **Layout and hit testing.** Note lines would go in `Page.lines` with these
   flat indices instead of `Page.notes.lines`, so `locate` and `hit` find them;
   the engine then places them in the note area (it already reserves and places
   the area).
4. **The view.** Note paragraphs as paragraph elements in the flow
   (`flow.ts` keeps one element per paragraph), a caret and selection drawn
   from `locate`, and the status row's "Side X af N".
5. Deleting the citation must delete the note's paragraphs; undo is Loro's.

## Not done

- A long note split across pages (LibreOffice does), and the separator for a
  note continued from the page before.
- Endnotes at the end of a section; endnote and footnote configuration of the
  file (numbering format, start value, restart per page or chapter, citation
  styles, the "Endnote" page style): the stored citation is shown instead.
- Citation numbers are not renumbered when a note is inserted in the middle
  (LibreOffice renumbers its own on opening; skriv shows what is stored).
- Notes in headers, footers, text frames and comments.
- Notes holding lists or tables are shown but can't be edited.

## Numbers

- Page counts against LibreOffice over its test corpus (475 compared): **426
  the same (was 425)**; `tdf148897` is now right (5 pages, was 4), none got
  worse. The footnotes row of the gaps table is gone (it counted 21 files
  whose note text was not drawn, 1 of them differing). The three files with
  endnotes in sections are as before (`tdf146704`: 1 page, as LibreOffice).
- Edit round trip over the same corpus (476 files saved): untouched elements
  preserved byte for byte **140,887 of 140,887**; LibreOffice opened every
  file; 3,113 of 3,113 typed insertions found. A footnote inserted with a
  text in 140 files: skriv finds all 140 on reopening, **LibreOffice shows
  137 of them** (its PDF; its *text* export leaves footnote text out, so
  the script reads the PDF). The other 3: one in a hidden section, two in
  table cells (one a number-valued cell). The first existing footnote's text
  replaced in 20 files: LibreOffice shows all 20; skriv finds 18 (the other
  2 are endnotes in sections, which it does not lay out).
- `cargo test --workspace`: 145 tests, all pass (the layout and editor
  suites cover notes); `cargo clippy --workspace --all-targets -- -D
  warnings` and `cargo fmt --all` clean; Biome clean; app e2e **156 of 156**
  (was 144; 4 new tests in each of the 3 browser projects).

## Tests

- `crates/layout/tests/engine.rs`: every note on its citation's page, below
  the text, above the foot, one label per note; a note that doesn't fit moves
  its citation's line to the next page; incremental and spliced layout with
  notes equals a fresh one.
- `crates/editor/src/tests.rs`: the municipal letter's footnote is at the
  foot of page 1 (label, 10 pt text in the hanging indent, rule, below the
  body); inserting a footnote (number, ID, caret, text, save and reopen, undo
  and redo); editing a note's text changes only that note; typing around a
  note leaves it byte-identical; endnotes on a page after the body.
- `packages/app/e2e`: the letter's footnote is drawn at the foot of page 1,
  not in the flow; Indsæt › Fodnote and undo; a click on a note's text;
  Indsæt › Slutnote.
- `crates/editor/examples/stress.rs` and `fidelity/scripts/edit_roundtrip.py`:
  a footnote is inserted into every file's first suitable paragraph and the
  first existing footnote's text replaced; skriv finds both again on
  reopening, and LibreOffice's text export has both.
