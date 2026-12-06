// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Model ⇄ logical document, shared by both backends.
//!
//! [`import`] turns a [`Document`] into an [`LDoc`] for the CRDT, plus a
//! [`Baseline`]: what each node looked like at import, with its origin. The
//! baseline never enters the CRDT. [`export`] turns the CRDT's current
//! [`LDoc`] back into a [`Document`]. A node whose logical form equals its
//! baseline form gets its original model node back, origins and all, so the
//! ODT writer copies its source bytes. Everything else is marked dirty and
//! regenerated. This is how origins and slots live with a CRDT (ADR 0002,
//! ADR 0006): slots ride inside the CRDT as atomic JSON, origins stay outside
//! it, keyed by node ID against one source file, and "dirty" is re-derived at
//! export by comparison instead of being tracked.
//!
//! Direct formatting is decomposed: an automatic style becomes its parent
//! (named) style plus one property per entry (`Δ<property-set>|<attr>`), so
//! concurrent "bold" and "italic" on the same text both survive a merge.
//! Export re-derives automatic styles, reusing the original name when the
//! property set matches, and minting `P…`/`T…` names otherwise.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::Value;
use skriv_model::*;

use crate::logical::*;

const ORDER: &str = "@order";

/// The paragraph property that holds a style's tab stops: the source text of
/// its `style:tab-stops` element (also the element's name).
pub const TAB_STOPS: &str = "style:tab-stops";

// ---------------------------------------------------------------------------
// Styles: decomposition of automatic styles into parent + property delta.

/// A decomposed automatic style: its family, parent and own properties.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Sig {
    family: String,
    parent: Option<String>,
    delta: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
struct StyleIndex {
    by_name: HashMap<String, Sig>,
    by_sig: HashMap<Sig, String>,
    names: HashSet<String>,
}

fn decompose(s: &Style) -> Option<Sig> {
    if s.default {
        return None;
    }
    let family = s.family()?.to_owned();
    let mut delta = Vec::new();
    for a in s.attrs.iter() {
        match a.name.as_str() {
            "style:name" | "style:family" | "style:parent-style-name" => {}
            n => delta.push((format!("Δ@{n}"), a.value.clone())),
        }
    }
    for c in &s.children {
        match c {
            StyleChild::Props(p) if p.children.is_empty() => {
                for a in p.attrs.iter() {
                    delta.push((format!("Δ{}|{}", p.name, a.name), a.value.clone()));
                }
            }
            // Tab stops are an element, not an attribute: they ride as one
            // property holding the element's source text.
            StyleChild::Props(p) if p.name == "style:paragraph-properties" => {
                let mut stops = None;
                for slot in &p.children {
                    match slot.name.as_deref() {
                        Some(TAB_STOPS) if stops.is_none() => stops = Some(slot.raw.clone()),
                        None if slot.is_whitespace() => {}
                        _ => return None,
                    }
                }
                for a in p.attrs.iter() {
                    delta.push((format!("Δ{}|{}", p.name, a.name), a.value.clone()));
                }
                if let Some(raw) = stops {
                    delta.push((format!("Δ{}|{TAB_STOPS}", p.name), raw));
                }
            }
            _ => return None,
        }
    }
    delta.sort();
    Some(Sig {
        family,
        parent: s.parent().map(str::to_owned),
        delta,
    })
}

impl StyleIndex {
    fn new(styles: &Styles) -> Self {
        let mut ix = StyleIndex::default();
        for list in [
            &styles.named,
            &styles.content_automatic,
            &styles.styles_automatic,
        ] {
            for e in list {
                if let StyleEntry::Style(s) = e
                    && let Some(n) = s.name()
                {
                    ix.names.insert(n.to_owned());
                }
            }
        }
        for e in &styles.content_automatic {
            if let StyleEntry::Style(s) = e
                && let (Some(name), Some(sig)) = (s.name(), decompose(s))
            {
                ix.by_sig
                    .entry(sig.clone())
                    .or_insert_with(|| name.to_owned());
                ix.by_name.insert(name.to_owned(), sig);
            }
        }
        ix
    }
}

fn prop_rank(set: &str) -> u8 {
    match set {
        "style:graphic-properties" => 0,
        "style:table-properties" | "style:table-column-properties" => 1,
        "style:table-row-properties" | "style:table-cell-properties" => 2,
        "style:paragraph-properties" => 3,
        "style:text-properties" => 4,
        _ => 5,
    }
}

/// Automatic styles created at export, for direct formatting the source file
/// had no style for.
struct Minter {
    ix: StyleIndex,
    created: Vec<StyleEntry>,
}

impl Minter {
    fn resolve(
        &mut self,
        family: &str,
        parent: Option<&str>,
        delta: &BTreeMap<&str, &str>,
    ) -> String {
        let sig = Sig {
            family: family.to_owned(),
            parent: parent.map(str::to_owned),
            delta: delta
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        };
        if let Some(n) = self.ix.by_sig.get(&sig) {
            return n.clone();
        }
        let prefix = match family {
            "paragraph" => "P",
            "text" => "T",
            "table-column" => "Co",
            _ => "X",
        };
        let name = (1..)
            .map(|i| format!("{prefix}{i}"))
            .find(|n| !self.ix.names.contains(n))
            .expect("a free name");
        let mut attrs = Attrs::default();
        attrs.set("style:name", name.clone());
        attrs.set("style:family", family);
        if let Some(p) = parent {
            attrs.set("style:parent-style-name", p);
        }
        let mut sets: BTreeMap<(u8, &str), (Attrs, Vec<Slot>)> = BTreeMap::new();
        for (k, v) in delta {
            let k = &k["Δ".len()..];
            if let Some(a) = k.strip_prefix('@') {
                attrs.set(a, *v);
            } else if let Some((set, a)) = k.split_once('|') {
                let e = sets.entry((prop_rank(set), set)).or_default();
                if a == TAB_STOPS {
                    e.1.push(Slot::odf(Some(TAB_STOPS), *v));
                } else {
                    e.0.set(a, *v);
                }
            }
        }
        let children = sets
            .into_iter()
            .map(|((_, set), (attrs, children))| {
                StyleChild::Props(PropertySet {
                    meta: NodeMeta::new(),
                    name: set.to_owned(),
                    attrs,
                    children,
                })
            })
            .collect();
        self.created.push(StyleEntry::Style(Style {
            meta: NodeMeta::new(),
            default: false,
            attrs,
            children,
        }));
        self.ix.names.insert(name.clone());
        self.ix.by_sig.insert(sig, name.clone());
        name
    }
}

// ---------------------------------------------------------------------------
// JSON for things the CRDT carries but doesn't edit.

/// Origins are byte offsets into one source file; they must not enter the
/// CRDT. Strip them (and the dirty flags) from anything serialised into it.
fn strip(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                match k.as_str() {
                    "origin" => *x = Value::Null,
                    // No origin: everything is written from the model.
                    "dirty" => *x = Value::Bool(true),
                    "descendants_dirty" | "stamp_id" | "children_changed" => {
                        *x = Value::Bool(false)
                    }
                    _ => strip(x),
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(strip),
        _ => {}
    }
}

/// A style as the CRDT's style map holds it (an editor adding a style
/// writes it in the same form the import does).
pub fn style_json(e: &StyleEntry) -> String {
    to_json(e)
}

/// An inline object as the CRDT holds it (the `obj` mark's value).
pub fn object_json(i: &Inline) -> String {
    to_json(i)
}

/// The inline object an `obj` mark holds.
pub fn parse_object(json: &str) -> Option<Inline> {
    from_json(json)
}

fn to_json<T: serde::Serialize>(t: &T) -> String {
    let mut v = serde_json::to_value(t).expect("model serialises");
    strip(&mut v);
    v.to_string()
}

fn from_json<T: serde::de::DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_str(s).ok()
}

// ---------------------------------------------------------------------------
// Properties.

fn attrs_to_props(attrs: &Attrs) -> Props {
    let mut p = Props::new();
    let mut order = Vec::new();
    for a in attrs.iter() {
        p.insert(a.name.clone(), a.value.clone());
        order.push(a.name.as_str());
    }
    if !order.is_empty() {
        p.insert(ORDER.into(), order.join(" "));
    }
    p
}

/// ODF attributes from props: source order first, then new ones.
fn props_to_attrs(p: &Props, overrides: &[(&str, Option<String>)]) -> Attrs {
    let mut out = Attrs::default();
    let over = |name: &str| {
        overrides
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
    };
    let plain = |k: &str| !k.starts_with('@') && !k.starts_with('Δ');
    if let Some(order) = p.get(ORDER) {
        for name in order.split(' ').filter(|n| !n.is_empty()) {
            let v = match over(name) {
                Some(v) => v,
                None => p.get(name).cloned(),
            };
            if let Some(v) = v {
                out.0.push(Attr {
                    name: name.to_owned(),
                    value: v,
                });
            }
        }
    }
    for (k, v) in p {
        if plain(k) && out.get(k).is_none() && over(k).is_none() {
            out.set(k, v.clone());
        }
    }
    for (k, v) in overrides {
        if let Some(v) = v
            && out.get(k).is_none()
        {
            out.set(k, v.clone());
        }
    }
    out
}

fn delta_of(p: &BTreeMap<String, String>) -> BTreeMap<&str, &str> {
    p.iter()
        .filter(|(k, _)| k.starts_with('Δ'))
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}

// ---------------------------------------------------------------------------
// The baseline: what each node was at import, and the node itself.

