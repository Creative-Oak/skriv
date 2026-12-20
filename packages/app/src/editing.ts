// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Editing in the owned view (ADR 0004): caret, selection, undo/redo, keyboard
// dispatch, pointer selection, clipboard, and formatting. Input surfaces live
// in `surfaces.ts` and picture/text-box interactions live in `editing-pictures.ts`.

import {
  type Block,
  blocksFromClipboard,
  blocksToHtml,
  blocksToText,
  figBlocks,
  figToken,
  isPlainText,
  rememberCopy,
} from './clipboard'
import type {
  Align,
  CharValues,
  Doc,
  DocumentMasterSpec,
  LangChoice,
  LangValue,
  LineSpec,
  LinkInfo,
  NotePara,
  Outcome,
  PageImage,
  PageNumberSettings,
  PageSetup,
  ParaChange,
  ParaValues,
  Pending,
  Pos,
  ReplaceOutcome,
  TocSettings,
  XrefFormat,
} from './core'
import { PictureController, type TextBoxOptions } from './editing-pictures'
import type { Flow } from './flow'
import type { PictureAction, PictureChoice } from './picbar'
import { isPictureFile } from './pictures'
import type { Scope } from './scope'
import { headingLevel, isMenuKey, matches, pictureNudge, type ShortcutId } from './shortcuts'
import { EditContextSurface, type Surface, TextareaSurface } from './surfaces'

export type { TextBoxOptions } from './editing-pictures'

export interface Host {
  scope: Scope
  /** No edit of any kind: the caret, selection, copy and the shortcuts that only move or search work. */
  readOnly: boolean
  /** `textarea`: the hidden-textarea input path even where EditContext exists. */
  input?: 'textarea'
  docEl: HTMLElement
  flowEl: HTMLElement
  overlay: HTMLElement
  scroller: HTMLElement
  /** Optional slot inside the floating pill bar to dock the picture toolbar. */
  pillPic?: HTMLElement
  /**
   * Floating chrome over the scroller (the typography pill, the find bar): the
   * screen y below which the top is clear and above which the bottom is clear,
   * for something spanning `x0` to `x1`. Without it the scroller's own edges.
   */
  obscured?(x0: number, x1: number): { top: number; bottom: number }
  /** After every applied edit; `touched`: paragraphs whose lines moved. */
  changed(out: Outcome, touched: Set<string>, remote?: boolean): void
  /** An edit the core refused (a locked part of the document, say). */
  refused(why: string): void
  save(): void
  /** Indsæt › Link… (its shortcut is in `shortcuts.ts`). */
  insertLink(): void
  /** Image files pasted (or dropped, at `at`): to go in at the caret. */
  pictures(files: File[], at: Pos | null): void
  /** Billede › Rotation…: ask for an angle (degrees clockwise, now `deg`). */
  rotation(deg: number): void
  /** Open the picture size and alternative-text panel. */
  picSize?(): void
  /** Indsæt › Billedtekst…: ask for the label, place and text (what is offered to start with). */
  caption(d: { label: string; above: boolean }): void
  /** Indsæt › Henvisning…: pick a target and the form of the reference. */
  reference(): void
  /** The caret or selection moved, or its formatting changed. */
  selection(): void
  /** Called deterministically when an IME composition ends (triggers deferred autosave). */
  onCompositionEnd?(): void
  /** The layout fonts: bold, italic and styles may need a face that is still coming. */
  fonts: { readonly complete: boolean; rest(): Promise<void> }
  /** Something to say to a screen reader: a formatting change, an undo (polite, not every keystroke). */
  announce(msg: string): void
  /** Right-click context menu on text or a table cell. */
  contextMenu?(x: number, y: number, inTable: boolean): void
  /** Called after rich HTML paste so the UI can offer Keep / Match style / Plain text. */
  onRichPaste?(plainText: string): void
  /** Called after live layout reflow (e.g. during picture drag) so overlays redraw at new coordinates. */
  onReflow?(): void
  /** A key before the editor's own handling (the `%` menu's arrows, Enter and Escape): true when it took it. */
  preKey?(e: KeyboardEvent): boolean
}

/** What the Tabel menu can do at the caret. */
export type TableOp =
  | 'insert'
  | 'row-above'
  | 'row-below'
  | 'delete-row'
  | 'col-left'
  | 'col-right'
  | 'delete-col'

const ALIGN_NAMES: Record<Align, string> = {
  start: 'left',
  center: 'center',
  end: 'right',
  justify: 'justified',
}

const LANGUAGE_NAMES: Record<LangChoice, string> = {
  da: 'Danish',
  en: 'English',
  zxx: 'no proofing',
  auto: 'automatic',
}

const cmp = (a: Pos, b: Pos) => a[0] - b[0] || a[1] - b[1]

/** Whether `blocks` contain a picture or cross-reference token needing `blocksToText`. */
function hasCopyTokens(blocks: Block[]): boolean {
  for (const b of blocks) {
    for (const r of b.runs ?? []) if (r.pic || r.xref) return true
    for (const row of b.table ?? []) for (const cell of row) if (hasCopyTokens(cell)) return true
  }
  return false
}

const NOT_BODY =
  /^(title|titel|subtitle|undertitel|heading|overskrift|caption|billedtekst|illustration|figure|figur|table|tabel|drawing|tegning|quotation|quote|citat|blockquote|footnote|endnote|fodnote|slutnote|header|footer|sidehoved|sidefod|index|indeks|toc|contents|indholdsfortegnelse|preformatted|forformateret|sourcecode|kildekode|code|kode|balloontext|comment|kommentar|annotation|bibliography|litteraturliste|horizontalline|marginalia)|^(list|liste)$/

const compact = (n: string) =>
  n
    .replace(/_20_/g, '')
    .replace(/[^\p{L}]/gu, '')
    .toLowerCase()

/**
 * Whether a paragraph in this style is body text, where "- " or "1. " typed
 * first may start a list.
 */
export function plainBody(
  style: { name: string | null; display: string } | null,
  level: number | null,
): boolean {
  if (!style?.name) return true
  if (level) return false
  return !NOT_BODY.test(compact(style.name)) && !NOT_BODY.test(compact(style.display))
}

interface Sel {
  anchor: Pos
  head: Pos
  before: Ids
  after: Ids
}
type Ids = [string | undefined, string | undefined]

export function bodyParagraph(
  doc: {
    paraStyle(p: number): { name: string | null; display: string } | null
    styles(): { name: string; level?: number | null }[]
  },
  p: number,
): boolean {
  const style = doc.paraStyle(p)
  const level = doc.styles().find((x) => x.name === style?.name)?.level ?? null
  return plainBody(style, level)
}

/** Declarative shortcut dispatch table for editable document actions. */
const SHORTCUT_HANDLERS: readonly [ShortcutId, (ed: Editing, now: number) => void][] = [
  ['link', (ed) => ed.host.insertLink()],
  ['bullets', (ed, now) => ed.toggleList(false, now)],
  ['numbers', (ed, now) => ed.toggleList(true, now)],
  ['redo', (ed) => ed.redo()],
  ['undo', (ed) => ed.undo()],
  ['save', (ed) => ed.host.save()],
  ['bold', (ed, now) => ed.toggle('bold', now)],
  ['italic', (ed, now) => ed.toggle('italic', now)],
  ['underline', (ed, now) => ed.toggle('underline', now)],
  ['superscript', (ed, now) => ed.toggle('superscript', now)],
  ['subscript', (ed, now) => ed.toggle('subscript', now)],
  ['alignLeft', (ed, now) => ed.align('start', now)],
  ['alignCenter', (ed, now) => ed.align('center', now)],
  ['alignRight', (ed, now) => ed.align('end', now)],
  ['justify', (ed, now) => ed.align('justify', now)],
  ['clearFormatting', (ed, now) => ed.clearFormatting(now)],
  ['formatPainter', (ed) => ed.toggleFormatPainter(false)],
]

export class Editing {
  doc: Doc
  view: Flow
  anchor: Pos = [0, 0]
  head: Pos = [0, 0]
  goalX: number | null = null
  composing: Pos | null = null
  /** Formatting chosen at the caret, for what is typed next. */
  pending: Pending = {}
  /** Format Painter: captured character formatting waiting to be brushed onto a selection. */
  private painter: { values: CharValues; locked: boolean } | null = null
  /** The core's Outcome of the latest edit (a command returns it: see `commands.ts`). */
  lastOutcome: Outcome | null = null
  /** Set while the text being applied is what the person typed (not an undo, a paste or a command). */
  typing = false
  /** Where the caret was drawn last, on screen (the `%` menu stands under it). */
  caretRect: DOMRect | null = null
  /** Until when the next paste is plain text (Shift+Ctrl/Cmd+V). */
  private plainUntil = 0
  /** For measuring: how long the core took for the last replace-all (ms). */
  lastCoreMs = 0
  readonly surface: Surface
  readonly useEC: boolean
  private readonly pics: PictureController
  private disposed = false
  private what = 'Typing'
  private solo = false
  private done: { what: string; at: number; steps?: number; sel?: Sel; n: number }[] = []
  private serial = 0
  private undone: { what: string; steps: number; sel?: Sel }[] = []
  private undoing = false
  private readonly caretEl: HTMLDivElement
  private readonly hintEl: HTMLDivElement
  private hintAt: [number, number, number] | null = null
  private rects: HTMLElement[] = []
  private blinkTimer = 0
  /** Cached layout metrics updated in `measure()` to avoid forced reflows per keystroke. */
  private frame = { left: 0, top: 0, docLeft: 0, docTop: 0 }
  private scrollerView = { top: 0, bottom: 0, height: 0 }
  private cachedDocRect = new DOMRect(0, 0, 0, 0)

