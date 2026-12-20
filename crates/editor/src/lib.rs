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
mod master;
#[doc(hidden)]
#[cfg(not(target_arch = "wasm32"))]
pub mod longdoc;
mod notes;
mod pagesetup;
mod parafmt;
mod paste;
mod pictures;
mod save;
mod snapshot;
mod stdstyles;
mod sync;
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

use serde::Serialize;
use skriv_crdt::codec::{self, Baseline, ParaExporter};
use skriv_crdt::logical::{LNode, Para};
use skriv_crdt::loro_flow_backend::LoroFlowDocument;
use skriv_layout::engine::{Breaker, Paginator};
use skriv_layout::from_model::{self, Omissions};
use skriv_layout::input::{self, Block, ParaMap, Snap};
use skriv_layout::{EditHint, Pages};
use skriv_model::{NodeId, Styles};

pub use datetime::{FormatInfo, formats as date_time_formats};
pub use format::{CharProp, CharSet, CharValues, ParaStyle, StyleInfo, ValueProp};
pub use lang::{LangChoice, LangValue, proof_code};
pub use links::{LinkError, LinkInfo, check_href, openable};
pub use lists::ListKind;
pub use loro::UndoManager;
pub use master::DocumentMaster;
pub use pagesetup::{PageNumberSettings, PageSetup};
pub use parafmt::{LineSpec, ParaChange, ParaValues, TabInfo, TabSpec};
pub use paste::{PasteBlock, PasteList, PastePic, PasteRun};
pub use pictures::{MAX_PICTURE_BYTES, Sniffed, TOO_LARGE, UNSUPPORTED, sniff};
use places::Places;
pub use save::Saved;
pub use snapshot::SEED_FORMAT;
use snapshot::{
    KEPT_STEPS, fresh_peer, legacy_seed_peer, rename_nodes, seed_peer, source_hash, unwrap_snapshot,
};
use sync::Top;
pub use toc::TocSettings;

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
    Drag,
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
    faces: [bool; skriv_layout::fonts::COUNT],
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
    /// Dirty/presence flags so plain single-paragraph edits skip full-document
    /// scans for images, notes, cross-references, text boxes and page refs.
    images_dirty: bool,
    has_hidden_dups: bool,
    notes_dirty: bool,
    refs_dirty: bool,
    boxes_dirty: bool,
    has_page_refs: bool,
    /// Compare every edit's result with a fresh derivation (see
    /// [`Editor::check_derived`]).
    #[cfg(debug_assertions)]
    verify: bool,
}

/// The second part of a text box's region (see `Editor::region`): past any
/// note's index in its paragraph.
const BOX_REGION: usize = 1 << 30;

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
        I::Item: Into<std::sync::Arc<[u8]>>,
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
        loaded: Vec<(usize, std::sync::Arc<[u8]>)>,
    ) -> Result<Editor, String> {
        let mut ed = Self::start(bytes, snapshot, Vec::<std::sync::Arc<[u8]>>::new(), false)?;
        ed.all_faces = false;
        for (i, data) in loaded {
            ed.register(i, data);
        }
        Ok(ed)
    }

    fn register(&mut self, i: usize, data: impl Into<std::sync::Arc<[u8]>>) {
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
        let mut need = [false; skriv_layout::fonts::COUNT];
        fn para(p: &input::Para, need: &mut [bool; skriv_layout::fonts::COUNT]) {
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
        fn blocks(bs: &[Block], need: &mut [bool; skriv_layout::fonts::COUNT]) {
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
    pub fn add_face(&mut self, i: usize, data: impl Into<std::sync::Arc<[u8]>>) -> bool {
        if i >= skriv_layout::fonts::COUNT || self.faces[i] {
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
        I::Item: Into<std::sync::Arc<[u8]>>,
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
        I::Item: Into<std::sync::Arc<[u8]>>,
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
            faces: [lay_out; skriv_layout::fonts::COUNT],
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
            images_dirty: true,
            has_hidden_dups: false,
            notes_dirty: true,
            refs_dirty: true,
            boxes_dirty: true,
            has_page_refs: false,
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
        if mime == "image/svg+xml" && !pictures::svg_is_safe(&bytes) {
            return None;
        }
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
                || (kind != Kind::Drag && now - g.last > BURST_MS))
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

#[cfg(test)]
mod tests;
