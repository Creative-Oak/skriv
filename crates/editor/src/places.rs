// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where paragraphs sit in the document's structure, found once per
//! rebuild: which table cells hold a value, which list item a paragraph
//! starts. Edits that depend on the structure (Enter in a list, typing in
//! a number cell) look here instead of walking the CRDT.

use std::collections::HashMap;

#[cfg(debug_assertions)]
use skriv_crdt::logical::LDoc;
use skriv_crdt::logical::{LNode, Para, Props, Run};

/// A paragraph that is the first in a list item.
#[derive(Clone, Debug, PartialEq)]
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
#[derive(Clone, Debug, PartialEq)]
pub struct CellRef {
    pub table: String,
    pub row: usize,
    pub col: usize,
}

/// A list: its items (and headers) in order, and the item it is nested
/// in, if any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    pub props: Props,
    pub items: Vec<String>,
    pub parent_item: Option<String>,
}

/// One entry of [`Places`], to take it out again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Valued(String),
    Item(String),
    Parent(String),
    List(String),
    ItemPara(String),
    Cell(String),
}

#[derive(Default, Debug, PartialEq)]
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
    /// What the current [`Places::add`] put in.
    journal: Vec<Key>,
}

impl Places {
    #[cfg(debug_assertions)]
    pub fn of(l: &LDoc) -> Places {
        let mut p = Places::default();
        let body: Vec<LNode> = l
            .body
            .iter()
            .filter(|n| {
                !matches!(n, LNode::Container { kind, .. } if kind == skriv_crdt::codec::NOTES_KIND || kind == skriv_crdt::codec::MASTERS_KIND)
            })
            .cloned()
            .collect();
        p.walk(&body, None, None, None);
        p.journal.clear();
        p
    }

    /// Add one top-level node; returns what it put in, for [`Places::remove`].
    pub fn add(&mut self, n: &LNode) -> Vec<Key> {
        self.journal.clear();
        self.walk(std::slice::from_ref(n), None, None, None);
        std::mem::take(&mut self.journal)
    }

    /// Take out what [`Places::add`] put in.
    pub fn remove(&mut self, keys: &[Key]) {
        for k in keys {
            match k {
                Key::Valued(i) => self.valued.remove(i).is_some(),
                Key::Item(i) => self.items.remove(i).is_some(),
                Key::Parent(i) => self.parent.remove(i).is_some(),
                Key::List(i) => self.lists.remove(i).is_some(),
                Key::ItemPara(i) => self.item_para.remove(i).is_some(),
                Key::Cell(i) => self.cells.remove(i).is_some(),
            };
        }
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
                        self.journal.push(Key::Parent(para.id.clone()));
                    }
                }
                LNode::Container {
                    id,
                    kind,
                    props,
                    children,
                } => {
                    if kind == "list" {
                        self.journal.push(Key::List(id.clone()));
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
                            self.journal.push(Key::ItemPara(id.clone()));
                            self.journal.push(Key::Item(first.id.clone()));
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
                                    self.journal.push(Key::Cell(p.id.clone()));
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
                                    self.journal.push(Key::Valued(p.id.clone()));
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
