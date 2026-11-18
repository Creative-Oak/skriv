// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! skriv's editing core: one document, held in Loro (ADR 0008), edited by
//! paragraph and character offset, laid out by our own engine (ADR 0007),
//! and saved as ODT by projection with preservation (ADR 0006).
//!
//! **One source of truth.** Every edit goes into the CRDT first. What the
//! paginator lays out is derived from it, never edited on its own:
//!
//! - typing and deleting inside one paragraph re-derive that paragraph
//!   (CRDT paragraph → model paragraph → layout input), well under a
//!   millisecond;
//! - Enter, joins, deletions across paragraphs, undo and redo re-derive the
//!   whole document (about 10 ms for 100 pages, natively).
//!
//! Positions in this API are layout positions: a paragraph's flat index
//! (document order, tables row by row) and a character offset in its layout
//! text. Each paragraph's [`ParaMap`] turns them into CRDT positions, where
//! an inline object (a field, a footnote, a bookmark) is one position.
//!
//! **Undo** is Loro's `UndoManager`, in steps the editor groups: a burst of
//! typing (or of deleting) is one step; Enter, a join, a paste or a change
//! of formatting is one.

mod format;
mod lists;
mod notes;
mod places;
mod tables;

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use serde::Serialize;
use skriv_crdt::CrdtDoc;
use skriv_crdt::codec::{self, Baseline, ParaExporter};
use skriv_crdt::logical::{LNode, Para};
use skriv_crdt::loro_flow_backend::LoroFlowDocument;
use skriv_layout::engine::{Breaker, Paginator};
use skriv_layout::from_model::{self, Omissions};
use skriv_layout::input::{self, Block, ParaMap, Snap};
use skriv_layout::{EditHint, Engine, Pages};
use skriv_model::{NodeId, Origin, Styles};

pub use format::{CharProp, CharSet, StyleInfo, ValueProp};
pub use lists::ListKind;
pub use loro::UndoManager;
use places::Places;

/// A caret: flat paragraph index and character offset.
pub type Pos = (usize, usize);

const LOCKED: &str = "this part of the document can't be edited yet";

/// Typing bursts longer apart than this (ms) are separate undo steps.
const BURST_MS: f64 = 1000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Type,
    Delete,
    Structure,
    Format,
}

/// A paragraph's style, for the view: "Brødtekst +2".
#[derive(Serialize, Debug, Clone, Default)]
pub struct ParaStyle {
    /// The named style (`Text_20_body`), if any.
    pub name: Option<String>,
    /// What people see (`Brødtekst`).
    pub display: String,
    /// Direct formatting on top of the style, by property (`font-weight`).
    pub direct: Vec<String>,
}

/// The character formatting at a caret or over a selection, for the UI.
#[derive(Serialize, Debug, Clone, Default)]
pub struct CharValues {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Size in points; none where the selection has several.
    pub size: Option<f32>,
    pub mixed_size: bool,
    /// Whether a size is set directly (not just by the style).
    pub direct_size: bool,
    /// `#rrggbb`; none is automatic (or several: see `mixed_color`).
    pub color: Option<String>,
    pub mixed_color: bool,
    pub direct_color: bool,
    /// The first paragraph's alignment: start, center, end or justify.
    pub align: Option<&'static str>,
}

struct Group {
    kind: Kind,
    last: f64,
}

/// A paragraph's place in a table: row, cell, and index in the cell.
type CellAt = (usize, usize, usize);

/// One undo step's carets: before it, and after it.
type Step = (Pos, Pos);

/// What an edit did, for the view.
#[derive(Serialize, Debug, Default, Clone)]
pub struct Outcome {
    pub ok: bool,
    /// Why an edit was refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Pages in the document now.
    pub pages: usize,
    /// Pages whose content or geometry changed, in order.
    pub dirty: Vec<usize>,
    /// Paragraphs were added or removed: the view must re-read the structure.
    pub structural: bool,
    /// Where the caret goes.
    pub caret: Pos,
}

/// A saved file, and what changed in it (for fidelity checks).
pub struct Saved {
    pub bytes: Vec<u8>,
    pub content_xml: String,
    pub styles_xml: Option<String>,
    pub meta_xml: Option<String>,
    /// Origins of source elements that were edited, regenerated or
    /// deleted, plus the automatic-styles container when styles were added.
    pub touched: Vec<Origin>,
}

pub struct Editor {
    odt: skriv_odf::Odt,
    /// The master pages as read (page styles are read-only: they are not
    /// in the CRDT, and stay in the source bytes when saving).
    masters: Vec<skriv_model::MasterPage>,
    base: Baseline,
    crdt: LoroFlowDocument,
    undo: UndoManager,
    /// The styles the layout input was resolved against.
    styles: Styles,
    exporter: ParaExporter,
    input: input::Doc,
    omitted: Omissions,
    title: Option<String>,
    engine: Paginator,
    page_hashes: Vec<u64>,
    group: Option<Group>,
    undo_steps: Vec<Step>,
    redo_steps: Vec<Step>,
    caret: Pos,
    /// Edits since the last save.
    edited: bool,
    /// Where paragraphs sit: number cells, list items (see [`Places`]).
    places: Places,
    /// Paragraphs laid out but held by the CRDT as an opaque block: not
    /// editable (see [`Editor::editable`]).
    locked: HashSet<String>,
    /// Paragraphs copied to a new ID by a structural edit (into a list):
    /// old ID → new, so the caret can follow the text.
    moved: HashMap<String, String>,
    /// Styles were added to the document (a list style) since opening.
    styles_added: bool,
    /// Hash of the ODT's source parts: ties a snapshot to its file.
    source_hash: u64,
}

const SNAP_MAGIC: &[u8; 4] = b"SKS1";
/// Magic plus the 8-byte source hash.
const SNAP_HEAD: usize = 12;

/// FNV-1a over the source parts (a stable hash: snapshots outlive builds).
fn source_hash(odt: &skriv_odf::Odt) -> u64 {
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

fn unwrap_snapshot(snap: &[u8], want: u64) -> Result<&[u8], String> {
    if snap.len() < SNAP_HEAD || &snap[..4] != SNAP_MAGIC {
        return Err("this is not a skriv snapshot".into());
    }
    let got = u64::from_le_bytes(snap[4..SNAP_HEAD].try_into().expect("8 bytes"));
    if got != want {
        return Err("this snapshot belongs to another file".into());
    }
    Ok(&snap[SNAP_HEAD..])
}

/// A peer ID for this session of the CRDT.
fn fresh_peer() -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    NodeId::mint().0.hash(&mut h);
    // Loro reserves u64::MAX.
    h.finish() & (u64::MAX >> 1)
}

