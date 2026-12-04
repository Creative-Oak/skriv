# Milestone 2: edit and save

**Status: done (2026-11-18).** skriv edits the text of a real ODT in the
browser and saves it. Every part of the file the edits didn't touch is
written back byte for byte, and LibreOffice reads the result. Milestone 3
(formatting, lists, tables, the rest of the editor basics) comes next.

## The decision: Loro first, one source of truth

Edits go into the CRDT (Loro, hybrid encoding, ADR 0008 proposed), never
into the layout input or the model directly. Everything the view shows is
derived from it:

| Edit | Path | Cost (100 pages) |
|---|---|---|
| Typing or deleting inside a paragraph | Loro → that paragraph exported to the model (`codec::ParaExporter`) → its layout input (`from_model::para`) → incremental layout | No input event over 16 ms while typing (Chromium, Apple M4) |
| Enter, joins, deleting across paragraphs, paste of several lines, lists, styles, undo, redo | Loro's events → the top-level blocks that changed re-read, exported, converted, and spliced into the layout input and the paginator (see "Structural edits" below) | 1.3–3.5 ms natively, 2.5–6 ms in the browser's core call (was ≈ 24–44 ms and 46–56 ms) |
| Save | Loro → `codec::export` against the import baseline → `skriv-odf` writer over the source file | — |

The alternative, editing the model and adding the CRDT later, was rejected:
every edit operation would have had to be rewritten as a CRDT operation
later, and undo, attribution and the LibreOffice return path (Spike 4)
already sit on Loro.

**Offset maps.** Layout text and CRDT positions count differently: a field
shows its value, a footnote its citation, a run of spaces its spaces, and a
bookmark or frame nothing, but each is one position in the CRDT. Every
paragraph's layout input carries a `ParaMap` between the two, built in the
same pass that builds the text, so they can't drift.

**Undo** is Loro's `UndoManager`, in steps the editor groups: a burst of
typing (pauses under a second) or of deleting is one step; Enter, a join or
a paste is one step on its own. Each step remembers the caret before and
after it.

## What was built

| Piece | Where |
|---|---|
| Editing core | `crates/editor` (`skriv-editor`): open, insert, delete, split, undo, redo, save, in layout positions |
| Single-paragraph export | `skriv-crdt`: `codec::ParaExporter`; `LoroFlowDocument::refresh` (after undo) |
| Offset maps, single-paragraph conversion | `skriv-layout`: `input::ParaMap`, `from_model::para` |
| Browser API | `crates/wasm`: `Session` (was `Viewer`) adds `insert`, `delete`, `split`, `undo`, `redo`, `save`, `vertical`, `selection_rects`, `editable` |
| App | `packages/app`: view B's editing from Spike 2 (`editing.ts`: caret, selection, EditContext or hidden textarea, keyboard, mouse, plain-text clipboard), incremental redraw (`flow.ts`), Fortryd/Gentag, "Gemt / Ikke gemt", Gem (Ctrl+S) |
| Checks | `crates/editor/examples/stress.rs`, `fidelity/scripts/edit_roundtrip.py` |

Saving writes back to the opened file where the browser allows it (Chrome
and Edge, through the File System Access API); elsewhere, and for files
dropped or opened from a sample, it downloads a copy.

## Verification

**Unit and integration tests** (`cargo test -p skriv-editor`): offset maps
agree with the CRDT for every paragraph of the generated corpus; typing and
deleting give exactly the layout input a full rebuild gives, and the same
layout; Enter and Backspace split and join; deleting across paragraphs
joins them; undo and redo go in the right steps and put the caret back;
saving keeps every untouched element byte for byte and the edit reads back.

**The LibreOffice corpus** (`python3 -I fidelity/scripts/edit_roundtrip.py
fidelity/corpus/libreoffice`, LibreOffice 26.8.3.1): every file is edited
(text typed into every fifth paragraph, Enter, Backspace, Enter), saved,
and opened by LibreOffice.

| Result | |
|---|---|
| Files edited and saved | 476 of 480 (3 encrypted, 1 not a text document) |
| Edits | 3,113 insertions, 471 Enters, 471 joins; no panics |
| **Untouched elements preserved byte for byte** | **147,225 of 147,225** |
| Offset maps that disagree with the CRDT | 0 |
| **LibreOffice opens the saved file** | **475 of 476**; the one it can't open it can't open unedited either (`unreferenced_stream.odt`) |
| **Typed text LibreOffice finds** | **all of it, in all 475** |