#[derive(Clone, Debug, Default)]
pub struct Baseline {
    paras: HashMap<String, (Para, Paragraph)>,
    embeds: HashMap<String, (String, Block)>,
    /// Footnotes and endnotes by node ID: their JSON as the CRDT holds it
    /// and the note as read, so a note nobody edited is written from its
    /// source bytes (its origin does not travel in the JSON).
    notes: HashMap<String, (String, Note)>,
    /// Text boxes whose paragraphs live in the CRDT's notes container, by
    /// the text box's ID: the frame's JSON as the CRDT holds it (without
    /// the paragraphs) and the frame as read, so a box nobody edited is
    /// written from its source bytes. Their body paragraphs are in
    /// `note_bodies` and the citing paragraphs' `para_notes`, like a note's.
    frames: HashMap<String, (String, Frame)>,
    /// Notes whose body paragraphs live in the CRDT's notes container: note
    /// ID → the IDs of the body paragraphs as read.
    note_bodies: HashMap<String, Vec<String>>,
    /// Paragraph ID → the IDs of the notes it cites.
    para_notes: HashMap<String, Vec<String>>,
    containers: HashMap<String, (Props, NodeMeta, Vec<Sig1>)>,
    /// Headers and footers of the master pages as read, by container ID:
    /// whether shown, and the IDs of their paragraphs.
    masters: HashMap<String, (bool, Vec<String>)>,
    tables: HashMap<String, (LTable, Table)>,
    rows: HashMap<String, (Props, Vec<LCell>, TableRow)>,
    cells: HashMap<String, (LCell, TableCell)>,
    /// Column groups by `(column props)`: the original column element.
    cols: HashMap<String, (Props, usize, TableColumn)>,
    groups: HashMap<(String, String), TableGroup>,
    styles: BTreeMap<String, (String, StyleEntry)>,
    /// Keys of styles the file has that the CRDT's style map doesn't: the
    /// automatic styles an earlier save minted for direct formatting. The
    /// nodes written with them name them, so they are part of the styles.
    extra: BTreeSet<String>,
    meta: (String, Meta),
}

impl Baseline {
    /// Spike 4 (file mode): make a file that came back from another program
    /// the source file. `self` is the baseline imported from that file (with
    /// its nodes renamed to skriv's IDs); `l` is skriv's state after the
    /// import. Wherever skriv's form of a node is equivalent to the file's
    /// (`same`: the same content, spelled differently), record skriv's form,
    /// so the next export copies the file's own XML for every node nobody
    /// touched instead of regenerating it. Returns how many nodes adopted.
    ///
    /// Rows, columns and cells are passed to `same` as containers of kind
    /// `@row`, `@col` and `@cell` (properties, and a cell's blocks).
    pub fn adopt(&mut self, l: &LDoc, same: &dyn Fn(&LNode, &LNode) -> bool) -> usize {
        fn bare(kind: &str, props: &Props, children: Vec<LNode>) -> LNode {
            LNode::Container {
                id: String::new(),
                kind: kind.into(),
                props: props.clone(),
                children,
            }
        }
        fn walk(
            b: &mut Baseline,
            v: &[LNode],
            same: &dyn Fn(&LNode, &LNode) -> bool,
            n: &mut usize,
        ) {
            for node in v {
                match node {
                    LNode::Para(p) => {
                        if let Some((bp, _)) = b.paras.get_mut(&p.id)
                            && bp != p
                            && same(&LNode::Para(bp.clone()), node)
                        {
                            *bp = p.clone();
                            *n += 1;
                        }
                    }
                    LNode::Embed { id, json } => {
                        if let Some((bj, _)) = b.embeds.get_mut(id)
                            && bj != json
                            && same(
                                &LNode::Embed {
                                    id: id.clone(),
                                    json: bj.clone(),
                                },
                                node,
                            )
                        {
                            *bj = json.clone();
                            *n += 1;
                        }
                    }
                    LNode::Container {
                        id,
                        kind,
                        props,
                        children,
                    } => {
                        if let Some((bp, _, _)) = b.containers.get_mut(id)
                            && bp != props
                            && same(&bare(kind, bp, vec![]), &bare(kind, props, vec![]))
                        {
                            *bp = props.clone();
                            *n += 1;
                        }
                        walk(b, children, same, n);
                    }
                    LNode::Table(t) => {
                        let t = normalize_spans(t);
                        for (ri, (rid, rp)) in t.rows.iter().enumerate() {
                            if let Some((bp, bc, _)) = b.rows.get_mut(rid) {
                                let cells = &t.cells[ri];
                                let ok = bc.len() == cells.len()
                                    && same(&bare("@row", bp, vec![]), &bare("@row", rp, vec![]))
                                    && bc.iter().zip(cells).all(|(x, y)| {
                                        same(
                                            &bare("@cell", &x.props, x.blocks.clone()),
                                            &bare("@cell", &y.props, y.blocks.clone()),
                                        )
                                    });
                                if ok && (bp != rp || bc != cells) {
                                    *bp = rp.clone();
                                    *bc = cells.clone();
                                    *n += 1;
                                }
                            }
                            for c in &t.cells[ri] {
                                if let Some((bc, _)) = b.cells.get_mut(&c.id)
                                    && bc != c
                                    && same(
                                        &bare("@cell", &bc.props, bc.blocks.clone()),
                                        &bare("@cell", &c.props, c.blocks.clone()),
                                    )
                                {
                                    *bc = c.clone();
                                    *n += 1;
                                }
                                walk(b, &c.blocks, same, n);
                            }
                        }
                        for (cid, cp) in &t.cols {
                            let src = cp.get("@rep").cloned().unwrap_or_else(|| cid.clone());
                            if let Some((bp, _, _)) = b.cols.get_mut(&src)
                                && bp != cp
                                && same(&bare("@col", bp, vec![]), &bare("@col", cp, vec![]))
                            {
                                *bp = cp.clone();
                                *n += 1;
                            }
                        }
                        if let Some((bt, _)) = b.tables.get_mut(&t.id)
                            && *bt != t
                            && same(&LNode::Table(bt.clone()), &LNode::Table(t.clone()))
                        {
                            *bt = t.clone();
                            *n += 1;
                        }
                    }
                }
            }
        }
        let mut n = 0;
        walk(self, &l.body, same, &mut n);
        n
    }
}

