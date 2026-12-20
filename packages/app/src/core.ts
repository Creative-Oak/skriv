// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// skriv's core (Rust → wasm, `@skriv/core`) and a cache of what the view
// reads from it: the block structure, each page's lines and the outline.
// Edits go to the core; their outcome says which pages to read again.

import * as module from '@skriv/core'
import init, { Session, set_clock } from '@skriv/core'
import type { Block } from './clipboard'
import type {
  Align,
  BlockInfo,
  CellBox,
  CharValues,
  ClipPicture,
  Crop,
  DateFormat,
  DocumentMasterSpec,
  Furniture,
  FurnitureText,
  Heading,
  LangChoice,
  LangValue,
  Line,
  LinkCheck,
  LinkInfo,
  NotePara,
  Outcome,
  PageImage,
  PageNumberSettings,
  PageSetup,
  PageSpec,
  ParaChange,
  ParaInfo,
  ParaStyle,
  ParaValues,
  Pending,
  PictureAnchor,
  PictureMode,
  PicturePlacement,
  Pos,
  ReplaceOutcome,
  StyleInfo,
  Summary,
  TableInfo,
  TocSettings,
  XrefFormat,
  XrefTarget,
} from './core-types'
import { Guard, guarded } from './crash'
import { configureDocx, docxToOdt, isDocx, loadDocx } from './docx'
import { Fonts } from './fonts'
import { Geometry } from './geometry'
import { toBase64 } from './replica'

export type * from './core-types'
export { Fonts } from './fonts'

/** Raster image types allowed for same-origin blob URLs (`image/svg+xml` uses a `data:` URL instead). */
const RASTER_IMAGE_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/webp',
  'image/bmp',
])

/**
 * Turn image bytes and a document-declared MIME type into a safe `<img src>` URL:
 * - SVGs use an opaque-origin `data:image/svg+xml;base64,...` URL so opening the
 *   image in a new tab can never execute scripts in the host page's origin.
 * - Raster images use a blob URL with only allowlisted image MIME types.
 */
export function buildImageUrl(bytes: Uint8Array, declared: string): string | null {
  if (bytes.length === 0) return null
  if (declared === 'image/svg+xml') return `data:image/svg+xml;base64,${toBase64(bytes)}`
  const type = RASTER_IMAGE_TYPES.has(declared) ? declared : 'application/octet-stream'
  return URL.createObjectURL(new Blob([bytes as BlobPart], { type }))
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
      guard.dispose()
    },
  }
}

/** The open still running, per core (see `Doc.open`). */
const opening = new WeakMap<Core, Promise<void>>()

/** Remove `page` from `map.get(id)`, deleting the Set when it becomes empty. */
function dropPage(map: Map<string, Set<number>>, id: string, page: number): void {
  const set = map.get(id)
  if (!set) return
  set.delete(page)
  if (set.size === 0) map.delete(id)
}

/** Add `page` to `map.get(id)`, creating the Set on demand. */
function addPage(map: Map<string, Set<number>>, id: string, page: number): void {
  let set = map.get(id)
  if (!set) {
    set = new Set()
    map.set(id, set)
  }
  set.add(page)
}

/** An open document: what the view reads, kept in step with each edit. */
export class Doc {
  summary: Summary
  readonly spec: PageSpec
  readonly geo: Geometry
  /** Incremented whenever layout or document content changes; invalidates per-rev read caches. */
  rev = 0
  structure: BlockInfo[] = []
  outline: Heading[] = []
  /** Lines per page. */
  pages: Line[][] = []
  private pageSigs: string[] = []
  /** Pictures per page. */
  images: PageImage[][] = []
  private imageSigs: string[] = []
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
  /** Footnotes at the foot of each page, and the endnote pages: drawn like the furniture, not part of the text. */
  notes: Furniture[] = []
  private noteSigs: string[] = []
  /** Table cells to draw, per page. */
  cells: CellBox[][] = []
  /** Pages whose table cells changed since the view last drew them. */
  cellsDirty = new Set<number>()
  /** Pages whose headers, footers, or note rules changed since the view last drew them. */
  furnitureDirty = new Set<number>()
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

