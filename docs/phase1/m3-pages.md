# Milestone 3: page styles, headers and footers

**Status: done for the common case (2026-11-18).** Pages get their own size,
margins, header and footer from the document's master pages, and a paragraph
that names a page style starts a new page in it. Headers and footers are
drawn on every page with the right page number and page count. Page setup and
the headers and footers are editable (see "Editing" at the end).

## What works

| | How |
|---|---|
| **Master pages, read-only** | `skriv_odf::Odt::masters()` parses `office:master-styles`: each `style:master-page` (name, display name, page layout, next style) with its `style:header`, `-left`, `-first` and `style:footer`, `-left`, `-first` as model blocks (the content importer, so paragraphs, spans, fields, tables and frames come out as in the body; `style:display="false"` is honoured), and its `style:page-layout` (the attributes of `style:page-layout-properties`, the header and footer `style:header-footer-properties`, `style:page-usage`). The types are `skriv_model::MasterPage`, `PageLayout`, `HeaderFooter`. They are **not** in `Document`: the CRDT and the writer never see them, and `styles.xml` stays byte-identical when only the body is edited (checked by the edit round trip below). |
| **Layout input** | `input::Doc.formats: Vec<PageFormat>` (size and margins, mirrored, next style, header and footer `Area` with first, left and normal content, minimum height and gap), `first_format`, and `Para.master` (the page style a paragraph names, through the style chain). Header and footer paragraphs are built by the body's own paragraph conversion, against named and automatic styles from `styles.xml`. `from_model::build_with(doc, &masters)` builds it; without master pages (a hand-made input) every page is `Doc.page`. |
| **Pagination** | Each page has a page style. The first page uses the style the first paragraph names, else "Standard", else the first one. A paragraph naming a style starts a new page in it (on an empty page it only changes that page's style). When text runs over the end of a page, the style's `style:next-style-name` decides the next page's style (a different one makes that page a "first page" of it); a manual break keeps the style. Body width and height are per page; `Page.width` and `Page.height` come from the page style. Incremental layout carries the style in its pagination state (`Flow.master`, `Flow.first`), so `paginate_from`, `splice` and the early stop know when a page would differ. |
| **Header and footer** | Laid out in each page's top margin and bottom margin: the area is the taller of its minimum height and its content, plus the gap to the body, and it is taken from the body (so a header makes the body shorter, as in LibreOffice). Variants: first page (`style:header-first`) on the first page of a page style, left pages (`style:header-left`, odd page indices, i.e. even page numbers) where there is one, otherwise the normal one; `style:display="false"` means none. Mirrored layouts swap left and right margins on left pages. Paragraphs, tables (borders and shading too) and pictures are laid out through the body's code (`table_rows`, `place_anchored`, `place_line_images`), so a letterhead logo is drawn. |
| **Page fields** | `text:page-number` (`style:num-format` 1, a, A, i, I; `text:select-page` previous and next; `text:page-adjust`) and `text:page-count` are substituted per page (`Para::on_page`, spans and picture positions kept in step). The count is the real total: a layout that changes the number of pages redraws every page's furniture. Other fields keep their cached text. |
| **Where it lives on the page** | `Page.furniture: Furniture { lines, texts, images, cells }`, separate from `Page.lines`. Its lines have `para: usize::MAX` (`FURNITURE`) and IDs starting `hf:`; `locate`, `hit` and the editor look only at `Page.lines`, so the caret, hit testing and editing never see them. `texts` holds each line's paragraph text as shown on that page (page numbers filled in). `layout_hash` and the editor's page hash cover it. |
| **The view** | `Session::page_sizes()` (every page's size), `Session::page_furniture(i)` (lines, pictures, cells). `geometry.ts` stacks pages from a precomputed array of tops (`setPages`, `pageTop(page)`, `pageAt(y)` by binary search), updated when the page sizes change (`Doc.readSizes`; pages after one that changed size are redrawn). Landscape pages are **left-aligned** in a column as wide as the widest page; a narrower page is not centred (one place to change if that looks wrong: `drawPages`). Zoom to fit uses the widest page. Furniture is drawn inside each page's paper (a `div.furniture` in the aria-hidden paper layer) in the document's fonts; it is hidden from assistive technology on every page, repeats included (the body is the document; repeated letterhead and page numbers would be read on every page). A click in a header or footer lands on the nearest body text, because hit testing only knows body lines. "Side X af N", the outline's jump to a heading and the caret and scroll code use the cumulative tops. |
| **Omissions** | The "sidehoved og sidefod" and "skift af sidetypografi" notes are gone. |

## Approximations and not done

- ~~Not editable~~: now editable, see "Editing" below.
- A paragraph that runs from a page of one width onto a page of another keeps
  its line breaks from the first (its lines are placed on the new page, but
  not re-broken). This only matters where a next style has other margins.
- A paragraph that names a page style, split with Enter, gives a new paragraph
  with the same automatic style, so it names the page style too and starts yet
  another page. The editor doesn't strip `style:master-page-name` from the new
  paragraph yet.
- A header or footer that would leave the body less than 40% of the page is
  scaled down (LibreOffice limits it in its own way); pictures anchored to a
  header paragraph overlay the body and don't make the header taller.
- Page numbers don't restart (`style:page-number` on a paragraph style is not
  read; `style:num-format` on the page layout is ignored for the page count and
  numbers outside the fields).
- Left and right master pages (`style:page-usage` "left" or "right" as separate
  master pages that alternate) are not alternated: the usage is only used for
  `mirrored` margins. Left/right header variants are chosen by page parity.
- `fo:margin-left`/`right` of the header-footer properties, `svg:height`
  (used as a minimum only), `style:dynamic-spacing`, borders and background
  of the header area are not drawn.
- Tables in tables, text frames and drawing shapes in headers: as in the body
  (frames count as omissions).
- A page-anchored picture in a header is placed from the page, as in the body.
- Furniture isn't part of the DOM semantic structure: no landmarks
  (`header`, `footer`) are exposed.
- Master pages named only by a table's style (`style:master-page-name` on
  `table:table`) are not read: only paragraphs start page styles.
