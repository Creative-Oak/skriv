// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Paragraph layout controls: line spacing, indents, space before and after,
//! tab stops, keeping paragraphs together, page breaks, and tabs in text.
//!
//! Each is a paragraph property in the CRDT, `Δstyle:paragraph-properties|…`
//! (the ODF attribute), set over a range of paragraphs as one undo step, the
//! way alignment is (`Editor::set_align`). Tab stops are an element in ODF,
//! so they ride as one property holding the `style:tab-stops` element's
//! text (see `skriv_crdt::codec::TAB_STOPS`).

use serde::{Deserialize, Deserializer, Serialize};
use skriv_crdt::codec;
use skriv_crdt::logical::OBJ;
use skriv_layout::input::{LineHeight, Snap, TabKind, TabStop};
use skriv_model::{Attrs, Control, ControlKind, Inline, NodeMeta};

use crate::{Editor, Kind, LOCKED, Outcome, Pos};

const PP: &str = "Δstyle:paragraph-properties|";

/// A page break before the paragraph.
pub const BREAK_KEY: &str = "Δstyle:paragraph-properties|fo:break-before";

/// Space added by "add space before/after paragraph" (as Word does), in
/// points.
const ADDED_SPACE: &str = "12pt";

const PT_PER_CM: f64 = 72.0 / 2.54;

fn key(attr: &str) -> String {
    format!("{PP}{attr}")
}

/// One property to set (or, with none, to take away) on a paragraph.
type Prop = (String, Option<String>);

/// Absent: leave as it is. `null`: remove the direct value (the style's
/// shows). A value: set it.
fn double<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

/// Line spacing: `percent` (100 is single, 115, 150, 200), or `exact` or
/// `atleast` in points.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct LineSpec {
    pub kind: String,
    pub value: f64,
}

/// A tab stop to set: `kind` is `left`, `center`, `right` or `decimal`.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct TabSpec {
    pub pos: f64,
    pub kind: String,
}

fn tab_kind(name: &str) -> Option<TabKind> {
    Some(match name {
        "left" => TabKind::Left,
        "center" => TabKind::Center,
        "right" => TabKind::Right,
        "decimal" => TabKind::Decimal,
        _ => return None,
    })
}

/// A change to paragraph layout: what is absent stays, `null` goes back to
/// the style, a value is set. Lengths are in centimetres.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParaChange {
    #[serde(default, deserialize_with = "double")]
    pub left: Option<Option<f64>>,
    #[serde(default, deserialize_with = "double")]
    pub right: Option<Option<f64>>,
    /// The first line's indent from the left one: negative hangs.
    #[serde(default, deserialize_with = "double")]
    pub first: Option<Option<f64>>,
    #[serde(default, deserialize_with = "double")]
    pub before: Option<Option<f64>>,
    #[serde(default, deserialize_with = "double")]
    pub after: Option<Option<f64>>,
    #[serde(default, deserialize_with = "double")]
    pub line: Option<Option<LineSpec>>,
    #[serde(default, deserialize_with = "double")]
    pub keep_next: Option<Option<bool>>,
    #[serde(default, deserialize_with = "double")]
    pub keep_together: Option<Option<bool>>,
    #[serde(default, deserialize_with = "double")]
    pub page_break: Option<Option<bool>>,
    /// Every tab stop the paragraphs get (none: no tab stops).
    #[serde(default, deserialize_with = "double")]
    pub tabs: Option<Option<Vec<TabSpec>>>,
}

/// `v` centimetres as ODF writes a length: "1.25cm".
fn cm(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    if r == 0.0 {
        return "0cm".into();
    }
    let s = format!("{r:.3}");
    format!("{}cm", s.trim_end_matches('0').trim_end_matches('.'))
}

fn in_range(v: f64, lo: f64, hi: f64) -> Result<f64, &'static str> {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        Err("not a valid length")
    }
}

fn flag(v: bool, on: &str) -> String {
    if v { on } else { "auto" }.to_owned()
}

