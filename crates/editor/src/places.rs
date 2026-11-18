// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where paragraphs sit in the document's structure, found once per
//! rebuild: which table cells hold a value, which list item a paragraph
//! starts. Edits that depend on the structure (Enter in a list, typing in
//! a number cell) look here instead of walking the CRDT.

use std::collections::HashMap;

use skriv_crdt::logical::{LDoc, LNode, Para, Props, Run};

/// A paragraph that is the first in a list item.
#[derive(Clone, Debug)]
pub struct Item {
    pub item: String,
    pub props: Props,
    /// The list the item is in.
    pub list: String,
    /// Paragraphs in the item.
    pub paras: usize,
    /// The item's other children, after its first paragraph (a nested
    /// list, more paragraphs), in order.
    pub rest: Vec<String>,
    /// A list header (`text:list-header`): in the list, without a label.
    pub header: bool,
}

/// A table cell by position in its table (row and column index).
#[derive(Clone, Debug)]
pub struct CellRef {
    pub table: String,
    pub row: usize,
    pub col: usize,
}

/// A list: its items (and headers) in order, and the item it is nested
/// in, if any.
#[derive(Clone, Debug, Default)]
pub struct List {
    pub props: Props,
    pub items: Vec<String>,
    pub parent_item: Option<String>,
}

#[derive(Default)]
pub struct Places {
    /// Paragraph ID → its table cell, for cells holding a number, currency
    /// or date (`office:value-type`).
    pub valued: HashMap<String, String>,
    /// Paragraph ID → its list item, for the first paragraph of each item.
    pub items: HashMap<String, Item>,
    /// Paragraph ID → the container (list item, section) holding it.
    pub parent: HashMap<String, String>,
    /// List ID → its items.
    pub lists: HashMap<String, List>,
    /// Item ID → its first paragraph's ID.
    pub item_para: HashMap<String, String>,
    /// Paragraph ID → the table cell holding it: table, row and column IDs.
    pub cells: HashMap<String, CellRef>,
}

impl Places {
    pub fn of(l: &LDoc) -> Places {
        let mut p = Places::default();
        p.walk(&l.body, None, None, None);
        p
    }

    fn walk(
        &mut self,
        nodes: &[LNode],
        parent: Option<&str>,
        list: Option<&str>,
        item: Option<&str>,
    ) {
        for n in nodes {
            match n {
                LNode::Para(para) => {
                    if let Some(c) = parent {
                        self.parent.insert(para.id.clone(), c.to_owned());
                    }
                }
                LNode::Container {
                    id,
                    kind,
                    props,
                    children,
                } => {
                    if kind == "list" {
                        self.lists.insert(
                            id.clone(),
                            List {
                                props: props.clone(),
                                items: children
                                    .iter()
                                    .filter(|c| {
                                        matches!(c, LNode::Container { kind, .. } if kind == "item" || kind == "header")
                                    })
                                    .map(|c| c.id().to_owned())
                                    .collect(),
                                parent_item: item.map(str::to_owned),
                            },
                        );
                    }
                    if kind == "item" || kind == "header" {
                        let paras = children
                            .iter()
                            .filter(|c| matches!(c, LNode::Para(_)))
                            .count();
                        if let (Some(LNode::Para(first)), Some(list)) = (children.first(), list) {
                            self.item_para.insert(id.clone(), first.id.clone());
                            self.items.insert(
                                first.id.clone(),
                                Item {
                                    item: id.clone(),
                                    props: props.clone(),
                                    list: list.to_owned(),
                                    paras,
                                    rest: children[1..].iter().map(|c| c.id().to_owned()).collect(),
                                    header: kind == "header",
                                },
                            );
                        }
                    }
                    let list = if kind == "list" {
                        Some(id.as_str())
                    } else {
                        list
                    };
                    let item = if kind == "item" || kind == "header" {
                        Some(id.as_str())
                    } else {
                        item
                    };
                    self.walk(children, Some(id), list, item);
                }
                LNode::Table(t) => {
                    for (ri, row) in t.cells.iter().enumerate() {
                        for (ci, c) in row.iter().enumerate() {
                            for b in &c.blocks {
                                if let LNode::Para(p) = b {
                                    self.cells.insert(
                                        p.id.clone(),
                                        CellRef {
                                            table: t.id.clone(),
                                            row: ri,
                                            col: ci,
                                        },
                                    );
                                }
                            }
                        }
                    }
                    for c in t.cells.iter().flatten() {
                        if c.props
                            .get("office:value-type")
                            .is_some_and(|v| v != "string")
                        {
                            for b in &c.blocks {
                                if let LNode::Para(p) = b {
                                    self.valued.insert(p.id.clone(), c.id.clone());
                                }
                            }
                        }
                        self.walk(&c.blocks, Some(&c.id), None, None);
                    }
                }
                LNode::Embed { .. } => {}
            }
        }
    }
}

/// The runs of `p` from CRDT position `from` on (marks kept).
pub fn tail(p: &Para, from: usize) -> Vec<Run> {
    let mut out = Vec::new();
    let mut at = 0;
    for r in &p.runs {
        let n = r.text.chars().count();
        if at + n > from {
            let skip = from.saturating_sub(at);
            out.push(Run {
                text: r.text.chars().skip(skip).collect(),
                marks: r.marks.clone(),
            });
        }
        at += n;
    }
    out
}

/// A paragraph's own properties for a copy of it: no source ID.
pub fn copy_props(p: &Props) -> Props {
    p.iter()
        .filter(|(k, _)| *k != "xml:id" && *k != "text:id")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}
