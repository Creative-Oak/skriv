# ADR 0010: Stamp `xml:id` only on what skriv writes anyway

- Status: accepted
- Date: 2026-11-19
- Implemented in: not yet. `crates/filemode/src/state.rs` (Spike 4) still
  stamps every paragraph through `skriv_odf::stamp_ids`. The editor's save path
  (`crates/editor`) stamps nothing today. This ADR sets the rule for when
  state in the file joins the editor.
- Evidence: [`docs/spikes/04-results.md`](../spikes/04-results.md),
  [`docs/phase1/m2-editing.md`](../phase1/m2-editing.md) (the edit round trip)

## Context

Spike 4 keeps skriv's state in the ODT so that a file can go through
LibreOffice and come back as an exact, attributed suggestion branch. Part of
that state is an `xml:id` on every paragraph, heading and section. With these
IDs, paragraphs that come back can be matched one to one with the ones skriv
sent out. LibreOffice keeps the IDs, including on the paragraph being edited.

Stamping every paragraph has a cost. `stamp_ids` patches only the start tag
(ADR 0006), but on the first save every paragraph element still differs from
the file that was opened. That breaks skriv's main fidelity promise: saving
keeps every part you didn't touch byte for byte. That promise is what makes
the diff of a saved file reviewable and what the edit round trip measures
(140,912 of 140,912 untouched elements preserved). For public-sector users
moving from Word, a save that rewrites every paragraph of a 100-page document
looks like a change to all of it.

## Decision

**IDs are stamped lazily.**

- A paragraph, heading or section gets an `xml:id` only when skriv writes that
  element anyway: it is new, or edited (dirty in ADR 0006's terms), so its tags
  are regenerated. An element passed through or copied verbatim keeps its exact
  bytes and gets no ID.
- An ID once written is kept: it is part of that element's new baseline form
  (the saved file becomes the baseline, `Baseline::rebase`).
- Document-level state stays where it does not touch the body:
  `meta:user-defined` (`skriv:doc-id`, `skriv:version`) in `meta.xml` and the
  `skriv/state.rdf` part. Neither changes a body element.
- When a file comes back, paragraphs with an ID are matched by ID. Paragraphs
  without one are matched against the baseline by order and text: an
  alignment, the same approach Spike 4 already uses for files that went
  through Word format, where all IDs are lost.

## Consequences

- Untouched parts of the file stay byte-identical on every save, with or
  without state in the file. The edit round trip keeps measuring that.
- A paragraph that skriv never touched but someone edited in LibreOffice is
  matched by alignment, not by ID. Alignment is weaker when neighbouring
  paragraphs are identical or rewritten heavily; then attribution can land on
  the wrong one of two identical paragraphs, or show an edit as a deletion
  plus an insertion. This case is rarer than "every save rewrites every
  paragraph", and it degrades gracefully.
- `stamp_ids` stays as a whole-document tool for an explicit action the user
  chooses ("send for review", where exact attribution matters more than a
  minimal diff), never as a side effect of saving.

## Open decisions

| Question | Settled by |
|---|---|
| Whether "send for review" stamps everything, and how the user chooses it | When state in the file joins the editor (after Phase 1 milestone 3) |
| How good alignment is on real returned files (identical neighbours, heavy rewrites) | A returned-file run like Spike 4's, with IDs only on edited paragraphs |
