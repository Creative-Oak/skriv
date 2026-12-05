// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Caption numbers and cross-references, worked out for the whole document.
//!
//! A `text:sequence` field shows its place among the fields of its name in
//! document order; a reference shows something about its target (a number,
//! a caption, a heading, a page, "ovenfor" or "nedenfor"). Nothing of this is
//! stored: [`analyse`] reads the layout input's paragraphs ([`Para::xf`],
//! [`Para::xm`], the notes, the paragraphs of text boxes) in document order
//! and [`Analysis::refs`] gives the text each field shows. What a file cached
//! is shown only where nothing is worked out (a reference to a page before
//! the layout knows the page).

use std::collections::HashMap;

use crate::input::{self, Block, Para, XKind, XWhat, number_text};

/// What a reference shows when its target is gone.
pub const BROKEN: &str = "Fejl: henvisning ikke fundet";

/// The text one derived field shows now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// `None`: what the file cached.
    pub text: Option<String>,
    /// The target is not there: the text is [`BROKEN`], drawn muted.
    pub broken: bool,
}

/// The text of every derived field, by the id of its paragraph, one entry for
/// each of [`Para::xf`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refs {
    pub texts: HashMap<String, Vec<Shown>>,
    /// The page (from 0) of each target key that is on one; set by the
    /// editor from the layout.
    pub pages: HashMap<String, usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TKind {
    /// A numbered caption (`text:sequence`).
    Seq,
    /// A heading.
    Heading,
    /// A footnote or endnote.
    Note,
    /// A bookmark that is not a heading's.
    Bookmark,
}

/// Something a reference can point at.
#[derive(Clone, Debug)]
pub struct Target {
    /// `seq:<ref name>`, `bm:<bookmark>`, `note:<id>`, or for a heading
    /// without a bookmark `para:<id>`.
    pub key: String,
    pub kind: TKind,
    /// The sequence's name ("Figure", "Table") for a caption.
    pub category: String,
    /// "3", "2.1", the note's label.
    pub number: String,
    /// The caption's text after its number, the heading's text, the note's text.
    pub text: String,
    /// "Figur 3": the caption's text through its number.
    pub label: String,
    /// Heading level (1 to 10).
    pub level: u8,
    /// The body paragraph the target is in (or anchored to, for a caption in
    /// a box or a note).
    pub flat: usize,
    /// The `ord` of the frame holding the target, for a caption in a box.
    pub ord: Option<usize>,
    /// Where in the host paragraph's text.
    pub at: usize,
    /// The id of the paragraph the target is in.
    pub para: String,
    /// A bookmark that spans a heading's text, if it has one.
    pub bookmark: Option<String>,
    /// Position in document order.
    pub order: usize,
    /// The ref name the sequence field carries (for a caption).
    pub ref_name: String,
    /// The text of the range of a bookmark.
    pub range: String,
    /// The label of the heading the target is under ("2.1"), if numbered.
    pub chapter: String,
}

struct Source {
    para: String,
    idx: usize,
    what: XWhat,
    target: String,
    format: String,
    order: usize,
}

#[derive(Default)]
pub struct Analysis {
    pub targets: Vec<Target>,
    sources: Vec<Source>,
    /// The derived fields of each paragraph: the text of those that are
    /// numbers (known from the first pass).
    numbers: HashMap<String, Vec<Shown>>,
}

fn chars(s: &str, a: usize, b: usize) -> String {
    s.chars().skip(a).take(b.saturating_sub(a)).collect()
}

