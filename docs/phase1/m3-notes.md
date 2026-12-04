# Milestone 3: footnotes and endnotes

**Status: shown, insertable and editable in place (2026-12-04).** Footnotes
are laid out at the foot of the page their citation is on, under
LibreOffice's short rule, with the note's own paragraph styles and character
formatting. Endnotes go on pages after the body. A footnote or endnote can be
inserted at the caret (Indsæt menu), and the caret goes into it: **a note's
paragraphs are paragraphs of the document**, typed in where they are drawn.
Typing, Enter, Backspace, Delete, bold/italic/underline, paste, undo and redo
work in them through the same paths as in the body (see "Notes in place
(core)" and "Notes in place (app)" below). The note panel is gone.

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
| **The view** | `Session::page_notes(i)` (lines as `page_furniture`, plus the rule); `Doc.notes`. The rule and the citation numbers are drawn in the page's paper layer next to headers and footers; the notes' text is in the flow, after the body, one `role="note"` group per note ("Fodnote 1"), so a screen reader reads it (see "Notes in place (app)"). |
| **Inserting a note** | Indsæt menu (next to Tabel): Fodnote, Slutnote, and Gå til noten (with the caret at a citation; in a note it reads Tilbage til teksten). `Editor::insert_note(at, endnote, now)`: an object character at the caret with a new `Note` (citation: the next number after the highest in the document, `text:id` `ftnN` or `ednN` not yet used, body: one empty paragraph in the "Footnote" or "Endnote" style if the document has one), one undo step. The app then puts the caret in the note's empty paragraph. Fodnote and Slutnote are off with the caret in a note. |
| **Editing a note's text** | In place, as body text (below). The core still has `Editor::set_note_text(flat, k, text, now)` (the note's text as plain lines, one undo step), which the app no longer uses. |
| **Saving** | An untouched note: its source bytes, also when the paragraph around it is edited (checked). An edited or new one: regenerated, `text:note-citation` kept. LibreOffice opens the result and its text export has the note text (see below). |

## What editing in place needed (done in the core, see below)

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

## Notes in place (core)

**CRDT shape.** The logical document ends with a top-level
`Container { kind: "notes" }` (id `skriv:notes`). It holds one
`Container { kind: "note", id: <the note's node ID> }` per editable note, its
children the note's body paragraphs (one flow, like a section's). The
citing paragraph's `obj` JSON is the `Note` with its body blocks emptied. A
note whose body isn't one or more paragraphs (a list, a table, nothing) stays
whole in the object, opaque and locked. Deleting a citation leaves an orphan
container, which export ignores; undo restores the reference. Old snapshots
(bodies inside the object, no notes container) open unchanged: those notes are
inline, locked, and still editable through the panel API, and an untouched one
is still written from its source bytes.

**Preservation.** `Baseline` keeps, per note, its stripped JSON and the IDs of
its body paragraphs as read (`note_bodies`), and per paragraph the notes it
cites (`para_notes`). The body paragraphs are registered like any paragraph
(`base.paras`). On export the exporter takes the notes container out and looks
bodies up by note ID (`NoteBodies`, a closure, so the per-keystroke
`ParaExporter` reads only the notes of the paragraph it exports). A note is
copied from its source bytes only when the stripped JSON and every body
paragraph (same IDs, same order) are unchanged; otherwise the `text:note`
element is regenerated around the body paragraphs, each exported through the
normal paragraph baseline (untouched ones copied verbatim, the edited one
regenerated). A citing paragraph whose notes changed is not copied as read.
`Baseline::rebase` records the stripped JSON; `adopt` walks the notes container
like any other, so the paragraphs in it are adopted.

**Addressing.** Note paragraphs get ordinary flat indices **after all body
paragraphs**, in the order of their citations (`input::Doc::all_paras()`;
`Doc::paras()` is still the body only, `note_paras()` the notes', each with
`(citing flat, k, j)`; `body_len()`, `note_at(flat)`). They shift like any flat
index and are recomputed on every derive. `Editor::note_of(flat)` says which
note a paragraph belongs to. The editor's `Top`s are the body's top-level
blocks; the notes container is not one. Each `Top` remembers the notes it
cites, and the editor keeps a hash of each note's body (`note_sigs`): when the
events touch the notes container, the notes whose hash changed make the
paragraphs citing them derive again (an Enter in a note, undo and redo are
found this way). Typing in a note re-derives its citing paragraph.

