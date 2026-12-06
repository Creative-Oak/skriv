// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Lists: making paragraphs a bulleted or numbered list, taking them out
//! again, and moving items a level in or out (Tab, Shift+Tab).
//!
//! ODF lists are trees (`text:list` > `text:list-item` > paragraphs and
//! nested lists), and so are the CRDT's. The operations here move nodes in
//! that tree, as LibreOffice's own edits would leave the file:
//!
//! - making a list wraps the paragraphs in a new list, with a list style of
//!   the right kind from the document (or a new automatic one);
//! - taking items out moves them before or after the list, or, from the
//!   middle of a list, makes them list headers (in the list, unnumbered);
//! - Tab moves an item into a list nested in the item before it;
//!   Shift+Tab moves it out after the item it was nested in.

use serde::Serialize;
use skriv_crdt::CrdtDoc;
use skriv_crdt::codec;
use skriv_crdt::logical::{LNode, Para, Props};
use skriv_model::{
    Attrs, ListLevel, ListLevelChild, ListLevelKind, ListStyle, NodeId, NodeMeta, PropertySet,
    Slot, StyleChild, StyleEntry, Styles,
};

use crate::{Editor, Kind, LOCKED, Outcome, places};

/// Bullets or numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ListKind {
    Bullet,
    Number,
}

impl ListKind {
    fn level_kind(self) -> ListLevelKind {
        match self {
            ListKind::Bullet => ListLevelKind::Bullet,
            ListKind::Number => ListLevelKind::Number,
        }
    }
}

/// The kind of list style `name` is (its first level).
pub(crate) fn kind_of(styles: &Styles, name: &str) -> Option<ListKind> {
    let ls = styles.list_style(name)?;
    match ls.level(1)?.kind {
        ListLevelKind::Bullet => Some(ListKind::Bullet),
        ListLevelKind::Number => Some(ListKind::Number),
        _ => None,
    }
}

/// A list style like LibreOffice's defaults: ten levels, each 0.635 cm
/// further in, labels in the indent.
fn new_list_style(name: &str, kind: ListKind) -> ListStyle {
    let mut attrs = Attrs::default();
    attrs.set("style:name", name);
    let levels = (1..=10)
        .map(|lvl| {
            let mut a = Attrs::default();
            a.set("text:level", lvl.to_string());
            match kind {
                ListKind::Bullet => {
                    a.set("text:style-name", "Bullet_20_Symbols");
                    a.set("text:bullet-char", "•");
                }
                ListKind::Number => {
                    a.set("style:num-suffix", ".");
                    a.set("style:num-format", "1");
                }
            }
            let mut props = Attrs::default();
            props.set("text:list-level-position-and-space-mode", "label-alignment");
            let at = 0.635 * f32::from(lvl as u8 + 1);
            let label = format!(
                r#"<style:list-level-label-alignment text:label-followed-by="listtab" text:list-tab-stop-position="{at:.3}cm" fo:text-indent="-0.635cm" fo:margin-left="{at:.3}cm"/>"#
            );
            ListLevelChild::Level(ListLevel {
                meta: NodeMeta::new(),
                kind: kind.level_kind(),
                attrs: a,
                children: vec![StyleChild::Props(PropertySet {
                    meta: NodeMeta::new(),
                    name: "style:list-level-properties".into(),
                    attrs: props,
                    children: vec![Slot::odf(
                        Some("style:list-level-label-alignment"),
                        label,
                    )],
                })],
            })
        })
        .collect();
    ListStyle {
        meta: NodeMeta::new(),
        outline: false,
        attrs,
        levels,
    }
}

/// A copy of a paragraph under a new ID (the original is deleted).
fn copy_para(p: &Para) -> Para {
    Para {
        id: NodeId::mint().0,
        props: places::copy_props(&p.props),
        runs: p.runs.clone(),
    }
}

pub(crate) fn container(kind: &str, props: Props, children: Vec<LNode>) -> LNode {
    LNode::Container {
        id: NodeId::mint().0,
        kind: kind.into(),
        props,
        children,
    }
}

