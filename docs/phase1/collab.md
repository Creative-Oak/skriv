# Co-editing

**Status: built, tested with a stand-in service (2026-12-04).** Not yet run
against the host's real service from the embed.

Several people edit one document at once; their edits merge (Loro), each sees
the others' carets and names, a client that was offline catches up, and two
tabs of one browser merge without a server.

## How it hangs together

| Part | Where |
|---|---|
| Sync surface of the editor: version vector, updates since a version, import (derived like an undo), local commits, cursors | `crates/editor/src/collab.rs` (`sync_*`, `cursor_of`, `cursor_pos`), Loro side in `crates/crdt/src/loro_flow_backend/sync.rs` |
| The same for the browser | `crates/wasm/src/collab.rs` (`Session.sync_*`) |
| The WebSocket client, status, reconnect | `packages/app/src/collab.ts` (`startCollab(ctx, options)`) |
| Remote carets, selections, names, the list for screen readers | `packages/app/src/presence.ts`, `collab.css` (twelve `--collab-N` colours) |
| Versions panel (Filer › Versionshistorik…) | `packages/app/src/versions.ts` |
| Two tabs, no server (BroadcastChannel) | `packages/app/src/tabs.ts` |
| What the editor lends the sync | `packages/app/src/collab-api.ts` (`EditorContext`) |
| A stand-in service for the e2e tests | `packages/app/e2e/fixtures/relay.mjs` |

### One shared history

Every peer that opens the same file makes **the same seed history** (the codec
is deterministic, and the seed is made under a peer id derived from the file's
source hash), then switches to a random peer id for its own edits. So the
only thing peers exchange is what was typed since: a new peer needs no
snapshot, just the VERSION exchange. This is also why two peers must open the
**same base file**: a peer that grew from another file (or from another save of
it) would merge its own seed in, and the text would be there twice.
`Session.sync_compatible(version)` checks it against the other side's version
vector (the seed peer's ops must be there, or the other side must be empty);
`collab.ts` and `tabs.ts` refuse to merge and show "Kan ikke deles: …" (the
person can go on editing their own copy; the changes are not shared). The embed
host must therefore open a shared document from the room's base file, not from a
later save.

**`SEED_FORMAT`.** The seed peer id is a hash of `SEED_FORMAT` (a `u32` in
`crates/editor/src/lib.rs`) and the file's source hash. Two builds that seed
one file differently (a change in `from_model`, in the CRDT projection or in
the Loro layout of the seed) would otherwise make ops with the same (peer,
counter) IDs and different content, and Loro, which takes equal IDs for the
same op, would let the peers diverge or corrupt without a word. With the
format in the hash, such a build has another lineage peer and
`sync_compatible` refuses the merge. A test pins a digest of the seed ops of a
corpus document: if it fails you changed how documents are seeded, so bump
`SEED_FORMAT` and update the digest. Snapshots keep the lineage they were
seeded under (`Kept.lineage`; `SKS1` to `SKS3`, which name none, are read under
the pre-`SEED_FORMAT` peer), so an old snapshot only matches peers on its own
old lineage: refused against the new, never merged wrongly.

**Format 2 (text boxes).** The paragraphs of a text box moved out of the
frame's JSON into containers of the notes kind (one per box, under the text
box's ID, in the notes container), so they are edited, undone and merged like a
note's body. That changed the seed of every file with a text box (and
the lineage peer of every file, since the format is mixed into it), so
`SEED_FORMAT` went from 1 to 2, once, and the pinned digests in
`tests/collab.rs` changed (`danish-municipal-letter.odt`, and a new one for
`text-box-and-shapes.odt`). Only plain text boxes are split (`Frame::live_box`:
no picture, paragraphs only, none holding a frame): a shape keeps its JSON. A
LibreOffice caption frame kept its JSON too, until format 3 (below). A snapshot seeded under format 1 holds its boxes
whole; they show but are read-only until the file is opened again.

**Format 3 (captions).** A LibreOffice caption frame (an outer frame whose
text box holds the picture, as a character, and the caption paragraph) is now
split like a text box: the caption's text goes into the store so it is edited
and merged as text, and the picture stays in the frame's JSON in a stub
paragraph (`skriv:stub`, see `codec::caption_stub`). That changed the seed of
every file with a caption frame, so `SEED_FORMAT` went from 2 to 3. The stub
keeps the source paragraph's ID (never a random one): the seed must be the same
for everyone who opens the file. A third pinned digest covers
`picture-with-caption.odt`.

**Birk's sync service resets rooms seeded under an older format.** Their lineage peer
differs from every format 2 client's, so new clients would refuse them. The
service handles it automatically through the lone-writer fallback (a room with
nobody in it, or one whose only writer is the old seed, is reset and reseeded
from the base file); nothing to do by hand for this bump.

