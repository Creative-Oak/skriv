// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Snapshots, source hashes, node renames and peer lineage.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use skriv_model::NodeId;

use crate::{Editor, pictures};

/// What a snapshot keeps besides the Loro state: the undo steps and the
/// document's lineage.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Kept {
    pub(crate) undo: Vec<(Vec<u8>, Vec<u8>)>,
    pub(crate) lineage: (u64, i32),
}

/// How many undo steps a snapshot keeps.
pub(crate) const KEPT_STEPS: usize = 100;

/// Snapshot formats: `SKS1` (magic, source hash, Loro state), `SKS2`,
/// which adds the renames of a file saved and made the baseline (a length
/// and JSON) before the Loro state, and `SKS3`, which adds the pictures put
/// in since the file was opened (a count, then for each a name, media type
/// and bytes, each with its length) between the renames and the Loro state.
/// `SKS4` adds the undo steps (a length and JSON: pairs of encoded Loro
/// frontiers) between the pictures and the Loro state.
const SNAP_MAGIC: &[u8; 4] = b"SKS4";
const SNAP_MAGIC_V3: &[u8; 4] = b"SKS3";
const SNAP_MAGIC_V2: &[u8; 4] = b"SKS2";
const SNAP_MAGIC_V1: &[u8; 4] = b"SKS1";
/// Magic plus the 8-byte source hash.
const SNAP_HEAD: usize = 12;

/// How documents are seeded: bump it whenever a build seeds the same file
/// differently (`from_model`, the CRDT projection, the Loro layout of the
/// seed), and update the pinned digest in `tests/collab.rs`. It is mixed into
/// the seed peer, so such a build gets another lineage and
/// [`Editor::sync_compatible`] refuses to merge with the old one. Without
/// it two builds would make ops with the same (peer, counter) IDs and
/// different content, which Loro takes for the same op.
pub const SEED_FORMAT: u32 = 4;

/// FNV-1a over the source parts (a stable hash: snapshots outlive builds).
pub(crate) fn source_hash(odt: &skriv_odf::Odt) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut eat = |b: &[u8]| {
        for &x in b {
            h ^= u64::from(x);
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    for part in [
        skriv_model::PartKind::Content,
        skriv_model::PartKind::Styles,
        skriv_model::PartKind::Meta,
    ] {
        match odt.source(part) {
            Some(t) => {
                eat(&[1]);
                eat(&(t.len() as u64).to_le_bytes());
                eat(t.as_bytes());
            }
            None => eat(&[0]),
        }
    }
    h
}

/// What a snapshot holds besides the Loro state.
pub(crate) struct Unwrapped<'a> {
    pub(crate) loro: &'a [u8],
    pub(crate) renames: BTreeMap<String, String>,
    pub(crate) pictures: Vec<(String, Vec<u8>, &'static str)>,
    pub(crate) undo: Vec<(Vec<u8>, Vec<u8>)>,
    pub(crate) lineage: Option<(u64, i32)>,
}

/// A snapshot taken apart.
pub(crate) fn unwrap_snapshot(snap: &[u8], want: u64) -> Result<Unwrapped<'_>, String> {
    let bad = || "this is not a skriv snapshot".to_owned();
    let magic = snap.get(..4).ok_or_else(bad)?;
    let (v1, v2) = (magic == SNAP_MAGIC_V1, magic == SNAP_MAGIC_V2);
    let v3 = magic == SNAP_MAGIC_V3;
    if snap.len() < SNAP_HEAD || (!v1 && !v2 && !v3 && magic != SNAP_MAGIC) {
        return Err(bad());
    }
    let got = u64::from_le_bytes(snap[4..SNAP_HEAD].try_into().expect("8 bytes"));
    if got != want {
        return Err("this snapshot belongs to another file".into());
    }
    let mut rest = &snap[SNAP_HEAD..];
    let mut out = Unwrapped {
        loro: rest,
        renames: BTreeMap::new(),
        pictures: Vec::new(),
        undo: Vec::new(),
        lineage: None,
    };
    if v1 {
        return Ok(out);
    }
    fn take<'a>(rest: &mut &'a [u8], bad: &dyn Fn() -> String) -> Result<&'a [u8], String> {
        let n = rest
            .get(..4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")) as usize)
            .ok_or_else(bad)?;
        // `n` comes from the file: no wrapping on a 32-bit target.
        let end = n.checked_add(4).ok_or_else(bad)?;
        let body = rest.get(4..end).ok_or_else(bad)?;
        *rest = &rest[end..];
        Ok(body)
    }
    out.renames = serde_json::from_slice(take(&mut rest, &bad)?).map_err(|_| bad())?;
    if !v2 {
        let n = rest
            .get(..4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")) as usize)
            .ok_or_else(bad)?;
        rest = &rest[4..];
        for _ in 0..n {
            let name = String::from_utf8(take(&mut rest, &bad)?.to_vec()).map_err(|_| bad())?;
            let mime = take(&mut rest, &bad)?;
            let mime = pictures::mime_of(mime).ok_or_else(bad)?;
            let bytes = take(&mut rest, &bad)?.to_vec();
            out.pictures.push((name, bytes, mime));
        }
    }
    if !v2 && !v3 {
        let kept: Kept = serde_json::from_slice(take(&mut rest, &bad)?).map_err(|_| bad())?;
        out.undo = kept.undo;
        out.lineage = Some((kept.lineage.0, kept.lineage.1));
    }
    out.loro = rest;
    Ok(out)
}

