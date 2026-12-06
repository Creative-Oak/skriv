// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// skriv's core (Rust → wasm, `@skriv/core`) and a cache of what the view
// reads from it: the block structure, each page's lines and the outline.
// Edits go to the core; their outcome says which pages to read again.
// From Spike 2's view B (`prototypes/view/web/src/shared/engine.ts`).

import * as module from '@skriv/core'
import init, { Session, set_clock } from '@skriv/core'
import type { Block } from './clipboard'
import { Guard, guarded } from './crash'
import { configureDocx, docxToOdt, isDocx, loadDocx } from './docx'
import { setPages } from './geometry'

/** Types a picture's object URL may have (see `Doc.imageUrl`). */
const IMAGE_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/webp',
  'image/bmp',
  'image/svg+xml',
])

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

/** What the core says about an address someone typed: the one to store, or why not. */
/** One of the date and time formats of Indsæt › Dato og klokkeslæt, shown as the clock has it. */
export interface DateFormat {
  id: string
  kind: 'date' | 'time'
  sample: string
}

/**
 * Tell the core the time automatic date and time fields show (the local
 * time). Called before a document is opened and before it is printed.
 */
export function setClock(d: Date = new Date()): void {
  set_clock(
    d.getFullYear(),
    d.getMonth() + 1,
    d.getDate(),
    d.getHours(),
    d.getMinutes(),
    d.getSeconds(),
  )
}

export type LinkCheck = { href: string } | { error: 'empty' | 'space' | 'scheme' }

/** What replacing many ranges did: the outcome, and how many were replaced and left alone. */
export interface ReplaceOutcome extends Outcome {
  replaced: number
  skipped: number
}

/** The layout fonts: the files the engine lays out with, drawn by the browser too. */
const FONTS: [file: string, family: string, weight: string, style: string][] = [
  ['LiberationSerif-Regular.ttf', 'Liberation Serif', 'normal', 'normal'],
  ['LiberationSerif-Bold.ttf', 'Liberation Serif', 'bold', 'normal'],
  ['LiberationSerif-Italic.ttf', 'Liberation Serif', 'normal', 'italic'],
  ['LiberationSerif-BoldItalic.ttf', 'Liberation Serif', 'bold', 'italic'],
  ['LiberationSans-Regular.ttf', 'Liberation Sans', 'normal', 'normal'],
  ['LiberationSans-Bold.ttf', 'Liberation Sans', 'bold', 'normal'],
  ['LiberationSans-Italic.ttf', 'Liberation Sans', 'normal', 'italic'],
  ['LiberationSans-BoldItalic.ttf', 'Liberation Sans', 'bold', 'italic'],
]

/**
 * The layout fonts, fetched on demand: the document says which faces its
 * text uses (`Session.begin`), those come first and the page is drawn
 * with them; the rest follow in the background (`startBackground`).
 * Each file is fetched once and its bytes go to the engine and to the
 * browser (`document.fonts`), so what is drawn is what was measured.
 */
export class Fonts {
  private done = new Set<string>()
  private inflight = new Map<string, Promise<void>>()
  private started = false
  private release!: () => void
  /** Settles when the background fetch is over (the proofing worker waits for it). */
  readonly background = new Promise<void>((r) => {
    this.release = r
  })
  /** The document was laid out again because a face it needed arrived late. */
  onRelayout: () => void = () => {}

  /** The faces this instance put in the page, taken out again by `dispose`. */
  private faces: FontFace[] = []
  private disposed = false

  /** `base`: the URL the `fonts/` folder is under (ends with a slash). */
  constructor(
    private readonly session: Session,
    private readonly base: string,
  ) {}

  /** Take the faces out of the page: they were added to `document.fonts`, which is the host's too. */
  dispose(): void {
    this.disposed = true
    for (const f of this.faces) document.fonts.delete(f)
    this.faces = []
  }

  /** Every face is in. */
  get complete(): boolean {
    return this.done.size === FONTS.length
  }

  /** Fetch these face files (by the core's names) into the engine and the browser. */
  load(files: string[]): Promise<void> {
    return Promise.all(files.map((f) => this.one(f))).then(() => {})
  }

  private one(file: string): Promise<void> {
    if (this.done.has(file)) return Promise.resolve()
    let p = this.inflight.get(file)
    if (!p) {
      const face = FONTS.find((f) => f[0] === file)
      if (!face) return Promise.reject(new Error(`unknown font ${file}`))
      p = (async () => {
        const r = await fetch(`${this.base}fonts/${file}`)
        if (!r.ok) throw new Error(`font ${file}: ${r.status}`)
        const buf = await r.arrayBuffer()
        // Destroyed while it was coming: the session is gone with it.
        if (this.disposed) return
        if (this.session.add_face(file, new Uint8Array(buf))) this.onRelayout()
        const f = new FontFace(face[1], buf, { weight: face[2], style: face[3] })
        const loaded = await f.load()
        if (this.disposed) return
        document.fonts.add(loaded)
        this.faces.push(loaded)
        this.done.add(file)
      })()
      // A failed fetch can be tried again.
      p.catch(() => this.inflight.delete(file))
      this.inflight.set(file, p)
    }
    return p
  }

  /** Every face not here yet. */
  rest(): Promise<void> {
    return this.load(FONTS.map((f) => f[0]))
  }

  /**
   * After the first page is drawn (two frames, or a second): fetch the
   * other faces. Edits that could need one wait for `rest()`.
   */
  startBackground(): void {
    if (this.started) return
    this.started = true
    let go = () => {
      go = () => {}
      this.rest()
        .catch(() => {})
        .finally(this.release)
    }
    const once = () => go()
    requestAnimationFrame(() => requestAnimationFrame(once))
    setTimeout(once, 1000)
  }
}

