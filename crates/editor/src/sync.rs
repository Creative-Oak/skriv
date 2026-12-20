// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Incremental derivation from the CRDT into layout input, duplicate picture
//! anchor handling, note renumbering, page hashing and layout refresh.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use loro::TreeID;
#[cfg(debug_assertions)]
use skriv_crdt::codec::Baseline;
use skriv_crdt::codec::{self, ParaExporter};
use skriv_crdt::logical::LNode;
#[cfg(debug_assertions)]
use skriv_crdt::loro_flow_backend::LoroFlowDocument;
use skriv_layout::from_model::{self, Omissions};
use skriv_layout::input::{self, Block, Snap};
use skriv_layout::{EditHint, Engine};
#[cfg(debug_assertions)]
use skriv_model::Styles;

use crate::places::{self, Places};
use crate::{Editor, Outcome, Pos};

/// A top-level block of the body (a paragraph, section, list, table or
/// embed) as the editor derived it: what it came from in the CRDT, and what
/// it became in the layout input.
pub(crate) struct Top {
    pub(crate) id: String,
    /// The tree node it lives in: for a body paragraph, its flow.
    pub(crate) root: TreeID,
    /// A hash of a body paragraph's content (a section, list or table has
    /// none: it is derived again whenever the events touch it).
    pub(crate) sig: Option<u64>,
    /// Layout input blocks it gave, and flat paragraphs in them.
    pub(crate) blocks: usize,
    pub(crate) paras: usize,
    /// What its conversion left out, and the pictures it places that the
    /// package doesn't hold.
    pub(crate) omitted: Omissions,
    pub(crate) keys: Vec<places::Key>,
    /// The notes cited in it (their node IDs: the notes container's children).
    pub(crate) notes: Vec<String>,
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

impl Editor {
    /// Re-derive paragraph `flat` from the CRDT (after an edit inside it).
    pub(crate) fn rederive(&mut self, flat: usize) {
        self.rederive_raw(flat);
        self.fix_dups(Some(flat));
    }

