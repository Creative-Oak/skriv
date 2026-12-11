# skriv

An open-source, ODF-first word processor. It is the first part of an
open-source replacement for Microsoft 365, built for people who live in Word,
including Danish public-sector staff moving to LibreOffice.

We are not cloning Word. The aim is something narrower and better: true to
ODT, beautiful by default, versioned, local-first and calm.

**skriv is a working name.** Renaming touches crate and package names only.

## Where we are: Phase 1, milestones 1–13

**Open, edit and save an ODT in the browser.** Text editing (typing, Enter,
Backspace, selection, a clipboard that keeps formatting, lists and tables, undo) on skriv's own layout,
with the document held in Loro. Saving keeps every untouched part of the
file byte for byte: over 476 of LibreOffice's own test files, edited and
saved, 147,225 of 147,225 untouched elements survived, and LibreOffice
found every edit. See [docs/phase1/m2-editing.md](docs/phase1/m2-editing.md)
and, for the viewer, [docs/phase1/m1-viewer.md](docs/phase1/m1-viewer.md).
Milestone 3 is done: bold, italic, underline, strikethrough, font, font
size, colour, background colour, alignment, paragraph styles, lists (making,
removing, levels) and tables (borders, shading, structure editing) work
through the design's typography pill and Formatér menu, and structural edits
re-derive only the blocks they touch, so Enter is fast on long documents; see
[docs/phase1/m3-formatting.md](docs/phase1/m3-formatting.md). Pages
follow the document's page styles (size, margins, landscape sections) and
show their headers and footers with page numbers; table rows split across
pages with repeated header rows, and text wraps beside pictures; see
[docs/phase1/m3-pages.md](docs/phase1/m3-pages.md). Footnotes are drawn at
the foot of their page and endnotes after the body; a note is inserted
from the Indsæt menu and its text is typed in place, in the note area
(Enter, formatting, paste and undo as in the body; the caret stays in the
note); they print too; see [docs/phase1/m3-notes.md](docs/phase1/m3-notes.md).
Spell checking while typing, Danish and English together (a word is right
if either dictionary knows it), works in the app, in a worker, with
suggestions on right-click; see
[docs/phase1/m4-proofing.md](docs/phase1/m4-proofing.md).
Nothing is lost: open documents are kept in the browser as you edit (IndexedDB),
survive a reload or a crash, and come back from "Fortsæt" and "Seneste
dokumenter" on the start screen; "Ikke gemt" still means "not saved to the
file"; see [docs/phase1/m5-local-first.md](docs/phase1/m5-local-first.md).
Printing and "Gem som PDF" (Filer menu, Ctrl/Cmd+P) give one sheet per
page at the page's own size, with the text where the engine put it; see
[docs/phase1/m6-print.md](docs/phase1/m6-print.md).
Accessibility pass: axe finds no WCAG 2.1 AA violations on any screen or menu,
the document exposes headings, lists, tables and a named multi-line text box,
changes are announced through one live region, and F6 / Ctrl+. (commands, with the shortcuts; Ctrl+/ and Ctrl+Shift+P too where the browser passes them on)
make it usable without a mouse; the test with VoiceOver and NVDA is still to
do (the open risk from Spike 2); see
[docs/phase1/m7-accessibility.md](docs/phase1/m7-accessibility.md).
Find and replace ("Søg og erstat", Ctrl/Cmd+F and Ctrl+H): a bar above the
pages with a count, next and previous, case and whole-word options that know
the Danish letters, every match highlighted, and "Erstat alle" as one undo
step in one call to the core; see
[docs/phase1/m9-find.md](docs/phase1/m9-find.md).
Indsæt: links, a table of contents, date and time fields and special
characters, each one undo step; see
[docs/phase1/m11-insert.md](docs/phase1/m11-insert.md).
Pictures can be inserted (Indsæt › Billede…, a dropped image file, a pasted
image), selected, resized with the corner handles, deleted and given
alternative text, and they come back after a reload and in LibreOffice; their
size can also be set in cm from the keyboard; see
[docs/phase1/m10-pictures.md](docs/phase1/m10-pictures.md).
Pictures also float: anchored to a paragraph, a character or a page, with text
round them or above and below, behind or in front, and by default as a
LaTeX-like float (here, else the top of the next page); see
[docs/phase1/m11-frames.md](docs/phase1/m11-frames.md).
The core is 1.98 MB gzipped (1.44 MB brotli, down from 2.54 MB) and the build
writes precompressed `.br` and `.gz` files for the host to serve; see
[docs/phase1/m8-size.md](docs/phase1/m8-size.md).

```bash
crates/layout/fetch-fonts.sh --deb
crates/proofing/fetch-dicts.sh        # Danish and English spelling dictionaries
pnpm install && pnpm --filter @skriv/core build && pnpm --filter @skriv/proofing build
pnpm --filter @skriv/app dev          # http://localhost:5190
```

## Phase 0: risks retired

Phase 0 retired risk; it didn't build product.

- **Spike 1 (ODT round-trip fidelity): done.** Results are in
  [docs/spikes/01-odt-roundtrip-results.md](docs/spikes/01-odt-roundtrip-results.md).
- **Spike 2 (paginated editing): provisional.** The owned view (B):
  EditContext in Chrome and Edge, a hidden textarea in Firefox and Safari;
  screen readers and reference hardware not yet tested; see
  [docs/spikes/02-results.md](docs/spikes/02-results.md).
- **Spike 2b (layout engine): done.** Our own engine on Parley; see
  [docs/spikes/02b-results.md](docs/spikes/02b-results.md) (ADR 0007, proposed).
- **Spike 3 (CRDT): done.** Loro with a hybrid encoding; see
  [docs/spikes/03-results.md](docs/spikes/03-results.md) (ADR 0008, proposed).