impl LineSpec {
    /// The attributes that give it: `fo:line-height` or
    /// `style:line-height-at-least`, the other one taken away.
    fn props(&self) -> Result<Vec<Prop>, &'static str> {
        let (lh, least) = (key("fo:line-height"), key("style:line-height-at-least"));
        let pt = |v: f64| -> Result<String, &'static str> {
            let v = in_range(v, 1.0, 1000.0).map_err(|_| "not a valid line spacing")?;
            let r = (v * 10.0).round() / 10.0;
            Ok(format!("{r}pt"))
        };
        match self.kind.as_str() {
            "percent" => {
                let v =
                    in_range(self.value, 50.0, 500.0).map_err(|_| "not a valid line spacing")?;
                let r = (v * 10.0).round() / 10.0;
                Ok(vec![(lh, Some(format!("{r}%"))), (least, None)])
            }
            "exact" => Ok(vec![(lh, Some(pt(self.value)?)), (least, None)]),
            "atleast" => Ok(vec![(lh, None), (least, Some(pt(self.value)?))]),
            _ => Err("not a valid line spacing"),
        }
    }
}

impl ParaChange {
    /// The properties it stands for, or why it is nonsense.
    fn props(&self) -> Result<Vec<Prop>, &'static str> {
        let mut out = Vec::new();
        let mut len =
            |attr: &str, v: &Option<Option<f64>>, lo: f64, hi: f64| -> Result<(), &'static str> {
                match v {
                    None => {}
                    Some(None) => out.push((key(attr), None)),
                    Some(Some(v)) => out.push((key(attr), Some(cm(in_range(*v, lo, hi)?)))),
                }
                Ok(())
            };
        len("fo:margin-left", &self.left, -50.0, 100.0)?;
        len("fo:margin-right", &self.right, -50.0, 100.0)?;
        len("fo:text-indent", &self.first, -100.0, 100.0)?;
        len("fo:margin-top", &self.before, 0.0, 100.0)?;
        len("fo:margin-bottom", &self.after, 0.0, 100.0)?;
        match &self.line {
            None => {}
            Some(None) => {
                out.push((key("fo:line-height"), None));
                out.push((key("style:line-height-at-least"), None));
            }
            Some(Some(l)) => out.extend(l.props()?),
        }
        for (attr, v, on) in [
            ("fo:keep-with-next", &self.keep_next, "always"),
            ("fo:keep-together", &self.keep_together, "always"),
            ("fo:break-before", &self.page_break, "page"),
        ] {
            match v {
                None => {}
                Some(None) => out.push((key(attr), None)),
                Some(Some(b)) => out.push((key(attr), Some(flag(*b, on)))),
            }
        }
        match &self.tabs {
            None => {}
            Some(None) => out.push((key(codec::TAB_STOPS), None)),
            Some(Some(list)) => {
                let mut stops = Vec::new();
                for t in list {
                    let kind = tab_kind(&t.kind).ok_or("no such tab stop")?;
                    let pos = in_range(t.pos, 0.0, 100.0).map_err(|_| "not a valid position")?;
                    stops.push(TabStop {
                        pos: (pos * PT_PER_CM) as f32,
                        kind,
                        decimal: '.',
                        leader: None,
                    });
                }
                stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                stops.dedup_by(|a, b| (a.pos - b.pos).abs() <= 0.3);
                out.push((key(codec::TAB_STOPS), Some(tab_stops_xml(&stops))));
            }
        }
        Ok(out)
    }
}

/// A tab stop as the dialog lists it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TabInfo {
    /// Position from the left indent, in centimetres.
    pub pos: f64,
    /// `left`, `center`, `right` or `decimal`.
    pub kind: &'static str,
}

/// A paragraph's layout as the dialog shows it (lengths in centimetres).
#[derive(Debug, Clone, Serialize, Default)]
pub struct ParaValues {
    /// `percent`, `exact` or `atleast`.
    pub line_kind: &'static str,
    /// 115 for 115 %, or points.
    pub line_value: f64,
    /// The paragraph's own indent: a list item's list adds to it.
    pub left: f64,
    pub right: f64,
    pub first: f64,
    pub before: f64,
    pub after: f64,
    pub tabs: Vec<TabInfo>,
    pub keep_next: bool,
    pub keep_together: bool,
    pub page_break: bool,
    /// The paragraph is in a list (Tab changes its level, not its indent).
    pub list: bool,
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn to_cm(pt: f32) -> f64 {
    round3(f64::from(pt) / PT_PER_CM)
}

fn kind_name(k: TabKind) -> &'static str {
    match k {
        TabKind::Left => "left",
        TabKind::Center => "center",
        TabKind::Right => "right",
        TabKind::Decimal => "decimal",
    }
}