enum Ev<'a> {
    Field(&'a Para, usize),
    Mark(&'a Para, usize),
    Note(&'a input::Note),
}

/// Read the document's paragraphs (in the order of [`input::Doc::paras`]) for
/// captions, headings, bookmarks, notes and references.
pub fn analyse(blocks: &[Block]) -> Analysis {
    let mut a = Analysis::default();
    let mut counters: HashMap<String, i64> = HashMap::new();
    let mut order = 0usize;
    let mut chapter = String::new();
    let mut flat = 0usize;
    for b in blocks {
        for p in b.paras() {
            visit(p, flat, &mut a, &mut counters, &mut order, &mut chapter);
            flat += 1;
        }
    }
    a
}

fn visit(
    host: &Para,
    flat: usize,
    a: &mut Analysis,
    counters: &mut HashMap<String, i64>,
    order: &mut usize,
    chapter: &mut String,
) {
    // The events of the paragraph and of what hangs on it, by where in the
    // paragraph they are.
    let mut evs: Vec<(usize, Option<usize>, Ev)> = Vec::new();
    for i in 0..host.xf.len() {
        evs.push((host.xf[i].at, None, Ev::Field(host, i)));
    }
    for i in 0..host.xm.len() {
        evs.push((host.xm[i].at, None, Ev::Mark(host, i)));
    }
    for n in &host.notes {
        evs.push((n.at, None, Ev::Note(n)));
    }
    for im in &host.images {
        if im.hidden {
            continue;
        }
        if let Some(b) = im.look.boxed.as_ref().filter(|b| b.live) {
            for bp in &b.paras {
                for i in 0..bp.xf.len() {
                    evs.push((im.at, Some(im.ord), Ev::Field(bp, i)));
                }
                for i in 0..bp.xm.len() {
                    evs.push((im.at, Some(im.ord), Ev::Mark(bp, i)));
                }
            }
        }
    }
    evs.sort_by_key(|e| e.0);
    if let Some(level) = host.style.heading {
        *order += 1;
        let text = host.text.clone();
        let label = host.style.label.clone().unwrap_or_default();
        *chapter = label.trim().to_owned();
        let bookmark = host
            .xm
            .iter()
            .find(|m| m.at == 0 && m.end >= text.chars().count().saturating_sub(0) && m.end > m.at)
            .map(|m| m.name.clone());
        a.targets.push(Target {
            key: format!("para:{}", host.id),
            kind: TKind::Heading,
            category: String::new(),
            number: label.trim().to_owned(),
            text: text.clone(),
            label: if label.is_empty() {
                text.clone()
            } else {
                format!("{} {}", label.trim(), text)
            },
            level,
            flat,
            ord: None,
            at: 0,
            para: host.id.clone(),
            bookmark,
            order: *order,
            ref_name: String::new(),
            range: text,
            chapter: chapter.clone(),
        });
    }
    for (off, ord, ev) in evs {
        *order += 1;
        match ev {
            Ev::Field(p, i) => {
                let f = &p.xf[i];
                let slot = a.numbers.entry(p.id.clone()).or_default();
                while slot.len() < p.xf.len() {
                    slot.push(Shown::default());
                }
                match &f.kind {
                    XKind::Seq {
                        name,
                        ref_name,
                        num_format,
                        set,
                    } => {
                        let c = counters.entry(name.clone()).or_insert(0);
                        *c = set.unwrap_or(*c + 1);
                        let number = number_text((*c).max(0) as usize, num_format);
                        slot[i].text = Some(number.clone());
                        let upto = f.at;
                        // "Figur 3": the paragraph's text through the number.
                        let label = format!("{}{}", chars(&p.text, 0, upto), number);
                        let rest = chars(&p.text, f.at + f.len, usize::MAX);
                        a.targets.push(Target {
                            key: format!("seq:{ref_name}"),
                            kind: TKind::Seq,
                            category: name.clone(),
                            number,
                            text: rest
                                .trim_start_matches([':', '.', ' ', '\u{a0}'])
                                .to_owned(),
                            label: label.trim().to_owned(),
                            level: 0,
                            flat,
                            ord,
                            at: off,
                            para: p.id.clone(),
                            bookmark: None,
                            order: *order,
                            ref_name: ref_name.clone(),
                            range: rest,
                            chapter: chapter.clone(),
                        });
                    }
                    XKind::Ref {
                        what,
                        target,
                        format,
                    } => a.sources.push(Source {
                        para: p.id.clone(),
                        idx: i,
                        what: *what,
                        target: target.clone(),
                        format: format.clone(),
                        order: *order,
                    }),
                }
            }
            Ev::Mark(p, i) => {
                let m = &p.xm[i];
                let range = if m.end > m.at {
                    chars(&p.text, m.at, m.end)
                } else {
                    p.text.clone()
                };
                // A bookmark round a heading's whole text is the heading's.
                if p.style.heading.is_some() && m.at == 0 && m.end > m.at {
                    // Its heading is already a target; the bookmark names it.
                    for t in a.targets.iter_mut().rev() {
                        if t.para == p.id {
                            t.bookmark = Some(m.name.clone());
                            break;
                        }
                    }
                }
                a.targets.push(Target {
                    key: format!("bm:{}", m.name),
                    kind: TKind::Bookmark,
                    category: String::new(),
                    number: chapter.clone(),
                    text: range.clone(),
                    label: range.clone(),
                    level: 0,
                    flat,
                    ord,
                    at: off,
                    para: p.id.clone(),
                    bookmark: None,
                    order: *order,
                    ref_name: m.name.clone(),
                    range,
                    chapter: chapter.clone(),
                });
            }
            Ev::Note(n) => {
                let text = n.paras.first().map(|p| p.text.clone()).unwrap_or_default();
                a.targets.push(Target {
                    key: format!("note:{}", n.id),
                    kind: TKind::Note,
                    category: if n.endnote { "Endnote" } else { "Footnote" }.into(),
                    number: n.label.clone(),
                    text,
                    label: n.label.clone(),
                    level: 0,
                    flat,
                    ord: None,
                    at: off,
                    para: host.id.clone(),
                    bookmark: None,
                    order: *order,
                    ref_name: n.id.clone(),
                    range: String::new(),
                    chapter: chapter.clone(),
                });
                // References inside the note stand where it is cited.
                for p in &n.paras {
                    for i in 0..p.xf.len() {
                        let f = &p.xf[i];
                        let slot = a.numbers.entry(p.id.clone()).or_default();
                        while slot.len() < p.xf.len() {
                            slot.push(Shown::default());
                        }
                        if let XKind::Ref {
                            what,
                            target,
                            format,
                        } = &f.kind
                        {
                            a.sources.push(Source {
                                para: p.id.clone(),
                                idx: i,
                                what: *what,
                                target: target.clone(),
                                format: format.clone(),
                                order: *order,
                            });
                        }
                    }
                }
            }
        }
    }
}

impl Analysis {
    /// The target a reference of kind `what` names, if there is one.
    pub fn find(&self, what: XWhat, name: &str) -> Option<&Target> {
        let key = match what {
            XWhat::Seq => format!("seq:{name}"),
            XWhat::Bookmark => format!("bm:{name}"),
            XWhat::Note => format!("note:{name}"),
        };
        self.targets.iter().find(|t| t.key == key)
    }

    /// The text every derived field shows, given the pages the targets are on.
    pub fn refs(&self, pages: &HashMap<String, usize>) -> Refs {
        let mut texts = self.numbers.clone();
        for s in &self.sources {
            let slot = texts.entry(s.para.clone()).or_default();
            while slot.len() <= s.idx {
                slot.push(Shown::default());
            }
            slot[s.idx] = match self.find(s.what, &s.target) {
                None => Shown {
                    text: Some(BROKEN.to_owned()),
                    broken: true,
                },
                Some(t) => Shown {
                    text: show(t, &s.format, s.order, pages),
                    broken: false,
                },
            };
        }
        Refs {
            texts,
            pages: pages.clone(),
        }
    }
}

/// What a reference in `format` shows about `t`.
fn show(t: &Target, format: &str, from: usize, pages: &HashMap<String, usize>) -> Option<String> {
    let key = if t.kind == TKind::Heading {
        t.bookmark
            .as_ref()
            .map_or_else(|| t.key.clone(), |b| format!("bm:{b}"))
    } else {
        t.key.clone()
    };
    Some(match format {
        "page" => return pages.get(&key).map(|p| (p + 1).to_string()),
        "direction" => if t.order < from {
            "ovenfor"
        } else {
            "nedenfor"
        }
        .to_owned(),
        "category-and-value" => t.label.clone(),
        "value" | "number" | "number-no-superior" | "number-all-superior" => match t.kind {
            TKind::Bookmark => t.chapter.clone(),
            _ => t.number.clone(),
        },
        "chapter" => t.chapter.clone(),
        // LibreOffice: "text" on a sequence is the whole caption paragraph
        // ("Figur 1: Matriklen."), "caption" only what follows the number.
        "text" if t.kind == TKind::Seq && !t.text.is_empty() => format!("{}: {}", t.label, t.text),
        // "text" and "caption": the caption, the heading, the bookmarked text.
        _ => match t.kind {
            TKind::Seq | TKind::Heading | TKind::Note => match t.kind {
                TKind::Note => t.number.clone(),
                _ => t.text.clone(),
            },
            TKind::Bookmark => t.range.clone(),
        },
    })
}