- `text:chapter` and `text:sheet-name` fields show their cached text.

## Numbers

- Page counts against LibreOffice over its test corpus (475 compared): **425
  the same (was 416)**; 9 files that were wrong are right, none got worse.
  Files whose paragraphs switch page style (not counting the first block): 14,
  6 of them still differ (all 12 differed before). Files with any header or
  footer: 73, 16 differ (the old row counted 56 files with a header or footer
  on the first page style only). The remaining differences are in files with
  other gaps (footnote text, tables of contents, text frames) or empty
  headers and footers that LibreOffice sizes in its own way.
- Edit round trip over the same corpus: untouched elements preserved byte for
  byte 141,214 of 141,214, as before (`styles.xml` is never regenerated for a
  body edit; `crates/odf` has a test for it on the letterhead sample).
- `cargo test --workspace`: 129 tests; app e2e 120 of 120 (3 new tests in each
  of the 3 browser projects).

New corpus samples (`fidelity/corpus/generated`, made by
`generate_corpus.py --only letterhead_letter,landscape_section`, CC0):
`letterhead-letter-first-page.odt` (a different first-page header with a logo,
a running head, a "Side X af Y" footer on every page) and
`landscape-page-in-the-middle.odt` (a landscape page style in the middle of
portrait pages).

## Tests

- `crates/layout/tests/engine.rs`, `page_styles`: pages take size from their
  style; page numbers and counts per page; a header takes space from the body;
  next style; incremental layout equals a fresh one with headers and page
  styles (typing before, inside and after a landscape stretch; splices that
  change the page count in every footer).
