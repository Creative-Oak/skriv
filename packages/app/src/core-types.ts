// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Pure TypeScript types for what skriv's core (`@skriv/core`) returns and
// accepts. Re-exported from `core.ts` so callers keep importing from one place.

/**
 * A run on a line: x, width, text, start offset, font, size, bold, italic,
 * the width added to each space (justified lines), all in points, then
 * underline, the colour (`#rrggbb`, null: automatic), strikethrough and the
 * background colour (`#rrggbb`, null: none), and how far the run is raised
 * (negative: lowered, in points; its size is already the smaller one).
 */
export type Run = [
  number,
  number,
  string,
  number,
  string,
  number,
  boolean,
  boolean,
  number,
  boolean,
  string | null,
  boolean,
  string | null,
  number,
  /** A tab with a leader: the character that fills it (`.`, `-` or `_`). */
  (string | null)?,
]

export interface Line {
  id: string
  p: number
  y: number
  h: number
  b: number
  s: number
  e: number
  hy: boolean
  x0: number
  runs: Run[]
}

/**
 * A picture on a page: in points from the page's top-left, anchored in
 * a paragraph (`id`) as a character in a line (`char`), at the paragraph
 * (`para`) or on the page (`page`).
 */
export interface PageImage {
  id: string
  /** Which of its paragraph's pictures this is (what the picture calls take). */
  o: number
  /** Where it sits in the paragraph's text; an `as-char` picture is the character there. */
  t: number
  p: number
  a: 'char' | 'para' | 'page'
  x: number
  y: number
  w: number
  h: number
  href: string
  alt: string
  /** Its anchor is a character of the text, shown as a chip (a float or a wrapped picture). */
  c?: boolean
  /** Drawn over the text ("Foran tekst"). */
  f?: boolean
  /** Turned this many degrees clockwise: x, y, w, h are the box of the turned picture. */
  r?: number
  /** The picture's own size when turned (it is drawn at the centre of the box). */
  pw?: number
  ph?: number
  /** What is cut off, as fractions of the picture: top, right, bottom, left. */
  cl?: Crop
  /** A text box or a shape: its kind, fill, outline colour and width, padding. */
  bx?: {
    k: 'rect' | 'round' | 'ellipse' | 'line' | 'line-up' | 'ph'
    f: string | null
    s: string | null
    w: number
    pad: [number, number, number, number]
    /** A live text box: its text is edited in place (its paragraphs are in the flat index). */
    l?: boolean
    /** A captioned picture: the picture is the top `h` points of the frame (the foot when `above`). */
    pic?: { h: number; above: boolean }
  }
  /** The lines of a text box's text, from its top left corner. */
  in?: Line[]
  /** Visual frame style preset (`"shadow"`, `"elevated"`, `"rounded"`, `"card"`, `"frame"`). */
  st?: string
}

/** A target of a cross-reference, as the picker lists it. */
export interface XrefTarget {
  key: string
  group: 'figures' | 'tables' | 'headings' | 'notes'
  /** "Figur 3" for a caption, the heading's number, the note's number. */
  label: string
  number: string
  text: string
  level: number
}

/** How a reference shows its target (the core's names). */
export type XrefFormat = 'category-and-value' | 'value' | 'page' | 'direction' | 'text' | 'number'

/** What is cut off a picture's edges: top, right, bottom, left, as fractions. */
export type Crop = [number, number, number, number]

/** How a picture is placed: the menu's choices (the core's names). */
export type PictureMode = 'inline' | 'ht' | 'hb' | 'square' | 'topbottom' | 'behind' | 'front'
export type PictureAnchor = 'char' | 'para' | 'page'
export interface PicturePlacement {
  mode: PictureMode
  anchor: string
}

/** A picture on the clipboard: its frame and bytes (base64), as the core gives them. */
export interface ClipPicture {
  frame: string
  bytes: string
  label: string
  mime: string
  /** A text box: its paragraphs' text, and the box it was copied from. */
  texts?: string[]
  src?: string
}

/** A border of a table cell: width in points, `#rrggbb`, ODF's line style. */
export interface Border {
  width: number
  color: string
  style: string
}

/** A table cell (or part of one) on a page, in page points. */
export interface CellBox {
  x: number
  y: number
  w: number
  h: number
  top: Border | null
  bottom: Border | null
  left: Border | null
  right: Border | null
  background: string | null
}