/** The core: the session and its fonts. */
export interface Core {
  /** The session, watched: a trap in it marks the core dead (see `crash.ts`) and later calls are refused. */
  session: Session
  /** Whether the core has trapped, and who to tell when it does. */
  guard: Guard
  fonts: Fonts
  /** Free the session's memory and take the faces out of the page. The core is not used after this. */
  dispose(): void
}

/**
 * Start the core (the wasm; the fonts come with the first document).
 * `assets`: the URL of the folder holding `fonts/` (ends with a slash);
 * `wasm`: the core's wasm, where the bundler didn't put it beside the code;
 * `docxWasm`: the same for the Word module, which is loaded when a DOCX is opened or written.
 */
export async function start(
  assets: string,
  wasm?: string | URL,
  docxWasm?: string | URL,
): Promise<Core> {
  configureDocx(docxWasm)
  await (wasm ? init({ module_or_path: wasm }) : init())
  // Newer builds record the message of the last Rust panic.
  const lastPanic = (module as { last_panic?: () => string | undefined }).last_panic
  const guard = new Guard(typeof lastPanic === 'function' ? () => lastPanic() : undefined)
  const session = guarded(new Session(), guard)
  const fonts = new Fonts(session, assets)
  return {
    session,
    guard,
    fonts,
    dispose() {
      fonts.dispose()
      session.free()
    },
  }
}

/** The open still running, per core (see `Doc.open`). */
const opening = new WeakMap<Core, Promise<void>>()

/** An open document: what the view reads, kept in step with each edit. */
export class Doc {
  summary: Summary
  readonly spec: PageSpec
  structure: BlockInfo[] = []
  outline: Heading[] = []
  /** Lines per page. */
  pages: Line[][] = []
  /** Pictures per page. */
  images: PageImage[][] = []
  /** Pages each paragraph (by ID) has pictures on. */
  imagePages = new Map<string, Set<number>>()
  /** Counts up when the pictures fixed to pages change (the view redraws them). */
  pageImages = 0
  private urls = new Map<string, string | null>()
  /** What reading the Word document left out or changed, in the importer's words (empty for ODT). */
  importNotes: string[] = []
  /** Every page's size in points (pages differ with page styles). */
  sizes: [number, number][] = []
  /** Counts up when pages that were there change size or position. */
  sizesVersion = 0
  /** Header and footer per page. */
  furniture: Furniture[] = []
  /** The caret lines of live text boxes, per page (absolute coordinates). */
  boxes: Furniture[] = []
  private boxSigs: string[] = []
  private furnitureSigs: string[] = []
  /** Footnotes at the foot of each page, and the endnote pages: drawn like
   * the furniture, not part of the text. */
  notes: Furniture[] = []
  private noteSigs: string[] = []
  /** Table cells to draw, per page. */
  cells: CellBox[][] = []
  /** Pages whose cells changed since the view last drew them. */
  cellsDirty = new Set<number>()
  private cellSigs: string[] = []
  /** Pages each paragraph (by ID) has lines on. */
  paraPages = new Map<string, Set<number>>()
  /** Flat index → paragraph info, and ID → flat index (the body's paragraphs). */
  paras: ParaInfo[] = []
  flatOf = new Map<string, number>()
  /** The notes' paragraphs, in flat order after the body's, and ID → flat index. */
  noteParas: NotePara[] = []
  noteFlatOf = new Map<string, number>()
  /** Pages each note paragraph (by ID) has lines on, and the note paragraphs on each page. */
  private notePages = new Map<string, Set<number>>()
  private noteIds: string[][] = []
  private notesJson = ''
  /** The last edit changed which notes there are (or their paragraphs): the view regroups them. */
  notesChanged = false

  /**
   * Open a document: read it, fetch the font faces its text uses, lay it out
   * and read the pages. `snapshot` is the state saved by `Session.snapshot`
   * for this same file: edits made since.
   */
  static open(core: Core, bytes: Uint8Array, snapshot?: Uint8Array): Promise<Doc> {
    // The session has one document "begun" at a time (`begin`, then the fonts, then `finish`): a
    // second open that began in between would be laid out as the first. They go one after another.
    const prev = opening.get(core) ?? Promise.resolve()
    const run = prev.then(() => Doc.openNow(core, bytes, snapshot))
    opening.set(
      core,
      run.then(
        () => undefined,
        () => undefined,
      ),
    )
    return run
  }

  private static async openNow(core: Core, bytes: Uint8Array, snapshot?: Uint8Array): Promise<Doc> {
    setClock()
    // A Word document is read through the ODT the Word module makes of it (the same ODT every time,
    // so a snapshot of edits still fits); the core keeps the DOCX for writing it back.
    let notes: string[] = []
    let files: string[]
    if (isDocx(bytes)) {
      await loadDocx()
      const made = docxToOdt(bytes)
      notes = made.notes
      files = JSON.parse(
        core.session.begin_with_origin(made.odt, snapshot ?? new Uint8Array(), bytes),
      )
    } else {
      files = JSON.parse(core.session.begin(bytes, snapshot ?? new Uint8Array()))
    }
    await core.fonts.load(files)
    const doc = new Doc(core.session)
    doc.importNotes = notes
    return doc
  }

  /** The session's document read by `Session.begin`, its fonts in. */
  private constructor(readonly s: Session) {
    this.summary = JSON.parse(s.finish())
    this.spec = JSON.parse(s.page_spec())
    this.readStructure()
    this.readSizes()
    const n = s.page_count()
    for (let i = 0; i < n; i++) this.readPage(i)
  }