  constructor(
    readonly host: Host,
    doc: Doc,
    view: Flow,
  ) {
    this.doc = doc
    this.view = view
    const ownerDoc = host.scope.document
    this.caretEl = ownerDoc.createElement('div')
    this.caretEl.className = 'caret'
    this.hintEl = ownerDoc.createElement('div')
    this.hintEl.className = 'caret-hint'
    this.hintEl.textContent = 'Type % for commands'
    this.hintEl.hidden = true
    host.overlay.append(this.caretEl, this.hintEl)

    this.pics = new PictureController(this)
    view.onChip = (im) => this.selectPicture(im)
    this.useEC = 'EditContext' in window && host.input !== 'textarea'
    this.surface = this.useEC ? new EditContextSurface(this) : new TextareaSurface(this)
    host.scope.root.dataset.input = this.surface.name
    if (this.useEC) host.flowEl.addEventListener('keydown', (e) => this.onKey(e))
    this.mouse()
    this.clipboard()
    this.surface.el.addEventListener('focus', () => this.refreshHint())
    this.surface.el.addEventListener('blur', () => this.refreshHint())
    host.scope.on(host.scope.window, 'resize', () => this.measure())
    host.scroller.addEventListener('scroll', () => this.measure(), { passive: true })
    this.measure()
  }

  /** A new document (or the same, re-rendered): caret to its start. */
  reset(doc: Doc, view: Flow): void {
    this.doc = doc
    this.view = view
    view.onChip = (im) => this.selectPicture(im)
    this.composing = null
    this.pics.reset()
    this.pending = {}
    this.done = []
    this.undone = []
    this.measure()
    const first = Math.max(
      0,
      doc.paras.findIndex((p) => !p.locked && !p.hidden),
    )
    this.select([first, 0], [first, 0], false, false)
  }

  /** Cached bounding rect of `docEl` (avoids forced layout reads inside `surface.place()`). */
  docRect(): DOMRect {
    return this.cachedDocRect
  }

  measure(): void {
    if (this.disposed) return
    const s = this.host.scroller
    const r = s.getBoundingClientRect()
    this.scrollerView.top = r.top
    this.scrollerView.bottom = r.bottom
    this.scrollerView.height = r.height
    this.frame.left = r.left + s.clientLeft - s.scrollLeft
    this.frame.top = r.top + s.clientTop - s.scrollTop
    this.frame.docLeft = this.host.docEl.offsetLeft
    this.frame.docTop = this.host.docEl.offsetTop
    const docLeft = this.frame.left + this.frame.docLeft
    const docTop = this.frame.top + this.frame.docTop
    this.cachedDocRect = new DOMRect(
      docLeft,
      docTop,
      this.host.docEl.offsetWidth,
      this.host.docEl.offsetHeight,
    )
  }

  get readOnly(): boolean {
    return this.host.readOnly
  }

  setReadOnly(skipDraw = false): void {
    this.surface.setEditable(!this.readOnly)
    this.pics.setReadOnly(this.readOnly)
    if (!skipDraw) this.draw(false)
  }

  /** The editor is destroyed: clear timers, detach surface, cancel drags/crop. */
  dispose(): void {
    if (this.disposed) return
    this.disposed = true
    clearTimeout(this.blinkTimer)
    this.pics.dispose()
    this.surface.dispose()
  }

  collapsed(): boolean {
    return cmp(this.anchor, this.head) === 0
  }

  ordered(): [Pos, Pos] {
    return cmp(this.anchor, this.head) <= 0 ? [this.anchor, this.head] : [this.head, this.anchor]
  }

  focus(): void {
    this.surface.focus()
  }

  // ------------------------------------------------------------- drawing

  /** Caret and selection; scrolls the caret into view unless told not to. */
  draw(scroll = true): void {
    if (this.disposed) return
    const { overlay } = this.host
    for (const r of this.rects) r.remove()
    this.rects.length = 0
    if (!this.caretEl.isConnected) overlay.append(this.caretEl)
    if (!this.hintEl.isConnected) overlay.append(this.hintEl)
    this.hintAt = null
    if (!this.collapsed()) {
      const [a, b] = this.ordered()
      this.addRects(this.doc.selectionRects(a, b), 'sel')
    }
    const comp = this.composing
    if (comp && cmp(comp, this.head) < 0)
      this.addRects(this.doc.selectionRects(comp, this.head), 'comp')
    const pic = this.pics.draw()
    this.caretEl.style.visibility = pic ? 'hidden' : ''
    const c = this.doc.locate(this.head[0], this.head[1])
    if (c.length < 5) {
      this.refreshHint()
      this.host.selection()
      return
    }
    const geo = this.doc.geo
    const [page, , x, y, h] = c as unknown as number[]
    const left = (x as number) * geo.px
    const top = geo.pageTop(page as number) + (y as number) * geo.px
    const height = (h as number) * geo.px
    this.hintAt = [left, top, height]
    this.refreshHint()
    Object.assign(this.caretEl.style, {
      left: `${left}px`,
      top: `${top}px`,
      height: `${height}px`,
    })
    this.caretEl.classList.remove('blink')
    clearTimeout(this.blinkTimer)
    this.blinkTimer = setTimeout(() => {
      if (!this.disposed) this.caretEl.classList.add('blink')
    }, 500) as unknown as number
    const f = this.frame
    const rect = new DOMRect(f.left + f.docLeft + left, f.top + f.docTop + top, 1, height)
    if (scroll) {
      this.reveal(rect)
      rect.x = f.left + f.docLeft + left
      rect.y = f.top + f.docTop + top
    }
    this.caretRect = rect
    this.surface.place(rect)
    this.surface.mirror()
    this.host.selection()
  }

  private refreshHint(): void {
    if (this.disposed) return
    const at = this.hintAt
    const p = this.head[0]
    const para = this.doc.paras[p]
    const show =
      !!at &&
      this.collapsed() &&
      !this.composing &&
      this.canEditHere() &&
      !this.selectedPicture() &&
      this.surface.el.ownerDocument.activeElement === this.surface.el &&
      !!para &&
      !para.locked &&
      para.h === 0 &&
      this.doc.text(p) === '' &&
      this.doc.listKind(p) === 'none' &&
      !this.doc.inTable(p) &&
      !this.doc.noteOf(p) &&
      !this.inHeaderFooter() &&
      this.state().align === 'start'
    this.hintEl.hidden = !show
    if (!show || !at) return
    Object.assign(this.hintEl.style, {
      left: `${at[0] + 6}px`,
      top: `${at[1]}px`,
      height: `${at[2]}px`,
      lineHeight: `${at[2]}px`,
    })
  }

  private reveal(rect: DOMRect): void {
    const s = this.host.scroller
    const view = this.scrollerView
    if (view.height === 0) this.measure()
    const cover = this.host.obscured?.(rect.left, rect.right)
    const top = Math.max(view.top, cover?.top ?? view.top) + 8
    const bottom = Math.min(view.bottom - 48, (cover?.bottom ?? view.bottom) - 16)
    if (rect.top < top) s.scrollTop -= top - rect.top + view.height / 4
    else if (rect.bottom > bottom) s.scrollTop += rect.bottom - bottom + view.height / 4
    else return
    this.measure()
  }

  private addRects(rs: Float32Array | number[], cls: string): void {
    const ownerDoc = this.host.scope.document
    const geo = this.doc.geo
    for (let i = 0; i + 4 < rs.length; i += 5) {
      const el = ownerDoc.createElement('div')
      el.className = cls
      const page = rs[i] as number
      Object.assign(el.style, {
        left: `${(rs[i + 1] as number) * geo.px}px`,
        top: `${geo.pageTop(page) + (rs[i + 2] as number) * geo.px}px`,
        width: `${(rs[i + 3] as number) * geo.px}px`,
        height: `${(rs[i + 4] as number) * geo.px}px`,
      })
      this.host.overlay.append(el)
      this.rects.push(el)
    }
  }

  // ------------------------------------------------------------- pictures (delegated)

  selectedPicture(): { im: PageImage; page: number } | null {
    return this.pics.selected()
  }

  isCropping(): boolean {
    return this.pics.crop.active
  }

  selectPicture(im: PageImage): void {
    this.pics.select(im)
  }

  enterBox(im: PageImage): void {
    this.pics.enterBox(im)
  }

  leaveBox(): boolean {
    return this.pics.leaveBox()
  }

  resizePicture(im: PageImage, w: number, h: number, now: number): void {
    this.pics.resize(im, w, h, now)
  }

  setPictureAlt(im: PageImage, text: string, now: number): void {
    this.pics.setAlt(im, text, now)
  }

  placePicture(c: PictureChoice, now: number): void {
    this.pics.place(c, now)
  }

  setPictureStyle(style: string | null, now: number): void {
    this.pics.setStyle(style, now)
  }

  pictureLookState(): { cropped: boolean; turned: boolean } | null {
    return this.pics.lookState()
  }

  pictureAction(a: PictureAction): void {
    this.pics.action(a)
  }

  rotatePictureTo(deg: number): void {
    this.pics.rotateTo(deg)
  }

  beginCrop(): void {
    this.pics.beginCrop()
  }

  openPictureMenu(x: number, y: number): void {
    this.pics.openMenu(x, y)
  }

  insertPicture(bytes: Uint8Array, at: Pos | null, now: number): PageImage | null {
    return this.pics.insertPicture(bytes, at, now)
  }

  insertTextBox(at: Pos | null, opts: TextBoxOptions, now: number): PageImage | null {
    return this.pics.insertTextBox(at, opts, now)
  }

  /** Named edit helper used by `PictureController` and internal edits. */
  namedEdit(what: string, f: () => Outcome): boolean {
    this.named(what)
    return this.edit(f)
  }

