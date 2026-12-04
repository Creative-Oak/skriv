# Milestone 3: formatting, styles and lists

**Status: done (2026-12-04).** Bold, italic, underline, strikethrough, font,
font size, text colour, background (highlight) colour, paragraph alignment,
paragraph styles and lists (making, removing, levels, Enter and Backspace in
them) work, in the core and in the app, through the typography pill and a
Formatér menu from the UI design; Enter and Backspace are fast on long
documents. Tables are drawn (borders, shading, padding) and their structure
can be edited. Pictures are drawn, and can be inserted and edited
([m10-pictures.md](m10-pictures.md)).

## What works

| | How |
|---|---|
| **Bold and italic** | Ctrl+B / Ctrl+I, or the pill's buttons. Over a selection: on unless all of it has it already. At a caret inside a word: the word. Elsewhere: what you type next. Switching off removes the direct formatting; where the style itself is bold (a heading), it is overridden. |
| **Underline** | Ctrl+U, or the pill's Understreget button; the same rules as bold (selection, the word at a caret, or what you type next). ODF `style:text-underline-style="solid"` with width `auto` and colour `font-color`. Off removes the marks; where a style underlines, it writes `none`. |
| **Strikethrough** | The pill's Gennemstreget button; the same rules as bold. ODF `style:text-line-through-style="solid"` with `style:text-line-through-type="single"`, as LibreOffice writes it; off writes `none` where a style strikes through. Drawn as `line-through` (with underline, both lines). |
| **Font** | The Formatér menu's Skrifttype: Liberation Serif, Liberation Sans (each shown in its own face), or "Som typografien" (removes the direct font). Only these two are offered because they are the families skriv can draw; a file's other fonts are drawn as the nearer of them, and the pill and menu show the family drawn. `style:font-name` with the Asian and complex variants. ODF wants a `style:font-face` for every name a style uses, and LibreOffice ignores a font without one, so when `content.xml` is written anew the writer adds a declaration for each name that lacks one (inside `office:font-face-decls`, made if missing; generic family guessed from the name). Pasting from another skriv document carries any font name; HTML from elsewhere doesn't bring fonts. Changing the font waits for its faces, as bold does. |
| **Font size** | The Formatér menu: 9 to 36 pt, or "Som typografien" (removes the direct size). `fo:font-size` with the Asian and complex variants, as LibreOffice writes it. Same ranges as bold. |
| **Text colour** | The Formatér menu: eight colours (all 4.5:1 or better on white, shown as swatch and name) or "Automatisk" (removes the direct colour). `fo:color` as `#rrggbb`. Layout reads colour and underline through the style chain, so styles that set them show too; "transparent" counts as automatic. |
| **Background colour** | The Formatér menu's Baggrund: five light highlights (yellow, green, blue, pink, grey; black text on each is 4.5:1 or better) shown as swatches with names for screen readers, or "Ingen" (removes it). `fo:background-color` on the text, as LibreOffice's character highlighting writes it; "transparent" counts as none. Drawn as the run's background. |
| **Alignment** | Venstre, Centreret, Højre and Lige margener in the Formatér menu, or Ctrl+L, Ctrl+E, Ctrl+R, Ctrl+J (Cmd on a Mac). A paragraph property (`fo:text-align`: `start`, `center`, `end`, `justify`) over all selected paragraphs, one undo step. |
| **Formatér menu** | A popover in the tray (arrow keys, Home and End, Escape closes and returns to the document); the current values are `aria-checked`. Applying keeps the selection and the document's focus. The pill's "+N" counts the new direct properties (underline, its width and colour count once). |
| **Paragraph styles** | The pill shows the paragraph's style and how much direct formatting it carries ("Brødtekst +1"); its menu lists the document's paragraph styles (headings first, Danish names for LibreOffice's built-in ones) and explains the direct formatting ("Brødtekst med direkte formatering: fed."). Applying a style keeps direct formatting, as LibreOffice does; heading styles make the paragraph a heading at their outline level. |
| **Enter after a heading** | The new paragraph takes the style's next style (body text), without the heading's direct formatting. Splitting a heading in the middle gives two headings. |
| **Lists** | Enter in an item makes a new item (numbering follows); what the item held after the paragraph (a nested list) moves to the new item. Enter in an empty item leaves the list. Backspace at an item's start joins it to the item before, keeping a nested list. |
| **Making and removing lists** | The pill's Punktliste and Nummereret liste buttons (pressed when the caret is in that kind of list): on paragraphs, a new list with a list style of that kind from the document, or a new automatic one (LibreOffice's defaults); on a list of the other kind, the kind switches; on a list of that kind, the items leave it: from the start or the end of the list they move out, from the middle they become list headers (unnumbered, the rest count on), as in LibreOffice. |
| **List levels** | Tab moves an item into a list nested in the item before; Shift+Tab moves it out after that item, and the items after it become its own nested list (as in LibreOffice). A nested list without a style of its own uses the enclosing list's, as ODF says (layout used to number such lists). |
| **Fast Enter and Backspace** | Splitting a paragraph, or joining two neighbours, re-derives just those paragraphs and splices them into the layout input; the paginator takes a `Splice` hint (renumbering what follows, paginating until blocks land where they were). On the 100-page letter: Enter 3.5 ms in the core (was 56–84), a join 3 ms (was 39–46); a key press to the next paint 32–64 ms (was 120–230). The outline and editability checks became linear. |

