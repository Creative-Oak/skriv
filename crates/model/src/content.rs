// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Flow content: blocks and inlines.
//!
//! Structure is typed (a paragraph is a `Paragraph`, a table is a `Table`).
//! Properties stay in ODF's own vocabulary as ordered attributes, read through
//! typed accessors. Unknown children become `Opaque` slots in the position they
//! occupied, so a regenerated parent still emits them in order.

use crate::node::{Attrs, NodeId, NodeMeta, Slot};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Paragraph(Paragraph),
    List(List),
    Table(Table),
    Section(Section),
    TrackedChanges(TrackedChanges),
    Opaque(Slot),
}

/// `text:p`, or `text:h` when `heading` is true.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paragraph {
    pub meta: NodeMeta,
    pub heading: bool,
    pub attrs: Attrs,
    pub content: Vec<Inline>,
}

impl Paragraph {
    pub fn style_name(&self) -> Option<&str> {
        self.attrs.get("text:style-name")
    }

    pub fn outline_level(&self) -> Option<u8> {
        if !self.heading {
            return None;
        }
        Some(
            self.attrs
                .get("text:outline-level")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1),
        )
    }

    /// The paragraph's text as a reader would see it (fields show their cached display).
    pub fn plain_text(&self) -> String {
        let mut s = String::new();
        for i in &self.content {
            i.push_plain_text(&mut s);
        }
        s
    }
}

/// `text:list`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct List {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub children: Vec<ListChild>,
}

impl List {
    pub fn style_name(&self) -> Option<&str> {
        self.attrs.get("text:style-name")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ListChild {
    Item(ListItem),
    Opaque(Slot),
}

/// `text:list-item`, or `text:list-header` when `header` is true.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListItem {
    pub meta: NodeMeta,
    pub header: bool,
    pub attrs: Attrs,
    pub blocks: Vec<Block>,
}

/// `table:table`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub children: Vec<TableChild>,
}

impl Table {
    pub fn name(&self) -> Option<&str> {
        self.attrs.get("table:name")
    }

    pub fn style_name(&self) -> Option<&str> {
        self.attrs.get("table:style-name")
    }

