// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Saving an edited document back to ODT with byte-level preservation, and
//! rebasing the baseline onto the saved file.

use std::collections::BTreeMap;

use skriv_crdt::codec;
use skriv_model::Origin;

use crate::Editor;
use crate::snapshot::{node_ids, rename_nodes, source_hash};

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

impl Editor {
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
}