**Open follow-up for Birk.** After a seeding change the service's rooms that
hold state from the old `SEED_FORMAT` are refused by every new client, because
their lineage peer differs, until the room is reset. The service should
reseed or reset such a room once nobody is in it (it can tell by the seed
peer's ops in the room's version vector not being the one a current client
sends), rather than leave the document unshareable. Until then a deploy that
bumps `SEED_FORMAT` needs the rooms reset by hand.

### Wire protocol (the sync service)

WebSocket at `{base}/docs/{itemId}?ticket=…`. Binary frames: a tag byte, then
Loro bytes. `VERSION` (1) is the sender's encoded version vector, sent by each
side when the connection opens; the other answers with an `UPDATE` (2) of what
is missing. Then every local commit is an `UPDATE` (batched per animation
frame); the service imports it and relays it. JSON text frames from the
service: `ready {canWrite, session}`, `refused {reason}`, `here {id, user,
name, colour, at}` (`at` is `{anchor, head}` of base64 Loro cursors, or null),
`gone {id}`, `versions {versions: [{id, at, by}]}`, `restored {id}`; from the
browser: `at`, `versions`, `restore {id}`. `colour` is an index below 12 into
`--collab-0 … --collab-11`.

`connect()` is called for every connect and reconnect (one-use tickets); on
failure the next try is after 1 s, 2 s, 4 s … 30 s (with jitter). The status
bar says "Forbundet", "Forbinder igen…" or "Offline – ændringer gemmes lokalt"
(offline, or after three failed tries). Edits made while not connected stay in
the document (and the browser copy); the next VERSION exchange sends them.
`readOnly` (from `connect()` or the `ready` notice, or a `read_only` refusal)
makes the editor refuse every edit (`Editing.readOnly`) and disables restoring.
`CollabHandle.sessionId()` is the `session` of the last `ready`, for the
host's `save(bytes, format, { session })`.

### Remote edits in the core

`Editor::sync_import` takes an update in and derives what changed the way an
undo does: Loro's events name the top-level blocks that changed, those are read
again and only the run that differs is converted and laid out (`Editor::sync`);
headers, footers, notes, numbering and the `edited` flag follow as for any
edit. The tests open two editors on one file and check, after every import (in
`finish`), that the incremental result equals a fresh derivation, and at the
end that both save **byte-identical files**: concurrent typing in one
paragraph, Enter in the same paragraph (also at the same place), Enter in a
list item, table row and column inserts with typing in the new row, overlapping
formatting, a note edit with a header edit, a note inserted beside typing in
its paragraph, a peer that comes back after 40 edits, and four seeded random
runs of 12 rounds of mixed edits (live, and met in between).

