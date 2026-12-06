// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Several people in one document.
//!
//! Every peer that opens the same file makes the same seed history (under
//! a peer derived from the file) and then edits under a peer id of its own, so what
//! peers send each other is only what was typed since. This module is the
//! sync surface of the editor: version vectors, updates since a version,
//! importing a remote update through the same derivation as an undo (see
//! [`Editor::sync`]), the local commits as they are made, and stable cursors
//! for carets.
//!
//! **Undo stays local.** Loro's `UndoManager` undoes only the ops of the
//! peer it was made for and moves its own steps past other peers' edits, so
//! an undo takes back my typing and leaves theirs where it is. The carets
//! kept with each step are layout positions from when it was made; after
//! remote edits they are clamped, not followed.

use std::sync::{Arc, Mutex};

use loro::Subscription;
use skriv_crdt::CrdtDoc;
use skriv_crdt::loro_flow_backend::LocalLog;

use super::{Editor, Outcome, Pos, Snap};

/// The local commits since they were last taken, and what keeps them coming.
pub(crate) struct Outbox {
    log: LocalLog,
    _sub: Subscription,
}

impl Editor {
    /// This session's peer id (every edit made here carries it).
    pub fn peer_id(&self) -> u64 {
        self.crdt.peer_id()
    }

    /// Start collecting local commits, to be taken with
    /// [`Editor::sync_take`]. Edits made before are not in it: they go out
    /// through [`Editor::sync_updates_since`] when a peer says what it has.
    pub fn sync_start(&mut self) {
        if self.outbox.is_none() {
            let log: LocalLog = Arc::new(Mutex::new(Vec::new()));
            let sub = self.crdt.record_local(log.clone());
            self.outbox = Some(Outbox { log, _sub: sub });
        }
    }

    /// Stop collecting.
    pub fn sync_stop(&mut self) {
        self.outbox = None;
    }

    /// The local commits since the last call, one update each, in order.
    pub fn sync_take(&mut self) -> Vec<Vec<u8>> {
        self.crdt.commit();
        match &self.outbox {
            Some(o) => std::mem::take(&mut *o.log.lock().unwrap()),
            None => Vec::new(),
        }
    }

    /// Whether a peer that has `version` grew from the same file as this
    /// document (see `shares_seed`). Check it before merging with anyone;
    /// refuse the connection if not.
    pub fn sync_compatible(&self, version: &[u8]) -> bool {
        self.crdt
            .shares_seed(version, self.lineage.0, self.lineage.1)
    }

    /// What this document has: an encoded version vector.
    pub fn sync_version(&mut self) -> Vec<u8> {
        self.crdt.version_vector()
    }

    /// Everything a peer that has `version` lacks, as one update.
    pub fn sync_updates_since(&mut self, version: &[u8]) -> Result<Vec<u8>, String> {
        self.crdt.updates_since_vv(version)
    }

    /// Bring in a remote update and derive what changed, as an undo does:
    /// the top-level blocks the events name are read again and only the run
    /// that differs is converted and laid out again (page setup, headers and
    /// notes included). The caret keeps its place in the text (by cursor).
    ///
    /// Does nothing (and doesn't count as an edit) when the update holds
    /// nothing new. Changes that wait for others not yet seen are held by
    /// Loro and come in with them.
    pub fn sync_import(&mut self, bytes: &[u8]) -> Result<Outcome, String> {
        // A typing burst in progress ends here: a step must hold only my
        // own edits (its versions are what a persisted undo goes back to).
        self.end_group();
        let caret_cursor = self.cursor_of(self.caret);
        let got = self.crdt.import_update(bytes)?;
        if !got.changed {
            return Ok(Outcome {
                ok: true,
                pages: self.pages().pages.len(),
                caret: self.caret,
                pending: got.pending,
                ..Outcome::default()
            });
        }
        let (hint, structural) = self.sync_with_kind();
        let caret = caret_cursor
            .and_then(|c| self.cursor_pos(&c))
            .unwrap_or(self.caret);
        // The document now differs from the file, so it counts as edited
        // (`finish` says so), whoever made the change.
        let mut out = self.finish(hint, structural, caret);
        out.pending = got.pending;
        Ok(out)
    }

    /// [`Editor::sync_import`] for several updates that arrived together
    /// (a browser frame's worth), one outcome for the view: the pages any of
    /// them changed, structural if any was. They are taken in one at a time:
    /// Loro's `import_batch` empties the undo stack, and each is as cheap as a
    /// local edit of the same size.
    ///
    /// When one is damaged the ones before it stay applied: the outcome still
    /// carries what they changed (so the view can draw it), but is not `ok`,
    /// says why in `error`, and `applied` counts the updates that went in.
    /// The ones after the bad one are not tried: they may depend on it.
    pub fn sync_import_batch(&mut self, updates: &[Vec<u8>]) -> Outcome {
        let mut all = Outcome {
            ok: true,
            applied: Some(0),
            ..Outcome::default()
        };
        let mut any = false;
        for u in updates {
            match self.sync_import(u) {
                Ok(o) => {
                    any = true;
                    all.pages = o.pages;
                    all.caret = o.caret;
                    all.structural |= o.structural;
                    all.pending |= o.pending;
                    all.dirty.extend(o.dirty);
                    all.applied = Some(all.applied.unwrap_or(0) + 1);
                }
                Err(e) => {
                    all.ok = false;
                    all.error = Some(e);
                    break;
                }
            }
        }
        if !any {
            all.pages = self.pages().pages.len();
            all.caret = self.caret;
        }
        all.dirty.sort_unstable();
        all.dirty.dedup();
        all
    }

    /// A stable cursor for a caret position: it follows the text when
    /// others edit around it.
    pub fn cursor_of(&self, at: Pos) -> Option<Vec<u8>> {
        let (pid, map) = self.input.para_at_flat(at.0).map(|p| (&p.id, &p.map))?;
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        self.crdt.cursor_for(pid, pos)
    }

    /// Where a cursor (see [`Editor::cursor_of`]) points to now, or none if
    /// its paragraph is gone.
    pub fn cursor_pos(&self, cursor: &[u8]) -> Option<Pos> {
        let (pid, pos) = self.crdt.locate(cursor)?;
        let flat = self.input.all_paras().iter().position(|p| p.id == pid)?;
        Some((flat, self.map(flat).to_offset(pos)))
    }

    /// The document's version, encoded (Loro frontiers): what a saved
    /// version of the document is named by.
    pub fn sync_frontiers(&mut self) -> Vec<u8> {
        self.crdt.frontiers()
    }
}