**Editing.** Insert, split, join, delete, format, paste, undo, redo all
go through the body's code paths and `Editor::sync`. Rules: Backspace at the
start of a note's first paragraph and Delete at the end of its last do nothing
(`delete` refuses a range that leaves its region: the body or one note);
`Editor::clamp(anchor, focus)` keeps a selection in the anchor's region (the
wasm layer applies it to selection rectangles, delete, format, copy, paste
and the character values); paste into a note takes plain paragraphs with
character formatting (no styles, headings, lists or tables); lists, tables and
pictures refuse note paragraphs, and a note can't hold a note. The clipboard
drops citations (it did before), so a copied citing paragraph brings no note
IDs to clash. The panel API (`insert_note`, `note_text`, `set_note_text`) works
on the new shape: a new note is a container with one empty paragraph in the
"Footnote" style; `set_note_text` leaves paragraphs whose line is unchanged
alone (their formatting too) and rewrites the others as plain text.
`Editor::check_derived` (debug) covers it all.

**Layout.** Note text lines carry their note paragraph's flat index (the
citation label line stays `FURNITURE`, it is not text); they are still in
`Page.notes.lines`, ids `fn:{citing}.{k}.{n}`. `locate`, `hit`,
`vertical` and the selection rectangles look at `Page.notes.lines` too
(`Caret.note`, `Pages::line`). Down from a note's last line stays put;
Up from the first line of a page's body goes to the last *body* line of the
page before. An edit that changes how many note paragraphs there are splices
the citing block (so every page after it is rebuilt, their note lines
renumbered); a splice that changes the body's paragraph count renumbers the
note lines on the pages before it. A note that grows until its citation line
no longer fits moves the citation (and the note) to the next page by the
existing rules. A spliced layout equals a fresh one (tested while a note
grows).

**wasm.** `note_of(flat)` (`[citing, k, j]` or `[]`), `note_para_count()`,
`note_structure()`; `para_text(flat)` and `editable(flat)` work for note
paragraphs; `page_notes` lines carry `p` (the flat index, -1 for the citation
label). `para_count`, `structure`, `outline` and `texts` are still the body's
only, so the current app is unchanged.

