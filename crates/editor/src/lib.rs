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
//! - every other change (Enter, joins, deletions across paragraphs, paste,
//!   lists, styles, undo and redo) is found from Loro's events: they name
//!   the top-level nodes of the body that changed, those are read again from
//!   the CRDT, compared with what was derived from them before (by ID, and
//!   for body paragraphs by content hash), and only the run of top-level
//!   blocks that differs is exported, converted and spliced into the layout
//!   input and the paginator (see [`Editor::sync`]). Anything unusual
//!   (styles changed) derives the whole document again.
//!
//! Positions in this API are layout positions: a paragraph's flat index
//! (document order, tables row by row) and a character offset in its layout
//! text. Each paragraph's [`ParaMap`] turns them into CRDT positions, where
//! an inline object (a field, a footnote, a bookmark) is one position.
//!
//! **Undo** is Loro's `UndoManager`, in steps the editor groups: a burst of
//! typing (or of deleting) is one step; Enter, a join, a paste or a change
//! of formatting is one.

mod collab;
mod datetime;
mod format;
mod lang;
mod links;
mod lists;
#[doc(hidden)]
pub mod longdoc;
mod notes;
mod pagesetup;
mod parafmt;
mod paste;
mod pictures;
mod stdstyles;
pub use pictures::{Anchor, Placement, placement_of};
mod places;
mod tables;
mod textbox;
pub use captions::{CAPTION_STYLE, CaptionOptions, sequence_name};
pub use textbox::{BOX_STYLE, BoxOptions};
mod captions;
mod toc;
mod xrefs;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use loro::TreeID;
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

pub use datetime::{FormatInfo, formats as date_time_formats};
pub use format::{CharProp, CharSet, StyleInfo, ValueProp};
pub use lang::{LangChoice, LangValue, proof_code};
pub use links::{LinkError, LinkInfo, check_href, openable};
pub use lists::ListKind;
pub use loro::UndoManager;
pub use pagesetup::PageSetup;
pub use parafmt::{LineSpec, ParaChange, ParaValues, TabInfo, TabSpec};
pub use paste::{PasteBlock, PasteList, PastePic, PasteRun};
pub use pictures::{MAX_PICTURE_BYTES, Sniffed, TOO_LARGE, UNSUPPORTED, sniff};
use places::Places;

/// A top-level block of the body (a paragraph, section, list, table or
/// embed) as the editor derived it: what it came from in the CRDT, and what
/// it became in the layout input.
struct Top {
    id: String,
    /// The tree node it lives in: for a body paragraph, its flow.
    root: TreeID,
    /// A hash of a body paragraph's content (a section, list or table has
    /// none: it is derived again whenever the events touch it).
    sig: Option<u64>,
    /// Layout input blocks it gave, and flat paragraphs in them.
    blocks: usize,
    paras: usize,
    /// What its conversion left out, and the pictures it places that the
    /// package doesn't hold.
    omitted: Omissions,
    keys: Vec<places::Key>,
    /// The notes cited in it (their node IDs: the notes container's children).
    notes: Vec<String>,
}

/// A top-level block as the CRDT holds it now, when the derived one is
/// compared with it.
struct Cand {
    id: String,
    root: TreeID,
    sig: Option<u64>,
    /// Read again (its top-level node was touched). Otherwise the derived
    /// one is taken to be current.
    node: Option<LNode>,
}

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
    pub strike: bool,
    pub superscript: bool,
    pub subscript: bool,
    /// Background (highlight) `#rrggbb`; none is no background (or several).
    pub background: Option<String>,
    pub mixed_background: bool,
    pub direct_background: bool,
    /// The family drawn (`Liberation Sans`); none where there are several.
    pub font: Option<String>,
    pub mixed_font: bool,
    /// Whether a font is set directly (not just by the style).
    pub direct_font: bool,
    /// The first paragraph's alignment: start, center, end or justify.
    pub align: Option<&'static str>,
}

struct Group {
    kind: Kind,
    last: f64,
}

/// The undo state to restore when an edit is refused after it opened its
/// step without changing anything (see [`Editor::refuse_begun`]).
struct Begun {
    /// Loro's undo stack depth before the step.
    undo_count: usize,
    redo_steps: Vec<Step>,
    redo_marks: Vec<Mark>,
    legacy_redo: Vec<Mark>,
}

/// A paragraph's place in a table: row, cell, and index in the cell.
type CellAt = (usize, usize, usize);

/// One undo step's carets: before it, and after it.
type Step = (Pos, Pos);

/// What an undo step changed, as two versions of the document (Loro
/// frontiers, encoded): where it stood before the step and after it.
#[derive(Clone, Debug, Default)]
struct Mark {
    before: Vec<u8>,
    after: Vec<u8>,
}

/// The origin of commits that put the document back for an undo or redo of
/// a persisted step: the undo manager leaves them out of its stack.
const PERSISTED_ORIGIN: &str = "skriv:persisted-undo";

/// What a snapshot keeps besides the Loro state: the undo steps and the
/// document's lineage.
#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    undo: Vec<(Vec<u8>, Vec<u8>)>,
    lineage: (u64, i32),
}

/// How many undo steps a snapshot keeps.
const KEPT_STEPS: usize = 100;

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
    /// For a batch of remote updates: how many were taken in before it
    /// stopped. Absent for every other outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied: Option<usize>,
    /// For remote updates: some of it waits for changes that haven't arrived
    /// yet (Loro holds it until they do).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
}

/// What [`Editor::replace_all`] did.
#[derive(Debug, Clone)]
pub struct Replaced {
    pub outcome: Outcome,
    /// Ranges replaced.
    pub replaced: usize,
    /// Ranges left alone: in paragraphs that can't be edited, or overlapping.
    pub skipped: usize,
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
    /// The saved bytes are now the baseline: the next save copies untouched
    /// elements from them. False when that couldn't be done safely (the
    /// baseline is still the file the document was opened from).
    pub rebased: bool,
}

pub struct Editor {
    odt: skriv_odf::Odt,
    /// The master pages as the document has them now: as read, with the
    /// page layout edits and the headers and footers the CRDT holds applied
    /// (see [`Editor::refresh_masters`]).
    masters: Vec<skriv_model::MasterPage>,
    /// The master pages as read from the file.
    masters_src: Vec<skriv_model::MasterPage>,
    base: Baseline,
    crdt: LoroFlowDocument,
    undo: UndoManager,
    /// Local commits as updates, once [`Editor::sync_start`] was called.
    outbox: Option<collab::Outbox>,
    /// The peer whose seed history this document grew from, and how many
    /// ops of it the seed has (see [`Editor::sync_compatible`]).
    lineage: (u64, i32),
    /// The styles the layout input was resolved against.
    styles: Styles,
    exporter: ParaExporter,
    input: input::Doc,
    omitted: Omissions,
    title: Option<String>,
    engine: Paginator,
    /// Which of the font files ([`skriv_layout::fonts::FILES`]) the engine has.
    faces: [bool; 8],
    /// Fonts were given as a whole set ([`Editor::open`]): nothing is tracked.
    all_faces: bool,
    /// The document has been laid out (see [`Editor::read`]).
    laid_out: bool,
    page_hashes: Vec<u64>,
    group: Option<Group>,
    /// What [`Editor::begin`] changed when it opened `group`, to put back if
    /// the edit is refused before it made any change.
    begun: Option<Begun>,
    undo_steps: Vec<Step>,
    redo_steps: Vec<Step>,
    /// Where the document stood before and after each undo step, beside
    /// `undo_steps` (see [`Editor::undo_persisted`]).
    marks: Vec<Mark>,
    redo_marks: Vec<Mark>,
    /// Undo steps from before the snapshot this was opened from, oldest
    /// first, and the ones of them undone since.
    legacy: Vec<Mark>,
    legacy_redo: Vec<Mark>,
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
    /// Named styles were added to the document since opening (the link
    /// styles): `styles.xml` changes.
    named_added: bool,
    /// Hash of the ODT's source parts: ties a snapshot to its file.
    source_hash: u64,
    /// After a save made the saved file the baseline: the IDs its nodes get
    /// when it is read (from where they sit in it) → the IDs the CRDT knows
    /// them by. A snapshot carries this, so the saved file can be read again
    /// beside it.
    renames: BTreeMap<String, String>,
    /// The body's top-level blocks as derived, in order (see [`Top`]).
    tops: Vec<Top>,
    /// What the page styles and page size leave out (not the body).
    shell_omitted: Omissions,
    /// A hash of each note's body paragraphs in the CRDT, by note ID, as
    /// last derived: what tells which citing paragraphs a structural edit,
    /// an undo or a redo changed the notes of (see [`Editor::resync`]).
    note_sigs: HashMap<String, u64>,
    /// An edit inside a paragraph changed how many note paragraphs follow
    /// the body: the layout must renumber the notes after it.
    notes_shifted: bool,
    /// How many paragraphs each text box the store holds has, in order: when
    /// it changes the lines of the boxes' paragraphs are numbered again, so
    /// everything is laid out again.
    box_shape: Vec<usize>,
    /// Containers of text boxes a paste made ready, put into the document
    /// inside the paste's undo step.
    pending_boxes: Vec<LNode>,
    /// How the document numbers its notes, and the citation each note
    /// shows (its number in the sequence): kept current by
    /// [`Editor::renumber_notes`] after every edit.
    numbering: from_model::NoteNumbering,
    note_labels: from_model::NoteLabels,
    /// What caption numbers and cross-references show (see `xrefs.rs`), and
    /// the analysis it came from.
    refs: std::rc::Rc<skriv_layout::xref::Refs>,
    xan: skriv_layout::xref::Analysis,
    /// How often the document was derived in pieces ([`Editor::sync`]) and
    /// whole, since opening (diagnosis and tests).
    derivations: (usize, usize),
    /// A second anchor of a picture was hidden or shown again outside the
    /// paragraph the edit was in: the layout starts over (see `fix_dups`).
    dups_flipped: bool,
    /// Compare every edit's result with a fresh derivation (see
    /// [`Editor::check_derived`]).
    #[cfg(debug_assertions)]
    verify: bool,
}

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

/// What a snapshot holds besides the Loro state.
struct Unwrapped<'a> {
    loro: &'a [u8],
    renames: BTreeMap<String, String>,
    pictures: Vec<(String, Vec<u8>, &'static str)>,
    undo: Vec<(Vec<u8>, Vec<u8>)>,
    lineage: Option<(u64, i32)>,
}

/// A snapshot taken apart.
fn unwrap_snapshot(snap: &[u8], want: u64) -> Result<Unwrapped<'_>, String> {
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
fn node_ids(doc: &skriv_model::Document) -> Vec<String> {
    let mut ids = Vec::new();
    skriv_model::for_each_node_mut(&mut doc.clone(), &mut |_, m| ids.push(m.id.0.clone()));
    ids
}

/// Give nodes the IDs `renames` names (by the ID each has now).
fn rename_nodes(doc: &mut skriv_model::Document, renames: &BTreeMap<String, String>) {
    if renames.is_empty() {
        return;
    }
    skriv_model::for_each_node_mut(doc, &mut |_, m| {
        if let Some(n) = renames.get(&m.id.0) {
            m.id = NodeId(n.clone());
        }
    });
}

/// The second part of a text box's region (see `Editor::region`): past any
/// note's index in its paragraph.
const BOX_REGION: usize = 1 << 30;

