// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Loro, hybrid: a movable tree for structure, rich text for flow.
//!
//! - Sections, lists, list items, tables and cells are `LoroTree` nodes, so
//!   moving a section is one tree move.
//! - Each run of consecutive paragraphs under one parent is a single
//!   `flow` node holding one `LoroText`. A paragraph starts with a `\n`
//!   marker character carrying a `pid` mark (its ID) and one
//!   `para:<property>` mark per paragraph property, so properties merge per
//!   key, as Peritext marks with no expansion. Embeds are markers with an
//!   `embed` mark.
//! - Splitting a paragraph inserts a marker; the tail doesn't move, so
//!   concurrent typing in it follows the split.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use loro::cursor::{Cursor, Side};
use loro::event::{Diff, DiffEvent};
use loro::{
    Container, ContainerID, ExpandType, ExportMode, Index, LoroDoc, LoroMap, LoroMovableList,
    LoroText, LoroTree, LoroValue, StyleConfig, StyleConfigMap, Subscription, TextDelta,
    TreeExternalDiff, TreeID, TreeParentId, ValueOrContainer,
};

use crate::logical::*;
use crate::{Peer, new_cell};

/// Loro reads `a:b` in a mark key as "style `a`, instance `b`" when looking up
/// expand behaviour. ODF names are full of colons, so mark keys are escaped.
pub(crate) fn esc(k: &str) -> String {
    k.replace(':', "~")
}

pub(crate) fn unesc(k: &str) -> String {
    k.replace('~', ":")
}

fn s(v: &ValueOrContainer) -> Option<String> {
    match v {
        ValueOrContainer::Value(LoroValue::String(s)) => Some(s.to_string()),
        _ => None,
    }
}

fn get_str(m: &LoroMap, k: &str) -> Option<String> {
    m.get(k).as_ref().and_then(s)
}

fn get_map(m: &LoroMap, k: &str) -> Option<LoroMap> {
    match m.get(k)? {
        ValueOrContainer::Container(Container::Map(m)) => Some(m),
        _ => None,
    }
}

fn get_text(m: &LoroMap, k: &str) -> Option<LoroText> {
    match m.get(k)? {
        ValueOrContainer::Container(Container::Text(t)) => Some(t),
        _ => None,
    }
}

fn get_mlist(m: &LoroMap, k: &str) -> Option<LoroMovableList> {
    match m.get(k)? {
        ValueOrContainer::Container(Container::MovableList(l)) => Some(l),
        _ => None,
    }
}

fn read_props(m: &LoroMap) -> Props {
    let mut p = Props::new();
    m.for_each(|k, v| {
        if let Some(v) = s(&v) {
            p.insert(k.to_string(), v);
        }
    });
    p
}

fn write_props(m: &LoroMap, p: &Props) {
    for (k, v) in p {
        m.insert(k, v.as_str()).expect("map insert");
    }
}

fn list_strings(l: &LoroMovableList) -> Vec<String> {
    match l.get_value() {
        LoroValue::List(v) => v
            .iter()
            .filter_map(|x| match x {
                LoroValue::String(s) => Some(s.to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub struct LoroFlowDocument {
    pub doc: LoroDoc,
    /// Paragraph ID → (flow node, cursor on its marker, the flow's
    /// top-level ancestor).
    paras: RefCell<HashMap<String, (TreeID, Cursor, TreeID)>>,
    /// Where each paragraph's marker was last seen in its flow's text. A
    /// guess, checked against the text before it is used: finding a
    /// marker from its cursor costs what the text is long, a look at a
    /// position does not.
    marker_pos: RefCell<HashMap<String, usize>>,
    /// Tree node ID (sections, tables…) → (node, its top-level ancestor).
    nodes: RefCell<HashMap<String, (TreeID, TreeID)>>,
    /// Paragraph IDs that two or more markers carry (what concurrent block
    /// inserts and moves leave behind, see [`LoroFlowDocument::index_subtree`]):
    /// every marker's flow and cursor, in document order. The last one is
    /// the paragraph; the others are hidden when the flow is read.
    dups: RefCell<HashMap<String, Vec<(TreeID, Cursor)>>>,
    /// A paragraph ID was met twice while indexing.
    collided: Cell<bool>,
    /// Extra `notes` or `masters` containers, by the first of their kind:
    /// two peers that each added the first footnote (or header) at once
    /// made one each. The first holds all of them as far as readers see.
    merged_roots: RefCell<HashMap<TreeID, TreeID>>,
    /// Flows this peer put a paragraph marker into, and already put in
    /// `paras`, with the text's length after: the next refresh need not
    /// read the whole flow again to find it (see `refresh_with`).
    fresh: RefCell<HashMap<TreeID, usize>>,
    /// What changed, from Loro's events (see [`Touched`]).
    log: Arc<Mutex<Log>>,
    _sub: Subscription,
}

/// What changed in the tree since someone last asked, as the events said:
/// nodes whose own data or subtree changed (to be traced up to their
/// top-level ancestors), top-level nodes created or moved, and whether
/// something outside the tree (styles, the meta) changed.
#[derive(Default)]
struct Raw {
    nodes: HashSet<TreeID>,
    roots: HashSet<TreeID>,
    all: bool,
    /// Flows whose text had a paragraph marker or object put in or taken
    /// out by this peer's own edit (only seen by the index's reader: the
    /// editor's gets them as `nodes`).
    local_flows: HashSet<TreeID>,
    /// Edits inside a flow's text that put in or took out no paragraph
    /// marker or object (only seen by the editor's reader).
    edits: Vec<FlowEdit>,
}

/// What one event batch did to one flow's text, in the new text's positions.
struct FlowEdit {
    flow: TreeID,
    spans: Vec<Span>,
}

/// A stretch of a flow's text that was typed, formatted or deleted at:
/// `len` characters from `pos` (none for a plain deletion).
struct Span {
    pos: usize,
    len: usize,
}

/// The paragraphs of a flow that edits inside its text touched, and what
/// followed each in the text then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextTouch {
    pub pid: String,
    /// The paragraph (or embed) whose marker is the next after this one's
    /// in the same text now; none if this is the last of its text. If a
    /// deletion took a marker out, this is not what was there before.
    pub next: Option<String>,
}

/// Two readers of the same events: the editor (what to re-derive) and the
/// index (what to re-index).
#[derive(Default)]
struct Log {
    editor: Raw,
    index: Raw,
}

/// The top-level nodes (the body's children in the tree) that changed:
/// either their own content, something below them, or their place.
/// `all`: something outside the body changed (styles, meta), or the events
/// couldn't say: treat everything as changed.
#[derive(Debug, Default)]
pub struct Touched {
    pub roots: HashSet<TreeID>,
    pub all: bool,
    /// Set instead of `roots` when every change was an edit inside the
    /// text of a paragraph flow that added no paragraph, embed or object:
    /// the paragraphs it touched, in order (see [`TextTouch`]). `roots` is
    /// then empty; `text_roots` has the top-level nodes the edits were in,
    /// to fall back on when the caller finds the structure changed after
    /// all (a deletion that took a paragraph marker out).
    pub text: Vec<TextTouch>,
    pub text_roots: HashSet<TreeID>,
}

/// Note down what an event batch changed.
fn record(log: &Mutex<Log>, e: &DiffEvent) {
    let mut raw = Raw::default();
    let mut text_nodes: HashSet<TreeID> = HashSet::new();
    for cd in &e.events {
        let root = match cd.path.first() {
            Some((id, _)) => id,
            None => cd.target,
        };
        let ContainerID::Root { name, .. } = root else {
            raw.all = true;
            continue;
        };
        match name.as_str() {
            "blocks" => {}
            "authors" => continue,
            _ => {
                raw.all = true;
                continue;
            }
        }
        if cd.is_unknown {
            raw.all = true;
        }
        if let Diff::Text(delta) = &cd.diff
            && let Some(flow) = flow_of_text(cd.path)
            && let Some(spans) = plain_spans(delta)
        {
            raw.edits.push(FlowEdit { flow, spans });
            continue;
        }
        let local_text = matches!(&cd.diff, Diff::Text(_))
            && matches!(e.triggered_by, loro::EventTriggerKind::Local)
            && !cd.is_unknown;
        let flow = if local_text {
            flow_of_text(cd.path)
        } else {
            None
        };
        for (_, i) in cd.path {
            if let Index::Node(n) = i {
                match flow {
                    // For the editor's reader, the index's looks at it
                    // by itself.
                    Some(_) => text_nodes.insert(*n),
                    None => raw.nodes.insert(*n),
                };
            }
        }
        if let Some(f) = flow {
            raw.local_flows.insert(f);
        }
        if let Diff::Tree(t) = &cd.diff {
            for item in &t.diff {
                let mut note = |p: &TreeParentId| match p {
                    TreeParentId::Root => {
                        raw.roots.insert(item.target);
                    }
                    TreeParentId::Node(n) => {
                        raw.nodes.insert(*n);
                    }
                    _ => {}
                };
                match &item.action {
                    TreeExternalDiff::Create { parent, .. } => note(parent),
                    TreeExternalDiff::Move {
                        parent, old_parent, ..
                    } => {
                        note(parent);
                        note(old_parent);
                    }
                    TreeExternalDiff::Delete { old_parent, .. } => note(old_parent),
                }
                raw.nodes.insert(item.target);
            }
        }
    }
    let mut guard = log.lock().unwrap();
    let log = &mut *guard;
    log.editor.edits.append(&mut raw.edits);
    log.editor.nodes.extend(text_nodes.iter().copied());
    log.index
        .local_flows
        .extend(raw.local_flows.iter().copied());
    for r in [&mut log.editor, &mut log.index] {
        r.nodes.extend(raw.nodes.iter().copied());
        r.roots.extend(raw.roots.iter().copied());
        r.all |= raw.all;
    }
}

/// The flow node whose text container an event's path leads to
/// (`blocks` tree → node → its meta map → key `t`).
fn flow_of_text(path: &[(ContainerID, Index)]) -> Option<TreeID> {
    let [.., (_, Index::Node(n)), (_, Index::Key(k))] = path else {
        return None;
    };
    (&**k == "t").then_some(*n)
}

/// The stretches an edit to a text touched, or none if it put a paragraph
/// marker or an object character in (that changes the structure).
fn plain_spans(delta: &[TextDelta]) -> Option<Vec<Span>> {
    let mut pos = 0;
    let mut out = Vec::new();
    for d in delta {
        match d {
            TextDelta::Retain { retain, attributes } => {
                if attributes.as_ref().is_some_and(|a| !a.is_empty()) {
                    out.push(Span { pos, len: *retain });
                }
                pos += retain;
            }
            TextDelta::Insert { insert, .. } => {
                if insert.contains(MARKER) || insert.contains(crate::logical::OBJ) {
                    return None;
                }
                let len = insert.chars().count();
                out.push(Span { pos, len });
                pos += len;
            }
            TextDelta::Delete { .. } => out.push(Span { pos, len: 0 }),
        }
    }
    Some(out)
}

/// The layout of the Loro document (marks, flows, node kinds), kept in the
/// map `doc` under `format`. A build refuses to open a document with a
/// higher number than it knows, instead of reading it wrong; none (a
/// document made before this was written) is format 1. Bump it when the
/// layout changes in a way an older build would misread.
pub const FORMAT: i64 = 1;

const MARKER: char = '\n';
const PARA: &str = "para:";

fn configure(doc: &LoroDoc) {
    doc.config_default_text_style(Some(StyleConfig {
        expand: ExpandType::After,
    }));
    let mut m = StyleConfigMap::new();
    // `para:…` keys are looked up as `para`.
    for k in ["obj", "link", "pid", "embed", "para"] {
        m.insert(
            k.into(),
            StyleConfig {
                expand: ExpandType::None,
            },
        );
    }
    doc.config_text_style(m);
}

/// One item read from a flow text.
struct Item {
    start: usize,
    node: LNode,
}

fn read_items(t: &LoroText) -> Vec<Item> {
    items_of(t.to_delta(), 0)
}

/// The items in `delta`, a stretch of a flow text that starts at `pos`.
fn items_of(delta: Vec<TextDelta>, start: usize) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let mut pos = start;
    let mut orphans = 0;
    for d in delta {
        let TextDelta::Insert { insert, attributes } = d else {
            continue;
        };
        let attrs: BTreeMap<String, String> = attributes
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| match v {
                LoroValue::String(s) => Some((k, s.to_string())),
                _ => None,
            })
            .collect();
        // A run is either one marker (it has a unique `pid`) or content.
        if let Some(pid) = attrs.get("pid")
            && insert.starts_with(MARKER)
        {
            let node = match attrs.get("embed") {
                Some(json) => LNode::Embed {
                    id: pid.clone(),
                    json: json.clone(),
                },
                None => LNode::Para(Para {
                    id: pid.clone(),
                    props: attrs
                        .iter()
                        .filter_map(|(k, v)| k.strip_prefix(PARA).map(|k| (unesc(k), v.clone())))
                        .collect(),
                    runs: Vec::new(),
                }),
            };
            out.push(Item { start: pos, node });
            let rest: String = insert.chars().skip(1).collect();
            pos += 1;
            if rest.is_empty() {
                continue;
            }
            // Should not happen (markers carry unique marks), but be safe.
            push_content(&mut out, &mut orphans, pos, rest.clone(), BTreeMap::new());
            pos += rest.chars().count();
            continue;
        }
        let marks: BTreeMap<String, String> = attrs
            .into_iter()
            .filter(|(k, _)| k != "pid" && k != "embed" && !k.starts_with(PARA))
            .map(|(k, v)| (unesc(&k), v))
            .collect();
        let n = insert.chars().count();
        push_content(&mut out, &mut orphans, pos, insert, marks);
        pos += n;
    }
    for it in &mut out {
        if let LNode::Para(p) = &mut it.node {
            p.normalize();
        }
    }
    out
}

/// The markers of a flow text: (position, ID) of each paragraph and embed,
/// without reading what is between them.
fn read_markers(t: &LoroText) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut pos = 0;
    for d in t.to_delta() {
        let TextDelta::Insert { insert, attributes } = d else {
            continue;
        };
        if insert.starts_with(MARKER)
            && let Some(LoroValue::String(pid)) = attributes.as_ref().and_then(|a| a.get("pid"))
        {
            out.push((pos, pid.to_string()));
        }
        pos += insert.chars().count();
    }
    out
}

/// The position of the last paragraph marker before `pos`.
fn marker_before(t: &LoroText, pos: usize) -> Option<usize> {
    let mut to = pos;
    while to > 0 {
        let from = to.saturating_sub(256);
        let chunk = t.slice(from, to).unwrap_or_default();
        if let Some(i) = chunk.chars().rev().position(|c| c == MARKER) {
            return Some(to - 1 - i);
        }
        to = from;
    }
    None
}

/// The position of the first paragraph marker at or after `from`.
fn marker_after(t: &LoroText, from: usize, len: usize) -> Option<usize> {
    let mut from = from;
    while from < len {
        let to = (from + 512).min(len);
        let chunk = t.slice(from, to).unwrap_or_default();
        if let Some(i) = chunk.chars().position(|c| c == MARKER) {
            return Some(from + i);
        }
        from = to;
    }
    None
}

/// The positions of the paragraph markers in `from..to`.
fn markers_in(t: &LoroText, from: usize, to: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        let end = (at + 512).min(to);
        let chunk = t.slice(at, end).unwrap_or_default();
        out.extend(
            chunk
                .chars()
                .enumerate()
                .filter(|(_, c)| *c == MARKER)
                .map(|(i, _)| at + i),
        );
        at = end;
    }
    out
}