impl Editor {
    /// The list style of `kind` to use for a new list: one the document's
    /// lists already use, or any of that kind, or a new automatic one.
    pub(crate) fn list_style(&mut self, kind: ListKind) -> String {
        let used = self
            .places
            .lists
            .values()
            .filter_map(|l| l.props.get("text:style-name"))
            .find(|n| kind_of(&self.styles, n) == Some(kind))
            .cloned();
        if let Some(n) = used {
            return n;
        }
        let any = self
            .styles
            .iter_all()
            .filter_map(|(_, e)| match e {
                StyleEntry::List(l) if !l.outline => l.name().map(str::to_owned),
                _ => None,
            })
            .find(|n| kind_of(&self.styles, n) == Some(kind));
        if let Some(n) = any {
            return n;
        }
        let name = (1..)
            .map(|i| format!("L{i}"))
            .find(|n| {
                self.styles.list_style(n).is_none() && self.styles.find("paragraph", n).is_none()
            })
            .expect("a free name");
        let entry = StyleEntry::List(new_list_style(&name, kind));
        let key = format!("auto:{:05}", 90_000 + self.styles.content_automatic.len());
        self.crdt.put_style(&key, &codec::style_json(&entry));
        self.styles.content_automatic.push(entry);
        self.styles_added = true;
        name
    }

    /// Make paragraphs `a` to `b` a list of `kind`; or, if they already
    /// are one of that kind, take them out of it. Lists of the other kind
    /// switch kind.
    pub fn toggle_list(&mut self, a: usize, b: usize, kind: ListKind, now: f64) -> Outcome {
        let (a, b) = (a.min(b), a.max(b));
        let ids: Vec<String> = (a..=b)
            .filter_map(|f| self.body_at(f).map(|(id, _)| id))
            .collect();
        if ids.is_empty() {
            return self.refuse(LOCKED);
        }
        if (a..=b).any(|f| self.place(f).is_some()) {
            return self.refuse("lists in tables can't be made here yet");
        }
        let in_list: Vec<&String> = ids
            .iter()
            .filter(|id| self.places.items.contains_key(*id))
            .collect();
        let same = !in_list.is_empty()
            && in_list.len() == ids.len()
            && in_list.iter().all(|id| {
                let it = &self.places.items[*id];
                !it.header
                    && self.places.lists.get(&it.list).and_then(|l| {
                        l.props
                            .get("text:style-name")
                            .and_then(|n| kind_of(&self.styles, n))
                    }) == Some(kind)
            });
        self.begin(Kind::Structure, (a, 0), now);
        let first_id = ids[0].clone();
        if same {
            self.unlist(&ids);
        } else if !in_list.is_empty() {
            // Some are in lists: give those lists this kind; put the rest
            // in a list of their own.
            let style = self.list_style(kind);
            let lists: Vec<String> = in_list
                .iter()
                .map(|id| self.places.items[*id].list.clone())
                .collect();
            for l in lists {
                self.crdt
                    .set_container_prop(&l, "text:style-name", Some(&style));
            }
            let rest: Vec<String> = ids
                .iter()
                .filter(|id| !self.places.items.contains_key(*id))
                .cloned()
                .collect();
            if !rest.is_empty() {
                self.wrap(&rest, kind);
            }
        } else {
            self.wrap(&ids, kind);
        }
        let hint = self.sync();
        // The caret stays on the first paragraph's text (it may have a new ID).
        let caret = self.flat_of_text(&first_id).unwrap_or(a);
        self.finish(hint, true, (caret, 0))
    }

    /// Paragraphs (not in lists, in one flow) become the items of a new list.
    fn wrap(&mut self, ids: &[String], kind: ListKind) {
        let style = self.list_style(kind);
        let mut items = Vec::new();
        let mut paras = Vec::new();
        for id in ids {
            if let Some(p) = self.crdt.para(id) {
                let copy = copy_para(&p);
                self.moved.insert(id.clone(), copy.id.clone());
                paras.push(copy.clone());
                items.push(container("item", Props::new(), vec![LNode::Para(copy)]));
            }
        }
        let mut props = Props::new();
        props.insert("text:style-name".into(), style);
        let list = container("list", props, items);
        if self.crdt.insert_before(&ids[0], &list) {
            for id in ids {
                self.crdt.delete_block(id);
            }
        }
    }

