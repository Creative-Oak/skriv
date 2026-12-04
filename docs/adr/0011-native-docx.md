# ADR 0011: DOCX is read and written natively, in Rust

- Status: accepted
- Date: 2026-12-04
- Supersedes: the DOCX part of Spike 5 ("DOCX via LibreOffice at the
  boundary", [`docs/spikes/05-results.md`](../spikes/05-results.md)) and the
  last section of [ADR 0003](0003-libreoffice-as-oracle.md)
- Implemented in: `crates/docx` (`skriv-docx`), wired in `crates/wasm`
  (`Session::open`, `to_docx`, `save_docx`) and `packages/app/src/formats.ts`.
  Features and numbers: [`docs/phase1/docx.md`](../phase1/docx.md)

## Context

Spike 5 converted DOCX to ODT and back with LibreOffice at the boundary. That
needs a LibreOffice (Collabora) service next to skriv: it does not work
offline, and it goes away when Collabora is retired from Birk. Municipal
users send and receive Word files all day; "open and save a .docx" cannot
depend on a server.

## Decision

**DOCX is a format of its own in skriv, read and written by Rust code that
ships in the core (and so in the browser's wasm), with no conversion
service.**

- **Reading** follows what LibreOffice's writerfilter does, because that is
  the mapping the rest of skriv (the ODF-shaped model, ADR 0002; the layout
  kernel; find; spelling) was built and checked against. `docx_to_odt` makes
  an in-memory ODT package from the DOCX, and the editor opens that. No editor
  or layout code knows about DOCX. The conversion is deterministic, so a
  snapshot of edits still fits the file it was made from.
- **Writing** takes the ODT the editor saves and projects it to
  WordprocessingML (`odt_to_docx`). For a document that came from a DOCX, the
  original package is given too: parts skriv does not edit (theme, settings,
  font table, document properties, custom XML, unknown parts and
  relationships) are carried through byte for byte, `styles.xml` and
  `numbering.xml` are the original's text with what the document needs
  appended, and `document.xml`, headers, footers, notes and comments are
  regenerated. A document from an ODT gets a fresh, minimal, valid package.
- The session remembers the format a file was opened in, so Save writes the
  same format; the File menu also offers "Gem som Word-dokument (.docx)" and
  "Gem som ODT".

## Consequences

- Works offline, with no server, in the browser and in Birk.
- **Fidelity is ours to earn.** Every Word feature the model has no slot for is
  lost or flattened on save (listed in `docs/phase1/docx.md`). The model's
  `Slot` holds ODF only, so unknown in-paragraph XML cannot be carried; a
  paragraph is rewritten from the model.
- **Tracked changes remain the weak spot.** On reading, insertions are accepted
  and deletions dropped, and the reader says so. Word's tracked-change records
  (and formatting changes) do not survive a save. The ODF tracked-changes
  model exists in the document model but has no DOCX mapping yet.
- Fields other than page number, page count and hyperlinks are written as the
  text they showed (a table of contents becomes plain paragraphs).
- Text boxes, multi-column sections and drawing shapes are not read.
- The reader and writer add about 380 KB gzipped to the wasm (see the size
  note in `docs/phase1/docx.md`).
- Two readers of Word files (this and LibreOffice) can disagree; the fidelity
  corpus keeps LibreOffice as the oracle for what a file looks like
  ([ADR 0003](0003-libreoffice-as-oracle.md)).