/// The ID of the paragraph whose marker is at `pos`; none for an embed or
/// if there is no marker there.
fn marker_pid(t: &LoroText, pos: usize) -> Option<String> {
    let delta = t
        .slice_delta(pos, pos + 1, loro::cursor::PosType::Unicode)
        .ok()?;
    delta.into_iter().find_map(|d| match d {
        TextDelta::Insert { insert, attributes } if insert.starts_with(MARKER) => {
            let a = attributes?;
            if a.contains_key("embed") {
                return None;
            }
            match a.get("pid") {
                Some(LoroValue::String(s)) => Some(s.to_string()),
                _ => None,
            }
        }
        _ => None,
    })
}

/// Text after an embed, or before the first marker, was left behind by a
/// delete racing an edit; it becomes its own paragraph.
fn push_content(
    out: &mut Vec<Item>,
    orphans: &mut usize,
    pos: usize,
    text: String,
    marks: BTreeMap<String, String>,
) {
    if !matches!(
        out.last(),
        Some(Item {
            node: LNode::Para(_),
            ..
        })
    ) {
        *orphans += 1;
        out.push(Item {
            start: pos,
            node: LNode::Para(Para {
                id: format!("orphan-{orphans}-{pos}"),
                ..Default::default()
            }),
        });
    }
    if let Some(Item {
        node: LNode::Para(p),
        ..
    }) = out.last_mut()
    {
        p.runs.push(Run { text, marks });
    }
}

/// The Loro value of a mark.
fn mark_value(v: &str) -> LoroValue {
    LoroValue::String(v.to_owned().into())
}

/// Write paragraphs and embeds into the empty text `t` in one go. One
/// `apply_delta` costs what the text is long; a `mark` for each paragraph
/// and run (what [`write_items`] does, right for a few) is quadratic in the
/// length of a flow: 20,000 paragraphs took 16 s.
fn seed_items(t: &LoroText, items: &[&LNode]) {
    let mut delta = Vec::new();
    for n in items {
        let mut attrs: Vec<(String, LoroValue)> = vec![("pid".into(), mark_value(n.id()))];
        match n {
            LNode::Para(p) => {
                for (k, v) in &p.props {
                    attrs.push((format!("{PARA}{}", esc(k)), mark_value(v)));
                }
            }
            LNode::Embed { json, .. } => {
                attrs.push(("embed".into(), mark_value(json)));
            }
            _ => unreachable!("only paragraphs and embeds live in a flow"),
        }
        delta.push(TextDelta::Insert {
            insert: MARKER.to_string(),
            attributes: Some(attrs.into_iter().collect()),
        });
        if let LNode::Para(p) = n {
            for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
                let attrs: Vec<(String, LoroValue)> = r
                    .marks
                    .iter()
                    .map(|(k, v)| (esc(k), mark_value(v)))
                    .collect();
                delta.push(TextDelta::Insert {
                    insert: r.text.clone(),
                    attributes: Some(attrs.into_iter().collect()),
                });
            }
        }
    }
    if !delta.is_empty() {
        t.apply_delta(&delta).expect("seed text");
    }
}

