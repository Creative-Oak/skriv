# Milestone 1: a read-only viewer

**Status: done (2026-11-18).** skriv opens a real ODT in the browser and
shows it paginated by its own layout engine, read only. Nothing is written
back. Milestones 2 (edit and save) and 3 (editor basics) come next.

## What was built

| Piece | Where | What |
|---|---|---|
| Layout | `crates/layout` (`skriv-layout`) | The layout contract, model → layout input, and the paginator, lifted from Spike 2b (`prototypes/layout`, unchanged). Fonts are runtime input now, not embedded. Two additions: `Run::word_spacing`, so a view can draw justified lines; `from_model::build_reporting`, which lists what the layout leaves out |
| Core in wasm | `crates/wasm` (`skriv-wasm`) → `packages/core` (`@skriv/core`) | `Viewer`: add fonts, open ODT bytes, then summary, structure, pages, outline, `locate`/`hit`. 835 KB gzipped, fonts excluded |
| App | `packages/app` (`@skriv/app`) | The "Editor — page view" board of the UI design, without the editing controls: title, tray (zoom, outline toggle, reading mode), outline pane from headings, pages, status row. Open by file picker, drag and drop, or a sample. View B's rendering from Spike 2: semantic `h1`–`h6`/`p`/`table` in reading order, runs placed by the engine, paper in an `aria-hidden` layer |
| Parity check | `fidelity/scripts/page_parity.py`, `crates/layout/examples/pages.rs` | Page count per file, skriv against LibreOffice |

The browser draws with the same font files the engine measured: the app
fetches each one once and gives the bytes to both the engine and
`document.fonts`.

**The viewer says what it doesn't show.** The status row names everything
the layout leaves out of the open file ("Ikke vist: 1 billede, teksten i 1
fodnote…"), and a panel explains that it is still in the file. Detected
today: images, frames and text boxes, comments, footnote text, table
borders and shading, multi-column sections and pages, page-style changes,
headers and footers, tracked changes, and any other element by name
(tables of contents, drawings, form controls).

## Page-count parity with LibreOffice

`python3 -I fidelity/scripts/page_parity.py <dir>` with LibreOffice
**26.8.3.1** (the local install; the plan pins 26.8.1.1 for CI).

| Corpus | Same page count | Off by one | Not opened |
|---|---|---|---|
| Generated (9 files) | **9 of 9** | 0 | 0 |
| LibreOffice's Writer tests (480 files, 475 compared) | **415 (87.4%)** | 34 (7.2%) | 4 |
| … of which skriv lays out completely (no known gap, 121 files) | **117 (96.7%)** | | |
| Spike 2b's 100-page letter (ragged and justified) | 101 = 101 | | |

- **The four not opened** are three password-encrypted files and one that
  isn't a text document; the app explains both in Danish.
- **Page-style changes are the clearest next layout feature:** all 12 files
  that switch page style mid-document differ. Next come table borders
  (23 of 90 files differ), images (11 of 67), and headers and footers
  (11 of 56).
- **The four complete files that still differ**, judging by their names,
  test contextual spacing in a section, borderless padding and vertical
  alignment of merged cells across pages; the fourth (`i95698`) is not yet
  diagnosed. They are gaps the detection misses.
- **Layout time** per file (native, whole document): median 0.4 ms, p95
  3.5 ms, worst 56 ms.

Page counts are a coarse check: equal counts don't prove equal pages. The
pixel comparison in `skriv-fidelity` is the finer tool and is the next step
for the layout.

## Fixed along the way

- Justified text was drawn ragged: the engine stretched the spaces, but
  the view drew each run at natural spacing. Runs now carry the extra
  width per space, drawn as `word-spacing`.
- A list label on an empty paragraph was drawn at the top of the document
  (inherited from the Spike 2 view).

## Not done

- No editing, no saving (milestone 2).
- No screen-reader check of the viewer; the structure is view B's, which
  Spike 2 has not yet tested with a screen reader either.
- ~~Dark mode~~ and ~~the UI font~~: done 2026-12-04. The app follows the
  system's light or dark setting (`prefers-color-scheme`; the chrome's tokens
  get dark values, the pages stay white paper) and loads IBM Plex Sans 400,
  500 and 600 (Latin, `@fontsource/ibm-plex-sans`, bundled by Vite). axe
  runs on every screen in both themes.
- CI's lint step was already failing on `main` before this work (spike
  result JSON and prototype scripts); not changed here.