- **Spike 4 (files through LibreOffice): done.** Returned files become exact,
  attributed suggestion branches; see
  [docs/spikes/04-results.md](docs/spikes/04-results.md).
- **Spike 5 (DOCX): done.** DOCX via LibreOffice at the boundary; skriv
  adds no loss; tracked formatting and paragraph-mark changes are the weak
  spot; see [docs/spikes/05-results.md](docs/spikes/05-results.md).
- **Spike 6 (proofing mixed Danish and English): done.** Automatic language
  switching fails the criterion (5.1 false switches per 10 pages); checking
  every word against both dictionaries works; see
  [docs/spikes/06-results.md](docs/spikes/06-results.md) (ADR 0009, proposed).
- **Still open from Phase 0:** Spike 2's deferred manual runs (screen
  readers, phones, Windows, reference hardware), deferred by decision when
  Phase 1 began, and the proposed ADRs; see [docs/PLAN.md](docs/PLAN.md).
- **Decisions:** [docs/adr/](docs/adr/). **Progress:** [docs/PLAN.md](docs/PLAN.md).

## Layout

```
crates/model          the semantic document model: ODF-shaped, stable IDs, preservation slots
crates/odf            ODT reader/writer: projection with preservation
crates/docx           native DOCX reader/writer
crates/crdt           CRDT backend: Loro-only
crates/layout         layout: the contract, model → layout input, our own paginator on Parley (ADR 0007)
crates/editor         the editing core: the document in Loro, edits, undo, layout derived from it, ODT out
crates/proofing       Spike 6: language per paragraph and spell checking (spellbook, grammar, da_DK, en_US)
crates/wasm           the core for the browser, published as @skriv/core
crates/docx-wasm      DOCX WASM wrapper
crates/proofing-wasm  the spell checker for the browser, published as @skriv/proofing
crates/fidelity       round-trip fidelity harness, with LibreOffice as oracle (CLI: skriv-fidelity)
packages/core         @skriv/core: crates/wasm built with wasm-bindgen
packages/docx         @skriv/docx: crates/docx-wasm built with wasm-bindgen
packages/proofing     @skriv/proofing: crates/proofing-wasm built with wasm-bindgen
packages/app          @skriv/app: skriv in the browser (open, edit, save)
packages/embed        @skriv/embed: embeddable skriv editor component
fidelity/             corpus, scripts, reports
docs/adr              architecture decision records
docs/spikes           spike briefs and results
```

## Running it

You need Rust (pinned in `rust-toolchain.toml`), the layout fonts
(`crates/layout/fetch-fonts.sh`), the proofing dictionaries
(`crates/proofing/fetch-dicts.sh`), and for the fidelity harness, LibreOffice
and poppler (`pdftoppm`). The app also needs Node 22, pnpm 10 and
`wasm-bindgen-cli` 0.2.130.

```bash
crates/layout/fetch-fonts.sh
crates/proofing/fetch-dicts.sh
pnpm install
pnpm --filter @skriv/core --filter @skriv/docx --filter @skriv/proofing build
pnpm --filter @skriv/app dev          # http://localhost:5190
```

```bash
cargo test --workspace
```

```bash
fidelity/scripts/fetch-lo-corpus.sh
```

```bash
cargo run --release -p skriv-fidelity -- run fidelity/corpus/libreoffice fidelity/corpus/generated --canary
```

The report is written to `fidelity/reports/latest/index.html`, alongside
`summary.md` and `report.json`.

```bash
python3 fidelity/scripts/lo_preservation.py
```

```bash
python3 fidelity/scripts/generate_corpus.py
```

The first re-runs the LibreOffice preservation experiment. The second
rebuilds the generated corpus through LibreOffice.

## Release checks and deployment

Start from a clean checkout with the prerequisites above. `--deb` uses
`dpkg-deb` or `ar` and a zstd-capable `tar`. Both release builds verify the
layout fonts and shipped dictionaries against the repository checksums.
Rebuild all three WASM packages when the Rust code changes.

```bash
pnpm install --frozen-lockfile
pnpm --filter @skriv/core --filter @skriv/docx --filter @skriv/proofing build
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
pnpm lint && pnpm typecheck && pnpm check:invariants && pnpm test
SKRIV_PRECOMPRESS=1 pnpm --filter @skriv/app build
pnpm --filter @skriv/embed build
pnpm --filter @skriv/app exec playwright install chromium webkit
pnpm --filter @skriv/app smoke
pnpm --filter @skriv/app e2e
pnpm --filter @skriv/embed e2e
```

The smoke check serves the built app, edits a sample, downloads it and
reopens the file in a fresh browser context. The broader app suite uses
the dev server and needs Poppler (`pdfinfo`, `pdftotext`). Run the manual
CI fidelity workflow before releasing changes to document handling.

Serve `packages/app/dist/` at the root of a stable HTTPS origin. Browser
storage belongs to that origin. Serve WASM as `application/wasm`; negotiate
`.br` and `.gz` with `Accept-Encoding`, the matching `Content-Encoding`
and `Vary: Accept-Encoding`. Keep uncompressed originals. Revalidate HTML
and unversioned assets; only cache content-hashed files as immutable.
Publish the whole build together, keeping prior hashed assets available to
open tabs. To roll back, restore the previous build at the same origin.

## Embedding in birk

The core is MPL-2.0, which permits combination with AGPL code (MPL §3.3), so
birk can depend on it. Deploy `packages/embed/dist/` as a unit under the
host's `assetBase`. See [the embed guide](packages/embed/README.md) and
[ADR 0005](docs/adr/0005-licensing.md).

## Licence

[MPL-2.0](LICENSE). Dependencies are checked by `cargo deny` and recorded in
[docs/licences.md](docs/licences.md).