  /**
   * Re-read the block structure; returns paragraphs whose label or kind
   * changed (renumbered list items), which need redrawing even when their
   * lines didn't move.
   */
  readStructure(): Set<string> {
    const before = new Map(this.paras.map((p) => [p.id, `${p.label}|${p.h}|${p.indent}`]))
    this.structure = JSON.parse(this.s.structure())
    this.outline = JSON.parse(this.s.outline())
    this.paras = []
    for (const b of this.structure) {
      if (b.t === 'p') this.paras.push(b)
      else for (const row of b.rows) for (const c of row) this.paras.push(...c.paras)
    }
    this.flatOf = new Map(this.paras.map((p) => [p.id, p.flat]))
    this.readNotes()
    const changed = new Set<string>()
    for (const p of this.paras) {
      const was = before.get(p.id)
      if (was !== undefined && was !== `${p.label}|${p.h}|${p.indent}`) changed.add(p.id)
    }
    return changed
  }

  /**
   * Re-read the note paragraphs. A note can come and go, or gain a
   * paragraph, without a structural edit of the body (inserting one,
   * Enter in one): returns whether the notes the view groups changed.
   */
  readNotes(): boolean {
    const json = this.s.note_structure()
    if (json === this.notesJson) return false
    this.notesJson = json
    const key = (ns: NotePara[]) =>
      ns.map((n) => `${n.id}|${n.note[0]}.${n.note[1]}|${n.label}|${n.endnote}|${n.locked}`).join()
    const before = key(this.noteParas)
    this.noteParas = JSON.parse(json)
    this.noteFlatOf = new Map(this.noteParas.map((p) => [p.id, p.flat]))
    return key(this.noteParas) !== before
  }

  /**
   * Read the pages' sizes (and tell the geometry). Returns the first page
   * that was there before and now has another size, or -1.
   */
  readSizes(): number {
    const now: [number, number][] = JSON.parse(this.s.page_sizes())
    let k = -1
    for (let i = 0; i < Math.min(now.length, this.sizes.length); i++) {
      const [a, b] = [this.sizes[i] as [number, number], now[i] as [number, number]]
      if (a[0] !== b[0] || a[1] !== b[1]) {
        k = i
        break
      }
    }
    this.sizes = now
    setPages(now)
    if (k >= 0) this.sizesVersion++
    return k
  }

  /** Read the summary again (word count): not on every keystroke. */
  readSummary(): void {
    this.summary = JSON.parse(this.s.summary())
  }

  /**
   * Re-read page `i`. Paragraphs whose lines on it changed (or that left or
   * joined it) are added to `touched`.
   */
  readPage(i: number, touched?: Set<string>): void {
    const old = this.pages[i] ?? []
    const lines: Line[] = JSON.parse(this.s.page(i))
    this.readImages(i, touched)
    if (touched) {
      const sig = (ls: Line[]) => {
        const m = new Map<string, string>()
        for (const l of ls) m.set(l.id, (m.get(l.id) ?? '') + JSON.stringify(l))
        return m
      }
      const a = sig(old)
      const b = sig(lines)
      for (const [id, v] of a) if (b.get(id) !== v) touched.add(id)
      for (const id of b.keys()) if (!a.has(id)) touched.add(id)
    }
    const cellsJson = this.s.page_cells(i)
    if (cellsJson !== this.cellSigs[i]) {
      this.cellSigs[i] = cellsJson
      this.cells[i] = JSON.parse(cellsJson)
      this.cellsDirty.add(i)
    }
    const furnitureJson = this.s.page_furniture(i)
    if (furnitureJson !== this.furnitureSigs[i]) {
      this.furnitureSigs[i] = furnitureJson
      this.furniture[i] = JSON.parse(furnitureJson)
      this.cellsDirty.add(i)
    }
    const boxesJson = this.s.page_boxes(i)
    if (boxesJson !== this.boxSigs[i]) {
      this.boxSigs[i] = boxesJson
      this.boxes[i] = JSON.parse(boxesJson)
    }
    const notesJson = this.s.page_notes(i)
    if (notesJson !== this.noteSigs[i]) {
      this.noteSigs[i] = notesJson
      const notes: Furniture = JSON.parse(notesJson)
      this.notes[i] = notes
      this.cellsDirty.add(i)
      // The note paragraphs on the page: those that were and those that are
      // are drawn again (their lines live in the flow, like the body's).
      for (const id of this.noteIds[i] ?? []) {
        touched?.add(id)
        this.notePages.get(id)?.delete(i)
      }
      const ids = new Set<string>()
      for (const l of notes.lines) {
        const id = this.noteParas[l.p - this.paras.length]?.id
        if (l.p >= 0 && id) ids.add(id)
      }
      this.noteIds[i] = [...ids]
      for (const id of ids) {
        touched?.add(id)
        let set = this.notePages.get(id)
        if (!set) {
          set = new Set()
          this.notePages.set(id, set)
        }
        set.add(i)
      }
    }
    for (const l of old) this.paraPages.get(l.id)?.delete(i)
    this.pages[i] = lines
    for (const l of lines) {
      let set = this.paraPages.get(l.id)
      if (!set) {
        set = new Set()
        this.paraPages.set(l.id, set)
      }
      set.add(i)
    }
  }

