# Milestone 11: Indsæt (links, table of contents, date and time, special characters)

**Status: works (2026-12-04), see "Not verified" below.** Every action is one
undo step and lives in the Loro document, so it survives a reload and reaches
the other people in a co-edit.

## What it does

| | |
|---|---|
| **Link** | Indsæt › Link… or Ctrl/Cmd+K. A selection becomes the link; the caret in a link edits it ("Fjern link" takes it off); no selection inserts the address as the text. An address is checked in the core (`Editor::check_href`): http, https and mailto, a bookmark in the document (`#navn`), `https://` added where it is missing; `javascript:` and the like are refused in Danish. The link is a `link` mark of the CRDT; it is drawn as one, and Ctrl/Cmd+click opens it in a new tab (a plain click only moves the caret). |
| **Table of contents** | Indsæt › Indholdsfortegnelse makes a `text:table-of-content` from the headings 1 to 3, with their page numbers, tab leaders in dots and a link on each entry; "Opdater indholdsfortegnelse" makes the entries again (also for a table that LibreOffice or Word made). An up-to-date table is left alone, so "Opdater" is not an undo step then. The table is a section with the source definition kept as it was; entries are ordinary paragraphs (editable, not locked). |
| **Date and time** | Indsæt › Dato og klokkeslæt…: Danish formats (4. december 2026, 04-12-2026, fredag den 4. december 2026, kl. 18.16, ...). "Opdater automatisk" makes a `text:date` / `text:time` field with a data style of the chosen format, drawn with the clock and updated each time the document is opened; off, it inserts the text as it reads now. The field is an inline object (U+FFFC with an `obj` mark), the format a `number:date-style` / `number:time-style` stored under a `named:` style key. |
| **Special characters** | Indsæt › Specialtegn…: a grid by group (Danish letters, punctuation, currency, maths, arrows, symbols) with a search, each character named; Enter or double click inserts at the caret, the dialog stays open for more. Plain text insertion, one undo step each. |

## How it is built

- The actions are plain functions of the core taking parameters and returning an
  `Outcome`: `set_link`, `remove_link`, `insert_toc`, `update_toc`,
  `insert_date_time(id, auto, clock)`, `insert`. The dialogs only collect the
  parameters (`linkdialog.ts`, `datedialog.ts`, `chardialog.ts`); a command
  palette can call the same functions.
- The clock is a thread-local of the layout (`set_clock`). Without one, a field
  shows what the file cached, so the fidelity harness is unaffected.
- A table of contents is a `Block::Section` whose model-only attributes
  (`skriv:toc-source`, `skriv:toc-title-attrs`, `skriv:toc-title`) carry what
  the ODF export needs; `skriv:` attributes are never written as XML. A
  `text:table-of-content` without a source or a body stays opaque.
- Tab leaders are new in the layout (`TabStop.leader`, drawn as dots, dashes or
  a line) and the view.

## Files

ODT: link as `text:a`, TOC as `text:table-of-content`, fields as `text:date`
and `text:time` with `style:data-style-name`. DOCX (separate lazy wasm):
`w:hyperlink` with an external relationship or `w:anchor`; a TOC as a `w:sdt`
of the "Table of Contents" gallery with a `TOC \o "1-n" \h \z \u` field (n at
most 9); `w:fldSimple` `DATE \@ "picture"` and `TIME`. They read back to the
same model (tests in `crates/docx/tests/insert.rs`).

## Tests

Core: `crates/editor/src/tests/{toc}.rs`, `crates/editor/tests/{links,datetime}.rs`,
`crates/docx/tests/insert.rs`. App: `packages/app/e2e/insert.spec.ts` (every
dialog with the keyboard and mouse, axe in light and dark) and a read-only case
in `packages/embed/e2e/embed.spec.ts`.

## Not done, and caveats

- Text boxes and shapes (out of scope).
- A DOCX table of contents is written without `PAGEREF` fields: the page numbers
  are text until Word updates the field (F9). A complex-field TOC outside a
  `w:sdt` is read as ordinary paragraphs.
- A date field read from a Word complex field uses a reference date as its
  display (a `w:fldSimple` keeps its cached text).
- Two people adding the same date format at the same moment write the same
  `named:` style key; one wins.
- No context-menu entry "Opdater indholdsfortegnelse" (the app has no context
  menu yet); the core's `toc_at` is there for it.
