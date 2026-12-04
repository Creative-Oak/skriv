// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Date and time fields (Indsæt › Dato og klokkeslæt…). The dialog offers a
//! short list of Danish formats; each is a `number:date-style` or
//! `number:time-style` the document gets when a field first uses it (a named
//! style, so it is saved in `styles.xml` and shared by every field of that
//! format). A field is either automatic (`text:date` or `text:time` with
//! `text:fixed="false"`: it shows the clock whenever the document is shown
//! or printed, and keeps its format on save) or fixed (plain text, typed at
//! the caret). One undo step each.

use serde::Serialize;
use skriv_crdt::CrdtDoc;
use skriv_crdt::codec;
use skriv_layout::input::Snap;
use skriv_model::datefmt::{self, Clock, DataStyle, Kind as DKind, Part};
use skriv_model::{Attrs, Field, FieldKind, Inline, NodeMeta, Slot, StyleEntry, Text};

use super::{Editor, Kind, LOCKED, Outcome, Pos};

fn lit(s: &str) -> Part {
    Part::Text(s.into())
}

/// The formats the dialog offers: id, and the format.
pub fn formats() -> Vec<(&'static str, DataStyle)> {
    use Part::*;
    let date = |parts| DataStyle {
        kind: DKind::Date,
        parts,
    };
    let time = |parts| DataStyle {
        kind: DKind::Time,
        parts,
    };
    vec![
        (
            "dato-lang",
            date(vec![
                Day { long: false },
                lit(". "),
                Month {
                    long: true,
                    textual: true,
                },
                lit(" "),
                Year { long: true },
            ]),
        ),
        (
            "dato-ugedag",
            date(vec![
                DayOfWeek { long: true },
                lit(" den "),
                Day { long: false },
                lit(". "),
                Month {
                    long: true,
                    textual: true,
                },
                lit(" "),
                Year { long: true },
            ]),
        ),
        (
            "dato-kort-maaned",
            date(vec![
                Day { long: false },
                lit(". "),
                Month {
                    long: false,
                    textual: true,
                },
                lit(" "),
                Year { long: true },
            ]),
        ),
        (
            "dato-kort",
            date(vec![
                Day { long: true },
                lit("-"),
                Month {
                    long: true,
                    textual: false,
                },
                lit("-"),
                Year { long: true },
            ]),
        ),
        (
            "dato-punktum",
            date(vec![
                Day { long: false },
                lit("."),
                Month {
                    long: false,
                    textual: false,
                },
                lit("."),
                Year { long: true },
            ]),
        ),
        (
            "dato-iso",
            date(vec![
                Year { long: true },
                lit("-"),
                Month {
                    long: true,
                    textual: false,
                },
                lit("-"),
                Day { long: true },
            ]),
        ),
        (
            "tid-kl",
            time(vec![
                lit("kl. "),
                Hours { long: true },
                lit("."),
                Minutes { long: true },
            ]),
        ),
        (
            "tid-kolon",
            time(vec![Hours { long: true }, lit(":"), Minutes { long: true }]),
        ),
        (
            "tid-sekunder",
            time(vec![
                Hours { long: true },
                lit(":"),
                Minutes { long: true },
                lit(":"),
                Seconds { long: true },
            ]),
        ),
    ]
}

/// The style name a format has in the document.
fn style_name(id: &str) -> String {
    format!("Skriv_{}", id.replace('-', "_"))
}

/// One format of the list, for the dialog.
#[derive(Serialize)]
pub struct FormatInfo {
    pub id: &'static str,
    pub kind: &'static str,
    /// The format applied to the clock.
    pub sample: String,
}

impl Editor {
    /// The formats, shown as the clock has them.
    pub fn date_time_formats(&self, c: &Clock) -> Vec<FormatInfo> {
        formats()
            .into_iter()
            .map(|(id, f)| FormatInfo {
                id,
                kind: match f.kind {
                    DKind::Date => "date",
                    DKind::Time => "time",
                },
                sample: f.format(c),
            })
            .collect()
    }

    /// The format `id`, if it is one of the list.
    fn format_of(id: &str) -> Option<DataStyle> {
        formats()
            .into_iter()
            .find(|(i, _)| *i == id)
            .map(|(_, f)| f)
    }

    /// Give the document the style for `id` if it doesn't have it yet.
    fn ensure_date_style(&mut self, id: &str, f: &DataStyle) -> String {
        let name = style_name(id);
        if datefmt::find(&self.styles, &name).is_none() {
            let tag = match f.kind {
                DKind::Date => "number:date-style",
                DKind::Time => "number:time-style",
            };
            let entry = StyleEntry::Opaque(Slot::odf(Some(tag), f.xml(&name)));
            let key = format!("named:{:05}", 90_000 + self.styles.named.len());
            self.crdt.put_style(&key, &codec::style_json(&entry));
            self.styles.named.push(entry);
            self.named_added = true;
        }
        name
    }

    /// Insert the date or time in format `id` at `at`, for the clock `c`:
    /// an automatic field (`auto`) or the text as it reads now. One undo
    /// step.
    pub fn insert_date_time(
        &mut self,
        at: Pos,
        id: &str,
        auto: bool,
        c: &Clock,
        now: f64,
    ) -> Outcome {
        let Some(f) = Self::format_of(id) else {
            return self.refuse("unknown date format");
        };
        let shown = f.format(c);
        if !auto {
            return self.insert(at, &shown, now);
        }
        let Some((pid, map)) = self.para_at(at.0) else {
            return self.refuse(LOCKED);
        };
        if self.input.note_at(at.0).is_some() {
            return self.refuse("a date can't go in a note");
        }
        self.begin(Kind::Structure, at, now);
        let name = self.ensure_date_style(id, &f);
        let mut attrs = Attrs::default();
        attrs.set("style:data-style-name", &name);
        let (tag, kind) = match f.kind {
            DKind::Date => {
                attrs.set("text:date-value", &c.date_value());
                ("text:date", FieldKind::Date)
            }
            DKind::Time => {
                attrs.set("text:time-value", &c.time_value());
                ("text:time", FieldKind::Time)
            }
        };
        attrs.set("text:fixed", "false");
        let json = codec::object_json(&Inline::Field(Field {
            meta: NodeMeta::new(),
            name: tag.into(),
            kind,
            attrs,
            display: vec![Inline::Text(Text::new(shown))],
        }));
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        if !self.put_object(&pid, pos, &json) {
            return self.refuse("the document refused the field");
        }
        self.textify(&pid);
        self.crdt.commit();
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos + 1));
        self.finish(self.hint(at.0), false, caret)
    }
}