A cell that concurrent row and column inserts left without a cell node (the
new row's new column) reads as an empty cell with a deterministic id. It shows
but can't be typed in (like other locked paragraphs) until a later edit
replaces it.

**The caret** is a Loro cursor while an update goes in (`Replica.apply` in
`replica.ts`), so a person's selection stays in the text it was in.

**Text boxes** travel the same way as notes: a box's paragraphs are in a
container of the notes container, the box itself (its size, placement, fill) is
the `obj` mark of its anchor character, so two people typing in one box merge
as in any paragraph (`tests/textbox.rs` `two_peers_typing_in_one_box_converge`,
`e2e/collab.spec.ts`). Pressing Enter in a box adds a paragraph to its container.

**Pictures** travel in the document: the bytes are in the Loro map `pictures`,
keyed by the part name (a hash of the bytes), written in a commit of their own
before the edit that uses them (see m10-pictures.md). A peer that gets the frame
has the bytes; a peer that joins later gets them with the room's state.
Tested in `crates/editor/src/tests/collab.rs` (the bytes arrive; two peers adding the
same picture hold it once; undo leaves bytes another peer uses; a snapshot keeps
a remote picture) and `e2e/collab.spec.ts` (Anna's picture is drawn at Ben's and
at Cleo's, who joins later). Size: an update with a picture is as large as the
picture (up to 20 MB) and goes over the socket as one frame; a snapshot holds
each picture once.

**For the host (Birk): the sync service keeps a room's state in Redis, so
pictures put into a shared document land there, as part of the room's Loro
state, once each however often they are used.** A 20 MB picture is a 20 MB value
in the room's snapshot and in each update that carries it: check the service's
frame limit and Redis `proto-max-bulk-len` (512 MB by default) before raising
the picture limit, and count the pictures in a room when sizing it. Bytes are
never taken out of the map, so a room only grows with the pictures put into it.

### What a remote edit costs

Measured with `cargo run --release -p skriv-editor --example collab -- <odt>`
(median ms, native). The 121-page letter is made by
`cargo run --release -p skriv-editor --example gen_letter` (what
`packages/app/scripts/assets.mjs` runs when `large/letter-100.odt` is missing;
the file is not committed, the tests build the same document with
`skriv_editor::longdoc`).

| 121 pages | before | after |
|---|---|---|
| remote character | 6.24 | 0.66 |
| remote Enter | 7.10 | 7.10 |
| remote pasted two lines | 7.70 | 6.93 |
| catch-up on 200 edits | 11.81 | 4.68 |
| same character typed locally | 0.78 | 0.57 |

One flow of 101 pages (the shape that made 90 ms): remote character 90.5 to
about 1 ms. 330 pages: 22.3 to 1.3 ms (local 1.2).

Where the time went: the import itself is small. A remote text edit was mapped
to "some blocks changed" and the whole flow was re-read (`reindex_roots`,
`para()` read the paragraph through a list of all of them, `locate` looped over
paragraphs), then the paginator re-ran to the end of the document and the
outcome was marked structural, so the view rebuilt its structure.
Now Loro's text events (positions in a flow) are mapped to the paragraphs they
touch (`Touched::text`), only those are derived again with the local
`rederive` path, pagination stops at the first page that matches and later
pages are renumbered in place, and the outcome is not structural, so the view
only redraws dirty pages. A remote edit that adds or removes a paragraph marker,
or an embed, still takes the structural path (Enter and paste above); it costs
what a local Enter costs.

`collab.ts` takes the updates that arrive in one animation frame together
(`Replica.applyAll`, `Session.sync_import_batch`), so a burst is one import and
one redraw. `skriv:remote:core` and `skriv:remote:view` performance measures
time the two halves in the browser.

The regression tests count work, not time
(`a_remote_character_does_the_work_of_a_local_one_on_a_long_document`,
`a_remote_catch_up_derives_only_the_paragraphs_it_touched`,
`remote_structural_edits_on_one_long_flow_converge`).

### Undo

Undo is **local**: Loro's `UndoManager` only undoes the ops of the peer it was
made for and moves its steps past other peers' edits. Tested: A types, B
types and presses Enter, A undoes (only A's typing goes), B undoes both of
its steps.

**Undo survives a reload, for as long as nobody else has edited since.** The
`UndoManager` can't be saved, so the snapshot (`SKS4`) carries, for each of
the last 100 undo steps, two versions of the document (Loro frontiers): before
the step and after it. After a reload, undoing the newest step checks that the
document is now, in content (what the codec reads), what it was right after
that step, and then puts it back to the version before it (`revert_to`, tagged
so the live undo manager leaves it alone); redo is the same the other way. If
the document is anything else (someone else edited, in this session or in
between, even before the snapshot), nothing is changed, the persisted steps are
dropped and the message is "Andre har ændret dokumentet, så de ældre trin kan
ikke fortrydes." So it can never take back anyone else's work, but a document
that others edited after the step loses that step's undo on reload. Steps made
after the reload sit on top of the persisted ones in the live manager. A
remote update ends the typing burst in progress, so a step never contains
someone else's edit.

### Two tabs, no server

Tabs with the same document record (the key `local.ts` stores under) pass
`hello` (version), `update`, `at` and `bye` messages over a
`BroadcastChannel`. Updates go through the same `Replica`, so the autosave
(IndexedDB) stores the merged state. The other tab's caret is "Anden fane".
Once a second tab is seen, each snapshot is stored with the ODT it belongs to,
so a tab that saved the file can't leave the others' snapshots without a
matching base.

## Versions

`Filer › Versionshistorik…` (only when connected to a service): lists the
versions (time, who edited since the one before), newest first; Gendan asks
first (a confirmation view), and is disabled for read-only people and while
offline. The restore is the service's `revertTo`, which arrives like any
other update, so it is merged and drawn like one; what was there is first
noted as a version by the service, so a restore can be taken back.

## Notes for the service (Birk)

No new Loro text-style key and no change to the expand rules: the style
configuration is as `crates/crdt` `configure` has it (`obj`, `link`, `pid`,
`embed`, `para` do not expand; the rest expands after). New: the seed peer id is
a function of the file and `SEED_FORMAT` (`seed_peer` in
`crates/editor/src/lib.rs`); the service need not know it, but see the open
follow-up under "One shared history".

## Dev hook

In a development build, `/?doc=samples/…&collab=<ws url>&name=Anna&user=anna`
(and `&ro=1`) joins a service from the standalone app; the e2e tests use it
with `relay.mjs`. The embed starts the same client through `options.collab`.