    /// [`Editor::rederive`] for each of `flats` (edits in many paragraphs):
    /// the pictures anchored twice are looked for once, not after each.
    pub(crate) fn rederive_all(&mut self, flats: impl IntoIterator<Item = usize>) {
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
    pub(crate) fn fix_dups(&mut self, own: Option<usize>) {
        if !self.images_dirty {
            return;
        }
        let mut any_hidden = false;
        for _ in 0..4 {
            let (mut hide, mut show) = (Vec::new(), Vec::new());
            let mut seen: HashSet<&str> = HashSet::new();
            any_hidden = false;
            self.input.each_para(|flat, p| {
                for (k, im) in p.images.iter().enumerate() {
                    if im.hidden {
                        any_hidden = true;
                    }
                    if im.key.is_empty() {
                        continue;
                    }
                    let first = seen.insert(im.key.as_str());
                    if first && im.hidden {
                        show.push(flat);
                    } else if !first && !im.hidden {
                        hide.push((flat, k));
                        any_hidden = true;
                    }
                }
            });
            if hide.is_empty() && show.is_empty() {
                break;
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
        self.images_dirty = false;
        self.has_hidden_dups = any_hidden;
    }

    /// Take the hidden second anchors out of the CRDT, in the edit that is
    /// open (so undo brings them back, hidden again by the rule). The caret
    /// follows the text.
    fn prune_dups(&mut self, caret: &mut Pos) {
        if !self.has_hidden_dups {
            return;
        }
        let mut hidden: Vec<(usize, usize)> = Vec::new();
        self.input.each_para(|flat, p| {
            hidden.extend(p.images.iter().filter(|i| i.hidden).map(|i| (flat, i.at)));
        });
        if hidden.is_empty() {
            self.has_hidden_dups = false;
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
        self.has_hidden_dups = false;
        for flat in flats {
            self.rederive_raw(flat);
        }
    }

    pub(crate) fn rederive_raw(&mut self, flat: usize) {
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
        let has_box = |p: &input::Para| p.images.iter().any(|i| i.look.boxed.is_some());
        let has_xref = |p: &input::Para| {
            !p.xf.is_empty()
                || !p.xm.is_empty()
                || !p.notes.is_empty()
                || p.style.heading.is_some()
                || has_box(p)
        };
        if let Some(p) = self.input.para_at_flat(flat) {
            self.notes_shifted |= note_paras(p) != note_paras(&np);
            self.images_dirty |= !p.images.is_empty() || !np.images.is_empty();
            self.notes_dirty |= !p.notes.is_empty() || !np.notes.is_empty();
            self.refs_dirty |= has_xref(p) || has_xref(&np);
            self.boxes_dirty |= has_box(p) || has_box(&np);
        } else {
            self.images_dirty |= !np.images.is_empty();
            self.notes_dirty |= !np.notes.is_empty();
            self.refs_dirty |= has_xref(&np);
            self.boxes_dirty |= has_box(&np);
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

    /// Derive everything from the CRDT, the whole body: top-level block by
    /// top-level block, as [`Editor::sync`] does for the ones that changed.
    pub(crate) fn rebuild(&mut self) {
        from_model::set_refs(self.refs.clone());
        let head = self.crdt.read_head();
        self.styles = codec::styles_of(&head, &self.base);
        self.exporter = ParaExporter::new(&self.styles);
        self.refresh_masters_layouts();
        let (shell, _) = from_model::shell(&self.styles, &self.masters);
        self.input = shell;
        self.places = Places::default();
        self.locked.clear();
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
        self.refresh_masters_hf();
        let (shell, omitted) = from_model::shell(&self.styles, &self.masters);
        self.input = shell;
        self.shell_omitted = omitted;
        self.lock_hf();
        self.input.blocks = blocks;
        self.note_sigs = self.crdt.note_sigs();
        self.notes_shifted = false;
        self.images_dirty = true;
        self.notes_dirty = true;
        self.refs_dirty = true;
        self.boxes_dirty = true;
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

    pub(crate) fn sum_omitted(&mut self) {
        let mut all = self.shell_omitted.clone();
        for t in &self.tops {
            all.add(&t.omitted);
        }
        self.omitted = all;
    }

    /// The top-level block flat paragraph `flat` is in.
    pub(crate) fn top_at(&self, flat: usize) -> Option<usize> {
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
    pub(crate) fn sync(&mut self) -> EditHint {
        self.sync_with_kind().0
    }

    /// [`Editor::sync`], and whether the body's structure changed (blocks
    /// came, went or moved), not only what is inside paragraphs.
    pub(crate) fn sync_with_kind(&mut self) -> (EditHint, bool) {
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
                self.images_dirty = true;
                self.notes_dirty = true;
                self.refs_dirty = true;
                self.boxes_dirty = true;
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
        if self.notes_shifted {
            return Some(EditHint::Full);
        }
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

    pub(crate) fn finish(&mut self, hint: EditHint, structural: bool, caret: Pos) -> Outcome {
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
        let hint = if self.boxes_dirty {
            self.boxes_dirty = false;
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
            if shape != self.box_shape {
                self.box_shape = shape;
                EditHint::Full
            } else {
                hint
            }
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
            crate::tests::assert_layout_fresh(self);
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
        if !self.notes_dirty {
            return false;
        }
        self.notes_dirty = false;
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
        self.notes_dirty = false;
        !stale.is_empty()
    }

    /// Lay out again and return the pages whose content changed.
    pub(crate) fn relayout(&mut self, hint: &EditHint) -> Vec<usize> {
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
        let to_hash = rebuilt.len() + pages.pages.len().saturating_sub(old_len);
        // Single-page (or few-page) rebuilds look up paragraphs on demand
        // without allocating `all_paras()`.
        let paras_vec = if matches!(hint, EditHint::Full) || to_hash > 4 {
            Some(self.input.all_paras())
        } else {
            None
        };
        self.page_hashes.resize(pages.pages.len(), 0);
        let mut dirty = Vec::new();
        for i in 0..pages.pages.len() {
            if rebuilt.contains(&i) || i >= old_len {
                let h = match &paras_vec {
                    Some(paras) => page_hash(&pages.pages[i], |f| paras.get(f).copied()),
                    None => page_hash(&pages.pages[i], |f| self.input.para_at_flat(f)),
                };
                if h != self.page_hashes[i] {
                    self.page_hashes[i] = h;
                    dirty.push(i);
                }
            }
        }
        dirty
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
fn page_hash<'a>(
    p: &skriv_layout::Page,
    get_para: impl Fn(usize) -> Option<&'a input::Para>,
) -> u64 {
    let mut h = PageHasher::default();
    let q = |v: f32| (v * 64.0).round() as i64;
    p.lines.len().hash(&mut h);
    // The characters of the paragraph the lines are in, taken once (the
    // lines of a paragraph follow each other).
    let mut chars: (usize, Vec<char>) = (usize::MAX, Vec::new());
    for l in &p.lines {
        (&l.id, l.range.start, l.range.end, l.hyphen).hash(&mut h);
        if chars.0 != l.para {
            chars = match get_para(l.para) {
                Some(para) => (l.para, para.text.chars().collect()),
                None => (l.para, Vec::new()),
            };
        }
        if !chars.1.is_empty() {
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
        (
            &i.id,
            &i.href,
            &i.alt,
            &i.look.style,
            q(i.x),
            q(i.y),
            q(i.w),
            q(i.h),
        )
            .hash(&mut h);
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
        (&i.href, &i.look.style, q(i.x), q(i.y), q(i.w), q(i.h)).hash(&mut h);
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