/// The `style:tab-stops` element for `stops`.
pub(crate) fn tab_stops_xml(stops: &[TabStop]) -> String {
    let mut s = String::from("<style:tab-stops>");
    for t in stops {
        s.push_str(&format!(
            "<style:tab-stop style:position=\"{}\"",
            cm(f64::from(t.pos) / PT_PER_CM)
        ));
        match t.kind {
            TabKind::Left => {}
            TabKind::Center => s.push_str(" style:type=\"center\""),
            TabKind::Right => s.push_str(" style:type=\"right\""),
            TabKind::Decimal => {
                let c = match t.decimal {
                    '&' => "&amp;".to_owned(),
                    '<' => "&lt;".to_owned(),
                    '>' => "&gt;".to_owned(),
                    '"' => "&quot;".to_owned(),
                    c => c.to_string(),
                };
                s.push_str(&format!(" style:type=\"char\" style:char=\"{c}\""));
            }
        }
        match t.leader {
            Some('.') => s.push_str(" style:leader-style=\"dotted\" style:leader-text=\".\""),
            Some('-') => s.push_str(" style:leader-style=\"dash\" style:leader-text=\"-\""),
            Some('_') => s.push_str(" style:leader-style=\"solid\" style:leader-text=\"_\""),
            _ => {}
        }
        s.push_str("/>");
    }
    s.push_str("</style:tab-stops>");
    s
}

impl Editor {
    /// Apply `props_of(flat)` to paragraphs `a` to `b`, as one undo step.
    /// A paragraph it gives nothing for is left alone; if that is all of
    /// them, nothing is done.
    fn change_paras(
        &mut self,
        a: usize,
        b: usize,
        now: f64,
        props_of: impl Fn(&Editor, usize, &str) -> Vec<Prop>,
    ) -> Outcome {
        let (a, b) = self.rows(a, b);
        let region = self.region(a);
        let mut todo: Vec<(usize, String, Vec<Prop>)> = Vec::new();
        let mut any = false;
        for f in (a..=b).filter(|f| self.region(*f) == region) {
            let Some((id, _)) = self.para_at(f) else {
                continue;
            };
            any = true;
            let props = props_of(self, f, &id);
            if !props.is_empty() {
                todo.push((f, id, props));
            }
        }
        if !any {
            return self.refuse(LOCKED);
        }
        if todo.is_empty() {
            return self.refuse("nothing to change");
        }
        self.begin(Kind::Format, (a, 0), now);
        for (_, id, props) in &todo {
            for (k, v) in props {
                self.crdt.set_para_prop(id, k, v.as_deref());
            }
        }
        self.crdt.commit();
        self.rederive_all(todo.iter().map(|r| r.0));
        let hint = if a == b {
            self.hint(a)
        } else {
            crate::EditHint::Full
        };
        let caret = self.caret;
        self.finish(hint, false, caret)
    }

    /// Change paragraphs `a` to `b` (indents, spacing, line spacing, keeps,
    /// a page break before): one undo step. Refused if a length or the line
    /// spacing is nonsense.
    pub fn set_paragraph(&mut self, a: usize, b: usize, change: &ParaChange, now: f64) -> Outcome {
        let props = match change.props() {
            Ok(p) if !p.is_empty() => p,
            Ok(_) => return self.refuse("nothing to change"),
            Err(why) => return self.refuse(why),
        };
        self.change_paras(a, b, now, |_, _, _| props.clone())
    }

    /// Move paragraphs `a` to `b` by `delta` centimetres (Increase and
    /// Decrease indent): their own left indent, never below nothing. List
    /// items are left alone (they change level instead).
    pub fn change_indent(&mut self, a: usize, b: usize, delta: f64, now: f64) -> Outcome {
        if !delta.is_finite() || delta.abs() > 50.0 {
            return self.refuse("not a valid length");
        }
        self.change_paras(a, b, now, |ed, f, _| {
            if ed.list_kind(f).is_some() {
                return Vec::new();
            }
            let Some(p) = ed.input.all_paras().get(f).copied() else {
                return Vec::new();
            };
            let own = to_cm(p.style.indent_left - p.map.list_indent);
            vec![(key("fo:margin-left"), Some(cm((own + delta).max(0.0))))]
        })
    }

    /// Add 12 pt of space before (or after) paragraphs `a` to `b`, or, if the
    /// first has some already, take it away.
    pub fn toggle_space(&mut self, a: usize, b: usize, before: bool, now: f64) -> Outcome {
        let (a, b) = self.rows(a, b);
        let Some(first) = self.input.all_paras().get(a).copied() else {
            return self.refuse(LOCKED);
        };
        let has = if before {
            first.style.space_before
        } else {
            first.style.space_after
        } > 0.01;
        let attr = if before {
            "fo:margin-top"
        } else {
            "fo:margin-bottom"
        };
        let value = if has { "0cm" } else { ADDED_SPACE };
        self.change_paras(a, b, now, |_, _, _| {
            vec![(key(attr), Some(value.to_owned()))]
        })
    }