The clipboard carries strikethrough, background and font between skriv
documents. HTML from elsewhere brings strikethrough (`<s>`, `<strike>`,
`<del>`, `text-decoration: line-through`) and highlights (`<mark>`, an inline
`background-color`), but not a white, black or mostly transparent background,
which belongs to the page or a code block rather than to the text; HTML
going out has `<s>` and `background-color` and `font-family`.

All of it goes through the CRDT as marks and paragraph properties, one undo
step per change. Every direct property is a `Δ` mark (Western, Asian and
complex-script variants set together, as LibreOffice does); `officeooo:rsid`
bookkeeping doesn't count as formatting.

## Verification

`cargo test -p skriv-editor`: 27 tests, among them bold and italic through
save and reopen; underline, size, colour (set, removed, undone, chosen at the
caret, refused when nonsense) and alignment (all four, over two paragraphs,
undone) each through save and reopen; `skriv-wasm` checks that the runs the
view draws carry underline and colour, unbolding a bold heading, formatting chosen at the caret,
styles and headings through save and reopen, Enter after a heading, list
Enter and Backspace through save and reopen. Strikethrough, background colour and
the font (set, removed, chosen at the caret, refused when nonsense, the font
face declared once) each through save and reopen, and copied and pasted;
`skriv-wasm` checks that the runs carry them (`[11]` strikethrough, `[12]`
background). `e2e/formatting.spec.ts` drives them through the pill and the
Formatér menu in all three browsers (what is drawn, what is typed next,
HTML in and out). LibreOffice 26.8 re-saving an edited letter keeps the
struck text, the `#fff176` highlight and a font only skriv's declaration
named (DejaVu Sans Mono).

The LibreOffice corpus round trip (`fidelity/scripts/edit_roundtrip.py`,
LibreOffice 26.8.3.1), now also making every insertion bold, underlined and red, centring its
paragraph, and pressing Enter in a list item where the file has one:

| Result | |
|---|---|
| Files edited and saved | 476 of 480 (4 can't be opened: 3 encrypted, 1 not a text document) |
| Edits | 3,113 insertions, all made bold, underlined, red and centred; 471 Enters and joins; 32 new list items |
| **Untouched elements preserved byte for byte** | **144,188 of 144,188** (the total is smaller than before, 146,008: centring a paragraph changes more of the file than typing in it did, so fewer elements are left untouched; all of those still match) |
| Insertions found on reopening, and bold | **3,113 of 3,113, all bold**; **3,113 of 3,113 underlined, red and centred** |
| **LibreOffice opens the saved file and finds every edit** | **475 of 476** (the one it can't open, it can't open unedited either) |
| **Bulleted lists made by skriv, shown with bullets by LibreOffice** | **26 of 28**; in the other two LibreOffice shows the bullets too, but its text export spells the paragraphs differently (superscript ordinals; tracked changes), so the check can't find them |

Page counts against LibreOffice are unchanged (415 of 475 the same; 117 of 121 for the files laid out completely).

In the browser: a word made bold with Cmd+B (the line re-wraps; the pill
shows "Brødtekst +1"), the paragraph made "Overskrift 2" from the menu (it
becomes an `<h2>` and joins the outline), and both undone.

## Images

(Inserting, selecting, resizing and describing pictures: [m10-pictures.md](m10-pictures.md).)

Pictures are drawn, placed the way LibreOffice anchors them. The layout core
reads each `draw:frame` that holds a `draw:image` (`from_model::Builder::image`),
the engine places it, and the page carries a list of placed pictures
(`skriv_layout::Page::images`: paragraph, anchor, x, y, w, h, href, alt text).
The bytes come out of the package (`Editor::image`, `Session::image` and
`image_type`: PNG, JPEG, GIF, WebP, SVG and BMP are drawn); the browser makes
one object URL per picture and per document and revokes them when the
document is closed. Each picture is an `<img>` with the frame's title or
description as `alt` (`alt=""` if there is none), inside its paragraph's
element, so it is in reading order. Every frame is still one inline object in
the CRDT, so editing around pictures, saving and undo are unchanged.

| Anchor | What skriv does |
|---|---|
| `as-char` (the picture is a character) | One layout character (U+FFFC) as wide as the picture, unbreakable, standing on the baseline; the line is as tall as the picture needs (proportional line spacing above 100 % scales the text, not the picture, as LibreOffice does). No run draws the character, so the DOM has no tofu glyph. Typing before it moves it. |
| `paragraph` and `char` | "No wrap" approximation: the picture sits at the top of its paragraph, `svg:x` from the body's left (or centred, or at the right, as `style:horizontal-pos` says), and the paragraph's text starts below it (`svg:y` plus the height is reserved before the first line; several pictures stack). `style:wrap="run-through"` reserves nothing. Enter above it moves it down with its paragraph; if the paragraph's first line moves to the next page, the picture goes with it. |
| `page` | Placed from the page's top-left (or the body's, as `style:horizontal-rel` and `vertical-rel` say) on the page where its paragraph lands, or on the page `text:anchor-page-number` names; no space reserved. Drawn above the paper and under the text, so text runs over it. |

Also: a picture anchored to a paragraph but set against the page
(`style:vertical-rel="page"`) is treated as page-anchored. Pictures in table
cells are placed too (the cell is the container).

What stays an omission ("Ikke vist"): linked pictures, frames with no size,
frames anchored to another frame, frames inside text boxes, and pictures the
package lacks or the browser can't draw (WMF, EMF, EPS, PDF: the space is
kept, the picture isn't drawn).

How it is verified:

- Unit tests in `crates/layout/tests/engine.rs` (`images`): every anchor is
  placed where documented, and incremental layout (typing before an `as-char`
  picture, above others, pushing everything down) and spliced layout (Enter,
  join) give the same pages, pictures included, as a fresh layout
  (`layout_hash` covers pictures). In `crates/editor`, a figure from the
  generated corpus and an `as-char` one from LibreOffice's corpus keep their
  maps consistent while text is typed and Enter pressed above them.
- Browser: a Playwright test opens the figures sample, checks the `<img>`
  (alt text "Kort over matriklen", loaded) and that Enter above it moves it
  down. The suite is 96 tests (93 plus this one in three projects).
- Page counts against LibreOffice over its 480-file corpus: **416 of 475 the
  same (was 415)**; for the files laid out completely, **158 of 162 (was 117
  of 121)**: 41 more files count as complete now that images are drawn (the
  "images" row of known gaps, 67 files, is gone), and they agree as well as the
  rest. The generated corpus is still 9 of 9. Seven files changed count: 3 now
  agree (`tdf169882`, `tdf132911`, `tdf135061`), 2 are closer, 2 moved away
  (`tdf152710`: text that LibreOffice wraps around a picture is pushed below it
  in ours; `tdf156905`: `as-char` pictures in a file that also has table
  borders). `tdf69647_images` was a third until proportional spacing was made
  to leave the picture alone.
- Edit round trip (`edit_roundtrip.py`, LibreOffice 26.8.3.1): untouched
  elements preserved **144,169 of 144,169** (the total is smaller than before,
  144,188: with U+FFFC in the text the edits land in a few other places; all
  untouched elements still match), 0 offset maps disagreeing with the CRDT,
  3,113 of 3,113 insertions found, LibreOffice opens 475 of 476 files. "Lists
  LibreOffice shows with bullets" reads 25 of 28 here; the file that differs
  from the earlier 26 is saved byte for byte as it was before this work (the
  list is in a file with tracked changes), so it isn't about pictures.

Text wrapping beside pictures (`parallel`, `dynamic`, `left`, `right`,
`biggest`) has since been done; see [m3-pages.md](m3-pages.md).