  /** An edit of a picture that leaves the selection where it was; returns whether applied. */
  keepPicture(what: string, f: () => Outcome): boolean {
    this.named(what)
    return this.keep(f, this.anchor, this.head)
  }

  /** Apply one live frame of a picture drag (records a single undo entry on `firstStep`). */
  liveDragStep(
    f: () => Outcome,
    firstStep: boolean,
  ): { out: Outcome; touched: Set<string> } | null {
    if (this.readOnly) return null
    const out = f()
    this.lastOutcome = out
    if (!out.ok) return null
    if (firstStep) {
      this.named('Move picture')
      this.solo = true
      this.record()
    }
    const before = this.doc.pages.length
    const touched = this.doc.absorb(out)
    if (out.structural || this.doc.notesChanged) this.view.reconcile()
    this.view.update(touched, before !== out.pages)
    this.host.onReflow?.()
    this.anchor = out.caret
    this.head = out.caret
    this.goalX = null
    return { out, touched }
  }

  /** Notify host after a live drag finishes so autosave, outline, and status catch up. */
  finishLiveDrag(out: Outcome, touched: Set<string>): void {
    this.host.changed(out, touched)
  }

  select(a: Pos, h: Pos = a, keepGoal = false, scroll = true): void {
    h = this.doc.clamp(a, h)
    this.pics.sel = null
    if (this.doc.hfPage >= 0 && h[0] < this.doc.hfBase) this.doc.setHfPage(-1)
    if (cmp(a, this.anchor) !== 0 || cmp(h, this.head) !== 0) this.pending = {}
    this.anchor = a
    this.head = h
    if (!keepGoal) this.goalX = null
    this.surface.sync()
    this.draw(scroll)
  }

  // ------------------------------------------------------------- editing

  apply(out: Outcome): boolean {
    this.lastOutcome = out
    if (!out.ok) {
      this.what = 'Typing'
      this.solo = false
      this.host.refused(out.error ?? '')
      return false
    }
    this.record()
    this.pics.sel = null
    const before = this.doc.pages.length
    const touched = this.doc.absorb(out)
    if (out.structural || this.doc.notesChanged) this.view.reconcile()
    this.view.update(touched, before !== out.pages)
    this.host.onReflow?.()
    this.anchor = out.caret
    this.head = out.caret
    this.goalX = null
    this.host.changed(out, touched)
    return true
  }

  edit(f: () => Outcome): boolean {
    if (this.readOnly) return this.refuseReadOnly()
    if (!this.apply(f())) return false
    this.surface.sync()
    this.draw()
    return true
  }

  private refuseReadOnly(): false {
    this.what = 'Typing'
    this.solo = false
    this.host.refused('read-only')
    return false
  }

  applyRemote(out: Outcome): void {
    this.pics.sel = null
    const before = this.doc.pages.length
    const touched = this.doc.absorb(out)
    if (out.structural || this.doc.notesChanged) this.view.reconcile()
    this.view.update(touched, before !== out.pages)
    this.host.changed(out, touched, true)
  }

  private record(): void {
    const what = this.what
    const solo = this.solo
    this.what = 'Typing'
    this.solo = false
    if (this.undoing) return
    this.undone = []
    const now = performance.now()
    const top = this.done[this.done.length - 1]
    const burst = !solo && (what === 'Typing' || what === 'Deletion')
    if (top && burst && top.what === what && now - top.at <= 1000) top.at = now
    else this.done.push({ what, at: now, steps: 1, n: ++this.serial })
    if (this.done.length > 200) this.done.shift()
  }

  private named(what: string): void {
    this.what = what
  }

  deleteSelection(now: number): boolean {
    if (this.collapsed()) return false
    const [a, b] = this.ordered()
    this.named('Deletion')
    this.edit(() => this.doc.delete(a, b, now))
    return true
  }

  replaceRange(flat: number, a: number, b: number, text: string, now: number): void {
    this.named('Spelling')
    this.edit(() => this.doc.replace(flat, a, b, text, now))
  }

  replaceAll(ranges: [number, number, number][], text: string, now: number): ReplaceOutcome | null {
    this.named('Replace')
    let res: ReplaceOutcome | null = null
    this.edit(() => {
      const t0 = performance.now()
      res = this.doc.replaceAll(ranges, text, now)
      this.lastCoreMs = performance.now() - t0
      return res
    })
    return res
  }

  replaceEach(
    ranges: [number, number, number][],
    texts: string[],
    now: number,
  ): ReplaceOutcome | null {
    this.named('Replace')
    let res: ReplaceOutcome | null = null
    this.edit(() => {
      const t0 = performance.now()
      res = this.doc.replaceEach(ranges, texts, now)
      this.lastCoreMs = performance.now() - t0
      return res
    })
    return res
  }

  get inputEl(): HTMLElement {
    return this.surface.el
  }

  compound(what: string, f: () => void): void {
    const start = this.serial
    f()
    let first = this.done.length
    while (first > 0 && (this.done[first - 1]?.n ?? 0) > start) first--
    const made = this.done.splice(first)
    if (made.length === 0) return
    const steps = made.reduce((k, m) => k + (m.steps ?? 1), 0)
    this.done.push({ what, at: performance.now(), steps, n: ++this.serial })
  }

  removeText(flat: number, a: number, b: number, now: number): boolean {
    this.named('Command')
    return this.edit(() => this.doc.delete([flat, a], [flat, b], now))
  }

  insertFigure(label: string, now: number): boolean {
    const figs = figBlocks(figToken(label), (l) => this.doc.pictureForLabel(l))
    if (!figs) return false
    this.pasteBlocks(figs, now, figToken(label))
    return true
  }

  insertBoxToken(label: string, now: number): boolean {
    const token = `%tekstboks{${label.replace(/[{}\n\r]/g, ' ').trim()}}`
    const blocks = figBlocks(token, (l, box) =>
      box ? this.doc.boxForLabel(l) : this.doc.pictureForLabel(l),
    )
    if (!blocks) return false
    this.pasteBlocks(blocks, now, token)
    return true
  }

  linkTo(href: string, now: number): boolean {
    const check = this.doc.checkLink(href)
    if ('error' in check) {
      this.host.announce('Address cannot be used as a link')
      return false
    }
    const [a, b] = this.ordered()
    const text = this.collapsed() ? check.href : a[0] === b[0] ? this.selectedText() : ''
    return this.setLink(a, b, text, check.href, now)
  }