    /// Paragraph `flat`'s layout, for the paragraph dialog.
    pub fn para_values(&self, flat: usize) -> ParaValues {
        let Some(p) = self.input.all_paras().get(flat).copied() else {
            return ParaValues::default();
        };
        let st = &p.style;
        let (line_kind, line_value) = match st.line_height {
            LineHeight::Proportional(f) => ("percent", (f64::from(f) * 1000.0).round() / 10.0),
            LineHeight::Exact(v) => ("exact", (f64::from(v) * 10.0).round() / 10.0),
            LineHeight::AtLeast(v) => ("atleast", (f64::from(v) * 10.0).round() / 10.0),
        };
        ParaValues {
            line_kind,
            line_value,
            left: to_cm(st.indent_left - p.map.list_indent),
            right: to_cm(st.indent_right),
            first: to_cm(st.first_line),
            before: to_cm(st.space_before),
            after: to_cm(st.space_after),
            tabs: st
                .tab_stops
                .iter()
                .map(|t| TabInfo {
                    pos: to_cm(t.pos),
                    kind: kind_name(t.kind),
                })
                .collect(),
            keep_next: st.keep_with_next,
            keep_together: st.orphans == 255,
            page_break: st.page_break_before,
            list: self.list_kind(flat).is_some(),
        }
    }

    /// Put a tab stop of `kind` (`left`, `center`, `right` or `decimal`) at
    /// `pos` centimetres from the left indent on paragraphs `a` to `b`
    /// (replacing one at the same place). Refused if the place is nonsense.
    pub fn set_tab_stop(&mut self, a: usize, b: usize, pos: f64, kind: &str, now: f64) -> Outcome {
        let Some(kind) = tab_kind(kind) else {
            return self.refuse("no such tab stop");
        };
        let Ok(pos) = in_range(pos, 0.0, 100.0) else {
            return self.refuse("not a valid position");
        };
        let at = (pos * PT_PER_CM) as f32;
        self.change_paras(a, b, now, |ed, f, _| {
            let mut stops = ed.stops_of(f);
            stops.retain(|t| (t.pos - at).abs() > 0.3);
            stops.push(TabStop {
                pos: at,
                kind,
                decimal: '.',
                leader: None,
            });
            stops.sort_by(|x, y| x.pos.total_cmp(&y.pos));
            vec![ed.tab_prop(&stops)]
        })
    }

    /// Take away the tab stop at `pos` centimetres on paragraphs `a` to `b`.
    pub fn clear_tab_stop(&mut self, a: usize, b: usize, pos: f64, now: f64) -> Outcome {
        let Ok(pos) = in_range(pos, 0.0, 100.0) else {
            return self.refuse("not a valid position");
        };
        let at = (pos * PT_PER_CM) as f32;
        self.change_paras(a, b, now, |ed, f, _| {
            let mut stops = ed.stops_of(f);
            let n = stops.len();
            stops.retain(|t| (t.pos - at).abs() > 0.3);
            if stops.len() == n {
                return Vec::new();
            }
            vec![ed.tab_prop(&stops)]
        })
    }

    /// Take away every tab stop on paragraphs `a` to `b` (the default ones
    /// stay).
    pub fn clear_tab_stops(&mut self, a: usize, b: usize, now: f64) -> Outcome {
        self.change_paras(a, b, now, |ed, f, _| {
            if ed.stops_of(f).is_empty() {
                return Vec::new();
            }
            vec![ed.tab_prop(&[])]
        })
    }

    fn stops_of(&self, flat: usize) -> Vec<TabStop> {
        self.input
            .all_paras()
            .get(flat)
            .map(|p| p.style.tab_stops.clone())
            .unwrap_or_default()
    }

    /// The property that gives a paragraph exactly `stops`. With none, an
    /// empty element says so, over the stops its style may have.
    fn tab_prop(&self, stops: &[TabStop]) -> Prop {
        (key(codec::TAB_STOPS), Some(tab_stops_xml(stops)))
    }