  // Single-entry read caches invalidated by `rev`.
  private cachedStyles: { rev: number; v: StyleInfo[] } | null = null
  private cachedChar: { rev: number; k: string; v: CharValues } | null = null
  private cachedParaStyle: { rev: number; flat: number; v: ParaStyle | null } | null = null
  private cachedLang: { rev: number; k: string; v: LangValue } | null = null
  private cachedParaValues: { rev: number; flat: number; v: ParaValues } | null = null

  /**
   * Open a document: read it, fetch the font faces its text uses, lay it out
   * and read the pages. `snapshot` is the state saved by `Session.snapshot`
   * for this same file: edits made since.
   */
  static open(
    core: Core,
    bytes: Uint8Array,
    snapshot?: Uint8Array,
    geo: Geometry = new Geometry(),
  ): Promise<Doc> {
    // The session has one document "begun" at a time (`begin`, then the fonts, then `finish`): a
    // second open that began in between would be laid out as the first. They go one after another.
    const prev = opening.get(core) ?? Promise.resolve()
    const run = prev.then(() => Doc.openNow(core, bytes, snapshot, geo))
    opening.set(
      core,
      run.then(
        () => undefined,
        () => undefined,
      ),
    )
    return run
  }

  private static async openNow(
    core: Core,
    bytes: Uint8Array,
    snapshot: Uint8Array | undefined,
    geo: Geometry,
  ): Promise<Doc> {
    setClock()
    // A Word document is read through the ODT the Word module makes of it (the same ODT every time,
    // so a snapshot of edits still fits); the core keeps the DOCX for writing it back.
    let notes: string[] = []
    let files: string[]
    if (isDocx(bytes)) {
      await loadDocx()
      if (core.guard.dead) throw new Error('core disposed')
      const made = docxToOdt(bytes)
      notes = made.notes
      files = JSON.parse(
        core.session.begin_with_origin(made.odt, snapshot ?? new Uint8Array(), bytes),
      )
    } else {
      files = JSON.parse(core.session.begin(bytes, snapshot ?? new Uint8Array()))
    }
    await core.fonts.load(files)
    if (core.guard.dead) throw new Error('core disposed')
    const doc = new Doc(core.session, geo)
    doc.importNotes = notes
    return doc
  }

