# Milestone 11: floating pictures, wrap, text boxes

**Status: floats and wrap in the layout and the saved files (measured against
LibreOffice), the placement menu, moving and nudging, the anchor chip, the
clipboard (the picture travels, plain text has a token) and the co-editing rule
are built (2026-12-04). Crop and rotate pictures are built (2026-12-04, see
"Crop and rotate"). Text boxes and simple shapes in existing files are shown
(2026-12-04, see "Text boxes and shapes in files"). Inserting and editing text boxes
are built (2026-12-04, see "Text boxes you put in yourself"), and plain shapes are written to
DOCX (see "Text boxes in DOCX").**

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

## Crop and rotate

Both are options of a selected picture: the **Beskær** button on its bar and the
entries **Beskær**, **Nulstil beskæring**, **Rotér 90° til venstre**, **Rotér 90°
til højre** and **Rotation…** (a dialog with a free angle) in the Placering menu.
Each is one undo step, synced, and absent in a read-only editor.

**Crop mode.** The whole picture is shown dimmed with a window on the part that stays
(`crop.ts`). A handle on each edge: drag it, or Tab to it and use the arrow keys (the
arrow that points into the picture trims that edge, the other gives it back; 1 % of the
picture, Shift 10 %). Enter or a click outside applies, Escape cancels. The picture keeps
its scale: the frame shrinks by what is cut, and its untrimmed part stays where it was
(a frame with an offset from its anchor moves with the left and top edge). "Beskær" waits
while the picture is turned (the crop would be in the turned picture's own edges; set the
rotation to 0° first). The handles are `role="slider"` with `aria-valuenow` in percent.

**Stored.** Crop is `skriv:crop="top right bottom left"` on the frame (fractions of the
picture) and rotation `skriv:rotate="deg"` (degrees clockwise): the layout reads these
before anything else. A file's own forms are read too, and written when skriv saves:

| | ODF (as LibreOffice writes it) | DOCX |
|---|---|---|
| crop | `fo:clip="rect(top, right, bottom, left)"` on the frame's graphic style: lengths on the picture at its natural size (its pixels at the resolution it states, else 96 dpi, which is what LibreOffice takes it for). Saving writes one automatic style per distinct crop (`<base>Clip<hash>`, a copy of the frame's own style plus `fo:clip`) | `a:srcRect l t r b` in thousandths of a percent, between `a:blip` and `a:stretch` (CT_BlipFillProperties) |
| rotation | `draw:transform="translate (-cx -cy) rotate (a) translate (cx cy)"`, `a` in radians counter-clockwise from 0 to 2 pi (so 30° clockwise is 5.7596), `(cx, cy)` the frame's centre in the coordinates of `svg:x`/`svg:y` (0 when the frame has no offset) | `a:xfrm rot` in 60000ths of a degree clockwise; `wp:extent` and `a:ext` are the unturned size, `wp:effectExtent` the room the turn takes on each side |

`svg:width` and `svg:height` are the cropped, unturned frame in both. A file saved
untouched is byte for byte as it was (`fo:clip` and `draw:transform` are read, not
rewritten), and one that skriv edits keeps the file's own crop unless it is changed.

**Layout.** A turned picture is laid out as the bounding box of the turned frame
(`Look::bounds`): that is the box the text goes round and the float rules measure, and the
box the selection frame and the bar stand at; the picture is drawn inside it at its own size,
turned about the box's centre (`PlacedImage::look`, `imageStyle` in `picbox.ts`, shared by the
view and the print drawing). The centre of the box is where the unturned frame stood.
A cropped picture is drawn whole, scaled up so the part that stays fills the frame, and
clipped to the frame (`clip-path`), so the view, the print and the PDF are one drawing.
A turned float is saved with its frame `(h' - h) / 2` lower (`vertical-pos=from-top`) so that
LibreOffice, which turns the frame where the style puts it, shows the box where skriv does
(not done for a float at the foot of a page).

### What LibreOffice does (measured)

