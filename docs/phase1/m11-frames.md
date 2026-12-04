# Milestone 11: floating pictures, wrap, text boxes

**Status: phase 2 (floats and wrap in the layout and the saved files) built and
measured against LibreOffice (2026-12-04). The picture menu, moving, crop and
rotate, shapes and text boxes: see the status list at the end.**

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
  ends above it. *Not handled: footnotes on that page.* Notes are laid out at
  the foot as before, so a bottom float on a page with footnotes can overlap
  them.
* A float waiting when the text ends gets a page of its own.
* The placement is **derived by the layout every time**; nothing about it is in
  the document but the rule (`skriv:float`) and the anchor character. Floats
  are for paragraphs of the body, not in table cells (a picture put in a cell
  stays in the line).
* Pictures that open from a file keep the placement the file gives (they have no
  `skriv:` attributes, and the layout reads their graphic style as before).
  Nothing converts them.

### The anchor is a character

A float or wrapped picture is one `obj` character in its paragraph (as a note
reference is), with no width in the layout, so the arrow keys step over it,
a selection can contain it, Backspace removes it and cut and paste move it. In
the view it is drawn as a quiet chip (see below). Pictures that come from files
and are anchored to a paragraph have no such character in the layout, as before.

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
* `crates/docx/tests/mapping.rs`: the float rule survives in the ignorable attribute.
* `fidelity`: `cargo run --release -p skriv-fidelity -- run fidelity/corpus/generated
  --canary --enforce`: 13 files, untouched elements preserved 100 %, LibreOffice loop
  100 %, no visible loss.

## Caption-ready

A float is placed by its frame, not by its image: the model has `draw:frame` with
`draw:text-box` (LibreOffice's "Insert Caption" makes an outer frame holding the
inner picture frame and a caption paragraph with `text:sequence`), and nothing in
the float rule assumes one frame is one image. Such files are not drawn yet (phase 5),
and are preserved byte for byte.
