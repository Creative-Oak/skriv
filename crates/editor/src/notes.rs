// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Footnotes and endnotes: inserting one at the caret, reading and
//! replacing a note's text.
//!
//! A note is one inline object in its paragraph's text (an `obj` mark on an
//! object replacement character), holding the typed model `Note` as JSON:
//! its citation and its body blocks. Editing its text rewrites that object
//! (a new value for the mark on the same character), one undo step, and
//! the note's source element is regenerated on save; a note nobody edited
//! is written from its source bytes (see `skriv_crdt::codec`).

use skriv_crdt::CrdtDoc;
use skriv_crdt::codec;
use skriv_crdt::logical::{LNode, OBJ, Para, Props};
use skriv_layout::EditHint;
use skriv_layout::input::Snap;
use skriv_model::{Block, Inline, NodeId, NodeMeta, Note, NoteClass, Paragraph, StyleEntry, Text};

use super::{Editor, Kind, Outcome, Pos};

impl Editor {
    /// The name of the paragraph style notes of `class` use, if the document
    /// has one ("Footnote", "Endnote"; LibreOffice's own names).
    fn note_style(&self, class: NoteClass) -> Option<String> {
        let names: &[&str] = match class {
            NoteClass::Footnote => &["Footnote", "Fodnote"],
            NoteClass::Endnote => &["Endnote", "Slutnote"],
        };
        self.styles.named.iter().find_map(|e| match e {
            StyleEntry::Style(s)
                if s.family() == Some("paragraph")
                    && (s.name().is_some_and(|n| names.contains(&n))
                        || s.display_name().is_some_and(|n| names.contains(&n))) =>
            {
                s.name().map(str::to_owned)
            }
            _ => None,
        })
    }

    /// The citation and `text:id` for a new note of `class` at `at`: its
    /// number in the document's sequence there, in the document's format
    /// (the notes after it are renumbered, see `Editor::renumber_notes`),
    /// and an ID not used yet.
    fn next_note(&self, class: NoteClass, at: Pos) -> (String, String) {
        let endnote = class == NoteClass::Endnote;
        let (mut before, mut count) = (0usize, 0usize);
        let mut ids = std::collections::HashSet::new();
        for (f, p) in self.input.paras().iter().enumerate() {
            for n in &p.notes {
                ids.insert(n.id.clone());
                if n.endnote == endnote && !n.custom {
                    count += 1;
                    if f < at.0 || (f == at.0 && n.at < at.1) {
                        before += 1;
                    }
                }
            }
        }
        let rule = if endnote {
            &self.numbering.endnotes
        } else {
            &self.numbering.footnotes
        };
        let (format, start) = rule.clone().unwrap_or_else(|| ("1".into(), 0));
        let citation = skriv_layout::input::number_text(start + before + 1, &format);
        let prefix = if endnote { "edn" } else { "ftn" };
        let mut k = count;
        while ids.contains(&format!("{prefix}{k}")) {
            k += 1;
        }
        (citation, format!("{prefix}{k}"))
    }

