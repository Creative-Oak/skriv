# Milestone 6: print and save as PDF

**Status: done for the common case (2026-11-18).** One printed sheet per skriv
page, at the page's own size, with the text where the engine put it. "Gem som
PDF" is the same dialog as "Udskriv": a page can't make a browser choose the
PDF destination, so the status row says where to.

## What works

| | How |
|---|---|
| **Filer menu** | A "Filer" button at the left of the tray: "Åbn…", "Gem", "Udskriv…", "Gem som PDF…" (`role="menu"`, arrow keys, Home/End, Escape, Tab closes; the last three are disabled until a document is open). The buttons in the top bar stay. Ctrl/Cmd+P is intercepted (capture phase, so it works wherever the focus is) and goes the same way as "Udskriv…"; without an open document the browser's default is left alone. |
| **A print copy, not the screen** | `src/print.ts` draws the pages again into a print-only container `#print-root` (hidden on screen, shown by `@media print` while `.app` is hidden): one `div.print-page` per page with `overflow: hidden`, `break-after: page`, the exact size in pt, and the text runs, list labels, hyphens, pictures, table cell SVG and header/footer lines placed from the engine's numbers at 1 pt = 4/3 CSS px. No caret, selection, squiggles, omission notes or locked-paragraph grey. It reads the `Doc` cache (which holds every page), so it does **not** depend on the live view's lazy idle queue (`Flow.update`); nothing is forced to render and nothing has to be restored. The cell SVG, which `geometry.ts` writes at the current zoom, is produced with the scale set to 100 % and put back at once. |
| **Page sizes** | One `@page pN { size: Wpt Hpt; margin: 0 }` per distinct size in the document, each page box has `page: pN`, so a landscape page in the middle of portrait pages is a landscape sheet. The document's own margins are in the layout, so the sheet margin is 0. |
| **When it builds** | `printDocument()` (the menu items, Ctrl+P) builds the container, waits until its pictures are decoded, then calls `window.print()`. `beforeprint` builds it if it isn't there (the browser's own File → Print), `afterprint` takes it away. |
| **Fonts** | The Liberation fonts registered as `FontFace` from the engine's own bytes; the PDF embeds them (`pdffonts`). |

## Numbers

Chromium's own PDF (`page.pdf` with `preferCSSPageSize`), checked with
poppler, against LibreOffice's PDF (`soffice --headless --convert-to pdf`) of
the same file:

| file | skriv pages | LibreOffice pages | first page, skriv | first page, LibreOffice |
|---|---|---|---|---|
| `danish-municipal-letter.odt` | 1 | 1 | 594.96 × 841.92 pt | 595.30 × 841.89 pt |
| `landscape-page-in-the-middle.odt` | 3 (portrait, landscape, portrait) | 3 | 594.96 × 841.92 pt, page 2 841.92 × 594.96 | same shapes |
| `letterhead-letter-first-page.odt` | 2 | 2 | 594.96 × 841.92 pt | 595.30 × 841.89 pt |
| `letter-100.odt` (100-page letter) | 101 | 101 | 594.96 × 841.92 pt | 595.30 × 841.89 pt |

Chromium rounds the page size to whole device pixels (the A4 sheet comes out
0.3 pt narrower than 595.28 pt); the test accepts half a point.
The 100-page letter: preparing the print container took **8 ms** for 101
pages (about 4,000 text runs a page-ful of spans) and the whole `page.pdf`
**190 ms**; the PDF has 101 pages and 32,410 words.

Page 1 of the municipal letter at 50 dpi, side by side with LibreOffice's: the
header, the address table, the headings, the paragraphs, line breaks and the
page number "Side 1 af 1" are in the same places. Differences: LibreOffice
draws the footnote's text at the foot of the page (the engine doesn't lay out
footnotes yet), and LibreOffice's numbered list is indented further than
skriv's (the engine's list indent, the same on screen).

## Tests

`e2e/print.spec.ts` (Chromium only; WebKit and Firefox don't have `page.pdf`):
the PDF's page count and every page's size equal skriv's for the municipal
letter, the landscape sample and the letterhead sample; page 1's text
contains the first paragraph's opening words and none of the app's; the
container is gone after printing; page count and first page size equal
LibreOffice's (skipped where `soffice` isn't installed); Ctrl+P and the Filer
menu print the page-per-sheet container with no caret or squiggles in it
(`window.print` replaced); the menu's keyboard use; the 100-page letter
prints every page, with the time. The letter is copied to
`packages/app/public/samples/large/letter-100.odt` (gitignored) from
`target/spike2b/letter-100.odt`.

## Not done

- WebKit and Firefox are untested for printing (no `page.pdf`): named pages
  (`page:` on an element) need Firefox 110, Safari 18.
- A paper size the printer can't take is the browser's business: skriv asks
  for the page's own size; a dialog that offers "fit to page" may scale.
- The picture's `alt` is not in the print copy (it isn't visible on paper).
- Footnote text, text frames and drawings are as on screen (not drawn).
- Header/footer and body differences from LibreOffice are the engine's
  (see [m3-pages.md](m3-pages.md)), not the print path's.