/// How documents are seeded: bump it whenever a build seeds the same file
/// differently (`from_model`, the CRDT projection, the Loro layout of the
/// seed), and update the pinned digest in `tests/collab.rs`. It is mixed into
/// the seed peer, so such a build gets another lineage and
/// [`Editor::sync_compatible`] refuses to merge with the old one. Without
/// it two builds would make ops with the same (peer, counter) IDs and
/// different content, which Loro takes for the same op.
pub const SEED_FORMAT: u32 = 4;

/// The peer that makes the document from a file: the same for everyone who
/// opens the same file with a build that seeds alike, and another for any
/// other file or seed format, so seeds that differ never share an op ID.
fn seed_peer(source_hash: u64) -> u64 {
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
fn legacy_seed_peer(source_hash: u64) -> u64 {
    (source_hash & (u64::MAX >> 1)).max(1)
}

fn fresh_peer() -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    NodeId::mint().0.hash(&mut h);
    // Loro reserves u64::MAX.
    h.finish() & (u64::MAX >> 1)
}

/// Everything derived from the CRDT, the whole document at once: where
/// paragraphs sit, the resolved styles and the layout input. The editor
/// derives it in pieces (see [`Editor::rebuild`] and [`Editor::sync`]); this
/// is what they must agree with ([`Editor::check_derived`]).
#[cfg(debug_assertions)]
fn derive(
    crdt: &LoroFlowDocument,
    base: &Baseline,
    masters: &[skriv_model::MasterPage],
    pages: &HashMap<String, usize>,
) -> (Places, Styles, input::Doc, Omissions) {
    let l = crdt.read();
    let places = Places::of(&l);
    let ex = codec::export(&l, base);
    let (mut input, omitted) = from_model::build_with_pages(&ex.doc, masters, pages);
    input.hide_duplicate_pictures();
    (places, ex.doc.styles, input, omitted)
}