  /** The session's document read by `Session.begin`, its fonts in. */
  private constructor(
    readonly s: Session,
    geo: Geometry,
  ) {
    this.geo = geo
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
    this.geo.setPages(now)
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
    const pageJson = this.s.page(i)
    if (pageJson !== this.pageSigs[i]) {
      this.pageSigs[i] = pageJson
      const old = this.pages[i] ?? []
      const lines: Line[] = JSON.parse(pageJson)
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
      for (const l of old) dropPage(this.paraPages, l.id, i)
      this.pages[i] = lines
      for (const l of lines) addPage(this.paraPages, l.id, i)
    }
    this.readImages(i, touched)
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
      this.furnitureDirty.add(i)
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
      this.furnitureDirty.add(i)
      // The note paragraphs on the page: those that were and those that are
      // are drawn again (their lines live in the flow, like the body's).
      for (const id of this.noteIds[i] ?? []) {
        touched?.add(id)
        dropPage(this.notePages, id, i)
      }
      const ids = new Set<string>()
      for (const l of notes.lines) {
        const id = this.noteParas[l.p - this.paras.length]?.id
        if (l.p >= 0 && id) ids.add(id)
      }
      this.noteIds[i] = [...ids]
      for (const id of ids) {
        touched?.add(id)
        addPage(this.notePages, id, i)
      }
    }
  }

  /** Page `i`'s pictures; paragraphs whose pictures changed are touched. */
  private readImages(i: number, touched?: Set<string>): void {
    const json = this.s.page_images(i)
    if (json === this.imageSigs[i]) return
    this.imageSigs[i] = json
    const old = this.images[i] ?? []
    const now: PageImage[] = JSON.parse(json)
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
    const removedHrefs = new Set<string>()
    for (const im of old) {
      dropPage(this.imagePages, im.id, i)
      if (im.href) removedHrefs.add(im.href)
    }
    this.images[i] = now
    for (const im of now) {
      addPage(this.imagePages, im.id, i)
      if (im.href) removedHrefs.delete(im.href)
    }
    if (removedHrefs.size) this.revokeOrphanUrls(removedHrefs)
  }

  /** Revoke blob URLs for pictures no longer referenced on any page or furniture. */
  private revokeOrphanUrls(candidates: Set<string>): void {
    for (const ims of this.images) for (const im of ims) candidates.delete(im.href)
    for (const f of this.furniture) for (const im of f?.images ?? []) candidates.delete(im.href)
    for (const href of candidates) {
      const u = this.urls.get(href)
      if (u?.startsWith('blob:')) URL.revokeObjectURL(u)
      this.urls.delete(href)
    }
  }

  /** A paragraph's pictures that sit with its text (not fixed to a page), with their page. */
  imagesOf(id: string): [PageImage, number][] {
    const out: [PageImage, number][] = []
    for (const p of this.imagePages.get(id) ?? [])
      for (const im of this.images[p] ?? []) if (im.id === id && im.a !== 'page') out.push([im, p])
    return out
  }

  /** A safe URL for a picture of the document (opaque `data:` URL for SVG, blob URL for raster). */
  imageUrl(href: string): string | null {
    const known = this.urls.get(href)
    if (known !== undefined) return known
    const url = buildImageUrl(this.s.image(href), this.s.image_type(href))
    // A picture whose bytes are not here (yet) is asked for again next time.
    if (url) this.urls.set(href, url)
    return url
  }

  /** Let go of the picture blob URLs (the document is closed). */
  dispose(): void {
    for (const u of this.urls.values()) if (u?.startsWith('blob:')) URL.revokeObjectURL(u)
    this.urls.clear()
  }

  /** Apply an edit's outcome: re-read dirty pages; returns touched paragraph IDs. */
  absorb(out: Outcome): Set<string> {
    const touched = new Set<string>()
    this.notesChanged = false
    if (!out.ok) return touched
    this.rev++
    if (out.structural) for (const id of this.readStructure()) touched.add(id)
    else this.notesChanged = this.readNotes()
    const removedHrefs = new Set<string>()
    for (let i = out.pages; i < this.pages.length; i++) {
      for (const l of this.pages[i] ?? []) {
        touched.add(l.id)
        dropPage(this.paraPages, l.id, i)
      }
    }
    for (let i = out.pages; i < this.images.length; i++) {
      for (const im of this.images[i] ?? []) {
        touched.add(im.id)
        dropPage(this.imagePages, im.id, i)
        if (im.href) removedHrefs.add(im.href)
      }
      if ((this.images[i] ?? []).some((im) => im.a === 'page')) this.pageImages++
    }
    this.pages.length = Math.min(this.pages.length, out.pages)
    this.pageSigs.length = this.pages.length
    this.images.length = Math.min(this.images.length, out.pages)
    this.imageSigs.length = this.pages.length
    this.cells.length = this.pages.length
    this.cellSigs.length = this.pages.length
    this.furniture.length = this.pages.length
    this.furnitureSigs.length = this.pages.length
    this.boxSigs.length = this.pages.length
    this.boxes.length = this.pages.length
    for (let i = out.pages; i < this.noteIds.length; i++) {
      for (const id of this.noteIds[i] ?? []) {
        touched.add(id)
        dropPage(this.notePages, id, i)
      }
    }
    this.notes.length = this.pages.length
    this.noteSigs.length = this.pages.length
    this.noteIds.length = Math.min(this.noteIds.length, this.pages.length)
    const moved = this.readSizes()
    for (const i of out.dirty) this.readPage(i, touched)
    if (removedHrefs.size) this.revokeOrphanUrls(removedHrefs)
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

  pageNumberSettings(style: string): PageNumberSettings | null {
    return JSON.parse(this.s.page_number_settings(style))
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

  /** Run a mutating core call, refusing immediately when `readOnly`. */
  private mutate(call: () => string): Outcome {
    return this.readOnly ? this.refused() : (JSON.parse(call()) as Outcome)
  }

  /** Change a page style's setup: one undo step. */
  setPageSetup(style: string, setup: PageSetup, now: number): Outcome {
    return this.mutate(() => this.s.set_page_setup(style, JSON.stringify(setup), now))
  }

  /** Apply page-number settings to a page style: one undo step. */
  setPageNumberSettings(style: string, settings: PageNumberSettings, now: number): Outcome {
    return this.mutate(() => this.s.set_page_number_settings(style, JSON.stringify(settings), now))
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

  /** Settings of the first table of contents, or null. */
  tocSettings(): TocSettings | null {
    return JSON.parse(this.s.toc_settings())
  }

  /** Whether any table of contents is out of sync with the headings/pages. */
  tocIsStale(): boolean {
    return this.s.toc_is_stale()
  }

  /** A table of contents (headings 1 to 3 with their pages) at `at`. One undo step. */
  insertToc(at: Pos, now: number): Outcome {
    setClock()
    return this.mutate(() => this.s.insert_toc(at[0], at[1], now))
  }

  /** A table of contents with custom settings at `at`. One undo step. */
  insertTocWith(at: Pos, settings: TocSettings, now: number): Outcome {
    setClock()
    return this.mutate(() => this.s.insert_toc_with(at[0], at[1], JSON.stringify(settings), now))
  }

  /** Reconfigure and refresh the table of contents. One undo step. */
  configureToc(settings: TocSettings, now: number): Outcome {
    setClock()
    return this.mutate(() => this.s.configure_toc(JSON.stringify(settings), now))
  }

  /** Remove the document's table of contents. One undo step. */
  removeToc(now: number): Outcome {
    setClock()
    return this.mutate(() => this.s.remove_toc(now))
  }

  /** Make the entries of every table of contents again. One undo step; nothing changes if they are right. */
  updateToc(now: number): Outcome {
    setClock()
    return this.mutate(() => this.s.update_toc(now))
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
    this.rev++
    this.readStructure()
    const n = this.s.page_count()
    for (let i = 0; i < n; i++) this.readPage(i)
  }

  /** Read everything again (after the core laid the document out afresh, say when a font face arrived late). */
  refreshAll(): void {
    this.rev++
    this.readStructure()
    this.readSizes()
    const n = this.s.page_count()
    for (let i = 0; i < n; i++) this.readPage(i)
  }

  /** A page number (or, `count`, the page count) at the caret. */
  insertPageField(at: Pos, count: boolean, now: number): Outcome {
    return this.mutate(() => this.s.insert_page_field(at[0], at[1], count, now))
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
    return this.mutate(() =>
      Object.keys(pending).length === 0
        ? this.s.insert(at[0], at[1], text, now)
        : this.s.insert_formatted(at[0], at[1], text, JSON.stringify(pending), now),
    )
  }

  /** The range as clipboard blocks (paragraphs, styles, lists, tables). */
  copyBlocks(a: Pos, b: Pos): Block[] {
    return JSON.parse(this.s.copy_blocks(a[0], a[1], b[0], b[1]))
  }

  /** Replace the range with clipboard blocks: one undo step. */
  pasteBlocks(a: Pos, b: Pos, blocks: Block[], now: number): Outcome {
    return this.mutate(() =>
      this.s.paste_blocks(a[0], a[1], b[0], b[1], JSON.stringify(blocks), now),
    )
  }

  /**
   * Bold (0), italic (1), underline (2), strikethrough (3), superscript (4) or
   * subscript (5) on or off over a range.
   */
  format(a: Pos, b: Pos, prop: 0 | 1 | 2 | 3 | 4 | 5, on: boolean, now: number): Outcome {
    return this.mutate(() => this.s.format(a[0], a[1], b[0], b[1], prop, on, now))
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
    const v = value === null ? '' : `${value}`
    return this.mutate(() => this.s.format_value(a[0], a[1], b[0], b[1], prop, v, now))
  }

  /** Align paragraphs `a` to `b`. */
  setAlign(a: number, b: number, align: Align, now: number): Outcome {
    return this.mutate(() => this.s.set_align(a, b, align, now))
  }

  /** Paragraph `flat`'s layout, for the paragraph dialog. */
  paraValues(flat: number): ParaValues {
    const c = this.cachedParaValues
    if (c && c.rev === this.rev && c.flat === flat) return c.v
    const v: ParaValues = JSON.parse(this.s.para_values(flat))
    this.cachedParaValues = { rev: this.rev, flat, v }
    return v
  }

  /** Change the layout of paragraphs `a` to `b`: one undo step. */
  setParagraph(a: number, b: number, change: ParaChange, now: number): Outcome {
    return this.mutate(() => this.s.set_paragraph(a, b, JSON.stringify(change), now))
  }

  /** Move paragraphs by `delta` cm (Increase and Decrease indent). */
  changeIndent(a: number, b: number, delta: number, now: number): Outcome {
    return this.mutate(() => this.s.change_indent(a, b, delta, now))
  }

  /** 12 pt of space before (or after) the paragraphs, or none where there is some. */
  toggleSpace(a: number, b: number, before: boolean, now: number): Outcome {
    return this.mutate(() => this.s.toggle_space(a, b, before, now))
  }

  /** A page break at the caret: the text after it starts a new page. */
  insertPageBreak(at: Pos, now: number): Outcome {
    return this.mutate(() => this.s.insert_page_break(at[0], at[1], now))
  }

  /** A tab at the caret. */
  insertTab(at: Pos, now: number): Outcome {
    return this.mutate(() => this.s.insert_tab(at[0], at[1], now))
  }

  /** A soft line break (`<text:line-break/>`, Shift+Enter) at the caret. */
  insertLineBreak(at: Pos, now: number): Outcome {
    return this.mutate(() => this.s.insert_line_break(at[0], at[1], now))
  }

  /** Clear direct character and paragraph formatting on `a..=b`. */
  clearFormatting(a: Pos, b: Pos, now: number): Outcome {
    return this.mutate(() => this.s.clear_formatting(a[0], a[1], b[0], b[1], now))
  }

  /** Update the named style of paragraph `at[0]` to match formatting at `at`. */
  updateStyleFromSelection(at: Pos, now: number): Outcome {
    return this.mutate(() => this.s.update_style_from_selection(at[0], at[1], now))
  }

  /** Give a range a language; at a caret, the whole paragraph. One undo step. */
  setLanguage(a: Pos, b: Pos, lang: LangChoice, now: number): Outcome {
    return this.mutate(() => this.s.set_language(a[0], a[1], b[0], b[1], lang, now))
  }

  /** The language at a caret or over a range. */
  languageAt(a: Pos, b: Pos): LangValue {
    const k = `${a[0]}:${a[1]}-${b[0]}:${b[1]}`
    const c = this.cachedLang
    if (c && c.rev === this.rev && c.k === k) return c.v
    const v: LangValue = JSON.parse(this.s.language_at(a[0], a[1], b[0], b[1]))
    this.cachedLang = { rev: this.rev, k, v }
    return v
  }

  /** The languages set in a paragraph: `[start, end, code, …]` in characters (1 da, 2 en, 3 not proofed). */
  languageRuns(flat: number): Uint32Array {
    return this.s.language_runs(flat)
  }

  /** Character formatting over a range (all of it) or at a caret. */
  charValues(a: Pos, b: Pos): CharValues {
    const k = `${a[0]}:${a[1]}-${b[0]}:${b[1]}`
    const c = this.cachedChar
    if (c && c.rev === this.rev && c.k === k) return c.v
    const v: CharValues = JSON.parse(this.s.char_values(a[0], a[1], b[0], b[1]))
    this.cachedChar = { rev: this.rev, k, v }
    return v
  }

  paraStyle(flat: number): ParaStyle | null {
    const c = this.cachedParaStyle
    if (c && c.rev === this.rev && c.flat === flat) return c.v
    const v: ParaStyle | null = JSON.parse(this.s.para_style(flat))
    this.cachedParaStyle = { rev: this.rev, flat, v }
    return v
  }

  styles(): StyleInfo[] {
    const c = this.cachedStyles
    if (c && c.rev === this.rev) return c.v
    const v: StyleInfo[] = JSON.parse(this.s.styles())
    this.cachedStyles = { rev: this.rev, v }
    return v
  }

  /** Bulleted or numbered list on paragraphs `a` to `b` (on, switch, or off). */
  toggleList(a: number, b: number, numbered: boolean, now: number): Outcome {
    return this.mutate(() => this.s.toggle_list(a, b, numbered, now))
  }

  /** Tab (`deeper`) or Shift+Tab in a list item. */
  indent(flat: number, deeper: boolean, now: number): Outcome {
    return this.mutate(() => this.s.indent(flat, deeper, now))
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

  tableInfo(flat: number): TableInfo | null {
    return JSON.parse(this.s.table_info(flat)) as TableInfo | null
  }

  deleteTable(flat: number, now: number): Outcome {
    return this.mutate(() => this.s.delete_table(flat, now))
  }

  setColumnWidths(flat: number, widths: number[], now: number): Outcome {
    return this.mutate(() => this.s.set_column_widths(flat, new Float32Array(widths), now))
  }

  toggleHeaderRow(flat: number, now: number): Outcome {
    return this.mutate(() => this.s.toggle_header_row(flat, now))
  }

  setCellStyle(
    flat: number,
    bg: string | null,
    border: string | null,
    scope: 'cell' | 'row' | 'table',
    now: number,
  ): Outcome {
    return this.mutate(() =>
      this.s.set_cell_style(flat, bg ?? undefined, border ?? undefined, scope, now),
    )
  }

  mergeCells(flat: number, dir: 'right' | 'down', now: number): Outcome {
    return this.mutate(() => this.s.merge_cells(flat, dir, now))
  }

  splitCell(flat: number, now: number): Outcome {
    return this.mutate(() => this.s.split_cell(flat, now))
  }

  insertSectionBreak(
    flat: number,
    landscape: boolean,
    restartPage: number | null,
    now: number,
  ): Outcome {
    return this.mutate(() => this.s.insert_section_break(flat, landscape, restartPage ?? 0, now))
  }

  applyDocumentMaster(spec: DocumentMasterSpec, logo: Uint8Array | null, now: number): Outcome {
    return this.mutate(() =>
      this.s.apply_document_master(JSON.stringify(spec), logo ?? undefined, now),
    )
  }

  moveSection(headingFlat: number, beforeFlat: number | null, now: number): Outcome {
    return this.mutate(() => this.s.move_section(headingFlat, beforeFlat ?? -1, now))
  }

  /** A table of `rows` by `cols` after the block holding paragraph `flat`. */
  insertTable(flat: number, rows: number, cols: number, now: number): Outcome {
    return this.mutate(() => this.s.insert_table(flat, rows, cols, now))
  }

  /** A picture (the bytes of an image file) at `at`, in the line; the caret ends after it. */
  insertPicture(at: Pos, bytes: Uint8Array, now: number): Outcome {
    return this.mutate(() => this.s.insert_picture(at[0], at[1], bytes, now))
  }

  resizePicture(flat: number, ord: number, w: number, h: number, now: number): Outcome {
    return this.mutate(() => this.s.resize_picture(flat, ord, w, h, now))
  }

  /** Trim a picture to these fractions of the whole picture; the frame keeps its scale. */
  cropPicture(flat: number, ord: number, crop: Crop, now: number): Outcome {
    return this.mutate(() =>
      this.s.crop_picture(flat, ord, crop[0], crop[1], crop[2], crop[3], now),
    )
  }

  resetCrop(flat: number, ord: number, now: number): Outcome {
    return this.mutate(() => this.s.reset_crop(flat, ord, now))
  }

  /** Turn a picture to `deg` degrees clockwise. */
  rotatePicture(flat: number, ord: number, deg: number, now: number): Outcome {
    return this.mutate(() => this.s.rotate_picture(flat, ord, deg, now))
  }

  /** Turn a picture by `delta` degrees clockwise. */
  rotatePictureBy(flat: number, ord: number, delta: number, now: number): Outcome {
    return this.mutate(() => this.s.rotate_picture_by(flat, ord, delta, now))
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
    return this.mutate(() => this.s.add_caption(flat, ord, label, above, text, now))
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
    return this.mutate(() => this.s.insert_reference(flat, offset, key, format, withWord, now))
  }

  /** The references whose target is gone: [flat, offset, text]. */
  brokenReferences(): [number, number, string][] {
    return JSON.parse(this.s.broken_references())
  }

  /** The reference at (flat, offset): null for none, 'broken', or where its target is. */
  referenceTarget(flat: number, offset: number): null | 'broken' | [number, number] {
    return JSON.parse(this.s.reference_target(flat, offset))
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
    return this.mutate(() => this.s.set_picture_alt(flat, ord, text, now))
  }

  removePicture(flat: number, ord: number, now: number): Outcome {
    return this.mutate(() => this.s.remove_picture(flat, ord, now))
  }

  /** Give a picture a placement (one undo step). */
  setPicturePlacement(
    flat: number,
    ord: number,
    mode: PictureMode,
    anchor: PictureAnchor | '',
    now: number,
  ): Outcome {
    return this.mutate(() => this.s.set_picture_placement(flat, ord, mode, anchor, now))
  }

  /** How a picture is placed; null for one placed by its file's own style. */
  picturePlacement(flat: number, ord: number): PicturePlacement | null {
    const p = JSON.parse(this.s.picture_placement(flat, ord))
    return p.mode ? p : null
  }

  /** Move a picture's anchor to a place in the text (one undo step). */
  movePicture(flat: number, ord: number, to: Pos, now: number): Outcome {
    return this.mutate(() => this.s.move_picture(flat, ord, to[0], to[1], now))
  }

  /** Nudge a wrapped picture by points (one undo step). */
  nudgePicture(flat: number, ord: number, dx: number, dy: number, now: number): Outcome {
    return this.mutate(() => this.s.nudge_picture(flat, ord, dx, dy, now))
  }

  /** Snap a picture immediately to the top or bottom of its current page. */
  snapPicturePage(flat: number, ord: number, edge: 'top' | 'bottom', now: number): Outcome {
    return this.mutate(() => this.s.snap_picture_page(flat, ord, edge, now))
  }

  /** Set or clear a picture's visual frame style preset (`"shadow"`, `"elevated"`, `"rounded"`, `"card"`, `"frame"`). */
  setPictureStyle(flat: number, ord: number, style: string | null, now: number): Outcome {
    return this.mutate(() => this.s.set_picture_style(flat, ord, style ?? undefined, now))
  }

  /** Live-drag a picture to page coordinates (coalesced into one undo step until `endPictureDrag`). */
  dragPicture(
    flat: number,
    ord: number,
    targetFlat: number,
    pageX: number,
    pageY: number,
    page: number,
    now: number,
  ): Outcome {
    return this.mutate(() => this.s.drag_picture(flat, ord, targetFlat, pageX, pageY, page, now))
  }

  /** Close an active live picture drag so the entire drag is one undo step. */
  endPictureDrag(): void {
    if (!this.readOnly) this.s.end_picture_drag()
  }

  /** The picture a `%fig{label}` stands for, if this document has it. */
  pictureForLabel(label: string): ClipPicture | null {
    const p = JSON.parse(this.s.picture_for_label(label))
    return p.frame ? p : null
  }

  /** The pictures of the body (not the header, footer or notes) paragraph `flat` has, with their pages. */
  picturesOf(flat: number): [PageImage, number][] {
    const out: [PageImage, number][] = []
    const id = this.idOf(flat)
    const pages = id ? this.imagePages.get(id) : undefined
    if (pages) {
      for (const page of pages) {
        for (const im of this.images[page] ?? [])
          if (im.p === flat && (!im.bx || im.bx.l)) out.push([im, page])
      }
    }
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

  /** Map of `"p.o"` to 1-based "Tekstboks N" number for every live text box in document order. */
  boxNumbers(): Map<string, number> {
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
    const out = new Map<string, number>()
    for (let i = 0; i < all.length; i++) {
      const b = all[i] as PageImage
      out.set(`${b.p}.${b.o}`, i + 1)
    }
    return out
  }

  /** The number N of "Tekstboks N" for a live text box: its place among the text boxes in document order (0 for none). */
  boxNumber(im: PageImage): number {
    return this.boxNumbers().get(`${im.p}.${im.o}`) ?? 0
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
    return this.mutate(() =>
      this.s.insert_text_box(at[0], at[1], o.w, o.h, o.mode, o.anchor, o.text, now),
    )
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
    return this.mutate(() => this.s.insert_note(at[0], at[1], endnote, now))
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
    return this.mutate(() => this.s.set_link(a[0], a[1], b[0], b[1], text, href, now))
  }

  /** Take the link off `a` to `b`, or, if they are the same place, off the link there. */
  removeLink(a: Pos, b: Pos, now: number): Outcome {
    return this.mutate(() => this.s.remove_link(a[0], a[1], b[0], b[1], now))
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
    return this.mutate(() => this.s.insert_row(flat, below, now))
  }

  deleteRow(flat: number, now: number): Outcome {
    return this.mutate(() => this.s.delete_row(flat, now))
  }

  insertCol(flat: number, right: boolean, now: number): Outcome {
    return this.mutate(() => this.s.insert_col(flat, right, now))
  }

  deleteCol(flat: number, now: number): Outcome {
    return this.mutate(() => this.s.delete_col(flat, now))
  }

  /**
   * Tab (Shift+Tab) in a table cell: the outcome's caret is the next
   * (previous) cell; after the last cell a row is added (`structural`).
   * `ok` is false outside tables.
   */
  tableTab(flat: number, back: boolean, now: number): Outcome {
    return this.mutate(() => this.s.table_tab(flat, back, now))
  }

  setStyle(a: number, b: number, name: string, now: number): Outcome {
    return this.mutate(() => this.s.set_style(a, b, name, now))
  }

  delete(a: Pos, b: Pos, now: number): Outcome {
    return this.mutate(() => this.s.delete(a[0], a[1], b[0], b[1], now))
  }

  /** Replace characters `a` to `b` of paragraph `flat` with `text`: one undo step. */
  replace(flat: number, a: number, b: number, text: string, now: number): Outcome {
    return this.mutate(() => this.s.replace(flat, a, b, text, now))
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
    return this.mutate(() => this.s.split(at[0], at[1], now))
  }

  undo(): Outcome {
    return this.mutate(() => this.s.undo())
  }

  redo(): Outcome {
    return this.mutate(() => this.s.redo())
  }
}
