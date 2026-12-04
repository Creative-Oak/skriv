// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Several people in one document, for the app: the sync calls of
//! `skriv_editor` (see its `collab` module). The app speaks the wire
//! protocol; this is only the Loro side of it.

use skriv_editor::Outcome;
use wasm_bindgen::prelude::*;

use crate::Session;

#[wasm_bindgen]
impl Session {
    /// This session's peer id, as a decimal string (it doesn't fit a number).
    pub fn sync_peer(&self) -> String {
        self.ed
            .as_ref()
            .map(|e| e.peer_id().to_string())
            .unwrap_or_default()
    }

    /// Start collecting local commits for [`Session::sync_take`].
    pub fn sync_start(&mut self) {
        if let Some(e) = &mut self.ed {
            e.sync_start();
        }
    }

    /// Stop collecting.
    pub fn sync_stop(&mut self) {
        if let Some(e) = &mut self.ed {
            e.sync_stop();
        }
    }

    /// Whether a peer with `version` grew from the same file: false means
    /// merging with it would put the text in twice, so don't.
    pub fn sync_compatible(&self, version: Vec<u8>) -> bool {
        self.ed.as_ref().is_some_and(|e| e.sync_compatible(&version))
    }

    /// What this document has: an encoded version vector, to send to a peer.
    pub fn sync_version(&mut self) -> Vec<u8> {
        self.ed
            .as_mut()
            .map(|e| e.sync_version())
            .unwrap_or_default()
    }

    /// Everything a peer with `version` lacks, as one update.
    pub fn sync_updates_since(&mut self, version: Vec<u8>) -> Result<Vec<u8>, JsError> {
        self.ed
            .as_mut()
            .ok_or_else(|| JsError::new("no document"))?
            .sync_updates_since(&version)
            .map_err(|e| JsError::new(&e))
    }

    /// The local commits since the last call, each as an update, framed: a
    /// 4-byte little-endian length, then the update, one after the other.
    /// Empty when there are none.
    pub fn sync_take(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(e) = &mut self.ed {
            for u in e.sync_take() {
                out.extend_from_slice(&(u.len() as u32).to_le_bytes());
                out.extend_from_slice(&u);
            }
        }
        out
    }

    /// Bring in a remote update; the outcome (JSON) is an edit's: what pages
    /// to draw again, whether paragraphs were added or removed (read the
    /// structure again), where this session's caret is now. `ok` is false
    /// with an `error` when the update was refused as damaged.
    pub fn sync_import(&mut self, update: Vec<u8>) -> String {
        match self.ed.as_mut() {
            Some(e) => match e.sync_import(&update) {
                Ok(o) => crate::json(&o),
                Err(error) => crate::json(&Outcome {
                    ok: false,
                    error: Some(error),
                    ..Outcome::default()
                }),
            },
            None => self.edit(|_| Outcome {
                ok: false,
                error: Some("no document".into()),
                ..Outcome::default()
            }),
        }
    }

    /// A stable cursor for the caret at `offset` of paragraph `flat`, or
    /// empty. It is what the service passes on as a person's place.
    pub fn sync_cursor(&self, flat: usize, offset: usize) -> Vec<u8> {
        self.ed
            .as_ref()
            .and_then(|e| e.cursor_of((flat, offset)))
            .unwrap_or_default()
    }

    /// Where a cursor points now: `[flat, offset]`, or empty when its
    /// paragraph is gone or the cursor is not one.
    pub fn sync_locate(&self, cursor: Vec<u8>) -> Vec<u32> {
        self.ed
            .as_ref()
            .and_then(|e| e.cursor_pos(&cursor))
            .map(|(f, o)| vec![f as u32, o as u32])
            .unwrap_or_default()
    }
}