/// Write paragraphs and embeds into `t` at `at`; returns the length written.
fn write_items(t: &LoroText, at: usize, items: &[&LNode]) -> usize {
    let mut s = String::new();
    for n in items {
        s.push(MARKER);
        if let LNode::Para(p) = n {
            for r in &p.runs {
                s.push_str(&r.text);
            }
        }
    }
    if s.is_empty() {
        return 0;
    }
    t.insert(at, &s).expect("insert");
    let inherited: Vec<String> = t
        .slice_delta(at, at + 1, loro::cursor::PosType::Unicode)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|d| match d {
            TextDelta::Insert { attributes, .. } => attributes,
            _ => None,
        })
        .flat_map(|a| a.into_keys())
        .collect();
    let total = s.chars().count();
    // Marks the new text picked up from the text before it are removed;
    // the new text gets exactly its own.
    for k in &inherited {
        t.unmark(at..at + total, k).expect("unmark");
    }
    let mut pos = at;
    for n in items {
        t.mark(pos..pos + 1, "pid", n.id()).expect("pid");
        match n {
            LNode::Para(p) => {
                for (k, v) in &p.props {
                    t.mark(pos..pos + 1, &format!("{PARA}{}", esc(k)), v.as_str())
                        .expect("prop");
                }
                pos += 1;
                for r in &p.runs {
                    let len = r.text.chars().count();
                    for (k, v) in &r.marks {
                        t.mark(pos..pos + len, &esc(k), v.as_str()).expect("mark");
                    }
                    pos += len;
                }
            }
            LNode::Embed { json, .. } => {
                t.mark(pos..pos + 1, "embed", json.as_str()).expect("embed");
                pos += 1;
            }
            _ => unreachable!("only paragraphs and embeds live in a flow"),
        }
    }
    total
}

fn is_flow_item(n: &LNode) -> bool {
    matches!(n, LNode::Para(_) | LNode::Embed { .. })
}

impl LoroFlowDocument {
    fn wrap(doc: LoroDoc) -> Self {
        let log: Arc<Mutex<Log>> = Arc::default();
        let sub = {
            let log = log.clone();
            doc.subscribe_root(Arc::new(move |e| record(&log, &e)))
        };
        LoroFlowDocument {
            doc,
            paras: RefCell::new(HashMap::new()),
            nodes: RefCell::new(HashMap::new()),
            marker_pos: RefCell::new(HashMap::new()),
            dups: RefCell::new(HashMap::new()),
            collided: Cell::new(false),
            merged_roots: RefCell::new(HashMap::new()),
            fresh: RefCell::new(HashMap::new()),
            log,
            _sub: sub,
        }
    }

    /// The top-level node `n` is in (or is).
    fn root_of(&self, mut n: TreeID) -> Option<TreeID> {
        let tree = self.tree();
        for _ in 0..4096 {
            match tree.parent(n)? {
                TreeParentId::Root => {
                    return Some(self.merged_roots.borrow().get(&n).copied().unwrap_or(n));
                }
                TreeParentId::Node(p) => n = p,
                _ => return None,
            }
        }
        None
    }

    fn resolve(&self, raw: Raw) -> Touched {
        let mut roots = raw.roots;
        for n in raw.nodes {
            if let Some(r) = self.root_of(n) {
                roots.insert(r);
            }
        }
        Touched {
            roots,
            all: raw.all,
            ..Touched::default()
        }
    }

    /// What changed in the body since this was last called (or since the
    /// document was made), traced to top-level nodes. Commits first, so the
    /// events of every edit so far are in.
    pub fn take_touched(&self) -> Touched {
        self.doc.commit();
        let mut raw = std::mem::take(&mut self.log.lock().unwrap().editor);
        let edits = std::mem::take(&mut raw.edits);
        let mut t = self.resolve(raw);
        if edits.is_empty() {
            return t;
        }
        // Edits inside paragraphs: found by position, if nothing else
        // changed and each text was edited in one batch of events.
        let mut text_roots = HashSet::new();
        for e in &edits {
            if let Some(r) = self.root_of(e.flow) {
                text_roots.insert(r);
            }
        }
        let mut touches = Vec::new();
        let plain = !t.all
            && t.roots.is_empty()
            && edits
                .iter()
                .enumerate()
                .all(|(i, e)| edits[..i].iter().all(|o| o.flow != e.flow))
            && edits
                .iter()
                .all(|e| self.touched_paras(e, &mut touches).is_some());
        if plain {
            t.text = touches;
            t.text_roots = text_roots;
        } else {
            t.roots.extend(text_roots);
        }
        t
    }

    /// The paragraphs of edit `e`'s flow that its spans touched, and what
    /// follows each; none if the text can't say (a stretch with no marker
    /// before it, an embed).
    fn touched_paras(&self, e: &FlowEdit, out: &mut Vec<TextTouch>) -> Option<()> {
        if !self.alive(e.flow) {
            return None;
        }
        let t = get_text(&self.meta(e.flow), "t")?;
        let len = t.len_unicode();
        let mut seen: HashSet<usize> = HashSet::new();
        for s in &e.spans {
            let mut at = vec![marker_before(&t, s.pos.min(len))?];
            if s.len > 0 {
                at.extend(markers_in(&t, s.pos, (s.pos + s.len).min(len)));
            }
            for m in at {
                if !seen.insert(m) {
                    continue;
                }
                let pid = marker_pid(&t, m)?;
                let next = match marker_after(&t, m + 1, len) {
                    Some(n) => Some(marker_pid(&t, n)?),
                    None => None,
                };
                out.push(TextTouch { pid, next });
            }
        }
        Some(())
    }

    /// Whether the paragraph index holds exactly the paragraphs a fresh look
    /// at every flow finds, each at its marker (for tests: lookups mend a
    /// stale index on their own, which hides one).
    #[doc(hidden)]
    pub fn index_is_current(&self) -> bool {
        let mut want: HashSet<String> = HashSet::new();
        let mut stack = self.all_top_nodes();
        while let Some(n) = stack.pop() {
            if !self.alive(n) {
                continue;
            }
            if self.kind(n).as_deref() == Some("flow")
                && let Some(t) = get_text(&self.meta(n), "t")
            {
                want.extend(read_markers(&t).into_iter().map(|m| m.1));
            }
            stack.extend(
                self.tree()
                    .children(TreeParentId::Node(n))
                    .unwrap_or_default(),
            );
        }
        let paras = self.paras.borrow();
        let have: HashSet<String> = paras.keys().cloned().collect();
        want == have
            && paras.iter().all(|(pid, (flow, c, _))| {
                get_text(&self.meta(*flow), "t").is_some_and(|t| {
                    self.doc
                        .get_cursor_pos(c)
                        .is_ok_and(|q| self.marker_at(&t, q.current.pos, pid))
                })
            })
    }

    /// Whether paragraphs `a` and `b` are known to be in different flow
    /// texts (false if either is not in the index: a paragraph that was
    /// taken out is not).
    pub fn other_flow(&self, a: &str, b: &str) -> bool {
        let paras = self.paras.borrow();
        matches!((paras.get(a), paras.get(b)), (Some(x), Some(y)) if x.0 != y.0)
    }

    /// The top-level nodes of the body, in order.
    pub fn top_nodes(&self) -> Vec<TreeID> {
        let mut all = self.all_top_nodes();
        let merged = self.merged_roots.borrow();
        if !merged.is_empty() {
            all.retain(|n| !merged.contains_key(n));
        }
        all
    }

    /// Every top-level node, the extra `notes` and `masters` containers
    /// too.
    fn all_top_nodes(&self) -> Vec<TreeID> {
        self.tree().children(TreeParentId::Root).unwrap_or_default()
    }

    /// The top-level node `root` and the extra containers merged into it.
    fn parts_of(&self, root: TreeID) -> Vec<TreeID> {
        let merged = self.merged_roots.borrow();
        let mut out = vec![root];
        out.extend(
            self.all_top_nodes()
                .into_iter()
                .filter(|n| merged.get(n) == Some(&root)),
        );
        out
    }

    /// Find the extra `notes` and `masters` containers (see
    /// `merged_roots`).
    fn find_merged_roots(&self) {
        let mut first: HashMap<String, TreeID> = HashMap::new();
        let mut merged = HashMap::new();
        for r in self.all_top_nodes() {
            let Some(k) = self.kind(r) else {
                continue;
            };
            if k != crate::codec::NOTES_KIND && k != crate::codec::MASTERS_KIND {
                continue;
            }
            match first.entry(k) {
                Entry::Vacant(v) => {
                    v.insert(r);
                }
                Entry::Occupied(o) => {
                    merged.insert(r, *o.get());
                }
            }
        }
        *self.merged_roots.borrow_mut() = merged;
    }

    /// The blocks one top-level node holds: a flow of paragraphs gives all
    /// of them, a section, list or table one.
    pub fn read_top(&self, n: TreeID) -> Vec<LNode> {
        let mut out = Vec::new();
        self.read_child(n, &mut out);
        out
    }

    /// Styles and meta, without the body.
    pub fn read_head(&self) -> LDoc {
        let mut styles = BTreeMap::new();
        self.doc.get_map("styles").for_each(|k, v| {
            if let Some(v) = s(&v) {
                styles.insert(k.to_string(), v);
            }
        });
        let meta = get_str(&self.doc.get_map("doc"), "meta").unwrap_or_default();
        LDoc {
            body: Vec::new(),
            styles,
            meta,
        }
    }

    /// The container holding the notes' body paragraphs (the body's last
    /// top-level node), if the document has notes in it.
    pub fn notes_root(&self) -> Option<TreeID> {
        self.top_nodes()
            .into_iter()
            .rev()
            .find(|n| self.kind(*n).as_deref() == Some(crate::codec::NOTES_KIND))
    }