    /// Columns in order, with `table:number-columns-repeated` expanded.
    pub fn columns(&self) -> Vec<&TableColumn> {
        fn collect<'a>(children: &'a [TableChild], out: &mut Vec<&'a TableColumn>) {
            for c in children {
                match c {
                    TableChild::Column(col) => {
                        for _ in 0..col.repeat() {
                            out.push(col);
                        }
                    }
                    TableChild::Group(g) => collect(&g.children, out),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        collect(&self.children, &mut out);
        out
    }

    pub fn rows(&self) -> Vec<&TableRow> {
        fn collect<'a>(children: &'a [TableChild], out: &mut Vec<&'a TableRow>) {
            for c in children {
                match c {
                    TableChild::Row(r) => out.push(r),
                    TableChild::Group(g) => collect(&g.children, out),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        collect(&self.children, &mut out);
        out
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TableChild {
    Column(TableColumn),
    Row(TableRow),
    /// `table:table-columns`, `table:table-header-rows`, `table:table-rows` and friends.
    Group(TableGroup),
    Opaque(Slot),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableGroup {
    pub meta: NodeMeta,
    pub name: String,
    pub attrs: Attrs,
    pub children: Vec<TableChild>,
}

/// The most columns one `table:table-column` stands for (the widest
/// spreadsheet sheet has 16,384): a file that asks for more would only make
/// the reader allocate.
pub const MAX_COLUMN_REPEAT: usize = 16_384;

/// The most spaces (or tabs, line breaks) one `text:s` stands for. Real
/// files use a few dozen; a count from a hostile file would otherwise
/// allocate a string of any size.
pub const MAX_CONTROL_COUNT: usize = 100_000;

/// `table:table-column`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableColumn {
    pub meta: NodeMeta,
    pub attrs: Attrs,
}

impl TableColumn {
    pub fn style_name(&self) -> Option<&str> {
        self.attrs.get("table:style-name")
    }

    /// How many columns this one stands for, at most [`MAX_COLUMN_REPEAT`].
    pub fn repeat(&self) -> usize {
        self.attrs
            .get("table:number-columns-repeated")
            .and_then(|v| v.parse::<usize>().ok())
            .map_or(1, |n| n.min(MAX_COLUMN_REPEAT))
    }
}

/// `table:table-row`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableRow {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub cells: Vec<CellChild>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CellChild {
    Cell(TableCell),
    Opaque(Slot),
}

/// `table:table-cell`, or `table:covered-table-cell` when `covered` is true.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableCell {
    pub meta: NodeMeta,
    pub covered: bool,
    pub attrs: Attrs,
    pub blocks: Vec<Block>,
}

impl TableCell {
    pub fn column_span(&self) -> usize {
        self.attrs
            .get("table:number-columns-spanned")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1)
    }

    pub fn row_span(&self) -> usize {
        self.attrs
            .get("table:number-rows-spanned")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1)
    }
}

/// `text:section`: a named region with its own properties.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub blocks: Vec<Block>,
}

/// A table of contents is a [`Section`] whose attributes carry the
/// definition it was built from (the source text of
/// `text:table-of-content-source`), and whose paragraphs are the index body.
/// These names are the model's own (the `skriv:` prefix is never written as
/// an attribute): the source, the attributes of `text:index-title`, and the
/// marker on the paragraphs that are the index's title.
pub const TOC_SOURCE: &str = "skriv:toc-source";
pub const TOC_TITLE_ATTRS: &str = "skriv:toc-title-attrs";
pub const TOC_TITLE: &str = "skriv:toc-title";

/// The source text of `text:table-of-content-source` for a table listing the
/// headings up to `levels`, titled `title`: LibreOffice's own shape (a link
/// from the text through a right tab with a dot leader to the page number).
pub fn toc_source(levels: u8, title: &str) -> String {
    toc_source_with(levels, title, true)
}

/// Like [`toc_source`], with optional page numbers and dot leaders.
pub fn toc_source_with(levels: u8, title: &str, show_pages: bool) -> String {
    let esc = |t: &str| {
        t.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut s = format!("<text:table-of-content-source text:outline-level=\"{levels}\">");
    s.push_str(&format!(
        "<text:index-title-template text:style-name=\"Contents_20_Heading\">{}</text:index-title-template>",
        esc(title)
    ));
    for l in 1..=levels {
        s.push_str(&format!(
            "<text:table-of-content-entry-template text:outline-level=\"{l}\" text:style-name=\"Contents_20_{l}\"><text:index-entry-link-start text:style-name=\"Index_20_Link\"/><text:index-entry-chapter/><text:index-entry-text/>"
        ));
        if show_pages {
            s.push_str(
                "<text:index-entry-tab-stop style:type=\"right\" style:leader-char=\".\"/><text:index-entry-page-number/>",
            );
        }
        s.push_str("<text:index-entry-link-end/></text:table-of-content-entry-template>");
    }
    s.push_str("</text:table-of-content-source>");
    s
}

impl Section {
    /// Whether this section is a table of contents.
    pub fn is_toc(&self) -> bool {
        self.attrs.get(TOC_SOURCE).is_some()
    }

    pub fn name(&self) -> Option<&str> {
        self.attrs.get("text:name")
    }

    pub fn style_name(&self) -> Option<&str> {
        self.attrs.get("text:style-name")
    }
}

/// `text:tracked-changes`: the change regions that marks in the flow point at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackedChanges {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub children: Vec<RegionChild>,
}

/// Regions are large and rare; boxing would only complicate pattern matching.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RegionChild {
    Region(ChangedRegion),
    Opaque(Slot),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeKind {
    Insertion,
    Deletion,
    FormatChange,
}

impl ChangeKind {
    pub fn element(self) -> &'static str {
        match self {
            ChangeKind::Insertion => "text:insertion",
            ChangeKind::Deletion => "text:deletion",
            ChangeKind::FormatChange => "text:format-change",
        }
    }