Not done: vertical alignment other than "on the baseline" for `as-char`; horizontal
placement relative to the paragraph's indent; pictures in headers and footers
(not drawn at all yet); text frames; cropping, rotation, mirroring and
transparency; shrinking a picture wider than the line. (Clicking a picture
now selects it; see [m10-pictures.md](m10-pictures.md).)

## Found and fixed

- **Files without automatic styles couldn't take formatting.** 18 files
  have no `office:automatic-styles` element (or an empty one); bold needs a
  new automatic style, and the writer refused. It now adds the element where
  ODF puts it.
- **Text typed next to pretty-printed indentation was frozen into an
  object.** The CRDT keeps text holding a line break as an inline object
  (its line breaks mark paragraphs). The codec made the whole text node one
  object, so text typed beside it merged into the object on export: on
  reopening it could no longer be edited, and formatting landed in the wrong
  place. Now only the white space around a line break is an object
  (`skriv_model::text_pieces`, used by the codec and by layout alike), and
  layout shows it as ODF does (collapsed to one space, none at a paragraph's
  start).

## Tables

**Drawn.** Cell borders, shading and padding are read from the cell styles
(`fo:border` and the four `fo:border-*`, "0.5pt solid #000000": width, line
style and colour, "none" is no border; `fo:background-color`; `fo:padding`
and the four `fo:padding-*`) and carried on `input::Cell`. The paginator
insets each cell's text by its padding, counts the padding in the row's
height, and emits per page the boxes of the cells on it (`Page::cells`, a
`CellBox` with its position, four optional borders and a background). They
follow the same incremental paths as lines: a typed character, a splice and
a fresh layout give the same boxes (`layout_hash` covers them; the engine
tests run bordered, padded and shaded tables, one with a row span). The core
hands them to the view as `Session::page_cells(index)` (JSON; `page()` is
unchanged); the app draws one SVG per page in the paper layer behind the
text: shading first, then every border as a line centred on the cell's edge,
so neighbouring cells share one line (solid, dotted and dashed are drawn;
double, groove and the rest draw as solid). A page is redrawn only when its
cells changed. "Kanter og skygger" is no longer listed under "Ikke vist".
Row spans (`table:number-rows-spanned`) are laid out: a spanning cell grows
the last row it spans if its text needs more, and rows joined by a span stay
together on a page. Columns are placed by their grid position now, so cells
after a row-spanned one no longer slide left.

**Editable.** The Tabel menu in the tray (arrow keys, Escape, row and column
items off outside a table): Indsæt tabel (3×3, after the block holding the
caret, in LibreOffice's default look: a 0.5 pt black border on every side and
0.097 cm padding, as new automatic table and cell styles; a table that ends
the document gets an empty paragraph after it), Indsæt række over / under,
Slet række, Indsæt kolonne til venstre / højre, Slet kolonne. They work on the
CRDT's table grid (stable row and column IDs), are one undo step each, and
the new cells copy their neighbours' cell style and paragraph style. A new
column is as wide as the table's average column. Tab moves to the next cell,
Shift+Tab to the previous; Tab in the last cell adds a row, as LibreOffice
does (Tab in a list item still changes its level). Refused, with a message
and before anything changes: an edit that would cut across merged cells, the
last row or column, a table the store holds as an opaque block.

**Verification.** `cargo test --workspace` 119 tests pass, among them (editor)
rows and columns inserted and deleted through save and reopen and undo,
refusals across merged cells, Tab, a new table through save, reopen and undo;
(layout) cell boxes, incremental equals fresh; (wasm) `page_cells` and the
session's table edits. The browser suite has 108 tests (15 new in the three
browsers: borders drawn, the menu inserts a row and undo takes it away, the
menu's states and keys, Tab across cells and adding a row, Indsæt tabel and
typing in it).

| Corpus check | Result |
|---|---|
| Page counts against LibreOffice (475 files) | 415 the same, as before; files laid out with no known gap went from 121 to 177 (164 the same) now that borders are not a gap |
| Round trip: a row (with a marker) inserted into the first plain table of each file | 85 of 85 made, 85 of 85 found by skriv on reopening, **85 of 85 found by LibreOffice** |
| Untouched elements preserved byte for byte | **141,233 of 141,233** (fewer elements are untouched than before, 144,188: a table that took a row is regenerated) |
| LibreOffice opens the saved files and finds every edit | **475 of 476** (the one it cannot open, it cannot open unedited either) |