  autoformatList(now: number): boolean {
    if (this.readOnly || this.composing || !this.collapsed()) return false
    const [p, o] = this.head
    if (o < 2 || o > 3) return false
    const marker = this.doc.text(p).slice(0, o)
    const kind = /^[-*] $/.test(marker) ? 'bullet' : /^1[.)] $/.test(marker) ? 'number' : null
    if (!kind) return false
    if (this.doc.listKind(p) !== 'none' || this.doc.inTable(p)) return false
    if (!bodyParagraph(this.doc, p)) return false
    let done = false
    this.compound('List', () => {
      if (!this.removeText(p, 0, o, now)) return
      this.named('List')
      if (this.toggleList(kind === 'number', now)) done = true
      else this.undo()
    })
    return done
  }

  typeText(text: string, now: number): void {
    this.deleteSelection(now)
    this.edit(() => this.insertAt(this.head, text, now))
  }

  insertAt(at: Pos, text: string, now: number): Outcome {
    return this.doc.insert(at, text, now, this.pending)
  }

  toggle(
    prop: 'bold' | 'italic' | 'underline' | 'strike' | 'superscript' | 'subscript',
    now: number,
  ): void {
    const lines = prop !== 'bold' && prop !== 'italic'
    if (!lines && this.waitForFaces(() => this.toggle(prop, performance.now()))) return
    const idx = (
      { bold: 0, italic: 1, underline: 2, strike: 3, superscript: 4, subscript: 5 } as const
    )[prop]
    const name = {
      bold: 'Bold',
      italic: 'Italic',
      underline: 'Underline',
      strike: 'Strikethrough',
      superscript: 'Superscript',
      subscript: 'Subscript',
    }[prop]
    const at = this.wordAtCaret()
    if (this.collapsed() && !at) {
      const s = this.state()
      const current = s[prop]
      const other =
        prop === 'superscript' ? 'subscript' : prop === 'subscript' ? 'superscript' : null
      const pending = { ...this.pending, [prop]: !current }
      if (other && !current) delete pending[other]
      this.pending = pending
      this.host.selection()
      this.host.announce(`${name} ${current ? 'off' : 'on'}`)
      return
    }
    const [a, b] = at ?? this.ordered()
    const on = !this.doc.charValues(a, b)[prop]
    this.named(name)
    if (this.keep(() => this.doc.format(a, b, idx, on, now), this.anchor, this.head))
      this.host.announce(`${name} ${on ? 'on' : 'off'}`)
  }

  /**
   * Wait for layout fonts to finish loading, guarding against disposal,
   * document switch, or read-only change before re-running `again`.
   */
  private waitForFaces(again: () => void): boolean {
    if (this.host.fonts.complete) return false
    const targetDoc = this.doc
    const targetAnchor = this.anchor
    const targetHead = this.head
    const targetOutcome = this.lastOutcome
    this.host.announce('Loading fonts…')
    this.host.fonts.rest().then(
      () => {
        if (this.disposed || this.doc !== targetDoc || this.readOnly) return
        if (
          this.lastOutcome !== targetOutcome ||
          cmp(this.anchor, targetAnchor) ||
          cmp(this.head, targetHead)
        ) {
          this.host.announce('Selection changed. Try again.')
          return
        }
        again()
      },
      () => {
        if (!this.disposed) this.host.announce('Could not load fonts')
      },
    )
    return true
  }

  private wordAtCaret(): [Pos, Pos] | null {
    if (!this.collapsed()) return null
    const [p, o] = this.head
    const text = [...this.doc.text(p)]
    let s = o
    let t = o
    while (s > 0 && /[\p{L}\p{N}]/u.test(text[s - 1] ?? '')) s--
    while (t < text.length && /[\p{L}\p{N}]/u.test(text[t] ?? '')) t++
    return s < o && o < t
      ? [
          [p, s],
          [p, t],
        ]
      : null
  }

  setValue(
    prop: 'size' | 'color' | 'background' | 'font',
    value: number | string | null,
    now: number,
  ): void {
    if (prop === 'font' && this.waitForFaces(() => this.setValue(prop, value, performance.now())))
      return
    const at = this.wordAtCaret()
    if (this.collapsed() && !at) {
      this.pending = { ...this.pending, [prop]: value }
      this.host.selection()
      return
    }
    const [a, b] = at ?? this.ordered()
    const [idx, name] = (
      {
        size: [0, 'Font size'],
        color: [1, 'Color'],
        background: [2, 'Highlight'],
        font: [3, 'Font'],
      } as const
    )[prop]
    this.named(name)
    this.keep(() => this.doc.formatValue(a, b, idx, value, now), this.anchor, this.head)
  }

  align(align: Align, now: number): void {
    const [a, b] = this.ordered()
    this.named('Alignment')
    if (this.keep(() => this.doc.setAlign(a[0], b[0], align, now), this.anchor, this.head))
      this.host.announce(`Alignment: ${ALIGN_NAMES[align]}`)
  }

  paragraph(change: ParaChange, what: string, now: number): boolean {
    const [a, b] = this.ordered()
    this.named(what)
    const ok = this.keep(
      () => this.doc.setParagraph(a[0], b[0], change, now),
      this.anchor,
      this.head,
    )
    if (ok) this.host.announce(what)
    return ok
  }

  lineSpacing(spec: LineSpec | null, now: number): void {
    const text = !spec
      ? 'Line spacing from style'
      : spec.kind === 'percent'
        ? `Line spacing ${spec.value === 100 ? 'single' : spec.value / 100}`
        : `Line spacing ${spec.kind === 'exact' ? 'exactly' : 'at least'} ${spec.value} pt`
    this.paragraph({ line: spec }, text, now)
  }

  indentBy(increase: boolean, now: number): void {
    const [a, b] = this.ordered()
    if (this.doc.listKind(a[0]) !== 'none') {
      this.named('Indentation')
      this.keep(() => this.doc.indent(a[0], increase, now), this.anchor, this.head)
      return
    }
    this.named('Indentation')
    const ok = this.keep(
      () => this.doc.changeIndent(a[0], b[0], increase ? 1.25 : -1.25, now),
      this.anchor,
      this.head,
    )
    if (ok) this.host.announce(increase ? 'Indentation increased' : 'Indentation decreased')
    else if (!increase) this.host.announce('No indentation to remove')
  }

  spaceAround(before: boolean, now: number): void {
    const [a, b] = this.ordered()
    const had = this.paraValues()?.[before ? 'before' : 'after'] ?? 0
    const what = `${had > 0 ? 'Removed' : 'Added'} space ${before ? 'before' : 'after'} paragraph`
    this.named('Spacing')
    if (this.keep(() => this.doc.toggleSpace(a[0], b[0], before, now), this.anchor, this.head))
      this.host.announce(what)
  }

  paraValues(): ParaValues | null {
    return this.doc.paraValues(this.ordered()[0][0])
  }

  pageBreak(now: number): void {
    this.deleteSelection(now)
    this.named('Page break')
    if (this.edit(() => this.doc.insertPageBreak(this.head, now)))
      this.host.announce('Page break inserted')
  }

  tab(now: number): void {
    this.deleteSelection(now)
    this.named('Tab')
    this.edit(() => this.doc.insertTab(this.head, now))
  }

  setLanguage(lang: LangChoice, now: number): void {
    const [a, b] = this.ordered()
    this.named('Language')
    if (this.keep(() => this.doc.setLanguage(a, b, lang, now), this.anchor, this.head))
      this.host.announce(`Language: ${LANGUAGE_NAMES[lang]}`)
  }

  language(): LangValue {
    const [a, b] = this.ordered()
    return this.doc.languageAt(a, b)
  }

  pageField(count: boolean, now: number): void {
    this.deleteSelection(now)
    this.named(count ? 'Page count' : 'Page number')
    if (this.edit(() => this.doc.insertPageField(this.head, count, now)))
      this.host.announce(count ? 'Page count inserted' : 'Page number inserted')
  }

  insertToc(now: number): boolean {
    this.named('Table of contents')
    const ok = this.edit(() => this.doc.insertToc(this.head, now))
    if (ok) this.host.announce('Table of contents inserted')
    return ok
  }

  insertTocWith(settings: TocSettings, now: number): boolean {
    this.named('Table of contents')
    const ok = this.edit(() => this.doc.insertTocWith(this.head, settings, now))
    if (ok) this.host.announce('Table of contents inserted')
    return ok
  }

  configureToc(settings: TocSettings, now: number): boolean {
    this.named('Table of contents')
    const ok = this.edit(() => this.doc.configureToc(settings, now))
    if (ok) this.host.announce('Table of contents updated')
    return ok
  }

  removeToc(now: number): boolean {
    this.named('Remove table of contents')
    const ok = this.edit(() => this.doc.removeToc(now))
    if (ok) this.host.announce('Table of contents removed')
    return ok
  }

  inToc(): boolean {
    return this.doc.tocAt(this.head[0])
  }

  updateToc(now: number): boolean {
    this.named('Update table of contents')
    const ok = this.keep(() => this.doc.updateToc(now), this.anchor, this.head)
    if (ok) this.host.announce('Table of contents updated')
    return ok
  }

  private captionSubject(): { flat: number; ord: number } | null {
    const pic = this.selectedPicture()
    if (pic) return { flat: pic.im.p, ord: pic.im.o }
    return this.doc.inTable(this.head[0]) ? { flat: this.head[0], ord: -1 } : null
  }

  captionState(): true | string {
    if (this.readOnly) return 'The document is read-only'
    const sub = this.captionSubject()
    if (!sub) return 'Select a picture or text box, or place the cursor in a table'
    return this.doc.captionDefaults(sub.flat, sub.ord) ? true : 'Already has a caption'
  }

  openCaption(): void {
    const sub = this.captionSubject()
    const d = sub && this.doc.captionDefaults(sub.flat, sub.ord)
    if (!d || this.readOnly) return
    this.host.caption(d)
  }

  addCaption(label: string, above: boolean, text: string, now: number): boolean {
    const sub = this.captionSubject()
    if (!sub) return false
    this.named('Caption')
    const ok = this.edit(() => this.doc.addCaption(sub.flat, sub.ord, label, above, text, now))
    if (ok) this.host.announce(`Caption inserted: ${label}`)
    return ok
  }

  insertReference(key: string, format: XrefFormat, withWord: boolean, now: number): boolean {
    this.deleteSelection(now)
    this.named('Cross-reference')
    const ok = this.edit(() =>
      this.doc.insertReference(this.head[0], this.head[1], key, format, withWord, now),
    )
    if (ok) this.host.announce('Cross-reference inserted')
    return ok
  }

  followReference(at: Pos): boolean {
    const t = this.doc.referenceTarget(at[0], at[1])
    if (t === null) return false
    if (t === 'broken') {
      this.host.announce('This reference points to something that no longer exists')
      return true
    }
    this.select(t)
    this.focus()
    this.host.announce('Jumped to reference target')
    return true
  }

  brokenReferences(): [number, number, string][] {
    return this.doc.brokenReferences()
  }

  goToReference(flat: number, offset: number): void {
    this.select([flat, offset])
    this.focus()
  }

  dateTime(id: string, auto: boolean, now: number): void {
    this.deleteSelection(now)
    this.named(auto ? 'Date and time' : 'Date')
    if (this.edit(() => this.doc.insertDateTime(this.head, id, auto, now)))
      this.host.announce(auto ? 'Date inserted as auto-updating field' : 'Date inserted')
  }

  pageSetup(): PageSetup | null {
    const w = this.doc.hfPage >= 0 ? { page: this.doc.hfPage } : this.doc.where(this.head[0])
    return this.doc.pageSetup(this.doc.pageStyle(w?.page ?? 0))
  }

  setPageSetup(setup: PageSetup, now: number): boolean {
    this.named('Page setup')
    return this.edit(() => this.doc.setPageSetup(setup.style, setup, now))
  }

  pageNumberSettings(): PageNumberSettings | null {
    const w = this.doc.hfPage >= 0 ? { page: this.doc.hfPage } : this.doc.where(this.head[0])
    return this.doc.pageNumberSettings(this.doc.pageStyle(w?.page ?? 0))
  }

  setPageNumberSettings(settings: PageNumberSettings, now: number): boolean {
    this.named('Page numbers')
    return this.edit(() => this.doc.setPageNumberSettings(settings.style, settings, now))
  }

  toggleList(numbered: boolean, now: number): boolean {
    const [a, b] = this.ordered()
    this.named('List')
    if (!this.keep(() => this.doc.toggleList(a[0], b[0], numbered, now), this.anchor, this.head))
      return false
    const kind = this.doc.listKind(this.head[0])
    this.host.announce(
      kind === 'bullet' ? 'Bulleted list' : kind === 'number' ? 'Numbered list' : 'Not a list',
    )
    return true
  }

  insertTable(rows: number, cols: number, now: number): boolean {
    this.named('Table')
    return this.edit(() => this.doc.insertTable(this.head[0], rows, cols, now))
  }

  tableEdit(op: TableOp, now: number): void {
    const f = this.head[0]
    const d = this.doc
    this.named('Table')
    this.edit(() => {
      switch (op) {
        case 'insert':
          return d.insertTable(f, 3, 3, now)
        case 'row-above':
          return d.insertRow(f, false, now)
        case 'row-below':
          return d.insertRow(f, true, now)
        case 'delete-row':
          return d.deleteRow(f, now)
        case 'col-left':
          return d.insertCol(f, false, now)
        case 'col-right':
          return d.insertCol(f, true, now)
        case 'delete-col':
          return d.deleteCol(f, now)
      }
    })
  }

  insertNote(endnote: boolean, now: number): NotePara | null {
    this.deleteSelection(now)
    this.named(endnote ? 'Endnote' : 'Footnote')
    if (!this.edit(() => this.doc.insertNote(this.head, endnote, now))) return null
    const [flat, off] = this.head
    const k = this.doc.noteAt(flat, off)
    const n = this.doc.noteParas.find(
      (p) => p.note[0] === flat && p.note[1] === k && p.note[2] === 0,
    )
    if (!n) return null
    this.select([n.flat, 0])
    return n
  }

  citedNote(): NotePara | undefined {
    const [flat, off] = this.head
    if (this.doc.noteOf(flat)) return undefined
    const k = this.doc.noteAt(flat, off)
    if (k < 0) return undefined
    return this.doc.noteParas.find((p) => p.note[0] === flat && p.note[1] === k && p.note[2] === 0)
  }

  goToNote(n: NotePara): void {
    const [, last] = this.doc.region(n.flat)
    this.select([last, this.doc.length(last)])
    this.focus()
  }

  backToCitation(): void {
    const n = this.doc.noteOf(this.head[0])
    if (!n) return
    this.select([n.note[0], n.at + [...n.label].length])
    this.focus()
  }

  // ------------------------------------------------------------- links

  linkTarget(): {
    a: Pos
    b: Pos
    text: string
    href: string
    link: boolean
    several: boolean
  } {
    const [a, b] = this.ordered()
    if (cmp(a, b) !== 0) {
      const several = a[0] !== b[0]
      const l = several ? null : this.doc.linkAt([a[0], a[1] + 1])
      const inside = !!l && l.from <= a[1] && l.to >= b[1]
      return {
        a,
        b,
        text: several ? '' : this.selectedText(),
        href: inside && l ? l.href : '',
        link: inside,
        several,
      }
    }
    const l = this.doc.linkAt(a)
    if (l)
      return {
        a: [a[0], l.from],
        b: [a[0], l.to],
        text: l.text,
        href: l.href,
        link: true,
        several: false,
      }
    return { a, b, text: '', href: '', link: false, several: false }
  }

  canEditHere(): boolean {
    return !this.readOnly && this.doc.s.editable(this.head[0])
  }

  setLink(a: Pos, b: Pos, text: string, href: string, now: number): boolean {
    this.named('Link')
    const ok = this.edit(() => this.doc.setLink(a, b, text, href, now))
    if (!ok) return false
    const l = this.doc.linkAt(this.head)
    this.host.announce(l ? `Link to ${l.href}` : 'Link inserted')
    return true
  }

  removeLink(now: number): boolean {
    const [a, b] = this.ordered()
    this.named('Remove link')
    const ok = this.keep(() => this.doc.removeLink(a, b, now), this.anchor, this.head)
    if (ok) this.host.announce('Link removed')
    return ok
  }

  linkUnder(e: { clientX: number; clientY: number }): LinkInfo | null {
    const p = this.posAt(e)
    if (!p) return null
    const link = this.doc.linkAt(p)
    if (!link) return null
    const r = this.host.docEl.getBoundingClientRect()
    const w = this.view.toPage(e.clientX - r.left, e.clientY - r.top)
    const rs = this.doc.s.selection_rects(p[0], link.from, p[0], link.to)
    for (let i = 0; i + 4 < rs.length; i += 5) {
      const [pg, x, y, wd, h] = [rs[i], rs[i + 1], rs[i + 2], rs[i + 3], rs[i + 4]] as number[]
      if (
        pg === w.page &&
        w.x >= (x as number) &&
        w.x <= (x as number) + (wd as number) &&
        w.y >= (y as number) &&
        w.y <= (y as number) + (h as number)
      )
        return link
    }
    return null
  }

  openLink(link: LinkInfo): boolean {
    if (link.internal) {
      const at = this.doc.bookmark(link.href.slice(1))
      if (!at) {
        this.host.announce('Bookmark not found')
        return false
      }
      this.select(at)
      this.focus()
      this.host.announce('Jumped to bookmark')
      return true
    }
    if (!link.safe) {
      this.host.announce('Cannot open link: only http, https, and mailto are supported')
      return false
    }
    const a = this.host.scope.document.createElement('a')
    a.href = link.href
    a.rel = 'noopener noreferrer'
    if (!link.href.toLowerCase().startsWith('mailto:')) a.target = '_blank'
    a.click()
    return true
  }

  setStyle(name: string, now: number): void {
    if (this.waitForFaces(() => this.setStyle(name, performance.now()))) return
    const [a, b] = this.ordered()
    this.named('Style')
    if (!this.keep(() => this.doc.setStyle(a[0], b[0], name, now), this.anchor, this.head)) return
    this.host.announce(this.doc.paraStyle(this.head[0])?.display || name)
  }

  /** Clear direct character and paragraph formatting back to the named style. */
  clearFormatting(now: number): void {
    const [a, b] = this.ordered()
    this.pending = {}
    this.named('Clear formatting')
    if (this.keep(() => this.doc.clearFormatting(a, b, now), this.anchor, this.head))
      this.host.announce('Formatting cleared')
  }

  /** Update the current paragraph's named style to match direct formatting here. */
  updateStyleFromSelection(now: number): void {
    this.named('Update style')
    if (
      this.keep(() => this.doc.updateStyleFromSelection(this.head, now), this.anchor, this.head)
    ) {
      const display = this.doc.paraStyle(this.head[0])?.display || 'Style'
      this.host.announce(`Updated ${display} to match selection`)
    }
  }

  /** Insert a soft line break (`Shift+Enter`, `<text:line-break/>`). */
  insertLineBreak(now: number): void {
    if (!this.collapsed()) this.deleteSelection(now)
    this.named('Line break')
    this.edit(() => this.doc.insertLineBreak(this.head, now))
  }

  /** Toggle Format Painter: captures current character formatting; next selection applies it. */
  toggleFormatPainter(locked = false): void {
    if (this.painter && !locked) {
      this.clearFormatPainter()
      return
    }
    this.painter = { values: this.state(), locked }
    this.host.docEl.dataset.painter = 'on'
    this.host.selection()
    this.host.announce('Format painter on — select text to apply formatting, or press Escape')
  }

  clearFormatPainter(): void {
    if (!this.painter) return
    this.painter = null
    delete this.host.docEl.dataset.painter
    this.host.selection()
  }

  isFormatPainting(): boolean {
    return this.painter !== null
  }

  private applyFormatPainter(now: number): void {
    const p = this.painter
    if (!p || this.readOnly) return
    const at = this.collapsed() ? this.wordAtCaret() : this.ordered()
    if (!at) {
      if (!p.locked) this.clearFormatPainter()
      return
    }
    const [a, b] = at
    const v = p.values
    this.named('Apply formatting')
    this.doc.format(a, b, 0, !!v.bold, now)
    this.doc.format(a, b, 1, !!v.italic, now)
    this.doc.format(a, b, 2, !!v.underline, now)
    this.doc.format(a, b, 3, !!v.strike, now)
    if (v.superscript) this.doc.format(a, b, 4, true, now)
    else if (v.subscript) this.doc.format(a, b, 5, true, now)
    if (v.font) this.doc.formatValue(a, b, 3, v.font, now)
    if (v.size) this.doc.formatValue(a, b, 0, v.size, now)
    this.doc.formatValue(a, b, 1, v.color ?? null, now)
    this.keep(() => this.doc.formatValue(a, b, 2, v.background ?? null, now), a, b)
    this.host.announce('Formatting applied')
    if (!p.locked) this.clearFormatPainter()
  }

  deleteTable(now: number): void {
    this.named('Delete table')
    if (this.edit(() => this.doc.deleteTable(this.head[0], now)))
      this.host.announce('Table deleted')
  }

  setColumnWidths(widths: number[], now: number): void {
    this.named('Resize columns')
    this.keep(() => this.doc.setColumnWidths(this.head[0], widths, now), this.anchor, this.head)
  }

  toggleHeaderRow(now: number): void {
    this.named('Header row')
    if (this.keep(() => this.doc.toggleHeaderRow(this.head[0], now), this.anchor, this.head))
      this.host.announce('Table header row updated')
  }

  setCellStyle(
    bg: string | null,
    border: string | null,
    scope: 'cell' | 'row' | 'table',
    now: number,
  ): void {
    this.named('Table formatting')
    if (
      this.keep(
        () => this.doc.setCellStyle(this.head[0], bg, border, scope, now),
        this.anchor,
        this.head,
      )
    )
      this.host.announce('Table style updated')
  }

  mergeCells(dir: 'right' | 'down', now: number): void {
    this.named('Merge cells')
    if (this.edit(() => this.doc.mergeCells(this.head[0], dir, now)))
      this.host.announce('Cells merged')
  }

  splitCell(now: number): void {
    this.named('Split cell')
    if (this.edit(() => this.doc.splitCell(this.head[0], now))) this.host.announce('Cell split')
  }

  insertSectionBreak(landscape: boolean, restartPage: number | null, now: number): void {
    this.named('Section break')
    if (this.edit(() => this.doc.insertSectionBreak(this.head[0], landscape, restartPage, now))) {
      this.host.announce(landscape ? 'Landscape section inserted' : 'Section break inserted')
    }
  }

  applyDocumentMaster(spec: DocumentMasterSpec, logo: Uint8Array | null, now: number): boolean {
    this.named('Apply company master')
    return this.edit(() => this.doc.applyDocumentMaster(spec, logo, now))
  }

  moveSection(headingFlat: number, beforeFlat: number | null, now: number): void {
    this.named('Move section')
    if (this.edit(() => this.doc.moveSection(headingFlat, beforeFlat, now)))
      this.host.announce('Section moved')
  }

  heading(level: number, now: number): void {
    const s = this.doc.styles().find((x) => x.level === level)
    this.setStyle(s?.name ?? `Heading_20_${level}`, now)
  }

  state(): CharValues {
    const [a, b] = this.ordered()
    const s = this.doc.charValues(a, b)
    const p = this.pending
    return {
      ...s,
      bold: p.bold ?? s.bold,
      italic: p.italic ?? s.italic,
      underline: p.underline ?? s.underline,
      strike: p.strike ?? s.strike,
      superscript: p.superscript ?? (p.subscript ? false : s.superscript),
      subscript: p.subscript ?? (p.superscript ? false : s.subscript),
      ...(p.size === undefined
        ? {}
        : { size: p.size, mixed_size: false, direct_size: p.size !== null }),
      ...(p.color === undefined
        ? {}
        : { color: p.color, mixed_color: false, direct_color: p.color !== null }),
      ...(p.background === undefined
        ? {}
        : {
            background: p.background,
            mixed_background: false,
            direct_background: p.background !== null,
          }),
      ...(p.font === undefined
        ? {}
        : { font: p.font, mixed_font: false, direct_font: p.font !== null }),
    }
  }

  private keep(f: () => Outcome, anchor: Pos, head: Pos): boolean {
    const sel = this.pics.sel
    if (this.readOnly) return this.refuseReadOnly()
    const top = this.done[this.done.length - 1]
    const ids = (): Ids => [this.doc.idOf(anchor[0]), this.doc.idOf(head[0])]
    const before = ids()
    const out = f()
    this.solo = true
    if (!this.apply(out)) return false
    const made = this.done[this.done.length - 1]
    if (made && made !== top && !this.undoing) made.sel = { anchor, head, before, after: ids() }
    this.pics.sel = sel
    this.anchor = anchor
    this.head = head
    this.surface.sync()
    this.draw(false)
    return true
  }

  enter(now: number): void {
    this.deleteSelection(now)
    this.named('New paragraph')
    this.edit(() => this.doc.split(this.head, now))
  }

  backspace(now: number): void {
    if (this.deleteSelection(now)) return
    const [p, o] = this.head
    this.named('Deletion')
    if (o > 0) this.edit(() => this.doc.delete([p, o - 1], [p, o], now))
    else if (this.doc.listKind(p) !== 'none') {
      if (this.doc.listLevel(p) > 0) this.named('Indentation')
      else this.named('List')
      this.keep(
        () =>
          this.doc.listLevel(p) > 0
            ? this.doc.indent(p, false, now)
            : this.doc.toggleList(p, p, this.doc.listKind(p) === 'number', now),
        this.anchor,
        this.head,
      )
    } else if (p > this.doc.region(p)[0])
      this.edit(() => this.doc.delete([p - 1, this.doc.length(p - 1)], [p, 0], now))
  }

  forwardDelete(now: number): void {
    if (this.deleteSelection(now)) return
    const [p, o] = this.head
    this.named('Deletion')
    if (o < this.doc.length(p)) this.edit(() => this.doc.delete([p, o], [p, o + 1], now))
    else if (p < this.doc.region(p)[1]) this.edit(() => this.doc.delete([p, o], [p + 1, 0], now))
  }

  private restore(sel: Sel, undo: boolean): void {
    const [a, h] = [sel.anchor, sel.head]
    const ids = undo ? sel.before : sel.after
    if (this.doc.idOf(a[0]) !== ids[0] || this.doc.idOf(h[0]) !== ids[1]) return
    const at = (p: Pos): Pos => [p[0], Math.min(p[1], this.doc.length(p[0]))]
    const head = at(h)
    this.select(at(a), head, false, cmp(head, this.head) !== 0)
  }

  undo(): void {
    if (!this.doc.s.can_undo()) {
      this.host.announce('Nothing to undo')
      return
    }
    const was = this.done.pop()
    const steps = was?.steps ?? 1
    this.undoing = true
    let ok = true
    for (let i = 0; i < steps && ok && (i === 0 || this.doc.s.can_undo()); i++)
      ok = this.edit(() => this.doc.undo())
    this.undoing = false
    if (!ok) return
    if (was) this.undone.push({ what: was.what, steps, ...(was.sel ? { sel: was.sel } : {}) })
    if (was?.sel) this.restore(was.sel, true)
    this.host.announce(`Undone: ${was ? was.what.toLowerCase() : 'change'}`)
  }

  redo(): void {
    if (!this.doc.s.can_redo()) {
      this.host.announce('Nothing to redo')
      return
    }
    const was = this.undone.pop()
    const steps = was?.steps ?? 1
    this.undoing = true
    let ok = true
    for (let i = 0; i < steps && ok && (i === 0 || this.doc.s.can_redo()); i++)
      ok = this.edit(() => this.doc.redo())
    this.undoing = false
    if (!ok) return
    if (was)
      this.done.push({
        what: was.what,
        at: 0,
        steps,
        n: ++this.serial,
        ...(was.sel ? { sel: was.sel } : {}),
      })
    if (was?.sel) this.restore(was.sel, false)
    this.host.announce(`Redone: ${was ? was.what.toLowerCase() : 'change'}`)
  }

  selectedText(): string {
    const [a, b] = this.ordered()
    const out: string[] = []
    for (let p = a[0]; p <= b[0]; p++) {
      const chars = [...this.doc.text(p)]
      const s = p === a[0] ? a[1] : 0
      const e = p === b[0] ? b[1] : chars.length
      out.push(chars.slice(s, e).join(''))
    }
    return out.join('\n')
  }

  // ------------------------------------------------------------- keyboard

  private lineEnds(pos: Pos): [number, number] {
    const line = this.doc.lineAt(this.doc.locate(pos[0], pos[1]))
    return line ? [line.s, line.e] : [0, this.doc.length(pos[0])]
  }

  firstShown(): number {
    const [lo, hi] = this.doc.region(this.head[0])
    for (let q = lo; q <= hi; q++) if (!this.doc.paras[q]?.hidden) return q
    return lo
  }

  lastShown(): number {
    const [lo, hi] = this.doc.region(this.head[0])
    for (let q = hi; q >= lo; q--) if (!this.doc.paras[q]?.hidden) return q
    return hi
  }

  private step(pos: Pos, dir: number, word: boolean): Pos {
    const [p, o] = pos
    const text = [...this.doc.text(p)]
    const [lo, hi] = this.doc.region(p)
    const shown = (q: number) => !this.doc.paras[q]?.hidden
    if (dir < 0) {
      if (o === 0) {
        let q = p - 1
        while (q >= lo && !shown(q)) q--
        return q >= lo ? [q, this.doc.length(q)] : pos
      }
      let k = o - 1
      if (word) {
        while (k > 0 && /\s/.test(text[k] ?? '')) k--
        while (k > 0 && !/\s/.test(text[k - 1] ?? '')) k--
      }
      return [p, k]
    }
    if (o >= text.length) {
      let q = p + 1
      while (q <= hi && !shown(q)) q++
      return q <= hi ? [q, 0] : pos
    }
    let k = o + 1
    if (word) {
      while (k < text.length && !/\s/.test(text[k] ?? '')) k++
      while (k < text.length && /\s/.test(text[k] ?? '')) k++
    }
    return [p, k]
  }

  private selectAll(): void {
    const last = this.lastShown()
    this.select([this.firstShown(), 0], [last, this.doc.length(last)], false, false)
  }

  private onPictureKey(
    e: KeyboardEvent,
    pic: { im: PageImage; page: number },
    mod: boolean,
    now: number,
  ): boolean {
    if (this.readOnly) return false
    if (isMenuKey(e)) {
      e.preventDefault()
      const geo = this.doc.geo
      const r = this.host.docEl.getBoundingClientRect()
      this.openPictureMenu(
        r.left + pic.im.x * geo.px,
        r.top + geo.pageTop(pic.page) + (pic.im.y + pic.im.h) * geo.px,
      )
      return true
    }
    if (mod || e.altKey) return false
    if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault()
      this.pics.delete(pic, now)
      return true
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      this.select(this.ordered()[1])
      return true
    }
    if (e.key === 'Enter' && pic.im.bx?.l) {
      e.preventDefault()
      this.enterBox(pic.im)
      return true
    }
    if (e.key === 'Enter') this.select(this.ordered()[1])
    const n = pictureNudge(e)
    if (n && this.pics.nudgeable(pic.im)) {
      e.preventDefault()
      this.pics.nudge(pic.im, n[0], n[1], now)
      return true
    }
    return false
  }

  private onNavigationKey(e: KeyboardEvent, mod: boolean, word: boolean): boolean {
    const move = (to: Pos, keepGoal = false) => {
      e.preventDefault()
      this.select(e.shiftKey ? this.anchor : to, to, keepGoal)
    }
    switch (e.key) {
      case 'ArrowLeft':
        move(
          !e.shiftKey && !this.collapsed()
            ? this.ordered()[0]
            : e.metaKey
              ? [this.head[0], this.lineEnds(this.head)[0]]
              : this.step(this.head, -1, word),
        )
        return true
      case 'ArrowRight':
        move(
          !e.shiftKey && !this.collapsed()
            ? this.ordered()[1]
            : e.metaKey
              ? [this.head[0], this.lineEnds(this.head)[1]]
              : this.step(this.head, 1, word),
        )
        return true
      case 'ArrowUp':
      case 'ArrowDown': {
        const c = this.doc.locate(this.head[0], this.head[1])
        this.goalX ??= (c[2] as number) ?? 0
        const g = this.goalX
        const to = this.doc.s.vertical(this.head[0], this.head[1], g, e.key === 'ArrowUp' ? -1 : 1)
        if (to.length === 2) move([to[0] as number, to[1] as number], true)
        else e.preventDefault()
        this.goalX = g
        return true
      }
      case 'Home':
        move(mod ? [this.firstShown(), 0] : [this.head[0], this.lineEnds(this.head)[0]])
        return true
      case 'End': {
        if (mod) {
          const last = this.lastShown()
          move([last, this.doc.length(last)])
        } else {
          move([this.head[0], this.lineEnds(this.head)[1]])
        }
        return true
      }
      default:
        return false
    }
  }

  private onDeleteOrTabKey(e: KeyboardEvent, mod: boolean, now: number): boolean {
    if (e.key === 'Enter') {
      if (this.readOnly) {
        this.refuseReadOnly()
        return true
      }
      e.preventDefault()
      if (matches(e, 'pageBreak')) this.pageBreak(now)
      else if (e.shiftKey && !mod) this.insertLineBreak(now)
      else this.enter(now)
      return true
    }
    if (e.key === 'Backspace' || e.key === 'Delete') {
      if (this.readOnly) {
        this.refuseReadOnly()
        return true
      }
      const back = e.key === 'Backspace'
      const atEdge = back ? this.head[1] === 0 : this.head[1] === this.doc.length(this.head[0])
      if (back && (mod || e.altKey)) {
        e.preventDefault()
        if (!this.collapsed() || atEdge) {
          this.backspace(now)
          return true
        }
        const [flat, offset] = this.head
        const start = e.metaKey ? this.lineEnds(this.head)[0] : this.step(this.head, -1, true)[1]
        if (start < offset) {
          this.named('Deletion')
          this.edit(() => this.doc.delete([flat, start], [flat, offset], now))
        }
        return true
      }
      const across = !this.collapsed() && this.anchor[0] !== this.head[0]
      if (across || (this.collapsed() && atEdge) || (this.useEC && !this.collapsed())) {
        e.preventDefault()
        if (back) this.backspace(now)
        else this.forwardDelete(now)
      }
      return true
    }
    if (e.key === 'Tab') {
      if (mod || e.altKey || this.readOnly) return true
      const at = this.head
      if (this.doc.listKind(at[0]) !== 'none') {
        e.preventDefault()
        this.named('Indentation')
        this.keep(() => this.doc.indent(at[0], !e.shiftKey, now), this.anchor, this.head)
        return true
      }
      if (!this.doc.inTable(at[0])) {
        if (e.shiftKey) return true
        e.preventDefault()
        this.tab(now)
        return true
      }
      e.preventDefault()
      const out = this.doc.tableTab(at[0], e.shiftKey, now)
      this.named('Table')
      if (out.structural) this.edit(() => out)
      else if (out.ok) this.select(out.caret)
      else this.host.refused(out.error ?? '')
      return true
    }
    return false
  }

  private onShortcutKey(e: KeyboardEvent, mod: boolean, now: number): void {
    if (matches(e, 'selectAll')) {
      e.preventDefault()
      this.selectAll()
      return
    }
    if (this.readOnly) return
    const lvl = headingLevel(e)
    if (lvl !== null) {
      e.preventDefault()
      this.heading(lvl, now)
      return
    }
    if (mod && e.shiftKey && e.key.toLowerCase() === 'v') {
      this.plainUntil = performance.now() + 1500
      return
    }
    for (const [id, run] of SHORTCUT_HANDLERS) {
      if (matches(e, id)) {
        e.preventDefault()
        run(this, now)
        return
      }
    }
    if (!mod && e.key.length === 1 && !this.collapsed() && this.anchor[0] !== this.head[0]) {
      this.deleteSelection(now)
      this.surface.sync()
    }
  }

  onKey(e: KeyboardEvent): void {
    if (e.isComposing || e.keyCode === 229) return
    if (this.host.preKey?.(e)) return
    if (this.pics.crop.active && this.pics.crop.key(e)) return
    const mod = e.metaKey || e.ctrlKey
    const word = e.altKey || (e.ctrlKey && !e.metaKey)
    const now = e.timeStamp
    const pic = this.selectedPicture()
    if (pic && this.onPictureKey(e, pic, mod, now)) return
    if (e.key === 'Escape' && !mod && !e.altKey && !pic) {
      if (this.isFormatPainting()) {
        e.preventDefault()
        this.clearFormatPainter()
        return
      }
      if (this.leaveBox()) {
        e.preventDefault()
        return
      }
      if (this.inHeaderFooter()) {
        e.preventDefault()
        this.leaveHeaderFooter()
        return
      }
    }
    if (this.onNavigationKey(e, mod, word)) return
    if (this.onDeleteOrTabKey(e, mod, now)) return
    this.onShortcutKey(e, mod, now)
  }

  // ------------------------------------------------------------- mouse

  inHeaderFooter(): boolean {
    return this.doc.hfPage >= 0 && this.head[0] >= this.doc.hfBase
  }

  currentHfKind(): 'header' | 'footer' | null {
    if (!this.inHeaderFooter()) return null
    const w = this.doc.where(this.head[0])
    const pageH = this.doc.sizes[this.doc.hfPage]?.[1] ?? 842
    return w && w.y > pageH / 2 ? 'footer' : 'header'
  }

  openHeaderFooter(kind: 'header' | 'footer'): boolean {
    if (this.readOnly) return false
    const page = this.doc.hfPage >= 0 ? this.doc.hfPage : (this.doc.where(this.head[0])?.page ?? 0)
    const size = this.doc.sizes[page]
    const style = this.doc.pageStyle(page)
    const setup = style ? this.doc.pageSetup(style) : null
    if (!size || !setup) return false
    if (setup.locked) {
      this.host.announce('This page style header or footer cannot be edited directly')
      return false
    }
    if (kind === 'header' && !setup.header) {
      if (!this.setPageSetup({ ...setup, header: true }, performance.now())) return false
    } else if (kind === 'footer' && !setup.footer) {
      if (!this.setPageSetup({ ...setup, footer: true }, performance.now())) return false
    }
    const x = Math.max(20, this.doc.spec.left + 8)
    const y =
      kind === 'header'
        ? Math.max(12, this.doc.spec.top * 0.45)
        : size[1] - Math.max(12, this.doc.spec.bottom * 0.45)
    let at = this.doc.hitHf(page, x, y)
    if (!at) {
      // Fall back to scanning near the very top/bottom of the page.
      at = this.doc.hitHf(page, size[0] / 2, kind === 'header' ? 18 : size[1] - 18)
    }
    if (!at) return false
    this.doc.setHfPage(page)
    this.select(at, at, false, true)
    this.focus()
    this.host.announce(kind === 'header' ? 'Editing header' : 'Editing footer')
    return true
  }

  removeHeaderFooter(kind: 'header' | 'footer'): boolean {
    if (this.readOnly) return false
    const page = this.doc.hfPage >= 0 ? this.doc.hfPage : (this.doc.where(this.head[0])?.page ?? 0)
    const style = this.doc.pageStyle(page)
    const setup = style ? this.doc.pageSetup(style) : null
    if (!setup || setup.locked) return false
    this.leaveHeaderFooter()
    const next = kind === 'header' ? { ...setup, header: false } : { ...setup, footer: false }
    const ok = this.setPageSetup(next, performance.now())
    if (ok) this.host.announce(kind === 'header' ? 'Header removed' : 'Footer removed')
    return ok
  }

  leaveHeaderFooter(): void {
    const page = this.doc.hfPage
    this.doc.setHfPage(-1)
    let to: Pos = [0, 0]
    const size = this.doc.sizes[page]
    if (size) {
      const h = this.doc.s.hit(page, size[0] / 2, size[1] / 3)
      if (h.length === 2) to = [h[0] as number, h[1] as number]
    }
    this.select(to, to)
    this.host.announce('Back in document text')
  }

  private enterHeaderFooter(page: number, x: number, y: number, allowCreate = false): Pos | null {
    let zone = this.doc.hfZone(page, y)
    if (!zone && allowCreate && !this.readOnly) {
      const size = this.doc.sizes[page]
      const style = this.doc.pageStyle(page)
      const setup = style ? this.doc.pageSetup(style) : null
      if (size && setup && !setup.locked) {
        const marginZone = 54
        if (y >= 0 && y <= marginZone && !setup.header) {
          if (this.setPageSetup({ ...setup, header: true }, performance.now())) zone = 1
        } else if (y >= size[1] - marginZone && y <= size[1] && !setup.footer) {
          if (this.setPageSetup({ ...setup, footer: true }, performance.now())) zone = 2
        }
      }
    }
    if (!zone) return null
    const at = this.doc.hitHf(page, x, y)
    if (!at) return null
    if (!this.inHeaderFooter()) this.host.announce(zone === 1 ? 'Header' : 'Footer')
    this.doc.setHfPage(page)
    return at
  }

  posAt(e: { clientX: number; clientY: number }): Pos | null {
    const r = this.host.docEl.getBoundingClientRect()
    const { page, x, y } = this.view.toPage(e.clientX - r.left, e.clientY - r.top)
    if (this.inHeaderFooter()) return page === this.doc.hfPage ? this.doc.hitHf(page, x, y) : null
    const inBox = this.doc.hitBox(page, x, y)
    if (inBox) return inBox
    const h = this.doc.s.hit(page, x, y)
    return h.length === 2 ? [h[0] as number, h[1] as number] : null
  }

  private unitAt(p: Pos, clicks: number): [Pos, Pos] {
    const text = [...this.doc.text(p[0])]
    if (clicks >= 3)
      return [
        [p[0], 0],
        [p[0], text.length],
      ]
    const word = (c: string | undefined) => c !== undefined && /[\p{L}\p{N}]/u.test(c)
    const space = (c: string | undefined) => c !== undefined && /\s/u.test(c)
    let i = p[1]
    if (i >= text.length || (!word(text[i]) && word(text[i - 1]))) i = Math.max(0, i - 1)
    const c = text[i]
    const same = word(c) ? word : space(c) ? space : (d: string | undefined) => d === c
    let s = i
    let t = i
    if (c === undefined) return [p, p]
    while (s > 0 && same(text[s - 1])) s--
    while (t < text.length && same(text[t])) t++
    return [
      [p[0], s],
      [p[0], t],
    ]
  }

  private mouse(): void {
    const el = this.host.docEl
    let dragging = false
    let downAt: { x: number; y: number; type: string } | null = null
    let clicks = 0
    let last = { t: -1e9, x: 0, y: 0 }
    let unit: [Pos, Pos] | null = null
    const count = (e: PointerEvent) => {
      const near = Math.hypot(e.clientX - last.x, e.clientY - last.y) < 6
      clicks = e.timeStamp - last.t < 500 && near ? Math.min(clicks + 1, 3) : 1
      last = { t: e.timeStamp, x: e.clientX, y: e.clientY }
      return clicks
    }
    const selectUnit = (p: Pos, n: number) => {
      if (n < 2) {
        unit = null
        return false
      }
      unit = this.unitAt(p, n)
      this.select(unit[0], unit[1], false, false)
      return true
    }
    el.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return
      let pic = this.pics.under(e)
      if (pic?.bx?.l && !this.pics.isSelected(pic) && this.posAt(e)) pic = null
      if (pic) {
        e.preventDefault()
        this.selectPicture(pic)
        if (!this.readOnly && e.pointerType !== 'touch') {
          this.pics.startDrag(pic, e)
          el.setPointerCapture(e.pointerId)
        }
        return
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.pointerType !== 'touch') {
        const link = this.linkUnder(e)
        if (link) {
          e.preventDefault()
          this.openLink(link)
          return
        }
        const at = this.posAt(e)
        if (at && this.followReference(at)) {
          e.preventDefault()
          return
        }
      }
      downAt = { x: e.clientX, y: e.clientY, type: e.pointerType }
      if (e.pointerType === 'touch') return
      e.preventDefault()
      const n = e.shiftKey ? 1 : count(e)
      const inHf = this.inHeaderFooter()
      if (inHf || n >= 2) {
        const r = this.host.docEl.getBoundingClientRect()
        const w = this.view.toPage(e.clientX - r.left, e.clientY - r.top)
        const at = e.shiftKey ? null : this.enterHeaderFooter(w.page, w.x, w.y, n >= 2 && !inHf)
        if (at) {
          this.focus()
          if (!inHf || !selectUnit(at, n)) this.select(at, at, false, false)
          dragging = true
          el.setPointerCapture(e.pointerId)
          return
        }
        if (inHf && !e.shiftKey) this.doc.setHfPage(-1)
      }
      const p = this.posAt(e)
      if (!p) return
      this.focus()
      if (!selectUnit(p, n)) this.select(e.shiftKey ? this.anchor : p, p, false, false)
      dragging = true
      el.setPointerCapture(e.pointerId)
    })
    el.addEventListener('pointermove', (e) => {
      if (this.pics.drag) return this.pics.moveDrag(e)
      if (!dragging) return
      const at = this.posAt(e)
      const p = at && this.doc.clamp(this.anchor, at)
      if (!p) return
      if (unit) {
        const [a, b] = unit
        const [s, t] = this.unitAt(p, clicks)
        const back = cmp(p, a) < 0
        const anchor = back ? b : a
        const head = back ? s : cmp(t, b) > 0 ? t : b
        const clamped = this.doc.clamp(anchor, head)
        if (cmp(anchor, this.anchor) !== 0 || cmp(clamped, this.head) !== 0) {
          this.anchor = anchor
          this.head = clamped
          this.draw(false)
        }
        return
      }
      if (cmp(p, this.head) !== 0) {
        this.head = p
        this.draw(false)
      }
    })
    el.addEventListener('pointercancel', () => this.pics.endDrag())
    el.addEventListener('contextmenu', (e) => {
      if (e.defaultPrevented) return
      const pic = this.pics.under(e)
      if (pic && !this.readOnly) {
        e.preventDefault()
        this.selectPicture(pic)
        this.openPictureMenu(e.clientX, e.clientY)
        return
      }
      if (this.readOnly || !this.host.contextMenu) return
      const at = this.posAt(e)
      if (!at) return
      e.preventDefault()
      // Keep an existing selection if right-clicking inside it; otherwise move caret there.
      if (this.collapsed()) this.select(at, at, false, false)
      else {
        const [a, b] = this.ordered()
        if (cmp(at, a) < 0 || cmp(at, b) > 0) this.select(at, at, false, false)
      }
      this.host.contextMenu(e.clientX, e.clientY, this.doc.inTable(this.head[0]))
    })
    el.addEventListener('pointerup', (e) => {
      if (this.pics.drag) return this.pics.dropDrag(e)
      const wasDragging = dragging
      dragging = false
      if (wasDragging && this.painter) {
        this.applyFormatPainter(e.timeStamp)
        return
      }
      if (downAt?.type === 'touch' && Math.hypot(e.clientX - downAt.x, e.clientY - downAt.y) < 10) {
        const p = this.posAt(e)
        if (p) {
          if (!selectUnit(p, count(e))) this.select(p, p, false, false)
          this.focus()
        }
      }
      downAt = null
      this.surface.sync()
    })
  }

  // ------------------------------------------------------------- clipboard

  private clipboard(): void {
    const inside = (e: Event) => this.host.docEl.contains(e.target as Node)
    const put = (e: ClipboardEvent) => {
      const [a, b] = this.ordered()
      const blocks = this.doc.copyBlocks(a, b)
      const dt = e.clipboardData
      if (!dt) return
      const text = hasCopyTokens(blocks) ? blocksToText(blocks) : this.selectedText()
      dt.setData('text/plain', text)
      rememberCopy(blocks, text)
      if (blocks.length === 0) return
      const json = JSON.stringify(blocks)
      dt.setData('text/html', blocksToHtml(blocks, json))
      try {
        dt.setData('application/x-skriv', json)
      } catch {
        // A browser that takes only standard types: the HTML carries them.
      }
    }
    const sc = this.host.scope
    sc.on(sc.document, 'copy', (e) => {
      if (!inside(e) || this.collapsed()) return
      e.preventDefault()
      put(e)
    })
    sc.on(sc.document, 'cut', (e) => {
      if (!inside(e) || this.collapsed()) return
      e.preventDefault()
      if (!e.clipboardData) return
      put(e)
      if (this.readOnly) return
      this.deleteSelection(e.timeStamp)
    })
    sc.on(sc.document, 'paste', (e) => {
      if (!inside(e)) return
      e.preventDefault()
      if (this.readOnly) return
      const dt = e.clipboardData
      if (!dt) return
      const plain = this.plainUntil > performance.now()
      this.plainUntil = 0
      const text = dt.getData('text/plain').replace(/\r\n?/g, '\n')
      if (plain) {
        const content = text || blocksToText(blocksFromClipboard(dt) ?? [])
        if (content) this.pasteText(content, e.timeStamp)
        return
      }
      const files = [...dt.files].filter(isPictureFile)
      if (files.length) {
        this.host.pictures(files, null)
        return
      }
      const blocks = blocksFromClipboard(dt)
      if (blocks && !isPlainText(blocks)) {
        this.pasteBlocks(blocks, e.timeStamp, text)
        if (text.trim()) this.host.onRichPaste?.(text)
        return
      }
      if (blocks && !text) {
        this.pasteText(blocksToText(blocks), e.timeStamp)
        return
      }
      if (text) {
        const figs = figBlocks(text, (label, box) =>
          box ? this.doc.boxForLabel(label) : this.doc.pictureForLabel(label),
        )
        if (figs) {
          this.pasteBlocks(figs, e.timeStamp, text)
          return
        }
      }
      const ref = /^%ref\{([^{}\n]+)\}$/.exec(text)
      if (ref?.[1] && this.pasteReference(ref[1], e.timeStamp)) return
      if (text) this.pasteText(text, e.timeStamp)
    })
  }

  private pasteReference(label: string, now: number): boolean {
    this.deleteSelection(now)
    this.named('Cross-reference')
    const [flat, off] = this.head
    const out = this.doc.pasteReferenceToken(flat, off, label, now)
    if (!out?.ok || !this.apply(out)) return false
    this.surface.sync()
    this.draw()
    return true
  }

  private pasteText(text: string, now: number): void {
    if (this.collapsed()) {
      this.typeText(text, now)
      return
    }
    this.pasteBlocks(
      text.split('\n').map((line) => ({ runs: line ? [{ text: line }] : [] })),
      now,
      text,
    )
  }

  pasteBlocks(blocks: Block[], now: number, text = ''): void {
    const formatted = blocks.some(
      (b) => b.heading || b.style || b.table || b.runs?.some((r) => r.b || r.i),
    )
    if (formatted && this.waitForFaces(() => this.pasteBlocks(blocks, performance.now(), text)))
      return
    const [a, b] = this.ordered()
    this.named('Paste')
    if (this.edit(() => this.doc.pasteBlocks(a, b, blocks, now))) return
    if (text) this.typeText(text, now)
  }
}