    /// The body paragraphs of note `id`, if the CRDT holds them (a note
    /// whose body isn't all paragraphs, or one from a snapshot made before
    /// bodies were paragraphs, keeps its body in the citation's object).
    pub fn note_body(&self, id: &str) -> Option<Vec<LNode>> {
        let root = self.notes_root()?;
        let cached = self.nodes.borrow().get(id).map(|x| x.0);
        let n = cached
            .filter(|n| self.alive(*n) && self.kind(*n).as_deref() == Some(crate::codec::NOTE_KIND))
            .or_else(|| {
                self.note_nodes(root).into_iter().find(|c| {
                    self.alive(*c) && get_str(&self.meta(*c), "id").as_deref() == Some(id)
                })
            })?;
        Some(self.read_children(TreeParentId::Node(n)))
    }

    /// The note containers in the notes container `root` (and in the extra
    /// ones merged into it).
    fn note_nodes(&self, root: TreeID) -> Vec<TreeID> {
        let tree = self.tree();
        self.parts_of(root)
            .into_iter()
            .flat_map(|p| tree.children(TreeParentId::Node(p)).unwrap_or_default())
            .collect()
    }

    /// A hash of each note's body, by note ID (for finding which notes an
    /// edit, an undo or a redo changed).
    pub fn note_sigs(&self) -> HashMap<String, u64> {
        let mut out = HashMap::new();
        let Some(root) = self.notes_root() else {
            return out;
        };
        for c in self.note_nodes(root) {
            if !self.alive(c) {
                continue;
            }
            let m = self.meta(c);
            if let Some(id) = get_str(&m, "id") {
                let body = self.read_children(TreeParentId::Node(c));
                let mut h = std::collections::hash_map::DefaultHasher::new();
                std::hash::Hash::hash(&body, &mut h);
                out.insert(id, std::hash::Hasher::finish(&h));
            }
        }
        out
    }