/** Summary of the table and active cell at the caret. */
export interface TableInfo {
  row: number
  col: number
  rows: number
  cols: number
  header_rows: number
  col_widths: number[]
  cell_bg: string | null
  cell_border: 'none' | 'thin' | 'medium' | 'bottom'
  colspan: number
  rowspan: number
  can_merge_right: boolean
  can_merge_down: boolean
  can_split: boolean
}

/**
 * A page's header and footer, placed (page furniture, not body text): lines
 * as for the body, with `p` of -1, pictures and table cells in page points.
 */
export interface Furniture {
  lines: Line[]
  images: PageImage[]
  cells: CellBox[]
  /** Notes only: the short rule above the first footnote, in points. */
  rule?: { x: number; y: number; w: number; h: number } | null
}

/** A header or footer paragraph on a page: `[page, id, text]` (`hf:h…` header, `hf:f…` footer). */
export type FurnitureText = [number, string, string]

/** One page style's page setup, in centimetres (see `skriv_editor::PageSetup`). */
export interface PageSetup {
  style: string
  name: string
  whole: boolean
  width: number
  height: number
  landscape: boolean
  top: number
  bottom: number
  left: number
  right: number
  header: boolean
  footer: boolean
  first_different: boolean
  locked: boolean
}

/** Page-number settings for one page style (see `skriv_editor::PageNumberSettings`). */
export interface PageNumberSettings {
  style: string
  enabled: boolean
  position: 'footer' | 'header'
  align: 'left' | 'center' | 'right'
  template: 'plain' | 'page' | 'of' | 'slash'
  format: '1' | 'i' | 'I' | 'a' | 'A'
  start: number
  hide_first: boolean
  font: string
  size: number | null
  color: string
  bold: boolean
  italic: boolean
  locked: boolean
}

/** Configuration for a table of contents (see `skriv_editor::TocSettings`). */
export interface TocSettings {
  title: string
  levels: number
  show_pages: boolean
  leader: 'dotted' | 'dashed' | 'solid' | 'none'
  font: string
  title_size: number | null
  entry_size: number | null
  color: string
  title_color: string
  bold_top_level: boolean
  spacing: 'compact' | 'normal' | 'relaxed'
}

export interface ParaInfo {
  id: string
  flat: number
  h: number
  label: string | null
  indent: number
  /** Held as an opaque block by the document store: not editable yet. */
  locked: boolean
  /** Not shown (hidden text): no lines in the layout; the caret steps over it. */
  hidden: boolean
}

/**
 * A paragraph of a footnote or endnote. Note paragraphs are numbered after
 * the body's (`flat` ≥ the body's paragraph count); `note` is the flat index
 * of the paragraph citing the note, the note's index among that paragraph's
 * notes, and this paragraph's index in the note.
 */
export interface NotePara {
  id: string
  flat: number
  note: [number, number, number]
  /** The stored citation ("1", "iv"). */
  label: string
  /** Where the citation is in the citing paragraph's text (characters). */
  at: number
  endnote: boolean
  locked: boolean
}

export type BlockInfo =
  | ({ t: 'p' } & ParaInfo)
  | {
      t: 'table'
      id: string
      cols: number[]
      rows: { span: number; paras: ParaInfo[] }[][]
    }

export interface PageSpec {
  width: number
  height: number
  top: number
  bottom: number
  left: number
  right: number
}

export interface Heading {
  flat: number
  id: string
  level: number
  label: string | null
  text: string
  page: number | null
}

export interface Omissions {
  images: number
  frames: number
  comments: number
  tracked_changes: boolean
  footnotes: number
  columns: number
  other: Record<string, number>
}

export interface Summary {
  title: string | null
  pages: number
  paragraphs: number
  words: number
  locked: number
  omitted: Omissions
}

/** A caret: flat paragraph index and character offset. */
export type Pos = [number, number]

/** A paragraph's style and the direct formatting on top of it. */
export interface ParaStyle {
  name: string | null
  display: string
  /** Properties set directly (`font-weight`), not by the style. */
  direct: string[]
}

export interface StyleInfo {
  name: string
  display: string
  level: number | null
}

/** Formatting chosen at a caret, for what is typed next. */
export interface Pending {
  bold?: boolean
  italic?: boolean
  underline?: boolean
  /** Points; null: no direct size. */
  size?: number | null
  /** `#rrggbb`; null: automatic. */
  color?: string | null
  strike?: boolean
  superscript?: boolean
  subscript?: boolean
  /** `#rrggbb`; null: no background. */
  background?: string | null
  /** A font's name; null: the style's font. */
  font?: string | null
}

