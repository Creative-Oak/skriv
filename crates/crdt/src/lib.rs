// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The skriv document model in Loro.
//!
//! [`loro_flow_backend::LoroFlowDocument`] stores sections, lists, tables
//! and cells in a movable tree and each run of paragraphs in one rich text
//! with block markers. [`codec`] maps `skriv-model` to and from the logical
//! representation ([`logical::LDoc`]).

pub mod codec;
pub mod logical;
pub mod loro_flow_backend;
#[cfg(any(test, feature = "test-support"))]
pub mod workload;

use logical::{LCell, LNode, Para, Props};

/// A peer (replica) identity.
pub type Peer = u64;

/// An empty cell styled like `like`: same cell style, one empty paragraph in
/// the same paragraph style. Merged-cell properties are not copied.
pub fn new_cell(id: &str, like: Option<&LCell>) -> LCell {
    let mut props = Props::new();
    let mut pprops = Props::new();
    if let Some(n) = like {
        for k in ["table:style-name", "office:value-type", "@order"] {
            if let Some(v) = n.props.get(k) {
                props.insert(k.into(), v.clone());
            }
        }
        if let Some(LNode::Para(p)) = n.blocks.first() {
            for (k, v) in &p.props {
                if k == "text:style-name" || k == "@style" || k.starts_with('Δ') {
                    pprops.insert(k.clone(), v.clone());
                }
            }
        }
    }
    LCell {
        id: id.to_owned(),
        props,
        blocks: vec![LNode::Para(Para {
            id: format!("{id}|p"),
            props: pprops,
            runs: Vec::new(),
        })],
    }
}