**In the browser** (the app's pane, Chromium): typing, Enter, Backspace
joining paragraphs, and five undos back to the original, through both
EditContext and the textarea path (`?input=textarea`).

## Found and fixed

- **Typing into a number cell was invisible in LibreOffice.** A table cell
  with `office:value-type="float"` (or currency, date) is shown by its value,
  not its text. Editing such a cell's text now makes it a text cell, as
  LibreOffice does; undo restores the number.
- **A field's text merged into the text before it** in the offset map,
  shifting every position after a field by one.
- **Adding a top-level paragraph without changing any existing one** (Enter
  in an empty paragraph) changed `office:text` without reporting it, so the
  fidelity check counted the body as damaged. The file was right; the
  report now names the body as touched.
- **Paragraphs the CRDT holds as opaque blocks** (a section inside a table,
  a table the codec can't model) are laid out but can't be edited: 101
  paragraphs in 7 of 476 files. Edits there are refused before any undo
  step opens, and the app says so ("Den her del af dokumentet kan ikke
  redigeres endnu").

## Structural edits are incremental (2026-11-18)

Everything that isn't typing inside one paragraph used to derive the whole
document again. Now `Editor::sync` re-derives only what changed:

1. **What changed.** The CRDT subscribes to Loro's events. They name tree
   nodes, which are traced up to their top-level ancestor in the body (a
   section, list, table, or the flow holding body paragraphs). Undo and redo
   produce the same events, so they need no special case. An event outside the
   tree (the styles map) means "everything".
2. **What differs.** The editor keeps one `Top` per top-level block (a body
   paragraph, section, list, table or embed): its ID, a content hash (body
   paragraphs only), how many layout blocks and paragraphs it gave, what it
   left out, and the places (list items, cells) it registered. The touched
   nodes are read again and compared by ID and hash with the `Top`s; what
   differs is one run from the first to the last difference.
3. **Re-derive the run.** Only those nodes are exported
   (`ParaExporter::nodes`), converted (`from_model::blocks`; list numbers
   depend on nothing outside their top-level block) and put in; places, locked
   paragraphs and omissions follow. One `EditHint::Splice` goes to the
   paginator. Inside the run, a body paragraph whose ID and content hash
   are unchanged keeps what was derived from it (added for replace-all,
   `docs/phase1/m9-find.md`). That is only right while a body paragraph's
   layout input depends on nothing but its own content: if outline
   numbering of headings ("2.1") is added, a heading's label depends on the
   headings before it, and the hash or the reuse must take that into
   account.

Also made cheap: the CRDT's paragraph index re-indexes only the touched
top-level nodes (it re-indexed everything, ≈ 5 ms), and looking up a node ID
no longer re-indexes everything.

**Still derives the whole document:** an edit that changes the styles map (the
first list in a document adds a list style: ≈ 22 ms on 100 pages), an event
the editor cannot place, a resync that can't find a node it needs, and opening.
Typing stays on its own path (`rederive`).

**Checked.** In debug builds (`Editor::check_derived`, always on in this
crate's tests) every edit's result is compared with deriving the whole document
afresh: layout input, places, omissions, locked paragraphs; and every spliced
layout with a fresh paginator's. Random sequences (Enter, joins, deletes,
paste, list toggles, indent, styles, typing, bold, table rows and columns,
notes, undo, redo) run on the generated corpus and the 100-page letter in the
unit tests (a 12 × 150-step run over the corpus, about 16,500 edits, also
passed). This found one old bug: footers' "page N of M" were wrong on pages
rebuilt incrementally when the document has endnote pages.

**Timings** (100-page letter, a list of ten items in the middle, median of 7;
Apple M4, machine busy):

| | Before, native | After, native | After, Chromium (core call) |
|---|---|---|---|
| Enter in a list item | 31 ms | 1.4 ms | 2.8 ms |
| Backspace joining two list items | 24 ms | 1.3 ms | 6 ms |
| Delete across 3 paragraphs | 27.6 ms | 3.2 ms | 2.5 ms |
| Paste of 3 paragraphs | 43.9 ms | 1.6 ms | 3.2 ms |
| Undo of each | ≈ 23.5 ms | 1.5–3.5 ms | 2.5–6 ms |

Of the native 1.3–3.5 ms, deriving is ≈ 0.2 ms; the rest is the paginator's
splice (it rebuilds the pages after the edit). `crates/editor/examples/structural.rs`
measures this.

## Selecting with the mouse (2026-12-04)

A double click selects a word (or a run of spaces or of the same
punctuation), a triple click the paragraph, and dragging on from there
extends by words or paragraphs; Shift+click still extends. The clicks are
counted by the app (within 500 ms and 6 px), since Chromium's
`PointerEvent.detail` is 0 on `pointerdown`; taps count the same way. The
caret on a new, empty line now stands where its text will start (it was
drawn after the line's placeholder space, 3 pt to the right).

## Not done

- **Formatting** (bold, italic, styles), lists (Enter in a list item adds a
  paragraph to the item, not a new item), tables (rows, columns), images:
  milestone 3.
- **Clipboard** (was plain text): now keeps formatting, lists and tables; see m3-formatting.md.
- **The core is 1.98 MB gzipped (1.44 MB brotli)**, down from 2.54 MB in
  milestone 8 ([m8-size.md](m8-size.md)): `wasm-opt`, no `zopfli`, `opt-level
  = "s"` for Loro and the font stack. Loro is still the largest part;
  `"z"` for it would save 0.13 MB more but slows typing 17%. Loading the
  editor after the first paint (a second wasm module) is the next step.
- **Saving writes plain ODT.** The skriv state Spike 4 puts in the file
  (IDs, version, snapshot, so a copy edited in LibreOffice comes back as a
  suggestion) isn't written yet.
- **Not tested**: screen readers, phones, Firefox and Safari themselves
  (the textarea path ran in Chromium), Windows input methods.