    /// Items (given by their first paragraphs) leave their lists.
    fn unlist(&mut self, ids: &[String]) {
        // Group by list, in document order.
        let mut by_list: Vec<(String, Vec<String>)> = Vec::new();
        for id in ids {
            let it = &self.places.items[id];
            match by_list.last_mut() {
                Some((l, v)) if *l == it.list => v.push(it.item.clone()),
                _ => by_list.push((it.list.clone(), vec![it.item.clone()])),
            }
        }
        for (list, items) in by_list {
            let Some(info) = self.places.lists.get(&list).cloned() else {
                continue;
            };
            let first = info.items.iter().position(|i| *i == items[0]);
            let last = info.items.iter().position(|i| Some(i) == items.last());
            let (Some(first), Some(last)) = (first, last) else {
                continue;
            };
            let nested = info.parent_item.is_some();
            let at_start = first == 0;
            let at_end = last + 1 == info.items.len();
            // The paragraphs of the items, as plain copies.
            let paras: Vec<Para> = items
                .iter()
                .filter_map(|i| self.places.item_para.get(i))
                .filter_map(|p| self.crdt.para(p))
                .collect();
            if nested || (!at_start && !at_end) {
                // From the middle: list headers, in the list, unnumbered.
                for (item, p) in items.iter().zip(&paras) {
                    let copy = copy_para(p);
                    self.moved.insert(p.id.clone(), copy.id.clone());
                    let header = container("header", Props::new(), vec![LNode::Para(copy)]);
                    if self.crdt.insert_after(item, &header) {
                        self.crdt.delete_block(item);
                    }
                }
                continue;
            }
            let copies: Vec<Para> = paras
                .iter()
                .map(|p| {
                    let c = copy_para(p);
                    self.moved.insert(p.id.clone(), c.id.clone());
                    c
                })
                .collect();
            if at_start && at_end {
                // The whole list.
                for c in &copies {
                    self.crdt.insert_before(&list, &LNode::Para(c.clone()));
                }
                self.crdt.delete_block(&list);
            } else if at_end {
                let mut after = list.clone();
                for c in &copies {
                    self.crdt.insert_after(&after, &LNode::Para(c.clone()));
                    after = c.id.clone();
                }
                for i in &items {
                    self.crdt.delete_block(i);
                }
            } else {
                for c in &copies {
                    self.crdt.insert_before(&list, &LNode::Para(c.clone()));
                }
                for i in &items {
                    self.crdt.delete_block(i);
                }
            }
            self.crdt.refresh();
        }
    }

