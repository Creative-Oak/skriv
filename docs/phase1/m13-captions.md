# Milestone 13: numbered captions and cross-references

**Status: works (2026-12-05), see "Not verified" below.** Every action is one
undo step, lives in the Loro document and reaches the other people in a co-edit.
Read-only documents refuse all of it.

## What it does

| | |
|---|---|
| **Billedtekst…** | Indsæt › Billedtekst…, the picture menu, the palette and `%billedtekst`, on a selected picture or text box ("Figur N: text", below) or with the caret in a table ("Tabel N: text", above). The dialog asks for the label (Figur, Tabel, Illustration, your own: each label counts for itself), the place (over or under) and the text. A frame that has a caption cannot be given another. |
| **Numbers** | The number is a `text:sequence` field, numbered in document order each time the document is derived: move, cut, paste, delete or insert a figure and the numbers follow; undo gives them back. A figure is a caption frame (the picture and its caption as one unit, so `[ht]` and `[hb]` floats move them together). |
| **Henvisning…** | Indsæt › Henvisning… or `%ref`: a picker over Figurer, Tabeller, Overskrifter and Fodnoter with their number and text now, a search, and the form: "Figur 3", the number alone, the whole caption, "side 4", the page alone, ovenfor/nedenfor, a heading's text or number. |
| **Resolution** | A reference shows what its target has now. It is derived in the layout (`xref.rs`), not stored text; what the file caches is written at save time. A page reference is settled after layout. A reference whose target is gone shows "Fejl: henvisning ikke fundet" in a muted colour; "Find brudte henvisninger" (palette) lists them, Enter goes to one. |
| **Ctrl/Cmd+click** | on a reference puts the caret at its target (a caption: its paragraph; a heading: its start). |
| **Clipboard** | A caption frame is one anchor chip: copied or cut it takes its picture and caption along (`%fig{...}`/`%tekstboks{...}` in plain text). A reference is `%ref{Figur 3}` in plain text and carries its field in the skriv flavour: pasted into a document that holds its target it is a reference again (a single `%ref{label}` as plain text relinks when one target has that label), else it is its text. |

## How it is built

- `crates/layout/src/xref.rs`: `analyse` finds every target (a caption, a heading, a note, a bookmark) in document order; `show` says what a format reads as. `from_model` draws derived fields from a thread-local `Refs` (like the clock), keyed by paragraph and field index; paragraphs with derived fields are laid out twice, so page references are right.
- `crates/editor/src/xrefs.rs`: `renumber_refs` writes the numbers to the fields (`meta.dirty`), `settle_pages` the pages, `resolve_fields` refreshes the cache and `text:sequence-decls` at save time.
- `crates/editor/src/captions.rs`: `add_caption`, `insert_reference`, `broken_references`, `reference_target`, the clipboard token.
- A caption frame is the LibreOffice form: an outer `draw:frame` with a `draw:text-box` that holds the picture (as-char) and the caption paragraph (style Caption) with `<text:sequence text:name="Figure" text:formula="ooow:Figure+1" style:num-format="1">`. The text lives in the CRDT's box containers; the picture rides in the frame JSON as a stub paragraph, which keeps the source paragraph's ID so the seed is the same for everyone (`SEED_FORMAT` 3, see collab.md). The layout makes one image: the picture plus the box text, which `fill_box` lays out below (or above) the picture. The frame's graphic style descends from `Frame`, which LibreOffice needs to read the box as a text frame.
- A table's caption is a paragraph before or after the table with the sequence "Table".
- A heading reference makes a bookmark pair `_Ref<9 digits>` round the heading text (`text:bookmark-ref`); a note reference is `text:note-ref`; a caption is `text:sequence-ref` with `text:ref-name` on the sequence. Formats are LibreOffice's: `category-and-value`, `value`, `page`, `direction`, `text`, `caption`.
- The app: `captiondialog.ts`, `refdialog.ts`, `picbox.ts` (the picture inside a box), `clipboard.ts` (`%ref`).

## DOCX

Read: `SEQ name \* ARABIC` (simple or complex) becomes a `text:sequence`; `REF`, `PAGEREF` and `NOTEREF` become `text:bookmark-ref` (text, page, number with `\r`/`\n`/`\w`, direction with `\p`); the `_Ref` bookmarks are kept.

Write, as Word's Insert Caption and Cross-reference do: the number as `<w:fldSimple w:instr=" SEQ Figur \* ARABIC ">`, the label and the number inside a `_Ref<digits>` bookmark (and the number alone in a second one, for "only number"), a reference as a complex field ` REF _Ref... \h ` / ` PAGEREF ... \h ` (direction `\p`, number `\r`), a note referenced bookmarked round its reference mark. The Caption style is written with the paragraph. A caption frame is a `wps` text box holding the inline picture and the caption paragraph (Word's own form for a caption on a floating picture is a text box too, but a separate one that the person groups); the box has no fixed height (`spAutoFit`) and the fallback copy has no bookmarks (ids are unique). Element order is checked by the repo's order checker (`crates/docx/tests`).

Caveats:
- Word's "Insert caption" on an inline picture puts the caption in the paragraph after it; skriv writes and reads a caption frame as one text box. A Word file with caption paragraphs after pictures is read as plain paragraphs with a `text:sequence` (numbers and references work, the picture and the caption are not one unit).
- `REF` to the caption text only (Word's "Only caption text") and to the whole paragraph become `text` of the bookmark; skriv writes them as label and number.
- `NOTEREF` is read as a bookmark reference; skriv does not rebuild the note link from it.
- A table's caption (a paragraph with a SEQ field) is a plain paragraph in DOCX.

## LibreOffice

`soffice --headless --convert-to pdf` of a file skriv saved shows "Figur 1: ..." for each caption and resolves the references: the number, the direction (LibreOffice writes its own Danish word for it: "under"/"over", skriv writes "nedenfor"/"ovenfor"), the page and the heading text. The same file as DOCX gives the same numbers and "Figur 2" for a reference to label and number. Where LibreOffice differs: a `category-and-value` reference to a sequence inside a frame shows only the number ("2"); skriv shows "Figur 2".

## Not verified

- Caption text height is an estimate in the layout (one line per 6.5 em of text plus padding); a long caption may be a line off until it is edited.
- Word itself was not run; DOCX was checked with the element-order checker, LibreOffice and skriv's own reader.
- A caption on a picture inside a table cell or a text box is not offered.
- Webkit and the textarea input path were not run for the new tests.