  /** Page `i`'s pictures; paragraphs whose pictures changed are touched. */
  private readImages(i: number, touched?: Set<string>): void {
    const old = this.images[i] ?? []
    const now: PageImage[] = JSON.parse(this.s.page_images(i))
    const sig = (v: PageImage[]) => {
      const m = new Map<string, string>()
      for (const im of v) m.set(im.id, (m.get(im.id) ?? '') + JSON.stringify(im))
      return m
    }
    const a = sig(old)
    const b = sig(now)
    for (const [id, v] of a) if (b.get(id) !== v) touched?.add(id)
    for (const id of b.keys()) if (!a.has(id)) touched?.add(id)
    if (old.some((im) => im.a === 'page') || now.some((im) => im.a === 'page')) {
      const pa = JSON.stringify(old.filter((im) => im.a === 'page'))
      const pb = JSON.stringify(now.filter((im) => im.a === 'page'))
      if (pa !== pb) this.pageImages++
    }
    for (const im of old) this.imagePages.get(im.id)?.delete(i)
    this.images[i] = now
    for (const im of now) {
      let set = this.imagePages.get(im.id)
      if (!set) {
        set = new Set()
        this.imagePages.set(im.id, set)
      }
      set.add(i)
    }
  }

  /** A paragraph's pictures that sit with its text (not fixed to a page), with their page. */
  imagesOf(id: string): [PageImage, number][] {
    const out: [PageImage, number][] = []
    for (const p of this.imagePages.get(id) ?? [])
      for (const im of this.images[p] ?? []) if (im.id === id && im.a !== 'page') out.push([im, p])
    return out
  }

  /** An object URL for a picture of the document, or null if it has none to show. */
  imageUrl(href: string): string | null {
    const known = this.urls.get(href)
    if (known !== undefined) return known
    const bytes = this.s.image(href)
    // The type comes from the document. A blob URL has this page's origin, so
    // only image types are let through: a "picture" declared as text/html
    // must never become a page that can run script here.
    const declared = this.s.image_type(href)
    const type = IMAGE_TYPES.has(declared) ? declared : 'application/octet-stream'
    const url =
      bytes.length === 0 ? null : URL.createObjectURL(new Blob([bytes as BlobPart], { type }))
    // A picture whose bytes are not here (yet) is asked for again next time.
    if (url) this.urls.set(href, url)
    return url
  }

  /** Let go of the picture URLs (the document is closed). */
  dispose(): void {
    for (const u of this.urls.values()) if (u) URL.revokeObjectURL(u)
    this.urls.clear()
  }

  /** Apply an edit's outcome: re-read dirty pages; returns touched paragraph IDs. */
  absorb(out: Outcome): Set<string> {
    const touched = new Set<string>()
    this.notesChanged = false
    if (!out.ok) return touched
    if (out.structural) for (const id of this.readStructure()) touched.add(id)
    else this.notesChanged = this.readNotes()
    for (let i = out.pages; i < this.pages.length; i++) {
      for (const l of this.pages[i] ?? []) {
        touched.add(l.id)
        this.paraPages.get(l.id)?.delete(i)
      }
    }
    for (let i = out.pages; i < this.images.length; i++) {
      for (const im of this.images[i] ?? []) {
        touched.add(im.id)
        this.imagePages.get(im.id)?.delete(i)
      }
      if ((this.images[i] ?? []).some((im) => im.a === 'page')) this.pageImages++
    }
    this.pages.length = Math.min(this.pages.length, out.pages)
    this.images.length = Math.min(this.images.length, out.pages)
    this.cells.length = this.pages.length
    this.cellSigs.length = this.pages.length
    this.furniture.length = this.pages.length
    this.furnitureSigs.length = this.pages.length
    this.boxSigs.length = this.pages.length
    this.boxes.length = this.pages.length
    for (let i = out.pages; i < this.noteIds.length; i++) {
      for (const id of this.noteIds[i] ?? []) {
        touched.add(id)
        this.notePages.get(id)?.delete(i)
      }
    }
    this.notes.length = this.pages.length
    this.noteSigs.length = this.pages.length
    this.noteIds.length = Math.min(this.noteIds.length, this.pages.length)
    const moved = this.readSizes()
    for (const i of out.dirty) this.readPage(i, touched)
    // Pages after one that changed size moved: everything on them is
    // drawn again, and the pictures fixed to pages.
    if (moved >= 0) {
      for (let i = moved; i < this.pages.length; i++) {
        for (const l of this.pages[i] ?? []) touched.add(l.id)
        for (const im of this.images[i] ?? []) touched.add(im.id)
      }
      this.pageImages++
    }
    return touched
  }

  /** All lines of a paragraph (the body's or a note's), in order, with the page each is on. */
  linesOf(id: string): [Line, number][] {
    const out: [Line, number][] = []
    const flat = this.noteFlatOf.get(id)
    if (flat !== undefined) {
      const pages = [...(this.notePages.get(id) ?? [])].sort((a, b) => a - b)
      for (const p of pages)
        for (const l of this.notes[p]?.lines ?? []) if (l.p === flat) out.push([l, p])
      return out
    }
    const pages = [...(this.paraPages.get(id) ?? [])].sort((a, b) => a - b)
    for (const p of pages) for (const l of this.pages[p] ?? []) if (l.id === id) out.push([l, p])
    return out
  }

  /** The pages a paragraph (the body's or a note's) has lines on. */
  pagesOf(id: string): Set<number> | undefined {
    return this.paraPages.get(id) ?? this.notePages.get(id)
  }

  /** The ID of paragraph `flat`, the body's or a note's. */
  idOf(flat: number): string | undefined {
    return this.paras[flat]?.id ?? this.noteParas[flat - this.paras.length]?.id
  }

  /** The note paragraph `flat` is, or undefined for the body's. */
  noteOf(flat: number): NotePara | undefined {
    return flat < this.paras.length ? undefined : this.noteParas[flat - this.paras.length]
  }

  /** The first and last paragraphs of the region `flat` is in: the body, or one note. */
  region(flat: number): [number, number] {
    const r = this.s.region_bounds(flat)
    return [r[0] ?? 0, r[1] ?? 0]
  }