    /// Tab (`deeper`) or Shift+Tab in list item paragraph `flat`: move the
    /// item a level in or out.
    pub fn indent(&mut self, flat: usize, deeper: bool, now: f64) -> Outcome {
        let Some((pid, _)) = self.body_at(flat) else {
            return self.refuse(LOCKED);
        };
        let Some(it) = self.places.items.get(&pid).cloned() else {
            return self.refuse("not in a list");
        };
        let Some(list) = self.places.lists.get(&it.list).cloned() else {
            return self.refuse("not in a list");
        };
        let index = list.items.iter().position(|i| *i == it.item).unwrap_or(0);
        if deeper {
            if index == 0 {
                return self.refuse("the first item can't go a level in");
            }
            let prev = list.items[index - 1].clone();
            // The list nested in the item before, if it ends with one.
            let nested = self
                .places
                .lists
                .iter()
                .filter(|(_, l)| l.parent_item.as_deref() == Some(prev.as_str()))
                .map(|(id, l)| (id.clone(), l.clone()))
                .next();
            self.begin(Kind::Structure, (flat, 0), now);
            match nested {
                Some((_, l)) if !l.items.is_empty() => {
                    let last = l.items.last().cloned().unwrap_or_default();
                    self.crdt.move_block_after(&it.item, &last);
                }
                _ => {
                    let last_child = self
                        .places
                        .items
                        .values()
                        .find(|i| i.item == prev)
                        .and_then(|i| i.rest.last().cloned())
                        .or_else(|| self.places.item_para.get(&prev).cloned());
                    let Some(last_child) = last_child else {
                        return self.refuse("the item before can't take a list");
                    };
                    let sub = container("list", Props::new(), Vec::new());
                    let sub_id = sub.id().to_owned();
                    self.crdt.insert_after(&last_child, &sub);
                    self.crdt.refresh();
                    self.crdt.move_first(Some(&sub_id), &it.item);
                }
            }
        } else {
            let Some(parent) = list.parent_item.clone() else {
                // Already at the top: out of the list.
                return self.toggle_list(
                    flat,
                    flat,
                    self.list_kind(flat).unwrap_or(ListKind::Bullet),
                    now,
                );
            };
            self.begin(Kind::Structure, (flat, 0), now);
            self.crdt.move_block_after(&it.item, &parent);
            // The items after it in the nested list stay after it: they
            // become its own nested list (as in LibreOffice).
            let following = list.items[index + 1..].to_vec();
            if !following.is_empty() {
                let last_child = it.rest.last().cloned().unwrap_or_else(|| pid.clone());
                let sub = container("list", Props::new(), Vec::new());
                let sub_id = sub.id().to_owned();
                self.crdt.insert_after(&last_child, &sub);
                self.crdt.refresh();
                let mut after: Option<String> = None;
                for f in &following {
                    match &after {
                        None => self.crdt.move_first(Some(&sub_id), f),
                        Some(a) => self.crdt.move_block_after(f, a),
                    };
                    after = Some(f.clone());
                }
            }
            if index == 0 {
                // Nothing left in the nested list.
                self.crdt.delete_block(&it.list);
            }
        }
        let hint = self.sync();
        let caret = self.flat_of_text(&pid).unwrap_or(flat);
        self.finish(hint, true, (caret, 0))
    }

    /// The kind of list paragraph `flat` is an item of.
    pub fn list_kind(&self, flat: usize) -> Option<ListKind> {
        let (id, _) = self.body_at(flat)?;
        let it = self.places.items.get(&id)?;
        if it.header {
            return None;
        }
        let l = self.places.lists.get(&it.list)?;
        // A nested list without its own style takes the outer one's.
        let mut style = l.props.get("text:style-name").cloned();
        let mut parent = l.parent_item.clone();
        while style.is_none() {
            let p = parent?;
            let outer = self
                .places
                .items
                .values()
                .find(|i| i.item == p)
                .and_then(|i| self.places.lists.get(&i.list))?;
            style = outer.props.get("text:style-name").cloned();
            parent = outer.parent_item.clone();
        }
        kind_of(&self.styles, &style?)
    }

    /// How many lists paragraph `flat`'s list is nested in: 0 for a top
    /// level item, 1 for an item of a list in an item, and so on.
    pub fn list_level(&self, flat: usize) -> Option<usize> {
        self.list_kind(flat)?;
        let (id, _) = self.body_at(flat)?;
        let mut parent = self
            .places
            .lists
            .get(&self.places.items.get(&id)?.list)?
            .parent_item
            .clone();
        let mut level = 0;
        while let Some(p) = parent {
            level += 1;
            parent = self
                .places
                .items
                .values()
                .find(|i| i.item == p)
                .and_then(|i| self.places.lists.get(&i.list))
                .and_then(|l| l.parent_item.clone());
        }
        Some(level)
    }

    /// Where the text of paragraph `id` is now (it may have moved to a copy).
    pub(crate) fn flat_of_text(&self, id: &str) -> Option<usize> {
        let mut id = id.to_owned();
        while let Some(next) = self.moved.get(&id) {
            id = next.clone();
        }
        self.input.paras().iter().position(|p| p.id == id)
    }
}