- `packages/app/e2e`: every page of the letterhead sample shows its own page
  number, the first page has the logo; a click in the header puts the caret in
  the body; the landscape sample has wider pages, cumulative tops, a correct
  status row and caret.

# Tables over page breaks, and text around pictures

Two gaps in the paginator (`crates/layout`, 2026-11-18) are closed for the
common case.

## Rows split across pages

| | How |
|---|---|
| **Splitting** | A row that doesn't fit in what is left of the page is placed in parts (`Paginator::split_row`, `RowPart::split`): in each cell the paragraphs and lines go on while they fit, widows and orphans of each paragraph hold, and the rest of the cell goes on the next page from the line where it stopped (a cell with nothing left only keeps its padding). A row that fits nowhere on an empty page gets one line per cell, so it always progresses. Rows joined by a row span are never split (they still move whole). |
| **What stops it** | `fo:keep-together="always"` in the row's `style:table-row-properties` (`Table.keep_rows`); `style:may-break-between-rows="false"` on the table (`Table.no_split`: the whole table moves to the next page if it fits on one; otherwise it splits as usual). |
| **Header rows** | `table:table-header-rows` (`Table.header_rows`) repeat at the top of every page the table goes on over, once any row of it is placed. They are `Page.repeated` (a `Furniture`: lines with `para` = `FURNITURE`, ids `hf:t…`, cell boxes, pictures), not body lines: the caret, `hit`, selection and editing stay with the real header rows where the table starts, and the view draws them with the header and footer (aria-hidden, `Session::page_furniture` merges them). `layout_hash` and the editor's page hash cover them. |
| **Borders** | Each part of a split row is a full cell box: the first part has its bottom border at the last line, the continuation its top border, as LibreOffice draws it. A part is as tall as its tallest cell's content plus padding. |
| **Notes** | The footnotes of the lines in a part are reserved with the part (the part is shrunk until lines and notes fit together), and `Page.notes` takes them from the lines on each page as before. |
| **Caret and hit** | A cell paragraph split between pages is a body paragraph over two pages: `locate`, `hit`, `vertical` and selection work as they do for any paragraph that runs over a page break. |
| **Incremental** | `place_table` is part of `paginate_from`, so `EditHint::Para` and `Splice` treat a table like any block; header repeats are kept per block (`placed_rep`). Tests: spliced and incremental layout equals a fresh one with a split row (typing in both parts and in the header, Enter before the table, joining back); editor tests type, press Enter and undo in both parts of a split cell. |

Two related fixes that the samples showed: a cell's **border width** now takes
room inside the cell (LibreOffice: border, then padding), which the layout left
out before; and whitespace between cells in a pretty-printed file no longer
counts as a table column (`CellChild::Opaque` took a grid column, so every cell
of such a table was one or two columns to the right, with width 0).

## Text around pictures

| | How |
|---|---|
| **Wrap modes** | `style:wrap` is read (`input::Wrap`) with `fo:margin-*` (`Img.margin`). `left`, `right`, `parallel`, `dynamic` and `biggest` put text beside a picture in the body (rectangular; `style:wrap-contour` ignored): `right` text to the right of the frame, `left` to its left, the others on the side with more room. `none` (and no wrap named) keeps the text below the picture (now with its top and bottom margins), `run-through` takes no room. Pictures in headers, notes and table cells are not wrapped around (as before). |
| **How lines are broken** | There is no per-line width in Parley, but line breaking is ours: `wrapped_breaks` runs first-fit with a width per line, from where the line falls (its top from the paragraph's top and the heights of the lines before it; the band is the paragraph's own line height). A line beside a picture gets a left edge and a width; if less than 1 cm would be left, the line waits below the picture (`PLine.pre`, the gap above it). Alignment works inside the free piece. Justified paragraphs use first-fit here. |
| **Across paragraphs** | The pictures on a page that text still has to pass are in the pagination state (`Flow.obs`, up to 3 per page, dropped at a page break and once passed): a paragraph below the one the picture is anchored to is set around it too. An anchored picture's own paragraph is set around it from its first line. Page-anchored pictures count from the paragraph they are anchored in. |
| **LibreOffice's measure** | Measured against its PDF: the margins of the frame are kept clear on **both** sides by their sum (0.3 cm margins left and right: text stops 0.6 cm from the picture, not 0.3), and above and below by the single top and bottom margin. The picture sits below its top margin. |
| **Incremental** | The obstacle list is part of `Flow`, so the early stop ("a later block starts where it started before") only triggers when the pictures ahead are the same too. Tests: spliced and incremental layout equals a fresh one with a wrapped picture (typing in the anchor paragraph, beside it and below it; Enter in the anchor paragraph and the one after). |