**Not done in tables.** Border styles beyond solid, dotted and dashed
(double, groove, ridge, inset, outset draw as solid); the table's own
background and borders (`style:table-properties`), per-row backgrounds and
the vertical alignment of cells; merged cells can't be
inserted around, split or made; no delete-table; a new column takes the
average width rather than splitting its neighbour's (the core has no way to
change a column's width yet); tables inside tables and in sections stay
opaque.

## Not done

- Font family, background colour, strikethrough, super- and subscript; a
  colour picker beyond the eight (any `#rrggbb` already works in the core),
  free-form sizes (any 1 to 400 pt works in the core), "bigger" and
  "smaller" shortcuts.
- The Formatér menu marks "Som typografien" and "Automatisk" when nothing is
  set directly, even if the style itself gives a size or colour.
- The style menu shows every paragraph style in the document; LibreOffice's
  long tail of rarely used styles needs a "more" section.
- Lists inside table cells can't be made yet.

## Clipboard

Copy, cut and paste carry structure and formatting, between skriv documents
and to and from other applications. Code: `crates/editor/src/paste.rs`
(`copy_blocks`, `paste_blocks`), `packages/app/src/clipboard.ts` (HTML in and
out), `editing.ts` (the events).

**Flavours out (copy and cut).**

| Flavour | Content |
|---|---|
| `text/plain` | The selected text, paragraphs apart by line breaks (as before). |
| `text/html` | `p`, `h1` to `h6` (by outline level), nested `ul`/`ol`/`li`, `table` (whole cells), `b`, `i`, `u`, and an inline `style` (`color`, `font-size`, `font-family`) only where the text has them directly. One plain paragraph is bare inline HTML in a `span`. |
| skriv's blocks | JSON: per paragraph its runs (text, bold, italic, underline, size, colour, other direct character properties), named style, heading level, list kind and level; a table (the rectangle of cells, whole cells) if the selection spans two or more cells of one table. Only a paragraph taken whole brings its style, heading and list; a partial first or last paragraph is just text. |

**The private flavour.** It travels as JSON in a `data-skriv` attribute on
the HTML's outermost element, and is also set as `application/x-skriv` where
the browser accepts it. Only standard types are certain to cross the
clipboard: Safari and Firefox drop or rewrite custom types set from a copy
event, and Chromium keeps custom types only for `web `-prefixed ones written
through the asynchronous Clipboard API, which needs a user gesture and
permission. The HTML attribute works everywhere and cannot go stale (a copy
from another application replaces the HTML, and the attribute with it).
Not tested against the real system clipboard in Firefox or Safari: tests use
synthetic `ClipboardEvent`s with a `DataTransfer`.

**Paste** prefers `application/x-skriv`, then `data-skriv` in the HTML, then
the HTML, then plain text. Shift+Ctrl/Cmd+V (a keydown flag for the paste
event that follows) pastes plain text. HTML is parsed with `DOMParser` into
an inert document; nothing is inserted into the page. The blocks go to the
core in one call, which replaces the selection and inserts them as one undo
step through `Editor::sync` (incremental).