    /// The hash [`LoroFlowDocument::note_sigs`] gives for one note.
    pub fn note_sigs_of(&self, id: &str) -> Option<u64> {
        let body = self.note_body(id)?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&body, &mut h);
        Some(std::hash::Hasher::finish(&h))
    }

    /// Put a `note` container (see `codec::NOTE_KIND`) in the notes
    /// container, which is made, at the end of the body, if there is none.
    pub fn add_note(&mut self, note: &LNode) -> bool {
        match self.notes_root() {
            Some(r) => self.place(TreeParentId::Node(r), usize::MAX, note),
            None => {
                let root = LNode::Container {
                    id: crate::codec::NOTES_ID.into(),
                    kind: crate::codec::NOTES_KIND.into(),
                    props: Props::new(),
                    children: vec![note.clone()],
                };
                self.place(TreeParentId::Root, usize::MAX, &root);
            }
        }
        true
    }

    /// The container holding the headers and footers of the master pages
    /// (a top-level node of kind `masters`), if the document has one.
    pub fn masters_root(&self) -> Option<TreeID> {
        self.top_nodes()
            .into_iter()
            .rev()
            .find(|n| self.kind(*n).as_deref() == Some(crate::codec::MASTERS_KIND))
    }

    /// The `hf` containers (one per header or footer of a master page):
    /// ID, properties and paragraphs.
    pub fn hf_containers(&self) -> Vec<(String, Props, Vec<LNode>)> {
        let Some(root) = self.masters_root() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for n in self.read_top(root) {
            if let LNode::Container { children, .. } = n {
                for c in children {
                    if let LNode::Container {
                        id,
                        props,
                        children,
                        ..
                    } = c
                    {
                        out.push((id, props, children));
                    }
                }
            }
        }
        out
    }

    /// Put an `hf` container in the masters container, which is made, at
    /// the end of the body, if there is none.
    pub fn add_hf(&mut self, hf: &LNode) -> bool {
        match self.masters_root() {
            Some(r) => self.place(TreeParentId::Node(r), usize::MAX, hf),
            None => {
                let root = LNode::Container {
                    id: crate::codec::MASTERS_ID.into(),
                    kind: crate::codec::MASTERS_KIND.into(),
                    props: Props::new(),
                    children: vec![hf.clone()],
                };
                self.place(TreeParentId::Root, usize::MAX, &root);
            }
        }
        true
    }

    /// The page layout edits: style-map entries whose key starts with
    /// `prefix`, as (rest of the key, JSON).
    pub fn styles_with(&self, prefix: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        self.doc.get_map("styles").for_each(|k, v| {
            if let Some(rest) = k.strip_prefix(prefix)
                && let Some(v) = s(&v)
            {
                out.push((rest.to_owned(), v));
            }
        });
        out
    }

    /// The style-map entry `key`, if there is one.
    pub fn style(&self, key: &str) -> Option<String> {
        self.doc.get_map("styles").get(key).as_ref().and_then(s)
    }

    fn tree(&self) -> LoroTree {
        self.doc.get_tree("blocks")
    }

    fn meta(&self, n: TreeID) -> LoroMap {
        self.tree().get_meta(n).expect("node meta")
    }

    fn kind(&self, n: TreeID) -> Option<String> {
        get_str(&self.meta(n), "k")
    }

    fn alive(&self, n: TreeID) -> bool {
        let tree = self.tree();
        tree.contains(n) && !tree.is_node_deleted(&n).unwrap_or(true)
    }

    /// Rebuild both indexes: tree nodes by ID, paragraphs by ID.
    fn reindex(&self) {
        self.log.lock().unwrap().index = Raw::default();
        self.nodes.borrow_mut().clear();
        self.paras.borrow_mut().clear();
        self.dups.borrow_mut().clear();
        self.marker_pos.borrow_mut().clear();
        self.find_merged_roots();
        for r in self.all_top_nodes() {
            let owner = self.merged_roots.borrow().get(&r).copied().unwrap_or(r);
            self.index_subtree(r, owner);
        }
        self.collided.set(false);
    }

    /// Index node `n` and what is below it, which is in top-level node `root`.
    fn index_subtree(&self, n: TreeID, root: TreeID) {
        let tree = self.tree();
        let m = self.meta(n);
        match get_str(&m, "k").as_deref() {
            Some("flow") => {
                if let Some(t) = get_text(&m, "t") {
                    let mut paras = self.paras.borrow_mut();
                    let mut at = self.marker_pos.borrow_mut();
                    for it in read_markers(&t) {
                        let Some(c) = t.get_cursor(it.0, Side::Middle) else {
                            continue;
                        };
                        at.insert(it.1.clone(), it.0);
                        // Two markers with one ID: a block insert or a move
                        // that two peers made at once copied the paragraph
                        // twice. The one last in the document is the
                        // paragraph, on every peer alike; the others stay
                        // out of what is read.
                        match paras.entry(it.1.clone()) {
                            Entry::Vacant(v) => {
                                v.insert((n, c, root));
                            }
                            Entry::Occupied(mut o) => {
                                self.collided.set(true);
                                let (of, oc, _) = o.get().clone();
                                let mut dups = self.dups.borrow_mut();
                                let list = dups.entry(it.1).or_insert_with(|| vec![(of, oc)]);
                                list.push((n, c.clone()));
                                *o.get_mut() = (n, c, root);
                            }
                        }
                    }
                }
            }
            _ => {
                if let Some(i) = get_str(&m, "id") {
                    self.nodes.borrow_mut().entry(i).or_insert((n, root));
                }
            }
        }
        for c in tree.children(TreeParentId::Node(n)).unwrap_or_default() {
            self.index_subtree(c, root);
        }
    }

    /// Re-index only the top-level nodes `roots` (and drop what is indexed
    /// for top-level nodes that are gone).
    fn reindex_roots(&self, roots: &HashSet<TreeID>) {
        // Which copy of a doubled paragraph is the last depends on the
        // whole document, so with any about, look at all of it.
        if !self.dups.borrow().is_empty() || !self.merged_roots.borrow().is_empty() {
            return self.reindex();
        }
        // A container of a kind there is only one of: see `merged_roots`.
        for r in roots {
            if self.alive(*r)
                && matches!(
                    self.kind(*r).as_deref(),
                    Some(crate::codec::NOTES_KIND | crate::codec::MASTERS_KIND)
                )
                && self
                    .top_nodes()
                    .iter()
                    .any(|n| n != r && self.kind(*n) == self.kind(*r))
            {
                return self.reindex();
            }
        }
        let now: HashSet<TreeID> = self.top_nodes().into_iter().collect();
        let keep = |r: &TreeID| now.contains(r) && !roots.contains(r);
        self.paras.borrow_mut().retain(|_, (_, _, r)| keep(r));
        self.nodes.borrow_mut().retain(|_, (_, r)| keep(r));
        for r in self.top_nodes() {
            if roots.contains(&r) {
                self.index_subtree(r, r);
            }
        }
        if self.collided.get() {
            self.reindex();
        }
    }

    /// The positions in flow `flow` (text `t`) of the markers of doubled
    /// paragraphs that are not the paragraph itself.
    fn hidden_markers(&self, flow: TreeID, t: &LoroText) -> HashSet<usize> {
        let dups = self.dups.borrow();
        let mut out = HashSet::new();
        for (pid, copies) in dups.iter() {
            for (f, c) in &copies[..copies.len() - 1] {
                if *f == flow
                    && let Ok(q) = self.doc.get_cursor_pos(c)
                    && self.marker_at(t, q.current.pos, pid)
                {
                    out.insert(q.current.pos);
                }
            }
        }
        out
    }

    fn node(&self, id: &str) -> Option<TreeID> {
        if let Some((n, _)) = self.nodes.borrow().get(id).copied()
            && self.alive(n)
        {
            return Some(n);
        }
        // A paragraph's ID is not a node's: no need to look again.
        if self.paras.borrow().contains_key(id) {
            return None;
        }
        self.reindex();
        self.nodes.borrow().get(id).map(|x| x.0)
    }

    fn marker_at(&self, t: &LoroText, pos: usize, pid: &str) -> bool {
        t.slice_delta(pos, pos + 1, loro::cursor::PosType::Unicode)
            .ok()
            .into_iter()
            .flatten()
            .any(|d| match d {
                TextDelta::Insert { insert, attributes } => {
                    insert.starts_with(MARKER)
                        && attributes
                            .and_then(|a| a.get("pid").cloned())
                            .is_some_and(|v| matches!(v, LoroValue::String(s) if *s == pid))
                }
                _ => false,
            })
    }

    /// The flow text holding paragraph `pid`, its marker position and its
    /// content length.
    fn extent(&self, pid: &str) -> Option<(TreeID, LoroText, usize, usize)> {
        for attempt in 0..2 {
            if attempt == 1 {
                // A node's ID is not a paragraph's: no need to look again.
                if self.nodes.borrow().contains_key(pid) {
                    return None;
                }
                self.reindex();
            }
            let Some((flow, cursor, _)) = self.paras.borrow().get(pid).cloned() else {
                continue;
            };
            if !self.alive(flow) {
                continue;
            }
            let Some(t) = get_text(&self.meta(flow), "t") else {
                continue;
            };
            let hint = self.marker_pos.borrow().get(pid).copied();
            let m = match hint {
                Some(h) if self.marker_at(&t, h, pid) => h,
                _ => {
                    let Ok(q) = self.doc.get_cursor_pos(&cursor) else {
                        continue;
                    };
                    let m = q.current.pos;
                    if !self.marker_at(&t, m, pid) {
                        continue;
                    }
                    self.marker_pos.borrow_mut().insert(pid.to_owned(), m);
                    m
                }
            };
            let len = t.len_unicode();
            let mut end = len;
            let mut from = m + 1;
            while from < len {
                let to = (from + 512).min(len);
                let chunk = t.slice(from, to).unwrap_or_default();
                if let Some(i) = chunk.chars().position(|c| c == MARKER) {
                    end = from + i;
                    break;
                }
                from = to;
            }
            return Some((flow, t, m, end - m - 1));
        }
        None
    }

    fn write_children(&self, parent: TreeParentId, nodes: &[LNode]) {
        let mut pending: Vec<&LNode> = Vec::new();
        let flush = |pending: &mut Vec<&LNode>| {
            if !pending.is_empty() {
                self.write_flow(parent, usize::MAX, pending);
                pending.clear();
            }
        };
        for n in nodes {
            if is_flow_item(n) {
                pending.push(n);
                continue;
            }
            flush(&mut pending);
            self.write_node(parent, usize::MAX, n);
        }
        flush(&mut pending);
    }

    fn write_flow(&self, parent: TreeParentId, index: usize, items: &[&LNode]) -> TreeID {
        let tree = self.tree();
        let len = tree.children_num(parent).unwrap_or(0);
        let id = tree.create_at(parent, index.min(len)).expect("create flow");
        let m = self.meta(id);
        m.insert("k", "flow").unwrap();
        let t = m.insert_container("t", LoroText::new()).unwrap();
        seed_items(&t, items);
        id
    }

    fn write_node(&self, parent: TreeParentId, index: usize, n: &LNode) -> TreeID {
        let tree = self.tree();
        let len = tree.children_num(parent).unwrap_or(0);
        let id = tree.create_at(parent, index.min(len)).expect("create node");
        let m = self.meta(id);
        m.insert("id", n.id()).unwrap();
        match n {
            LNode::Container {
                kind,
                props,
                children,
                ..
            } => {
                m.insert("k", kind.as_str()).unwrap();
                write_props(&m.insert_container("p", LoroMap::new()).unwrap(), props);
                self.write_children(TreeParentId::Node(id), children);
            }
            LNode::Table(t) => {
                m.insert("k", "table").unwrap();
                write_props(&m.insert_container("p", LoroMap::new()).unwrap(), &t.props);
                let cols = m.insert_container("cols", LoroMovableList::new()).unwrap();
                let cp = m.insert_container("cp", LoroMap::new()).unwrap();
                for (cid, p) in &t.cols {
                    cols.push(cid.as_str()).unwrap();
                    write_props(&cp.insert_container(cid, LoroMap::new()).unwrap(), p);
                }
                let rows = m.insert_container("rows", LoroMovableList::new()).unwrap();
                let rp = m.insert_container("rp", LoroMap::new()).unwrap();
                for (ri, (rid, p)) in t.rows.iter().enumerate() {
                    rows.push(rid.as_str()).unwrap();
                    write_props(&rp.insert_container(rid, LoroMap::new()).unwrap(), p);
                    for (ci, c) in t.cells[ri].iter().enumerate() {
                        self.write_cell(id, rid, &t.cols[ci].0, c);
                    }
                }
            }
            _ => unreachable!("paragraphs go in flows"),
        }
        if let Some(root) = self.root_of(id) {
            self.nodes
                .borrow_mut()
                .insert(n.id().to_owned(), (id, root));
        }
        id
    }

    fn write_cell(&self, table: TreeID, row: &str, col: &str, c: &LCell) -> TreeID {
        let n = self.tree().create(TreeParentId::Node(table)).unwrap();
        let m = self.meta(n);
        m.insert("k", "cell").unwrap();
        m.insert("id", c.id.as_str()).unwrap();
        m.insert("r", row).unwrap();
        m.insert("c", col).unwrap();
        write_props(&m.insert_container("p", LoroMap::new()).unwrap(), &c.props);
        self.write_children(TreeParentId::Node(n), &c.blocks);
        n
    }

    fn read_children(&self, p: TreeParentId) -> Vec<LNode> {
        let mut out = Vec::new();
        for c in self.tree().children(p).unwrap_or_default() {
            self.read_child(c, &mut out);
        }
        out
    }

    fn read_child(&self, c: TreeID, out: &mut Vec<LNode>) {
        let m = self.meta(c);
        let Some(kind) = get_str(&m, "k") else {
            return;
        };
        match kind.as_str() {
            "flow" => {
                if let Some(t) = get_text(&m, "t") {
                    let hidden = self.hidden_markers(c, &t);
                    out.extend(
                        read_items(&t)
                            .into_iter()
                            .filter(|i| !hidden.contains(&i.start))
                            .map(|i| i.node),
                    );
                }
            }
            "cell" => {}
            "table" => {
                let id = get_str(&m, "id").unwrap_or_default();
                let props = get_map(&m, "p").map(|p| read_props(&p)).unwrap_or_default();
                out.push(LNode::Table(self.read_table(c, id, props)));
            }
            _ => {
                // An extra `notes` container is read as part of the first.
                if self.merged_roots.borrow().contains_key(&c) {
                    return;
                }
                let mut children = Vec::new();
                for part in self.parts_of(c) {
                    children.extend(self.read_children(TreeParentId::Node(part)));
                }
                out.push(LNode::Container {
                    id: get_str(&m, "id").unwrap_or_default(),
                    kind,
                    props: get_map(&m, "p").map(|p| read_props(&p)).unwrap_or_default(),
                    children,
                })
            }
        }
    }

    fn cell_nodes(&self, table: TreeID) -> HashMap<(String, String), Vec<TreeID>> {
        let mut out: HashMap<(String, String), Vec<TreeID>> = HashMap::new();
        for c in self
            .tree()
            .children(TreeParentId::Node(table))
            .unwrap_or_default()
        {
            let m = self.meta(c);
            if get_str(&m, "k").as_deref() == Some("cell")
                && let (Some(r), Some(col)) = (get_str(&m, "r"), get_str(&m, "c"))
            {
                out.entry((r, col)).or_default().push(c);
            }
        }
        for v in out.values_mut() {
            v.sort();
        }
        out
    }

    fn read_table(&self, n: TreeID, id: String, props: Props) -> LTable {
        let m = self.meta(n);
        let cp = get_map(&m, "cp");
        let rp = get_map(&m, "rp");
        let pm = |map: &Option<LoroMap>, k: &str| {
            map.as_ref()
                .and_then(|x| get_map(x, k))
                .map(|x| read_props(&x))
                .unwrap_or_default()
        };
        let cols: Vec<(String, Props)> = get_mlist(&m, "cols")
            .map(|l| list_strings(&l))
            .unwrap_or_default()
            .into_iter()
            .map(|c| {
                let p = pm(&cp, &c);
                (c, p)
            })
            .collect();
        let rows: Vec<(String, Props)> = get_mlist(&m, "rows")
            .map(|l| list_strings(&l))
            .unwrap_or_default()
            .into_iter()
            .map(|r| {
                let p = pm(&rp, &r);
                (r, p)
            })
            .collect();
        // Peers that each delete a different row (or a row and a column) of
        // a small table leave none: a table that cannot be written out. It
        // keeps one empty row or column, the same on every peer.
        let (cols, rows) = (
            if cols.is_empty() {
                vec![(format!("{id}|c0"), Props::new())]
            } else {
                cols
            },
            if rows.is_empty() {
                vec![(format!("{id}|r0"), Props::new())]
            } else {
                rows
            },
        );
        let nodes = self.cell_nodes(n);
        let cells = rows
            .iter()
            .map(|(r, _)| {
                cols.iter()
                    .map(|(c, _)| match nodes.get(&(r.clone(), c.clone())) {
                        Some(ns) => {
                            let m0 = self.meta(ns[0]);
                            LCell {
                                id: get_str(&m0, "id").unwrap_or_default(),
                                props: get_map(&m0, "p")
                                    .map(|p| read_props(&p))
                                    .unwrap_or_default(),
                                blocks: ns
                                    .iter()
                                    .flat_map(|x| self.read_children(TreeParentId::Node(*x)))
                                    .collect(),
                            }
                        }
                        // A cell a concurrent row and column insert left
                        // out: an empty one, with an ID the same on every
                        // peer (a minted one would differ at each read).
                        None => crate::new_cell(&format!("{r}|{c}"), None),
                    })
                    .collect()
            })
            .collect();
        LTable {
            id,
            props,
            cols,
            rows,
            cells,
        }
    }

    fn delete_line(&mut self, tid: &str, id: &str, list: &str, tag: &str) -> bool {
        let Some(n) = self.node(tid) else {
            return false;
        };
        let m = self.meta(n);
        let Some(l) = get_mlist(&m, list) else {
            return false;
        };
        let Some(i) = list_strings(&l).iter().position(|x| x == id) else {
            return false;
        };
        l.delete(i, 1).unwrap();
        let tree = self.tree();
        for c in tree.children(TreeParentId::Node(n)).unwrap_or_default() {
            if get_str(&self.meta(c), tag).as_deref() == Some(id) {
                tree.delete(c).unwrap();
            }
        }
        true
    }

    /// Split flow `flow` after position `at`: the text from `at` on moves to
    /// a new flow node right after it. Returns the (first) flow node.
    fn split_flow(&self, flow: TreeID, t: &LoroText, at: usize) {
        let len = t.len_unicode();
        if at >= len {
            return;
        }
        let tail = t
            .slice_delta(at, len, loro::cursor::PosType::Unicode)
            .unwrap_or_default();
        t.delete(at, len - at).unwrap();
        let tree = self.tree();
        let parent = tree.parent(flow).unwrap();
        let idx = tree
            .children(parent)
            .unwrap()
            .iter()
            .position(|x| *x == flow)
            .unwrap();
        let n = tree.create_at(parent, idx + 1).unwrap();
        let m = self.meta(n);
        m.insert("k", "flow").unwrap();
        let t2 = m.insert_container("t", LoroText::new()).unwrap();
        t2.apply_delta(&tail).unwrap();
        self.refresh();
    }
}