## Against LibreOffice

New samples in `fidelity/corpus/generated` (made by
`generate_corpus.py --only table_split_rows,wrapped_images`, CC0):
`table-rows-split-across-pages.odt` (a header row, a 70-line cell next to a
24-line one that splits, a row kept whole, a last row) and
`wrapped-images-text-beside.odt` (a picture at the right edge with text on
both sides, one at the left edge with text to its right, one with no text
beside it). `fidelity/scripts/compare_positions.py` lays a file out with
`crates/layout/examples/dump.rs`, converts it with LibreOffice and compares
every line's position with `pdftotext -bbox`:

| File | Pages (skriv / LibreOffice) | Lines compared | Result |
|---|---|---|---|
| `wrapped-images-text-beside.odt` | 2 / 2 | 44 of 44 matched | every line beside and below the pictures breaks and sits as in LibreOffice (within 0.3 pt after the first page's top spacing; see below) |
| `table-rows-split-across-pages.odt` | 2 / 2 | 128 matched | the header repeats, the tall row splits where LibreOffice's does within one line: LibreOffice puts the last fitting line (line 37 of the 70) on the next page, skriv keeps it (about 1.2 pt of room it doesn't use; not explained) |
| hand-made table with header row and two splits | 3 / 3 | 203 of 203 | all within 0.3 pt |
| hand-made pictures, `parallel`/`left`/`right`/`none` | 1 / 1 and 2 / 2 | 54 of 54 | all within 0.3 pt |

(The first-page offset these samples used to show is fixed, below.)

Page counts over LibreOffice's corpus (`page_parity.py`, 475 compared): **430
the same (was 426)**; off by one 28 (was 32).

- Same now (6): `extras-layout__fdo56797-2-min` 3 to 2, `tdf128966-2-min` 6 to
  5, `extras-odfexport__tdf132642_keepWithNextTable` 3 to 2, `tdf152710` 3 to 2,
  `extras-uiwriter__lines-in-section-in-table` 3 to 2, `tdf108524` 3 to 2.
  Closer: `tdf134965` 22 to 30 (LibreOffice 29, was 7 off).
- No longer the same (2): `extras-layout__tdf148897` 5 to 4 (LibreOffice 5): five
  frames with `wrap` left, dynamic and none, relative sizes and a picture that
  is almost as wide as the text; LibreOffice flows differently around them
  (it breaks a paragraph beside a wide picture later than we do).
  `extras-odfexport__tdf156905` 4 to 5 (LibreOffice 4): the table's 136 rows now
  match LibreOffice's positions to 1 pt over four pages, and the last page
  holds only the empty paragraph after the table, which has
  `text:display="none"` and LibreOffice doesn't lay out; it fitted before by
  luck (rows 3 pt higher). Hiding such paragraphs is not done.
- Further from LibreOffice, neither was the same before (2):
  `extras-layout__abi11870-2` 28 to 27 (LibreOffice 29) and
  `tdf150606-1-min` 8 to 9 (LibreOffice 5, a 313-row table: both far off).
- Edit round trip: untouched elements 140,887 of 140,887; 3,113 of 3,113
  insertions found; 0 panics.