/// Every node's ID in document order (body, styles, meta).
pub(crate) fn node_ids(doc: &skriv_model::Document) -> Vec<String> {
    let mut ids = Vec::new();
    skriv_model::for_each_node_mut(&mut doc.clone(), &mut |_, m| ids.push(m.id.0.clone()));
    ids
}

/// Give nodes the IDs `renames` names (by the ID each has now).
pub(crate) fn rename_nodes(doc: &mut skriv_model::Document, renames: &BTreeMap<String, String>) {
    if renames.is_empty() {
        return;
    }
    skriv_model::for_each_node_mut(doc, &mut |_, m| {
        if let Some(n) = renames.get(&m.id.0) {
            m.id = NodeId(n.clone());
        }
    });
}

/// The peer that makes the document from a file: the same for everyone who
/// opens the same file with a build that seeds alike, and another for any
/// other file or seed format, so seeds that differ never share an op ID.
pub(crate) fn seed_peer(source_hash: u64) -> u64 {
    // FNV-1a over (format, source hash), then a splitmix64 finish so every
    // input bit reaches the 63 bits that are kept. Stable: lineages outlive
    // builds (snapshots keep theirs).
    let mut h: u64 = 0xcbf29ce484222325;
    for x in SEED_FORMAT
        .to_le_bytes()
        .into_iter()
        .chain(source_hash.to_le_bytes())
    {
        h ^= u64::from(x);
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58476d1ce4e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d049bb133111eb);
    h ^= h >> 31;
    (h & (u64::MAX >> 1)).max(1)
}

/// The seed peer before `SEED_FORMAT` existed (format 0): the file's hash
/// alone. A snapshot that does not name its lineage (`SKS1` to `SKS3`) was
/// seeded under it, and keeps it.
pub(crate) fn legacy_seed_peer(source_hash: u64) -> u64 {
    (source_hash & (u64::MAX >> 1)).max(1)
}

pub(crate) fn fresh_peer() -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    NodeId::mint().0.hash(&mut h);
    // Loro reserves u64::MAX.
    h.finish() & (u64::MAX >> 1)
}

impl Editor {
    /// The document's full state (the CRDT, history included), for
    /// [`Editor::open_with`]. It is tied to the ODT this editor was opened
    /// from (its source parts, by hash), and is only meaningful with it.
    /// Taking one commits any open transaction; it does not touch the undo
    /// stack or the saved/edited flag.
    pub fn snapshot(&mut self) -> Vec<u8> {
        let body = self.crdt.save();
        let renames = serde_json::to_vec(&self.renames).unwrap_or_default();
        // Pictures are in the Loro state (see `pictures.rs`); the section
        // `SKS3` kept them in stays, empty, so older readers parse it.
        let mut out = Vec::with_capacity(body.len() + renames.len() + SNAP_HEAD + 8);
        out.extend_from_slice(SNAP_MAGIC);
        out.extend_from_slice(&self.source_hash.to_le_bytes());
        out.extend_from_slice(&(renames.len() as u32).to_le_bytes());
        out.extend_from_slice(&renames);
        out.extend_from_slice(&0u32.to_le_bytes());
        // A step still open (typing goes on) is kept as far as it has got.
        let now = self.crdt.frontiers();
        let mut steps: Vec<(Vec<u8>, Vec<u8>)> = self
            .legacy
            .iter()
            .chain(self.marks.iter())
            .map(|m| {
                let after = if m.after.is_empty() { &now } else { &m.after };
                (m.before.clone(), after.clone())
            })
            .collect();
        steps.drain(..steps.len().saturating_sub(KEPT_STEPS));
        let kept = Kept {
            undo: steps,
            lineage: self.lineage,
        };
        let undo = serde_json::to_vec(&kept).unwrap_or_default();
        out.extend_from_slice(&(undo.len() as u32).to_le_bytes());
        out.extend_from_slice(&undo);
        out.extend_from_slice(&body);
        out
    }
}