| In the HTML | Becomes |
|---|---|
| `p`, `div`, `li`, `br`, `pre` lines | paragraphs (`br` ends a paragraph: the clipboard has no soft line break) |
| `h1` to `h6` | the document's Heading N style (by outline level) |
| `b`/`strong`, `i`/`em`, `u`/`ins`; `font-weight` 600 or more or `bold`, `font-style: italic`, `text-decoration: underline` | bold, italic, underline; `font-weight: normal` turns it off (Google Docs' wrapper) |
| `ul`/`ol` nested, also directly inside each other (LibreOffice, Google Docs) | list items by level, bullet or number; Word's `mso-list` paragraphs (level from `levelN`, kind from the marker) |
| `table` | a skriv table with the cell text (default borders); `th` is bold; nested tables become one paragraph per row; a one-cell layout table is its content |
| `color` (style or `font`) | text colour, unless black or near white; not in headings (their style's) |

Dropped: scripts, styles, images, iframes, forms, `nav`, hidden elements,
links (the text stays), font sizes and families, classes, backgrounds, `o:p`,
conditional comments, Word's list-marker spans.

Where the caret is: the first block's text joins the paragraph at the caret
(its style applies only if that paragraph is empty); the last block joins
what followed the caret (which keeps its paragraph's style); blocks between
become paragraphs, list items or tables. In a table cell, lists and tables
become plain paragraphs (a table's rows one paragraph each, cells apart by a
space). In a list item, paragraphs become items. A table or list pasted into
an empty body paragraph replaces it. A selection is replaced in the same
undo step; a selection across table cells is refused (falls back to text).
Table rows and columns are capped at 200 and 26; row and column spans are
ignored.

**Sources tested** (fixtures in `packages/app/e2e/fixtures/clipboard/`):
LibreOffice (its HTML export of an ODT; clipboard HTML has the same shape),
Word desktop (`mso-list`, `o:p`, conditional comments, `StartFragment`),
Word on the web, Google Docs (`docs-internal-guid` wrapper, `font-weight:700`
spans), and a web page with scripts, an image, an iframe and event handlers
(nothing runs or loads). The Word and Google Docs fixtures are written from
the applications' known formats, not captured from them.

**Verification.** `cargo test -p skriv-editor tests::paste`: one undo step,
`check_derived`, save and reopen (formatting, list kind, table), a selection
across paragraphs, items, cells, copy then paste through JSON, no full derive.
`clipboard.spec.ts`: the parser per source, paste per source, copy flavours,
three ways a skriv copy arrives, cut, Shift+V, cell, item, heading, undo,
plain text. Pasting 50 formatted paragraphs (5 headings) into the 100-page
letter, Chromium: 64 ms for the event (core 68 ms on a second paste), no full
derive. A paste that needs a list style the document lacks adds one and
derives the whole document, as making a list does.

## Paragraph layout

Line spacing (single, 1.15, 1.5, double, exactly and at least N pt), left,
right, first-line and hanging indents, space before and after, tab stops
(left, centre, right, decimal), a page break before a paragraph, keep with next
and keep lines together, and raised and lowered text. All of it is direct
formatting: `fo:line-height` / `style:line-height-at-least`, `fo:margin-*`,
`fo:text-indent`, `style:tab-stops`, `fo:break-before`, `fo:keep-with-next`,
`fo:keep-together` and `style:text-position` ("super 58%", "sub 58%").

- **Core.** `crates/editor/src/parafmt.rs`: one `ParaChange` (lengths in cm; a
  field left out stays, `null` goes back to the style) over a range of
  paragraphs is one undo step; nonsense (out of range, wrong type) is refused
  with nothing changed. Tab stops are one Δ key holding the element, so they
  survive import and export unchanged.
- **Layout.** Explicit stops win over the default every 1.25 cm; the nearest
  style in the chain that has any `style:tab-stops` is used whole (LibreOffice
  merges parent and child stops: a difference). Positions are from the left
  indent. Raised runs are drawn at 58 % size, lifted (lowered) 0.33 of the font size
 ; `Run.raise` carries it to the view and to print.
- **UI.** Formatér: Hævet skrift, Sænket skrift, Linjeafstand (submenu),
  Forøg/Formindsk indrykning, afstand før/efter, and "Afsnit…" (a modal dialog:
  indents, spacing, line spacing, page breaking, tabs; one undo step; Escape
  closes and focus returns to the text). Indsæt: Sideskift. Shortcuts:
  Ctrl/Cmd+Enter, Ctrl/Cmd+Shift+= (raise), Ctrl/Cmd+= (lower). Tab in a
  paragraph that is not a list item or in a table types a tab; Shift+Tab and F6
  leave the text.
- **Not done.** Leaders and other `style:tab-stop` attributes are dropped when
  stops are edited; tabs are not carried by the clipboard (a pasted tab becomes
  a space) and the HTML flavour carries no paragraph layout (skriv to skriv does);
  a justified paragraph with tabs is broken greedily, not by Knuth-Plass; a tab
  at the end of a line does not hang into the margin.

**Verification.** `cargo test -p skriv-editor tests::parafmt` (per property:
set, reset, undone, several paragraphs in one undo step, refused, save and
reopen), `tests::paste` (layout travels with whole paragraphs), layout
`engine.rs` (tab stops, super/subscript), and `skriv-wasm`
`paragraph_layout_reaches_the_lines_the_view_draws` (runs carry the raise;
indents, spacing and line spacing move lines). `paragraph.spec.ts`: the dialog,
the menus, the shortcuts, axe. LibreOffice: `SKRIV_SAMPLE_OUT=x.odt cargo test
-p skriv-wasm -- --ignored sample_for_libreoffice` writes a file with each
property set; `soffice --headless --convert-to pdf` lays it out (the page
break starts page 2, in the middle of the split paragraph) and
`--convert-to odt:writer8` writes every property back (lengths in inches).