    /// Insert a page break at `at` (Ctrl+Enter): the paragraph is split and
    /// the second part starts a new page (`fo:break-before="page"`, as
    /// LibreOffice does). At the start of a paragraph there is nothing to
    /// split off: the paragraph itself starts the page. Not in a table.
    pub fn insert_page_break(&mut self, at: Pos, now: f64) -> Outcome {
        if self.block_of(at.0).is_none_or(|(_, cell)| cell.is_some()) || self.region(at.0).is_some()
        {
            return self.refuse("a page break can't go here");
        }
        if self.para_at(at.0).is_none() {
            return self.refuse(LOCKED);
        }
        if at.1 == 0 {
            return self.change_paras(at.0, at.0, now, |_, _, _| {
                vec![(BREAK_KEY.to_owned(), Some("page".to_owned()))]
            });
        }
        self.split_with(at, now, true)
    }

    /// Insert a tab (`text:tab`) at `at`. Where it lands depends on the
    /// paragraph's tab stops (or the default ones).
    pub fn insert_tab(&mut self, at: Pos, now: f64) -> Outcome {
        let Some((pid, map)) = self.body_at(at.0).or_else(|| self.para_at(at.0)) else {
            return self.refuse(LOCKED);
        };
        self.begin(Kind::Type, at, now);
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        if !self.put_tab(&pid, pos) {
            return self.refuse("the document refused the tab");
        }
        self.textify(&pid);
        self.crdt.commit();
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos + 1));
        self.finish(self.hint(at.0), false, caret)
    }

    /// Put a `text:tab` object at CRDT position `pos` of paragraph `pid`.
    pub(crate) fn put_tab(&mut self, pid: &str, pos: usize) -> bool {
        self.put_object(pid, pos, &tab_json())
    }

    /// Insert a soft line break (`<text:line-break/>`, Shift+Enter) at `at`.
    pub fn insert_line_break(&mut self, at: Pos, now: f64) -> Outcome {
        let Some((pid, map)) = self.body_at(at.0).or_else(|| self.para_at(at.0)) else {
            return self.refuse(LOCKED);
        };
        self.begin(Kind::Type, at, now);
        let pos = map.to_pos(at.1.min(self.para_len(at.0)), true, Snap::After);
        if !self.put_object(&pid, pos, &line_break_json()) {
            return self.refuse("the document refused the line break");
        }
        self.textify(&pid);
        self.crdt.commit();
        self.rederive(at.0);
        let caret = (at.0, self.map(at.0).to_offset(pos + 1));
        self.finish(self.hint(at.0), false, caret)
    }

    /// Put an inline object (the `obj` mark's `json`) at CRDT position
    /// `pos` of paragraph `pid`: one position, whatever stood next to it
    /// (a link, bold) does not belong to it.
    pub(crate) fn put_object(&mut self, pid: &str, pos: usize, json: &str) -> bool {
        if !self.crdt.insert_text(pid, pos, &OBJ.to_string()) {
            return false;
        }
        // The tab is not a link or another object, whatever stood next to it.
        if let Some(lp) = self.crdt.para(pid) {
            let keys: std::collections::BTreeSet<String> = lp
                .runs
                .iter()
                .flat_map(|r| r.marks.keys().cloned())
                .filter(|k| matches!(k.as_str(), "obj" | "link" | "span"))
                .collect();
            for k in keys {
                self.crdt.mark(pid, pos, pos + 1, &k, None);
            }
        }
        self.crdt.mark(pid, pos, pos + 1, "obj", Some(json));
        true
    }

    /// Insert `text` at CRDT position `pos`, a tab character becoming a
    /// `text:tab` object. Returns the number of positions it took.
    pub(crate) fn put_text(&mut self, pid: &str, pos: usize, text: &str) -> usize {
        let mut at = pos;
        for (i, piece) in text.split('\t').enumerate() {
            if i > 0 && self.put_tab(pid, at) {
                at += 1;
            }
            if !piece.is_empty() && self.crdt.insert_text(pid, at, piece) {
                at += piece.chars().count();
            }
        }
        at - pos
    }
}

/// Whether an `obj` mark's JSON is a `text:tab`.
pub(crate) fn is_tab_json(json: &str) -> bool {
    matches!(
        codec::parse_object(json),
        Some(Inline::Control(c)) if c.kind == ControlKind::Tab
    )
}

/// The JSON of a new `text:tab` object.
pub(crate) fn tab_json() -> String {
    codec::object_json(&Inline::Control(Control {
        meta: NodeMeta::new(),
        kind: ControlKind::Tab,
        attrs: Attrs::default(),
    }))
}

/// The JSON of a new `text:line-break` object.
pub(crate) fn line_break_json() -> String {
    codec::object_json(&Inline::Control(Control {
        meta: NodeMeta::new(),
        kind: ControlKind::LineBreak,
        attrs: Attrs::default(),
    }))
}