/// Everything derived from the CRDT: where paragraphs sit, the resolved
/// styles and the layout input.
fn derive(
    crdt: &LoroFlowDocument,
    base: &Baseline,
    masters: &[skriv_model::MasterPage],
) -> (Places, Styles, input::Doc, Omissions) {
    let l = crdt.read();
    let places = Places::of(&l);
    let ex = codec::export(&l, base);
    let (input, omitted) = from_model::build_with(&ex.doc, masters);
    (places, ex.doc.styles, input, omitted)
}

/// A cell's value attributes: a cell that has them shows its value, not
/// its text, in LibreOffice.
const VALUE_ATTRS: &[&str] = &[
    "office:value-type",
    "office:value",
    "office:currency",
    "office:date-value",
    "office:time-value",
    "office:boolean-value",
    "office:string-value",
    "calcext:value-type",
];

impl Editor {
    /// Open an ODT and lay it out with `fonts` (see `skriv_layout::fonts`).
    pub fn open<I>(bytes: Vec<u8>, fonts: I) -> Result<Editor, String>
    where
        I: IntoIterator,
        I::Item: Into<Vec<u8>>,
    {
        Self::start(bytes, None, fonts)
    }

    /// Open an ODT, but take the document's state from `snapshot` (see
    /// [`Editor::snapshot`]): every edit made before the snapshot is there,
    /// and saving still copies every untouched element of `bytes` byte for
    /// byte, because the ODT is read exactly as [`Editor::open`] reads it
    /// (its source parts and the codec baseline) and only the CRDT state
    /// comes from the snapshot.
    ///
    /// The snapshot must come from this file: it carries a hash of the ODT's
    /// source parts and is refused for any other file. **Undo history does
    /// not survive**: the CRDT's history does, but the editor's undo steps
    /// (with their carets) are not in the snapshot, so a reopened document
    /// starts with a fresh undo stack. The caret starts at the beginning.
    /// The document counts as [`edited`](Editor::edited): a snapshot is kept
    /// because it holds edits the file doesn't.
    pub fn open_with<I>(bytes: Vec<u8>, snapshot: &[u8], fonts: I) -> Result<Editor, String>
    where
        I: IntoIterator,
        I::Item: Into<Vec<u8>>,
    {
        Self::start(bytes, Some(snapshot), fonts)
    }