    /// Insert a new, empty footnote (or endnote) at `at`: cited with the
    /// next number, its body one empty paragraph in the "Footnote" style.
    /// The caret goes after the citation. Not inside a paragraph the
    /// document holds as an opaque block.
    pub fn insert_note(&mut self, at: Pos, endnote: bool, now: f64) -> Outcome {
        let Some((pid, map)) = self.body_at(at.0) else {
            return self.refuse(super::LOCKED);
        };
        let class = if endnote {
            NoteClass::Endnote
        } else {
            NoteClass::Footnote
        };
        let (citation, id) = self.next_note(class, at);
        let style = self.note_style(class);
        let mut note = Note::new(class, &id, &citation, style.as_deref());
        // The body's paragraphs live in the notes container, one `note`
        // container for this note; the object keeps the note without them.
        let mut props = Props::new();
        if let Some(s) = &style {
            props.insert("@style".into(), s.clone());
        }
        let body = LNode::Container {
            id: note.meta.id.0.clone(),
            kind: codec::NOTE_KIND.into(),
            props: Props::new(),
            children: vec![LNode::Para(Para {
                id: NodeId::mint().0,
                props,
                runs: Vec::new(),
            })],
        };
        note.body.blocks.clear();
        let json = codec::object_json(&Inline::Note(note));
        self.begin(Kind::Structure, at, now);
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        if !self.crdt.insert_text(&pid, pos, &OBJ.to_string()) {
            return self.refuse_begun("the document refused the note");
        }
        self.textify(&pid);
        // What the character inherited from its neighbours (bold, a link)
        // doesn't belong to the object.
        if let Some(lp) = self.crdt.para(&pid) {
            let keys: std::collections::BTreeSet<String> = lp
                .runs
                .iter()
                .flat_map(|r| r.marks.keys().cloned())
                .filter(|k| k != "obj")
                .collect();
            for k in keys {
                self.crdt.mark(&pid, pos, pos + 1, &k, None);
            }
        }
        self.crdt.mark(&pid, pos, pos + 1, "obj", Some(&json));
        self.crdt.add_note(&body);
        self.crdt.commit();
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos + 1));
        self.finish(self.hint(at.0), false, caret)
    }

    /// Where the `k`-th note of a paragraph sits among its CRDT positions,
    /// and the note (none if it is a note we hold as an opaque slot).
    fn note_object(&self, pid: &str, k: usize) -> Option<(usize, Option<Note>)> {
        let lp = self.crdt.para(pid)?;
        let (mut pos, mut seen) = (0usize, 0usize);
        for r in &lp.runs {
            let n = r.text.chars().count();
            if r.text.starts_with(OBJ)
                && let Some(obj) = r.marks.get("obj").and_then(|j| codec::parse_object(j))
            {
                let note = match obj {
                    Inline::Note(n) => Some(Some(n)),
                    Inline::Opaque(s) if s.name.as_deref() == Some("text:note") => Some(None),
                    _ => None,
                };
                if let Some(note) = note {
                    if seen == k {
                        return Some((pos, note));
                    }
                    seen += 1;
                }
            }
            pos += n;
        }
        None
    }

    /// The text of the `k`-th note cited in paragraph `flat`: its
    /// paragraphs, one per line.
    pub fn note_text(&self, flat: usize, k: usize) -> Option<String> {
        let p = self.input.paras().get(flat).copied()?;
        let n = p.notes.get(k)?;
        Some(
            n.paras
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    /// Replace the text of the `k`-th note cited in paragraph `flat`, one
    /// paragraph per line. Each paragraph keeps its style; the new text is
    /// plain (the note's own character formatting is not kept). One undo
    /// step.
    pub fn set_note_text(&mut self, flat: usize, k: usize, text: &str, now: f64) -> Outcome {
        let Some((pid, _)) = self.para_at(flat) else {
            return self.refuse(super::LOCKED);
        };
        let Some((pos, Some(mut note))) = self.note_object(&pid, k) else {
            return self.refuse("this note can't be edited yet");
        };
        if let Some(body) = self.crdt.note_body(&note.meta.id.0) {
            return self.set_note_paragraphs(flat, &body, text, now);
        }
        let mut old = Vec::new();
        for b in &note.body.blocks {
            match b {
                Block::Paragraph(p) => old.push(p.clone()),
                // White space between the paragraphs of a pretty-printed file.
                Block::Opaque(s) if s.name.is_none() && s.raw.trim().is_empty() => {}
                _ => {
                    return self
                        .refuse("this note holds a list or a table: it can't be edited yet");
                }
            }
        }
        let clean: String = text
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect::<String>()
            .replace("\r\n", "\n");
        let lines: Vec<&str> = clean.split('\n').collect();
        let same =
            old.len() == lines.len() && old.iter().zip(&lines).all(|(p, l)| p.plain_text() == *l);
        if same {
            return self.refuse("nothing changed");
        }
        note.body.blocks = lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let like = old.get(i).or(old.last());
                Block::Paragraph(Paragraph {
                    meta: match old.get(i) {
                        Some(p) => NodeMeta {
                            dirty: true,
                            ..p.meta.clone()
                        },
                        None => NodeMeta::new(),
                    },
                    heading: false,
                    attrs: like.map(|p| p.attrs.clone()).unwrap_or_default(),
                    content: if l.is_empty() {
                        Vec::new()
                    } else {
                        vec![Inline::Text(Text::new(*l))]
                    },
                })
            })
            .collect();
        let json = codec::object_json(&Inline::Note(note));
        let at = self.caret;
        self.begin(Kind::Structure, at, now);
        self.crdt.mark(&pid, pos, pos + 1, "obj", Some(&json));
        self.crdt.commit();
        self.rederive(flat);
        self.finish(EditHint::Para(flat), false, at)
    }
}

impl Editor {
    /// Replace the text of a note whose paragraphs are in the CRDT, one
    /// paragraph per line: paragraphs whose line is unchanged are left as
    /// they are (their formatting too), the others get the new text, plain;
    /// lines beyond the old paragraphs become new ones in the style of the
    /// last, and paragraphs beyond the lines go. One undo step.
    fn set_note_paragraphs(
        &mut self,
        _flat: usize,
        body: &[LNode],
        text: &str,
        now: f64,
    ) -> Outcome {
        let old: Vec<&Para> = body
            .iter()
            .filter_map(|n| match n {
                LNode::Para(p) => Some(p),
                _ => None,
            })
            .collect();
        if old.is_empty() || old.len() != body.len() {
            return self.refuse("this note can't be edited yet");
        }
        let clean: String = text
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect::<String>()
            .replace("\r\n", "\n");
        let lines: Vec<&str> = clean.split('\n').collect();
        let plain = |p: &Para| p.text().replace(OBJ, "");
        if old.len() == lines.len() && old.iter().zip(&lines).all(|(p, l)| plain(p) == *l) {
            return self.refuse("nothing changed");
        }
        let at = self.caret;
        self.begin(Kind::Structure, at, now);
        let mut last = old[old.len() - 1].id.clone();
        for (i, l) in lines.iter().enumerate() {
            match old.get(i) {
                Some(p) => {
                    last = p.id.clone();
                    if plain(p) == *l {
                        continue;
                    }
                    let n = p.len();
                    if n > 0 {
                        self.crdt.delete_text(&p.id, 0, n);
                    }
                    if !l.is_empty() {
                        self.crdt.insert_text(&p.id, 0, l);
                    }
                }
                None => {
                    let like = old[old.len() - 1];
                    let para = Para {
                        id: NodeId::mint().0,
                        props: super::places::copy_props(&like.props),
                        runs: if l.is_empty() {
                            Vec::new()
                        } else {
                            vec![skriv_crdt::logical::Run {
                                text: (*l).to_owned(),
                                marks: Default::default(),
                            }]
                        },
                    };
                    let id = para.id.clone();
                    self.crdt.insert_after(&last, &LNode::Para(para));
                    last = id;
                }
            }
        }
        for p in old.iter().skip(lines.len()) {
            self.crdt.delete_block(&p.id);
        }
        self.crdt.commit();
        let hint = self.sync();
        self.finish(hint, true, at)
    }
}