/// The IDs of the notes cited in the paragraphs of `node` (a note is
/// cited by an `obj` mark holding its `Note`).
fn cited_notes(node: &LNode) -> Vec<String> {
    fn walk(n: &LNode, out: &mut Vec<String>) {
        match n {
            LNode::Para(p) => {
                for r in &p.runs {
                    let Some(j) = r.marks.get("obj") else {
                        continue;
                    };
                    if j.starts_with("{\"Note\"") {
                        if let Some(skriv_model::Inline::Note(n)) = codec::parse_object(j) {
                            out.push(n.meta.id.0);
                        }
                    } else if j.starts_with("{\"Frame\"")
                        && let Some(skriv_model::Inline::Frame(f)) = codec::parse_object(j)
                        && let Some(tb) = f.stripped_box()
                    {
                        // A text box whose paragraphs are in the store.
                        out.push(tb.meta.id.0.clone());
                    }
                }
            }
            LNode::Container { children, .. } => children.iter().for_each(|c| walk(c, out)),
            LNode::Table(t) => {
                for c in t.cells.iter().flatten() {
                    c.blocks.iter().for_each(|b| walk(b, out));
                }
            }
            LNode::Embed { .. } => {}
        }
    }
    let mut out = Vec::new();
    walk(node, &mut out);
    out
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
        Self::start(bytes, None, fonts, true)
    }

    /// Read an ODT and derive everything except the layout, which needs
    /// fonts: ask [`Editor::needed_faces`], give the files with
    /// [`Editor::add_face`] (`loaded` are the ones already at hand), then
    /// [`Editor::lay_out`]. Fonts that arrive later (background loading) go
    /// through `add_face` as well.
    pub fn read(
        bytes: Vec<u8>,
        snapshot: Option<&[u8]>,
        loaded: Vec<(usize, Vec<u8>)>,
    ) -> Result<Editor, String> {
        let mut ed = Self::start(bytes, snapshot, Vec::<Vec<u8>>::new(), false)?;
        ed.all_faces = false;
        for (i, data) in loaded {
            ed.register(i, data);
        }
        Ok(ed)
    }

    fn register(&mut self, i: usize, data: Vec<u8>) {
        if let Some(f) = self.faces.get_mut(i)
            && !*f
        {
            *f = true;
            self.engine.add_font(data);
        }
    }

    /// The font files (indices into [`skriv_layout::fonts::FILES`]) the
    /// document's text asks for: each family's regular (empty paragraphs,
    /// labels, line heights) and every weight and slant its runs use, in
    /// the body, notes, headers and footers.
    pub fn needed_faces(&self) -> Vec<usize> {
        use skriv_layout::fonts::face_index;
        use skriv_layout::input::Content;
        let mut need = [false; 8];
        fn para(p: &input::Para, need: &mut [bool; 8]) {
            need[face_index(&p.style.font, false, false)] = true;
            if !p.text.is_empty() {
                for s in &p.spans {
                    need[face_index(&s.font, s.bold, s.italic)] = true;
                }
            }
            for n in &p.notes {
                for q in &n.paras {
                    para(q, need);
                }
            }
            // The text of boxes and captions.
            for b in p.images.iter().filter_map(|i| i.look.boxed.as_ref()) {
                for q in &b.paras {
                    para(q, need);
                }
            }
        }
        fn blocks(bs: &[Block], need: &mut [bool; 8]) {
            for b in bs {
                for p in b.paras() {
                    para(p, need);
                }
            }
        }
        blocks(&self.input.blocks, &mut need);
        for f in &self.input.formats {
            for a in [&f.header, &f.footer] {
                for c in [&a.normal, &a.left, &a.first] {
                    if let Content::Blocks(b) = c {
                        blocks(b, &mut need);
                    }
                }
            }
        }
        (0..8).filter(|&i| need[i]).collect()
    }

    /// Needed faces the engine does not have yet.
    pub fn missing_faces(&self) -> Vec<usize> {
        if self.all_faces {
            return Vec::new();
        }
        let mut v = self.needed_faces();
        v.retain(|&i| !self.faces[i]);
        v
    }

    /// Give the engine font file `i`. When the document is laid out and
    /// had asked for this face, it is laid out again; true then.
    pub fn add_face(&mut self, i: usize, data: Vec<u8>) -> bool {
        if i >= 8 || self.faces[i] {
            return false;
        }
        let was_missing = self.laid_out && !self.all_faces && self.needed_faces().contains(&i);
        self.register(i, data);
        if was_missing {
            self.engine.forget_layouts();
            self.relayout(&EditHint::Full);
        }
        was_missing
    }

    /// Lay the document out (after [`Editor::read`]).
    pub fn lay_out(&mut self) {
        self.relayout(&EditHint::Full);
        for _ in 0..3 {
            if !self.settle_pages() {
                break;
            }
            self.relayout(&EditHint::Full);
        }
        self.laid_out = true;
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
        Self::start(bytes, Some(snapshot), fonts, true)
    }

    fn start<I>(
        bytes: Vec<u8>,
        snapshot: Option<&[u8]>,
        fonts: I,
        lay_out: bool,
    ) -> Result<Editor, String>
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
        let mut renames = BTreeMap::new();
        let mut loro_bytes = None;
        let mut legacy_pictures = Vec::new();
        let mut persisted_undo = Vec::new();
        let mut snapshot_lineage = None;
        if let Some(snap) = snapshot {
            let u = unwrap_snapshot(snap, source_hash)?;
            loro_bytes = Some(u.loro);
            snapshot_lineage = u.lineage;
            persisted_undo = u
                .undo
                .into_iter()
                .map(|(before, after)| Mark { before, after })
                .collect();
            renames = u.renames;
            // `SKS3` and `SKS4` snapshots kept the pictures beside the Loro
            // state; they now live in it (see `pictures.rs`).
            legacy_pictures = u.pictures;
        }
        // A file saved by an earlier session reads with IDs of its own; the
        // snapshot knows its nodes by the IDs they had in the CRDT.
        let mut model = odt.doc.clone();
        rename_nodes(&mut model, &renames);
        let (mut l, mut base) = codec::import(&model);
        // Page styles: read from styles.xml. Their headers and footers are
        // paragraphs in a container of the CRDT (`codec::MASTERS_KIND`); the
        // page layouts' edited properties are entries of its style map.
        let masters_src = odt.masters();
        if let Some(m) = codec::import_masters(&masters_src, &odt.doc.styles, &mut base) {
            l.body.push(m);
        }
        let masters = masters_src.clone();
        let mut crdt = match loro_bytes {
            // Every peer opening this file makes the same seed, under the
            // same peer: it is one history they share, so their edits
            // merge. Edits are made under a peer of its own.
            None => {
                let mut c = LoroFlowDocument::create(&l, seed_peer(source_hash));
                c.set_peer(fresh_peer());
                c
            }
            // A peer of its own: ops made now must not collide with an
            // earlier session's (or another tab's) under the same ID.
            Some(bytes) => LoroFlowDocument::load(bytes, fresh_peer())
                .map_err(|e| format!("this snapshot is damaged ({e})"))?,
        };
        for (n, b, _) in &legacy_pictures {
            if !odt.has_part(n) {
                crdt.put_picture(n, b, pictures::BYTES_ORIGIN);
            }
        }
        let lineage = match snapshot_lineage {
            Some(l) => l,
            // A snapshot that does not name its lineage was seeded before
            // `SEED_FORMAT` existed; one that does has it in `Some` above.
            None => {
                let peer = if snapshot.is_some() {
                    legacy_seed_peer(source_hash)
                } else {
                    seed_peer(source_hash)
                };
                (peer, crdt.seed_end(peer))
            }
        };
        let styles = odt.doc.styles.clone();
        let numbering = from_model::NoteNumbering::of(&styles);
        let (input, omitted) = from_model::shell(&styles, &masters);
        let places = Places::default();
        let mut undo = UndoManager::new(&crdt.doc);
        undo.set_merge_interval(0);
        undo.add_exclude_origin_prefix(PERSISTED_ORIGIN);
        undo.add_exclude_origin_prefix(pictures::BYTES_ORIGIN);
        let mut engine = Paginator::new(fonts);
        // Greedy breaking everywhere: LibreOffice's own (ADR 0007).
        engine.breaker = Breaker::Greedy;
        let mut ed = Editor {
            exporter: ParaExporter::new(&styles),
            odt,
            masters,
            masters_src,
            base,
            crdt,
            undo,
            outbox: None,
            lineage,
            styles,
            input,
            omitted,
            title,
            engine,
            faces: [lay_out; 8],
            all_faces: true,
            laid_out: false,
            page_hashes: Vec::new(),
            group: None,
            begun: None,
            undo_steps: Vec::new(),
            redo_steps: Vec::new(),
            marks: Vec::new(),
            redo_marks: Vec::new(),
            legacy: persisted_undo,
            legacy_redo: Vec::new(),
            caret: (0, 0),
            edited: false,
            places,
            locked: HashSet::new(),
            moved: HashMap::new(),
            styles_added: false,
            named_added: false,
            source_hash,
            renames,
            tops: Vec::new(),
            shell_omitted: Omissions::default(),
            derivations: (0, 0),
            dups_flipped: false,
            note_sigs: HashMap::new(),
            notes_shifted: false,
            box_shape: Vec::new(),
            pending_boxes: Vec::new(),
            numbering,
            note_labels: from_model::NoteLabels::new(),
            refs: Default::default(),
            xan: Default::default(),
            #[cfg(debug_assertions)]
            verify: cfg!(test),
        };
        ed.rebuild();
        if lay_out {
            ed.lay_out();
        }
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

    /// How many structural edits (and undos) so far were derived in pieces,
    /// and how many needed the whole document derived again.
    pub fn derivations(&self) -> (usize, usize) {
        self.derivations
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
        if let Some(b) = self.crdt.picture(href) {
            let mime = pictures::sniff(&b).map(|s| s.mime)?;
            return Some((b, mime.to_owned()));
        }
        let bytes = self.odt.part(href)?;
        let mime = image_mime(href, &bytes, self.odt.media_type(href).as_deref())?;
        Some((bytes, mime.to_owned()))
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Edited since the last [`Editor::save`].
    pub fn edited(&self) -> bool {
        self.edited
    }

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo() || self.group.is_some() || !self.legacy.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        self.undo.can_redo() || !self.legacy_redo.is_empty()
    }

    /// Characters in paragraph `flat`'s layout text.
    pub fn para_len(&self, flat: usize) -> usize {
        self.input
            .para_at_flat(flat)
            .map_or(0, |p| p.text.chars().count())
    }

    /// Type `text` at `at`. Line breaks in `text` split paragraphs. `now`
    /// is a clock in milliseconds, for grouping typing into undo steps.
    pub fn insert(&mut self, at: Pos, text: &str, now: f64) -> Outcome {
        let clean: String = text
            .chars()
            .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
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
        let took = self.put_text(&pid, pos, &clean);
        if took == 0 {
            return self.refuse_begun("the document refused the insertion");
        }
        self.textify(&pid);
        self.crdt.commit();
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos + took));
        self.finish(self.hint(at.0), false, caret)
    }

    /// Delete from `a` to `b` (in either order). Across paragraphs, the
    /// first and last are joined where the document allows it (within one
    /// flow: the body, a section, a list item, a table cell).
    pub fn delete(&mut self, a: Pos, b: Pos, now: f64) -> Outcome {
        let (a, b) = self.span(a, b);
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
            return self.finish(self.hint(a.0), false, caret);
        }
        if self.region(a.0) != self.region(b.0) {
            return self.refuse("a selection can't go between the text and a note");
        }
        if self.place(a.0) != self.place(b.0) {
            return self.refuse("a selection that leaves or enters a table can't be deleted yet");
        }
        let middle = match self.middle_ids(a.0, b.0) {
            Ok(m) => m,
            Err(why) => return self.refuse(why),
        };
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
        if !self.crdt.join_para(&pb) {
            self.merge_into(&pa, &pb);
        }
        self.textify(&pa);
        let hint = self.sync();
        let caret = (a.0, self.map(a.0).to_offset(s));
        self.finish(hint, true, caret)
    }

    /// Replace `a..b` (inside one paragraph) with `text` as one undo step:
    /// a spelling correction. `text` has no line breaks.
    pub fn replace(&mut self, a: Pos, b: Pos, text: &str, now: f64) -> Outcome {
        let (a, b) = self.span(a, b);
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
            return self.refuse_begun("the document refused the insertion");
        }
        self.textify(&pid);
        self.crdt.commit();
        self.rederive(a.0);
        let caret = (a.0, self.map(a.0).to_offset(s + text.chars().count()));
        self.finish(self.hint(a.0), false, caret)
    }

    /// Replace each of `ranges` (inside one paragraph each: found text)
    /// with `text` as one undo step and one derivation: the edits are made
    /// back to front, so earlier positions stay valid, and the document is
    /// synchronised once. Each replacement keeps the character formatting
    /// of the first character it replaces. An empty `text` deletes. Ranges
    /// in paragraphs that can't be edited (locked, hidden) and ranges that
    /// overlap an earlier one are skipped; the caret goes after the last
    /// replacement made.
    pub fn replace_all(&mut self, ranges: &[(Pos, Pos)], text: &str, now: f64) -> Replaced {
        let items: Vec<_> = ranges.iter().map(|&(a, b)| (a, b, 0)).collect();
        self.replace_with(&items, &[text], now)
    }

    /// As [`Editor::replace_all`], with a replacement of its own for each
    /// range (regular-expression replacement: `$1` and the like): `each`
    /// holds one text per range, in the order of `ranges`. Still one undo
    /// step and one derivation.
    pub fn replace_each(&mut self, ranges: &[(Pos, Pos)], each: &[&str], now: f64) -> Replaced {
        if each.len() != ranges.len() {
            return Replaced {
                outcome: self.refuse("can't replace this"),
                replaced: 0,
                skipped: ranges.len(),
            };
        }
        let items: Vec<_> = ranges
            .iter()
            .enumerate()
            .map(|(i, &(a, b))| (a, b, i))
            .collect();
        self.replace_with(&items, each, now)
    }

    /// Ranges with the index of their text in `texts`.
    fn replace_with(&mut self, ranges: &[(Pos, Pos, usize)], texts: &[&str], now: f64) -> Replaced {
        let fail = |ed: &Editor, why: &str| Replaced {
            outcome: ed.refuse(why),
            replaced: 0,
            skipped: ranges.len(),
        };
        if texts.iter().any(|t| t.chars().any(char::is_control)) {
            return fail(self, "can't replace this");
        }
        let mut sorted: Vec<(Pos, Pos, usize)> = ranges
            .iter()
            .map(|&(a, b, k)| if a <= b { (a, b, k) } else { (b, a, k) })
            .filter(|(a, b, _)| a.0 == b.0 && a != b)
            .collect();
        sorted.sort_unstable();
        // Per paragraph: its ranges in CRDT positions, with their texts.
        type Plan = (usize, String, Vec<(usize, usize, usize)>);
        let mut plans: Vec<Plan> = Vec::new();
        let mut last_end: Option<Pos> = None;
        let mut done = 0;
        for (a, b, k) in sorted {
            if last_end.is_some_and(|l| a < l) {
                continue;
            }
            if plans.last().is_none_or(|p| p.0 != a.0) {
                let Some((pid, _)) = self.para_at(a.0) else {
                    continue;
                };
                plans.push((a.0, pid, Vec::new()));
            }
            let Some(plan) = plans.last_mut().filter(|p| p.0 == a.0) else {
                continue;
            };
            let Some(map) = self.input.all_paras().get(a.0).map(|p| &p.map) else {
                continue;
            };
            let s = map.to_pos(a.1, true, Snap::Before);
            let e = map.to_pos(b.1, false, Snap::After);
            if e <= s {
                continue;
            }
            plan.2.push((s, e, k));
            last_end = Some(b);
            done += 1;
        }
        plans.retain(|p| !p.2.is_empty());
        if done == 0 {
            return fail(self, "nothing to replace");
        }
        let first = plans.first().map_or((0, 0), |p| (p.0, p.2[0].0));
        self.begin(Kind::Structure, first, now);
        // Back to front, so positions that are still to come stay valid.
        for (_, pid, rs) in plans.iter().rev() {
            let ok = if texts.len() == 1 {
                // One text for all: one call per paragraph.
                let spans: Vec<_> = rs.iter().map(|&(s, e, _)| (s, e)).collect();
                self.crdt.replace_ranges(pid, &spans, texts[0])
            } else {
                rs.iter()
                    .rev()
                    .all(|&(s, e, k)| self.crdt.replace_ranges(pid, &[(s, e)], texts[k]))
            };
            if !ok {
                let outcome = self.refuse_begun("the document refused the replacement");
                return Replaced {
                    outcome,
                    replaced: 0,
                    skipped: ranges.len(),
                };
            }
            self.textify(pid);
        }
        self.crdt.commit();
        let hint = self.sync();
        // The caret goes after the last replacement. The ones before it in
        // its paragraph were made after it (back to front) and moved it by
        // how much longer or shorter each text is than what it replaced.
        let (flat, at) = plans
            .last()
            .and_then(|(f, _, rs)| {
                let (last, earlier) = rs.split_last()?;
                let shift: isize = earlier
                    .iter()
                    .map(|&(s, e, k)| texts[k].chars().count() as isize - (e - s) as isize)
                    .sum();
                let at = last.0 as isize + shift + texts[last.2].chars().count() as isize;
                Some((*f, at.max(0) as usize))
            })
            .unwrap_or_default();
        let caret = (flat, self.map(flat).to_offset(at));
        Replaced {
            outcome: self.finish(hint, false, caret),
            replaced: done,
            skipped: ranges.len() - done,
        }
    }

    /// Split the paragraph at `at` (Enter). In a list item, the text after
    /// the caret becomes a new item; Enter in an empty last item leaves the
    /// list. At the end of a paragraph, the new one takes its style's next
    /// style (a heading is followed by body text).
    pub fn split(&mut self, at: Pos, now: f64) -> Outcome {
        self.split_with(at, now, false)
    }

    /// [`Editor::split`], the new paragraph starting a page if `page_break`.
    fn split_with(&mut self, at: Pos, now: f64, page_break: bool) -> Outcome {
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
        self.after_split(&lp, &id, at_end);
        if page_break {
            self.crdt
                .set_para_prop(&id, parafmt::BREAK_KEY, Some("page"));
        }
        self.textify(&pid);
        let hint = self.sync();
        let caret = self
            .input
            .all_paras()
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
        if !self.undo.can_undo() {
            return match self.legacy.last().cloned() {
                Some(m) => self.undo_persisted(m, true),
                None => self.refuse("nothing to undo"),
            };
        }
        if !self.undo.undo().unwrap_or(false) {
            return self.refuse("nothing to undo");
        }
        let step = self.undo_steps.pop();
        if let Some(s) = step {
            self.redo_steps.push(s);
        }
        if let Some(m) = self.marks.pop() {
            self.redo_marks.push(m);
        }
        let hint = self.sync();
        let caret = step.map_or(self.caret, |s| s.0);
        self.finish(hint, true, caret)
    }

    pub fn redo(&mut self) -> Outcome {
        self.end_group();
        if !self.undo.can_redo() {
            return match self.legacy_redo.last().cloned() {
                Some(m) => self.undo_persisted(m, false),
                None => self.refuse("nothing to redo"),
            };
        }
        if !self.undo.redo().unwrap_or(false) {
            return self.refuse("nothing to redo");
        }
        let step = self.redo_steps.pop();
        if let Some(s) = step {
            self.undo_steps.push(s);
        }
        if let Some(m) = self.redo_marks.pop() {
            self.marks.push(m);
        }
        let hint = self.sync();
        let caret = step.map_or(self.caret, |s| s.1);
        self.finish(hint, true, caret)
    }

    /// Undo (or redo) a step from before the snapshot the document was
    /// opened from. Loro's `UndoManager` can't be saved, so the step is
    /// two versions of the document, and undoing it puts the document back
    /// as it was before. That is only the step's own change while nothing
    /// else happened since: the document must now be what it was right
    /// after the step (redo: right before it). If it isn't (someone else
    /// edited, in this session or since), nothing is changed and the
    /// persisted steps are dropped, so an undo can never take back anyone
    /// else's work.
    fn undo_persisted(&mut self, m: Mark, undo: bool) -> Outcome {
        let (from, to) = if undo {
            (&m.after, &m.before)
        } else {
            (&m.before, &m.after)
        };
        let now = self.crdt.frontiers();
        if !self.crdt.same_at(&now, from) {
            self.legacy.clear();
            self.legacy_redo.clear();
            return self.refuse("the document changed since; the earlier steps can't be undone");
        }
        if self.crdt.revert_to(to, PERSISTED_ORIGIN).is_err() {
            return self.refuse("nothing to undo");
        }
        if undo {
            self.legacy.pop();
            self.legacy_redo.push(m);
        } else {
            self.legacy_redo.pop();
            self.legacy.push(m);
        }
        let hint = self.sync();
        let caret = self.caret;
        self.finish(hint, true, caret)
    }

    /// Switch `prop` on or off from `a` to `b`. Switching off removes the
    /// direct formatting; where the style itself sets the property, it is
    /// overridden ("normal").
    pub fn format(&mut self, a: Pos, b: Pos, prop: CharProp, on: bool, now: f64) -> Outcome {
        let (a, b) = self.span(a, b);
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
        self.rederive_all(ranges.iter().map(|r| r.0));
        if !on && self.has(a, b, prop) {
            // The style sets it: override.
            for (_, pid, s, e) in &ranges {
                for (k, v) in prop.marks(false) {
                    self.crdt.mark(pid, *s, *e, &k, Some(v));
                }
            }
            self.crdt.commit();
            self.rederive_all(ranges.iter().map(|r| r.0));
        }
        let hint = if a.0 == b.0 {
            self.hint(a.0)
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
        // The paragraph by ID: after the edit, flat indices may have moved
        // (a note the paragraph's re-derivation now lays out).
        let pid = self.para_at(at.0).map(|(id, _)| id);
        let out = self.insert(at, text, now);
        if !out.ok || props.is_empty() || text.contains('\n') {
            return out;
        }
        let Some((pid, map)) = pid.and_then(|id| {
            let p = self.input.all_paras().into_iter().find(|p| p.id == id)?;
            Some((id, p.map.clone()))
        }) else {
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
        self.finish(self.hint(at.0), false, out.caret)
    }

    /// Whether every character from `a` to `b` has `prop` (with `a == b`,
    /// the character before the caret, or after it at a paragraph's start).
    pub fn has(&self, a: Pos, b: Pos, prop: CharProp) -> bool {
        let (a, b) = self.span(a, b);
        let paras = self.input.all_paras();
        let test = |s: &input::Span| match prop {
            CharProp::Bold => s.bold,
            CharProp::Italic => s.italic,
            CharProp::Underline => s.underline,
            CharProp::Strike => s.strike,
            CharProp::Superscript => {
                matches!(s.script, input::Script::Shift { raise, .. } if raise > 0.0)
            }
            CharProp::Subscript => {
                matches!(s.script, input::Script::Shift { raise, .. } if raise < 0.0)
            }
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
        let (a, b) = self.span(a, b);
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
        self.rederive_all(ranges.iter().map(|r| r.0));
        let hint = if a.0 == b.0 {
            self.hint(a.0)
        } else {
            EditHint::Full
        };
        self.finish(hint, false, b)
    }

    /// Align paragraphs `a` to `b`: `start`, `center`, `end` or `justify`.
    pub fn set_align(&mut self, a: usize, b: usize, align: &str, now: f64) -> Outcome {
        let (a, b) = self.rows(a, b);
        if !format::ALIGNS.contains(&align) {
            return self.refuse("no such alignment");
        }
        let region = self.region(a);
        let ids: Vec<(usize, String)> = (a..=b)
            .filter(|f| self.region(*f) == region)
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
        self.rederive_all(ids.iter().map(|r| r.0));
        let hint = if a == b { self.hint(a) } else { EditHint::Full };
        let caret = self.caret;
        self.finish(hint, false, caret)
    }

    /// The formatting from `a` to `b` (at a caret: before it), for the UI.
    pub fn char_values(&self, a: Pos, b: Pos) -> CharValues {
        let (a, b) = self.span(a, b);
        let paras = self.input.all_paras();
        let mut v = CharValues {
            bold: self.has(a, b, CharProp::Bold),
            italic: self.has(a, b, CharProp::Italic),
            underline: self.has(a, b, CharProp::Underline),
            strike: self.has(a, b, CharProp::Strike),
            superscript: self.has(a, b, CharProp::Superscript),
            subscript: self.has(a, b, CharProp::Subscript),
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
            v.background = first.background.clone();
            v.font = Some(first.font.clone());
            for s in &spans {
                v.mixed_size |= s.size != first.size;
                v.mixed_color |= s.color != first.color;
                v.mixed_background |= s.background != first.background;
                v.mixed_font |= s.font != first.font;
            }
            if v.mixed_size {
                v.size = None;
            }
            if v.mixed_color {
                v.color = None;
            }
            if v.mixed_background {
                v.background = None;
            }
            if v.mixed_font {
                v.font = None;
            }
        }
        let direct = self.has_direct(
            a,
            b,
            [
                &ValueProp::Size.keys()[0],
                &ValueProp::Color.keys()[0],
                &ValueProp::Background.keys()[0],
                &ValueProp::Font.keys()[0],
            ],
        );
        [
            v.direct_size,
            v.direct_color,
            v.direct_background,
            v.direct_font,
        ] = direct;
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
    fn has_direct<const N: usize>(&self, a: Pos, b: Pos, keys: [&str; N]) -> [bool; N] {
        let (a, b) = if a == b {
            let lo = a.1.saturating_sub(1);
            ((a.0, lo), (a.0, (lo + 1).min(self.para_len(a.0))))
        } else {
            (a, b)
        };
        // Each paragraph is read once for all the keys, and no more once
        // they all have been found.
        let mut found = [false; N];
        for (_, pid, s, e) in self.ranges(a, b) {
            if found.iter().all(|f| *f) {
                break;
            }
            let Some(p) = self.crdt.para(&pid) else {
                continue;
            };
            let mut at = 0;
            for r in &p.runs {
                let (rs, re) = (at, at + r.text.chars().count());
                at = re;
                if rs < e && re > s {
                    for (f, key) in found.iter_mut().zip(keys) {
                        *f |= r.marks.contains_key(key);
                    }
                }
            }
        }
        found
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
        let (a, b) = self.rows(a, b);
        if !self.is_known_style(name) {
            return self.refuse("no such style");
        }
        let region = self.region(a);
        let ids: Vec<String> = (a..=b)
            .filter(|f| self.region(*f) == region)
            .filter_map(|f| self.para_at(f).map(|(id, _)| id))
            .collect();
        if ids.is_empty() {
            return self.refuse(LOCKED);
        }
        self.ensure_standard_style(name);
        self.begin(Kind::Format, (a, 0), now);
        for id in &ids {
            self.apply_style(id, name);
        }
        let hint = self.sync();
        let caret = self.caret;
        self.finish(hint, true, caret)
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
        let region = self.region(a.0);
        (a.0..=b.0)
            .filter_map(|f| {
                if self.region(f) != region {
                    return None;
                }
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
        let mut ex = codec::export(&l, &self.base);
        let frame_styles = self.resolve_frames(&mut ex.doc);
        let decls_changed = self.resolve_fields(&mut ex.doc);
        let mut touched = ex.touched;
        // New automatic styles change their container, or, where the file
        // had none, the root the writer adds one to.
        if (ex.styles_added > 0 || self.styles_added || frame_styles)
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
        // Named styles added (the link styles) change `office:styles`.
        if self.named_added
            && let Some(src) = self.odt.source(skriv_model::PartKind::Styles)
            && let Some(start) = src.find("<office:styles")
        {
            touched.push(Origin {
                part: skriv_model::PartKind::Styles,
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
        if (decls_changed || ex.doc.body.iter().any(fresh))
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
        let (pictures, unused) = self.pictures_in_use(&ex.doc);
        self.odt.set_added_parts(pictures);
        self.odt.set_dropped_parts(unused);
        // Headers, footers and page layouts: only what was edited is written
        // (in place); `styles.xml` is the file's otherwise.
        let pages_edited = !ex.hf.is_empty() || !ex.layouts.is_empty();
        // They change the containers of the master pages and the page layouts.
        if pages_edited && let Some(src) = self.odt.source(skriv_model::PartKind::Styles) {
            for tag in ["<office:automatic-styles", "<office:master-styles"] {
                if let Some(start) = src.find(tag) {
                    touched.push(Origin {
                        part: skriv_model::PartKind::Styles,
                        start,
                        end: start + 1,
                        start_tag_end: start + 1,
                    });
                }
            }
        }
        self.odt.set_page_edits(
            ex.hf
                .iter()
                .map(|h| skriv_odf::MasterEdit {
                    master: h.master.clone(),
                    slot: h.slot.clone(),
                    display: h.display,
                    blocks: h.blocks.clone(),
                })
                .collect(),
            ex.layouts
                .iter()
                .map(|(layout, attrs)| skriv_odf::LayoutEdit {
                    layout: layout.clone(),
                    attrs: attrs.clone(),
                })
                .collect(),
        );
        self.odt.doc = ex.doc;
        let w = self.odt.write().map_err(|e| e.to_string())?;
        self.edited = false;
        // A file whose page styles changed isn't read back as the baseline:
        // the headers' places in it moved. The next save starts from the
        // file as opened again, which gives the same result.
        let rebased = !pages_edited && self.rebase(&w.bytes, &l)?;
        Ok(Saved {
            rebased,
            bytes: w.bytes,
            content_xml: w.content_xml,
            styles_xml: w.styles_xml,
            meta_xml: w.meta_xml,
            touched,
        })
    }

    /// The file just written from the CRDT's state `l` becomes the baseline,
    /// so the next save copies what is untouched from it, not from the file
    /// opened. Undo history, caret and the CRDT are untouched.
    ///
    /// The file is read as a fresh open reads it; its nodes get the CRDT's
    /// IDs (the model that was written and the one read back have the same
    /// nodes in the same order), and the baseline records the CRDT's own
    /// form of each (see `Baseline::rebase`). Before anything is replaced the
    /// new baseline must reproduce the document exactly: exporting against it
    /// changes nothing. If it doesn't (an unusual file), the old baseline
    /// stays and this returns false. A file that can't be read at all is an
    /// error, not a reason to keep quiet: it would not open again, so the
    /// save must not pass it off as good.
    fn rebase(&mut self, bytes: &[u8], l: &skriv_crdt::logical::LDoc) -> Result<bool, String> {
        let fresh = skriv_odf::read(bytes.to_vec())
            .map_err(|e| format!("the saved file can't be read back: {e}"))?;
        Ok(self.rebase_from(fresh, l))
    }

    fn rebase_from(&mut self, mut fresh: skriv_odf::Odt, l: &skriv_crdt::logical::LDoc) -> bool {
        let (mine, theirs) = (node_ids(&self.odt.doc), node_ids(&fresh.doc));
        if mine.len() != theirs.len() {
            return false;
        }
        let mut renames = BTreeMap::new();
        for (t, m) in theirs.iter().zip(&mine) {
            if t != m
                && renames
                    .insert(t.clone(), m.clone())
                    .is_some_and(|old| old != *m)
            {
                return false;
            }
        }
        rename_nodes(&mut fresh.doc, &renames);
        let (_, mut base) = codec::import(&fresh.doc);
        let fresh_masters = fresh.masters();
        codec::import_masters(&fresh_masters, &fresh.doc.styles, &mut base);
        base.rebase(l);
        let ex = codec::export(l, &base);
        if ex.regenerated != 0 || !ex.touched.is_empty() {
            return false;
        }
        self.source_hash = source_hash(&fresh);
        self.masters_src = fresh_masters;
        self.odt = fresh;
        self.base = base;
        self.renames = renames;
        self.styles_added = false;
        self.named_added = false;
        // The styles an earlier save minted are the file's own now.
        self.rebuild();
        true
    }

    /// Paragraphs whose offset map disagrees with the CRDT (a check: the
    /// answer should be 0).
    pub fn map_mismatches(&self) -> usize {
        self.input
            .all_paras()
            .iter()
            .filter(|p| self.crdt.para_len(&p.id).is_some_and(|n| n != p.map.len()))
            .count()
    }

    /// Body and note paragraphs that can't be edited (see
    /// [`Editor::editable`]); headers and footers are not counted.
    pub fn locked(&self) -> usize {
        (0..self.input.hf_base())
            .filter(|f| !self.editable(*f))
            .count()
    }

    /// Each paragraph whose map disagrees with the CRDT: its layout map
    /// and the CRDT's runs, abbreviated (for diagnosis).
    pub fn map_report(&self) -> Vec<String> {
        self.input
            .all_paras()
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

    /// A range of positions as the callers hand it over (in either order,
    /// maybe stale or hostile), put in order with its end paragraph no
    /// further than the last one. Everything that walks `a.0..=b.0` takes it
    /// from here, so a `b` of `u32::MAX` costs nothing. A start past the end
    /// gives an empty range there, which the callers refuse as they refuse
    /// any paragraph that isn't there.
    fn span(&self, a: Pos, b: Pos) -> (Pos, Pos) {
        let (a, mut b) = if a <= b { (a, b) } else { (b, a) };
        let last = self.input.total_paras().saturating_sub(1);
        if b.0 > last {
            b = if a.0 > last {
                a
            } else {
                (last, self.para_len(last))
            };
        }
        (a, b)
    }

    /// [`Editor::span`] for paragraph indices alone.
    fn rows(&self, a: usize, b: usize) -> (usize, usize) {
        let (a, b) = (a.min(b), a.max(b));
        let last = self.input.total_paras().saturating_sub(1);
        (a, if b > last { last.max(a) } else { b })
    }

    /// Paragraph `flat`'s ID and map, if the document store can edit it.
    /// Some paragraphs are laid out but held as one opaque block (a section
    /// inside a table, a table the store can't model yet): not editable.
    fn para_at(&self, flat: usize) -> Option<(String, ParaMap)> {
        self.input
            .para_at_flat(flat)
            .filter(|p| !self.locked.contains(&p.id))
            .map(|p| (p.id.clone(), p.map.clone()))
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

    /// Like [`Editor::para_at`], for operations that only make sense in the
    /// body (lists, tables, pictures): not in a note.
    fn body_at(&self, flat: usize) -> Option<(String, ParaMap)> {
        if flat >= self.input.body_len() {
            return None;
        }
        self.para_at(flat)
    }

    /// Where paragraph `flat` is if it is a note's: the flat index of the
    /// paragraph that cites the note, the note's index among that
    /// paragraph's notes, and the paragraph's index in the note. Note
    /// paragraphs are numbered after all the body's, in the order of their
    /// citations.
    pub fn note_of(&self, flat: usize) -> Option<(usize, usize, usize)> {
        self.input.note_at(flat)
    }

    /// The region paragraph `flat` is in: `None` for the body, else the
    /// note (citing paragraph, index). A selection stays in one region.
    fn region(&self, flat: usize) -> Option<(usize, usize)> {
        // The body is the common case, and the others' tests each walk the
        // whole document: a body paragraph is in none of them.
        if flat < self.input.body_len() {
            return None;
        }
        if let Some(h) = self.input.hf_at(flat) {
            // A header or footer (its slot) is a region of its own.
            return Some((usize::MAX, h.slot));
        }
        if let Some((c, ord, _)) = self.input.box_at(flat) {
            // A text box (its `ord` is past any note's index).
            return Some((c, BOX_REGION + ord));
        }
        self.input.note_at(flat).map(|(c, k, _)| (c, k))
    }

    /// Where paragraph `flat` is if it is a text box's: the flat index of
    /// the paragraph anchoring the box, the box's `ord` in it and the
    /// paragraph's index in the box.
    pub fn box_of(&self, flat: usize) -> Option<(usize, usize, usize)> {
        self.input.box_at(flat)
    }

    /// Where paragraph `flat` is if it is a header's or footer's.
    pub fn hf_of(&self, flat: usize) -> Option<skriv_layout::input::HfAt> {
        self.input.hf_at(flat)
    }

    /// The first and last flat paragraphs of the region `flat` is in.
    pub fn region_bounds(&self, flat: usize) -> (usize, usize) {
        if let Some(h) = self.input.hf_at(flat) {
            return self.input.hf_slot_range(h.slot).unwrap_or((flat, flat));
        }
        let body = self.input.body_len();
        let Some(r) = self.region(flat) else {
            return (0, body.saturating_sub(1));
        };
        if r.1 >= BOX_REGION {
            let base = body + self.input.note_para_count();
            let (mut lo, mut hi) = (usize::MAX, 0);
            for (i, (c, ord, ..)) in self.input.box_paras().into_iter().enumerate() {
                if (c, BOX_REGION + ord) == r {
                    lo = lo.min(base + i);
                    hi = hi.max(base + i);
                }
            }
            return (lo, hi);
        }
        let mut lo = usize::MAX;
        let mut hi = 0;
        for (i, (c, k, ..)) in self.input.note_paras().into_iter().enumerate() {
            if (c, k) == r {
                lo = lo.min(body + i);
                hi = hi.max(body + i);
            }
        }
        (lo, hi)
    }

    /// `focus` moved into the region `anchor` is in, if it is in another:
    /// to the start of that region if it is before it, else to its end.
    pub fn clamp(&self, anchor: Pos, focus: Pos) -> Pos {
        if self.region(anchor.0) == self.region(focus.0) {
            return focus;
        }
        let (lo, hi) = self.region_bounds(anchor.0);
        if focus.0 < lo {
            (lo, 0)
        } else {
            (hi, self.para_len(hi))
        }
    }

    /// The layout hint for an edit inside paragraph `flat`: the paragraph
    /// that is laid out again is the one citing the note if it is a note's.
    /// If the edit changed how many note paragraphs there are, the notes
    /// after it are renumbered, so the blocks from there on are placed again.
    fn hint(&self, flat: usize) -> EditHint {
        let body = flat < self.input.body_len();
        if !body && self.input.hf_at(flat).is_some() {
            return EditHint::Full;
        }
        let f = if body {
            flat
        } else {
            self.input
                .note_at(flat)
                .map(|n| n.0)
                .or_else(|| self.input.box_at(flat).map(|n| n.0))
                .unwrap_or(flat)
        };
        if self.notes_shifted
            && let Some((b, _)) = self.block_of(f)
        {
            return EditHint::Splice {
                first: b,
                removed: 1,
                inserted: 1,
                flat_delta: 0,
            };
        }
        EditHint::Para(f)
    }

    /// Whether paragraph `flat` can be edited (see [`Editor::para_at`]).
    pub fn editable(&self, flat: usize) -> bool {
        self.para_at(flat).is_some()
    }

    fn map(&self, flat: usize) -> ParaMap {
        self.input
            .para_at_flat(flat)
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

    /// What to delete for the paragraphs strictly between `a` and `b` when a
    /// selection from one to the other is deleted: the paragraphs' IDs, and
    /// for the top-level blocks wholly inside the selection (a table, a list,
    /// a section) the block's own ID, so a table in the middle goes with the
    /// rest. The text of `a` and `b` themselves is dealt with by the caller.
    /// Err when a table is in the way in a place this can't take apart (a
    /// table inside the block that `a` or `b` is in).
    fn middle_ids(&self, a: usize, b: usize) -> Result<Vec<String>, &'static str> {
        const ACROSS_TABLE: &str = "a selection across a table can't be deleted yet";
        let ids = |from: usize, to: usize, ed: &Editor| -> Vec<String> {
            (from..to)
                .filter_map(|f| ed.para_at(f).map(|(id, _)| id))
                .collect()
        };
        if b <= a + 1 {
            return Ok(Vec::new());
        }
        let (ta, tb) = (self.top_at(a), self.top_at(b));
        let (Some(ta), Some(tb)) = (ta, tb) else {
            return Err(ACROSS_TABLE);
        };
        if ta == tb {
            if self.any_place_not(a + 1, b - 1, self.place(a)) {
                return Err(ACROSS_TABLE);
            }
            return Ok(ids(a + 1, b, self));
        }
        // The first flat paragraph of each top-level block from `ta` on.
        let mut start: usize = self.tops[..ta].iter().map(|t| t.paras).sum();
        let mut out = Vec::new();
        for (i, t) in self.tops.iter().enumerate().take(tb + 1).skip(ta) {
            let end = start + t.paras;
            if i == ta || i == tb {
                // Only part of it is deleted: its own paragraphs one by one.
                let (from, to) = (start.max(a + 1), end.min(b));
                if from < to {
                    if self.any_place_not(from, to - 1, None) {
                        return Err(ACROSS_TABLE);
                    }
                    out.extend(ids(from, to, self));
                }
            } else {
                out.push(t.id.clone());
            }
            start = end;
        }
        Ok(out)
    }

    /// Whether any paragraph from `from` to `to` (inclusive) has a
    /// [`Editor::place`] other than `base`: the same answer as asking
    /// `place` of each, in one walk over the blocks instead of one each.
    fn any_place_not(&self, from: usize, to: usize, base: Option<CellAt>) -> bool {
        if from > to {
            return false;
        }
        let mut i = 0;
        for (b, blk) in self.input.blocks.iter().enumerate() {
            if i > to {
                return false;
            }
            match blk {
                Block::Para(_) => {
                    if (from..=to).contains(&i) && base.is_some() {
                        return true;
                    }
                    i += 1;
                }
                Block::Table(t) => {
                    for (r, row) in t.rows.iter().enumerate() {
                        for (c, cell) in row.iter().enumerate() {
                            let n = cell.paras.len();
                            if n > 0 && i <= to && i + n > from && base != Some((b, r, c)) {
                                return true;
                            }
                            i += n;
                        }
                    }
                }
            }
        }
        // Past the body nothing is in a table.
        base.is_some() && to >= i && to >= from
    }

    /// Paste: lines become paragraphs.
    fn paste(&mut self, at: Pos, text: &str, now: f64) -> Outcome {
        self.end_group();
        self.begin(Kind::Structure, at, now);
        let Some((mut pid, map)) = self.para_at(at.0) else {
            return self.refuse(LOCKED);
        };
        let mut pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                let id = NodeId::mint().0;
                if !self.crdt.split_para(&pid, pos, &id) {
                    break;
                }
                (pid, pos) = (id, 0);
            }
            if !line.is_empty() {
                pos += self.put_text(&pid, pos, line);
                self.textify(&pid);
            }
        }
        let hint = self.sync();
        self.end_group();
        let caret = self
            .input
            .all_paras()
            .iter()
            .position(|p| p.id == pid)
            .map_or(at, |f| (f, self.map(f).to_offset(pos)));
        self.finish(hint, true, caret)
    }

    /// Open an undo step for an edit of `kind` with the caret at `caret`,
    /// or continue the open one.
    fn begin(&mut self, kind: Kind, caret: Pos, now: f64) {
        self.begun = None;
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
                self.begun = Some(Begun {
                    undo_count: self.undo.undo_count(),
                    redo_steps: std::mem::take(&mut self.redo_steps),
                    redo_marks: self.redo_marks.clone(),
                    legacy_redo: self.legacy_redo.clone(),
                });
                let _ = self.undo.group_start();
                self.undo_steps.push((caret, caret));
                if self.undo_steps.len() > KEPT_STEPS {
                    self.undo_steps.remove(0);
                }
                let before = self.crdt.frontiers();
                self.marks.push(Mark {
                    before,
                    after: Vec::new(),
                });
                if self.marks.len() > KEPT_STEPS {
                    self.marks.remove(0);
                }
                self.redo_marks.clear();
                self.legacy_redo.clear();
                self.group = Some(Group { kind, last: now });
            }
        }
    }

    fn end_group(&mut self) {
        if self.group.take().is_some() {
            self.crdt.commit();
            self.undo.group_end();
            let after = self.crdt.frontiers();
            if let Some(m) = self.marks.last_mut() {
                m.after = after;
            }
        }
    }

    /// Refuse an edit that [`Editor::begin`] has opened: the way out of one
    /// that finds it can't go on. If nothing was changed yet, the step it
    /// opened is taken out again (it would leave `undo_steps` one longer than
    /// Loro's stack, and the redo steps lost); the outcome is the plain
    /// refusal. If something was (a deletion before an insertion that
    /// failed), the document is brought in line like after any edit, so the
    /// view shows what is there, and the outcome says it didn't go through.
    fn refuse_begun(&mut self, why: &str) -> Outcome {
        self.end_group();
        if let Some(b) = self.begun.take() {
            if self.undo.undo_count() == b.undo_count {
                self.undo_steps.pop();
                self.marks.pop();
                self.redo_steps = b.redo_steps;
                self.redo_marks = b.redo_marks;
                self.legacy_redo = b.legacy_redo;
                return self.refuse(why);
            }
            let hint = self.sync();
            let caret = self.caret;
            let mut out = self.finish(hint, true, caret);
            out.ok = false;
            out.error = Some(why.to_owned());
            return out;
        }
        self.refuse(why)
    }

    /// Re-derive paragraph `flat` from the CRDT (after an edit inside it).
    fn rederive(&mut self, flat: usize) {
        self.rederive_raw(flat);
        self.fix_dups(Some(flat));
    }

    /// [`Editor::rederive`] for each of `flats` (edits in many paragraphs):
    /// the pictures anchored twice are looked for once, not after each.
    fn rederive_all(&mut self, flats: impl IntoIterator<Item = usize>) {
        let mut last = None;
        let mut many = false;
        for f in flats {
            self.rederive_raw(f);
            many |= last.is_some();
            last = Some(f);
        }
        if last.is_some() {
            self.fix_dups(if many { None } else { last });
        }
    }

    /// A picture anchored more than once counts once: the first anchor in
    /// document order is the picture, the others are hidden until a local
    /// edit takes them out (see `prune_dups`). Brings the hiding in line
    /// with the document after a derivation. `own` is the paragraph the edit
    /// was in: a change anywhere else needs the layout to start over.
    fn fix_dups(&mut self, own: Option<usize>) {
        for _ in 0..4 {
            let (mut hide, mut show) = (Vec::new(), Vec::new());
            let mut seen = HashSet::new();
            for (flat, p) in self.input.paras().into_iter().enumerate() {
                for (k, im) in p.images.iter().enumerate() {
                    if im.key.is_empty() {
                        continue;
                    }
                    let first = seen.insert(im.key.as_str());
                    if first && im.hidden {
                        show.push(flat);
                    } else if !first && !im.hidden {
                        hide.push((flat, k));
                    }
                }
            }
            if hide.is_empty() && show.is_empty() {
                return;
            }
            if hide
                .iter()
                .map(|h| h.0)
                .chain(show.iter().copied())
                .any(|f| Some(f) != own)
            {
                self.dups_flipped = true;
            }
            for (flat, k) in hide {
                if let Some(im) = self.input.para_mut(flat).and_then(|p| p.images.get_mut(k)) {
                    im.hide();
                }
            }
            show.dedup();
            for flat in show {
                self.rederive_raw(flat);
            }
        }
    }

    /// Take the hidden second anchors out of the CRDT, in the edit that is
    /// open (so undo brings them back, hidden again by the rule). The caret
    /// follows the text.
    fn prune_dups(&mut self, caret: &mut Pos) {
        let mut hidden: Vec<(usize, usize)> = Vec::new();
        for (flat, p) in self.input.paras().into_iter().enumerate() {
            hidden.extend(p.images.iter().filter(|i| i.hidden).map(|i| (flat, i.at)));
        }
        if hidden.is_empty() {
            return;
        }
        // Later characters first, so earlier offsets stay good.
        hidden.sort_by(|a, b| b.cmp(a));
        let mut flats = Vec::new();
        for (flat, at) in hidden {
            let Some((pid, map)) = self.para_at(flat) else {
                continue;
            };
            let pos = map.to_pos(at, true, Snap::Before);
            let is_obj = self
                .crdt
                .para(&pid)
                .is_some_and(|lp| lp.text().chars().nth(pos) == Some(skriv_crdt::logical::OBJ));
            if is_obj && self.crdt.delete_text(&pid, pos, 1) {
                if caret.0 == flat && caret.1 > at {
                    caret.1 -= 1;
                }
                flats.push(flat);
            }
        }
        flats.sort_unstable();
        flats.dedup();
        self.dups_flipped |= !flats.is_empty();
        for flat in flats {
            self.rederive_raw(flat);
        }
    }

    fn rederive_raw(&mut self, flat: usize) {
        from_model::set_refs(self.refs.clone());
        // Only a paragraph past the body can be in a header, a note or a
        // text box (and finding that walks the document).
        if flat >= self.input.body_len() {
            // A header's or footer's paragraph: the master pages are derived
            // again (the paragraph is on every page that has the header).
            if self.input.hf_at(flat).is_some() {
                return self.refresh_hf();
            }
            // A note's paragraph: the paragraph citing the note is derived
            // again (the note's paragraphs are part of its layout input).
            if let Some((c, _, _)) = self.input.note_at(flat) {
                return self.rederive(c);
            }
            // A text box's paragraph: the paragraph anchoring the box is
            // derived again (the box's paragraphs are part of its layout
            // input).
            if let Some((c, _, _)) = self.input.box_at(flat) {
                return self.rederive(c);
            }
        }
        let Some((pid, old)) = self.para_at(flat) else {
            return;
        };
        let Some(lp) = self.crdt.para(&pid) else {
            return;
        };
        let crdt = &self.crdt;
        let lookup = |id: &str| crdt.note_body(id);
        let (mp, created) = self.exporter.para(&lp, &self.base, &lookup);
        self.styles.content_automatic.extend(created);
        let np = from_model::para(
            &self.styles,
            &mp,
            old.label.clone(),
            old.list_indent,
            &self.note_labels,
        );
        // What the paragraph leaves out may have changed (a comment deleted).
        let top = self.top_at(flat);
        let missing = |ed: &Editor, p: &input::Para| {
            p.images
                .iter()
                .filter(|i| ed.image(&i.href).is_none())
                .count()
        };
        let had = self
            .input
            .para_at_flat(flat)
            .map_or(0, |p| missing(self, p));
        let has = missing(self, &np);
        let mut counts = vec![&mut self.omitted];
        if let Some(t) = top {
            counts.push(&mut self.tops[t].omitted);
        }
        for o in counts {
            o.sub(&old.omitted);
            o.add(&np.map.omitted);
            o.images = (o.images + has).saturating_sub(had);
        }
        let note_paras = |p: &input::Para| p.notes.iter().map(|n| n.paras.len()).sum::<usize>();
        if let Some(p) = self.input.para_at_flat(flat) {
            self.notes_shifted |= note_paras(p) != note_paras(&np);
        }
        if let Some(p) = self.input.para_mut(flat) {
            *p = np;
        }
        // The notes it cites: which they are, and what their bodies are now.
        let cited = cited_notes(&LNode::Para(lp.clone()));
        for id in &cited {
            match self.crdt.note_sigs_of(id) {
                Some(h) => self.note_sigs.insert(id.clone(), h),
                None => self.note_sigs.remove(id),
            };
        }
        // A body paragraph's hash follows its content, so a later change
        // elsewhere in its flow doesn't find it different.
        if let Some(t) = top {
            if self.tops[t].sig.is_some() {
                self.tops[t].notes = cited;
            } else {
                // A section, list or table: its other paragraphs' notes stay.
                for id in cited {
                    if !self.tops[t].notes.contains(&id) {
                        self.tops[t].notes.push(id);
                    }
                }
            }
            if self.tops[t].sig.is_some() {
                self.tops[t].sig = Some(LNode::Para(lp).sig());
            }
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

    /// Show the clock's date and time in the automatic date and time fields
    /// (the clock is set with `skriv_layout::from_model::set_clock`), as when
    /// the document is opened or printed. Not an edit: nothing to undo, and
    /// the document isn't marked as changed.
    pub fn refresh_fields(&mut self) -> Outcome {
        let edited = self.edited;
        self.rebuild();
        let caret = self.caret;
        let out = self.finish(EditHint::Full, true, caret);
        self.edited = edited;
        out
    }

    /// Derive everything from the CRDT, the whole body: top-level block by
    /// top-level block, as [`Editor::sync`] does for the ones that changed.
    fn rebuild(&mut self) {
        from_model::set_refs(self.refs.clone());
        let head = self.crdt.read_head();
        self.styles = codec::styles_of(&head, &self.base);
        self.exporter = ParaExporter::new(&self.styles);
        self.refresh_masters();
        let (shell, omitted) = from_model::shell(&self.styles, &self.masters);
        self.input = shell;
        self.shell_omitted = omitted;
        self.lock_hf();
        self.places = Places::default();
        self.locked.clear();
        self.lock_hf();
        self.tops.clear();
        let mut blocks = Vec::new();
        let notes_root = self.crdt.notes_root();
        let masters_root = self.crdt.masters_root();
        for root in self.crdt.top_nodes() {
            if Some(root) == notes_root || Some(root) == masters_root {
                continue;
            }
            for node in self.crdt.read_top(root) {
                let (top, mut b) = self.derive_top(&node, root);
                self.tops.push(top);
                blocks.append(&mut b);
            }
        }
        self.input.blocks = blocks;
        self.note_sigs = self.crdt.note_sigs();
        self.notes_shifted = false;
        self.numbering = from_model::NoteNumbering::of(&self.styles);
        self.renumber_notes();
        self.renumber_refs();
        self.sum_omitted();
        // Everything is fresh: whatever the events said is settled.
        self.crdt.take_touched();
    }

    /// What top-level node `node` (in tree node `root`) gives: its [`Top`]
    /// and layout input blocks. Puts its places and locked paragraphs in.
    fn derive_top(&mut self, node: &LNode, root: TreeID) -> (Top, Vec<Block>) {
        from_model::set_refs(self.refs.clone());
        let crdt = &self.crdt;
        let lookup = |id: &str| crdt.note_body(id);
        let (blocks, created) =
            self.exporter
                .nodes(std::slice::from_ref(node), &self.base, &lookup);
        self.styles.content_automatic.extend(created);
        let (blocks, mut omitted) = from_model::blocks(
            &self.styles,
            self.input.page.body_width(),
            &blocks,
            &self.note_labels,
        );
        let (mut paras, mut missing) = (0, 0);
        for p in blocks.iter().flat_map(input::Block::paras) {
            paras += 1;
            missing += p
                .images
                .iter()
                .filter(|i| self.image(&i.href).is_none())
                .count();
            // A hidden paragraph has no lines to put a caret in: it is held
            // like an opaque block (not editable; the app's caret steps
            // over it).
            if p.hidden || self.crdt.para_len(&p.id).is_none() {
                self.locked.insert(p.id.clone());
            }
            // A note's paragraphs too (a note held inside its citation's
            // object, not as paragraphs, can't be edited in place).
            for n in p.notes.iter().flat_map(|n| n.paras.iter()) {
                if n.hidden || self.crdt.para_len(&n.id).is_none() {
                    self.locked.insert(n.id.clone());
                }
            }
            // And a text box's, when the store doesn't hold them.
            for n in p
                .images
                .iter()
                .filter_map(|i| i.look.boxed.as_ref().filter(|b| b.live))
                .flat_map(|b| b.paras.iter())
            {
                if n.hidden || self.crdt.para_len(&n.id).is_none() {
                    self.locked.insert(n.id.clone());
                }
            }
        }
        // Pictures the layout places but the package doesn't hold can't be
        // drawn, so they count as omitted.
        omitted.images += missing;
        let keys = self.places.add(node);
        let leaf = matches!(node, LNode::Para(_) | LNode::Embed { .. });
        let top = Top {
            id: node.id().to_owned(),
            root,
            sig: leaf.then(|| node.sig()),
            blocks: blocks.len(),
            paras,
            omitted,
            keys,
            notes: cited_notes(node),
        };
        (top, blocks)
    }

    fn sum_omitted(&mut self) {
        let mut all = self.shell_omitted.clone();
        for t in &self.tops {
            all.add(&t.omitted);
        }
        self.omitted = all;
    }

    /// The top-level block flat paragraph `flat` is in.
    fn top_at(&self, flat: usize) -> Option<usize> {
        let mut at = 0;
        for (i, t) in self.tops.iter().enumerate() {
            if flat < at + t.paras {
                return Some(i);
            }
            at += t.paras;
        }
        None
    }

    /// Bring everything derived from the CRDT in line with it after a
    /// change that [`Editor::rederive`] can't follow (blocks added, removed,
    /// moved or changed in kind), and return what the layout must do about
    /// it.
    ///
    /// The CRDT's events (see [`LoroFlowDocument::take_touched`]) name the
    /// top-level nodes that changed. Those are read again and their top-level
    /// blocks compared with the ones derived before, by ID and, for body
    /// paragraphs, by content hash. What differs is one run of blocks, from
    /// the first that differs to the last: only that run is exported,
    /// converted to layout input (with its list numbers, which depend on
    /// nothing outside their top-level block) and spliced in. If the events
    /// can't say (styles changed) everything is derived again.
    fn sync(&mut self) -> EditHint {
        self.sync_with_kind().0
    }

    /// [`Editor::sync`], and whether the body's structure changed (blocks
    /// came, went or moved), not only what is inside paragraphs.
    fn sync_with_kind(&mut self) -> (EditHint, bool) {
        let touched = self.crdt.take_touched();
        self.crdt.refresh();
        if !touched.all {
            // Edits inside paragraphs (typing, deleting, formatting): only
            // those paragraphs are derived again, as for a local edit.
            if touched.roots.is_empty()
                && !touched.text.is_empty()
                && let Some(hint) = self.resync_text(&touched.text)
            {
                self.derivations.0 += 1;
                return (self.after_dups(hint), false);
            }
            let mut roots = touched.roots;
            if !touched.text_roots.is_empty() {
                // The text edits turned out to change the structure (or
                // came with other changes): read their nodes again.
                self.crdt.refresh_with(&touched.text_roots);
                roots.extend(touched.text_roots.iter().copied());
            }
            if let Some(hint) = self.resync(&roots) {
                self.derivations.0 += 1;
                self.fix_dups(None);
                let structural = !matches!(
                    hint,
                    EditHint::Splice {
                        removed,
                        inserted,
                        flat_delta: 0,
                        ..
                    } if removed == inserted
                );
                return (self.after_dups(hint), structural);
            }
        }
        self.derivations.1 += 1;
        self.rebuild();
        self.fix_dups(None);
        self.dups_flipped = false;
        (EditHint::Full, true)
    }

    /// `hint`, or a full layout if hiding second anchors of pictures
    /// changed something outside the edit.
    fn after_dups(&mut self, hint: EditHint) -> EditHint {
        if std::mem::take(&mut self.dups_flipped) {
            EditHint::Full
        } else {
            hint
        }
    }

    /// The flat index of paragraph `id` and the ID of the paragraph after it,
    /// looked for in the body first (no list of paragraphs is made).
    fn flat_and_next(&self, id: &str) -> Option<(usize, Option<String>)> {
        let mut found: Option<usize> = None;
        let mut next: Option<String> = None;
        self.input.each_para(|f, p| match found {
            None if p.id == id => found = Some(f),
            Some(at) if f == at + 1 => next = Some(p.id.clone()),
            _ => {}
        });
        if let Some(f) = found {
            // The body's last paragraph is followed by the notes', and so on.
            if next.is_none() {
                next = self.input.all_paras().get(f + 1).map(|p| p.id.clone());
            }
            return Some((f, next));
        }
        let all = self.input.all_paras();
        let f = all.iter().position(|p| p.id == id)?;
        Some((f, all.get(f + 1).map(|p| p.id.clone())))
    }

    /// Derive again the paragraphs that edits inside their text touched
    /// (the way a local edit does), if the structure is what it was: each
    /// paragraph is still followed by the one that followed it. Gives the
    /// layout hint; none if the edits changed more than text.
    fn resync_text(
        &mut self,
        touches: &[skriv_crdt::loro_flow_backend::TextTouch],
    ) -> Option<EditHint> {
        let mut flats = Vec::with_capacity(touches.len());
        for t in touches {
            let (flat, after) = self.flat_and_next(&t.pid)?;
            let follows = match (&t.next, after) {
                (Some(n), Some(q)) => q == *n,
                (None, Some(q)) => self.crdt.other_flow(&t.pid, &q),
                (None, None) => true,
                (Some(_), None) => false,
            };
            if !follows || self.locked.contains(&t.pid) {
                return None;
            }
            flats.push(flat);
        }
        flats.sort_unstable();
        flats.dedup();
        self.notes_shifted = false;
        for &f in &flats {
            self.rederive(f);
        }
        if flats.iter().any(|f| self.input.hf_at(*f).is_some()) {
            return Some(EditHint::Full);
        }
        // The body paragraphs they are in, or cite the note or box of.
        let mut bodies: Vec<usize> = flats
            .iter()
            .map(|&f| {
                self.input
                    .note_at(f)
                    .map(|n| n.0)
                    .or_else(|| self.input.box_at(f).map(|n| n.0))
                    .unwrap_or(f)
            })
            .collect();
        bodies.dedup();
        if let [one] = bodies[..] {
            return Some(self.hint(one));
        }
        let blocks: Vec<usize> = bodies
            .iter()
            .filter_map(|&f| self.block_of(f).map(|b| b.0))
            .collect();
        let (first, last) = (*blocks.iter().min()?, *blocks.iter().max()?);
        Some(EditHint::Splice {
            first,
            removed: last + 1 - first,
            inserted: last + 1 - first,
            flat_delta: 0,
        })
    }

    fn resync(&mut self, touched: &HashSet<TreeID>) -> Option<EditHint> {
        // What the CRDT holds now, in order: read again where touched.
        let mut old: HashMap<TreeID, std::ops::Range<usize>> = HashMap::new();
        for (i, t) in self.tops.iter().enumerate() {
            old.entry(t.root)
                .and_modify(|r| r.end = i + 1)
                .or_insert(i..i + 1);
        }
        // Notes whose paragraphs changed: the paragraphs citing them are
        // derived again, though their own top-level node was not touched.
        let notes_root = self.crdt.notes_root();
        // Headers and footers: derived again (on every page they are on).
        let masters_root = self.crdt.masters_root();
        let masters_touched = masters_root.is_some_and(|r| touched.contains(&r));
        if masters_touched {
            self.refresh_hf();
        }
        let mut changed: HashSet<String> = HashSet::new();
        if notes_root.is_some_and(|r| touched.contains(&r))
            || (notes_root.is_none() && !self.note_sigs.is_empty())
        {
            let now = self.crdt.note_sigs();
            for (id, h) in &now {
                if self.note_sigs.get(id) != Some(h) {
                    changed.insert(id.clone());
                }
            }
            for id in self.note_sigs.keys() {
                if !now.contains_key(id) {
                    changed.insert(id.clone());
                }
            }
            self.note_sigs = now;
        }
        let cites_changed = |t: &Top| t.notes.iter().any(|n| changed.contains(n));
        let mut cands: Vec<Cand> = Vec::new();
        for root in self.crdt.top_nodes() {
            if Some(root) == notes_root || Some(root) == masters_root {
                continue;
            }
            match old.get(&root) {
                Some(r) if !touched.contains(&root) => {
                    cands.extend(self.tops[r.clone()].iter().map(|t| Cand {
                        id: t.id.clone(),
                        root,
                        sig: t.sig,
                        node: None,
                    }));
                }
                _ => {
                    for n in self.crdt.read_top(root) {
                        let leaf = matches!(n, LNode::Para(_) | LNode::Embed { .. });
                        cands.push(Cand {
                            id: n.id().to_owned(),
                            root,
                            sig: leaf.then(|| n.sig()),
                            node: Some(n),
                        });
                    }
                }
            }
        }
        // The run that differs: after the common start and before the
        // common end.
        let same = |t: &Top, c: &Cand| {
            t.id == c.id
                && !cites_changed(t)
                && (c.node.is_none() || (c.sig.is_some() && t.sig == c.sig))
        };
        let (n, m) = (self.tops.len(), cands.len());
        let mut head = 0;
        while head < n.min(m) && same(&self.tops[head], &cands[head]) {
            head += 1;
        }
        let mut tail = 0;
        while tail < (n - head).min(m - head)
            && same(&self.tops[n - 1 - tail], &cands[m - 1 - tail])
        {
            tail += 1;
        }
        for i in (0..head).chain(n - tail..n) {
            let j = if i < head { i } else { m - (n - i) };
            self.tops[i].root = cands[j].root;
        }
        let (old_end, new_end) = (n - tail, m - tail);
        let first: usize = self.tops[..head].iter().map(|t| t.blocks).sum();
        let mut removed_tops: Vec<Option<Top>> = self.tops.drain(head..old_end).map(Some).collect();
        let removed: usize = removed_tops.iter().flatten().map(|t| t.blocks).sum();
        let removed_paras: usize = removed_tops.iter().flatten().map(|t| t.paras).sum();
        // A paragraph inside the run that came out the same (its flow was
        // touched, it was not) keeps what was derived from it: only the
        // ones that changed are converted again.
        let mut at_block = Vec::with_capacity(removed_tops.len());
        let mut by_id: HashMap<&str, usize> = HashMap::new();
        let mut off = 0;
        for (i, t) in removed_tops.iter().enumerate() {
            let t = t.as_ref()?;
            at_block.push(off);
            off += t.blocks;
            if t.sig.is_some() {
                by_id.insert(t.id.as_str(), i);
            }
        }
        let reuse: Vec<Option<usize>> = cands[head..new_end]
            .iter()
            .map(|c| {
                let i = *by_id.get(c.id.as_str())?;
                let t = removed_tops[i].as_ref()?;
                (c.sig.is_some() && t.sig == c.sig && !cites_changed(t)).then_some(i)
            })
            .collect();
        drop(by_id);
        let kept: HashSet<usize> = reuse.iter().flatten().copied().collect();
        for (i, t) in removed_tops.iter().enumerate() {
            if let Some(t) = t
                && !kept.contains(&i)
            {
                self.places.remove(&t.keys);
                let b = first + at_block[i];
                for p in self.input.blocks[b..b + t.blocks]
                    .iter()
                    .flat_map(input::Block::paras)
                {
                    self.locked.remove(&p.id);
                }
            }
        }
        // Derive the run.
        let mut reread: HashMap<TreeID, Vec<LNode>> = HashMap::new();
        let mut tops = Vec::new();
        let mut blocks: Vec<Block> = Vec::new();
        for (k, c) in cands.drain(head..new_end).enumerate() {
            if let Some(i) = reuse[k]
                && let Some(mut t) = removed_tops[i].take()
            {
                let b = first + at_block[i];
                blocks.extend_from_slice(&self.input.blocks[b..b + t.blocks]);
                t.root = c.root;
                tops.push(t);
                continue;
            }
            let node = match c.node {
                Some(node) => node,
                None => {
                    // Untouched, but inside a run that changed around it.
                    let v = reread
                        .entry(c.root)
                        .or_insert_with(|| self.crdt.read_top(c.root));
                    v.iter().find(|x| x.id() == c.id)?.clone()
                }
            };
            let (top, mut b) = self.derive_top(&node, c.root);
            tops.push(top);
            blocks.append(&mut b);
        }
        let inserted_paras: usize = tops.iter().map(|t| t.paras).sum();
        let (mut at, mut gone, mut came) = (first, removed, blocks.len());
        let total = self.input.blocks.len();
        self.input.blocks.splice(first..first + removed, blocks);
        self.tops.splice(head..head, tops);
        self.sum_omitted();
        // A run only added at the end: the paginator needs a block to splice
        // after, so the block before it goes with it.
        if gone == 0 && came > 0 && at == total && at > 0 {
            (at, gone, came) = (at - 1, 1, came + 1);
        }
        if masters_touched {
            return Some(EditHint::Full);
        }
        Some(EditHint::Splice {
            first: at,
            removed: gone,
            inserted: came,
            flat_delta: inserted_paras as isize - removed_paras as isize,
        })
    }

    /// Whether what was derived step by step agrees with deriving the whole
    /// document again: the layout input, the places, the omissions and
    /// the locked paragraphs. For tests and diagnosis (debug builds); the
    /// error says what differs.
    #[cfg(debug_assertions)]
    pub fn check_derived(&self) -> Result<(), String> {
        // The same field texts as ours: what is compared is the derivation.
        from_model::set_refs(self.refs.clone());
        let (places, _, mut input, mut omitted) =
            derive(&self.crdt, &self.base, &self.masters, &self.refs.pages);
        for p in input.paras() {
            omitted.images += p
                .images
                .iter()
                .filter(|i| self.image(&i.href).is_none())
                .count();
        }
        if input.page != self.input.page
            || input.formats != self.input.formats
            || input.first_format != self.input.first_format
        {
            return Err("page formats differ".into());
        }
        if input.blocks.len() != self.input.blocks.len() {
            return Err(format!(
                "{} layout blocks, a fresh derivation has {}",
                self.input.blocks.len(),
                input.blocks.len()
            ));
        }
        for (i, (a, b)) in self.input.blocks.iter().zip(&input.blocks).enumerate() {
            if a != b {
                return Err(format!("block {i} differs:\n  ours  {a:?}\n  fresh {b:?}"));
            }
        }
        input.blocks.clear();
        if omitted != self.omitted {
            return Err(format!(
                "omissions differ: ours {:?}, fresh {omitted:?}",
                self.omitted
            ));
        }
        if places != self.places {
            return Err("places differ".into());
        }
        let locked: HashSet<String> = self
            .input
            .all_paras()
            .iter()
            .filter(|p| p.hidden || self.crdt.para_len(&p.id).is_none())
            .map(|p| p.id.clone())
            .collect();
        if locked != self.locked {
            return Err("locked paragraphs differ".into());
        }
        let blocks: usize = self.tops.iter().map(|t| t.blocks).sum();
        let paras: usize = self.tops.iter().map(|t| t.paras).sum();
        if blocks != self.input.blocks.len() || paras != self.input.paras().len() {
            return Err("top-level block counts differ".into());
        }
        Ok(())
    }

    /// Check every edit's result against a fresh derivation (debug builds;
    /// always on in this crate's tests). Panics at the first edit that
    /// differs.
    #[cfg(debug_assertions)]
    pub fn set_verify(&mut self, on: bool) {
        self.verify = on;
    }

    fn finish(&mut self, hint: EditHint, structural: bool, caret: Pos) -> Outcome {
        self.begun = None;
        // Changes inside a paragraph were followed by `rederive`: the
        // events about them are settled.
        self.crdt.take_touched();
        self.notes_shifted = false;
        let mut caret = caret;
        // A local edit takes out the second anchors of pictures anchored twice.
        if self.group.is_some() {
            self.prune_dups(&mut caret);
        }
        let hint = if std::mem::take(&mut self.dups_flipped) {
            EditHint::Full
        } else {
            hint
        };
        // A note inserted, deleted or moved: the ones after it show new
        // numbers, so their pages are laid out again.
        let hint = if self.renumber_notes() {
            EditHint::Full
        } else {
            hint
        };
        // A caption added, moved or deleted: the numbers after it, and the
        // references to them, show what the document says now.
        let hint = if self.renumber_refs() {
            EditHint::Full
        } else {
            hint
        };
        // A text box gained or lost a paragraph (or a box came or went): the
        // lines of the boxes after it are numbered again.
        let shape = self
            .input
            .box_paras()
            .iter()
            .fold(Vec::new(), |mut v: Vec<usize>, t| {
                if t.2 == 0 {
                    v.push(0);
                }
                if let Some(n) = v.last_mut() {
                    *n += 1;
                }
                v
            });
        let hint = if shape != self.box_shape {
            self.box_shape = shape;
            EditHint::Full
        } else {
            hint
        };
        let mut dirty = self.relayout(&hint);
        // References to a page: the layout knows the pages now.
        for _ in 0..3 {
            if !self.settle_pages() {
                break;
            }
            let mut more = self.relayout(&EditHint::Full);
            dirty.append(&mut more);
        }
        dirty.sort_unstable();
        dirty.dedup();
        #[cfg(debug_assertions)]
        if self.verify
            && let Err(e) = self.check_derived()
        {
            panic!("an edit's derived state differs from a fresh one: {e}");
        }
        #[cfg(test)]
        if self.verify && matches!(hint, EditHint::Splice { .. }) {
            tests::assert_layout_fresh(self);
        }
        let n = self.input.total_paras();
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
            ..Outcome::default()
        }
    }

    /// Give every note the number it has in the document's sequence now:
    /// the paragraphs citing a note whose number changed are derived again.
    /// True if any was.
    fn renumber_notes(&mut self) -> bool {
        let want = from_model::note_labels(&self.input.blocks, &self.numbering);
        if want == self.note_labels {
            return false;
        }
        self.note_labels = want;
        let stale: Vec<usize> = self
            .input
            .all_paras()
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.notes
                    .iter()
                    .any(|n| self.note_labels.get(&n.id).is_some_and(|l| *l != n.label))
            })
            .map(|(f, _)| f)
            .collect();
        for f in &stale {
            self.rederive(*f);
        }
        !stale.is_empty()
    }

    /// Lay out again and return the pages whose content changed.
    fn relayout(&mut self, hint: &EditHint) -> Vec<usize> {
        if matches!(
            hint,
            EditHint::Splice {
                removed: 0,
                inserted: 0,
                ..
            }
        ) {
            return Vec::new();
        }
        let old_len = self.page_hashes.len();
        self.engine.layout(&self.input, hint);
        let pages = self.engine.pages();
        let rebuilt = match hint {
            EditHint::Full => 0..pages.pages.len(),
            EditHint::Para(_) | EditHint::Splice { .. } => self.engine.rebuilt.clone(),
        };
        let paras = self.input.all_paras();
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

/// A fast hasher for [`page_hash`] (the multiply-and-rotate of rustc's Fx
/// hash): it only tells a page that changed from one that didn't, and runs
/// over every character and run of every page a structural edit moved.
#[derive(Default)]
struct PageHasher(u64);

impl PageHasher {
    const K: u64 = 0x517c_c1b7_2722_0a95;

    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(Self::K);
    }
}

impl std::hash::Hasher for PageHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.add(u64::from(*b));
        }
    }

    fn write_u8(&mut self, v: u8) {
        self.add(u64::from(v));
    }

    fn write_u32(&mut self, v: u32) {
        self.add(u64::from(v));
    }

    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }

    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
}

/// What a page shows, independent of flat paragraph numbering.
fn page_hash(p: &skriv_layout::Page, paras: &[&input::Para]) -> u64 {
    let mut h = PageHasher::default();
    let q = |v: f32| (v * 64.0).round() as i64;
    p.lines.len().hash(&mut h);
    // The characters of the paragraph the lines are in, taken once (the
    // lines of a paragraph follow each other).
    let mut chars: (usize, Vec<char>) = (usize::MAX, Vec::new());
    for l in &p.lines {
        (&l.id, l.range.start, l.range.end, l.hyphen).hash(&mut h);
        if let Some(para) = paras.get(l.para) {
            if chars.0 != l.para {
                chars = (l.para, para.text.chars().collect());
            }
            let from = l.range.start.min(chars.1.len());
            let to = (l.range.end + 1).min(chars.1.len()).max(from);
            chars.1[from..to].hash(&mut h);
        }
        (q(l.y), q(l.height), q(l.baseline)).hash(&mut h);
        for c in &l.carets {
            q(*c).hash(&mut h);
        }
        for r in &l.runs {
            (q(r.x), r.bold, r.italic, q(r.size), q(r.word_spacing)).hash(&mut h);
            (&r.font, r.underline, &r.color, r.strike, &r.background).hash(&mut h);
        }
    }
    for i in &p.images {
        (&i.id, &i.href, &i.alt, q(i.x), q(i.y), q(i.w), q(i.h)).hash(&mut h);
        // A text box's lines are drawn with it: what is typed in it changes the page.
        if let Some(inner) = &i.look.inner {
            inner.texts.hash(&mut h);
            for l in &inner.lines {
                (&l.id, l.range.start, l.range.end, q(l.y), q(l.height)).hash(&mut h);
                for r in &l.runs {
                    (q(r.x), r.bold, r.italic, q(r.size), &r.color).hash(&mut h);
                }
            }
        }
    }
    p.boxes.texts.hash(&mut h);
    for l in &p.boxes.lines {
        (&l.id, l.range.start, l.range.end, q(l.y), q(l.height)).hash(&mut h);
        for c in &l.carets {
            q(*c).hash(&mut h);
        }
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
    for l in &p.repeated.lines {
        (&l.id, l.range.start, l.range.end).hash(&mut h);
        (q(l.y), q(l.height)).hash(&mut h);
    }
    p.repeated.cells.len().hash(&mut h);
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