    fn start<I>(bytes: Vec<u8>, snapshot: Option<&[u8]>, fonts: I) -> Result<Editor, String>
    where
        I: IntoIterator,
        I::Item: Into<Vec<u8>>,
    {
        let odt = skriv_odf::read(bytes).map_err(|e| e.to_string())?;
        let title = odt
            .doc
            .meta
            .get("dc:title")
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned);
        let source_hash = source_hash(&odt);
        let (l, base) = codec::import(&odt.doc);
        // Page styles, headers and footers: read from styles.xml, not edited.
        let masters = odt.masters();
        let (crdt, places, styles, input, omitted) = match snapshot {
            None => {
                let (input, omitted) = from_model::build_with(&odt.doc, &masters);
                (
                    LoroFlowDocument::create(&l, 1),
                    Places::of(&l),
                    odt.doc.styles.clone(),
                    input,
                    omitted,
                )
            }
            Some(snap) => {
                let loro_bytes = unwrap_snapshot(snap, source_hash)?;
                // A peer of its own: ops made now must not collide with an
                // earlier session's (or another tab's) under the same ID.
                let crdt = LoroFlowDocument::load(loro_bytes, fresh_peer());
                let (places, styles, input, omitted) = derive(&crdt, &base, &masters);
                (crdt, places, styles, input, omitted)
            }
        };
        let mut undo = UndoManager::new(&crdt.doc);
        undo.set_merge_interval(0);
        let mut engine = Paginator::new(fonts);
        // Greedy breaking everywhere: LibreOffice's own (ADR 0007).
        engine.breaker = Breaker::Greedy;
        let mut ed = Editor {
            exporter: ParaExporter::new(&styles),
            odt,
            masters,
            base,
            crdt,
            undo,
            styles,
            input,
            omitted,
            title,
            engine,
            page_hashes: Vec::new(),
            group: None,
            undo_steps: Vec::new(),
            redo_steps: Vec::new(),
            caret: (0, 0),
            edited: false,
            places,
            locked: HashSet::new(),
            moved: HashMap::new(),
            styles_added: false,
            source_hash,
        };
        ed.find_locked();
        ed.count_missing_images();
        ed.relayout(&EditHint::Full);
        // A snapshot exists because the document has edits the file lacks.
        ed.edited = snapshot.is_some();
        Ok(ed)
    }

    /// The document's full state (the CRDT, history included), for
    /// [`Editor::open_with`]. It is tied to the ODT this editor was opened
    /// from (its source parts, by hash), and is only meaningful with it.
    /// Taking one commits any open transaction; it does not touch the undo
    /// stack or the saved/edited flag.
    pub fn snapshot(&mut self) -> Vec<u8> {
        let body = self.crdt.save();
        let mut out = Vec::with_capacity(body.len() + SNAP_HEAD);
        out.extend_from_slice(SNAP_MAGIC);
        out.extend_from_slice(&self.source_hash.to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    pub fn input(&self) -> &input::Doc {
        &self.input
    }

    pub fn pages(&self) -> &Pages {
        self.engine.pages()
    }

    pub fn omitted(&self) -> &Omissions {
        &self.omitted
    }

    /// A picture of the document (`Pictures/xyz.png`): its bytes and media
    /// type, or none if the package has no such part or it isn't a kind a
    /// browser draws.
    pub fn image(&self, href: &str) -> Option<(Vec<u8>, String)> {
        let href = href.strip_prefix("./").unwrap_or(href);
        let bytes = self.odt.part(href)?;
        let mime = image_mime(href, &bytes, self.odt.media_type(href).as_deref())?;
        Some((bytes, mime.to_owned()))
    }

    /// Pictures the layout places but the package doesn't hold: they can't
    /// be drawn, so they count as omitted.
    fn count_missing_images(&mut self) {
        let missing = self
            .input
            .paras()
            .iter()
            .flat_map(|p| &p.images)
            .filter(|i| self.image(&i.href).is_none())
            .count();
        self.omitted.images += missing;
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Edited since the last [`Editor::save`].
    pub fn edited(&self) -> bool {
        self.edited
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo() || self.group.is_some()
    }

    pub fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    /// Characters in paragraph `flat`'s layout text.
    pub fn para_len(&self, flat: usize) -> usize {
        self.input
            .paras()
            .get(flat)
            .map_or(0, |p| p.text.chars().count())
    }

    /// Type `text` at `at`. Line breaks in `text` split paragraphs. `now`
    /// is a clock in milliseconds, for grouping typing into undo steps.
    pub fn insert(&mut self, at: Pos, text: &str, now: f64) -> Outcome {
        let clean: String = text
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .filter(|c| *c == '\n' || !c.is_control())
            .collect::<String>()
            .replace("\r\n", "\n");
        if clean.is_empty() {
            return self.refuse("nothing to insert");
        }
        if clean.contains('\n') {
            return self.paste(at, &clean, now);
        }
        let Some((pid, map)) = self.para_at(at.0) else {
            return self.refuse(LOCKED);
        };
        self.begin(Kind::Type, at, now);
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        if !self.crdt.insert_text(&pid, pos, &clean) {
            return self.refuse("the document refused the insertion");
        }
        self.textify(&pid);
        self.crdt.commit();
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos + clean.chars().count()));
        self.finish(EditHint::Para(at.0), false, caret)
    }

    /// Delete from `a` to `b` (in either order). Across paragraphs, the
    /// first and last are joined where the document allows it (within one
    /// flow: the body, a section, a list item, a table cell).
    pub fn delete(&mut self, a: Pos, b: Pos, now: f64) -> Outcome {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if a == b {
            return self.refuse("nothing to delete");
        }
        let (Some((pa, ma)), Some((pb, mb))) = (self.para_at(a.0), self.para_at(b.0)) else {
            return self.refuse(LOCKED);
        };
        if a.0 == b.0 {
            let s = ma.to_pos(a.1, true, Snap::Before);
            let e = ma.to_pos(b.1, false, Snap::After);
            if e <= s {
                return self.refuse("nothing to delete");
            }
            self.begin(Kind::Delete, b, now);
            self.crdt.delete_text(&pa, s, e - s);
            self.textify(&pa);
            self.crdt.commit();
            self.rederive(a.0);
            let caret = (a.0, self.map(a.0).to_offset(s));
            return self.finish(EditHint::Para(a.0), false, caret);
        }
        if self.place(a.0) != self.place(b.0) {
            return self.refuse("a selection that leaves or enters a table can't be deleted yet");
        }
        let middle: Vec<String> = ((a.0 + 1)..b.0)
            .filter_map(|f| self.para_at(f).map(|(id, _)| id))
            .collect();
        if ((a.0 + 1)..b.0).any(|f| self.place(f) != self.place(a.0)) {
            return self.refuse("a selection across a table can't be deleted yet");
        }
        self.begin(Kind::Structure, b, now);
        let s = ma.to_pos(a.1, true, Snap::Before);
        let len_a = self.crdt.para_len(&pa).unwrap_or(s);
        if len_a > s {
            self.crdt.delete_text(&pa, s, len_a - s);
        }
        let e = mb.to_pos(b.1, false, Snap::After);
        if e > 0 {
            self.crdt.delete_text(&pb, 0, e);
        }
        for id in &middle {
            self.crdt.delete_block(id);
        }
        // Join the last paragraph to the first: within one flow by removing
        // the break; across flows (list items, sections) by moving the
        // text over and removing what is left empty.
        let joined = self.crdt.join_para(&pb);
        if !joined {
            self.merge_into(&pa, &pb);
        }
        self.textify(&pa);
        self.crdt.commit();
        // Two neighbours joined in their flow: splice. Anything else: rebuild.
        let hint = if joined && b.0 == a.0 + 1 {
            self.splice_join(a.0)
        } else {
            None
        };
        let hint = hint.unwrap_or_else(|| {
            self.rebuild();
            EditHint::Full
        });
        let caret = (a.0, self.map(a.0).to_offset(s));
        self.finish(hint, true, caret)
    }

    /// Replace `a..b` (inside one paragraph) with `text` as one undo step:
    /// a spelling correction. `text` has no line breaks.
    pub fn replace(&mut self, a: Pos, b: Pos, text: &str, now: f64) -> Outcome {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if a.0 != b.0 || a == b || text.is_empty() || text.chars().any(char::is_control) {
            return self.refuse("can't replace this");
        }
        let Some((pid, map)) = self.para_at(a.0) else {
            return self.refuse(LOCKED);
        };
        let s = map.to_pos(a.1, true, Snap::Before);
        let e = map.to_pos(b.1, false, Snap::After);
        if e <= s {
            return self.refuse("can't replace this");
        }
        self.begin(Kind::Structure, b, now);
        self.crdt.delete_text(&pid, s, e - s);
        if !self.crdt.insert_text(&pid, s, text) {
            return self.refuse("the document refused the insertion");
        }
        self.textify(&pid);
        self.crdt.commit();
        self.rederive(a.0);
        let caret = (a.0, self.map(a.0).to_offset(s + text.chars().count()));
        self.finish(EditHint::Para(a.0), false, caret)
    }

    /// Split the paragraph at `at` (Enter). In a list item, the text after
    /// the caret becomes a new item; Enter in an empty last item leaves the
    /// list. At the end of a paragraph, the new one takes its style's next
    /// style (a heading is followed by body text).
    pub fn split(&mut self, at: Pos, now: f64) -> Outcome {
        let Some((pid, map)) = self.para_at(at.0) else {
            return self.refuse(LOCKED);
        };
        let Some(lp) = self.crdt.para(&pid) else {
            return self.refuse(LOCKED);
        };
        self.begin(Kind::Structure, at, now);
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        let id = NodeId::mint().0;
        let at_end = pos >= lp.len();
        let item = self.places.items.get(&pid).cloned();
        let simple = item.is_none();
        let ok = match item {
            Some(it) if it.paras == 1 && lp.is_empty() => {
                // An empty item: leave the list (as LibreOffice does).
                let para = Para {
                    id: id.clone(),
                    props: places::copy_props(&lp.props),
                    runs: Vec::new(),
                };
                self.crdt.delete_block(&it.item);
                self.crdt.insert_after(&it.list, &LNode::Para(para))
            }
            Some(it) => {
                // The tail becomes a new item after this one.
                let runs = places::tail(&lp, pos);
                if pos < lp.len() {
                    self.crdt.delete_text(&pid, pos, lp.len() - pos);
                }
                let node = LNode::Container {
                    id: NodeId::mint().0,
                    kind: "item".into(),
                    props: places::copy_props(&it.props),
                    children: vec![LNode::Para(Para {
                        id: id.clone(),
                        props: places::copy_props(&lp.props),
                        runs,
                    })],
                };
                let ok = self.crdt.insert_after(&it.item, &node);
                // What followed the paragraph in its item (a nested list)
                // now follows it in the new item, as in LibreOffice.
                let mut after = id.clone();
                for r in &it.rest {
                    if self.crdt.move_block_after(r, &after) {
                        after = r.clone();
                    }
                }
                ok
            }
            None => self.crdt.split_para(&pid, pos, &id),
        };
        if !ok {
            return self.refuse("the paragraph can't be split here");
        }
        if !simple {
            // Blocks were inserted and moved: re-read the CRDT's index.
            self.crdt.refresh();
        }
        self.after_split(&lp, &id, at_end);
        self.textify(&pid);
        self.crdt.commit();
        // A paragraph split in its flow: splice. A list item: rebuild.
        let hint = if simple {
            self.splice_split(at.0, &id)
        } else {
            None
        };
        let hint = hint.unwrap_or_else(|| {
            self.rebuild();
            EditHint::Full
        });
        let caret = self
            .input
            .paras()
            .iter()
            .position(|p| p.id == id)
            .map_or((at.0 + 1, 0), |f| (f, 0));
        self.finish(hint, true, caret)
    }

    /// The new paragraph `id` split from `from`: a heading split in the
    /// middle stays a heading; at the end, the next style takes over.
    fn after_split(&mut self, from: &Para, id: &str, at_end: bool) {
        // A page break or a new page style belongs to the paragraph that
        // starts the page, not to the one split off it (as in LibreOffice).
        for k in [
            "Δ@style:master-page-name",
            "Δstyle:paragraph-properties|fo:break-before",
        ] {
            if from.props.contains_key(k) {
                self.crdt.set_para_prop(id, k, None);
            }
        }
        let heading = from.props.contains_key("@h");
        let style = format::style_of(&from.props).map(str::to_owned);
        let next = style
            .as_deref()
            .and_then(|s| format::style_attr(&self.styles, s, "style:next-style-name"))
            .map(str::to_owned);
        match next {
            Some(next) if at_end && Some(next.as_str()) != style.as_deref() => {
                self.apply_style(id, &next);
                // The new paragraph starts clean: no direct formatting.
                if let Some(p) = self.crdt.para(id) {
                    for k in p.props.keys().filter(|k| k.starts_with('Δ')) {
                        self.crdt.set_para_prop(id, k, None);
                    }
                }
            }
            _ if heading => {
                self.crdt.set_para_prop(id, "@h", Some("1"));
            }
            _ => {}
        }
    }

    pub fn undo(&mut self) -> Outcome {
        self.end_group();
        let before = self.undo.can_undo();
        if !before || !self.undo.undo().unwrap_or(false) {
            return self.refuse("nothing to undo");
        }
        let step = self.undo_steps.pop();
        if let Some(s) = step {
            self.redo_steps.push(s);
        }
        self.crdt.refresh();
        self.rebuild();
        let caret = step.map_or(self.caret, |s| s.0);
        self.finish(EditHint::Full, true, caret)
    }

    pub fn redo(&mut self) -> Outcome {
        self.end_group();
        if !self.undo.can_redo() || !self.undo.redo().unwrap_or(false) {
            return self.refuse("nothing to redo");
        }
        let step = self.redo_steps.pop();
        if let Some(s) = step {
            self.undo_steps.push(s);
        }
        self.crdt.refresh();
        self.rebuild();
        let caret = step.map_or(self.caret, |s| s.1);
        self.finish(EditHint::Full, true, caret)
    }

    /// Switch `prop` on or off from `a` to `b`. Switching off removes the
    /// direct formatting; where the style itself sets the property, it is
    /// overridden ("normal").
    pub fn format(&mut self, a: Pos, b: Pos, prop: CharProp, on: bool, now: f64) -> Outcome {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if a == b {
            return self.refuse("nothing selected");
        }
        let ranges = self.ranges(a, b);
        if ranges.is_empty() {
            return self.refuse(LOCKED);
        }
        self.begin(Kind::Format, b, now);
        for (_, pid, s, e) in &ranges {
            if on {
                for (k, v) in prop.marks(true) {
                    self.crdt.mark(pid, *s, *e, &k, Some(v));
                }
            } else {
                for k in prop.keys() {
                    self.crdt.mark(pid, *s, *e, &k, None);
                }
            }
        }
        self.crdt.commit();
        for (flat, ..) in &ranges {
            self.rederive(*flat);
        }
        if !on && self.has(a, b, prop) {
            // The style sets it: override.
            for (_, pid, s, e) in &ranges {
                for (k, v) in prop.marks(false) {
                    self.crdt.mark(pid, *s, *e, &k, Some(v));
                }
            }
            self.crdt.commit();
            for (flat, ..) in &ranges {
                self.rederive(*flat);
            }
        }
        let hint = if a.0 == b.0 {
            EditHint::Para(a.0)
        } else {
            EditHint::Full
        };
        self.finish(hint, false, b)
    }

    /// Type `text` at `at` with `prop` set as given: formatting chosen at a
    /// caret applies to what is typed next.
    pub fn insert_formatted(
        &mut self,
        at: Pos,
        text: &str,
        props: &[CharSet],
        now: f64,
    ) -> Outcome {
        let n = text.chars().count();
        let out = self.insert(at, text, now);
        if !out.ok || props.is_empty() || text.contains('\n') {
            return out;
        }
        let Some((pid, map)) = self.para_at(at.0) else {
            return out;
        };
        let e = map.to_pos(out.caret.1, false, Snap::After);
        let s = e.saturating_sub(n);
        for set in props {
            match set {
                CharSet::Flag(prop, on) => {
                    let marks = prop.marks(*on);
                    for (k, v) in &marks {
                        self.crdt.mark(&pid, s, e, k, Some(v));
                    }
                    // What the text around passed on and these don't set.
                    for k in prop.keys() {
                        if !marks.iter().any(|(m, _)| *m == k) {
                            self.crdt.mark(&pid, s, e, &k, None);
                        }
                    }
                }
                CharSet::Value(prop, v) => {
                    let v = v.as_deref().and_then(|v| prop.parse(v));
                    for k in prop.keys() {
                        self.crdt.mark(&pid, s, e, &k, v.as_deref());
                    }
                }
            }
        }
        self.crdt.commit();
        self.rederive(at.0);
        self.finish(EditHint::Para(at.0), false, out.caret)
    }

    /// Whether every character from `a` to `b` has `prop` (with `a == b`,
    /// the character before the caret, or after it at a paragraph's start).
    pub fn has(&self, a: Pos, b: Pos, prop: CharProp) -> bool {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let paras = self.input.paras();
        let test = |s: &input::Span| match prop {
            CharProp::Bold => s.bold,
            CharProp::Italic => s.italic,
            CharProp::Underline => s.underline,
        };
        if a == b {
            let Some(p) = paras.get(a.0) else {
                return false;
            };
            let at = if a.1 > 0 { a.1 - 1 } else { 0 };
            return p
                .spans
                .iter()
                .find(|s| s.range.contains(&at))
                .or(p.spans.last())
                .is_some_and(test);
        }
        let mut any = false;
        for f in a.0..=b.0 {
            let Some(p) = paras.get(f) else { continue };
            let lo = if f == a.0 { a.1 } else { 0 };
            let hi = if f == b.0 { b.1 } else { usize::MAX };
            for s in &p.spans {
                if s.range.end > lo && s.range.start < hi && !s.range.is_empty() {
                    any = true;
                    if !test(s) {
                        return false;
                    }
                }
            }
        }
        any
    }

    /// Set a font size ("14pt" from `value` 14) or colour from `a` to `b`;
    /// `None` removes the direct formatting (the style's value shows).
    pub fn format_value(
        &mut self,
        a: Pos,
        b: Pos,
        prop: ValueProp,
        value: Option<&str>,
        now: f64,
    ) -> Outcome {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if a == b {
            return self.refuse("nothing selected");
        }
        let v = match value {
            Some(v) => match prop.parse(v) {
                Some(v) => Some(v),
                None => return self.refuse("not a valid value"),
            },
            None => None,
        };
        let ranges = self.ranges(a, b);
        if ranges.is_empty() {
            return self.refuse(LOCKED);
        }
        self.begin(Kind::Format, b, now);
        for (_, pid, s, e) in &ranges {
            for k in prop.keys() {
                self.crdt.mark(pid, *s, *e, &k, v.as_deref());
            }
        }
        self.crdt.commit();
        for (flat, ..) in &ranges {
            self.rederive(*flat);
        }
        let hint = if a.0 == b.0 {
            EditHint::Para(a.0)
        } else {
            EditHint::Full
        };
        self.finish(hint, false, b)
    }

    /// Align paragraphs `a` to `b`: `start`, `center`, `end` or `justify`.
    pub fn set_align(&mut self, a: usize, b: usize, align: &str, now: f64) -> Outcome {
        let (a, b) = (a.min(b), a.max(b));
        if !format::ALIGNS.contains(&align) {
            return self.refuse("no such alignment");
        }
        let ids: Vec<(usize, String)> = (a..=b)
            .filter_map(|f| self.para_at(f).map(|(id, _)| (f, id)))
            .collect();
        if ids.is_empty() {
            return self.refuse(LOCKED);
        }
        self.begin(Kind::Format, (a, 0), now);
        for (_, id) in &ids {
            self.crdt.set_para_prop(id, format::ALIGN_KEY, Some(align));
        }
        self.crdt.commit();
        for (flat, _) in &ids {
            self.rederive(*flat);
        }
        let hint = if a == b {
            EditHint::Para(a)
        } else {
            EditHint::Full
        };
        let caret = self.caret;
        self.finish(hint, false, caret)
    }

    /// The formatting from `a` to `b` (at a caret: before it), for the UI.
    pub fn char_values(&self, a: Pos, b: Pos) -> CharValues {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        let paras = self.input.paras();
        let mut v = CharValues {
            bold: self.has(a, b, CharProp::Bold),
            italic: self.has(a, b, CharProp::Italic),
            underline: self.has(a, b, CharProp::Underline),
            ..CharValues::default()
        };
        // The spans the selection (or the character at the caret) covers.
        let mut spans: Vec<&input::Span> = Vec::new();
        for f in a.0..=b.0 {
            let Some(p) = paras.get(f) else { continue };
            if a == b {
                let at = a.1.saturating_sub(1);
                spans.extend(
                    p.spans
                        .iter()
                        .find(|s| s.range.contains(&at))
                        .or(p.spans.last()),
                );
                continue;
            }
            let lo = if f == a.0 { a.1 } else { 0 };
            let hi = if f == b.0 { b.1 } else { usize::MAX };
            spans.extend(
                p.spans
                    .iter()
                    .filter(|s| s.range.end > lo && s.range.start < hi && !s.range.is_empty()),
            );
        }
        if let Some(first) = spans.first() {
            v.size = Some(first.size);
            v.color = first.color.clone();
            for s in &spans {
                v.mixed_size |= s.size != first.size;
                v.mixed_color |= s.color != first.color;
            }
            if v.mixed_size {
                v.size = None;
            }
            if v.mixed_color {
                v.color = None;
            }
        }
        v.direct_size = self.has_direct(a, b, &ValueProp::Size.keys()[0]);
        v.direct_color = self.has_direct(a, b, &ValueProp::Color.keys()[0]);
        v.align = paras.get(a.0).map(|p| match p.style.align {
            input::Align::Start => "start",
            input::Align::Center => "center",
            input::Align::End => "end",
            input::Align::Justify => "justify",
        });
        v
    }

    /// Whether any character from `a` to `b` (at a caret: the one before
    /// it) has the direct mark `key`.
    fn has_direct(&self, a: Pos, b: Pos, key: &str) -> bool {
        let (a, b) = if a == b {
            let lo = a.1.saturating_sub(1);
            ((a.0, lo), (a.0, (lo + 1).min(self.para_len(a.0))))
        } else {
            (a, b)
        };
        self.ranges(a, b).iter().any(|(_, pid, s, e)| {
            let Some(p) = self.crdt.para(pid) else {
                return false;
            };
            let mut at = 0;
            p.runs.iter().any(|r| {
                let (rs, re) = (at, at + r.text.chars().count());
                at = re;
                rs < *e && re > *s && r.marks.contains_key(key)
            })
        })
    }

    /// The style of paragraph `flat`, and its direct formatting.
    pub fn para_style(&self, flat: usize) -> ParaStyle {
        let Some(p) = self.para_at(flat).and_then(|(id, _)| self.crdt.para(&id)) else {
            return ParaStyle::default();
        };
        let name = format::style_of(&p.props).map(str::to_owned);
        ParaStyle {
            display: name
                .as_deref()
                .map(|n| format::display(&self.styles, n))
                .unwrap_or_default(),
            name,
            direct: format::direct(&p),
        }
    }

    /// Every named paragraph style, for the style menu.
    pub fn styles(&self) -> Vec<StyleInfo> {
        format::styles(&self.styles)
    }

    /// Give paragraphs `a` to `b` the named style `name`. Their direct
    /// formatting stays; headings follow the style's outline level.
    pub fn set_style(&mut self, a: usize, b: usize, name: &str, now: f64) -> Outcome {
        let (a, b) = (a.min(b), a.max(b));
        if self.styles.find("paragraph", name).is_none() {
            return self.refuse("no such style");
        }
        let ids: Vec<String> = (a..=b)
            .filter_map(|f| self.para_at(f).map(|(id, _)| id))
            .collect();
        if ids.is_empty() {
            return self.refuse(LOCKED);
        }
        self.begin(Kind::Format, (a, 0), now);
        for id in &ids {
            self.apply_style(id, name);
        }
        self.crdt.commit();
        self.rebuild();
        let caret = self.caret;
        self.finish(EditHint::Full, true, caret)
    }

    fn apply_style(&mut self, id: &str, name: &str) {
        self.crdt.set_para_prop(id, "@style", Some(name));
        match format::outline_level(&self.styles, name) {
            Some(level) => {
                self.crdt.set_para_prop(id, "@h", Some("1"));
                self.crdt
                    .set_para_prop(id, "text:outline-level", Some(&level.to_string()));
            }
            None => {
                self.crdt.set_para_prop(id, "@h", None);
                self.crdt.set_para_prop(id, "text:outline-level", None);
            }
        }
    }

    /// For a range: each editable paragraph's flat index, ID and CRDT range.
    fn ranges(&self, a: Pos, b: Pos) -> Vec<(usize, String, usize, usize)> {
        (a.0..=b.0)
            .filter_map(|f| {
                let (id, map) = self.para_at(f)?;
                let lo = if f == a.0 { a.1 } else { 0 };
                let hi = if f == b.0 { b.1 } else { self.para_len(f) };
                let s = map.to_pos(lo, true, Snap::Before);
                let e = map.to_pos(hi, false, Snap::After);
                (e > s).then_some((f, id, s, e))
            })
            .collect()
    }

    /// The document as ODT: the source file, with every edited node
    /// regenerated and everything else copied byte for byte.
    pub fn save(&mut self) -> Result<Saved, String> {
        self.end_group();
        let l = self.crdt.read();
        let ex = codec::export(&l, &self.base);
        let mut touched = ex.touched;
        // New automatic styles change their container, or, where the file
        // had none, the root the writer adds one to.
        if (ex.styles_added > 0 || self.styles_added)
            && let Some(src) = self.odt.source(skriv_model::PartKind::Content)
            && let Some(start) = src
                .find("<office:automatic-styles")
                .or_else(|| src.find("<office:document-content"))
        {
            touched.push(Origin {
                part: skriv_model::PartKind::Content,
                start,
                end: start + 1,
                start_tag_end: start + 1,
            });
        }
        // A block added to the body (Enter in a top-level paragraph that
        // leaves the original as it was) changes `office:text` without
        // touching any node: report the body itself, as the codec reports
        // containers whose children changed.
        let fresh = |b: &skriv_model::Block| match b {
            skriv_model::Block::Paragraph(p) => p.meta.origin.is_none(),
            skriv_model::Block::List(l) => l.meta.origin.is_none(),
            skriv_model::Block::Table(t) => t.meta.origin.is_none(),
            skriv_model::Block::Section(x) => x.meta.origin.is_none(),
            _ => false,
        };
        if ex.doc.body.iter().any(fresh)
            && let Some(src) = self.odt.source(skriv_model::PartKind::Content)
            && let Some(start) = src.find("<office:text")
        {
            touched.push(Origin {
                part: skriv_model::PartKind::Content,
                start,
                end: start + 1,
                start_tag_end: start + 1,
            });
        }
        self.odt.doc = ex.doc;
        let w = self.odt.write().map_err(|e| e.to_string())?;
        self.edited = false;
        Ok(Saved {
            bytes: w.bytes,
            content_xml: w.content_xml,
            styles_xml: w.styles_xml,
            meta_xml: w.meta_xml,
            touched,
        })
    }

    /// Paragraphs whose offset map disagrees with the CRDT (a check: the
    /// answer should be 0).
    pub fn map_mismatches(&self) -> usize {
        self.input
            .paras()
            .iter()
            .filter(|p| self.crdt.para_len(&p.id).is_some_and(|n| n != p.map.len()))
            .count()
    }

    /// Paragraphs that can't be edited (see [`Editor::editable`]).
    pub fn locked(&self) -> usize {
        (0..self.input.paras().len())
            .filter(|f| !self.editable(*f))
            .count()
    }

    /// Each paragraph whose map disagrees with the CRDT: its layout map
    /// and the CRDT's runs, abbreviated (for diagnosis).
    pub fn map_report(&self) -> Vec<String> {
        self.input
            .paras()
            .iter()
            .filter(|p| self.crdt.para_len(&p.id).is_some_and(|n| n != p.map.len()))
            .map(|p| {
                let runs: Vec<String> = self
                    .crdt
                    .para(&p.id)
                    .map(|lp| {
                        lp.runs
                            .iter()
                            .map(|r| match r.marks.get("obj") {
                                Some(o) => {
                                    format!("OBJ[{}]", o.chars().take(40).collect::<String>())
                                }
                                None => format!("{:?}", r.text),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                format!(
                    "text {:?}\n  map {:?}\n  crdt {:?}",
                    p.text, p.map.segs, runs
                )
            })
            .collect()
    }

    /// The source file's parts, as read (for fidelity checks).
    pub fn source(&self, kind: skriv_model::PartKind) -> Option<&str> {
        self.odt.source(kind)
    }

    // ------------------------------------------------------------- internals

    fn refuse(&self, why: &str) -> Outcome {
        Outcome {
            ok: false,
            error: Some(why.to_owned()),
            pages: self.pages().pages.len(),
            caret: self.caret,
            ..Outcome::default()
        }
    }

    /// Paragraph `flat`'s ID and map, if the document store can edit it.
    /// Some paragraphs are laid out but held as one opaque block (a section
    /// inside a table, a table the store can't model yet): not editable.
    fn para_at(&self, flat: usize) -> Option<(String, ParaMap)> {
        self.input
            .paras()
            .get(flat)
            .filter(|p| !self.locked.contains(&p.id))
            .map(|p| (p.id.clone(), p.map.clone()))
    }

    fn find_locked(&mut self) {
        self.locked = self
            .input
            .paras()
            .iter()
            .filter(|p| self.crdt.para_len(&p.id).is_none())
            .map(|p| p.id.clone())
            .collect();
    }

    /// Where paragraph `flat` is in the layout input: its block, and in a
    /// table, the row, cell and index in the cell.
    fn block_of(&self, flat: usize) -> Option<(usize, Option<CellAt>)> {
        let mut i = 0;
        for (b, blk) in self.input.blocks.iter().enumerate() {
            match blk {
                Block::Para(_) => {
                    if i == flat {
                        return Some((b, None));
                    }
                    i += 1;
                }
                Block::Table(t) => {
                    for (r, row) in t.rows.iter().enumerate() {
                        for (c, cell) in row.iter().enumerate() {
                            if flat < i + cell.paras.len() {
                                return Some((b, Some((r, c, flat - i))));
                            }
                            i += cell.paras.len();
                        }
                    }
                }
            }
        }
        None
    }

    /// After paragraph `flat` was split into it and `new_id` (in one flow):
    /// re-derive the two and splice the new one into the layout input,
    /// instead of rebuilding the document.
    fn splice_split(&mut self, flat: usize, new_id: &str) -> Option<EditHint> {
        let (b, cell) = self.block_of(flat)?;
        let old = self.map(flat);
        let lp = self.crdt.para(new_id)?;
        self.rederive(flat);
        let (mp, created) = self.exporter.para(&lp, &self.base);
        self.styles.content_automatic.extend(created);
        let np = from_model::para(&self.styles, &mp, None, old.list_indent);
        match cell {
            None => {
                self.input.blocks.insert(b + 1, Block::Para(np));
                Some(EditHint::Splice {
                    first: b,
                    removed: 1,
                    inserted: 2,
                    flat_delta: 1,
                })
            }
            Some((r, c, k)) => {
                let Block::Table(t) = &mut self.input.blocks[b] else {
                    return None;
                };
                t.rows[r][c].paras.insert(k + 1, np);
                Some(EditHint::Splice {
                    first: b,
                    removed: 1,
                    inserted: 1,
                    flat_delta: 1,
                })
            }
        }
    }

    /// After paragraph `flat + 1` was joined into `flat` (one flow): drop
    /// it from the layout input and re-derive `flat`.
    fn splice_join(&mut self, flat: usize) -> Option<EditHint> {
        let (ba, ca) = self.block_of(flat)?;
        let (bb, cb) = self.block_of(flat + 1)?;
        let hint = match (ca, cb) {
            (None, None) if bb == ba + 1 => {
                self.input.blocks.remove(bb);
                EditHint::Splice {
                    first: ba,
                    removed: 2,
                    inserted: 1,
                    flat_delta: -1,
                }
            }
            (Some((r, c, k)), Some((r2, c2, _))) if ba == bb && (r, c) == (r2, c2) => {
                let Block::Table(t) = &mut self.input.blocks[ba] else {
                    return None;
                };
                t.rows[r][c].paras.remove(k + 1);
                EditHint::Splice {
                    first: ba,
                    removed: 1,
                    inserted: 1,
                    flat_delta: -1,
                }
            }
            _ => return None,
        };
        self.rederive(flat);
        Some(hint)
    }

    /// Whether paragraph `flat` can be edited (see [`Editor::para_at`]).
    pub fn editable(&self, flat: usize) -> bool {
        self.para_at(flat).is_some()
    }

    fn map(&self, flat: usize) -> ParaMap {
        self.input
            .paras()
            .get(flat)
            .map(|p| p.map.clone())
            .unwrap_or_default()
    }

    /// Where a paragraph lives: the body (`None`) or a table cell.
    fn place(&self, flat: usize) -> Option<(usize, usize, usize)> {
        let mut i = 0;
        for (b, blk) in self.input.blocks.iter().enumerate() {
            match blk {
                Block::Para(_) => {
                    if i == flat {
                        return None;
                    }
                    i += 1;
                }
                Block::Table(t) => {
                    for (r, row) in t.rows.iter().enumerate() {
                        for (c, cell) in row.iter().enumerate() {
                            if flat < i + cell.paras.len() {
                                return Some((b, r, c));
                            }
                            i += cell.paras.len();
                        }
                    }
                }
            }
        }
        None
    }

    /// Paste: lines become paragraphs.
    fn paste(&mut self, at: Pos, text: &str, now: f64) -> Outcome {
        self.end_group();
        self.begin(Kind::Structure, at, now);
        let mut at = at;
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                let Some((pid, map)) = self.para_at(at.0) else {
                    break;
                };
                let pos = map.to_pos(at.1, true, Snap::After);
                if !self.crdt.split_para(&pid, pos, &NodeId::mint().0) {
                    break;
                }
                self.rebuild();
                at = (at.0 + 1, 0);
            }
            if !line.is_empty()
                && let Some((pid, map)) = self.para_at(at.0)
            {
                let pos = map.to_pos(at.1, true, Snap::After);
                self.crdt.insert_text(&pid, pos, line);
                self.textify(&pid);
                self.rederive(at.0);
                at = (at.0, self.map(at.0).to_offset(pos + line.chars().count()));
            }
        }
        self.crdt.commit();
        self.rebuild();
        self.end_group();
        self.finish(EditHint::Full, true, at)
    }

    /// Open an undo step for an edit of `kind` with the caret at `caret`,
    /// or continue the open one.
    fn begin(&mut self, kind: Kind, caret: Pos, now: f64) {
        if let Some(g) = &self.group
            && (g.kind != kind
                || matches!(kind, Kind::Structure | Kind::Format)
                || now - g.last > BURST_MS)
        {
            self.end_group();
        }
        match &mut self.group {
            Some(g) => g.last = now,
            None => {
                self.crdt.commit();
                let _ = self.undo.group_start();
                self.undo_steps.push((caret, caret));
                self.redo_steps.clear();
                self.group = Some(Group { kind, last: now });
            }
        }
    }

    fn end_group(&mut self) {
        if self.group.take().is_some() {
            self.crdt.commit();
            self.undo.group_end();
        }
    }

    /// Re-derive paragraph `flat` from the CRDT (after an edit inside it).
    fn rederive(&mut self, flat: usize) {
        let Some((pid, old)) = self.para_at(flat) else {
            return;
        };
        let Some(lp) = self.crdt.para(&pid) else {
            return;
        };
        let (mp, created) = self.exporter.para(&lp, &self.base);
        self.styles.content_automatic.extend(created);
        let np = from_model::para(&self.styles, &mp, old.label, old.list_indent);
        if let Some(p) = self.input.para_mut(flat) {
            *p = np;
        }
    }

    /// Move paragraph `b`'s text (with its formatting) to the end of `a`,
    /// and remove `b`, or the list item it was alone in.
    fn merge_into(&mut self, a: &str, b: &str) {
        let (Some(pb), Some(len)) = (self.crdt.para(b), self.crdt.para_len(a)) else {
            return;
        };
        let mut at = len;
        for r in &pb.runs {
            let n = r.text.chars().count();
            if n == 0 {
                continue;
            }
            self.crdt.insert_text(a, at, &r.text);
            // Clear marks the inserted text inherited, then set its own.
            if let Some(pa) = self.crdt.para(a) {
                let keys: Vec<String> = pa
                    .runs
                    .iter()
                    .flat_map(|r| r.marks.keys().cloned())
                    .collect();
                for k in keys {
                    if !r.marks.contains_key(&k) {
                        self.crdt.mark(a, at, at + n, &k, None);
                    }
                }
            }
            for (k, v) in &r.marks {
                self.crdt.mark(a, at, at + n, k, Some(v));
            }
            at += n;
        }
        match self.places.items.get(b).cloned() {
            Some(it) if it.paras == 1 => {
                // The item's other children (a nested list) go to the end
                // of the item `a` is in, before the emptied item goes.
                let mut after = self
                    .places
                    .items
                    .get(a)
                    .and_then(|ia| ia.rest.last().cloned())
                    .unwrap_or_else(|| a.to_owned());
                for r in &it.rest {
                    if self.crdt.move_block_after(r, &after) {
                        after = r.clone();
                    }
                }
                self.crdt.delete_block(&it.item);
            }
            _ => {
                self.crdt.delete_block(b);
            }
        }
        self.crdt.refresh();
    }

    /// The text of a number-valued cell was edited: it is a text cell now,
    /// as when someone types text into such a cell in LibreOffice.
    fn textify(&mut self, pid: &str) {
        if let Some(cell) = self.places.valued.remove(pid) {
            for k in VALUE_ATTRS {
                self.crdt.set_container_prop(&cell, k, None);
            }
            self.places.valued.retain(|_, c| *c != cell);
        }
    }

    /// Re-derive everything from the CRDT.
    fn rebuild(&mut self) {
        let (places, styles, input, omitted) = derive(&self.crdt, &self.base, &self.masters);
        self.places = places;
        self.styles = styles;
        self.exporter = ParaExporter::new(&self.styles);
        self.input = input;
        self.omitted = omitted;
        self.find_locked();
        self.count_missing_images();
    }

    fn finish(&mut self, hint: EditHint, structural: bool, caret: Pos) -> Outcome {
        let dirty = self.relayout(&hint);
        let n = self.input.paras().len();
        let caret = if n == 0 {
            (0, 0)
        } else {
            let f = caret.0.min(n - 1);
            (f, caret.1.min(self.para_len(f)))
        };
        self.caret = caret;
        if let Some(s) = self.undo_steps.last_mut()
            && self.group.is_some()
        {
            s.1 = caret;
        }
        self.edited = true;
        Outcome {
            ok: true,
            error: None,
            pages: self.pages().pages.len(),
            dirty,
            structural,
            caret,
        }
    }

    /// Lay out again and return the pages whose content changed.
    fn relayout(&mut self, hint: &EditHint) -> Vec<usize> {
        let old_len = self.page_hashes.len();
        self.engine.layout(&self.input, hint);
        let pages = self.engine.pages();
        let rebuilt = match hint {
            EditHint::Full => 0..pages.pages.len(),
            EditHint::Para(_) | EditHint::Splice { .. } => self.engine.rebuilt.clone(),
        };
        let paras = self.input.paras();
        self.page_hashes.resize(pages.pages.len(), 0);
        let mut dirty = Vec::new();
        for i in 0..pages.pages.len() {
            if rebuilt.contains(&i) || i >= old_len {
                let h = page_hash(&pages.pages[i], &paras);
                if h != self.page_hashes[i] {
                    self.page_hashes[i] = h;
                    dirty.push(i);
                }
            }
        }
        dirty
    }
}

/// The media type of a picture a browser can draw: from its bytes, else
/// its name, else the manifest's word for it.
fn image_mime(name: &str, bytes: &[u8], manifest: Option<&str>) -> Option<&'static str> {
    let head = &bytes[..bytes.len().min(512)];
    let text = String::from_utf8_lossy(head);
    let sniffed = if bytes.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if text.contains("<svg") {
        Some("image/svg+xml")
    } else {
        None
    };
    if sniffed.is_some() {
        return sniffed;
    }
    let ext = name.rsplit('.').next().map(str::to_ascii_lowercase);
    match (ext.as_deref(), manifest) {
        (Some("svg"), _) | (_, Some("image/svg+xml")) => Some("image/svg+xml"),
        (Some("png"), _) | (_, Some("image/png")) => Some("image/png"),
        (Some("jpg" | "jpeg"), _) | (_, Some("image/jpeg")) => Some("image/jpeg"),
        (Some("gif"), _) | (_, Some("image/gif")) => Some("image/gif"),
        (Some("webp"), _) | (_, Some("image/webp")) => Some("image/webp"),
        _ => None,
    }
}

/// What a page shows, independent of flat paragraph numbering.
fn page_hash(p: &skriv_layout::Page, paras: &[&input::Para]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let q = |v: f32| (v * 64.0).round() as i64;
    p.lines.len().hash(&mut h);
    for l in &p.lines {
        (&l.id, l.range.start, l.range.end, l.hyphen).hash(&mut h);
        if let Some(para) = paras.get(l.para) {
            para.text
                .chars()
                .skip(l.range.start)
                .take(l.range.len() + 1)
                .for_each(|c| c.hash(&mut h));
        }
        (q(l.y), q(l.height), q(l.baseline)).hash(&mut h);
        for c in &l.carets {
            q(*c).hash(&mut h);
        }
        for r in &l.runs {
            (q(r.x), r.bold, r.italic, q(r.size), q(r.word_spacing)).hash(&mut h);
        }
    }
    for i in &p.images {
        (&i.id, &i.href, q(i.x), q(i.y), q(i.w), q(i.h)).hash(&mut h);
    }
    (p.width.to_bits(), p.height.to_bits()).hash(&mut h);
    for l in &p.furniture.lines {
        (&l.id, l.range.start, l.range.end).hash(&mut h);
        (q(l.y), q(l.height)).hash(&mut h);
        for c in &l.carets {
            q(*c).hash(&mut h);
        }
    }
    for i in &p.furniture.images {
        (&i.href, q(i.x), q(i.y), q(i.w), q(i.h)).hash(&mut h);
    }
    p.furniture.cells.len().hash(&mut h);
    // The notes: their lines and what they show.
    for l in &p.notes.lines {
        (&l.id, l.range.start, l.range.end).hash(&mut h);
        (q(l.y), q(l.height)).hash(&mut h);
        for c in &l.carets {
            q(*c).hash(&mut h);
        }
    }
    p.notes.texts.hash(&mut h);
    if let Some(r) = &p.notes.rule {
        (q(r.x), q(r.y), q(r.w), q(r.h)).hash(&mut h);
    }
    p.cells.len().hash(&mut h);
    for c in &p.cells {
        (q(c.x), q(c.y), q(c.w), q(c.h), &c.background).hash(&mut h);
        for b in [&c.top, &c.bottom, &c.left, &c.right] {
            b.as_ref()
                .map(|b| (q(b.width), &b.color, &b.style))
                .hash(&mut h);
        }
    }
    h.finish()
}

#[cfg(test)]
mod tests;