  /** `head` kept in the region `anchor` is in (a selection never leaves the body or its note). */
  clamp(anchor: Pos, head: Pos): Pos {
    const c = this.s.clamp(anchor[0], anchor[1], head[0], head[1])
    return c.length === 2 ? [c[0] as number, c[1] as number] : head
  }

  /** The line a caret from `Session.locate` is on (a body line or a note line). */
  lineAt(c: ArrayLike<number>): Line | undefined {
    if (c.length < 5) return undefined
    const page = c[0] as number
    const line = c[1] as number
    if (c[5] === 2) return this.furniture[page]?.lines[line]
    if (c[5] === 3) return this.boxes[page]?.lines[line]
    return c[5] ? this.notes[page]?.lines[line] : this.pages[page]?.[line]
  }

  /** The flat index of the first header or footer paragraph (they come after the notes'). */
  get hfBase(): number {
    return this.s.hf_base()
  }

  /** Header and footer paragraphs are drawn on every page: the one the caret is on, or -1. */
  hfPage = -1

  /** The caret's place at (`flat`, `offset`): `Session.locate`, on `hfPage` in a header or footer. */
  locate(flat: number, offset: number): ArrayLike<number> {
    return this.hfPage >= 0 && flat >= this.hfBase
      ? this.s.locate_on(flat, offset, this.hfPage)
      : this.s.locate(flat, offset)
  }

  /** `Session.selection_rects` (on `hfPage` in a header or footer). */
  selectionRects(a: Pos, b: Pos): Float32Array {
    return this.hfPage >= 0 && a[0] >= this.hfBase
      ? this.s.selection_rects_on(a[0], a[1], b[0], b[1], this.hfPage)
      : this.s.selection_rects(a[0], a[1], b[0], b[1])
  }

  /** Move the caret to a header or footer paragraph on `page` (or back to the body: -1). */
  setHfPage(page: number): void {
    this.hfPage = page
    this.s.set_hf_page(page)
  }

  /** Whether `flat` is a header or footer paragraph. */
  inHeaderFooter(flat: number): boolean {
    return this.s.in_header_footer(flat)
  }

  /** The header or footer paragraph nearest (x, y) on `page`, in points. */
  hitHf(page: number, x: number, y: number): Pos | null {
    const h = this.s.hit_hf(page, x, y)
    return h.length === 2 ? [h[0] as number, h[1] as number] : null
  }

  /** 1 when (x, y) on `page` is in the header's area, 2 in the footer's, else 0. */
  hfZone(page: number, y: number): 0 | 1 | 2 {
    return this.s.hf_zone(page, y) as 0 | 1 | 2
  }

  /** The page style (master page) of page `page`. */
  pageStyle(page: number): string {
    return this.s.page_style(page)
  }

  pageSetup(style: string): PageSetup | null {
    return JSON.parse(this.s.page_setup(style))
  }

  /**
   * A read-only document refuses every edit here, whatever asked for it: the
   * session is never reached. (The interface hides what edits; this is the
   * floor under it.)
   */
  readOnly = false

  private refused(): Outcome {
    return {
      ok: false,
      error: 'read-only',
      pages: this.pages.length,
      dirty: [],
      structural: false,
      caret: [0, 0],
    }
  }