- `cargo test --workspace`: 162 tests (155 before).

## Left

- Text **on both sides** of a picture in the same line (a centred picture with
  `parallel`/`dynamic`) is not done: the text goes on the wider side only.
  `style:wrap-contour`, `style:number-wrapped-paragraphs`, `wrap-influence-on-position`
  and anchored text frames are not followed.
- Pictures in table cells, headers and notes still don't have text set beside
  them (the text starts below them), and a wrapped picture only affects text
  after its anchor paragraph (not text above it on the same page, which
  LibreOffice sets again).
- A paragraph that breaks to the next page beside a picture keeps the line
  widths it had; a picture taller than the rest of the page isn't carried over
  the page break.
- A split row needs one line more room than skriv gives it in one sample (above);
  the border drawing of a split part with double borders is not checked.
- Table cells with a row span are not split between pages (the rows move whole).
- Hidden text inside a paragraph (a `text:span` with `text:display="none"`
  next to shown text) is still laid out; only paragraphs that are hidden as
  a whole are skipped. A table inside a hidden section is still laid out.
- Backspace or Delete across a hidden paragraph is refused (it is locked, like
  an opaque block); a selection that spans one is not checked.

## Fidelity fixes: space before at the page top, hidden paragraphs

**Space before at the top of a page.** Measured against LibreOffice's PDF
(`pdftotext -bbox`, `compare_positions.py`, hand-made flat ODT with 1 cm space
before on every paragraph): the first paragraph of the document **keeps** its
`fo:margin-top` at the top of page 1 (85.06 pt = 56.7 pt margin + 28.35 pt),
and so does a paragraph that starts a page by `fo:break-before="page"` or by
naming a page style (`style:master-page-name`), also when it is first in the
document; a paragraph at the top of a page the text ran over to **drops** it
(56.7 pt). skriv dropped it everywhere, which made page 1 a constant 12 pt off
for a heading in many files. `Flow.keep` (in the pagination state, so the
splice and the early stop see it) is true at the start of the document and
after `switch` (named page style) or a manual `turn`, false after an automatic
one. `place_para` and `body_box` apply the space when `y > 0 || keep`; the
orphan, widow and line-wait tests count the page as still at its top after
that space (`top_y`). Tests (`crates/layout/tests/engine.rs`): page 1 keeps it
and later pages don't, manual break, new page style, and edits (typing in the
first paragraph and the one with a break, adding a break) splice to the same
layout as a fresh one.

**Hidden paragraphs.** In ODF 1.3 `text:display` is not an attribute of
`text:p`; it is `text:display="none"` in `style:text-properties` (the
character property "hidden text"; corpus file `extras-odfexport__tdf156905`
has it in the style of its last, empty paragraph), and on `text:section`.
LibreOffice lays out nothing for a paragraph whose paragraph style (chain)
says it, whether or not it has text, nor for a paragraph whose text is all in
hidden spans, nor for anything in a hidden section: it takes no height and no
margins (checked on a flat ODT: the next paragraph sits exactly one line plus
its own space before further down). It still **honours a page break or page
style named on a hidden paragraph** (the next paragraph then drops its space
before) but not those inside a hidden section.

What skriv does: the model and the CRDT are untouched (saving keeps the
paragraph byte for byte; tested). `from_model` sets `input::Para.hidden` (style
chain says `none`, all text in hidden spans, or inside a `text:display="none"`
section, where the paragraph's page style and break are cleared). The
engine's `break_para` gives a hidden paragraph no lines and no margins (so
table cells, notes and the keep-with-next look-ahead see nothing), and
`place_para` only does its page break or page style switch. The flat index is
unchanged, so the editor and the view line up as before.

