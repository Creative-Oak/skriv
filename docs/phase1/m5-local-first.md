# Milestone 5 (part): nothing is lost — autosave in the browser

**Status: works (2026-11-18).** An open document used to live only in
memory: a reload or a crash lost every unsaved edit, and the start screen
offered only samples. Now the browser keeps a copy of every document that is
opened, with the edits made since, and the start screen offers it back.

## What is stored, where

IndexedDB, database `skriv`, version 1, no dependencies (`packages/app/src/store.ts`).
Three object stores, all keyed by a random document ID:

| Store | Holds | Read when |
|---|---|---|
| `meta` | name, title, opened / edited / saved times, `unsaved`, SHA-256 of the stored ODT, size, and (Chromium) the `FileSystemFileHandle` the file came from | the start screen, all at once (a few hundred bytes each) |
| `odt` | the ODT bytes the stored snapshot belongs to | one document is opened |
| `snap` | the snapshot: the CRDT's full state (`Session.snapshot()`), with a magic number and a hash of the ODT's source parts | one document is opened |

A write is one transaction over the three stores: all of it or none. An
autosave writes only `snap` and `meta`; the ODT is written again only when it
changed (see "After a save").

## How it works

- **Core.** `Editor::snapshot()` is `CrdtDoc::save()` plus a 12-byte header
  (`SKS1` and an FNV-1a hash of the ODT's content, styles and meta parts).
  `Editor::open_with(odt, snapshot, fonts)` reads the ODT exactly as `open`
  does (source parts, codec baseline), takes the document state from the
  snapshot (`LoroFlowDocument::load`, with a peer ID of its own so new
  operations never collide with the earlier session's) and rebuilds the layout
  input from the CRDT, as `rebuild()` does. Saving afterwards still copies
  every untouched element of the original file byte for byte (tested with the
  same fidelity comparison as `save_and_reopen`). A snapshot is **refused for
  another file** ("this snapshot belongs to another file"), and so is
  anything that is not a snapshot. `Session.snapshot()` and
  `Session.open_with(odt, snapshot)` expose both.
- **One change in the model crate.** Nodes without an `xml:id` used to get a
  random ID every time a file was read, so a snapshot (which names nodes by
  ID) could not be matched to a fresh import of its file. Such IDs are now
  derived from the node's place in the file (`sk-c1234`: part and byte
  offset): the same file always gives the same IDs. IDs minted for new nodes
  are unchanged.
- **Undo history does not survive.** The CRDT's history does, but the
  editor's undo steps (with their carets) are not in the snapshot: a
  restored document starts with an empty undo stack and the caret at the
  start. A restored document counts as edited (the snapshot exists because the
  file lacks its edits).
- **Autosave** (`local.ts`). One second after the last edit, when the
  browser is idle (`requestIdleCallback`, at most 2 s later); at once when the
  tab is hidden (`visibilitychange`) or the page goes away (`pagehide`); and
  before another document is opened. Writes are queued, so a later snapshot
  never lands before an earlier one. The snapshot is taken from the same
  synchronous call as any other core call; typing is never awaited.
- **After a save** (to the file, or as a download): the saved bytes are the
  baseline, in the core and in the store. `Editor::save` reads the file it
  just wrote as a fresh open would, gives its nodes the CRDT's IDs (the model
  written and the one read back have the same nodes in the same order), records
  the CRDT's own form of every node (`Baseline::rebase`, which also re-keys the
  styles and the notes), and checks that exporting against the new baseline
  changes nothing before it replaces the old one. Undo history, caret and the
  CRDT are untouched; `Session.rebased()` says whether it happened (an unusual
  file can refuse: the old baseline stays). So a second save copies what is
  untouched from the *saved* file, byte for byte, not from the file opened.
  In the store the ODT becomes the saved bytes and the snapshot is dropped
  (`unsaved` false); editing on, the next autosave writes only a snapshot, which
  belongs to those bytes. The snapshot now carries the renames (format `SKS2`:
  the IDs a node of the saved file gets when it is read, from where it sits in
  it, to the IDs the CRDT knows it by), because the saved file's byte offsets
  differ from the file opened; `SKS1` snapshots still open. Format `SKS3`
  adds the pictures put in since the file was opened (the bytes are not in the
  CRDT: see [m10-pictures.md](m10-pictures.md)); `SKS2` still opens. When the core
  could not rebase, the old behaviour stays: the next snapshot is stored with
  the file the session was opened from.
- **Opening the same file twice** (same SHA-256) with nothing unsaved in its
  entry reuses the entry. With unsaved edits it adds a second one, so the
  first is never overwritten.
- **Housekeeping.** At most 12 documents without unsaved edits are kept
  (oldest dropped); documents with unsaved edits are never dropped
  automatically. In Chromium the app asks once for persistent storage
  (`navigator.storage.persist()`), which Chromium decides quietly.
- **File handles** are stored as they are and used only when saving: the
  save asks `queryPermission`, then `requestPermission({mode: 'readwrite'})`
  only if it isn't granted, and falls back to a download if refused.

