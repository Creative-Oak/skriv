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
| Enter, joins, deleting across paragraphs, paste of several lines, undo, redo | Loro → whole document read, exported, converted, laid out | ≈ 10 ms natively (Loro read 5.5, export 2.4, conversion 1.7); in the browser 46–56 ms of script and up to ≈ 230 ms to the next paint |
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

## Not done

- **Formatting** (bold, italic, styles), lists (Enter in a list item adds a
  paragraph to the item, not a new item), tables (rows, columns), images:
  milestone 3.
- **Structural edits are slow on long documents**: Enter re-derives the
  whole document. Re-deriving only the two paragraphs involved would make
  it as fast as typing.
- **Clipboard is plain text.**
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