*Caret.* A hidden paragraph has no lines, so `locate`, `hit`, `vertical` and
selection rectangles skip it by themselves. The editor holds it like an opaque
block (`locked`: not editable, so typing, formatting and joins refuse it, and
no edit re-derives it); `structure()` says `hidden`, the view puts `hidden` on
its element, and `Editing.step` (arrow keys), Ctrl/Cmd+Home/End and select
all step over it. This was the simpler of the two options: no new caret state,
and the document can't be changed under a paragraph the user can't see.

**Numbers.** Page counts over LibreOffice's corpus: **433 of 475 the same (was
430)**, off by one 27 (was 28). `generated`: 13 of 13 (as before).

- Same now (3): `extras-layout__tdf119875` 4 to 3, `extras-odfimport__ooo32780-1`
  2 to 1 (both hidden sections), `extras-odfexport__tdf156905` 5 to 4 (the
  trailing hidden paragraph; lost in the wrap work above).
- Closer, still different (2): `extras-uiwriter__fdo114306_2` 6 to 3 (LibreOffice
  4; many nested hidden sections, and a layout that is far from LibreOffice's
  in other ways: 77 lines against 167), `extras-layout__tox-update-wrong-pages`
  11 to 12 (LibreOffice 13).
- No file got worse by page count.
- Edit round trip: 140,912 of 140,912 untouched elements; 3,102 of 3,102
  insertions found (3,113 before: the script's 11 edits in hidden paragraphs
  are not made now, as they are locked); 0 panics.
- Tests: 172 (164 before: first page, manual break, new page style, kept space
  with the splice path, hidden paragraphs equal to the same document without
  them, hiding with the splice path, a hidden page break; and the editor's
  hidden paragraph that stays byte for byte).

**e2e.** `local.spec.ts` "removing an entry" hung under load: the test
awaited `remove.click()` before answering `confirm()` (the dialog handler was
a `waitForEvent` result used after the click). While `confirm()` is open the
page, and the click that opened it, are blocked, so a click awaited before the
dialog is answered can wait for the answer it holds up. The answer is now given
by a `page.once('dialog')` handler registered before the click, and the test
polls what was asked.

## Editing: page setup, headers and footers (2026-12-04)

- **Model.** Header and footer paragraphs are CRDT paragraphs in a top-level
  `masters` container (one `hf` child per master page slot), so they use the
  body's editing code. Their flat indices follow the body's and the notes':
  `Doc::hf_base()`. `Doc::all_paras()` includes them; everything that counts
  or lists the body (summary, outline, paragraph count, locked count, find,
  spelling, the accessibility tree) still goes through `paras()` and is
  unchanged (`editing_a_header_leaves_the_bodys_counts_alone`). Page layout
  changes are `playout:<layout>` entries in the CRDT style map: one undo step.
- **Saving.** `Odt::set_page_edits` gives `masters::apply` the edited slots and
  layout attributes; they are spliced into `styles.xml`, everything else stays
  byte-identical. A DOCX save goes ODT then DOCX, so both reach `.docx`
  (`crates/docx/tests/mapping.rs`).
- **Page setup.** Formatér › Sideopsætning…: paper (A4, A5, A3, Letter, Legal,
  custom), orientation, margins, header, footer, a different first page. It
  says whether it changes the whole document or every page with that page style.
- **Headers and footers.** Double click in the band to edit it; Escape or a click
  in the body leaves. An edit shows on every page. Headers or footers with
  tables can't be switched or edited.
- **Page number.** Indsæt › Sidetal and Antal sider work in a header or footer,
  where they are drawn per page. They are greyed out in the body (with a
  reason), because the layout would show only the number cached in the file.
- **Clipboard.** A tab in copied text is a `text:tab` when pasted and `\t` when
  copied as plain text.
- **Find.** Search and replace see the headers and footers as ordinary text
  (flat indices after the notes'); "Erstat alle" replaces in them with the rest,
  in one undo step. "Erstat" one at a time steps through the text only.
- **Not done.** Different left and right pages from the dialog (read and
  written, not offered); a body page number.