Files made by skriv (`dump_crop_samples`, an ignored test), converted with
`soffice --headless --convert-to pdf` (LibreOffice 24.2); the bounding box of the picture's
coloured pixels (the picture is a 200 by 100 pixel PNG with a 4 pixel black frame, 150 by 75 pt,
drawn 150 by 75 pt) from `pdftoppm -r 144`, against skriv's box less that frame (points):

| Case | skriv box (centre) | LibreOffice box (centre) |
|---|---|---|
| crop top 10 %, right 0, bottom 20 %, left 25 % | x 426.1 to 538.6, y 164.9 to 217.4 | x 426.0 to 536.0 (the black frame stays at the right), y 164.5 to 217.5 |
| turned 30° | centre 463.6, 194.9; box 167.4 x 140.0 | centre 463.8, 195.0; coloured 159.5 x 132.0 (skriv's 167.4 x 140.0 less the frame: 159.5 x 132.1) |
| turned 90° | centre 463.6, 194.9; box 75.0 x 150.0 | centre 463.8, 194.8; coloured 69.5 x 144.5 |
| turned 30°, float | centre 297.7, 227.4 | centre 297.8, 227.5 |
| crop left and right 20 %, turned 330° | centre 463.6, 194.9; box 115.4 x 110.0 | centre 463.8, 195.0; coloured 112.5 x 105.0 (skriv: 112.5 x 105.0 less the frame) |

Everything within 0.5 pt. The text goes round the same box: lines beside the turned
picture end at the box's left edge less 0.3 cm in both (371.4 in skriv; LibreOffice's longest
line ends at 371.14). Lines
that differ are a few tenths of a point of font width (a word that just fits in one and not in
the other), as before. Measured from LibreOffice's own files: the angle in `draw:transform` is
counter-clockwise (the top right corner of a picture written as `rotate (0.5236)` is the
highest), the rotation centre is the unturned frame's, an unturned frame's position comes from
`svg:x`/`svg:y` or its style whether or not it is turned, and a frame with `style:wrap=none`
at the top of its paragraph has the paragraph's text start below the **turned** box (measured on a
hand-made file: 36.8 pt lower for a 150 by 75 pt picture turned 30°, which is (h' - h) / 2, so the
box's bottom is centre + h' / 2). For a turned float skriv's text below it was not measured against
LibreOffice (only the picture's place, above).

### DOCX caveats

Checked against ECMA-376 and the repo's element-order checker, not in Word:
`wp:extent` is written as the unturned size and `wp:effectExtent` as the room the turn takes,
which is how the standard describes them (assumed, not seen in a Word file); the
crop is read from `a:srcRect` only when its values are in 0 to 95 %; negative values (a
picture padded out, as Word allows) are ignored. A file saved from ODF to DOCX with a crop
that only has `fo:clip` (no `skriv:crop`) loses the crop in the DOCX: the writer has no picture
sizes. (A file edited in skriv always has `skriv:crop` beside it.)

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
* `crates/editor/src/tests/crop.rs` (8): crop keeps the scale; one undo step each; the box
  of a turned picture and the text round it; the saved `fo:clip` and `draw:transform`, reopening
  and saving again changes nothing; a LibreOffice-form file (hand-made and the corpus file
  `picture-cropped-rotated.odt`) is read and kept; two peers converge.
* `crates/editor/src/tests/boxes.rs` (4): the text box's text is laid out inside its width;
  the shapes' kind, fill and outline; showing them changes nothing in the saved file; the
  caption of a caption frame with its number.
* `crates/docx/tests/mapping.rs` `a_text_box_and_shapes_are_read`.
* `packages/app/e2e/boxes.spec.ts` (7): box text drawn inside, shapes drawn, Find counts and
  marks box text, the accessibility tree, the caption, print, axe in light and dark.
* `crates/docx/tests/mapping.rs` `a_crop_and_a_rotation_are_read_and_written`.
* `packages/app/e2e/crop.spec.ts` (10): drag, arrow keys, Enter, Escape, a click outside, reset,
  quarter turns and the angle dialog (each one undo step), crop waits while turned, view and print
  draw the same, axe in light and dark.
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

## Text boxes and shapes in files

What the layout draws now, from `draw:frame` with `draw:text-box`, `draw:rect`,
`draw:ellipse`, `draw:line` and `draw:custom-shape` (rectangle, round rectangle,
ellipse), and from DOCX `wps:wsp` (a text box with `wps:txbx`, `prstGeom` rect,
roundRect, ellipse, line, `solidFill`, `ln`). Corpus file
`fidelity/corpus/generated/text-box-and-shapes.odt` (LibreOffice-made).

* **One box, like a picture.** The frame is an `input::Img` with no `href`; its look
  (`Look.boxed`: kind, fill, outline colour and width, padding, the box's paragraphs) rides
  on the picture's `look`. It is placed like any frame (anchor, wrap, offsets, `reserve`), so
  the text goes round it. Its `ord` is past any real picture (`CAPTION_ORD`): no picture
  action reaches it, and `picturesOf` / `pictureAt` skip it.
* **The text is laid out by the engine** when the page is built (`fill_box`): lines from
  the box's top left corner, in the width inside the padding and the outline. Text past the
  box's height is drawn (LibreOffice does the same with auto-grow off); nothing is clipped.
* **Drawing.** `boxEl` (`picbox.ts`, shared by the view and print): one `span.shape-box` with
  an SVG (fill, outline; a dashed light box for what is not drawn) and `span.br` runs. In the
  view it sits in its paragraph's element, after the pictures, so a screen reader reads it
  at its anchor as a group "Tekstboks"; a shape without text is `role="img"` "Tegning". A
  box fixed to the page is in the paper layer (not read).
* **Find.** The text of boxes is searched with the headers and footers: counted ("1 i
  tekstbokse") and marked on the page, but Next and Previous do not step to it (it cannot
  be edited yet).
* **Placeholder.** A frame we cannot draw (an object, a plug-in) and a custom shape of
  another geometry get a light dashed box at their position and size ("Indhold, der ikke
  kan vises"); counted as omitted. The model is untouched: the file is saved as it was
  (the fidelity harness stays at 100 % byte-preserved).
* **Captions.** The caption paragraph of a LibreOffice caption frame ("Figur 1: ...", the
  number is the field's text) is drawn in an unframed box under the picture. Not for the
  as-char file (`picture-with-caption-in-line.odt`): the picture is in the line and the
  caption has no room of its own yet.
* **DOCX.** `wps:wsp` becomes a text box frame or a shape element in the ODT the document
  goes through; the `mc:AlternateContent` choice is taken when it holds `wps:wsp`. DOCX
  files are written from that ODT; text boxes and plain shapes are written back (see "Text boxes in DOCX").
* **Not done:** shapes' own text, gradients, shadows, rotated or grouped shapes, text box
  columns, linked boxes.

## Text boxes you put in yourself

*Built 2026-12-04.*

* **Insert.** Indsæt › Tekstboks, `%tekstboks` in the palette, or the exported
  `insertTextBox(ed, at, opts)` (`packages/app/src/editing.ts`; the registry entry is
  `insert-textbox` in `command-set.ts`). The box is a floating [ht] frame (placement as for
  pictures, size 6 by 3 cm unless `opts` say otherwise) at the caret's paragraph, with an
  anchor chip "Tekstboks N", a 0.5 pt black outline, 0.2 cm padding and no fill. The caret
  ends inside it.
* **Where the text lives.** A plain text box (paragraphs only, no picture, no frame in it) holds its
  paragraphs in the CRDT as a note-kind container keyed by the box's `skriv:id`, so two
  people typing in the box merge like any text (SEED_FORMAT 2, see collab.md). The frame's own
  JSON stays in the body with an empty text. Caption frames, shapes and boxes with other
  content stay as JSON, are drawn as before and are locked (`Frame::live_box`).
* **Editing.** Click in the box, or Enter with the box selected, puts the caret in it (at the start);
  Escape leaves and selects the box. Typing, formatting, Find (Next and Previous step into boxes)
  and undo work there. Move, resize and Placering are the picture's. Crop, rotate and the
  picture's alternative text do not apply to a box.
* **Clipboard.** The chip is cut and pasted like a picture's; in plain text it is
  `%tekstboks{first line}` (same rules as `%fig`). A cut and paste keeps the box (same id); a copy within the document
  makes a new one with the formatting; a paste in another document brings the text.
* **Screen readers.** The box is a group named "Tekstboks N", with its text inside it in reading order.
* **Read-only** refuses all of it.
* **Not done:** lists, tables and pictures inside a box (such a box stays a locked, drawn frame);
  formatting of a box pasted into another document (the text comes, not the look); a box
  inside a box; text flowing between boxes.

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
  `layout/src/from_model.rs`), and the caption's text under it (see "Text boxes and
  shapes in files").
* **Round trip:** the outer frame is saved as it was, byte for byte, also after an
  edit elsewhere in the paragraph or the document (`tests/captions.rs`, the fidelity
  harness).
* **Not editable as a picture:** its `ord` is past any real picture
  (`CAPTION_ORD`), so resize, move, delete and the placement menu name nothing
  (tested). Selecting and editing it comes with text boxes.

## Text boxes in DOCX

A frame with a text box is written as Word writes one: `mc:AlternateContent` with a
`mc:Choice Requires="wps"` holding `w:drawing` > `wp:anchor` (or `wp:inline`) > `wps:wsp`
(`cNvSpPr txBox="1"`, `spPr` with `a:xfrm`, `prstGeom rect`, fill, `a:ln`, then `wps:txbx` with
`w:txbxContent`, then `wps:bodyPr` with the padding as `lIns`...), and a `mc:Fallback` with
`w:pict` > `v:rect` > `v:textbox` holding a second copy of the text. Placement and wrap are those
of pictures. The order is that of ECMA-376 (CT_WordprocessingShape, CT_ShapeProperties), tested in
`crates/docx/tests/mapping.rs` (`a_text_box_and_shapes_are_read`) and checked for every corpus file by
`tests/order.rs`. LibreOffice opens the written file and shows the box and its text (measured by
converting the DOCX of `text-box-and-shapes.odt` to PDF).

Plain shapes (`draw:rect`, a rounded rectangle, `draw:ellipse`, `draw:line`, and custom shapes of the
rectangle, round-rectangle and ellipse types) are written the same way (`shape` in
`crates/docx/src/write/body.rs`): `mc:AlternateContent`, `mc:Choice Requires="wps"` with the `w:drawing`
placement of pictures and `wps:wsp` (`cNvSpPr`, or `cNvCnPr` for a line; `spPr` with `a:xfrm` (`flipV` for a
line that runs up), `prstGeom` `rect`, `roundRect` (adj 16667), `ellipse` or `line`, `solidFill` or `noFill`, `a:ln`;
`bodyPr`), and a `mc:Fallback` with VML: `v:rect`, `v:roundrect` (`arcsize`), `v:oval`, `v:line`
(`from`, `to`), with `fillcolor` and `strokecolor`. The order is checked by `check_order` (`wps:wsp`,
`wps:spPr`, `a:ln`, `a:xfrm`). `tests/mapping.rs` (`plain_shapes_survive_docx_to_skriv_to_docx`) takes five
shapes through DOCX, ODT, the ODT writer and DOCX again, twice, and finds each of them. Measured with LibreOffice
24.2: converting the written file to ODT gives three custom shapes (`ooxml-rect`, `ooxml-roundRect`,
`ooxml-ellipse`) and two lines, and a copy with the `wps` choice made unknown (so only the VML is read) gives two
`draw:rect`, an ellipse and two lines. A PDF of it shows every shape. Caveats: a shape's own text is not written
(shapes have none in the model); other geometries (diamond, arrows, paths, groups) are dropped, with a note in the
save report; a shape the file gave a style name only keeps the fill and outline the style resolves to.