  /** Change a page style's setup: one undo step. */
  setPageSetup(style: string, setup: PageSetup, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.set_page_setup(style, JSON.stringify(setup), now))
  }

  /** The date and time formats, as the clock has them now. */
  dateFormats(): DateFormat[] {
    setClock()
    return JSON.parse(this.s.date_time_formats())
  }

  /** Whether the document has a table of contents. */
  hasToc(): boolean {
    return this.s.has_toc()
  }

  /** Whether paragraph `flat` is in a table of contents. */
  tocAt(flat: number): boolean {
    return this.s.toc_at(flat)
  }

  /** A table of contents (headings 1 to 3 with their pages) at `at`. One undo step. */
  insertToc(at: Pos, now: number): Outcome {
    setClock()
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_toc(at[0], at[1], now))
  }

  /** Make the entries of every table of contents again. One undo step; nothing changes if they are right. */
  updateToc(now: number): Outcome {
    setClock()
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.update_toc(now))
  }

  /** The date or time in format `id` at `at`: an automatic field, or (not `auto`) its text. One undo step. */
  insertDateTime(at: Pos, id: string, auto: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    setClock()
    return JSON.parse(this.s.insert_date_time(at[0], at[1], id, auto, now))
  }

  /**
   * Show the clock in the automatic date and time fields again (before
   * printing), and read the pages. Not an edit.
   */
  refreshFields(): void {
    setClock()
    JSON.parse(this.s.refresh_fields())
    this.readStructure()
    const n = this.s.page_count()
    for (let i = 0; i < n; i++) this.readPage(i)
  }

  /** Read everything again (after the core laid the document out afresh, say when a font face arrived late). */
  refreshAll(): void {
    this.readStructure()
    this.readSizes()
    const n = this.s.page_count()
    for (let i = 0; i < n; i++) this.readPage(i)
  }

  /** A page number (or, `count`, the page count) at the caret. */
  insertPageField(at: Pos, count: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_page_field(at[0], at[1], count, now))
  }

  /** Where paragraph `flat` starts: page and y in points. */
  where(flat: number): { page: number; y: number } | null {
    const c = this.s.locate(flat, 0)
    if (c.length < 5) return null
    return { page: c[0] as number, y: c[3] as number }
  }

  text(flat: number): string {
    return this.s.para_text(flat)
  }

  length(flat: number): number {
    return [...this.text(flat)].length
  }

  // Edits: `now` groups typing into undo steps (ms).
  insert(at: Pos, text: string, now: number, pending: Pending = {}): Outcome {
    if (this.readOnly) return this.refused()
    if (Object.keys(pending).length === 0) return JSON.parse(this.s.insert(at[0], at[1], text, now))
    return JSON.parse(this.s.insert_formatted(at[0], at[1], text, JSON.stringify(pending), now))
  }

  /** The range as clipboard blocks (paragraphs, styles, lists, tables). */
  copyBlocks(a: Pos, b: Pos): Block[] {
    return JSON.parse(this.s.copy_blocks(a[0], a[1], b[0], b[1]))
  }

  /** Replace the range with clipboard blocks: one undo step. */
  pasteBlocks(a: Pos, b: Pos, blocks: Block[], now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.paste_blocks(a[0], a[1], b[0], b[1], JSON.stringify(blocks), now))
  }

  /**
   * Bold (0), italic (1), underline (2), strikethrough (3), superscript (4) or
   * subscript (5) on or off over a range.
   */
  format(a: Pos, b: Pos, prop: 0 | 1 | 2 | 3 | 4 | 5, on: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.format(a[0], a[1], b[0], b[1], prop, on, now))
  }

  /**
   * Font size in points (0), text colour (1), background colour (2) or font
   * (3, by name) over a range; null removes it.
   */
  formatValue(
    a: Pos,
    b: Pos,
    prop: 0 | 1 | 2 | 3,
    value: number | string | null,
    now: number,
  ): Outcome {
    if (this.readOnly) return this.refused()
    const v = value === null ? '' : `${value}`
    return JSON.parse(this.s.format_value(a[0], a[1], b[0], b[1], prop, v, now))
  }

  /** Align paragraphs `a` to `b`. */
  setAlign(a: number, b: number, align: Align, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.set_align(a, b, align, now))
  }

  /** Paragraph `flat`'s layout, for the paragraph dialog. */
  paraValues(flat: number): ParaValues {
    return JSON.parse(this.s.para_values(flat))
  }

  /** Change the layout of paragraphs `a` to `b`: one undo step. */
  setParagraph(a: number, b: number, change: ParaChange, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.set_paragraph(a, b, JSON.stringify(change), now))
  }

  /** Move paragraphs by `delta` cm (Increase and Decrease indent). */
  changeIndent(a: number, b: number, delta: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.change_indent(a, b, delta, now))
  }

  /** 12 pt of space before (or after) the paragraphs, or none where there is some. */
  toggleSpace(a: number, b: number, before: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.toggle_space(a, b, before, now))
  }

  setTabStop(a: number, b: number, pos: number, kind: TabKind, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.set_tab_stop(a, b, pos, kind, now))
  }

  clearTabStop(a: number, b: number, pos: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.clear_tab_stop(a, b, pos, now))
  }

  clearTabStops(a: number, b: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.clear_tab_stops(a, b, now))
  }

  /** A page break at the caret: the text after it starts a new page. */
  insertPageBreak(at: Pos, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_page_break(at[0], at[1], now))
  }

  /** A tab at the caret. */
  insertTab(at: Pos, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_tab(at[0], at[1], now))
  }

  /** Give a range a language; at a caret, the whole paragraph. One undo step. */
  setLanguage(a: Pos, b: Pos, lang: LangChoice, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.set_language(a[0], a[1], b[0], b[1], lang, now))
  }

  /** The language at a caret or over a range. */
  languageAt(a: Pos, b: Pos): LangValue {
    return JSON.parse(this.s.language_at(a[0], a[1], b[0], b[1]))
  }

  /** The languages set in a paragraph: `[start, end, code, …]` in characters (1 da, 2 en, 3 not proofed). */
  languageRuns(flat: number): Uint32Array {
    return this.s.language_runs(flat)
  }

  /** Character formatting over a range (all of it) or at a caret. */
  charValues(a: Pos, b: Pos): CharValues {
    return JSON.parse(this.s.char_values(a[0], a[1], b[0], b[1]))
  }

  paraStyle(flat: number): ParaStyle | null {
    return JSON.parse(this.s.para_style(flat))
  }

  styles(): StyleInfo[] {
    return JSON.parse(this.s.styles())
  }

  /** Bulleted or numbered list on paragraphs `a` to `b` (on, switch, or off). */
  toggleList(a: number, b: number, numbered: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.toggle_list(a, b, numbered, now))
  }

  /** Tab (`deeper`) or Shift+Tab in a list item. */
  indent(flat: number, deeper: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.indent(flat, deeper, now))
  }

  /** The list paragraph `flat` is in: none, bullets or numbers. */
  listKind(flat: number): 'none' | 'bullet' | 'number' {
    return (['none', 'bullet', 'number'] as const)[this.s.list_kind(flat)] ?? 'none'
  }

  /** How deep list item `flat` is nested: 0 at the top level. */
  listLevel(flat: number): number {
    return this.s.list_level(flat)
  }

  /** Whether paragraph `flat` is in a table cell. */
  inTable(flat: number): boolean {
    return this.s.in_table(flat)
  }

  /** A table of `rows` by `cols` after the block holding paragraph `flat`. */
  insertTable(flat: number, rows: number, cols: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_table(flat, rows, cols, now))
  }

  /** A picture (the bytes of an image file) at `at`, in the line; the caret ends after it. */
  insertPicture(at: Pos, bytes: Uint8Array, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_picture(at[0], at[1], bytes, now))
  }

  resizePicture(flat: number, ord: number, w: number, h: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.resize_picture(flat, ord, w, h, now))
  }

  /** Trim a picture to these fractions of the whole picture; the frame keeps its scale. */
  cropPicture(flat: number, ord: number, crop: Crop, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.crop_picture(flat, ord, crop[0], crop[1], crop[2], crop[3], now))
  }

  resetCrop(flat: number, ord: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.reset_crop(flat, ord, now))
  }

  /** Turn a picture to `deg` degrees clockwise. */
  rotatePicture(flat: number, ord: number, deg: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.rotate_picture(flat, ord, deg, now))
  }

  /** Turn a picture by `delta` degrees clockwise. */
  rotatePictureBy(flat: number, ord: number, delta: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.rotate_picture_by(flat, ord, delta, now))
  }

  /** What "Billedtekst…" offers for a picture or box (`ord` -1: the table at `flat`); null when it has a caption or cannot. */
  captionDefaults(flat: number, ord: number): { label: string; above: boolean } | null {
    return JSON.parse(this.s.caption_defaults(flat, ord))
  }

  /** Give a picture, box or table (`ord` -1) a numbered caption. One undo step. */
  addCaption(
    flat: number,
    ord: number,
    label: string,
    above: boolean,
    text: string,
    now: number,
  ): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.add_caption(flat, ord, label, above, text, now))
  }

  /** What a reference can point at, in document order, with the number and text each has now. */
  xrefTargets(): XrefTarget[] {
    return JSON.parse(this.s.xref_targets())
  }

  /** Put a reference to `key` at (flat, offset). One undo step. */
  insertReference(
    flat: number,
    offset: number,
    key: string,
    format: XrefFormat,
    withWord: boolean,
    now: number,
  ): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_reference(flat, offset, key, format, withWord, now))
  }

  /** The references whose target is gone: [flat, offset, text]. */
  brokenReferences(): [number, number, string][] {
    return JSON.parse(this.s.broken_references())
  }

  /** The reference at (flat, offset): null for none, 'broken', or where its target is. */
  referenceTarget(flat: number, offset: number): null | 'broken' | [number, number] {
    return JSON.parse(this.s.reference_target(flat, offset))
  }

  /** The clipboard token `%ref{Figur 3}` of the reference at (flat, offset), or ''. */
  referenceToken(flat: number, offset: number): string {
    return this.s.reference_token(flat, offset)
  }

  /** A pasted `%ref{label}`: a reference again when one target has that label; null when not. */
  pasteReferenceToken(flat: number, offset: number, label: string, now: number): Outcome | null {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.paste_reference_token(flat, offset, label, now))
  }

  /** How far a picture is turned (degrees clockwise) and what is cut off it. */
  pictureLook(flat: number, ord: number): { rotation: number; crop: Crop } {
    const [rotation = 0, t = 0, r = 0, b = 0, l = 0] = this.s.picture_look(flat, ord)
    return { rotation, crop: [t, r, b, l] }
  }

  setPictureAlt(flat: number, ord: number, text: string, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.set_picture_alt(flat, ord, text, now))
  }

  removePicture(flat: number, ord: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.remove_picture(flat, ord, now))
  }

  /** Give a picture a placement (one undo step). */
  setPicturePlacement(
    flat: number,
    ord: number,
    mode: PictureMode,
    anchor: PictureAnchor | '',
    now: number,
  ): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.set_picture_placement(flat, ord, mode, anchor, now))
  }

  /** How a picture is placed; null for one placed by its file's own style. */
  picturePlacement(flat: number, ord: number): PicturePlacement | null {
    const p = JSON.parse(this.s.picture_placement(flat, ord))
    return p.mode ? p : null
  }

  /** Move a picture's anchor to a place in the text (one undo step). */
  movePicture(flat: number, ord: number, to: Pos, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.move_picture(flat, ord, to[0], to[1], now))
  }

  /** Nudge a wrapped picture by points (one undo step). */
  nudgePicture(flat: number, ord: number, dx: number, dy: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.nudge_picture(flat, ord, dx, dy, now))
  }

  /** The picture a `%fig{label}` stands for, if this document has it. */
  pictureForLabel(label: string): ClipPicture | null {
    const p = JSON.parse(this.s.picture_for_label(label))
    return p.frame ? p : null
  }

  /** The pictures of the body (not the header, footer or notes) paragraph `flat` has, with their pages. */
  picturesOf(flat: number): [PageImage, number][] {
    const out: [PageImage, number][] = []
    this.images.forEach((ims, page) => {
      for (const im of ims) if (im.p === flat && (!im.bx || im.bx.l)) out.push([im, page])
    })
    return out.sort((a, b) => a[0].o - b[0].o)
  }

  /** The picture at a point of a page (points), the one drawn on top; null if none. */
  pictureAt(page: number, x: number, y: number): PageImage | null {
    const ims = this.images[page] ?? []
    for (let i = ims.length - 1; i >= 0; i--) {
      const im = ims[i] as PageImage
      if (
        im.p >= 0 &&
        (!im.bx || im.bx.l) &&
        x >= im.x &&
        x <= im.x + im.w &&
        y >= im.y &&
        y <= im.y + im.h
      )
        return im
    }
    return null
  }

  /** The number N of "Tekstboks N" for a live text box: its place among the text boxes in document order (0 for none). */
  boxNumber(im: PageImage): number {
    const seen = new Set<string>()
    const all: PageImage[] = []
    for (const ims of this.images)
      for (const b of ims) {
        const k = `${b.p}.${b.o}`
        if (b.bx?.l && !b.bx.pic && b.p >= 0 && !seen.has(k)) {
          seen.add(k)
          all.push(b)
        }
      }
    all.sort((a, b) => a.p - b.p || a.t - b.t)
    return all.findIndex((b) => b.p === im.p && b.o === im.o) + 1
  }

  /** The caret place in a live text box at a point of a page (points), or null when none is there. */
  hitBox(page: number, x: number, y: number): Pos | null {
    const h = this.s.hit_box(page, x, y)
    return h.length === 2 ? [h[0] as number, h[1] as number] : null
  }

  /** Insert a text box at `at`: a size (points), a placement and its first text; one undo step. */
  insertTextBox(
    at: Pos,
    o: { w: number; h: number; mode: string; anchor: string; text: string },
    now: number,
  ): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_text_box(at[0], at[1], o.w, o.h, o.mode, o.anchor, o.text, now))
  }

  /** The flat index of the first paragraph of text box `ord` of paragraph `flat`, or -1. */
  boxFirst(flat: number, ord: number): number {
    return this.s.box_first(flat, ord)
  }

  /** The text box paragraph `flat` is in, as [anchoring paragraph, ord, index in the box], or null. */
  boxOf(flat: number): [number, number, number] | null {
    const r = this.s.box_of(flat)
    return r.length === 3 ? [r[0] as number, r[1] as number, r[2] as number] : null
  }

  /** `%tekstboks{label}`: the text box of this document with that label, if there is one. */
  boxForLabel(label: string): ClipPicture | null {
    const p = JSON.parse(this.s.box_for_label(label))
    return p.frame ? p : null
  }

  /** A new, empty footnote (or endnote) at `at`; the caret ends after its citation. */
  insertNote(at: Pos, endnote: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_note(at[0], at[1], endnote, now))
  }

  /** The link the caret is in or touches, with its extent; null if none. */
  linkAt(at: Pos): LinkInfo | null {
    return JSON.parse(this.s.link_at(at[0], at[1]))
  }

  /**
   * Link `a` to `b` to `href`, showing `text` (empty: the selected text). The
   * caret in a link and nothing selected: pass the link's extent. One undo step.
   */
  setLink(a: Pos, b: Pos, text: string, href: string, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.set_link(a[0], a[1], b[0], b[1], text, href, now))
  }

  /** Take the link off `a` to `b`, or, if they are the same place, off the link there. */
  removeLink(a: Pos, b: Pos, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.remove_link(a[0], a[1], b[0], b[1], now))
  }

  /** The address to store for what was typed (`https://` added where it is missing), or why not. */
  checkLink(raw: string): LinkCheck {
    return JSON.parse(this.s.check_link(raw))
  }

  /** Where the document's bookmark `name` is; null if it has none. */
  bookmark(name: string): Pos | null {
    const p: number[] = JSON.parse(this.s.bookmark(name))
    return p.length === 2 ? [p[0] as number, p[1] as number] : null
  }

  /** Which of paragraph `flat`'s notes is cited at `offset` (or right after it); -1 if none. */
  noteAt(flat: number, offset: number): number {
    return this.s.note_at(flat, offset)
  }

  insertRow(flat: number, below: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_row(flat, below, now))
  }

  deleteRow(flat: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.delete_row(flat, now))
  }

  insertCol(flat: number, right: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.insert_col(flat, right, now))
  }

  deleteCol(flat: number, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.delete_col(flat, now))
  }

  /**
   * Tab (Shift+Tab) in a table cell: the outcome's caret is the next
   * (previous) cell; after the last cell a row is added (`structural`).
   * `ok` is false outside tables.
   */
  tableTab(flat: number, back: boolean, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.table_tab(flat, back, now))
  }

  setStyle(a: number, b: number, name: string, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.set_style(a, b, name, now))
  }

  delete(a: Pos, b: Pos, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.delete(a[0], a[1], b[0], b[1], now))
  }

  /** Replace characters `a` to `b` of paragraph `flat` with `text`: one undo step. */
  replace(flat: number, a: number, b: number, text: string, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.replace(flat, a, b, text, now))
  }

  /**
   * Every paragraph's text, in order: the body's, then the notes' (the flat
   * numbering the editor uses; one call across the wasm boundary).
   */
  allTexts(): string[] {
    return this.s.find_texts().split('\0')
  }

  /** The paragraphs of every page's header and footer as drawn (page numbers filled in). */
  furnitureTexts(): FurnitureText[] {
    return JSON.parse(this.s.find_furniture())
  }

  /** Rectangles `[x, y, w, h, …]` in page points for characters `from` to `to` of a header or footer paragraph. */
  furnitureRects(page: number, id: string, from: number, to: number): Float32Array {
    return this.s.furniture_rects(page, id, from, to)
  }

  /**
   * As `replaceAll`, with a text of its own for each range (regular
   * expressions: `$1` and the like): `texts[i]` replaces `ranges[i]`.
   */
  replaceEach(ranges: [number, number, number][], texts: string[], now: number): ReplaceOutcome {
    if (this.readOnly) return { ...this.refused(), replaced: 0, skipped: 0 }
    const flat = new Uint32Array(ranges.length * 3)
    ranges.forEach((r, i) => {
      flat.set(r, i * 3)
    })
    return JSON.parse(this.s.replace_each(flat, texts.join('\0'), now))
  }

  /**
   * Replace ranges (`[flat, from, to]` in characters, each inside one
   * paragraph) with `text`: one undo step, one derivation. Ranges in
   * paragraphs that can't be edited are skipped.
   */
  replaceAll(ranges: [number, number, number][], text: string, now: number): ReplaceOutcome {
    if (this.readOnly) return { ...this.refused(), replaced: 0, skipped: 0 }
    const flat = new Uint32Array(ranges.length * 3)
    ranges.forEach((r, i) => {
      flat.set(r, i * 3)
    })
    return JSON.parse(this.s.replace_all(flat, text, now))
  }

  split(at: Pos, now: number): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.split(at[0], at[1], now))
  }

  undo(): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.undo())
  }

  redo(): Outcome {
    if (this.readOnly) return this.refused()
    return JSON.parse(this.s.redo())
  }
}