## The start screen

- **Fortsæt med «navn»** at the top, when the most recently used document has
  edits the file lacks. Never opened by itself.
- **Seneste dokumenter** above the samples: the name, "Redigeret for 5
  minutter siden" (Danish, `Intl.RelativeTimeFormat('da')`; dates after a
  week), "Ikke gemt i filen" where it applies, a click to open, and "Fjern fra
  listen" (hover or focus; always visible on touch), with a confirmation when
  the entry has unsaved edits.

## "Gemt" and "Ikke gemt"

They still mean the file. The tooltip of the header state and the status row
add where the work is: "Gemt i browseren" when a snapshot is written (it
disappears while the next write is pending, so it never claims more than is
true), "Ikke gemt i browseren" when it couldn't be. Leaving the page, or
opening another document, only warns when the browser copy isn't being kept.

## When storage fails

No IndexedDB (private mode in some browsers), a blocked or erroring database, a
full disk: editing is unaffected. The status row says "Browseren kan ikke gemme
her. Gem filen, så ændringerne ikke går tabt." (or "Browserens lager er
fuldt…"), "Ikke gemt i browseren" stays until a write succeeds, and the old
"leave the page?" warning comes back.

## Numbers (Chromium, Apple M4, Playwright, development build)

| | Municipal letter (1 page) | 100-page letter (101 pages) |
|---|---|---|
| ODT | 28,882 bytes | 72,410 bytes |
| Snapshot, unedited | 20,044 bytes | 716,940 bytes |
| Snapshot after 20 paragraph edits | 21,972 bytes | 718,722 bytes |
| After 2,000 more single-character edits | 22,071 bytes | 718,905 bytes |
| Snapshot time, measured around a repeated call | 0.1 ms | 0.5–0.9 ms |
| Snapshot time, one edit, then the snapshot (15 runs, direct core calls) | median 0.5 ms, max 0.8 | median 2.3 ms, max 3.3 |
| Snapshot time inside the running app (real typing; first and second) | — | 44.6 ms, then 13.9 ms |
| IndexedDB write (snapshot and meta) | — | 2.1 ms, then 6.4 ms |
| Reopen from the ODT (core `open`) | 2.7 ms | 91.7 ms |
| Reopen from the ODT and the snapshot (`open_with`) | 3.1 ms | 92.4 ms |

Reading: the snapshot is ten times the ODT for the 100-page letter because it
carries the CRDT's whole structure; it does not grow noticeably with edits.
Snapshotting is under 10 ms in an isolated call but not in the running app (the
first one there took 45 ms), which is why it runs in idle time, a second after
typing stops, and not on every keystroke. Reopening from a snapshot costs the
same as opening the ODT: layout dominates (about 90 ms for 100 pages), so a
snapshot buys the edits back, not speed.

## Tests

- `cargo test -p skriv-editor`: edit (typing, Enter, bold), snapshot, reopen
  with the snapshot (texts, layout input, formatting, page count and offset
  maps equal; no undo history; counts as edited), edit on and save with every
  untouched element byte for byte; refusal for another file and for junk;
  every file of the generated corpus reopens from its snapshot with the same
  text.
- `e2e/local.spec.ts`, in Chromium (EditContext and textarea) and WebKit: edit,
  reload, "Fortsæt" restores it; structure and bold come back; the recent list
  shows and opens a document and doesn't duplicate it; the unsaved marker; the
  list sits above the samples; removing (at once when clean, after a
  confirmation otherwise); saving resets "Ikke gemt i filen", the saved file is
  the stored baseline and editing on is kept again; editing on in the same
  session after a save, then a reload, restores everything and a second save
  reads back with it; saving after a reload keeps
  the restored edits; a failing `indexedDB.open` leaves editing alone and shows
  the note; a write that fails later does the same.

## Not done

- **Several tabs.** Two tabs editing the same stored document last-write-wins
  on the snapshot. (Each tab has its own peer ID, so the CRDT itself would
  merge; there is just no merge on the storage side yet.)
- **A file that changed on disk** since the stored copy was made isn't noticed
  when a restored document is saved back to its handle.
- **Safari** may clear script-written storage after seven days without a
  visit, and has no file handles: the document is kept, but saving is always a
  download. Persistent storage isn't requested outside Chromium.
- **Undo history** isn't kept across a reload (see above). Across a *save* it
  is kept.
- **Rebasing on a save** needs the saved file to read back with the nodes the
  document was written from, in the same order. Opaque top-level blocks the
  file gives no ID (their IDs count `e1`, `e2` in order) may not line up if
  some were added or removed; the check then refuses and the old baseline stays.
- **Caret and scroll position** aren't restored (the caret starts at the top).
- **Large-document write cost**: the snapshot call is synchronous; at 100
  pages it took 14–45 ms in the app. A worker would remove it from the main
  thread; not needed yet.
- A restored document whose snapshot the core refuses shows an error and leaves
  the entry (and its edits) in place; there is no "open the file without them".