/// Document-level editing operations beyond basic block/text primitives.
impl LoroFlowDocument {
    /// Wrap a Loro document that already holds a skriv document.
    pub fn from_loro(doc: LoroDoc, peer: Peer) -> Self {
        configure(&doc);
        doc.set_peer_id(peer).expect("peer id");
        Self::wrap(doc)
    }

    /// Add or replace a style in the document's style map (`key` as the
    /// codec names them: `auto:…` for content automatic styles).
    /// Keep a picture's bytes in the document, in the map `pictures` under
    /// its part name (a hash of the bytes, so the entry is immutable and
    /// the same picture is one entry however many peers add it). Committed
    /// on its own, under `origin`, before the edit that refers to it: an
    /// update that carries the frame always has the bytes before it. Does
    /// nothing if the name is there already.
    pub fn put_picture(&mut self, name: &str, bytes: &[u8], origin: &str) -> bool {
        let map = self.doc.get_map("pictures");
        if map.get(name).is_some() {
            return true;
        }
        self.doc.commit();
        self.doc.set_next_commit_origin(origin);
        let ok = map.insert(name, bytes.to_vec()).is_ok();
        self.doc.commit();
        ok
    }

    /// The bytes of the picture `name`, if the document holds them.
    pub fn picture(&self, name: &str) -> Option<Vec<u8>> {
        use loro::{LoroValue, ValueOrContainer};
        match self.doc.get_map("pictures").get(name)? {
            ValueOrContainer::Value(LoroValue::Binary(b)) => Some(b.to_vec()),
            _ => None,
        }
    }

    /// The part names of the pictures the document holds, in order.
    pub fn picture_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.doc
            .get_map("pictures")
            .for_each(|k, _| out.push(k.to_string()));
        out.sort();
        out
    }

    pub fn put_style(&mut self, key: &str, json: &str) -> bool {
        self.doc.get_map("styles").insert(key, json).is_ok()
    }

    /// Rebuild the paragraph and node index after the document changed
    /// behind this wrapper's back (an undo or redo through Loro's
    /// `UndoManager`, say).
    ///
    /// Only what the events since the last refresh touched is re-indexed.
    pub fn refresh(&self) {
        self.refresh_with(&HashSet::new());
    }

    /// [`LoroFlowDocument::refresh`], also reading again the top-level
    /// nodes `extra` (whose paragraphs changed without the events saying).
    pub fn refresh_with(&self, extra: &HashSet<TreeID>) {
        self.doc.commit();
        let mut raw = std::mem::take(&mut self.log.lock().unwrap().index);
        // A flow this peer put a marker in, and `paras` has it already:
        // nothing to read again, unless something else happened to the
        // text too (its length is not what it was left at).
        let fresh = std::mem::take(&mut *self.fresh.borrow_mut());
        let clean = self.dups.borrow().is_empty() && self.merged_roots.borrow().is_empty();
        for f in std::mem::take(&mut raw.local_flows) {
            let known = clean
                && self.alive(f)
                && get_text(&self.meta(f), "t")
                    .is_some_and(|t| fresh.get(&f) == Some(&t.len_unicode()));
            if !known && let Some(r) = self.root_of(f) {
                raw.roots.insert(r);
            }
        }
        let mut t = self.resolve(raw);
        if t.all || self.paras.borrow().is_empty() {
            self.reindex();
        } else {
            t.roots.extend(extra.iter().copied());
            // Edits inside paragraphs leave the index as it is.
            if !t.roots.is_empty() {
                self.reindex_roots(&t.roots);
            }
        }
    }

    /// Delete the paragraph break before `pid`: its text joins the previous
    /// paragraph, keeping its characters (and their authors). Only within one
    /// flow, and only when the previous item is a paragraph.
    pub fn join_para(&mut self, pid: &str) -> bool {
        let Some((_, t, m, _)) = self.extent(pid) else {
            return false;
        };
        if m == 0 {
            return false;
        }
        let items = read_items(&t);
        let Some(i) = items.iter().position(|it| it.start == m) else {
            return false;
        };
        if i == 0 || !matches!(items[i - 1].node, LNode::Para(_)) {
            return false;
        }
        t.delete(m, 1).is_ok()
    }

    /// Insert any block (paragraph, embed, container, table) just before `before`.
    pub fn insert_before(&mut self, before: &str, n: &LNode) -> bool {
        if let Some((flow, t, m, _)) = self.extent(before) {
            if is_flow_item(n) {
                write_items(&t, m, &[n]);
                self.refresh();
                return true;
            }
            let tree = self.tree();
            let Some(parent) = tree.parent(flow) else {
                return false;
            };
            let idx = self.index_of(parent, flow);
            if m == 0 {
                self.write_node(parent, idx, n);
            } else {
                self.split_flow(flow, &t, m);
                self.write_node(parent, idx + 1, n);
            }
            self.refresh();
            return true;
        }
        let Some(b) = self.node(before) else {
            return false;
        };
        let Some(parent) = self.tree().parent(b) else {
            return false;
        };
        let idx = self.index_of(parent, b);
        self.place(parent, idx, n);
        true
    }

    /// Insert any block just after `after`.
    pub fn insert_after(&mut self, after: &str, n: &LNode) -> bool {
        if let Some((flow, t, m, len)) = self.extent(after) {
            if is_flow_item(n) {
                write_items(&t, m + 1 + len, &[n]);
                self.refresh();
                return true;
            }
            let tree = self.tree();
            let Some(parent) = tree.parent(flow) else {
                return false;
            };
            let idx = self.index_of(parent, flow);
            self.split_flow(flow, &t, m + 1 + len);
            self.write_node(parent, idx + 1, n);
            self.refresh();
            return true;
        }
        let Some(a) = self.node(after) else {
            return false;
        };
        let Some(parent) = self.tree().parent(a) else {
            return false;
        };
        let idx = self.index_of(parent, a);
        self.place(parent, idx + 1, n);
        true
    }

    /// Insert a block as the first child of container `parent` (`None`: the body).
    pub fn insert_first(&mut self, parent: Option<&str>, n: &LNode) -> bool {
        let p = match parent {
            None => TreeParentId::Root,
            Some(id) => match self.node(id) {
                Some(x) => TreeParentId::Node(x),
                None => return false,
            },
        };
        self.place(p, 0, n);
        true
    }

    /// Move block `id` to be the first child of `parent` (`None`: the body).
    /// Paragraphs move by copy and delete, as in [`Self::move_block_after`].
    pub fn move_first(&mut self, parent: Option<&str>, id: &str) -> bool {
        let p = match parent {
            None => TreeParentId::Root,
            Some(x) => match self.node(x) {
                Some(n) => TreeParentId::Node(n),
                None => return false,
            },
        };
        if let Some(n) = self.node(id) {
            let ok = self.tree().mov_to(n, p, 0).is_ok();
            self.refresh();
            return ok;
        }
        let Some(para) = self.para(id) else {
            return false;
        };
        if !self.delete_block(id) {
            return false;
        }
        self.place(p, 0, &LNode::Para(para));
        true
    }

    fn index_of(&self, parent: TreeParentId, n: TreeID) -> usize {
        self.tree()
            .children(parent)
            .unwrap_or_default()
            .iter()
            .position(|x| *x == n)
            .unwrap_or(0)
    }

    fn place(&mut self, parent: TreeParentId, idx: usize, n: &LNode) {
        if is_flow_item(n) {
            self.write_flow(parent, idx, &[n]);
        } else {
            self.write_node(parent, idx, n);
        }
        self.refresh();
    }

    /// Set (or remove) one property of a table column or row.
    pub fn set_line_prop(
        &mut self,
        tid: &str,
        line: &str,
        rows: bool,
        key: &str,
        value: Option<&str>,
    ) -> bool {
        let Some(n) = self.node(tid) else {
            return false;
        };
        let Some(pm) = get_map(&self.meta(n), if rows { "rp" } else { "cp" }) else {
            return false;
        };
        let Some(lp) = get_map(&pm, line) else {
            return false;
        };
        match value {
            Some(v) => lp.insert(key, v).is_ok(),
            None => lp.delete(key).is_ok(),
        }
    }

    /// Set (or remove) one property of a table cell at `(row_id, col_id)`.
    pub fn set_cell_prop(
        &mut self,
        tid: &str,
        row_id: &str,
        col_id: &str,
        key: &str,
        value: Option<&str>,
    ) -> bool {
        let Some(n) = self.node(tid) else {
            return false;
        };
        let Some(cn) = self
            .cell_nodes(n)
            .get(&(row_id.to_owned(), col_id.to_owned()))
            .and_then(|v| v.first().copied())
        else {
            return false;
        };
        let m = self.meta(cn);
        let Some(p) = get_map(&m, "p") else {
            return false;
        };
        match value {
            Some(v) => p.insert(key, v).is_ok(),
            None => p.delete(key).is_ok(),
        }
    }
}

