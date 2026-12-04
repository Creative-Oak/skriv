# Milestone 11: floating pictures, wrap, text boxes

**Status: floats and wrap in the layout and the saved files (measured against
LibreOffice), the placement menu, moving and nudging, the anchor chip, the
clipboard (the picture travels, plain text has a token) and the co-editing rule
are built (2026-12-04). Crop and rotate, shapes and text boxes with text drawn
in them: not yet (phase 5); see the end.**

## What a picture can be

| Choice (Danish) | Stored as | Layout |
|---|---|---|
| I tekst | `text:anchor-type="as-char"` | a character with the picture's width, on the baseline (as before) |
| Flydende: her, ellers øverst (**the default**, `[ht]`) | `skriv:float="ht"`, anchor `char` | a float, below |
| Flydende: her, ellers nederst (`[hb]`) | `skriv:float="hb"`, anchor `char` | a float, below |
| Firkant | `skriv:wrap="square"` + anchor + `svg:x`/`svg:y` | text on both sides, 0.3 cm kept clear left and right |
| Over og under | `skriv:wrap="topbottom"` | the text goes above and below |
| Bag tekst / Foran tekst | `skriv:wrap="behind"` / `"front"` | text runs through it, drawn under or over it |

Anchors for the last four: the character (`char`), the paragraph (`paragraph`) or
the page (`page`, with `text:anchor-page-number`).

### Floats (LaTeX's `[ht]` and `[hb]`)