**Numbers (2026-11-19).** `cargo test --workspace`: 209 tests (10 new, in
`crates/editor/src/tests/notes.rs`: typing, Enter, Backspace join, Backspace at
the note's start and Delete at its end do nothing, clamping, bold, undo and
redo, paste, byte-identical untouched notes and an edited note keeping its
formatting, the panel API on the new shape, `locate`/`hit` round trip on note
lines, and a note growing until its citation moves to the next page with
`check_derived` and spliced-equals-fresh checked after every edit). Edit
round trip over the LibreOffice corpus: untouched elements byte for byte
140,912 of 140,912; 3,102 of 3,102 insertions; 0 panics; offset maps 0;
footnote inserted 140, found by skriv 140, shown by LibreOffice 136 (the
four LibreOffice doesn't show: a hidden section, a file it can't open, a table
cell and a paragraph with a picture; the pre-change build writes the same
XML for the last two and LibreOffice doesn't show those either); first
existing footnote's text replaced 20, found by skriv 18, shown 20; **bold text
typed into that note in place: 17 files, found by skriv with its bold 16
(the other is a note in a section skriv doesn't lay out), shown by
LibreOffice 17**; pictures 261/261/254; bullets 25 of 28. Page parity 433 of
475.

**Found on the way.** A top-level section, list or table is one `Top`, so the
notes it cites must be the union over its paragraphs (an edit in one
paragraph used to forget the notes of the others). `insert_formatted` finds
its paragraph by ID after the insert: re-deriving a single paragraph does not
know the section it is in, and an endnote in a section that skriv leaves out
(see "Not done") appears in the paragraph's notes then, which shifts flat
indices. That pre-existing difference between a paragraph derived alone and
the whole section (the omission of the endnote) makes `check_derived` fail in
one corpus file (`ooo32780-1`) when typing in it; it is not new.

## Notes in place (app)

**Drawn as text.** `Doc.noteParas` (from `Session::note_structure`: ID, flat
index, `[citing, k, j]`, the stored label, where the citation is, endnote or
not, locked) is read with the structure and again after every edit
(`Doc.readNotes`): inserting a note or pressing Enter in one isn't a
structural edit of the body, so the core doesn't say "structural"; when the
notes change the flow is reconciled. `Doc.linesOf` finds a note paragraph's
lines in the pages' note lines by flat index (`notePages` keeps which pages);
`Flow` gives each note paragraph a `<p data-note>` in a `div.notes` after the
body, grouped per note in `role="note"` elements named "Fodnote 2" or
"Slutnote i", drawn exactly as body paragraphs are. The paper layer keeps the
rule and the citation numbers (`.note-label`).

**Caret and keys.** `Session::locate` says whether the caret is on a note line
(a sixth value), so Home and End use that line (`Doc.lineAt`). The caret and
the selection stay in their region, the body or one note
(`Session::region_bounds`, `Session::clamp`): a drag from the body stops at its
end; the arrow keys, Ctrl/Cmd+Home and End and select all stay in the note;
Backspace at a note's start and Delete at its end do nothing. A click on a
note's text puts the caret there (it used to open the panel). Going into a
note says "Fodnote 1" to a screen reader, and leaving it "Tilbage i
teksten". Both input surfaces (EditContext and the textarea) hold the note
paragraph as they hold a body paragraph.

**A bug on the way.** `page_notes` cut each line's last run at the end of its
paragraph instead of where the next line starts, so a note of two lines drew
its text twice, the first line running on past the margin. Fixed in
`furniture_json` (the next line of the same paragraph has the same ID), which
helps headers and footers that wrap too.

**Printing.** Footnotes and endnotes were never printed: the print pages had
the body, headers and footers only. Now they have the rule, the numbers and
the notes' text.

**Numbers (2026-12-04).** `cargo test --workspace`: 210 tests, all pass (1 new
in `crates/wasm`: a wrapped note's lines each hold their own text, `locate`
marks note lines, `region_bounds` and `clamp`). App e2e, the notes' 6 tests in
each of the 3 browser projects (18): the footnote as text under the rule;
Indsæt › Fodnote, typing, Enter, undo in four steps; a click in the note,
Backspace, Delete, arrows and select all stay in it, Ctrl+B; Gå til noten and
Tilbage til teksten; Indsæt › Slutnote typed in place; a long note line by
line. And one print test (the footnote is in the PDF). Full suite: 481 passed,
21 skipped, 8 failed. The 8 failures are clipboard and find tests that
also fail when the suite runs in parallel without this change: they press
Ctrl+B or paste bold text while the bold font is still on its way, or time
replace-all under load; run alone they pass, with or without it.

**Not done:** notes in headers, footers and text frames; the notes still opaque
(lists or tables in a note body); spell checking and find in notes (they
cover the body only); a click on a citation number in the note area doesn't
go to the citation (Indsæt › Tilbage til teksten does).

## Renumbering (2026-12-04)

Notes are numbered in document order, footnotes and endnotes each from
their own start, in the format the file's `text:notes-configuration` gives
(`style:num-format`, `text:start-value`; LibreOffice's default for endnotes
is `i`, `ii`, …). A note inserted before others takes its number and the
ones after it move up; undo puts them back. A note with its own label
(`text:label`) keeps it and is not counted. The labels are derived
(`from_model::note_labels`), so the layout's full and incremental paths
agree; the stored `text:note-citation` of a note nobody touched is written
back as it was, and LibreOffice and Word number the notes themselves on
opening.

## Not done

- A long note split across pages (LibreOffice does), and the separator for a
  note continued from the page before.
- Endnotes at the end of a section; restart per page or chapter, citation
  styles and the "Endnote" page style of the file's note configuration (a
  file that restarts per page or chapter keeps its stored citations).
- ~~Renumbering~~: done 2026-12-04, see below.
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

- `packages/app/e2e/app.spec.ts` (footnotes and endnotes) and
  `e2e/print.spec.ts`: see "Notes in place (app)".
- `crates/wasm/src/lib.rs`: `note_paragraphs_are_drawn_line_by_line_and_located`.
- `crates/layout/tests/engine.rs`: every note on its citation's page, below
  the text, above the foot, one label per note; a note that doesn't fit moves
  its citation's line to the next page; incremental and spliced layout with
  notes equals a fresh one.
- `crates/editor/src/tests.rs`: the municipal letter's footnote is at the
  foot of page 1 (label, 10 pt text in the hanging indent, rule, below the
  body); inserting a footnote (number, ID, caret, text, save and reopen, undo
  and redo); editing a note's text changes only that note; typing around a
  note leaves it byte-identical; endnotes on a page after the body.
- `crates/editor/examples/stress.rs` and `fidelity/scripts/edit_roundtrip.py`:
  a footnote is inserted into every file's first suitable paragraph and the
  first existing footnote's text replaced; skriv finds both again on
  reopening, and LibreOffice's text export has both.