impl LoroFlowDocument {
    pub const NAME: &'static str = "loro-flow";

    /// A new document holding `l`, created by `peer`.
    pub fn create(l: &LDoc, peer: Peer) -> Self {
        let doc = LoroDoc::new();
        configure(&doc);
        doc.set_peer_id(peer).expect("peer id");
        doc.get_tree("blocks").enable_fractional_index(0);
        let me = Self::wrap(doc);
        me.write_children(TreeParentId::Root, &l.body);
        let styles = me.doc.get_map("styles");
        for (k, v) in &l.styles {
            styles.insert(k, v.as_str()).unwrap();
        }
        me.doc
            .get_map("doc")
            .insert("meta", l.meta.as_str())
            .unwrap();
        me.doc.get_map("doc").insert("format", FORMAT).unwrap();
        me.doc.commit();
        me
    }

    /// The whole current state.
    pub fn read(&self) -> LDoc {
        let mut d = self.read_head();
        d.body = self.read_children(TreeParentId::Root);
        d
    }

    /// A branch: a copy with its own peer that can diverge and merge back.
    pub fn fork(&mut self, peer: Peer) -> Self {
        self.doc.commit();
        let doc = self.doc.fork();
        configure(&doc);
        doc.set_peer_id(peer).expect("peer id");
        Self::wrap(doc)
    }

    /// Bring in everything `other` has that we don't.
    pub fn merge(&mut self, other: &mut Self) {
        self.doc.commit();
        other.doc.commit();
        let bytes = other
            .doc
            .export(ExportMode::updates(&self.doc.oplog_vv()))
            .expect("export updates");
        self.doc.import(&bytes).expect("import");
    }

    /// Everything, history included.
    pub fn save(&mut self) -> Vec<u8> {
        self.doc.commit();
        self.doc.export(ExportMode::Snapshot).expect("snapshot")
    }

    /// Open saved bytes. Damaged or foreign bytes are an error, not a panic:
    /// a stored snapshot is the one input that can be cut off half way.
    pub fn load(bytes: &[u8], peer: Peer) -> Result<Self, String> {
        let doc = LoroDoc::new();
        configure(&doc);
        doc.import(bytes).map_err(|e| format!("snapshot: {e}"))?;
        doc.set_peer_id(peer).map_err(|e| e.to_string())?;
        if let Some(loro::ValueOrContainer::Value(LoroValue::I64(f))) =
            doc.get_map("doc").get("format")
            && f > FORMAT
        {
            return Err(format!(
                "this document is in format {f}, newer than this version of skriv reads ({FORMAT})"
            ));
        }
        Ok(Self::wrap(doc))
    }

    /// End the current transaction.
    pub fn commit(&mut self) {
        self.doc.commit();
    }

    /// Record who this peer is, so attribution can name them.
    pub fn set_author(&mut self, name: &str) {
        let peer = self.doc.peer_id().to_string();
        self.doc.get_map("authors").insert(&peer, name).unwrap();
    }

    /// Who inserted the character at `pos` in paragraph `pid`.
    pub fn author_at(&self, pid: &str, pos: usize) -> Option<String> {
        let (_, t, m, _) = self.extent(pid)?;
        let peer = t.get_editor_at_unicode_pos(m + 1 + pos)?;
        get_str(&self.doc.get_map("authors"), &peer.to_string())
    }

    pub fn para_len(&self, pid: &str) -> Option<usize> {
        Some(self.extent(pid)?.3)
    }

    /// The current text of a paragraph, as runs.
    pub fn para(&self, pid: &str) -> Option<Para> {
        // Only the paragraph's own stretch of the text is read.
        let (_, t, m, len) = self.extent(pid)?;
        let delta = t
            .slice_delta(m, m + 1 + len, loro::cursor::PosType::Unicode)
            .ok()?;
        items_of(delta, m).into_iter().find_map(|i| match i.node {
            LNode::Para(p) if p.id == pid => Some(p),
            _ => None,
        })
    }

    pub fn insert_text(&mut self, pid: &str, pos: usize, text: &str) -> bool {
        let Some((_, t, m, len)) = self.extent(pid) else {
            return false;
        };
        t.insert(m + 1 + pos.min(len), text).is_ok()
    }

    pub fn delete_text(&mut self, pid: &str, pos: usize, len: usize) -> bool {
        let Some((_, t, m, n)) = self.extent(pid) else {
            return false;
        };
        let pos = pos.min(n);
        t.delete(m + 1 + pos, len.min(n - pos)).is_ok()
    }

    /// Replace each of `ranges` (`start..end` in the paragraph: ascending,
    /// not overlapping) with `text`; each replacement takes the formatting
    /// of the first character it replaces.
    pub fn replace_ranges(&mut self, pid: &str, ranges: &[(usize, usize)], text: &str) -> bool {
        let Some((_, t, m, n)) = self.extent(pid) else {
            return false;
        };
        let base = m + 1;
        let len = text.chars().count();
        for &(s, e) in ranges.iter().rev() {
            let (s, e) = (s.min(n), e.min(n));
            if e <= s {
                continue;
            }
            if len == 0 {
                if t.delete(base + s, e - s).is_err() {
                    return false;
                }
                continue;
            }
            let link = t
                .slice_delta(base + s, base + s + 1, loro::cursor::PosType::Unicode)
                .ok()
                .into_iter()
                .flatten()
                .find_map(|d| match d {
                    TextDelta::Insert { attributes, .. } => {
                        attributes.and_then(|a| a.get("link").cloned())
                    }
                    _ => None,
                });
            let ok =
                t.splice(base + s + 1, e - s - 1, text).is_ok() && t.delete(base + s, 1).is_ok();
            if !ok {
                return false;
            }
            if let Some(v) = link {
                let _ = t.mark(base + s..base + s + len, "link", v);
            }
        }
        true
    }

    /// Set (or with `None` remove) a mark on `start..end`.
    pub fn mark(
        &mut self,
        pid: &str,
        start: usize,
        end: usize,
        key: &str,
        value: Option<&str>,
    ) -> bool {
        let Some((_, t, m, n)) = self.extent(pid) else {
            return false;
        };
        let (start, end) = (m + 1 + start.min(n), m + 1 + end.min(n));
        if start >= end {
            return false;
        }
        match value {
            Some(v) => t.mark(start..end, &esc(key), v).is_ok(),
            None => t.unmark(start..end, &esc(key)).is_ok(),
        }
    }

    pub fn set_para_prop(&mut self, pid: &str, key: &str, value: Option<&str>) -> bool {
        let Some((_, t, m, _)) = self.extent(pid) else {
            return false;
        };
        let k = format!("{PARA}{}", esc(key));
        match value {
            Some(v) => t.mark(m..m + 1, &k, v).is_ok(),
            None => t.unmark(m..m + 1, &k).is_ok(),
        }
    }

    /// A container's own properties (`text:name` of a section, say).
    pub fn set_container_prop(&mut self, id: &str, key: &str, value: Option<&str>) -> bool {
        if let Some(n) = self.node(id) {
            let Some(p) = get_map(&self.meta(n), "p") else {
                return false;
            };
            return match value {
                Some(v) => p.insert(key, v).is_ok(),
                None => p.delete(key).is_ok(),
            };
        }
        self.set_para_prop(id, key, value)
    }