impl Baseline {
    /// A file was written from the CRDT's state `l` and read again (its
    /// nodes renamed to the CRDT's IDs): make it the source file. `self` is
    /// the baseline imported from it. Because the file *is* `l`, every
    /// node's form is recorded as the CRDT's own (an edited node written out
    /// and read back may be spelled a little differently, and must not count
    /// as changed), and the styles are keyed as the CRDT keys them. The
    /// next export then copies every node nobody touches from the new file.
    pub fn rebase(&mut self, l: &LDoc) {
        self.adopt(l, &|_, _| true);
        self.rekey_styles(&l.styles);
        // Notes and text boxes: the JSON the CRDT holds, for those of the
        // same ID.
        for p in l.paras() {
            for r in &p.runs {
                let Some(json) = r.marks.get("obj") else {
                    continue;
                };
                match from_json::<Inline>(json) {
                    Some(Inline::Note(n)) => {
                        if let Some(e) = self.notes.get_mut(&n.meta.id.0) {
                            e.0 = json.clone();
                        }
                    }
                    Some(Inline::Frame(f)) => {
                        if let Some(tb) = f.stripped_box()
                            && let Some(e) = self.frames.get_mut(&tb.meta.id.0)
                        {
                            e.0 = json.clone();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Key the styles as the CRDT's style map does (`keep`: key → JSON).
    /// A file read again numbers its styles by position, which differs from
    /// the CRDT's keys where styles were added; styles are matched by
    /// content. Styles the CRDT doesn't hold (automatic ones minted at
    /// export) stay under their own keys.
    fn rekey_styles(&mut self, keep: &BTreeMap<String, String>) {
        let mut have = std::mem::take(&mut self.styles);
        let mut by_json: HashMap<String, Vec<String>> = HashMap::new();
        for (k, (j, _)) in &have {
            by_json.entry(j.clone()).or_default().push(k.clone());
        }
        // Same key, same content: as it is.
        for (k, j) in keep {
            if have.get(k).is_some_and(|(hj, _)| hj == j)
                && let Some(e) = have.remove(k)
            {
                self.styles.insert(k.clone(), e);
            }
        }
        // The rest by content, in order.
        for (k, j) in keep {
            if self.styles.contains_key(k) {
                continue;
            }
            for src in by_json.get(j).into_iter().flatten() {
                if let Some(e) = have.remove(src) {
                    self.styles.insert(k.clone(), e);
                    break;
                }
            }
        }
        // Still unmatched (the same style, spelled differently after a
        // round trip): by family and name.
        let ident = |e: &StyleEntry| match e {
            StyleEntry::Style(s) => s
                .name()
                .map(|n| (0u8, s.family().unwrap_or("").to_owned(), n.to_owned())),
            StyleEntry::List(l) => l.name().map(|n| (1u8, String::new(), n.to_owned())),
            StyleEntry::Opaque(_) => None,
        };
        for (k, j) in keep {
            if self.styles.contains_key(k) {
                continue;
            }
            let Some(want) = from_json::<StyleEntry>(j).as_ref().and_then(ident) else {
                continue;
            };
            let scope = k.split_once(':').map(|(s, _)| s);
            let found = have
                .iter()
                .find(|(hk, (_, e))| {
                    hk.split_once(':').map(|(s, _)| s) == scope && ident(e).as_ref() == Some(&want)
                })
                .map(|(hk, _)| hk.clone());
            if let Some(hk) = found
                && let Some(mut e) = have.remove(&hk)
            {
                e.0 = j.clone();
                self.styles.insert(k.clone(), e);
            }
        }
        self.extra.clear();
        for (k, e) in have {
            if !keep.contains_key(&k) {
                self.extra.insert(k.clone());
                self.styles.insert(k, e);
            }
        }
    }

    fn origins(&self) -> HashMap<&str, Origin> {
        let mut m = HashMap::new();
        for (id, (_, p)) in &self.paras {
            if let Some(o) = p.meta.origin {
                m.insert(id.as_str(), o);
            }
        }
        for (id, (_, b)) in &self.embeds {
            if let Some(o) = block_origin(b) {
                m.insert(id.as_str(), o);
            }
        }
        for (id, (_, meta, _)) in &self.containers {
            if let Some(o) = meta.origin {
                m.insert(id.as_str(), o);
            }
        }
        for (id, (_, t)) in &self.tables {
            if let Some(o) = t.meta.origin {
                m.insert(id.as_str(), o);
            }
        }
        for (id, (_, _, r)) in &self.rows {
            if let Some(o) = r.meta.origin {
                m.insert(id.as_str(), o);
            }
        }
        for (id, (_, c)) in &self.cells {
            if let Some(o) = c.meta.origin {
                m.insert(id.as_str(), o);
            }
        }
        for (id, (_, _, c)) in &self.cols {
            if let Some(o) = c.meta.origin {
                m.insert(id.as_str(), o);
            }
        }
        m
    }
}

fn block_origin(b: &Block) -> Option<Origin> {
    match b {
        Block::Paragraph(p) => p.meta.origin,
        Block::List(l) => l.meta.origin,
        Block::Table(t) => t.meta.origin,
        Block::Section(s) => s.meta.origin,
        Block::TrackedChanges(t) => t.meta.origin,
        Block::Opaque(_) => None,
    }
}

// ---------------------------------------------------------------------------
// Import.

struct Importer<'a> {
    ix: &'a StyleIndex,
    base: Baseline,
    embeds: usize,
    /// One `note` container per note whose body is all paragraphs (and per
    /// text box: its paragraphs, see `Frame::live_box`).
    note_conts: Vec<LNode>,
    /// Take the paragraphs of text boxes out into containers (not in the
    /// headers and footers, which have no container for them).
    split_boxes: bool,
}

/// The ID of the top-level container holding the notes' bodies, and its kind.
pub const NOTES_KIND: &str = "notes";
pub const NOTES_ID: &str = "skriv:notes";

/// The kind of the container holding one note's body paragraphs.
pub const NOTE_KIND: &str = "note";

/// The top-level container holding the headers and footers of the master
/// pages (after the notes), its ID, and the kind of each of them: an `hf`
/// container per master page slot, its children the paragraphs.
pub const MASTERS_KIND: &str = "masters";
pub const MASTERS_ID: &str = "skriv:masters";
pub const HF_KIND: &str = "hf";
/// Prefix of the style-map keys that hold a page layout's edited
/// properties, `playout:<layout name>`: a JSON object, attribute → value
/// (null: removed).
pub const LAYOUT_KEY: &str = "playout:";

/// The ID of the `hf` container of master page `master`'s `slot`
/// (`header`, `footer-first`, …).
pub fn hf_id(master: &str, slot: &str) -> String {
    format!("hf:{master}|{slot}")
}

/// An edited header or footer, for the writer: see [`Exported::hf`].
#[derive(Clone, Debug)]
pub struct HfEdit {
    pub master: String,
    pub slot: String,
    pub display: bool,
    /// `None`: the element is not in the file.
    pub blocks: Option<Vec<Block>>,
}

/// The headers and footers of `masters` that the CRDT can edit (the ones
/// that are paragraphs only), as the `masters` container, remembered in
/// `base`. `styles` are the document's.
pub fn import_masters(
    masters: &[MasterPage],
    styles: &Styles,
    base: &mut Baseline,
) -> Option<LNode> {
    let ix = StyleIndex::new(styles);
    let mut imp = Importer {
        ix: &ix,
        base: std::mem::take(base),
        embeds: 0,
        note_conts: Vec::new(),
        split_boxes: false,
    };
    let mut conts = Vec::new();
    for m in masters {
        for (slot, hf) in [
            ("header", &m.header),
            ("header-left", &m.header_left),
            ("header-first", &m.header_first),
            ("footer", &m.footer),
            ("footer-left", &m.footer_left),
            ("footer-first", &m.footer_first),
        ] {
            let Some(hf) = hf else { continue };
            let editable = hf.blocks.iter().all(|b| match b {
                Block::Paragraph(_) => true,
                Block::Opaque(s) => s.name.is_none() && s.raw.trim().is_empty(),
                _ => false,
            });
            if !editable || !hf.blocks.iter().any(|b| matches!(b, Block::Paragraph(_))) {
                continue;
            }
            let mut kids = Vec::new();
            let mut ids = Vec::new();
            for b in &hf.blocks {
                if let Block::Paragraph(p) = b {
                    ids.push(p.meta.id.0.clone());
                    kids.push(LNode::Para(imp.para(p)));
                }
            }
            let id = hf_id(&m.name, slot);
            imp.base.masters.insert(id.clone(), (hf.display, ids));
            let mut props = Props::new();
            props.insert("@master".into(), m.name.clone());
            props.insert("@slot".into(), slot.into());
            if !hf.display {
                props.insert("@display".into(), "0".into());
            }
            conts.push(LNode::Container {
                id,
                kind: HF_KIND.into(),
                props,
                children: kids,
            });
        }
    }
    *base = imp.base;
    (!conts.is_empty()).then(|| LNode::Container {
        id: MASTERS_ID.into(),
        kind: MASTERS_KIND.into(),
        props: Props::new(),
        children: conts,
    })
}

/// A note's body can live in the CRDT as paragraphs when it holds nothing
/// but (at least one) paragraph.
fn splittable(n: &Note) -> bool {
    !n.body.blocks.is_empty()
        && n.body
            .blocks
            .iter()
            .all(|b| matches!(b, Block::Paragraph(_)))
}

/// The note without its body paragraphs, as the `obj` mark's JSON.
fn stripped_json(n: &Note) -> String {
    let mut s = n.clone();
    s.body.blocks.clear();
    to_json(&Inline::Note(s))
}

/// The frame without its text box's paragraphs, as the `obj` mark's JSON.
fn stripped_frame_json(f: &Frame) -> String {
    let mut s = f.clone();
    for c in &mut s.children {
        if let FrameChild::TextBox(tb) = c {
            // A caption's picture stays in the frame, in a stub paragraph;
            // the caption's text goes into the store.
            let stub = tb.blocks.iter().find_map(|b| {
                let Block::Paragraph(p) = b else { return None };
                let i = Frame::caption_slot(p)?;
                let above = i != 0;
                Some((p.content[i].clone(), above, p.meta.clone()))
            });
            tb.blocks.clear();
            if let Some((inner, above, meta)) = stub {
                tb.blocks.push(caption_stub(meta, inner, above));
            }
        }
    }
    to_json(&Inline::Frame(s))
}

/// The stub paragraph that keeps a caption's picture in the frame while the
/// caption's text is in the store. `meta` is the paragraph's own when there
/// is one: the stub is part of the seed, so its ID must not be random.
pub fn caption_stub(meta: NodeMeta, inner: Inline, above: bool) -> Block {
    let mut attrs = Attrs::default();
    attrs.set("skriv:stub", if above { "above" } else { "below" });
    Block::Paragraph(Paragraph {
        meta,
        heading: false,
        attrs,
        content: vec![inner],
    })
}

/// `p` without its caption picture (the picture rides in the frame's stub).
fn without_caption_picture(p: &Paragraph) -> Paragraph {
    let mut q = p.clone();
    if let Some(i) = Frame::caption_slot(p) {
        q.content.remove(i);
    }
    q
}

/// Turn a model document into the logical document a CRDT stores.
pub fn import(doc: &Document) -> (LDoc, Baseline) {
    let ix = StyleIndex::new(&doc.styles);
    let mut imp = Importer {
        ix: &ix,
        base: Baseline::default(),
        embeds: 0,
        note_conts: Vec::new(),
        split_boxes: true,
    };
    let mut body: Vec<LNode> = doc.body.iter().map(|b| imp.block(b)).collect();
    if !imp.note_conts.is_empty() {
        body.push(LNode::Container {
            id: NOTES_ID.into(),
            kind: NOTES_KIND.into(),
            props: Props::new(),
            children: std::mem::take(&mut imp.note_conts),
        });
    }
    let mut styles = BTreeMap::new();
    for (scope, list) in [
        ("named", &doc.styles.named),
        ("auto", &doc.styles.content_automatic),
        ("sauto", &doc.styles.styles_automatic),
    ] {
        for (i, e) in list.iter().enumerate() {
            let key = format!("{scope}:{i:05}");
            let json = to_json(e);
            imp.base
                .styles
                .insert(key.clone(), (json.clone(), e.clone()));
            styles.insert(key, json);
        }
    }
    let meta = to_json(&doc.meta);
    imp.base.meta = (meta.clone(), doc.meta.clone());
    let mut l = LDoc { body, styles, meta };
    l.normalize();
    (l, imp.base)
}

/// The IDs of the notes cited in `v`, in order.
fn collect_notes(v: &[Inline], out: &mut Vec<String>) {
    for i in v {
        match i {
            Inline::Note(n) => out.push(n.meta.id.0.clone()),
            Inline::Frame(f) => {
                if let Some(tb) = f.live_box() {
                    out.push(tb.meta.id.0.clone());
                }
            }
            Inline::Span(s) | Inline::Link(s) => collect_notes(&s.content, out),
            _ => {}
        }
    }
}

impl Importer<'_> {
    fn embed(&mut self, b: &Block) -> LNode {
        self.embeds += 1;
        let id = match b.id() {
            Some(id) => id.0.clone(),
            None => format!("e{}", self.embeds),
        };
        let json = to_json(b);
        self.base
            .embeds
            .insert(id.clone(), (json.clone(), b.clone()));
        LNode::Embed { id, json }
    }

    fn container(
        &mut self,
        meta: &NodeMeta,
        kind: &str,
        attrs: &Attrs,
        children: Vec<LNode>,
        sig: Vec<Sig1>,
    ) -> LNode {
        let props = attrs_to_props(attrs);
        self.base
            .containers
            .insert(meta.id.0.clone(), (props.clone(), meta.clone(), sig));
        LNode::Container {
            id: meta.id.0.clone(),
            kind: kind.into(),
            props,
            children,
        }
    }

    fn block(&mut self, b: &Block) -> LNode {
        match b {
            Block::Paragraph(p) => LNode::Para(self.para(p)),
            Block::Section(s) => {
                let children = s.blocks.iter().map(|b| self.block(b)).collect();
                self.container(
                    &s.meta,
                    "section",
                    &s.attrs,
                    children,
                    blocks_sig(&s.blocks),
                )
            }
            Block::List(l) => {
                let mut children = Vec::new();
                for c in &l.children {
                    match c {
                        ListChild::Item(i) => {
                            let kids = i.blocks.iter().map(|b| self.block(b)).collect();
                            let kind = if i.header { "header" } else { "item" };
                            children.push(self.container(
                                &i.meta,
                                kind,
                                &i.attrs,
                                kids,
                                blocks_sig(&i.blocks),
                            ));
                        }
                        ListChild::Opaque(s) => {
                            children.push(self.embed(&Block::Opaque(s.clone())))
                        }
                    }
                }
                self.container(&l.meta, "list", &l.attrs, children, list_sig(&l.children))
            }
            Block::Table(t) => match self.table(t) {
                Some(lt) => LNode::Table(lt),
                None => self.embed(b),
            },
            Block::TrackedChanges(_) | Block::Opaque(_) => self.embed(b),
        }
    }

    fn para(&mut self, p: &Paragraph) -> Para {
        let mut props = attrs_to_props(&p.attrs);
        if p.heading {
            props.insert("@h".into(), "1".into());
        }
        if let Some(sn) = p.style_name()
            && let Some(sig) = self.ix.by_name.get(sn)
            && sig.family == "paragraph"
        {
            props.remove("text:style-name");
            if let Some(parent) = &sig.parent {
                props.insert("@style".into(), parent.clone());
            }
            for (k, v) in &sig.delta {
                props.insert(k.clone(), v.clone());
            }
        }
        let mut runs = Vec::new();
        self.inlines(&p.content, &BTreeMap::new(), &mut runs);
        let mut cited = Vec::new();
        collect_notes(&p.content, &mut cited);
        if !cited.is_empty() {
            self.base.para_notes.insert(p.meta.id.0.clone(), cited);
        }
        let mut para = Para {
            id: p.meta.id.0.clone(),
            props,
            runs,
        };
        para.normalize();
        self.base
            .paras
            .insert(para.id.clone(), (para.clone(), p.clone()));
        para
    }

    /// A note: its body paragraphs become a `note` container (when they
    /// are all paragraphs) and the object keeps the note without them.
    fn note(&mut self, n: &Note) -> String {
        let id = n.meta.id.0.clone();
        if !splittable(n) {
            let json = to_json(&Inline::Note(n.clone()));
            self.base.notes.insert(id, (json.clone(), n.clone()));
            return json;
        }
        let mut kids = Vec::new();
        let mut ids = Vec::new();
        for b in &n.body.blocks {
            if let Block::Paragraph(p) = b {
                ids.push(p.meta.id.0.clone());
                kids.push(LNode::Para(self.para(p)));
            }
        }
        self.note_conts.push(LNode::Container {
            id: id.clone(),
            kind: NOTE_KIND.into(),
            props: Props::new(),
            children: kids,
        });
        let json = stripped_json(n);
        self.base
            .notes
            .insert(id.clone(), (json.clone(), n.clone()));
        self.base.note_bodies.insert(id, ids);
        json
    }

    /// A frame with a plain text box: its paragraphs become a container
    /// (of the notes kind, under the text box's ID) and the object keeps the
    /// frame without them.
    fn frame(&mut self, f: &Frame) -> String {
        let Some(tb) = f.live_box() else {
            return to_json(&Inline::Frame(f.clone()));
        };
        let id = tb.meta.id.0.clone();
        let mut kids = Vec::new();
        let mut ids = Vec::new();
        for b in &tb.blocks {
            if let Block::Paragraph(p) = b {
                ids.push(p.meta.id.0.clone());
                kids.push(LNode::Para(self.para(&without_caption_picture(p))));
            }
        }
        self.note_conts.push(LNode::Container {
            id: id.clone(),
            kind: NOTE_KIND.into(),
            props: Props::new(),
            children: kids,
        });
        let json = stripped_frame_json(f);
        self.base
            .frames
            .insert(id.clone(), (json.clone(), f.clone()));
        self.base.note_bodies.insert(id, ids);
        json
    }

    fn inlines(&mut self, v: &[Inline], marks: &BTreeMap<String, String>, out: &mut Vec<Run>) {
        for i in v {
            match i {
                Inline::Text(t) if !t.text.contains(['\n', OBJ]) => out.push(Run {
                    text: t.text.clone(),
                    marks: marks.clone(),
                }),
                // Text holding a line break (pretty-printed indentation): the
                // white space around the break is an object, the rest stays
                // text people can edit (see `skriv_model::text_pieces`).
                Inline::Text(t) => {
                    for (piece, object) in skriv_model::text_pieces(&t.text) {
                        if object {
                            let mut m = marks.clone();
                            m.insert("obj".into(), to_json(&Inline::Text(Text::new(piece))));
                            out.push(Run {
                                text: OBJ.to_string(),
                                marks: m,
                            });
                        } else {
                            out.push(Run {
                                text: piece.to_owned(),
                                marks: marks.clone(),
                            });
                        }
                    }
                }
                // A mark needs characters to sit on. An empty span (LibreOffice
                // writes them for the format of an empty paragraph) rides as
                // an inline object instead.
                Inline::Span(s) if !s.content.is_empty() => {
                    let mut m = marks.clone();
                    let mut extra = Attrs::default();
                    for a in s.attrs.iter() {
                        if a.name != "text:style-name" {
                            extra.0.push(a.clone());
                        }
                    }
                    if let Some(sn) = s.style_name() {
                        match self.ix.by_name.get(sn) {
                            Some(sig) if sig.family == "text" => {
                                if let Some(p) = &sig.parent {
                                    m.insert("cs".into(), p.clone());
                                }
                                for (k, v) in &sig.delta {
                                    m.insert(k.clone(), v.clone());
                                }
                            }
                            _ => {
                                m.insert("cs".into(), sn.to_owned());
                            }
                        }
                    }
                    if !extra.is_empty() || s.meta.id_from_source {
                        let id = s.meta.id_from_source.then(|| s.meta.id.0.clone());
                        m.insert(
                            "span".into(),
                            serde_json::json!({"id": id, "attrs": extra}).to_string(),
                        );
                    }
                    self.inlines(&s.content, &m, out);
                }
                Inline::Link(s) if !s.content.is_empty() => {
                    let mut m = marks.clone();
                    let id = s.meta.id_from_source.then(|| s.meta.id.0.clone());
                    m.insert(
                        "link".into(),
                        serde_json::json!({"id": id, "attrs": s.attrs}).to_string(),
                    );
                    self.inlines(&s.content, &m, out);
                }
                other => {
                    let mut m = marks.clone();
                    let json = match other {
                        Inline::Note(n) => self.note(n),
                        Inline::Frame(f) if self.split_boxes && f.live_box().is_some() => {
                            self.frame(f)
                        }
                        _ => to_json(other),
                    };
                    m.insert("obj".into(), json);
                    out.push(Run {
                        text: OBJ.to_string(),
                        marks: m,
                    });
                }
            }
        }
    }

    fn table(&mut self, t: &Table) -> Option<LTable> {
        let mut lt = LTable {
            id: t.meta.id.0.clone(),
            props: attrs_to_props(&t.attrs),
            ..Default::default()
        };
        let mut rows: Vec<(&TableRow, Option<&str>)> = Vec::new();
        let mut groups = Vec::new();
        for c in &t.children {
            match c {
                TableChild::Column(col) => self.column(&mut lt, col, None),
                TableChild::Row(r) => rows.push((r, None)),
                TableChild::Group(g) => match g.name.as_str() {
                    "table:table-columns" | "table:table-header-columns" => {
                        for gc in &g.children {
                            match gc {
                                TableChild::Column(col) => self.column(&mut lt, col, Some(&g.name)),
                                TableChild::Opaque(s) if s.is_whitespace() || s.is_layout() => {}
                                _ => return None,
                            }
                        }
                        groups.push(g);
                    }
                    "table:table-header-rows" | "table:table-rows" => {
                        for gc in &g.children {
                            match gc {
                                TableChild::Row(r) => rows.push((r, Some(&g.name))),
                                TableChild::Opaque(s) if s.is_whitespace() || s.is_layout() => {}
                                _ => return None,
                            }
                        }
                        groups.push(g);
                    }
                    _ => return None,
                },
                TableChild::Opaque(s) if s.is_whitespace() || s.is_layout() => {}
                TableChild::Opaque(_) => return None,
            }
        }
        let ncols = lt.cols.len();
        for (r, group) in rows {
            let mut props = attrs_to_props(&r.attrs);
            if let Some(g) = group {
                props.insert("@group".into(), g.into());
            }
            let mut cells = Vec::new();
            for c in &r.cells {
                match c {
                    CellChild::Cell(c) => {
                        if c.attrs.get("table:number-columns-repeated").is_some() {
                            return None;
                        }
                        let mut cp = attrs_to_props(&c.attrs);
                        if c.covered {
                            cp.insert("@covered".into(), "1".into());
                        }
                        let blocks = c
                            .blocks
                            .iter()
                            .map(|b| match b {
                                Block::Paragraph(p) => LNode::Para(self.para(p)),
                                other => self.embed(other),
                            })
                            .collect();
                        cells.push(LCell {
                            id: c.meta.id.0.clone(),
                            props: cp,
                            blocks,
                        });
                    }
                    CellChild::Opaque(s) if s.is_whitespace() => {}
                    CellChild::Opaque(_) => return None,
                }
            }
            if cells.len() != ncols {
                return None;
            }
            for c in &cells {
                let tc = r.cells.iter().find_map(|x| match x {
                    CellChild::Cell(tc) if tc.meta.id.0 == c.id => Some(tc.clone()),
                    _ => None,
                })?;
                self.base.cells.insert(c.id.clone(), (c.clone(), tc));
            }
            self.base.rows.insert(
                r.meta.id.0.clone(),
                (props.clone(), cells.clone(), r.clone()),
            );
            lt.rows.push((r.meta.id.0.clone(), props));
            lt.cells.push(cells);
        }
        for g in groups {
            self.base
                .groups
                .insert((lt.id.clone(), g.name.clone()), g.clone());
        }
        let mut lt_norm = lt.clone();
        for row in &mut lt_norm.cells {
            for c in row {
                for b in &mut c.blocks {
                    if let LNode::Para(p) = b {
                        p.normalize()
                    }
                }
            }
        }
        self.base.tables.insert(lt.id.clone(), (lt_norm, t.clone()));
        Some(lt)
    }

    fn column(&mut self, lt: &mut LTable, col: &TableColumn, group: Option<&str>) {
        let mut props = attrs_to_props(&col.attrs);
        props.remove("table:number-columns-repeated");
        if let Some(o) = props.get_mut(ORDER) {
            *o = o
                .split(' ')
                .filter(|n| *n != "table:number-columns-repeated")
                .collect::<Vec<_>>()
                .join(" ");
        }
        if let Some(g) = group {
            props.insert("@group".into(), g.into());
        }
        // The explicit width, for columns that lose their style.
        if let Some(sn) = col.style_name()
            && let Some(sig) = self.ix.by_name.get(sn)
            && let Some((_, w)) = sig
                .delta
                .iter()
                .find(|(k, _)| k == "Δstyle:table-column-properties|style:column-width")
        {
            props.insert("@width".into(), w.clone());
        }
        let n = col.repeat();
        if n > 1 {
            props.insert("@rep".into(), col.meta.id.0.clone());
        }
        self.base
            .cols
            .insert(col.meta.id.0.clone(), (props.clone(), n, col.clone()));
        for i in 0..n {
            let id = if n == 1 {
                col.meta.id.0.clone()
            } else {
                format!("{}.{}", col.meta.id.0, i)
            };
            lt.cols.push((id, props.clone()));
        }
    }
}

// ---------------------------------------------------------------------------
// Export.

/// A page layout's name and the attributes to set (or, `None`, remove).
pub type LayoutAttrs = (String, Vec<(String, Option<String>)>);

/// The model rebuilt from the CRDT, and which source nodes changed.
pub struct Exported {
    pub doc: Document,
    /// Origins of every source node that was edited, regenerated or deleted:
    /// what the fidelity check must not hold to byte identity.
    pub touched: Vec<Origin>,
    pub regenerated: usize,
    pub reused: usize,
    /// Automatic styles minted for direct formatting the source never had.
    pub styles_added: usize,
    /// Headers and footers whose content, visibility or presence changed
    /// (see [`import_masters`]); the model blocks are for the writer.
    pub hf: Vec<HfEdit>,
    /// Page layouts with edited properties: layout name, attribute and its
    /// new value (`None`: removed).
    pub layouts: Vec<LayoutAttrs>,
}

/// Where the exporter finds a note's body paragraphs (by note ID): the
/// notes container, or the CRDT.
pub type NoteBodies<'a> = &'a dyn Fn(&str) -> Option<Vec<LNode>>;

struct Exporter<'a> {
    base: &'a Baseline,
    notes: NoteBodies<'a>,
    minter: Minter,
    seen: HashSet<String>,
    touched: Vec<Origin>,
    regenerated: usize,
    reused: usize,
}

fn fresh_meta(id: &str) -> NodeMeta {
    NodeMeta {
        id: NodeId(id.to_owned()),
        id_from_source: false,
        origin: None,
        dirty: true,
        stamp_id: false,
        descendants_dirty: false,
        children_changed: false,
    }
}

/// The styles of a document, as the CRDT holds them (see [`export`]);
/// `touched` gets the origins of source styles that changed.
fn export_styles(l: &LDoc, base: &Baseline, touched: &mut Vec<Origin>) -> Styles {
    let mut styles = Styles::default();
    for (key, json) in &l.styles {
        let entry = match base.styles.get(key) {
            Some((j, e)) if j == json => e.clone(),
            _ => {
                if let Some((_, e)) = base.styles.get(key)
                    && let Some(o) = style_origin(e)
                {
                    touched.push(o);
                }
                match from_json::<StyleEntry>(json) {
                    Some(e) => e,
                    None => continue,
                }
            }
        };
        match key.split_once(':').map(|(s, _)| s) {
            Some("named") => styles.named.push(entry),
            Some("auto") => styles.content_automatic.push(entry),
            _ => styles.styles_automatic.push(entry),
        }
    }
    // Styles an earlier save minted, now part of the file.
    for key in &base.extra {
        if let Some((_, entry)) = base.styles.get(key) {
            match key.split_once(':').map(|(s, _)| s) {
                Some("named") => styles.named.push(entry.clone()),
                Some("auto") => styles.content_automatic.push(entry.clone()),
                _ => styles.styles_automatic.push(entry.clone()),
            }
        }
    }
    styles
}

/// The styles of `l` alone (`l.body` is not looked at): what [`export`]
/// would give as `doc.styles` before the automatic styles it mints for
/// direct formatting.
pub fn styles_of(l: &LDoc, base: &Baseline) -> Styles {
    export_styles(l, base, &mut Vec::new())
}

/// Turn the CRDT's logical document back into a model document.
pub fn export(l: &LDoc, base: &Baseline) -> Exported {
    let mut l = l.clone();
    l.normalize();
    let mut bodies: HashMap<String, Vec<LNode>> = HashMap::new();
    // Every notes container, not only the first: peers that added the first
    // footnote at once made one each.
    while let Some(at) = l
        .body
        .iter()
        .position(|n| matches!(n, LNode::Container { kind, .. } if kind == NOTES_KIND))
    {
        let LNode::Container { children, .. } = l.body.remove(at) else {
            continue;
        };
        for c in children {
            if let LNode::Container { id, children, .. } = c {
                bodies.insert(id, children);
            }
        }
    }
    let lookup = |id: &str| bodies.get(id).cloned();
    // The headers and footers: containers of their own, kept apart from the
    // body.
    let mut hfs: Vec<(String, Props, Vec<LNode>)> = Vec::new();
    while let Some(at) = l
        .body
        .iter()
        .position(|n| matches!(n, LNode::Container { kind, .. } if kind == MASTERS_KIND))
    {
        let LNode::Container { children, .. } = l.body.remove(at) else {
            continue;
        };
        for c in children {
            if let LNode::Container {
                id,
                props,
                children,
                ..
            } = c
            {
                hfs.push((id, props, children));
            }
        }
    }
    let mut touched = Vec::new();
    let mut styles = export_styles(&l, base, &mut touched);
    let mut ex = Exporter {
        base,
        notes: &lookup,
        minter: Minter {
            ix: StyleIndex::new(&styles),
            created: Vec::new(),
        },
        seen: HashSet::new(),
        touched,
        regenerated: 0,
        reused: 0,
    };
    let body = ex.nodes(&l.body);
    let mut hf = Vec::new();
    for (id, props, kids) in &hfs {
        let before = ex.regenerated;
        let blocks = ex.nodes(kids);
        let display = props.get("@display").is_none_or(|v| v != "0");
        let removed = props.get("@removed").is_some_and(|v| v == "1");
        let ids: Vec<String> = kids.iter().map(|k| k.id().to_owned()).collect();
        let was = base.masters.get(id);
        let same = was.is_some_and(|(d, b)| *d == display && *b == ids)
            && ex.regenerated == before
            && !removed;
        if same || (removed && was.is_none()) {
            continue;
        }
        let (Some(master), Some(slot)) = (props.get("@master"), props.get("@slot")) else {
            continue;
        };
        hf.push(HfEdit {
            master: master.clone(),
            slot: slot.clone(),
            display,
            blocks: (!removed).then_some(blocks),
        });
    }
    let mut layouts = Vec::new();
    for (k, json) in &l.styles {
        if let Some(name) = k.strip_prefix(LAYOUT_KEY)
            && let Ok(m) = serde_json::from_str::<BTreeMap<String, Option<String>>>(json)
        {
            layouts.push((name.to_owned(), m.into_iter().collect()));
        }
    }
    let styles_added = ex.minter.created.len();
    styles.content_automatic.append(&mut ex.minter.created);
    let meta = if l.meta == base.meta.0 {
        base.meta.1.clone()
    } else {
        from_json(&l.meta).unwrap_or_else(|| base.meta.1.clone())
    };
    // Source nodes that no longer exist were deleted: touched.
    for (id, o) in base.origins() {
        if !ex.seen.contains(id) {
            ex.touched.push(o);
        }
    }
    Exported {
        doc: Document { body, styles, meta },
        touched: ex.touched,
        regenerated: ex.regenerated,
        reused: ex.reused,
        styles_added,
        hf,
        layouts,
    }
}

/// Exports one paragraph at a time, between full [`export`]s: an editor
/// re-deriving the paragraph it just edited, without exporting the whole
/// document on every keystroke. Keeps the style index (and the automatic
/// styles it minted) from call to call.
pub struct ParaExporter {
    minter: Minter,
}

impl ParaExporter {
    /// For a document whose styles are `styles` (as the last full export
    /// gave them).
    pub fn new(styles: &Styles) -> Self {
        ParaExporter {
            minter: Minter {
                ix: StyleIndex::new(styles),
                created: Vec::new(),
            },
        }
    }

    /// The model blocks for top-level (or any) nodes `v`, and the automatic
    /// styles minted for them: add those to the styles the blocks are
    /// resolved against. `v` comes from the CRDT's reads, so its runs are
    /// already normalized.
    pub fn nodes(
        &mut self,
        v: &[LNode],
        base: &Baseline,
        notes: NoteBodies,
    ) -> (Vec<Block>, Vec<StyleEntry>) {
        let mut ex = Exporter {
            base,
            notes,
            minter: Minter {
                ix: std::mem::take(&mut self.minter.ix),
                created: Vec::new(),
            },
            seen: HashSet::new(),
            touched: Vec::new(),
            regenerated: 0,
            reused: 0,
        };
        let blocks = ex.nodes(v);
        self.minter.ix = ex.minter.ix;
        (blocks, ex.minter.created)
    }

    /// The model paragraph for `p`, and the automatic styles minted for it
    /// (new direct formatting): add them to the styles the paragraph is
    /// resolved against.
    pub fn para(
        &mut self,
        p: &Para,
        base: &Baseline,
        notes: NoteBodies,
    ) -> (Paragraph, Vec<StyleEntry>) {
        let mut ex = Exporter {
            base,
            notes,
            minter: Minter {
                ix: std::mem::take(&mut self.minter.ix),
                created: Vec::new(),
            },
            seen: HashSet::new(),
            touched: Vec::new(),
            regenerated: 0,
            reused: 0,
        };
        let para = ex.para(p);
        self.minter.ix = ex.minter.ix;
        (para, ex.minter.created)
    }
}

fn style_origin(e: &StyleEntry) -> Option<Origin> {
    match e {
        StyleEntry::Style(s) => s.meta.origin,
        StyleEntry::List(l) => l.meta.origin,
        StyleEntry::Opaque(_) => None,
    }
}

impl Exporter<'_> {
    /// Meta for a node: its original (clean) if its own properties are
    /// unchanged, its original marked dirty if they changed, or fresh.
    fn meta(&mut self, id: &str, original: Option<(&Props, &NodeMeta)>, props: &Props) -> NodeMeta {
        self.seen.insert(id.to_owned());
        match original {
            Some((p, m)) if p == props => {
                self.reused += 1;
                m.clone()
            }
            Some((_, m)) => {
                self.regenerated += 1;
                if let Some(o) = m.origin {
                    self.touched.push(o);
                }
                NodeMeta {
                    dirty: true,
                    ..m.clone()
                }
            }
            None => {
                self.regenerated += 1;
                fresh_meta(id)
            }
        }
    }

    /// A clean node whose list of children changed (one added, deleted or
    /// moved) is written by passthrough: its own tags are copied, its
    /// children are visited. Flag it for the writer, and count it as touched
    /// because its bytes change even though nothing in it was edited.
    fn settle_children(&mut self, meta: &mut NodeMeta, before: &[Sig1], after: Vec<Sig1>) {
        if !meta.dirty
            && before != after.as_slice()
            && let Some(o) = meta.origin
        {
            meta.children_changed = true;
            self.touched.push(o);
        }
    }

    fn nodes(&mut self, v: &[LNode]) -> Vec<Block> {
        v.iter().filter_map(|n| self.node(n)).collect()
    }

    fn node(&mut self, n: &LNode) -> Option<Block> {
        Some(match n {
            LNode::Para(p) => Block::Paragraph(self.para(p)),
            LNode::Embed { id, json } => {
                self.seen.insert(id.clone());
                match self.base.embeds.get(id) {
                    Some((j, b)) if j == json => {
                        self.reused += 1;
                        b.clone()
                    }
                    other => {
                        self.regenerated += 1;
                        if let Some(o) = other.and_then(|(_, b)| block_origin(b)) {
                            self.touched.push(o);
                        }
                        from_json(json)?
                    }
                }
            }
            LNode::Container {
                id,
                kind,
                props,
                children,
            } => {
                if kind == NOTES_KIND
                    || kind == NOTE_KIND
                    || kind == MASTERS_KIND
                    || kind == HF_KIND
                {
                    return None;
                }
                let orig = self.base.containers.get(id).map(|(p, m, _)| (p, m));
                let mut meta = self.meta(id, orig, props);
                let before = self
                    .base
                    .containers
                    .get(id)
                    .map(|c| c.2.clone())
                    .unwrap_or_default();
                let attrs = props_to_attrs(props, &[]);
                match kind.as_str() {
                    "list" => {
                        let mut items = Vec::new();
                        for c in children {
                            match c {
                                LNode::Container {
                                    id,
                                    kind,
                                    props,
                                    children,
                                } if kind == "item" || kind == "header" => {
                                    let orig = self.base.containers.get(id).map(|(p, m, _)| (p, m));
                                    let mut meta = self.meta(id, orig, props);
                                    let blocks = self.nodes(children);
                                    let b4 = self
                                        .base
                                        .containers
                                        .get(id)
                                        .map(|c| c.2.clone())
                                        .unwrap_or_default();
                                    self.settle_children(&mut meta, &b4, blocks_sig(&blocks));
                                    items.push(ListChild::Item(ListItem {
                                        meta,
                                        header: kind == "header",
                                        attrs: props_to_attrs(props, &[]),
                                        blocks,
                                    }));
                                }
                                other => {
                                    if let Some(Block::Opaque(s)) = self.node(other) {
                                        items.push(ListChild::Opaque(s));
                                    }
                                }
                            }
                        }
                        self.settle_children(&mut meta, &before, list_sig(&items));
                        Block::List(List {
                            meta,
                            attrs,
                            children: items,
                        })
                    }
                    _ => {
                        let blocks = self.nodes(children);
                        self.settle_children(&mut meta, &before, blocks_sig(&blocks));
                        Block::Section(Section {
                            meta,
                            attrs,
                            blocks,
                        })
                    }
                }
            }
            LNode::Table(t) => Block::Table(self.table(t)),
        })
    }

    fn para(&mut self, p: &Para) -> Paragraph {
        self.seen.insert(p.id.clone());
        if let Some((bp, orig)) = self.base.paras.get(&p.id) {
            if bp == p && self.notes_clean(&p.id) {
                self.reused += 1;
                // Its notes' body paragraphs were not visited: they are not
                // deleted.
                for nid in self.base.para_notes.get(&p.id).into_iter().flatten() {
                    for b in self.base.note_bodies.get(nid).into_iter().flatten() {
                        self.seen.insert(b.clone());
                    }
                }
                return orig.clone();
            }
            if let Some(o) = orig.meta.origin {
                self.touched.push(o);
            }
        }
        self.regenerated += 1;
        let parent = p
            .props
            .get("@style")
            .or_else(|| p.props.get("text:style-name"))
            .cloned();
        let delta = delta_of(&p.props);
        let style = if delta.is_empty() {
            parent
        } else {
            Some(self.minter.resolve("paragraph", parent.as_deref(), &delta))
        };
        let attrs = props_to_attrs(&p.props, &[("text:style-name", style)]);
        let meta = match self.base.paras.get(&p.id) {
            Some((_, orig)) => NodeMeta {
                dirty: true,
                ..orig.meta.clone()
            },
            None => fresh_meta(&p.id),
        };
        Paragraph {
            meta,
            heading: p.props.contains_key("@h"),
            attrs,
            content: self.inlines(&p.runs),
        }
    }

    fn inlines(&mut self, runs: &[Run]) -> Vec<Inline> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < runs.len() {
            let link = runs[i].marks.get("link");
            let mut j = i;
            while j < runs.len() && runs[j].marks.get("link") == link {
                j += 1;
            }
            let inner = self.spans(&runs[i..j]);
            match link.and_then(|l| serde_json::from_str::<Value>(l).ok()) {
                Some(v) => {
                    let attrs: Attrs =
                        serde_json::from_value(v["attrs"].clone()).unwrap_or_default();
                    let meta = match v["id"].as_str() {
                        Some(id) => NodeMeta {
                            id_from_source: true,
                            ..fresh_meta(id)
                        },
                        None => NodeMeta::new(),
                    };
                    out.push(Inline::Link(Span {
                        meta,
                        attrs,
                        content: inner,
                    }));
                }
                None => out.extend(inner),
            }
            i = j;
        }
        out
    }

    /// Whether every note cited in paragraph `pid` is as it was read: its
    /// body paragraphs (when they live in the notes container) are the ones
    /// read, unchanged and in the same order.
    fn notes_clean(&self, pid: &str) -> bool {
        self.base
            .para_notes
            .get(pid)
            .into_iter()
            .flatten()
            .all(|nid| self.note_clean(nid))
    }

    fn note_clean(&self, nid: &str) -> bool {
        let Some(ids) = self.base.note_bodies.get(nid) else {
            return true;
        };
        let Some(kids) = (self.notes)(nid) else {
            return false;
        };
        kids.len() == ids.len()
            && kids.iter().zip(ids).all(|(k, id)| {
                matches!(k, LNode::Para(p) if p.id == *id
                    && self.base.paras.get(&p.id).is_some_and(|(bp, _)| bp == p))
            })
    }

    /// An inline object as it was read, if it is one nobody edited: notes
    /// carry no origin in the CRDT, so a note whose JSON is the one read at
    /// import (and whose body paragraphs, in the notes container, are as
    /// read) comes back as the source element (copied byte for byte). An
    /// edited one is regenerated around its body paragraphs (which are
    /// exported through the paragraph baseline, so untouched ones are copied
    /// verbatim), and its source counts as touched.
    fn object(&mut self, obj: Inline, json: Option<&String>) -> Inline {
        let mut n = match obj {
            Inline::Note(n) => n,
            Inline::Frame(f) => return self.frame_object(f, json),
            other => return other,
        };
        let id = n.meta.id.0.clone();
        let split = (self.notes)(&id);
        if let Some(kids) = &split {
            n.body.blocks = kids
                .iter()
                .filter_map(|k| match k {
                    LNode::Para(p) => Some(Block::Paragraph(self.para(p))),
                    _ => None,
                })
                .collect();
        }
        match self.base.notes.get(&id) {
            Some((j, orig)) if Some(j) == json && (split.is_none() || self.note_clean(&id)) => {
                self.reused += 1;
                Inline::Note(orig.clone())
            }
            // A snapshot from before note bodies were paragraphs: the whole
            // note is in the object, as it was read.
            Some((_, orig))
                if split.is_none()
                    && self.base.note_bodies.contains_key(&id)
                    && json == Some(&to_json(&Inline::Note(orig.clone()))) =>
            {
                self.reused += 1;
                Inline::Note(orig.clone())
            }
            Some((_, orig)) => {
                if let Some(o) = orig.meta.origin {
                    self.touched.push(o);
                }
                Inline::Note(n)
            }
            None => Inline::Note(n),
        }
    }

    /// A frame whose text box's paragraphs are in the CRDT: they are put
    /// back, and a frame nobody edited (same JSON, same paragraphs) is the
    /// one read (copied byte for byte); an edited one is written from the
    /// model around its paragraphs (exported through the paragraph
    /// baseline, so untouched ones are copied verbatim), and its source
    /// counts as touched.
    fn frame_object(&mut self, mut f: Frame, json: Option<&String>) -> Inline {
        let Some(id) = f.stripped_box().map(|tb| tb.meta.id.0.clone()) else {
            return Inline::Frame(f);
        };
        let Some(kids) = (self.notes)(&id) else {
            return Inline::Frame(f);
        };
        let blocks: Vec<Block> = kids
            .iter()
            .filter_map(|k| match k {
                LNode::Para(p) => Some(Block::Paragraph(self.para(p))),
                _ => None,
            })
            .collect();
        match self.base.frames.get(&id) {
            Some((j, orig)) if Some(j) == json && self.note_clean(&id) => {
                self.reused += 1;
                Inline::Frame(orig.clone())
            }
            other => {
                if let Some((_, orig)) = other
                    && let Some(o) = orig.meta.origin
                {
                    self.touched.push(o);
                }
                for c in &mut f.children {
                    if let FrameChild::TextBox(tb) = c {
                        // A caption's picture goes back where it stood.
                        let stub = match tb.blocks.as_slice() {
                            [Block::Paragraph(p)] if p.attrs.get("skriv:stub").is_some() => p
                                .content
                                .first()
                                .cloned()
                                .map(|i| (i, p.attrs.get("skriv:stub") == Some("above"))),
                            _ => None,
                        };
                        tb.blocks = blocks.clone();
                        if let (Some((inner, above)), Some(Block::Paragraph(p))) =
                            (stub, tb.blocks.first_mut())
                        {
                            if above {
                                p.content.push(inner);
                            } else {
                                p.content.insert(0, inner);
                            }
                        }
                    }
                }
                Inline::Frame(f)
            }
        }
    }

    fn spans(&mut self, runs: &[Run]) -> Vec<Inline> {
        let key = |r: &Run| -> BTreeMap<String, String> {
            r.marks
                .iter()
                .filter(|(k, _)| *k != "link" && *k != "obj")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        let mut out = Vec::new();
        let mut i = 0;
        while i < runs.len() {
            let k = key(&runs[i]);
            let mut j = i;
            while j < runs.len() && key(&runs[j]) == k {
                j += 1;
            }
            let mut content = Vec::new();
            for r in &runs[i..j] {
                match r.marks.get("obj").and_then(|o| from_json::<Inline>(o)) {
                    Some(obj) => content.push(self.object(obj, r.marks.get("obj"))),
                    None => match content.last_mut() {
                        Some(Inline::Text(t)) => t.text.push_str(&r.text),
                        _ => content.push(Inline::Text(Text::new(r.text.clone()))),
                    },
                }
            }
            if k.is_empty() {
                out.extend(content);
            } else {
                let delta = delta_of(&k);
                let cs = k.get("cs").cloned();
                let style = if delta.is_empty() {
                    cs
                } else {
                    Some(self.minter.resolve("text", cs.as_deref(), &delta))
                };
                let extra = k
                    .get("span")
                    .and_then(|s| serde_json::from_str::<Value>(s).ok());
                let mut attrs = Attrs::default();
                if let Some(s) = style {
                    attrs.set("text:style-name", s);
                }
                let mut meta = NodeMeta::new();
                if let Some(v) = extra {
                    let more: Attrs =
                        serde_json::from_value(v["attrs"].clone()).unwrap_or_default();
                    for a in more.iter() {
                        attrs.set(&a.name, a.value.clone());
                    }
                    if let Some(id) = v["id"].as_str() {
                        meta = NodeMeta {
                            id_from_source: true,
                            ..fresh_meta(id)
                        };
                    }
                }
                out.push(Inline::Span(Span {
                    meta,
                    attrs,
                    content,
                }));
            }
            i = j;
        }
        out
    }

    fn table(&mut self, t: &LTable) -> Table {
        let t = &normalize_spans(t);
        self.seen.insert(t.id.clone());
        if let Some((bt, orig)) = self.base.tables.get(&t.id)
            && bt == t
        {
            self.reused += 1;
            // Every node inside is unchanged too.
            mark_seen_table(orig, &mut self.seen);
            return orig.clone();
        }
        let orig = self
            .base
            .tables
            .get(&t.id)
            .map(|(bt, o)| (&bt.props, &o.meta));
        let mut meta = self.meta(&t.id, orig, &t.props);
        let attrs = props_to_attrs(&t.props, &[]);
        let table_name = attrs.get("table:name").unwrap_or("Table").to_owned();

        // Columns: runs of identical properties compress back into one
        // repeated element, the way LibreOffice writes them.
        let mut cols: Vec<(Option<String>, TableChild)> = Vec::new();
        let mut i = 0;
        while i < t.cols.len() {
            let (id, props) = &t.cols[i];
            let mut j = i + 1;
            while j < t.cols.len() && t.cols[j].1 == *props && props.contains_key("@rep") {
                j += 1;
            }
            let n = j - i;
            let src_id = props.get("@rep").cloned().unwrap_or_else(|| id.clone());
            let col = match self.base.cols.get(&src_id) {
                Some((p, rep, c)) if p == props && *rep == n => {
                    self.seen.insert(src_id.clone());
                    self.reused += 1;
                    c.clone()
                }
                other => {
                    self.seen.insert(src_id.clone());
                    self.regenerated += 1;
                    let meta = match other {
                        Some((_, _, c)) => {
                            if let Some(o) = c.meta.origin {
                                self.touched.push(o);
                            }
                            NodeMeta {
                                dirty: true,
                                ..c.meta.clone()
                            }
                        }
                        None => fresh_meta(&src_id),
                    };
                    let mut style = props.get("table:style-name").cloned();
                    if style.is_none()
                        && let Some(w) = props.get("@width")
                    {
                        let mut d = BTreeMap::new();
                        d.insert(
                            "Δstyle:table-column-properties|style:column-width",
                            w.as_str(),
                        );
                        let _ = &table_name;
                        style = Some(self.minter.resolve("table-column", None, &d));
                    }
                    let mut attrs = props_to_attrs(props, &[("table:style-name", style)]);
                    if n > 1 {
                        attrs.set("table:number-columns-repeated", n.to_string());
                    }
                    TableColumn { meta, attrs }
                }
            };
            cols.push((props.get("@group").cloned(), TableChild::Column(col)));
            i = j;
        }

        let mut rows: Vec<(Option<String>, TableChild)> = Vec::new();
        for (ri, (rid, props)) in t.rows.iter().enumerate() {
            let cells = &t.cells[ri];
            self.seen.insert(rid.clone());
            if let Some((bp, bc, orig)) = self.base.rows.get(rid)
                && bp == props
                && bc == cells
            {
                self.reused += 1;
                for c in cells {
                    self.seen.insert(c.id.clone());
                    for b in &c.blocks {
                        self.seen.insert(b.id().to_owned());
                    }
                }
                rows.push((props.get("@group").cloned(), TableChild::Row(orig.clone())));
                continue;
            }
            let orig = self.base.rows.get(rid).map(|(p, _, r)| (p, &r.meta));
            let mut meta = self.meta(rid, orig, props);
            let before = self
                .base
                .rows
                .get(rid)
                .map(|r| cells_sig(&r.2.cells))
                .unwrap_or_default();
            let mut out_cells = Vec::new();
            for (ci, c) in cells.iter().enumerate() {
                out_cells.push(CellChild::Cell(self.cell(c, cells, ci)));
            }
            self.settle_children(&mut meta, &before, cells_sig(&out_cells));
            rows.push((
                props.get("@group").cloned(),
                TableChild::Row(TableRow {
                    meta,
                    attrs: props_to_attrs(props, &[]),
                    cells: out_cells,
                }),
            ));
        }

        let mut children = Vec::new();
        for (group, child) in cols.into_iter().chain(rows) {
            match group {
                None => children.push(child),
                Some(g) => {
                    if let Some(TableChild::Group(last)) = children.last_mut()
                        && last.name == g
                    {
                        last.children.push(child);
                        continue;
                    }
                    let mut grp = match self.base.groups.get(&(t.id.clone(), g.clone())) {
                        Some(o) => o.clone(),
                        None => TableGroup {
                            meta: NodeMeta::new(),
                            name: g.clone(),
                            attrs: Attrs::default(),
                            children: Vec::new(),
                        },
                    };
                    grp.children = vec![child];
                    children.push(TableChild::Group(grp));
                }
            }
        }
        if let Some((_, orig)) = self.base.tables.get(&t.id) {
            let orig = orig.clone();
            self.settle_children(&mut meta, &table_sig(&orig.children), table_sig(&children));
            for c in &mut children {
                if let TableChild::Group(g) = c {
                    let before = orig
                        .children
                        .iter()
                        .find_map(|o| match o {
                            TableChild::Group(og) if og.meta.id == g.meta.id => {
                                Some(table_sig(&og.children))
                            }
                            _ => None,
                        })
                        .unwrap_or_default();
                    let after = table_sig(&g.children);
                    let mut m = g.meta.clone();
                    self.settle_children(&mut m, &before, after);
                    g.meta = m;
                }
            }
        }
        Table {
            meta,
            attrs,
            children,
        }
    }

    fn cell(&mut self, c: &LCell, row: &[LCell], ci: usize) -> TableCell {
        self.seen.insert(c.id.clone());
        if let Some((bc, orig)) = self.base.cells.get(&c.id)
            && bc == c
        {
            self.reused += 1;
            for b in &c.blocks {
                self.seen.insert(b.id().to_owned());
            }
            return orig.clone();
        }
        let orig = self
            .base
            .cells
            .get(&c.id)
            .map(|(bc, o)| (&bc.props, &o.meta));
        let mut meta = self.meta(&c.id, orig, &c.props);
        let before = self
            .base
            .cells
            .get(&c.id)
            .map(|(_, o)| blocks_sig(&o.blocks))
            .unwrap_or_default();
        let mut blocks = self.nodes(&c.blocks);
        if blocks.is_empty() && !c.props.contains_key("@covered") {
            // An empty cell still holds one paragraph; borrow a neighbour's style.
            let style = row
                .iter()
                .take(ci)
                .rev()
                .chain(row.iter().skip(ci + 1))
                .find_map(|n| {
                    n.blocks.iter().find_map(|b| match b {
                        LNode::Para(p) => p.props.get("text:style-name").cloned(),
                        _ => None,
                    })
                });
            let mut attrs = Attrs::default();
            if let Some(s) = style {
                attrs.set("text:style-name", s);
            }
            blocks.push(Block::Paragraph(Paragraph {
                meta: NodeMeta::new(),
                heading: false,
                attrs,
                content: Vec::new(),
            }));
        }
        self.settle_children(&mut meta, &before, blocks_sig(&blocks));
        TableCell {
            meta,
            covered: c.props.contains_key("@covered"),
            attrs: props_to_attrs(&c.props, &[]),
            blocks,
        }
    }
}

/// A child as the writer sees it: where its source bytes start, `None` for
/// a new node. Slots count as present (they are carried, never edited).
pub type Sig1 = Option<usize>;

const SLOT: Sig1 = Some(usize::MAX);

fn blocks_sig(v: &[Block]) -> Vec<Sig1> {
    v.iter()
        .map(|b| match b {
            Block::Opaque(_) => SLOT,
            b => block_origin(b).map(|o| o.start),
        })
        .collect()
}

fn list_sig(v: &[ListChild]) -> Vec<Sig1> {
    v.iter()
        .map(|c| match c {
            ListChild::Item(i) => i.meta.origin.map(|o| o.start),
            ListChild::Opaque(_) => SLOT,
        })
        .collect()
}

fn cells_sig(v: &[CellChild]) -> Vec<Sig1> {
    v.iter()
        .map(|c| match c {
            CellChild::Cell(c) => c.meta.origin.map(|o| o.start),
            CellChild::Opaque(_) => SLOT,
        })
        .collect()
}

fn table_sig(v: &[TableChild]) -> Vec<Sig1> {
    v.iter()
        .map(|c| match c {
            TableChild::Column(c) => c.meta.origin.map(|o| o.start),
            TableChild::Row(r) => r.meta.origin.map(|o| o.start),
            TableChild::Group(g) => g.meta.origin.map(|o| o.start),
            TableChild::Opaque(_) => SLOT,
        })
        .collect()
}

fn mark_seen_table(t: &Table, seen: &mut HashSet<String>) {
    fn blocks(v: &[Block], seen: &mut HashSet<String>) {
        for b in v {
            if let Some(id) = b.id() {
                seen.insert(id.0.clone());
            }
        }
    }
    fn walk(v: &[TableChild], seen: &mut HashSet<String>) {
        for c in v {
            match c {
                TableChild::Column(c) => {
                    seen.insert(c.meta.id.0.clone());
                }
                TableChild::Row(r) => {
                    seen.insert(r.meta.id.0.clone());
                    for c in &r.cells {
                        if let CellChild::Cell(c) = c {
                            seen.insert(c.meta.id.0.clone());
                            blocks(&c.blocks, seen);
                        }
                    }
                }
                TableChild::Group(g) => walk(&g.children, seen),
                TableChild::Opaque(_) => {}
            }
        }
    }
    walk(&t.children, seen);
}

/// After concurrent row and column deletions, merged cells can point past
/// the table or at cells that are no longer covered. Clamp spans to what
/// is actually covered, and uncover cells nothing covers.
pub fn normalize_spans(t: &LTable) -> LTable {
    let mut t = t.clone();
    let rows = t.cells.len();
    let cols = t.cols.len();
    let mut covered_by_span = vec![vec![false; cols]; rows];
    for r in 0..rows {
        let mut c = 0;
        while c < cols {
            let cell = &t.cells[r][c];
            if cell.props.contains_key("@covered") {
                c += 1;
                continue;
            }
            let span = |k: &str| {
                cell.props
                    .get(k)
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
            };
            let (cs, rs) = (
                span("table:number-columns-spanned"),
                span("table:number-rows-spanned"),
            );
            let mut ncs = 1;
            while ncs < cs && c + ncs < cols && t.cells[r][c + ncs].props.contains_key("@covered") {
                ncs += 1;
            }
            let mut nrs = 1;
            while nrs < rs && r + nrs < rows && t.cells[r + nrs][c].props.contains_key("@covered") {
                nrs += 1;
            }
            for (rr, row) in covered_by_span.iter_mut().enumerate().skip(r).take(nrs) {
                for (cc, flag) in row.iter_mut().enumerate().skip(c).take(ncs) {
                    if (rr, cc) != (r, c) {
                        *flag = true;
                    }
                }
            }
            let cell = &mut t.cells[r][c];
            for (k, n, orig) in [
                ("table:number-columns-spanned", ncs, cs),
                ("table:number-rows-spanned", nrs, rs),
            ] {
                if n != orig {
                    cell.props.insert(k.into(), n.to_string());
                }
            }
            c += 1;
        }
    }
    for (r, row) in t.cells.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            if cell.props.contains_key("@covered") && !covered_by_span[r][c] {
                cell.props.remove("@covered");
            }
        }
    }
    t
}
