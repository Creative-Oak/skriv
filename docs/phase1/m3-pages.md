# Milestone 3: page styles, headers and footers

**Status: done for the common case (2026-11-18).** Pages get their own size,
margins, header and footer from the document's master pages, and a paragraph
that names a page style starts a new page in it. Headers and footers are
drawn on every page with the right page number and page count. They are not
editable yet.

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

- **Not editable**: header, footer and page-style properties can't be edited or
  changed. They are preserved on save (untouched bytes).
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