    /// Press Enter at `pos`: the text after it becomes paragraph `new_id`.
    pub fn split_para(&mut self, pid: &str, pos: usize, new_id: &str) -> bool {
        let Some((flow, t, m, n)) = self.extent(pid) else {
            return false;
        };
        let Some(p) = self.para(pid) else {
            return false;
        };
        let at = m + 1 + pos.min(n);
        // Only a marker goes in; the tail stays where it is.
        t.insert(at, &MARKER.to_string()).unwrap();
        t.mark(at..at + 1, "pid", new_id).unwrap();
        for (k, v) in p.props.iter().filter(|(k, _)| *k != "@h") {
            t.mark(at..at + 1, &format!("{PARA}{}", esc(k)), v.as_str())
                .unwrap();
        }
        if let Some(c) = t.get_cursor(at, Side::Middle)
            && let Some(root) = self.root_of(flow)
        {
            self.paras
                .borrow_mut()
                .insert(new_id.to_owned(), (flow, c, root));
            self.fresh.borrow_mut().insert(flow, t.len_unicode());
            self.marker_pos.borrow_mut().insert(new_id.to_owned(), at);
        }
        true
    }

    /// Insert a new paragraph after block `after` (a sibling at any level).
    pub fn insert_para_after(&mut self, after: &str, para: &Para) -> bool {
        let node = LNode::Para(para.clone());
        if let Some((flow, t, m, n)) = self.extent(after) {
            write_items(&t, m + 1 + n, &[&node]);
            if let Some(c) = t.get_cursor(m + 1 + n, Side::Middle)
                && let Some(root) = self.root_of(flow)
            {
                self.paras
                    .borrow_mut()
                    .insert(para.id.clone(), (flow, c, root));
                self.fresh.borrow_mut().insert(flow, t.len_unicode());
                self.marker_pos
                    .borrow_mut()
                    .insert(para.id.clone(), m + 1 + n);
            }
            return true;
        }
        let Some(a) = self.node(after) else {
            return false;
        };
        let tree = self.tree();
        let Some(parent) = tree.parent(a) else {
            return false;
        };
        let idx = tree
            .children(parent)
            .unwrap_or_default()
            .iter()
            .position(|x| *x == a)
            .unwrap_or(0);
        self.write_flow(parent, idx + 1, &[&node]);
        self.refresh();
        true
    }

    /// Delete a paragraph, section or table.
    pub fn delete_block(&mut self, id: &str) -> bool {
        if let Some(n) = self.node(id) {
            return self.tree().delete(n).is_ok();
        }
        let hidden = self.dups.borrow().get(id).cloned().unwrap_or_default();
        let Some((_, t, m, n)) = self.extent(id) else {
            return false;
        };
        let ok = t.delete(m, n + 1).is_ok();
        // The copies hidden behind it go too, or they would show again.
        for (f, c) in &hidden[..hidden.len().saturating_sub(1)] {
            if self.alive(*f)
                && let Some(t) = get_text(&self.meta(*f), "t")
                && let Ok(q) = self.doc.get_cursor_pos(c)
                && self.marker_at(&t, q.current.pos, id)
            {
                let at = q.current.pos;
                let end = marker_after(&t, at + 1, t.len_unicode()).unwrap_or(t.len_unicode());
                let _ = t.delete(at, end - at);
            }
        }
        ok
    }

    /// Move a block (typically a section) to just after block `after`.
    pub fn move_block_after(&mut self, id: &str, after: &str) -> bool {
        // Paragraphs move by copy and delete.
        if self.node(id).is_none() {
            let Some(p) = self.para(id) else { return false };
            if !self.delete_block(id) {
                return false;
            }
            return self.insert_para_after(after, &p);
        }
        let n = self.node(id).unwrap();
        if let Some(a) = self.node(after) {
            return self.tree().mov_after(n, a).is_ok();
        }
        // After a paragraph: split its flow there, then move after the first half.
        let Some((flow, t, m, len)) = self.extent(after) else {
            return false;
        };
        self.split_flow(flow, &t, m + 1 + len);
        self.tree().mov_after(n, flow).is_ok()
    }

    pub fn table(&self, tid: &str) -> Option<LTable> {
        let n = self.node(tid)?;
        let m = self.meta(n);
        let props = get_map(&m, "p").map(|p| read_props(&p)).unwrap_or_default();
        Some(self.read_table(n, tid.to_owned(), props))
    }

    /// Insert a row with its cells (one per current column, keyed by column ID).
    pub fn insert_row_raw(
        &mut self,
        tid: &str,
        index: usize,
        row: (&str, &Props),
        cells: &[(String, LCell)],
    ) -> bool {
        let Some(n) = self.node(tid) else {
            return false;
        };
        let m = self.meta(n);
        let (Some(rows), Some(rp)) = (get_mlist(&m, "rows"), get_map(&m, "rp")) else {
            return false;
        };
        rows.insert(index.min(rows.len()), row.0).unwrap();
        write_props(&rp.insert_container(row.0, LoroMap::new()).unwrap(), row.1);
        for (col, c) in cells {
            self.write_cell(n, row.0, col, c);
        }
        true
    }

    /// A row whose cells copy their neighbours' styles.
    pub fn insert_row(&mut self, tid: &str, index: usize, row_id: &str) -> bool {
        let Some(t) = self.table(tid) else {
            return false;
        };
        let like = index
            .min(t.rows.len())
            .saturating_sub(1)
            .min(t.rows.len().saturating_sub(1));
        let mut props = t.rows.get(like).map(|r| r.1.clone()).unwrap_or_default();
        props.remove("@group");
        let cells = t
            .cols
            .iter()
            .enumerate()
            .map(|(ci, (cid, _))| {
                let n = t.cells.get(like).and_then(|r| r.get(ci));
                (cid.clone(), new_cell(&format!("{row_id}|{cid}"), n))
            })
            .collect::<Vec<_>>();
        self.insert_row_raw(tid, index, (row_id, &props), &cells)
    }

    pub fn delete_row(&mut self, tid: &str, row_id: &str) -> bool {
        self.delete_line(tid, row_id, "rows", "r")
    }

    /// Insert a column with its cells (one per current row, keyed by row ID).
    pub fn insert_col_raw(
        &mut self,
        tid: &str,
        index: usize,
        col: (&str, &Props),
        cells: &[(String, LCell)],
    ) -> bool {
        let Some(n) = self.node(tid) else {
            return false;
        };
        let m = self.meta(n);
        let (Some(cols), Some(cp)) = (get_mlist(&m, "cols"), get_map(&m, "cp")) else {
            return false;
        };
        cols.insert(index.min(cols.len()), col.0).unwrap();
        write_props(&cp.insert_container(col.0, LoroMap::new()).unwrap(), col.1);
        for (row, c) in cells {
            self.write_cell(n, row, col.0, c);
        }
        true
    }

    /// A column of the given width whose cells copy their neighbours' styles.
    pub fn insert_col(&mut self, tid: &str, index: usize, col_id: &str, width: &str) -> bool {
        let Some(t) = self.table(tid) else {
            return false;
        };
        let like = index.min(t.cols.len()).saturating_sub(1);
        let mut props = Props::new();
        props.insert("@width".into(), width.into());
        if let Some((_, p)) = t.cols.get(like)
            && let Some(g) = p.get("@group")
        {
            props.insert("@group".into(), g.clone());
        }
        let cells = t
            .rows
            .iter()
            .enumerate()
            .map(|(ri, (rid, _))| {
                let n = t.cells.get(ri).and_then(|r| r.get(like));
                (rid.clone(), new_cell(&format!("{rid}|{col_id}"), n))
            })
            .collect::<Vec<_>>();
        self.insert_col_raw(tid, index, (col_id, &props), &cells)
    }

    pub fn delete_col(&mut self, tid: &str, col_id: &str) -> bool {
        self.delete_line(tid, col_id, "cols", "c")
    }

    /// Type into a cell's first paragraph, creating the cell if a concurrent
    /// row and column insert left it without one.
    pub fn cell_insert_text(
        &mut self,
        tid: &str,
        row_id: &str,
        col_id: &str,
        pos: usize,
        text: &str,
    ) -> bool {
        let Some(n) = self.node(tid) else {
            return false;
        };
        let peer = self.doc.peer_id();
        let cell = match self
            .cell_nodes(n)
            .get(&(row_id.to_owned(), col_id.to_owned()))
        {
            Some(v) => v[0],
            None => {
                let c = LCell {
                    id: format!("{row_id}|{col_id}|{peer}"),
                    ..Default::default()
                };
                self.write_cell(n, row_id, col_id, &c)
            }
        };
        let tree = self.tree();
        let flow = tree
            .children(TreeParentId::Node(cell))
            .unwrap_or_default()
            .into_iter()
            .find(|c| self.kind(*c).as_deref() == Some("flow"));
        let flow = match flow {
            Some(f) => f,
            None => self.write_flow(TreeParentId::Node(cell), 0, &[]),
        };
        let Some(t) = get_text(&self.meta(flow), "t") else {
            return false;
        };
        let items = read_items(&t);
        let (m, len) = match items.iter().position(|i| matches!(i.node, LNode::Para(_))) {
            Some(i) => {
                let start = items[i].start;
                let end = items
                    .get(i + 1)
                    .map(|x| x.start)
                    .unwrap_or_else(|| t.len_unicode());
                (start, end - start - 1)
            }
            None => {
                let p = LNode::Para(Para {
                    id: format!("{row_id}|{col_id}|p{peer}"),
                    ..Default::default()
                });
                write_items(&t, 0, &[&p]);
                (0, 0)
            }
        };
        t.insert(m + 1 + pos.min(len), text).is_ok()
    }
}

mod sync;
pub use sync::{Imported, LocalLog};