    pub fn from_element(name: &str) -> Option<Self> {
        match name {
            "text:insertion" => Some(ChangeKind::Insertion),
            "text:deletion" => Some(ChangeKind::Deletion),
            "text:format-change" => Some(ChangeKind::FormatChange),
            _ => None,
        }
    }
}

/// `text:changed-region` with its single change element folded in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangedRegion {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub change: Change,
    /// Anything else inside the region (LibreOffice extensions, for example).
    pub extra: Vec<Slot>,
}

impl ChangedRegion {
    /// The ID that `text:change*` marks in the flow refer to.
    pub fn change_id(&self) -> Option<&str> {
        self.attrs
            .get("text:id")
            .or_else(|| self.attrs.get("xml:id"))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub meta: NodeMeta,
    pub kind: ChangeKind,
    pub attrs: Attrs,
    pub info: ChangeInfo,
    /// For deletions: the deleted content, kept as real blocks so its history survives.
    pub blocks: Vec<Block>,
}

/// `office:change-info`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangeInfo {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub author: Option<String>,
    pub date: Option<String>,
    /// The change comment paragraphs and anything unknown, in order.
    pub rest: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Inline {
    Text(Text),
    /// `text:s`, `text:tab`, `text:line-break`, `text:soft-page-break`.
    Control(Control),
    /// `text:span`.
    Span(Span),
    /// `text:a`.
    Link(Span),
    Field(Field),
    Bookmark(Mark),
    ChangeMark(Mark),
    Annotation(Annotation),
    /// `text:note`: a footnote or endnote.
    Note(Note),
    /// `office:annotation-end`.
    AnnotationEnd(Mark),
    Frame(Frame),
    Opaque(Slot),
}

impl Inline {
    pub fn push_plain_text(&self, s: &mut String) {
        match self {
            Inline::Text(t) => s.push_str(&t.text),
            Inline::Control(c) => match c.kind {
                ControlKind::Space => {
                    for _ in 0..c.count() {
                        s.push(' ')
                    }
                }
                ControlKind::Tab => s.push('\t'),
                ControlKind::LineBreak => s.push('\n'),
                ControlKind::SoftPageBreak => {}
            },
            Inline::Span(sp) | Inline::Link(sp) => {
                for i in &sp.content {
                    i.push_plain_text(s)
                }
            }
            Inline::Field(f) => {
                for i in &f.display {
                    i.push_plain_text(s)
                }
            }
            _ => {}
        }
    }
}

/// Character data. `origin` lets an unchanged run inside a regenerated
/// paragraph keep its exact source spelling (entity choices and all).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub origin: Option<crate::node::Origin>,
    pub text: String,
}

impl Text {
    pub fn new(text: impl Into<String>) -> Self {
        Text {
            origin: None,
            text: text.into(),
        }
    }
}