/** The formatting at a caret or over a selection. */
export interface CharValues {
  bold: boolean
  italic: boolean
  underline: boolean
  /** Points; null where the selection has several sizes. */
  size: number | null
  mixed_size: boolean
  /** Set directly, not just by the style. */
  direct_size: boolean
  /** `#rrggbb`; null is automatic (or several: see `mixed_color`). */
  color: string | null
  mixed_color: boolean
  direct_color: boolean
  strike: boolean
  superscript: boolean
  subscript: boolean
  /** `#rrggbb`; null is none (or several: see `mixed_background`). */
  background: string | null
  mixed_background: boolean
  direct_background: boolean
  /** The family drawn; null where the selection has several. */
  font: string | null
  mixed_font: boolean
  direct_font: boolean
  align: 'start' | 'center' | 'end' | 'justify' | null
}

export type Align = 'start' | 'center' | 'end' | 'justify'

/** Line spacing: `percent` (100 is single), or `exact` / `atleast` in points. */
export interface LineSpec {
  kind: 'percent' | 'exact' | 'atleast'
  value: number
}

export type TabKind = 'left' | 'center' | 'right' | 'decimal'

/** A paragraph's layout as the paragraph dialog shows it (lengths in cm). */
export interface ParaValues {
  line_kind: LineSpec['kind']
  line_value: number
  left: number
  right: number
  first: number
  before: number
  after: number
  tabs: { pos: number; kind: TabKind }[]
  keep_next: boolean
  keep_together: boolean
  page_break: boolean
  list: boolean
}

/**
 * A change to paragraph layout: what is left out stays, `null` goes back to
 * the style's value. Lengths in cm.
 */
export interface ParaChange {
  left?: number | null
  right?: number | null
  first?: number | null
  before?: number | null
  after?: number | null
  line?: LineSpec | null
  keep_next?: boolean | null
  keep_together?: boolean | null
  page_break?: boolean | null
  /** Every tab stop the paragraphs get (none: no tab stops). */
  tabs?: { pos: number; kind: TabKind }[] | null
}

/** What is chosen for text: `da`, `en`, `zxx` (no proofing) or `auto` (take the direct language off). */
export type LangChoice = 'da' | 'en' | 'zxx' | 'auto'

/** The language at a caret or over a selection. */
export interface LangValue {
  /** `da`, `en`, `zxx`, another language's code, or null: not set (Danish and English are proofed together). */
  lang: string | null
  mixed: boolean
  /** Set on the text or paragraph itself, not by a style. */
  direct: boolean
}

export interface Outcome {
  ok: boolean
  error?: string
  pages: number
  dirty: number[]
  structural: boolean
  caret: Pos
}

/** The link at a caret: its address and text, and where it sits in the paragraph (characters). */
export interface LinkInfo {
  href: string
  text: string
  from: number
  to: number
  /** A `#bookmark` of the document. */
  internal: boolean
  /** May be opened in a new tab: http, https or mailto. */
  safe: boolean
}

/** One of the date and time formats of Indsæt › Dato og klokkeslæt, shown as the clock has it. */
export interface DateFormat {
  id: string
  kind: 'date' | 'time'
  sample: string
}

export type LinkCheck = { href: string } | { error: 'empty' | 'space' | 'scheme' }

/** What replacing many ranges did: the outcome, and how many were replaced and left alone. */
export interface ReplaceOutcome extends Outcome {
  replaced: number
  skipped: number
}

/** Rust wire format for applying a company document master. */
export interface DocumentMasterSpec {
  font: string
  heading_color: string
  logo_place: 'footer' | 'header' | 'none'
  footer_text: string
  page_numbers: 'none' | 'plain' | 'page' | 'of' | 'slash'
  different_first_page: boolean
  toc_preset: 'modern' | 'classic' | 'compact' | 'minimal'
  toc_color: string
}

/** Host-provided Company Document Master configuration. */
export interface DocumentMasterConfig {
  name?: string
  font?: 'Carlito' | 'Liberation Sans' | 'Caladea' | 'Liberation Serif' | string
  headingColor?: string
  logoPlace?: 'footer' | 'header' | 'none'
  logoUrl?: string | null
  logoBytes?: Uint8Array | null
  footerText?: string
  pageNumbers?: 'none' | 'plain' | 'page' | 'of' | 'slash'
  differentFirstPage?: boolean
  tocPreset?: 'modern' | 'classic' | 'compact' | 'minimal'
  tocColor?: string
  autoApply?: boolean
}
