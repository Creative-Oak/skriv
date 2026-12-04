// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a second peer needs of the hybrid backend: version vectors, updates
//! since a version, importing a remote update, local updates as they are
//! committed, stable cursors for carets, and going back to a version.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use loro::cursor::{Cursor, Side};
use loro::{ContainerTrait, ExportMode, Frontiers, Subscription, TreeID, VersionVector};

use super::{LoroFlowDocument, get_text};
use crate::CrdtDoc;

/// What importing a remote update did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Imported {
    /// The document's version changed: there was something new.
    pub changed: bool,
    /// Some of it waits for changes that haven't arrived yet.
    pub pending: bool,
}

/// Local commits, as updates, in order.
pub type LocalLog = Arc<Mutex<Vec<Vec<u8>>>>;

impl LoroFlowDocument {
    /// This peer's id.
    pub fn peer_id(&self) -> u64 {
        self.doc.peer_id()
    }

    /// Give the document a peer id of its own from now on. The ops made so
    /// far keep the old one (the seed every peer opening the same file makes
    /// alike is made under a fixed peer, so peers share it).
    pub fn set_peer(&mut self, peer: u64) {
        self.doc.commit();
        self.doc.set_peer_id(peer).expect("peer id");
    }

    /// How many ops `peer` has made in this document (the seed, for the
    /// seed peer, right after the document was made).
    pub fn seed_end(&mut self, peer: u64) -> i32 {
        self.doc.commit();
        self.doc.oplog_vv().get(&peer).copied().unwrap_or(0)
    }

    /// Whether a peer with this version (encoded) shares this document's
    /// seed: it has nothing yet, or has at least the `seed_end` ops of the
    /// `lineage` peer. A peer that grew from another file (or another save
    /// of it) has not, and merging with it would put the text in twice.
    pub fn shares_seed(&self, version: &[u8], lineage: u64, seed_end: i32) -> bool {
        let Ok(vv) = VersionVector::decode(version) else {
            return false;
        };
        vv.is_empty() || vv.get(&lineage).copied().unwrap_or(0) >= seed_end
    }

    /// What this document has, as an encoded version vector.
    pub fn version_vector(&mut self) -> Vec<u8> {
        self.doc.commit();
        self.doc.oplog_vv().encode()
    }

    /// Everything a peer at `vv` (an encoded version vector) lacks.
    pub fn updates_since_vv(&mut self, vv: &[u8]) -> Result<Vec<u8>, String> {
        self.doc.commit();
        let vv = VersionVector::decode(vv).map_err(|e| format!("version vector: {e}"))?;
        self.doc
            .export(ExportMode::updates(&vv))
            .map_err(|e| e.to_string())
    }

    /// Bring in a remote update (or a snapshot). The tree and text events it
    /// causes are recorded like any other (see `take_touched`); call
    /// `refresh` afterwards.
    pub fn import_update(&mut self, bytes: &[u8]) -> Result<Imported, String> {
        self.doc.commit();
        let before = self.doc.oplog_vv();
        let status = self.doc.import(bytes).map_err(|e| e.to_string())?;
        Ok(Imported {
            changed: self.doc.oplog_vv() != before,
            pending: status.pending.is_some(),
        })
    }

    /// Record every local commit's update into `log`, until the returned
    /// subscription is dropped.
    pub fn record_local(&self, log: LocalLog) -> Subscription {
        self.doc.subscribe_local_update(Box::new(move |bytes| {
            log.lock().unwrap().push(bytes.clone());
            true
        }))
    }

    /// The document's version (frontiers), encoded.
    pub fn frontiers(&mut self) -> Vec<u8> {
        self.doc.commit();
        self.doc.state_frontiers().encode()
    }

    /// Put the document back as it was at `frontiers`, as a new change on
    /// top of the history (Loro's `revert_to`). The commit carries `origin`
    /// (an undo manager can be told to leave commits of an origin alone).
    pub fn revert_to(&mut self, frontiers: &[u8], origin: &str) -> Result<(), String> {
        self.doc.commit();
        let f = Frontiers::decode(frontiers).map_err(|e| e.to_string())?;
        self.doc.set_next_commit_origin(origin);
        self.doc.revert_to(&f).map_err(|e| e.to_string())?;
        self.doc.commit();
        self.refresh();
        Ok(())
    }

    /// Whether the document at `a` and at `b` holds the same content (what
    /// the codec reads from it: text, formatting, structure, styles).
    pub fn same_at(&mut self, a: &[u8], b: &[u8]) -> bool {
        if a == b {
            return true;
        }
        self.doc.commit();
        let (Ok(a), Ok(b)) = (Frontiers::decode(a), Frontiers::decode(b)) else {
            return false;
        };
        let (Ok(da), Ok(db)) = (self.doc.fork_at(&a), self.doc.fork_at(&b)) else {
            return false;
        };
        let read = |d| Self::from_loro(d, 1).read();
        read(da) == read(db)
    }

    /// A stable cursor (encoded) for the position `pos` of paragraph `pid`.
    pub fn cursor_for(&self, pid: &str, pos: usize) -> Option<Vec<u8>> {
        let (_, t, m, len) = self.extent(pid)?;
        // Between two characters, the caret belongs to the one before it:
        // typing by someone else after it leaves the caret where it is.
        let at = m + 1 + pos.min(len);
        t.get_cursor(at, Side::Left).map(|c| c.encode())
    }

    /// The paragraph and position in it that an encoded cursor points to now.
    pub fn locate(&self, bytes: &[u8]) -> Option<(String, usize)> {
        let c = Cursor::decode(bytes).ok()?;
        let q = self.doc.get_cursor_pos(&c).ok()?;
        let at = q.current.pos;
        let container = c.container.clone();
        // The paragraph whose marker is the last before `at`, in the flow
        // that text is.
        let mut best: Option<(usize, String)> = None;
        let paras: Vec<(String, TreeID, Cursor)> = self
            .paras
            .borrow()
            .iter()
            .map(|(pid, (flow, cur, _))| (pid.clone(), *flow, cur.clone()))
            .collect();
        let mut flows: HashMap<TreeID, bool> = HashMap::new();
        for (pid, flow, cur) in paras {
            let is = *flows.entry(flow).or_insert_with(|| {
                self.alive(flow)
                    && get_text(&self.meta(flow), "t").is_some_and(|t| t.id() == container)
            });
            if !is {
                continue;
            }
            let Ok(p) = self.doc.get_cursor_pos(&cur) else {
                continue;
            };
            let m = p.current.pos;
            if m < at && best.as_ref().is_none_or(|(b, _)| m > *b) {
                best = Some((m, pid));
            }
        }
        let (m, pid) = best?;
        let (_, _, m2, len) = self.extent(&pid)?;
        if m2 != m {
            return None;
        }
        Some((pid, (at - m - 1).min(len)))
    }
}