A float sits at its paragraph, centred in the text column, with the text above
and below. If it does not fit on the page at that point (its height with
margins against the room left under the paragraph's top), `ht` goes to the top
of the next page and `hb` to the bottom of the next page, and the text goes on
filling the page it left. Rules, in `layout/src/engine.rs` (`place_float`,
`start_page`):

* **Order.** A float never passes an earlier one: while one waits, every later
  float waits too.
* **Several deferred floats** stack at the top of the next page; together they
  may take 70 % of the body (`FLOAT_SHARE`); the rest wait for the page after.
  The first float of a page is always placed, however tall.
* **`hb`** reserves its height at the foot of the page (`Flow::bottom`); the text
  ends above it. The footnotes of that page stand at the foot of the page, and
  the bottom float stands **above** them (`notes_extent` in `engine.rs`: the
  float is moved up by the height of the notes area, which is known once the
  page's notes are laid out). Tested: `floats::hb_stands_above_the_footnotes_of_its_page`.
* A float waiting when the text ends gets a page of its own.
* The placement is **derived by the layout every time**; nothing about it is in
  the document but the rule (`skriv:float`) and the anchor character. Floats
  are for paragraphs of the body, not in table cells (a picture put in a cell
  stays in the line).
* Pictures that open from a file keep the placement the file gives (they have no
  `skriv:` attributes, and the layout reads their graphic style as before).
  Nothing converts them.

### The anchor is a character, and the chip

A float or wrapped picture is one `obj` character (U+FFFC) in its paragraph (as a
note reference is), with no width in the layout, so the arrow keys step over it
as one character, a selection can contain it, Backspace or Delete removes the
picture as one undo step, and cut and paste move it. (A date or page-number
field is also an `obj` character; the two are told apart by the `obj` mark's
frame, so a field is never taken for a picture on the clipboard or in a paste.)
Pictures that come from files and are anchored to a paragraph have no such
character in the layout, as before.

On screen the anchor is drawn as a small inline pill, "Figur N" (N in the order
of the text), in a layer over the pages (`.anchor-layer`, hidden from assistive
technology: the picture's alternative text is what is read). Clicking it selects
the picture; a selection that covers it selects the picture with the text.
**Vis ankre** (in the toolbar, on by default, `aria-pressed`) shows or hides
the layer. The chips are never in print or in the PDF: the print drawing is made
from the pages, not from the view.

## Placing a picture in the app

A selected picture has a bar over it (**Placering**) and a context menu (right
click, or Shift+F10 / the menu key); both offer the same eight choices, each one
undo step and synced as one edit:

* Flydende: her, ellers øverst (`[ht]`, the default for a new picture)
* Flydende: her, ellers nederst (`[hb]`)
* I tekst
* Firkant, Over og under, Bag tekst, Foran tekst (anchored to the character)
* Fast på siden (anchored to the page, at the picture's current place)

| Gesture | What it does |
|---|---|
| Drag a wrapped picture | moves it; the anchor moves to the paragraph under the pointer; one undo step |
| Arrow keys | nudge a wrapped picture by 1 pt (a float has no offset: they move the caret) |
| Shift+arrow | nudge by 10 pt |
| Delete / Backspace | remove the picture (and its chip) |

A picture behind the text is drawn under it and is not hit by a click (its chip
selects it); one in front is drawn over the text in its own layer (`.page-images.front`,
also in print). In a read-only editor none of this is offered: no bar, no menu,
no drag, no nudge, no delete. In the embed all ids are scoped, the menu and bar
live inside the mount root and every listener is removed on `destroy()`.

## Clipboard

* **Copy and cut** of a range that holds the chip put the picture on the
  clipboard: the internal flavour (`application/x-skriv`) carries the frame and
  the bytes (base64) and the placement rule; `text/html` has a real `<img>`
  (a `data:` URL); `text/plain` has the token `%fig{<caption or alt or file name>}`.
* **Paste** within a document, between two skriv editors or tabs, or from a
  copy made in the same session re-places the picture by its rule at the new
  anchor: cut then paste moves it (also two pages later; the float rule picks
  the page), copy then paste duplicates it (the copy gets a new id). Pasted
  bytes are stored again under their hash, so the receiving document is
  complete in itself. In a table cell or a list item the picture is put in the
  line (floats are for the body).
* **The token** pasted as plain text re-creates the picture only when the bytes
  are known: from the internal clipboard of the same copy, or a picture of the
  document with that label. Otherwise it stays literal text. Nothing is ever
  fetched.

## Co-editing: one picture, one anchor

Two people can move the same picture at once: each peer deletes the anchor
character and inserts a new one. Merged, the paragraph holds two anchors of one
picture. The rule, which every peer derives the same way: a picture is
identified by its key (`skriv:id`, minted when it is inserted; for files without
one, the file name and `draw:name`). **A key anchored more than once counts
once: the first anchor in document order wins; the others are hidden** (no size,
still a character, so offsets agree on every peer). The next local edit prunes
the hidden anchors inside the open undo step, and a save drops them (so a saved
file has one). `check_derived` (debug builds) compares the incremental and the
fresh derivation. Tested: `tests/floats.rs` (two peers move one picture; both
converge on one anchor, and the surviving one is the same on both).

## The saved form

ODF has no float. The save writes the **resolved** placement as standard ODF
and keeps the intent in a skriv attribute (`skriv:float`, `skriv:wrap`; the
namespace `urn:skriv:xmlns:odf:1.0` is declared on the root of `content.xml`
when it is used; ODF consumers ignore foreign attributes). Done by
`Editor::resolve_frames` on the exported model (one consistent mapping: a frame
that already says it is left byte for byte, so open and save again changes
nothing, tested):

| Resolved | `text:anchor-type` | automatic style (`style:graphic-properties`) |
|---|---|---|
| float, fits (`Here`) | `paragraph` | `skrFloatHere`: `wrap=none`, `vertical-pos=top`, `vertical-rel=paragraph`, `horizontal-pos=center`, `horizontal-rel=page-content` |
| float, deferred to a page top | `page`, `text:anchor-page-number` = the page | `skrFloatTop`: as above, `vertical-rel=page-content` |
| float, deferred to a foot | `page`, the page | `skrFloatBottom`: `vertical-pos=bottom`, `vertical-rel=page-content` |
| wrap modes | as chosen | `skrSquarePara`, `skrTopBottomPage`, `skrBehindChar`, `skrFrontPara` … (`style:wrap` `parallel`/`none`/`run-through`, `style:run-through` `background`/`foreground`, `from-left`/`from-top` against the paragraph or page) |

The frame stays at its anchor character in the paragraph's XML, so reopening
finds the anchor where it was; with a `skriv:` attribute the layout ignores the
stored anchor, style and offsets for a float and re-resolves it.

### What LibreOffice does (measured)

Files made by skriv, converted with `soffice --headless --convert-to pdf`;
positions of the pictures from `pdftocairo -svg` and of the text from
`pdftotext -bbox` (LibreOffice 24.2; points; the letter sample; a 225 by 390 pt
picture; skriv's layout from `dump_float_samples`, an ignored test):

| Case | skriv x, y | LibreOffice x, y |
|---|---|---|
| float that fits (`here`) | 185.14, 157.43 | 184.93, 157.65 |
| float deferred to the top, page 2 | 185.14, 70.84 | 184.93, 71.15 |
| float deferred to the foot, page 2 | 185.14, 381.06 (bottom 771.05) | 184.93, 380.99 |
| over og under | 185.16, 157.43 | 184.93, 157.65 |
| firkant (right, para) | 313.63, 157.43 | 313.28, 157.65 |
| bag tekst | 313.63, 157.43 | 313.28, 157.65 |

The differences are 0.2 to 0.3 pt (LibreOffice's twips). Text round the square
picture breaks into the same lines in both, and lines are 15.87 against
15.85 pt apart. From the hand-made experiments: a frame anchored to a page
with `vertical-rel="page-content"` and `vertical-pos="top"` pushes that page's
text down by its height, and one at `bottom` takes the foot, which is what the
deferred forms rely on; `vertical-pos=top` + `vertical-rel=paragraph` with
`wrap=none` starts the paragraph's text under the frame; a top margin on a
frame positioned from the top does **not** move the picture in LibreOffice, so
skriv's wrap frames have no top and bottom margin.

### DOCX

Through the in-memory ODT, as before: `wp:anchor` with `positionH`/`positionV`,
`wrapTopAndBottom`/`wrapSquare`/`wrapNone`, `behindDoc`. The intent is an
attribute of its own namespace on the `wp:anchor` (`skriv:float`, `skriv:wrap`,
`xmlns:skriv="urn:skriv:xmlns:docx:1.0"`), declared in `mc:Ignorable` on every
part's root, which is how Word is told to read past markup it does not know.
**Caveats (Word is not available here; this is checked against ECMA-376 and
the repo's element-order checker, not in Word):**

* Word drops attributes it doesn't know when it saves, so a file saved by Word
  keeps the placement but loses the rule. skriv then reads it as a plain
  anchored picture.
* A float deferred to another page's top or foot is a frame anchored to a page in
  ODF. Word has no page number for an anchor: it keeps the frame on the page of
  its anchor paragraph, so in Word a deferred float shows on the page of its
  paragraph (at that page's top or foot), not the next page.
* A frame with `skriv:wrap` and an anchor on a character or the page is read
  back from DOCX as anchored to the paragraph.

## Tests

* `crates/layout/tests/engine.rs` `floats::` (7): fits stays; does not fit goes
  to the next page's top while the paragraph's text stays; `hb` at the foot and the
  text above it; order and stacking; the 70 % share; a float at the end gets a page;
  incremental layout equals a fresh one.
* `crates/editor/src/tests/floats.rs` (7): the anchor character; the next page; the
  saved ODF forms, reopening, saving again changes nothing; `hb`; each wrap mode laid
  out, saved, read back, undone one step each; two peers changing one picture's
  placement converge.
* `crates/layout/tests/engine.rs` `floats::hb_stands_above_the_footnotes_of_its_page`.
* `crates/editor/src/tests/chip.rs` (6): the chip on the clipboard, cut and paste, copy
  and paste, the token, a field is not a picture, co-edited paste.
* `crates/editor/src/tests/captions.rs` (3): see Caption-ready.
* `packages/app/e2e/floats.spec.ts` (20): default float and chip; each of the eight
  choices with undo and redo; the context menu; nudge; drag; Vis ankre and print;
  delete; the token in text/plain; cut and paste two pages on; the token pasted back
  and an unknown token; a second tab; axe in light and dark with chip, bar and menu.
  `packages/embed/e2e/embed.spec.ts` `pictures` (3): copy between two editors, read-only,
  destroy leaves nothing.
* `crates/docx/tests/mapping.rs`: the float rule survives in the ignorable attribute.
* `fidelity`: `cargo run --release -p skriv-fidelity -- run fidelity/corpus/generated
  --canary --enforce`: 15 files (two with captions), untouched elements preserved
  100 %, LibreOffice loop 100 %, no visible loss.

## LibreOffice and Word: what to know

* **LibreOffice** reads the saved placement (anchor, wrap, offsets) and keeps
  `skriv:` attributes when it only reads; when it saves, it drops them, so the
  float rule is lost and the picture is then a plain anchored picture at the
  place the last save resolved. A float deferred to another page is a frame on
  that page.
* **Word** keeps the placement but drops the rule (attributes of its own
  namespace); a deferred float shows on the page of its paragraph (see DOCX).
  Not tested in Word.
* Neither shows the chip: it is skriv's.
* Pictures with a caption (below) open in all of them.

## Caption-ready

A float is placed by its frame, not by its image: the model has `draw:frame` with
`draw:text-box`, and nothing in the float rule assumes one frame is one image.
LibreOffice's "Insert Caption" makes an outer frame holding the inner picture
frame and a caption paragraph with `text:sequence`. Two files written by
LibreOffice 24.2 show it (`fidelity/corpus/generated/picture-with-caption.odt`,
outer frame anchored to the paragraph, and `picture-with-caption-in-line.odt`,
anchored as a character; made from a flat ODF with `soffice --headless
--convert-to odt`).

* **Shown:** the picture is drawn where the outer frame is placed (its anchor,
  wrap and offsets), at the inner picture's size (`caption_picture` in
  `layout/src/from_model.rs`). The caption's text is not drawn yet (counted as an
  omitted frame; phase 5, with text boxes).
* **Round trip:** the outer frame is saved as it was, byte for byte, also after an
  edit elsewhere in the paragraph or the document (`tests/captions.rs`, the fidelity
  harness).
* **Not editable as a picture:** its `ord` is past any real picture
  (`CAPTION_ORD`), so resize, move, delete and the placement menu name nothing
  (tested). Selecting and editing it comes with text boxes.