/// Split text into pieces an editor can type into (`false`) and pieces it
/// carries whole (`true`): a run of white space that holds a line break
/// (the indentation of pretty-printed XML, which ODF collapses), or an
/// object replacement character (U+FFFC). The CRDT keeps the second kind
/// as inline objects, since a line break there marks a paragraph; layout
/// shows them as ODF does. Both use this one rule, so their positions agree.
pub fn text_pieces(s: &str) -> Vec<(&str, bool)> {
    let ws = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let mut out: Vec<(&str, bool)> = Vec::new();
    let mut start = 0;
    let mut iter = s.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        let piece = if c == '\u{FFFC}' {
            Some((i, i + c.len_utf8()))
        } else if ws(c) {
            // The whole white-space run; an object only if it has a break.
            let mut end = i + c.len_utf8();
            let mut brk = c == '\n';
            while let Some(&(j, d)) = iter.peek() {
                if !ws(d) {
                    break;
                }
                brk |= d == '\n';
                end = j + d.len_utf8();
                iter.next();
            }
            brk.then_some((i, end))
        } else {
            None
        };
        if let Some((a, b)) = piece {
            if start < a {
                out.push((&s[start..a], false));
            }
            out.push((&s[a..b], true));
            start = b;
        }
    }
    if start < s.len() {
        out.push((&s[start..], false));
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlKind {
    Space,
    Tab,
    LineBreak,
    SoftPageBreak,
}

impl ControlKind {
    pub fn element(self) -> &'static str {
        match self {
            ControlKind::Space => "text:s",
            ControlKind::Tab => "text:tab",
            ControlKind::LineBreak => "text:line-break",
            ControlKind::SoftPageBreak => "text:soft-page-break",
        }
    }

    pub fn from_element(name: &str) -> Option<Self> {
        match name {
            "text:s" => Some(ControlKind::Space),
            "text:tab" => Some(ControlKind::Tab),
            "text:line-break" => Some(ControlKind::LineBreak),
            "text:soft-page-break" => Some(ControlKind::SoftPageBreak),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub meta: NodeMeta,
    pub kind: ControlKind,
    pub attrs: Attrs,
}

impl Control {
    /// How many times the control stands, at most [`MAX_CONTROL_COUNT`].
    pub fn count(&self) -> usize {
        self.attrs
            .get("text:c")
            .and_then(|v| v.parse::<usize>().ok())
            .map_or(1, |n| n.min(MAX_CONTROL_COUNT))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub content: Vec<Inline>,
}

impl Span {
    pub fn style_name(&self) -> Option<&str> {
        self.attrs.get("text:style-name")
    }

    pub fn href(&self) -> Option<&str> {
        self.attrs.get("xlink:href")
    }
}

/// What a field computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldKind {
    PageNumber,
    PageCount,
    Date,
    Time,
    /// Caption numbering (`text:sequence`).
    Sequence,
    /// Cross-references (`text:bookmark-ref`, `text:reference-ref`, `text:sequence-ref`, `text:note-ref`).
    Reference,
    Chapter,
    DocumentInfo,
    Variable,
    Other,
}

/// A computed inline. The model's truth is what it points at and how it is
/// formatted (`target` + `format`). `display` is the rendered text the source
/// file cached; it is kept only so an untouched file round-trips, and is
/// recomputed by the layout engine, never trusted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub meta: NodeMeta,
    pub name: String,
    pub kind: FieldKind,
    pub attrs: Attrs,
    pub display: Vec<Inline>,
}

impl Field {
    pub fn kind_of(name: &str) -> Option<FieldKind> {
        use FieldKind::*;
        Some(match name {
            "text:page-number" => PageNumber,
            "text:page-count" => PageCount,
            "text:date" => Date,
            "text:time" => Time,
            "text:sequence" => Sequence,
            "text:bookmark-ref" | "text:reference-ref" | "text:sequence-ref" | "text:note-ref" => {
                Reference
            }
            "text:chapter" => Chapter,
            "text:title"
            | "text:subject"
            | "text:author-name"
            | "text:creator"
            | "text:file-name"
            | "text:word-count"
            | "text:character-count"
            | "text:paragraph-count"
            | "text:description"
            | "text:keywords"
            | "text:creation-date"
            | "text:modification-date"
            | "text:initial-creator" => DocumentInfo,
            "text:variable-get"
            | "text:variable-set"
            | "text:user-field-get"
            | "text:user-defined"
            | "text:sequence-get"
            | "text:expression" => Variable,
            "text:placeholder"
            | "text:conditional-text"
            | "text:hidden-text"
            | "text:template-name"
            | "text:sender-firstname"
            | "text:page-variable-get" => Other,
            _ => return None,
        })
    }

    /// What the field points at, if anything: a bookmark name, a reference
    /// mark name or a sequence name.
    pub fn target(&self) -> Option<&str> {
        self.attrs
            .get("text:ref-name")
            .or_else(|| self.attrs.get("text:name"))
    }

    /// How the field formats its value.
    pub fn format(&self) -> Option<&str> {
        self.attrs
            .get("text:reference-format")
            .or_else(|| self.attrs.get("style:num-format"))
            .or_else(|| self.attrs.get("style:data-style-name"))
            .or_else(|| self.attrs.get("text:display"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkKind {
    Point,
    Start,
    End,
}

/// A zero-width marker: bookmark, change mark or annotation end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub meta: NodeMeta,
    pub name: String,
    pub kind: MarkKind,
    pub attrs: Attrs,
}

impl Mark {
    pub fn mark_name(&self) -> Option<&str> {
        self.attrs
            .get("text:name")
            .or_else(|| self.attrs.get("office:name"))
            .or_else(|| self.attrs.get("text:change-id"))
    }
}

/// `office:annotation`: a comment. `author`/`date`/`initials` are the
/// `dc:creator`, `dc:date` and `meta:creator-initials` children.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub author: Option<String>,
    pub date: Option<String>,
    pub initials: Option<String>,
    pub body: Vec<Block>,
}

impl Annotation {
    pub fn name(&self) -> Option<&str> {
        self.attrs.get("office:name")
    }
}

/// `text:note`: a footnote or endnote. `citation` is the stored label
/// (`text:note-citation`, "1", "vi", "*"); `body` the note's blocks
/// (`text:note-body`), laid out at the foot of the page or the end of the
/// document. A note with anything else inside it (or children out of
/// order) stays an opaque slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub meta: NodeMeta,
    /// `text:id` and `text:note-class`.
    pub attrs: Attrs,
    pub citation: Leaf,
    pub body: NoteBody,
}

/// `text:note-body`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteBody {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub blocks: Vec<Block>,
}

impl Note {
    /// `text:note-class`: footnote (the default) or endnote.
    pub fn class(&self) -> NoteClass {
        match self.attrs.get("text:note-class") {
            Some("endnote") => NoteClass::Endnote,
            _ => NoteClass::Footnote,
        }
    }

    pub fn id(&self) -> Option<&str> {
        self.attrs.get("text:id")
    }

    /// A new, empty note of `class`, cited as `citation`, whose body is one
    /// paragraph in paragraph style `style` (if the document has one).
    pub fn new(class: NoteClass, id: &str, citation: &str, style: Option<&str>) -> Note {
        let mut p_attrs = Attrs::default();
        if let Some(s) = style {
            p_attrs.set("text:style-name", s);
        }
        Note {
            meta: NodeMeta::new(),
            attrs: Attrs::from([("text:id", id), ("text:note-class", class.name())]),
            citation: Leaf {
                meta: NodeMeta::new(),
                attrs: Attrs::default(),
                text: citation.to_owned(),
            },
            body: NoteBody {
                meta: NodeMeta::new(),
                attrs: Attrs::default(),
                blocks: vec![Block::Paragraph(Paragraph {
                    meta: NodeMeta::new(),
                    heading: false,
                    attrs: p_attrs,
                    content: Vec::new(),
                })],
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteClass {
    Footnote,
    Endnote,
}

impl NoteClass {
    pub fn name(self) -> &'static str {
        match self {
            NoteClass::Footnote => "footnote",
            NoteClass::Endnote => "endnote",
        }
    }
}

/// `draw:frame`: a figure. Anchoring stays as ODF writes it for now; float
/// rules ("top, bottom, here") are a later layer over this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub children: Vec<FrameChild>,
}

impl Inline {
    /// Whether the inline holds a frame, however deep (a span, a link).
    pub fn holds_frame(&self) -> bool {
        match self {
            Inline::Frame(_) => true,
            Inline::Span(s) | Inline::Link(s) => s.content.iter().any(Inline::holds_frame),
            _ => false,
        }
    }
}

impl Frame {
    /// The frame's text box, if it is a plain one whose text skriv edits: no
    /// picture beside it, and its text is paragraphs only (at least one),
    /// none holding a frame of its own, except for a caption's picture (see
    /// [`Frame::caption_slot`]: LibreOffice's "Insert Caption" puts the
    /// picture in the first paragraph, as a character). The text of such a
    /// box lives in the document store like a note's body (see
    /// `skriv_crdt::codec`).
    pub fn live_box(&self) -> Option<&TextBox> {
        if self
            .children
            .iter()
            .any(|c| matches!(c, FrameChild::Image(_)))
        {
            return None;
        }
        let tb = self.children.iter().find_map(|c| match c {
            FrameChild::TextBox(tb) => Some(tb),
            _ => None,
        })?;
        let mut pictures = 0;
        let ok = !tb.blocks.is_empty()
            && tb.blocks.iter().all(|b| match b {
                Block::Paragraph(p) => {
                    let top = p
                        .content
                        .iter()
                        .filter(|i| matches!(i, Inline::Frame(_)))
                        .count();
                    let nested = p.content.iter().filter(|i| i.holds_frame()).count();
                    if top == 0 && nested == 0 {
                        return true;
                    }
                    pictures += 1;
                    top == 1 && nested == 1 && Self::caption_slot(p).is_some()
                }
                _ => false,
            })
            && pictures <= 1;
        ok.then_some(tb)
    }

    /// Where a caption's picture stands in `p`: the index of the one frame
    /// of its content when that is a picture anchored as a character and is
    /// the first inline (the caption is below it) or the last (above).
    pub fn caption_slot(p: &Paragraph) -> Option<usize> {
        let i = p
            .content
            .iter()
            .position(|i| matches!(i, Inline::Frame(_)))?;
        let Inline::Frame(f) = &p.content[i] else {
            return None;
        };
        let pic = f.children.iter().any(|c| matches!(c, FrameChild::Image(_)))
            && !f
                .children
                .iter()
                .any(|c| matches!(c, FrameChild::TextBox(_)))
            && f.anchor() == Some("as-char");
        (pic && (i == 0 || i + 1 == p.content.len())).then_some(i)
    }

    /// The picture of a captioned picture frame (the frame is a text box
    /// holding it and the caption), and whether the caption stands above it.
    pub fn caption_inner(&self) -> Option<(&Frame, bool)> {
        let tb = self.live_box().or_else(|| self.stripped_box())?;
        tb.blocks.iter().find_map(|b| {
            let Block::Paragraph(p) = b else { return None };
            let i = Self::caption_slot(p)?;
            let Inline::Frame(f) = &p.content[i] else {
                return None;
            };
            let above = match p.attrs.get("skriv:stub") {
                Some(v) => v == "above",
                None => i != 0,
            };
            Some((f, above))
        })
    }

    /// The picture frame of a captioned frame in its stored form (the stub
    /// paragraph of `skriv_crdt::codec`), to change it.
    pub fn caption_stub_mut(&mut self) -> Option<&mut Frame> {
        for c in &mut self.children {
            if let FrameChild::TextBox(tb) = c
                && let [Block::Paragraph(p)] = tb.blocks.as_mut_slice()
                && p.attrs.get("skriv:stub").is_some()
                && let Some(Inline::Frame(f)) = p.content.first_mut()
            {
                return Some(f);
            }
        }
        None
    }

    /// The text box of a frame whose paragraphs were taken out into the
    /// document store (its `blocks` are empty in the stored form; a
    /// caption's picture stays in a stub paragraph of its own).
    pub fn stripped_box(&self) -> Option<&TextBox> {
        if self
            .children
            .iter()
            .any(|c| matches!(c, FrameChild::Image(_)))
        {
            return None;
        }
        self.children.iter().find_map(|c| match c {
            FrameChild::TextBox(tb)
                if tb.blocks.is_empty()
                    || matches!(tb.blocks.as_slice(),
                        [Block::Paragraph(p)] if p.attrs.get("skriv:stub").is_some()) =>
            {
                Some(tb)
            }
            _ => None,
        })
    }

    pub fn anchor(&self) -> Option<&str> {
        self.attrs.get("text:anchor-type")
    }

    pub fn size(&self) -> (Option<&str>, Option<&str>) {
        (self.attrs.get("svg:width"), self.attrs.get("svg:height"))
    }

    /// The alternative text: the frame's first `svg:title` or `svg:desc`
    /// (LibreOffice writes the title first). A picture put in by skriv
    /// has only a `svg:desc`, which is what LibreOffice calls "Alternative
    /// text".
    pub fn alt_text(&self) -> Option<&str> {
        self.children.iter().find_map(|c| match c {
            FrameChild::Title(t) | FrameChild::Desc(t) => Some(t.text.as_str()),
            _ => None,
        })
    }

    /// Set the alternative text: the node [`Frame::alt_text`] reads is
    /// replaced, or an `svg:desc` is made if the frame has none; empty
    /// text takes both the title and the description away.
    pub fn set_alt_text(&mut self, text: &str) {
        if text.is_empty() {
            self.children
                .retain(|c| !matches!(c, FrameChild::Desc(_) | FrameChild::Title(_)));
            return;
        }
        for c in &mut self.children {
            if let FrameChild::Title(l) | FrameChild::Desc(l) = c {
                l.text = text.to_owned();
                l.meta.dirty = true;
                return;
            }
        }
        // After the picture, where LibreOffice writes it.
        let at = self
            .children
            .iter()
            .rposition(|c| matches!(c, FrameChild::Image(_)))
            .map_or(self.children.len(), |i| i + 1);
        self.children.insert(
            at,
            FrameChild::Desc(Leaf {
                meta: NodeMeta::new(),
                attrs: Attrs::default(),
                text: text.to_owned(),
            }),
        );
    }

    /// A picture in the package at `href` (`Pictures/<hash>.png`; the
    /// manifest gives its media type), anchored like a character, `w` by
    /// `h` points.
    /// The form LibreOffice writes for a picture inserted in a line.
    pub fn picture(name: &str, href: &str, w: f32, h: f32) -> Frame {
        let cm = |pt: f32| format!("{:.3}cm", f64::from(pt) / 72.0 * 2.54);
        let mut attrs = Attrs::default();
        attrs.set("draw:name", name);
        attrs.set("text:anchor-type", "as-char");
        attrs.set("svg:width", cm(w));
        attrs.set("svg:height", cm(h));
        attrs.set("draw:z-index", "0");
        let mut img = Attrs::default();
        img.set("xlink:href", href);
        img.set("xlink:type", "simple");
        img.set("xlink:show", "embed");
        img.set("xlink:actuate", "onLoad");
        Frame {
            meta: NodeMeta::new(),
            attrs,
            children: vec![FrameChild::Image(Image {
                meta: NodeMeta::new(),
                attrs: img,
                children: Vec::new(),
            })],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FrameChild {
    Image(Image),
    TextBox(TextBox),
    Title(Leaf),
    Desc(Leaf),
    Opaque(Slot),
}

/// `draw:image`. Embedded binary data and alternates stay as slots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Image {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub children: Vec<Slot>,
}

impl Image {
    pub fn href(&self) -> Option<&str> {
        self.attrs.get("xlink:href")
    }
}

/// `draw:text-box`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextBox {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub blocks: Vec<Block>,
}

/// An element that holds only text (`svg:title`, `svg:desc`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Leaf {
    pub meta: NodeMeta,
    pub attrs: Attrs,
    pub text: String,
}

/// Helper for code that needs the ID of whatever block it is holding.
impl Block {
    pub fn id(&self) -> Option<&NodeId> {
        match self {
            Block::Paragraph(p) => Some(&p.meta.id),
            Block::List(l) => Some(&l.meta.id),
            Block::Table(t) => Some(&t.meta.id),
            Block::Section(s) => Some(&s.meta.id),
            Block::TrackedChanges(t) => Some(&t.meta.id),
            Block::Opaque(_) => None,
        }
    }
}
