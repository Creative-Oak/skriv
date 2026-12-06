// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Editing in the owned view (ADR 0004, view B from Spike 2:
// `prototypes/view/web/src/b/main.ts`). The engine lays out lines and
// pages; this module draws the caret and selection itself and takes text
// input from
//
// - EditContext (Chrome, Edge): the flow element is the editing host; the
//   EditContext holds the caret's paragraph, and the DOM selection mirrors
//   ours so assistive technology can follow the caret; or
// - a hidden textarea (Firefox, Safari, or `?input=textarea`) holding the
//   caret's paragraph, placed at the caret for IME windows; edits are read
//   back by diffing its value.
//
// Paragraph text is the unit both surfaces hold, so IME and autocorrect
// see real context; edits across paragraphs (Enter, Backspace at a
// paragraph's start, deleting a selection) are handled here. Every edit
// goes to the core, which answers with the pages to redraw.
//
// Footnotes and endnotes are edited in place: their paragraphs have flat
// indices after the body's, and the caret and selection stay in one region,
// the body or one note (the core keeps edits there too).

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
  Crop,
  Doc,
  LangChoice,
  LangValue,
  LineSpec,
  LinkInfo,
  NotePara,
  Outcome,
  PageImage,
  PageSetup,
  ParaChange,
  ParaValues,
  Pending,
  PictureAnchor,
  PictureMode,
  Pos,
  ReplaceOutcome,
  TabKind,
  XrefFormat,
} from './core'
import { CropMode } from './crop'
import type { Flow } from './flow'
import { PX, pageTop } from './geometry'
import {
  type PictureAction,
  PictureBar,
  type PictureChoice,
  type PictureState,
  WRAP_MODES,
} from './picbar'
import { isPictureFile, PictureFrame } from './pictures'
import type { Scope } from './scope'
import { isMenuKey, matches, pictureNudge } from './shortcuts'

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
  /** Indsæt › Billedtekst…: ask for the label, place and text (what is offered to start with). */
  caption(d: { label: string; above: boolean }): void
  /** Indsæt › Henvisning…: pick a target and the form of the reference. */
  reference(): void
  /** The caret or selection moved, or its formatting changed. */
  selection(): void
  /** The layout fonts: bold, italic and styles may need a face that is still coming. */
  fonts: { readonly complete: boolean; rest(): Promise<void> }
  /** Something to say to a screen reader: a formatting change, an undo (polite, not every keystroke). */
  announce(msg: string): void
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
  start: 'venstre',
  center: 'centreret',
  end: 'højre',
  justify: 'lige margener',
}

const LANGUAGE_NAMES: Record<LangChoice, string> = {
  da: 'dansk',
  en: 'engelsk',
  zxx: 'ingen korrektur',
  auto: 'automatisk',
}

const cmp = (a: Pos, b: Pos) => a[0] - b[0] || a[1] - b[1]
/** UTF-16 offset in `text` → character offset, and back. */
const toChars = (text: string, u: number) => [...text.slice(0, u)].length
const toUnits = (text: string, c: number) => [...text].slice(0, c).join('').length

/** What `insertTextBox` takes: all optional (a size of 0 is the core's default). */
export interface TextBoxOptions {
  /** Width and height in points. */
  width?: number
  height?: number
  /** The placement (the picture menu's names): `ht` (float at the top) by default. */
  mode?: PictureMode
  anchor?: PictureAnchor
  /** The text it starts with: line breaks make paragraphs. */
  text?: string
}

/**
 * Paragraph styles that are not body text, by name with spaces, dashes and
 * digits left out (the file's name or the menu's): a title, caption,
 * quotation, note, header, footer, index entry, list style or source code.
 * Anything else without an outline level is body text, as a Word file's own
 * styles ("BodyText2", "Brevtekst") are.
 */
const NOT_BODY =
  /^(title|titel|subtitle|undertitel|heading|overskrift|caption|billedtekst|illustration|figure|figur|table|tabel|drawing|tegning|quotation|quote|citat|blockquote|footnote|endnote|fodnote|slutnote|header|footer|sidehoved|sidefod|index|indeks|toc|contents|indholdsfortegnelse|preformatted|forformateret|sourcecode|kildekode|code|kode|balloontext|comment|kommentar|annotation|bibliography|litteraturliste|horizontalline|marginalia)|^(list|liste)$/

/** `style` reduced to its letters: "Table_20_Contents" and "Table Contents" are alike. */
const compact = (n: string) =>
  n
    .replace(/_20_/g, '')
    .replace(/[^\p{L}]/gu, '')
    .toLowerCase()

/**
 * Whether a paragraph in this style is body text, where "- " or "1. " typed
 * first may start a list: any style but a heading (it has an outline level) or
 * one of `NOT_BODY`. No style at all counts as body text. `level` is the
 * style's outline level (`StyleInfo.level`), null when it has none.
 */
export function plainBody(
  style: { name: string | null; display: string } | null,
  level: number | null,
): boolean {
  if (!style?.name) return true
  if (level) return false
  return !NOT_BODY.test(compact(style.name)) && !NOT_BODY.test(compact(style.display))
}

/**
 * The selection around an edit that does not change the text (formatting, a
 * list, an indent). The core records its caret before such an edit as the
 * paragraph's start, so undo and redo put the selection back from this. The
 * paragraph IDs (an edit may give a paragraph a new one, so before and after
 * it) say it is still the same paragraphs: a remote edit may have moved or
 * removed them, and then the core's caret stands.
 */
interface Sel {
  anchor: Pos
  head: Pos
  before: Ids
  after: Ids
}
type Ids = [string | undefined, string | undefined]

/**
 * Whether the paragraph `p` is body text: its style's outline level is looked
 * up in the document's styles (`StyleInfo.level`), as a file's own heading-like
 * style has one whatever it is called.
 */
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

export class Editing {
  doc: Doc
  view: Flow
  anchor: Pos = [0, 0]
  head: Pos = [0, 0]
  goalX: number | null = null
  composing: Pos | null = null
  /** Formatting chosen at the caret, for what is typed next. */
  pending: Pending = {}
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
  /** What the next edit is called, for "Fortrudt: …" (see `label`). */
  private what = 'Skrivning'
  /** The next edit is a command's, not typing or deleting: it never runs into the step before (see `record`). */
  private solo = false
  /** Names of the undo and redo steps, newest last; the core's steps are not named. */
  private done: { what: string; at: number; steps?: number; sel?: Sel; n: number }[] = []
  /** Numbers the steps in `done`, in the order they were made. */
  private serial = 0
  private undone: { what: string; steps: number; sel?: Sel }[] = []
  private undoing = false
  private caretEl = document.createElement('div')
  /** "Skriv % for kommandoer", faint at the caret in an empty paragraph (see `refreshHint`). */
  private hintEl = document.createElement('div')
  /** Where the caret was drawn last (left, top, height in the overlay's pixels), for the hint. */
  private hintAt: [number, number, number] | null = null
  /** The frame with handles round the selected picture. */
  private picFrame: PictureFrame
  /** The bar and the menu of the ways a picture can be placed. */
  private picBar: PictureBar
  /** Crop mode ("Beskær") for the selected picture. */
  private cropMode: CropMode
  /** A picture being dragged to another place (see `mouse`). */
  private picDrag: {
    im: PageImage
    x: number
    y: number
    moved: boolean
    ghost: HTMLElement
  } | null = null
  /** A picture selected by a click that is not in the line (`as-char` ones are selected as their character). */
  private picSel: { flat: number; ord: number } | null = null
  /** The picture the frame was last drawn for (it is announced once). */
  private shownPic = ''
  private rects: HTMLElement[] = []
  private blinkTimer = 0
  /** The scroller's place on screen and the doc's place in it (cached). */
  private frame = { left: 0, top: 0, docLeft: 0, docTop: 0 }

  constructor(
    readonly host: Host,
    doc: Doc,
    view: Flow,
  ) {
    this.doc = doc
    this.view = view
    this.caretEl.className = 'caret'
    this.hintEl.className = 'caret-hint'
    this.hintEl.textContent = 'Skriv % for kommandoer'
    this.hintEl.hidden = true
    this.picFrame = new PictureFrame(
      host.overlay,
      (im, w, h) => this.resizePicture(im, w, h, performance.now()),
      !host.readOnly,
    )
    this.picBar = new PictureBar(
      host.scope,
      host.overlay.parentElement ?? host.overlay,
      (c) => this.placePicture(c, performance.now()),
      () => this.focus(),
      (a) => this.pictureAction(a),
    )
    this.cropMode = new CropMode(
      host.scope,
      host.overlay.parentElement ?? host.overlay,
      (im, crop) => this.applyCrop(im, crop, performance.now()),
      () => {
        this.draw(false)
        this.focus()
      },
      (t) => host.announce(t),
    )
    view.onChip = (im) => this.selectPicture(im)
    this.useEC = 'EditContext' in window && host.input !== 'textarea'
    this.surface = this.useEC ? new EditContextSurface(this) : new TextareaSurface(this)
    host.scope.root.dataset.input = this.surface.name
    if (this.useEC) host.flowEl.addEventListener('keydown', (e) => this.onKey(e))
    this.mouse()
    this.clipboard()
    // The hint is for the focused document only.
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
    this.picSel = null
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

  measure(): void {
    const r = this.host.scroller.getBoundingClientRect()
    this.frame.left = r.left + this.host.scroller.clientLeft - this.host.scroller.scrollLeft
    this.frame.top = r.top + this.host.scroller.clientTop - this.host.scroller.scrollTop
    this.frame.docLeft = this.host.docEl.offsetLeft
    this.frame.docTop = this.host.docEl.offsetTop
  }

  get readOnly(): boolean {
    return this.host.readOnly
  }

  /** `host.readOnly` changed: the surface takes text again, or stops taking it. */
  setReadOnly(): void {
    this.surface.setEditable(!this.readOnly)
    this.picFrame.setHandles(!this.readOnly)
    this.draw(false)
  }

  /** The editor is destroyed: no timers left. */
  dispose(): void {
    clearTimeout(this.blinkTimer)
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
    const { overlay } = this.host
    for (const r of this.rects) r.remove()
    this.rects.length = 0
    overlay.append(this.caretEl, this.hintEl)
    this.hintAt = null
    if (!this.collapsed()) {
      const [a, b] = this.ordered()
      this.addRects(this.doc.selectionRects(a, b), 'sel')
    }
    const comp = this.composing
    if (comp && cmp(comp, this.head) < 0)
      this.addRects(this.doc.selectionRects(comp, this.head), 'comp')
    // A selected picture: the frame with its handles; no caret beside it.
    const pic = this.selectedPicture()
    const cropping = this.cropMode.active
    this.picFrame.show(cropping ? null : pic)
    this.picFrame.setHandles(!this.readOnly && !pic?.im.r)
    this.picBar.show(pic && !this.readOnly && !cropping ? pic : null, this.pictureState(pic))
    this.caretEl.style.visibility = pic ? 'hidden' : ''
    const picKey = pic ? `${pic.im.p}.${pic.im.o}` : ''
    if (picKey && picKey !== this.shownPic)
      this.host.announce(
        pic?.im.bx?.l
          ? `Tekstboks ${this.doc.boxNumber(pic.im)} markeret. Enter går ind i den, Escape forlader den`
          : pic?.im.alt
            ? `Billede markeret: ${pic.im.alt}`
            : 'Billede markeret, uden alternativ tekst',
      )
    this.shownPic = picKey
    const c = this.doc.locate(this.head[0], this.head[1])
    if (c.length < 5) {
      this.refreshHint()
      return
    }
    const [page, , x, y, h] = c as unknown as number[]
    const left = (x as number) * PX
    const top = pageTop(page as number) + (y as number) * PX
    const height = (h as number) * PX
    this.hintAt = [left, top, height]
    this.refreshHint()
    Object.assign(this.caretEl.style, {
      left: `${left}px`,
      top: `${top}px`,
      height: `${height}px`,
    })
    // Solid while typing, blinking when idle; no forced layout.
    this.caretEl.classList.remove('blink')
    clearTimeout(this.blinkTimer)
    this.blinkTimer = setTimeout(
      () => this.caretEl.classList.add('blink'),
      500,
    ) as unknown as number
    const f = this.frame
    const rect = new DOMRect(f.left + f.docLeft + left, f.top + f.docTop + top, 1, height)
    if (scroll) this.reveal(rect)
    this.caretRect = rect
    this.surface.place(rect)
    this.surface.mirror()
    this.host.selection()
  }

  /**
   * "Skriv % for kommandoer" beside the caret, in an empty plain paragraph of
   * the body (not a heading, a list item, a table cell, a note or the header
   * and footer), with the document focused and editable. It is in the overlay,
   * which is hidden from assistive technology and from print.
   */
  private refreshHint(): void {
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
      // Only where it fits: the text is placed at the caret, and in a centred or
      // right-aligned paragraph the caret is somewhere it would run off the page.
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

  /**
   * Scroll the scroller so `rect` (on screen) is comfortably in view: clear of
   * the scroller's edges and of the chrome that floats over them.
   */
  private reveal(rect: DOMRect): void {
    const s = this.host.scroller
    const view = s.getBoundingClientRect()
    const cover = this.host.obscured?.(rect.left, rect.right)
    const top = Math.max(view.top, cover?.top ?? view.top) + 8
    const bottom = Math.min(view.bottom - 48, (cover?.bottom ?? view.bottom) - 16)
    if (rect.top < top) s.scrollTop -= top - rect.top + view.height / 4
    else if (rect.bottom > bottom) s.scrollTop += rect.bottom - bottom + view.height / 4
    else return
    this.measure()
  }

  private addRects(rs: Float32Array | number[], cls: string): void {
    for (let i = 0; i + 4 < rs.length; i += 5) {
      const el = document.createElement('div')
      el.className = cls
      const page = rs[i] as number
      Object.assign(el.style, {
        left: `${(rs[i + 1] as number) * PX}px`,
        top: `${pageTop(page) + (rs[i + 2] as number) * PX}px`,
        width: `${(rs[i + 3] as number) * PX}px`,
        height: `${(rs[i + 4] as number) * PX}px`,
      })
      this.host.overlay.append(el)
      this.rects.push(el)
    }
  }

  /**
   * The selected picture, if one is: the selection is exactly the character
   * of an `as-char` picture (a click, or Shift+Arrow over it), or a picture
   * that is not in the line was clicked.
   */
  selectedPicture(): { im: PageImage; page: number } | null {
    const pics = (flat: number) => this.doc.picturesOf(flat)
    if (this.picSel) {
      const sel = this.picSel
      const f = pics(sel.flat).find(([im]) => im.o === sel.ord)
      return f ? { im: f[0], page: f[1] } : null
    }
    if (this.collapsed()) return null
    const [a, b] = this.ordered()
    if (a[0] !== b[0] || b[1] !== a[1] + 1) return null
    const f = pics(a[0]).find(([im]) => (im.a === 'char' || im.c) && im.t === a[1])
    return f ? { im: f[0], page: f[1] } : null
  }

  /** Select a picture (a click on it). */
  selectPicture(im: PageImage): void {
    if (im.a === 'char' || im.c) this.select([im.p, im.t], [im.p, im.t + 1], false, false)
    else {
      this.select([im.p, im.t], [im.p, im.t], false, false)
      this.picSel = { flat: im.p, ord: im.o }
      this.draw(false)
    }
    this.focus()
  }

  /** Whether `im` is the selected picture or text box. */
  private isSelected(im: PageImage): boolean {
    const sel = this.selectedPicture()
    return !!sel && sel.im.p === im.p && sel.im.o === im.o
  }

  /** Put the caret in the text of text box `im` (Enter on the selected box). */
  enterBox(im: PageImage): void {
    const first = this.doc.boxFirst(im.p, im.o)
    if (first < 0) return
    this.select([first, 0], [first, 0])
    this.host.announce('I tekstboksen')
    this.focus()
  }

  /** Leave the text box the caret is in, selecting it (Escape): false when the caret is not in one. */
  leaveBox(): boolean {
    const b = this.doc.boxOf(this.head[0])
    if (!b) return false
    const f = this.doc.picturesOf(b[0]).find(([im]) => im.o === b[1])
    if (!f) return false
    this.selectPicture(f[0])
    this.host.announce('Tekstboksen er valgt')
    return true
  }

  /** The picture (in the line or at its paragraph) under the pointer. */
  private pictureUnder(e: { clientX: number; clientY: number }): PageImage | null {
    const r = this.host.docEl.getBoundingClientRect()
    const { page, x, y } = this.view.toPage(e.clientX - r.left, e.clientY - r.top)
    const im = this.doc.pictureAt(page, x, y)
    if (!im) return null
    // Text over a picture behind it is still text: a click there is a caret,
    // the picture is chosen by its chip.
    if (im.c && this.doc.picturePlacement(im.p, im.o)?.mode === 'behind') return null
    return im
  }

  /** Delete the selected picture (Delete, Backspace): one undo step. */
  private deletePicture(pic: { im: PageImage }, now: number): void {
    const { im } = pic
    this.named('Sletning')
    if (im.a === 'char' || im.c)
      this.edit(() => this.doc.delete([im.p, im.t], [im.p, im.t + 1], now))
    else this.edit(() => this.doc.removePicture(im.p, im.o, now))
  }

  /** Make a picture `w` by `h` points (one undo step); it stays selected. */
  resizePicture(im: PageImage, w: number, h: number, now: number): void {
    this.named('Billedstørrelse')
    this.keepPicture(() => this.doc.resizePicture(im.p, im.o, w, h, now))
    this.host.announce(
      `Billedet er ${Math.round((w / 72) * 2.54 * 10) / 10} gange ${Math.round((h / 72) * 2.54 * 10) / 10} cm`,
    )
  }

  /** Set a picture's alternative text (one undo step); it stays selected. */
  setPictureAlt(im: PageImage, text: string, now: number): void {
    this.named('Alternativ tekst')
    this.keepPicture(() => this.doc.setPictureAlt(im.p, im.o, text, now))
  }

  /** The picture menu's choice for the selected picture: one undo step; it stays selected. */
  placePicture(c: PictureChoice, now: number): void {
    const pic = this.selectedPicture()
    if (!pic || this.readOnly) return
    const { im } = pic
    this.named('Billedplacering')
    // Where the anchor character is afterwards: a picture put in the line or out of it keeps its place.
    const flat = im.p
    if (!this.edit(() => this.doc.setPicturePlacement(flat, im.o, c.mode, c.anchor, now))) return
    this.host.announce(`Billedet er sat til: ${c.label}`)
    this.reselect(flat, im.o)
  }

  /** Select picture `ord` of paragraph `flat` again after an edit. */
  private reselect(flat: number, ord: number): void {
    const f = this.doc.picturesOf(flat).find(([im]) => im.o === ord)
    if (f) this.selectPicture(f[0])
  }

  /** Whether the selected picture has an offset from its anchor (a wrap mode). */
  private nudgeable(im: PageImage): boolean {
    const p = this.doc.picturePlacement(im.p, im.o)
    return !!p && WRAP_MODES.includes(p.mode)
  }

  /** Nudge the selected picture (the arrow keys): one undo step; it stays selected. */
  private nudgePicture(im: PageImage, dx: number, dy: number, now: number): void {
    this.named('Billedet flyttet')
    this.keepPicture(() => this.doc.nudgePicture(im.p, im.o, dx, dy, now))
    this.host.announce('Billedet er flyttet')
  }

  /** The picture is being dragged: a ghost of its frame follows the pointer. */
  private dragPicture(e: PointerEvent): void {
    const d = this.picDrag
    if (!d) return
    const dx = e.clientX - d.x
    const dy = e.clientY - d.y
    if (!d.moved && Math.hypot(dx, dy) < 5) return
    if (!d.moved) {
      d.moved = true
      this.host.overlay.append(d.ghost)
    }
    const page = this.doc.picturesOf(d.im.p).find(([im]) => im.o === d.im.o)?.[1] ?? 0
    Object.assign(d.ghost.style, {
      left: `${d.im.x * PX + dx}px`,
      top: `${pageTop(page) + d.im.y * PX + dy}px`,
      width: `${d.im.w * PX}px`,
      height: `${d.im.h * PX}px`,
    })
  }

  private endPictureDrag(): void {
    this.picDrag?.ghost.remove()
    this.picDrag = null
  }

  /**
   * The picture is let go. A float (or one in the line) moves its anchor to
   * the text under the pointer; a wrapped one keeps its anchor and moves by
   * what the pointer moved (its offset), unless it is dropped in another
   * paragraph, where the anchor goes. One undo step either way.
   */
  private dropPicture(e: PointerEvent): void {
    const d = this.picDrag
    this.endPictureDrag()
    if (!d?.moved || this.readOnly) return
    const { im } = d
    const dx = (e.clientX - d.x) / PX
    const dy = (e.clientY - d.y) / PX
    const to = this.posAt(e)
    const pl = this.doc.picturePlacement(im.p, im.o)
    const wrapped = !!pl && WRAP_MODES.includes(pl.mode)
    this.named('Billedet flyttet')
    if (wrapped && (pl.anchor === 'page' || (to && to[0] === im.p))) {
      this.keepPicture(() => this.doc.nudgePicture(im.p, im.o, dx, dy, performance.now()))
    } else if (to && !(to[0] === im.p && (to[1] === im.t || to[1] === im.t + 1))) {
      if (!this.edit(() => this.doc.movePicture(im.p, im.o, to, performance.now()))) return
      const [flat, off] = this.head
      const f = this.doc.picturesOf(flat).find(([x]) => (x.a === 'char' || x.c) && x.t === off - 1)
      if (f) this.selectPicture(f[0])
    } else return
    this.host.announce('Billedet er flyttet')
  }

  /** What the menu and the bar need to know of a picture: its placement, and whether it is cropped or turned. */
  private pictureState(pic: { im: PageImage } | null): PictureState {
    if (!pic) return { placement: null, cropped: false, turned: false }
    if (pic.im.bx?.l)
      return {
        placement: this.doc.picturePlacement(pic.im.p, pic.im.o),
        cropped: false,
        turned: false,
        box: true,
        captioned: !this.doc.captionDefaults(pic.im.p, pic.im.o),
      }
    const look = this.doc.pictureLook(pic.im.p, pic.im.o)
    return {
      placement: this.doc.picturePlacement(pic.im.p, pic.im.o),
      cropped: look.crop.some((v) => v > 0.0001),
      turned: look.rotation !== 0,
      captioned: !this.doc.captionDefaults(pic.im.p, pic.im.o),
    }
  }

  /** Whether the selected picture is cropped or turned (null: no picture is selected). */
  pictureLookState(): { cropped: boolean; turned: boolean } | null {
    const pic = this.selectedPicture()
    if (!pic) return null
    const { cropped, turned } = this.pictureState(pic)
    return { cropped, turned }
  }

  /** Crop, reset the crop, turn: the picture menu's other entries. One undo step each. */
  pictureAction(a: PictureAction): void {
    const pic = this.selectedPicture()
    if (!pic || this.readOnly) return
    const { im } = pic
    const keep = (name: string, say: string, f: () => Outcome) => {
      this.named(name)
      if (!this.keepPicture2(f)) return
      this.host.announce(say)
    }
    if (a === 'crop') {
      this.beginCrop()
      return
    }
    if (a === 'caption') {
      this.openCaption()
      return
    }
    if (a === 'rotation') {
      this.host.rotation(this.doc.pictureLook(im.p, im.o).rotation)
      return
    }
    if (a === 'reset-crop') {
      keep('Nulstil beskæring', 'Beskæringen er nulstillet', () =>
        this.doc.resetCrop(im.p, im.o, performance.now()),
      )
      return
    }
    const by = a === 'rotate-left' ? -90 : 90
    keep('Rotation', `Billedet er drejet 90° til ${by < 0 ? 'venstre' : 'højre'}`, () =>
      this.doc.rotatePictureBy(im.p, im.o, by, performance.now()),
    )
  }

  /** Turn the selected picture to `deg` degrees clockwise (the "Rotation…" dialog): one undo step. */
  rotatePictureTo(deg: number): void {
    const pic = this.selectedPicture()
    if (!pic || this.readOnly) return
    const { im } = pic
    this.named('Rotation')
    if (this.keepPicture2(() => this.doc.rotatePicture(im.p, im.o, deg, performance.now())))
      this.host.announce(`Billedet er drejet til ${Math.round(deg * 10) / 10}°`)
  }

  /** Start crop mode on the selected picture. */
  beginCrop(): void {
    const pic = this.selectedPicture()
    if (!pic || this.readOnly) return
    const { im, page } = pic
    const look = this.doc.pictureLook(im.p, im.o)
    if (look.rotation !== 0) {
      this.host.announce('Sæt rotationen til 0° for at beskære billedet')
      return
    }
    const src = this.doc.imageUrl(im.href)
    if (!src) return
    this.cropMode.begin(im, page, src, look.crop)
    this.draw(false)
  }

  private applyCrop(im: PageImage, crop: Crop, now: number): void {
    this.named('Beskæring')
    if (this.keepPicture2(() => this.doc.cropPicture(im.p, im.o, crop, now)))
      this.host.announce('Billedet er beskåret')
  }

  /** Like `keepPicture`, and says whether the edit was done. */
  private keepPicture2(f: () => Outcome): boolean {
    return this.keep(f, this.anchor, this.head)
  }

  /** Open the placement menu for the selected picture at a point of the window. */
  openPictureMenu(x: number, y: number): void {
    const pic = this.selectedPicture()
    if (!pic || this.readOnly) return
    this.picBar.openMenu(x, y, this.pictureState(pic))
  }

  /** An edit of a picture that leaves the selection where it was. */
  private keepPicture(f: () => Outcome): void {
    this.keep(f, this.anchor, this.head)
  }

  /**
   * Put a picture (an image file's bytes) in at `at` (the caret when none),
   * replacing a selection; the new picture is selected. Returns it, or null
   * when the core refused the file.
   */
  insertPicture(bytes: Uint8Array, at: Pos | null, now: number): PageImage | null {
    if (at) this.select(at, at, false, false)
    else this.deleteSelection(now)
    this.named('Billede')
    if (!this.edit(() => this.doc.insertPicture(this.head, bytes, now))) return null
    const [flat, off] = this.head
    const f = this.doc
      .picturesOf(flat)
      .find(([im]) => (im.a === 'char' || im.c) && im.t === off - 1)
    if (!f) return null
    this.selectPicture(f[0])
    return f[0]
  }

  /**
   * Put a text box in at `at` (the caret when none): its size in points, its
   * placement (a float at the top of its paragraph's column by default) and its
   * first text. The caret ends inside it, ready to type. Returns the box, or
   * null when the core refused.
   */
  insertTextBox(at: Pos | null, opts: TextBoxOptions, now: number): PageImage | null {
    if (at) this.select(at, at, false, false)
    else this.deleteSelection(now)
    const o = {
      w: opts.width ?? 0,
      h: opts.height ?? 0,
      mode: opts.mode ?? 'ht',
      anchor: opts.anchor ?? 'para',
      text: opts.text ?? '',
    }
    const flat = this.head[0]
    const before = new Set(this.doc.picturesOf(flat).map(([im]) => im.o))
    this.named('Tekstboks')
    if (!this.edit(() => this.doc.insertTextBox(this.head, o, now))) return null
    const f = this.doc.picturesOf(flat).find(([im]) => im.bx?.l && !before.has(im.o))
    if (!f) return null
    this.selectPicture(f[0])
    this.enterBox(f[0])
    return f[0]
  }

  select(a: Pos, h: Pos = a, keepGoal = false, scroll = true): void {
    // A selection stays in the body or in one note.
    h = this.doc.clamp(a, h)
    this.picSel = null
    // The caret left the header or footer (an undo, say).
    if (this.doc.hfPage >= 0 && h[0] < this.doc.hfBase) this.doc.setHfPage(-1)
    if (cmp(a, this.anchor) !== 0 || cmp(h, this.head) !== 0) this.pending = {}
    this.anchor = a
    this.head = h
    if (!keepGoal) this.goalX = null
    this.surface.sync()
    this.draw(scroll)
  }

  // ------------------------------------------------------------- editing

  /** Apply an edit's outcome to the view. */
  apply(out: Outcome): boolean {
    this.lastOutcome = out
    if (!out.ok) {
      this.what = 'Skrivning'
      this.solo = false
      this.host.refused(out.error ?? '')
      return false
    }
    this.record()
    this.picSel = null
    const before = this.doc.pages.length
    const touched = this.doc.absorb(out)
    if (out.structural || this.doc.notesChanged) this.view.reconcile()
    this.view.update(touched, before !== out.pages)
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
    this.what = 'Skrivning'
    this.solo = false
    this.host.refused('read-only')
    return false
  }

  /**
   * Draw a change somebody else made (the sync's): not an undo step of ours,
   * and the selection is the caller's to put back (`select`).
   */
  applyRemote(out: Outcome): void {
    this.picSel = null
    const before = this.doc.pages.length
    const touched = this.doc.absorb(out)
    if (out.structural || this.doc.notesChanged) this.view.reconcile()
    this.view.update(touched, before !== out.pages)
    this.host.changed(out, touched, true)
  }

  /**
   * Name the undo step an edit makes. Typing and deleting run together into
   * one step within a second, as the core groups them (BURST_MS).
   */
  private record(): void {
    const what = this.what
    const solo = this.solo
    this.what = 'Skrivning'
    this.solo = false
    if (this.undoing) return
    this.undone = []
    const now = performance.now()
    const top = this.done[this.done.length - 1]
    const burst = !solo && (what === 'Skrivning' || what === 'Sletning')
    if (top && burst && top.what === what && now - top.at <= 1000) top.at = now
    else this.done.push({ what, at: now, steps: 1, n: ++this.serial })
    if (this.done.length > 200) this.done.shift()
  }

  /** The next edit is an `what` (for the undo announcement). */
  private named(what: string): void {
    this.what = what
  }

  /** Delete the selection (if any); true when something was deleted. */
  deleteSelection(now: number): boolean {
    if (this.collapsed()) return false
    const [a, b] = this.ordered()
    this.named('Sletning')
    this.edit(() => this.doc.delete(a, b, now))
    return true
  }

  /** Replace a range of one paragraph (a spelling correction): one undo step. */
  replaceRange(flat: number, a: number, b: number, text: string, now: number): void {
    this.named('Stavning')
    this.edit(() => this.doc.replace(flat, a, b, text, now))
  }

  /**
   * Replace found text (find and replace): `ranges` are `[flat, from, to]`.
   * One undo step, however many; null when the core refused it.
   */
  replaceAll(ranges: [number, number, number][], text: string, now: number): ReplaceOutcome | null {
    this.named('Erstatning')
    let res: ReplaceOutcome | null = null
    this.edit(() => {
      const t0 = performance.now()
      res = this.doc.replaceAll(ranges, text, now)
      this.lastCoreMs = performance.now() - t0
      return res
    })
    return res
  }

  /** As `replaceAll`, with a replacement of its own for each range (regular-expression groups). */
  replaceEach(
    ranges: [number, number, number][],
    texts: string[],
    now: number,
  ): ReplaceOutcome | null {
    this.named('Erstatning')
    let res: ReplaceOutcome | null = null
    this.edit(() => {
      const t0 = performance.now()
      res = this.doc.replaceEach(ranges, texts, now)
      this.lastCoreMs = performance.now() - t0
      return res
    })
    return res
  }

  /** The element that has the focus while editing (the `%` menu describes itself on it). */
  get inputEl(): HTMLElement {
    return this.surface.el
  }

  /**
   * Run `f`, several edits that belong together (a `%` command and the text it
   * removes), as one step for undo and redo, named `what`.
   */
  compound(what: string, f: () => void): void {
    // The steps `f` made are the newest ones numbered after `start`: counting
    // by position would be off once the 200-step cap drops the oldest.
    const start = this.serial
    f()
    let first = this.done.length
    while (first > 0 && (this.done[first - 1]?.n ?? 0) > start) first--
    const made = this.done.splice(first)
    if (made.length === 0) return
    const steps = made.reduce((k, m) => k + (m.steps ?? 1), 0)
    this.done.push({ what, at: performance.now(), steps, n: ++this.serial })
  }

  /** Take characters `a` to `b` of paragraph `flat` out, the caret where they were. */
  removeText(flat: number, a: number, b: number, now: number): boolean {
    this.named('Kommando')
    return this.edit(() => this.doc.delete([flat, a], [flat, b], now))
  }

  /** `%fig{label}`: the picture of the document with that label, again, at the caret (the clipboard's token and parser). */
  insertFigure(label: string, now: number): boolean {
    const figs = figBlocks(figToken(label), (l) => this.doc.pictureForLabel(l))
    if (!figs) return false
    this.pasteBlocks(figs, now, figToken(label))
    return true
  }

  /** `%tekstboks{label}`: the text box of the document with that label, again, at the caret. */
  insertBoxToken(label: string, now: number): boolean {
    const token = `%tekstboks{${label.replace(/[{}\n\r]/g, ' ').trim()}}`
    const blocks = figBlocks(token, (l, box) =>
      box ? this.doc.boxForLabel(l) : this.doc.pictureForLabel(l),
    )
    if (!blocks) return false
    this.pasteBlocks(blocks, now, token)
    return true
  }

  /** A link to `href` with the selection as its text (the address itself when nothing is selected); false: refused. */
  linkTo(href: string, now: number): boolean {
    const check = this.doc.checkLink(href)
    if ('error' in check) {
      this.host.announce('Adressen kan ikke bruges som link')
      return false
    }
    const [a, b] = this.ordered()
    const text = this.collapsed() ? check.href : a[0] === b[0] ? this.selectedText() : ''
    return this.setLink(a, b, text, check.href, now)
  }

  /**
   * "- ", "* ", "1. " or "1) " typed at the start of a plain body paragraph
   * becomes a list item: the marker goes and the paragraph is made a list,
   * as one undo step (undone, the typed marker is back, as in Word).
   * Called after a typed space has landed in the paragraph.
   */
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
    this.compound('Liste', () => {
      if (!this.removeText(p, 0, o, now)) return
      this.named('Liste')
      if (this.toggleList(kind === 'number', now)) done = true
      else this.undo()
    })
    return done
  }

  typeText(text: string, now: number): void {
    this.deleteSelection(now)
    this.edit(() => this.insertAt(this.head, text, now))
  }

  /** Insert with the formatting chosen at the caret, if any. */
  insertAt(at: Pos, text: string, now: number): Outcome {
    return this.doc.insert(at, text, now, this.pending)
  }

  /**
   * Bold, italic, underline or strikethrough. Over a selection: on unless
   * all of it has it already. At a caret inside a word: the word.
   * Elsewhere: what is typed next.
   */
  toggle(
    prop: 'bold' | 'italic' | 'underline' | 'strike' | 'superscript' | 'subscript',
    now: number,
  ): void {
    // Lines need no face of their own (nor do the smaller, raised characters).
    const lines = prop !== 'bold' && prop !== 'italic'
    if (!lines && this.waitForFaces(() => this.toggle(prop, performance.now()))) return
    const idx = (
      { bold: 0, italic: 1, underline: 2, strike: 3, superscript: 4, subscript: 5 } as const
    )[prop]
    const name = {
      bold: 'Fed',
      italic: 'Kursiv',
      underline: 'Understreget',
      strike: 'Gennemstreget',
      superscript: 'Hævet skrift',
      subscript: 'Sænket skrift',
    }[prop]
    const at = this.wordAtCaret()
    if (this.collapsed() && !at) {
      const s = this.state()
      const current = s[prop]
      // Raised and lowered exclude each other: what is typed next is one or the other.
      const other =
        prop === 'superscript' ? 'subscript' : prop === 'subscript' ? 'superscript' : null
      const pending = { ...this.pending, [prop]: !current }
      if (other && !current) delete pending[other]
      this.pending = pending
      this.host.selection()
      this.host.announce(`${name} ${current ? 'fra' : 'til'}`)
      return
    }
    const [a, b] = at ?? this.ordered()
    const on = !this.doc.charValues(a, b)[prop]
    this.named(name)
    if (this.keep(() => this.doc.format(a, b, idx, on, now), this.anchor, this.head))
      this.host.announce(`${name} ${on ? 'til' : 'fra'}`)
  }

  /**
   * A change that can bring a new face (bold, italic, a style) never lays
   * out without it: until every face is in, it waits for them and runs then
   * (true: it was put off).
   */
  private waitForFaces(again: () => void): boolean {
    if (this.host.fonts.complete) return false
    this.host.announce('Henter skrifttyper …')
    this.host.fonts.rest().then(again, () => this.host.announce('Skrifttyperne kunne ikke hentes'))
    return true
  }

  /** The word the caret is inside (not at its edge), if it is collapsed. */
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

  /**
   * Font size in points, text colour, background colour or font (by name),
   * or null to take the direct formatting away. Same ranges as `toggle`:
   * selection, word, or what is typed next.
   */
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
        size: [0, 'Skriftstørrelse'],
        color: [1, 'Farve'],
        background: [2, 'Baggrund'],
        font: [3, 'Skrifttype'],
      } as const
    )[prop]
    this.named(name)
    this.keep(() => this.doc.formatValue(a, b, idx, value, now), this.anchor, this.head)
  }

  /** Align the selected paragraphs. */
  align(align: Align, now: number): void {
    const [a, b] = this.ordered()
    this.named('Justering')
    if (this.keep(() => this.doc.setAlign(a[0], b[0], align, now), this.anchor, this.head))
      this.host.announce(`Justering: ${ALIGN_NAMES[align]}`)
  }

  /** A change to the selected paragraphs' layout (the Afsnit dialog and the menu). */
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

  /** Line spacing on the selected paragraphs. */
  lineSpacing(spec: LineSpec | null, now: number): void {
    const text = !spec
      ? 'Linjeafstand som typografien'
      : spec.kind === 'percent'
        ? `Linjeafstand ${spec.value === 100 ? 'enkelt' : spec.value / 100}`.replace('.', ',')
        : `Linjeafstand ${spec.kind === 'exact' ? 'præcis' : 'mindst'} ${spec.value} punkt`
    this.paragraph({ line: spec }, text, now)
  }

  /**
   * Increase or decrease the indent by 1.25 cm. A list item changes level
   * instead (as Tab does).
   */
  indentBy(increase: boolean, now: number): void {
    const [a, b] = this.ordered()
    if (this.doc.listKind(a[0]) !== 'none') {
      this.named('Indrykning')
      this.keep(() => this.doc.indent(a[0], increase, now), this.anchor, this.head)
      return
    }
    this.named('Indrykning')
    const ok = this.keep(
      () => this.doc.changeIndent(a[0], b[0], increase ? 1.25 : -1.25, now),
      this.anchor,
      this.head,
    )
    if (ok) this.host.announce(increase ? 'Indrykning forøget' : 'Indrykning formindsket')
    else if (!increase) this.host.announce('Ingen indrykning at fjerne')
  }

  /** Space before (or after) the selected paragraphs: added, or taken away if there is some. */
  spaceAround(before: boolean, now: number): void {
    const [a, b] = this.ordered()
    const had = this.paraValues()?.[before ? 'before' : 'after'] ?? 0
    const what = `${had > 0 ? 'Fjernet' : 'Tilføjet'} afstand ${before ? 'før' : 'efter'} afsnit`
    this.named('Afstand')
    if (this.keep(() => this.doc.toggleSpace(a[0], b[0], before, now), this.anchor, this.head))
      this.host.announce(what)
  }

  /** The layout of the paragraph the selection starts in. */
  paraValues(): ParaValues | null {
    return this.doc.paraValues(this.ordered()[0][0])
  }

  /** Tab stops on the selected paragraphs (the Afsnit dialog). */
  tabStop(op: 'set' | 'clear' | 'clear-all', pos: number, kind: TabKind, now: number): boolean {
    const [a, b] = this.ordered()
    this.named('Tabulator')
    return this.keep(
      () =>
        op === 'set'
          ? this.doc.setTabStop(a[0], b[0], pos, kind, now)
          : op === 'clear'
            ? this.doc.clearTabStop(a[0], b[0], pos, now)
            : this.doc.clearTabStops(a[0], b[0], now),
      this.anchor,
      this.head,
    )
  }

  /** A page break at the caret: what follows starts a new page. */
  pageBreak(now: number): void {
    this.deleteSelection(now)
    this.named('Sideskift')
    if (this.edit(() => this.doc.insertPageBreak(this.head, now)))
      this.host.announce('Sideskift indsat')
  }

  /** A tab character at the caret (over a selection: replacing it). */
  tab(now: number): void {
    this.deleteSelection(now)
    this.named('Tabulator')
    this.edit(() => this.doc.insertTab(this.head, now))
  }

  /** Give the selection a language, or the paragraph at a caret (one undo step). */
  setLanguage(lang: LangChoice, now: number): void {
    const [a, b] = this.ordered()
    this.named('Sprog')
    if (this.keep(() => this.doc.setLanguage(a, b, lang, now), this.anchor, this.head))
      this.host.announce(`Sprog: ${LANGUAGE_NAMES[lang]}`)
  }

  /** The language at the caret or over the selection. */
  language(): LangValue {
    const [a, b] = this.ordered()
    return this.doc.languageAt(a, b)
  }

  /** A page number (or, `count`, the number of pages) at the caret: a field, drawn per page. */
  pageField(count: boolean, now: number): void {
    this.deleteSelection(now)
    this.named(count ? 'Antal sider' : 'Sidetal')
    if (this.edit(() => this.doc.insertPageField(this.head, count, now)))
      this.host.announce(count ? 'Antal sider indsat' : 'Sidetal indsat')
  }

  /** A table of contents at the caret: one undo step. */
  insertToc(now: number): boolean {
    this.named('Indholdsfortegnelse')
    const ok = this.edit(() => this.doc.insertToc(this.head, now))
    if (ok) this.host.announce('Indholdsfortegnelse indsat')
    return ok
  }

  /** Whether the caret is in a table of contents. */
  inToc(): boolean {
    return this.doc.tocAt(this.head[0])
  }

  /** Make the table of contents again from the headings and the pages: one undo step. */
  updateToc(now: number): boolean {
    this.named('Opdater indholdsfortegnelse')
    const ok = this.keep(() => this.doc.updateToc(now), this.anchor, this.head)
    if (ok) this.host.announce('Indholdsfortegnelse opdateret')
    return ok
  }

  /** What a caption would go on: the selected picture or box, else the table the caret is in (`ord` -1). */
  private captionSubject(): { flat: number; ord: number } | null {
    const pic = this.selectedPicture()
    if (pic) return { flat: pic.im.p, ord: pic.im.o }
    return this.doc.inTable(this.head[0]) ? { flat: this.head[0], ord: -1 } : null
  }

  /** true when "Billedtekst…" can run here, else why not (for the command). */
  captionState(): true | string {
    if (this.readOnly) return 'Dokumentet er skrivebeskyttet'
    const sub = this.captionSubject()
    if (!sub) return 'Markér et billede eller en tekstboks, eller stå i en tabel'
    return this.doc.captionDefaults(sub.flat, sub.ord) ? true : 'Der er en billedtekst allerede'
  }

  /** Open the caption dialog for the selected picture, box or table. */
  openCaption(): void {
    const sub = this.captionSubject()
    const d = sub && this.doc.captionDefaults(sub.flat, sub.ord)
    if (!d || this.readOnly) return
    this.host.caption(d)
  }

  /** The caption dialog's OK: "Figur N: text" below or above the picture, box or table. One undo step. */
  addCaption(label: string, above: boolean, text: string, now: number): boolean {
    const sub = this.captionSubject()
    if (!sub) return false
    this.named('Billedtekst')
    const ok = this.edit(() => this.doc.addCaption(sub.flat, sub.ord, label, above, text, now))
    if (ok) this.host.announce(`Billedtekst indsat: ${label}`)
    return ok
  }

  /** Open the reference picker. */
  openReference(): void {
    if (this.canEditHere()) this.host.reference()
  }

  /** The picker's OK: a reference to `key` at the caret (replacing a selection). One undo step. */
  insertReference(key: string, format: XrefFormat, withWord: boolean, now: number): boolean {
    this.deleteSelection(now)
    this.named('Henvisning')
    const ok = this.edit(() =>
      this.doc.insertReference(this.head[0], this.head[1], key, format, withWord, now),
    )
    if (ok) this.host.announce('Henvisning indsat')
    return ok
  }

  /** Ctrl/Cmd+click on a reference: the caret goes to its target. True when there was a reference there. */
  followReference(at: Pos): boolean {
    const t = this.doc.referenceTarget(at[0], at[1])
    if (t === null) return false
    if (t === 'broken') {
      this.host.announce('Henvisningen peger på noget, der ikke findes mere')
      return true
    }
    this.select(t)
    this.focus()
    this.host.announce('Gik til henvisningens mål')
    return true
  }

  /** The references that point at nothing: where each is and what it says. */
  brokenReferences(): [number, number, string][] {
    return this.doc.brokenReferences()
  }

  /** Put the caret at a broken reference. */
  goToReference(flat: number, offset: number): void {
    this.select([flat, offset])
    this.focus()
  }

  /** The date or time in format `id` at the caret (replacing a selection): an automatic field, or its text. */
  dateTime(id: string, auto: boolean, now: number): void {
    this.deleteSelection(now)
    this.named(auto ? 'Dato og klokkeslæt' : 'Dato')
    if (this.edit(() => this.doc.insertDateTime(this.head, id, auto, now)))
      this.host.announce(auto ? 'Dato indsat som felt, der opdateres' : 'Dato indsat')
  }

  /** The page setup of the page style under the caret's page (or the first page). */
  pageSetup(): PageSetup | null {
    const w = this.doc.hfPage >= 0 ? { page: this.doc.hfPage } : this.doc.where(this.head[0])
    return this.doc.pageSetup(this.doc.pageStyle(w?.page ?? 0))
  }

  /** Change a page style's setup: one undo step. */
  setPageSetup(setup: PageSetup, now: number): boolean {
    this.named('Sideopsætning')
    return this.edit(() => this.doc.setPageSetup(setup.style, setup, now))
  }

  /** Bulleted or numbered list on the selected paragraphs. */
  toggleList(numbered: boolean, now: number): boolean {
    const [a, b] = this.ordered()
    this.named('Liste')
    // The text is the same: the caret and the selection stay where they were.
    if (!this.keep(() => this.doc.toggleList(a[0], b[0], numbered, now), this.anchor, this.head))
      return false
    const kind = this.doc.listKind(this.head[0])
    this.host.announce(
      kind === 'bullet' ? 'Punktliste' : kind === 'number' ? 'Nummereret liste' : 'Ikke en liste',
    )
    return true
  }

  /** A table of `rows` by `cols` at the caret (`%tabel{3x4}`). */
  insertTable(rows: number, cols: number, now: number): boolean {
    this.named('Tabel')
    return this.edit(() => this.doc.insertTable(this.head[0], rows, cols, now))
  }

  /** A table edit at the caret (the Tabel menu). */
  tableEdit(op: TableOp, now: number): void {
    const f = this.head[0]
    const d = this.doc
    this.named('Tabel')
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

  /**
   * Insert a footnote (or endnote) at the caret and put the caret in its
   * (empty) paragraph, where its text is typed. Returns the new note's first
   * paragraph, or null if refused.
   */
  insertNote(endnote: boolean, now: number): NotePara | null {
    this.deleteSelection(now)
    this.named(endnote ? 'Slutnote' : 'Fodnote')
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

  /** The note cited at the caret (at or right after its citation), if any. */
  citedNote(): NotePara | undefined {
    const [flat, off] = this.head
    if (this.doc.noteOf(flat)) return undefined
    const k = this.doc.noteAt(flat, off)
    if (k < 0) return undefined
    return this.doc.noteParas.find((p) => p.note[0] === flat && p.note[1] === k && p.note[2] === 0)
  }

  /** From a citation to the end of its note's text. */
  goToNote(n: NotePara): void {
    const [, last] = this.doc.region(n.flat)
    this.select([last, this.doc.length(last)])
    this.focus()
  }

  /** From a note back to just after its citation in the text. */
  backToCitation(): void {
    const n = this.doc.noteOf(this.head[0])
    if (!n) return
    this.select([n.note[0], n.at + [...n.label].length])
    this.focus()
  }

  // ------------------------------------------------------------- links

  /**
   * What the link dialog starts from: the selection (several paragraphs: the
   * text is left as it is), or the link the caret is in (all of it), or
   * nothing. `link` is set when the range is, or lies inside, an existing link.
   */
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

  /** The caret is in a paragraph that can be edited (not a locked part of the document). */
  canEditHere(): boolean {
    return !this.readOnly && this.doc.s.editable(this.head[0])
  }

  /** Make or change a link (the dialog's OK): one undo step. */
  setLink(a: Pos, b: Pos, text: string, href: string, now: number): boolean {
    this.named('Link')
    const ok = this.edit(() => this.doc.setLink(a, b, text, href, now))
    if (!ok) return false
    const l = this.doc.linkAt(this.head)
    this.host.announce(l ? `Link til ${l.href}` : 'Link indsat')
    return true
  }

  /** Take the link at the caret (or on the selection) away: "Fjern link". */
  removeLink(now: number): boolean {
    const [a, b] = this.ordered()
    this.named('Fjern link')
    const ok = this.keep(() => this.doc.removeLink(a, b, now), this.anchor, this.head)
    if (ok) this.host.announce('Link fjernet')
    return ok
  }

  /** The link the caret is in (or touches), if any. */
  linkAtCaret(): LinkInfo | null {
    return this.collapsed() ? this.doc.linkAt(this.head) : null
  }

  /**
   * The link under a point, if there is one: the point must be on the link's
   * text (a click beside the end of a line is not on it).
   */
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

  /**
   * Follow a link: http, https and mailto in a new tab, with `noopener`; a
   * `#bookmark` by moving the caret to it. Anything else is not opened (a
   * file can hold any address).
   */
  openLink(link: LinkInfo): boolean {
    if (link.internal) {
      const at = this.doc.bookmark(link.href.slice(1))
      if (!at) {
        this.host.announce('Bogmærket findes ikke')
        return false
      }
      this.select(at)
      this.focus()
      this.host.announce('Gik til bogmærket')
      return true
    }
    if (!link.safe) {
      this.host.announce('Linket kan ikke åbnes: kun http, https og mailto')
      return false
    }
    const a = this.host.scope.document.createElement('a')
    a.href = link.href
    a.rel = 'noopener noreferrer'
    if (!link.href.toLowerCase().startsWith('mailto:')) a.target = '_blank'
    a.click()
    return true
  }

  /** Give the selected paragraphs a style. */
  setStyle(name: string, now: number): void {
    if (this.waitForFaces(() => this.setStyle(name, performance.now()))) return
    const [a, b] = this.ordered()
    this.named('Typografi')
    if (!this.keep(() => this.doc.setStyle(a[0], b[0], name, now), this.anchor, this.head)) return
    this.host.announce(this.doc.paraStyle(this.head[0])?.display || name)
  }

  /** Heading level 1 to 6 (Ctrl+Alt+1 to 6): the document's own style of that level. */
  heading(level: number, now: number): void {
    const s = this.doc.styles().find((x) => x.level === level)
    // A document without that level gets the standard style when it is first used.
    this.setStyle(s?.name ?? `Heading_20_${level}`, now)
  }

  /** The formatting at the caret or over the selection (pending included). */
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

  /** An edit that keeps the selection where it was (formatting). */
  private keep(f: () => Outcome, anchor: Pos, head: Pos): boolean {
    const sel = this.picSel
    if (this.readOnly) return this.refuseReadOnly()
    const top = this.done[this.done.length - 1]
    const ids = (): Ids => [this.doc.idOf(anchor[0]), this.doc.idOf(head[0])]
    const before = ids()
    const out = f()
    // A command's step: never part of the typing before it.
    this.solo = true
    if (!this.apply(out)) return false
    // The step this edit made (not one it ran into, as typing runs together).
    const made = this.done[this.done.length - 1]
    if (made && made !== top && !this.undoing) made.sel = { anchor, head, before, after: ids() }
    this.picSel = sel
    this.anchor = anchor
    this.head = head
    this.surface.sync()
    this.draw(false)
    return true
  }

  enter(now: number): void {
    this.deleteSelection(now)
    this.named('Nyt afsnit')
    this.edit(() => this.doc.split(this.head, now))
  }

  // At the start of a note's first paragraph (the end of its last) there
  // is nothing to join: the note's text stops there.
  backspace(now: number): void {
    if (this.deleteSelection(now)) return
    const [p, o] = this.head
    this.named('Sletning')
    if (o > 0) this.edit(() => this.doc.delete([p, o - 1], [p, o], now))
    else if (this.doc.listKind(p) !== 'none') {
      // At the start of a list item the bullet goes first (an item in a
      // nested list: one level out), as in Word; the text stays where it is.
      if (this.doc.listLevel(p) > 0) this.named('Indrykning')
      else this.named('Liste')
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
    this.named('Sletning')
    if (o < this.doc.length(p)) this.edit(() => this.doc.delete([p, o], [p, o + 1], now))
    else if (p < this.doc.region(p)[1]) this.edit(() => this.doc.delete([p, o], [p + 1, 0], now))
  }

  /** Put the selection of a text-neutral step back after its undo or redo. */
  private restore(sel: Sel, undo: boolean): void {
    const [a, h] = [sel.anchor, sel.head]
    const ids = undo ? sel.before : sel.after
    if (this.doc.idOf(a[0]) !== ids[0] || this.doc.idOf(h[0]) !== ids[1]) return
    const at = (p: Pos): Pos => [p[0], Math.min(p[1], this.doc.length(p[0]))]
    // edit() has scrolled to the core's caret already: scroll again only if
    // the selection puts the caret somewhere else.
    const head = at(h)
    this.select(at(a), head, false, cmp(head, this.head) !== 0)
  }

  undo(): void {
    if (!this.doc.s.can_undo()) {
      this.host.announce('Intet at fortryde')
      return
    }
    const was = this.done.pop()
    // A step that was several edits made together (a `%` command and the text
    // it removed) is taken back together.
    const steps = was?.steps ?? 1
    this.undoing = true
    let ok = true
    for (let i = 0; i < steps && ok && (i === 0 || this.doc.s.can_undo()); i++)
      ok = this.edit(() => this.doc.undo())
    this.undoing = false
    if (!ok) return
    if (was) this.undone.push({ what: was.what, steps, ...(was.sel ? { sel: was.sel } : {}) })
    if (was?.sel) this.restore(was.sel, true)
    this.host.announce(`Fortrudt: ${was ? was.what.toLowerCase() : 'ændring'}`)
  }

  redo(): void {
    if (!this.doc.s.can_redo()) {
      this.host.announce('Intet at gentage')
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
    this.host.announce(`Gentaget: ${was ? was.what.toLowerCase() : 'ændring'}`)
  }

  /** The selected text, paragraphs separated by line breaks. */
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

  /** The first and last paragraphs shown (not hidden text) of the region the caret is in. */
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
    // The caret stays in its region (the body, or its note).
    const [lo, hi] = this.doc.region(p)
    // Hidden paragraphs have no lines to stand in: the caret goes past them.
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

  // Returns whatever the action returned (nothing): the early returns keep
  // each case one line.
  onKey(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return
    if (this.host.preKey?.(e)) return
    const mod = e.metaKey || e.ctrlKey
    const word = e.altKey || (e.ctrlKey && !e.metaKey)
    const now = e.timeStamp
    const move = (to: Pos, keepGoal = false) => {
      e.preventDefault()
      this.select(e.shiftKey ? this.anchor : to, to, keepGoal)
    }
    // Crop mode takes Enter, Escape and the arrow keys.
    if (this.cropMode.active && this.cropMode.key(e)) return
    // A selected picture: Delete and Backspace take it out, Escape leaves it,
    // Enter goes on below it (the arrow keys move off it as over any selection).
    const pic = this.selectedPicture()
    if (pic && !mod && !e.altKey && !this.readOnly) {
      if (e.key === 'Delete' || e.key === 'Backspace') {
        e.preventDefault()
        return this.deletePicture(pic, now)
      }
      if (e.key === 'Escape') {
        e.preventDefault()
        return this.select(this.ordered()[1])
      }
      if (e.key === 'Enter' && pic.im.bx?.l) {
        e.preventDefault()
        return this.enterBox(pic.im)
      }
      if (e.key === 'Enter') this.select(this.ordered()[1])
      // Arrow keys nudge a floating picture (Shift: further); a picture in the
      // line or a float by rule has no offset, and they move the caret off it.
      const n = pictureNudge(e)
      if (n && this.nudgeable(pic.im)) {
        e.preventDefault()
        return this.nudgePicture(pic.im, n[0], n[1], now)
      }
    }
    if (pic && !this.readOnly && isMenuKey(e)) {
      e.preventDefault()
      const r = this.host.docEl.getBoundingClientRect()
      return this.openPictureMenu(
        r.left + pic.im.x * PX,
        r.top + pageTop(pic.page) + (pic.im.y + pic.im.h) * PX,
      )
    }
    if (e.key === 'Escape' && !mod && !e.altKey && !pic && this.leaveBox()) {
      e.preventDefault()
      return
    }
    if (e.key === 'Escape' && !mod && !e.altKey && this.inHeaderFooter()) {
      e.preventDefault()
      return this.leaveHeaderFooter()
    }
    switch (e.key) {
      case 'ArrowLeft':
        if (!e.shiftKey && !this.collapsed()) return move(this.ordered()[0])
        return move(
          e.metaKey ? [this.head[0], this.lineEnds(this.head)[0]] : this.step(this.head, -1, word),
        )
      case 'ArrowRight':
        if (!e.shiftKey && !this.collapsed()) return move(this.ordered()[1])
        return move(
          e.metaKey ? [this.head[0], this.lineEnds(this.head)[1]] : this.step(this.head, 1, word),
        )
      case 'ArrowUp':
      case 'ArrowDown': {
        const c = this.doc.locate(this.head[0], this.head[1])
        this.goalX ??= (c[2] as number) ?? 0
        const g = this.goalX
        const to = this.doc.s.vertical(this.head[0], this.head[1], g, e.key === 'ArrowUp' ? -1 : 1)
        if (to.length === 2) move([to[0] as number, to[1] as number], true)
        else e.preventDefault()
        this.goalX = g
        return
      }
      case 'Home':
        return move(mod ? [this.firstShown(), 0] : [this.head[0], this.lineEnds(this.head)[0]])
      case 'End': {
        if (mod) {
          const last = this.lastShown()
          return move([last, this.doc.length(last)])
        }
        return move([this.head[0], this.lineEnds(this.head)[1]])
      }
      case 'Enter':
        if (this.readOnly) return void this.refuseReadOnly()
        e.preventDefault()
        // Ctrl/Cmd+Enter: a page break, as in LibreOffice and Word.
        if (mod && !e.altKey && !e.shiftKey) return this.pageBreak(now)
        return this.enter(now)
      // Deletions the surface can't make: across a paragraph boundary, or
      // over a selection spanning paragraphs (each surface holds one
      // paragraph). Safari fires no beforeinput for Backspace at the start
      // of a textarea, so the textarea path needs this too.
      case 'Backspace':
      case 'Delete': {
        if (this.readOnly) return void this.refuseReadOnly()
        const back = e.key === 'Backspace'
        const atEdge = back ? this.head[1] === 0 : this.head[1] === this.doc.length(this.head[0])
        const across = !this.collapsed() && this.anchor[0] !== this.head[0]
        if (across || (this.collapsed() && atEdge) || (this.useEC && !this.collapsed())) {
          e.preventDefault()
          if (back) this.backspace(now)
          else this.forwardDelete(now)
        }
        return
      }
      case 'Tab': {
        // In a list item: a level in or out. In a table cell: the next
        // (Shift+Tab: previous) cell. Elsewhere in the text: a tab character
        // (F6 leaves the document by keyboard; Shift+Tab does too).
        if (mod || e.altKey || this.readOnly) return
        const at = this.head
        if (this.doc.listKind(at[0]) === 'none') {
          if (!this.doc.inTable(at[0])) {
            if (e.shiftKey) return
            e.preventDefault()
            return this.tab(now)
          }
          // Tab in the last cell adds a row.
          e.preventDefault()
          const out = this.doc.tableTab(at[0], e.shiftKey, now)
          this.named('Tabel')
          if (out.structural) this.edit(() => out)
          else if (out.ok) this.select(out.caret)
          else this.host.refused(out.error ?? '')
          return
        }
        e.preventDefault()
        this.named('Indrykning')
        this.keep(() => this.doc.indent(at[0], !e.shiftKey, now), this.anchor, this.head)
        return
      }
    }
    if (this.readOnly) {
      // Nothing below changes the document but "select all" (and Ctrl+S, which a read-only one ignores).
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a') {
        e.preventDefault()
        const last = this.lastShown()
        this.select([this.firstShown(), 0], [last, this.doc.length(last)], false, false)
      }
      return
    }
    // Ctrl+Alt+1 to 6: headings (by code: Alt changes the character on a Mac).
    const digit = /^Digit([1-6])$/.exec(e.code)
    if (mod && e.altKey && !e.shiftKey && digit) {
      e.preventDefault()
      return this.heading(Number(digit[1]), now)
    }
    const k = e.key.toLowerCase()
    // Shift+Ctrl/Cmd+V: the paste that follows is plain text.
    if (mod && e.shiftKey && k === 'v') this.plainUntil = performance.now() + 1500
    if (mod && k === 'a') {
      e.preventDefault()
      const last = this.lastShown()
      return this.select([this.firstShown(), 0], [last, this.doc.length(last)], false, false)
    }
    if (matches(e, 'link')) {
      e.preventDefault()
      return this.host.insertLink()
    }
    if (matches(e, 'bullets') || matches(e, 'numbers')) {
      e.preventDefault()
      return this.toggleList(matches(e, 'numbers'), now)
    }
    if (mod && k === 'z') {
      e.preventDefault()
      return e.shiftKey ? this.redo() : this.undo()
    }
    if (mod && k === 'y') {
      e.preventDefault()
      return this.redo()
    }
    if (mod && k === 's') {
      e.preventDefault()
      return this.host.save()
    }
    if (mod && (k === 'b' || k === 'i' || k === 'u') && !e.altKey) {
      e.preventDefault()
      return this.toggle(k === 'b' ? 'bold' : k === 'i' ? 'italic' : 'underline', now)
    }
    // Hævet skrift: Ctrl/Cmd+Skift+= ; sænket skrift: Ctrl/Cmd+= (as in Word).
    if (mod && !e.altKey && (e.code === 'Equal' || k === '=' || k === '+')) {
      if (e.shiftKey || k === '+') {
        e.preventDefault()
        return this.toggle('superscript', now)
      }
      e.preventDefault()
      return this.toggle('subscript', now)
    }
    const aligns: Record<string, Align> = { l: 'start', e: 'center', r: 'end', j: 'justify' }
    if (mod && !e.altKey && !e.shiftKey && aligns[k]) {
      e.preventDefault()
      return this.align(aligns[k] as Align, now)
    }
    // Typing over a selection that spans paragraphs: the surface only
    // holds one, so delete it here first and let the key through.
    if (!mod && e.key.length === 1 && !this.collapsed() && this.anchor[0] !== this.head[0]) {
      this.deleteSelection(now)
      this.surface.sync()
    }
  }

  // ------------------------------------------------------------- mouse

  /** The caret is in a header or footer (drawn on every page: `doc.hfPage` is its page). */
  inHeaderFooter(): boolean {
    return this.doc.hfPage >= 0 && this.head[0] >= this.doc.hfBase
  }

  /**
   * Leave the header or footer for the body: the first paragraph of the
   * page the caret was on, or of the document. Escape does it.
   */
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
    this.host.announce('Tilbage i teksten')
  }

  /** Put the caret in the header or footer under (x, y) on `page`, if there is one. */
  private enterHeaderFooter(page: number, x: number, y: number): Pos | null {
    const zone = this.doc.hfZone(page, y)
    if (!zone) return null
    const at = this.doc.hitHf(page, x, y)
    if (!at) return null
    if (!this.inHeaderFooter()) this.host.announce(zone === 1 ? 'Sidehoved' : 'Sidefod')
    this.doc.setHfPage(page)
    return at
  }

  posAt(e: { clientX: number; clientY: number }): Pos | null {
    const r = this.host.docEl.getBoundingClientRect()
    const { page, x, y } = this.view.toPage(e.clientX - r.left, e.clientY - r.top)
    // In a header or footer the pointer picks places there, on that page.
    if (this.inHeaderFooter()) return page === this.doc.hfPage ? this.doc.hitHf(page, x, y) : null
    // A point inside a text box is a place in its text.
    const inBox = this.doc.hitBox(page, x, y)
    if (inBox) return inBox
    const h = this.doc.s.hit(page, x, y)
    return h.length === 2 ? [h[0] as number, h[1] as number] : null
  }

  /**
   * The word (letters and digits), the run of spaces, or the run of one
   * punctuation mark at `p` (1), or its whole paragraph (2 and more): what
   * a double and a triple click select.
   */
  private unitAt(p: Pos, clicks: number): [Pos, Pos] {
    const text = [...this.doc.text(p[0])]
    if (clicks >= 3)
      return [
        [p[0], 0],
        [p[0], text.length],
      ]
    const word = (c: string | undefined) => c !== undefined && /[\p{L}\p{N}]/u.test(c)
    const space = (c: string | undefined) => c !== undefined && /\s/u.test(c)
    // On a word's end (or the paragraph's), the character before counts.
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
    // Clicks in a row at one place (the browser's `detail` is 0 for
    // pointer events in Chromium): 2 selects a word, 3 the paragraph, and a
    // drag from there extends by words or paragraphs.
    let clicks = 0
    let last = { t: -1e9, x: 0, y: 0 }
    let unit: [Pos, Pos] | null = null
    const count = (e: PointerEvent) => {
      const near = Math.hypot(e.clientX - last.x, e.clientY - last.y) < 6
      clicks = e.timeStamp - last.t < 500 && near ? Math.min(clicks + 1, 3) : 1
      last = { t: e.timeStamp, x: e.clientX, y: e.clientY }
      return clicks
    }
    /** Select the word or paragraph at `p` (`n` clicks); true if `n` > 1. */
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
      // A picture is selected, not a place in the text.
      let pic = this.pictureUnder(e)
      // A text box that is not selected is typed in: a click is a place in its
      // text. Once selected (its chip, Escape), it is dragged like a picture.
      if (pic?.bx?.l && !this.isSelected(pic) && this.posAt(e)) pic = null
      if (pic) {
        e.preventDefault()
        this.selectPicture(pic)
        // Held and moved, it is dragged to another place.
        if (!this.readOnly && e.pointerType !== 'touch') {
          const ghost = document.createElement('div')
          ghost.className = 'pic-ghost'
          this.picDrag = { im: pic, x: e.clientX, y: e.clientY, moved: false, ghost }
          el.setPointerCapture(e.pointerId)
        }
        return
      }
      // Ctrl/Cmd+click follows a link or a reference; a plain click only places the caret.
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
      if (e.pointerType === 'touch') return // a tap places the caret on pointerup
      e.preventDefault()
      const n = e.shiftKey ? 1 : count(e)
      // A double click in the header or footer area edits it; a click there
      // while editing it stays; a click elsewhere goes back to the body.
      const inHf = this.inHeaderFooter()
      if (inHf || n >= 2) {
        const r = this.host.docEl.getBoundingClientRect()
        const w = this.view.toPage(e.clientX - r.left, e.clientY - r.top)
        const at = e.shiftKey ? null : this.enterHeaderFooter(w.page, w.x, w.y)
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
      if (this.picDrag) return this.dragPicture(e)
      if (!dragging) return
      // A drag doesn't leave the region it started in (the body, or a note).
      const at = this.posAt(e)
      const p = at && this.doc.clamp(this.anchor, at)
      if (!p) return
      if (unit) {
        // By whole words or paragraphs: the first one stays selected, and
        // the selection reaches the far side of the one under the pointer.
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
    el.addEventListener('pointercancel', () => this.endPictureDrag())
    // A right click on a picture opens its placement menu.
    el.addEventListener('contextmenu', (e) => {
      const pic = this.pictureUnder(e)
      if (!pic || this.readOnly) return
      e.preventDefault()
      this.selectPicture(pic)
      this.openPictureMenu(e.clientX, e.clientY)
    })
    el.addEventListener('pointerup', (e) => {
      if (this.picDrag) return this.dropPicture(e)
      dragging = false
      if (downAt?.type === 'touch' && Math.hypot(e.clientX - downAt.x, e.clientY - downAt.y) < 10) {
        const p = this.posAt(e)
        if (p) {
          // A double tap selects the word, a triple tap the paragraph.
          if (!selectUnit(p, count(e))) this.select(p, p, false, false)
          this.focus()
        }
      }
      downAt = null
      this.surface.sync()
    })
  }

  // ------------------------------------------------------------- clipboard

  /**
   * Copy, cut and paste, for both surfaces alike (see `clipboard.ts`): plain
   * text, HTML and skriv's own blocks go out; skriv's blocks, then HTML,
   * then plain text come in. Shift+Ctrl/Cmd+V pastes plain text.
   */
  private clipboard(): void {
    const inside = (e: Event) => this.host.docEl.contains(e.target as Node)
    const put = (e: ClipboardEvent) => {
      const [a, b] = this.ordered()
      const blocks = this.doc.copyBlocks(a, b)
      const dt = e.clipboardData
      if (!dt) return
      // A picture's chip is `%fig{...}` in the plain text.
      // A reference is `%ref{...}`.
      const json = JSON.stringify(blocks)
      const tokens = json.includes('"pic":') || json.includes('"xref":')
      const text = tokens ? blocksToText(blocks) : this.selectedText()
      dt.setData('text/plain', text)
      rememberCopy(blocks, text)
      if (blocks.length === 0) return
      dt.setData('text/html', blocksToHtml(blocks))
      try {
        dt.setData('application/x-skriv', JSON.stringify(blocks))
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
      // An image on the clipboard (a screenshot, a copied picture) goes in as a picture.
      const files = [...dt.files].filter(isPictureFile)
      if (files.length) {
        this.host.pictures(files, null)
        return
      }
      const plain = this.plainUntil > performance.now()
      this.plainUntil = 0
      const text = dt.getData('text/plain').replace(/\r\n?/g, '\n')
      if (!plain) {
        const blocks = blocksFromClipboard(dt)
        if (blocks && !isPlainText(blocks)) {
          this.pasteBlocks(blocks, e.timeStamp, text)
          return
        }
        // One plain paragraph in HTML: the text, as it is typed.
        if (blocks && !text) {
          this.pasteText(blocksToText(blocks), e.timeStamp)
          return
        }
      }
      // `%fig{...}` brings the picture back if its bytes are known (this
      // document, or the copy just made here); otherwise it stays text.
      if (text && !plain) {
        const figs = figBlocks(text, (label, box) =>
          box ? this.doc.boxForLabel(label) : this.doc.pictureForLabel(label),
        )
        if (figs) {
          this.pasteBlocks(figs, e.timeStamp, text)
          return
        }
      }
      // `%ref{Figur 3}` is a reference again when one target has that label.
      const ref = plain ? null : /^%ref\{([^{}\n]+)\}$/.exec(text)
      if (ref?.[1] && this.pasteReference(ref[1], e.timeStamp)) return
      if (text) this.pasteText(text, e.timeStamp)
    })
  }

  /** A pasted `%ref{label}`: a reference to the one target with that label; false when there is not one. */
  private pasteReference(label: string, now: number): boolean {
    this.deleteSelection(now)
    this.named('Henvisning')
    const [flat, off] = this.head
    const out = this.doc.pasteReferenceToken(flat, off, label, now)
    if (!out?.ok || !this.apply(out)) return false
    this.surface.sync()
    this.draw()
    return true
  }

  /** Plain text: what is typed, but a selection and the text are one undo step. */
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

  /**
   * Replace the selection with blocks, as one undo step. Bold, italic and
   * headings may need a face that is still coming: wait for it. A paste the
   * core refuses (across a table's cells) falls back to the text.
   */
  pasteBlocks(blocks: Block[], now: number, text = ''): void {
    const formatted = blocks.some(
      (b) => b.heading || b.style || b.table || b.runs?.some((r) => r.b || r.i),
    )
    if (formatted && this.waitForFaces(() => this.pasteBlocks(blocks, performance.now(), text)))
      return
    const [a, b] = this.ordered()
    this.named('Indsæt')
    if (this.edit(() => this.doc.pasteBlocks(a, b, blocks, now))) return
    if (text) this.typeText(text, now)
  }
}

// ------------------------------------------------------------- surfaces

interface Surface {
  readonly name: string
  /** The element that has the focus while editing. */
  readonly el: HTMLElement
  focus(): void
  /** Load the caret's paragraph and the selection into the surface. */
  sync(): void
  /** Tell the surface where the caret is on screen (IME windows). */
  place(caret: DOMRect): void
  /** Mirror our selection into the DOM (for assistive technology). */
  mirror(): void
  /** Take text, or stop taking it (a read-only document). */
  setEditable(on: boolean): void
}

function domPoint(ed: Editing, pos: Pos): [Node, number] | null {
  const id = ed.doc.idOf(pos[0])
  const el = id ? ed.view.paraEls.get(id) : undefined
  if (!el) return null
  let best: [Node, number] | null = [el, 0]
  for (const span of el.querySelectorAll<HTMLElement>('.r')) {
    const s = Number(span.dataset.s)
    const t = span.firstChild
    if (!t) continue
    const text = t.textContent ?? ''
    const n = [...text].length
    if (pos[1] >= s && pos[1] <= s + n) best = [t, toUnits(text, pos[1] - s)]
    if (pos[1] < s + n) break
  }
  return best
}

class EditContextSurface implements Surface {
  readonly name = 'EditContext'
  get el(): HTMLElement {
    return this.ed.host.flowEl
  }
  ec: EditContext
  para = -1
  text = ''

  constructor(readonly ed: Editing) {
    const flowEl = ed.host.flowEl
    this.ec = new EditContext()
    // A read-only document takes no text: with no EditContext the element
    // is only focusable, and keys reach `onKey` as they do anyway.
    flowEl.editContext = ed.host.readOnly ? null : this.ec
    if (ed.host.readOnly) flowEl.setAttribute('aria-readonly', 'true')
    flowEl.tabIndex = 0
    // The editing host is an editable, multi-line text area to assistive
    // technology; the headings, lists and tables inside it keep their roles.
    flowEl.setAttribute('role', 'textbox')
    flowEl.setAttribute('aria-multiline', 'true')
    flowEl.setAttribute('aria-label', 'Dokumenttekst')
    flowEl.addEventListener('focus', () => this.mirror())
    this.ec.addEventListener('textupdate', (e) => this.onText(e as TextUpdateEvent))
    this.ec.addEventListener('textformatupdate', (e) => {
      const fs = (e as TextFormatUpdateEvent).getTextFormats()
      const f0 = fs[0]
      ed.composing = f0 ? [this.para, toChars(this.text, f0.rangeStart)] : null
      ed.draw(false)
    })
    this.ec.addEventListener('compositionstart', () => {
      this.ime = true
    })
    this.ec.addEventListener('compositionend', () => {
      this.ime = false
      ed.composing = null
      ed.draw(false)
    })
    this.ec.addEventListener('characterboundsupdate', (e) => {
      const ev = e as CharacterBoundsUpdateEvent
      const rects: DOMRect[] = []
      const base = ed.host.docEl.getBoundingClientRect()
      for (let u = ev.rangeStart; u < ev.rangeEnd; u++) {
        const c = ed.doc.locate(this.para, toChars(this.text, u))
        const c2 = ed.doc.locate(this.para, toChars(this.text, u + 1))
        if (c.length < 5 || c2.length < 5) continue
        const [pg, , x, y, h] = c as unknown as number[]
        const x2 = (c2[1] === c[1] ? (c2[2] as number) : (x as number) + 4) * PX
        rects.push(
          new DOMRect(
            base.left + (x as number) * PX,
            base.top + pageTop(pg as number) + (y as number) * PX,
            Math.max(1, x2 - (x as number) * PX),
            (h as number) * PX,
          ),
        )
      }
      this.ec.updateCharacterBounds(ev.rangeStart, rects)
    })
  }

  setEditable(on: boolean): void {
    const flowEl = this.ed.host.flowEl
    flowEl.editContext = on ? this.ec : null
    if (on) flowEl.removeAttribute('aria-readonly')
    else flowEl.setAttribute('aria-readonly', 'true')
    if (on) {
      this.para = -1
      this.sync()
    }
  }

  /** An IME is composing (its text is not what the person typed, as the `%` menu reads it). */
  private ime = false

  onText(e: TextUpdateEvent): void {
    // The text of this event is typed, unless an IME is composing it.
    this.ed.typing = !!e.text && !this.ime
    try {
      this.textUpdate(e)
      if (this.ed.typing && e.text === ' ' && this.ed.autoformatList(e.timeStamp)) this.sync()
    } finally {
      this.ed.typing = false
    }
  }

  private textUpdate(e: TextUpdateEvent): void {
    const ed = this.ed
    if (ed.readOnly) {
      this.sync()
      return
    }
    // The EditContext has already changed its own copy of the paragraph.
    const a = toChars(this.text, e.updateRangeStart)
    const b = toChars(this.text, e.updateRangeEnd)
    const p = this.para
    let out: Outcome | null = null
    if (b > a) out = ed.doc.delete([p, a], [p, b], e.timeStamp)
    if (e.text && (!out || out.ok)) out = ed.insertAt([p, a], e.text, e.timeStamp)
    if (out && ed.apply(out)) {
      const caret: Pos = [p, toChars(this.ec.text, e.selectionEnd)]
      this.text = this.ec.text
      // The core may have changed the text differently (a locked object
      // snapped, a paste split): trust the core.
      if (this.text !== ed.doc.text(p)) {
        this.para = -1
        ed.select(out.caret)
        return
      }
      ed.anchor = caret
      ed.head = caret
      ed.draw()
    } else {
      // Refused: put the EditContext back as the document is.
      this.para = -1
      this.sync()
    }
  }

  focus(): void {
    this.ed.host.flowEl.focus({ preventScroll: true })
  }

  sync(): void {
    const ed = this.ed
    if (ed.composing) return
    const p = ed.head[0]
    const text = ed.doc.text(p)
    if (p !== this.para) {
      this.ec.updateText(0, this.ec.text.length, text)
    } else if (text !== this.text) {
      // Only the changed range, as typing into the EditContext would.
      const old = this.text
      let pre = 0
      while (pre < old.length && pre < text.length && old[pre] === text[pre]) pre++
      let suf = 0
      while (
        suf < old.length - pre &&
        suf < text.length - pre &&
        old[old.length - 1 - suf] === text[text.length - 1 - suf]
      )
        suf++
      this.ec.updateText(pre, old.length - suf, text.slice(pre, text.length - suf))
    }
    this.para = p
    this.text = text
    const a = ed.anchor[0] === p ? ed.anchor[1] : ed.head[1]
    this.ec.updateSelection(toUnits(text, a), toUnits(text, ed.head[1]))
  }

  place(caret: DOMRect): void {
    const r = this.ed.host.docEl.getBoundingClientRect()
    this.ec.updateControlBounds(r)
    this.ec.updateSelectionBounds(caret)
  }

  mirror(): void {
    // Setting the selection inside an editing host moves the focus there:
    // an editor that has not been given the focus (an embedded one, mounted
    // into a host's page) must not take it. `focus` mirrors it.
    const flowEl = this.ed.host.flowEl
    if (flowEl.getRootNode() instanceof Document && flowEl.ownerDocument.activeElement !== flowEl)
      return
    const a = domPoint(this.ed, this.ed.anchor)
    const h = domPoint(this.ed, this.ed.head)
    if (!a || !h) return
    getSelection()?.setBaseAndExtent(a[0], a[1], h[0], h[1])
  }
}

class TextareaSurface implements Surface {
  readonly name = 'textarea'
  get el(): HTMLElement {
    return this.ta
  }
  ta = document.createElement('textarea')
  para = -1
  text = ''

  constructor(readonly ed: Editing) {
    const ta = this.ta
    ta.className = 'input'
    // A textarea is an editable multi-line text area by nature. It holds the
    // paragraph the caret is in, so that is what is read by line; the whole
    // document, for reading, is the flow beside it.
    ta.setAttribute('aria-label', 'Dokumenttekst ved markøren')
    ta.setAttribute('aria-multiline', 'true')
    ed.host.flowEl.setAttribute('role', 'document')
    ed.host.flowEl.setAttribute('aria-label', 'Dokumentets tekst')
    ta.spellcheck = false
    ta.readOnly = ed.host.readOnly
    ed.host.docEl.append(ta)
    ta.addEventListener('beforeinput', (e) => this.onBeforeInput(e))
    ta.addEventListener('input', (e) => this.onInput(e as InputEvent))
    ta.addEventListener('compositionstart', () => {
      if (!ed.collapsed() && ed.anchor[0] !== ed.head[0]) ed.deleteSelection(performance.now())
      ed.composing = [this.para, toChars(ta.value, ta.selectionStart)]
    })
    ta.addEventListener('compositionend', (e) => {
      ed.composing = null
      this.onInput(e as unknown as InputEvent)
    })
    ta.addEventListener('keydown', (e) => ed.onKey(e))
  }

  onBeforeInput(e: InputEvent): void {
    const ed = this.ed
    const t = e.inputType
    const ta = this.ta
    const atStart = ta.selectionStart === 0 && ta.selectionEnd === 0
    const atEnd = ta.selectionStart === ta.value.length && ta.selectionEnd === ta.value.length
    if (t === 'insertParagraph' || t === 'insertLineBreak') {
      e.preventDefault()
      ed.enter(e.timeStamp)
    } else if (
      !ed.collapsed() &&
      ed.anchor[0] !== ed.head[0] &&
      !e.isComposing &&
      t !== 'insertCompositionText'
    ) {
      // A selection across paragraphs: the textarea only holds one.
      e.preventDefault()
      if (t.startsWith('delete')) ed.deleteSelection(e.timeStamp)
      else if (e.data) ed.typeText(e.data, e.timeStamp)
    } else if (t === 'deleteContentBackward' && atStart && ed.collapsed()) {
      e.preventDefault()
      ed.backspace(e.timeStamp)
    } else if (t === 'deleteContentForward' && atEnd && ed.collapsed()) {
      e.preventDefault()
      ed.forwardDelete(e.timeStamp)
    }
  }

  /** Read the textarea back: whatever changed is the edit. */
  onInput(e: InputEvent): void {
    this.ed.typing = e.inputType === 'insertText' && !e.isComposing
    try {
      this.input(e)
      if (this.ed.typing && e.data === ' ' && this.ed.autoformatList(e.timeStamp)) this.sync()
    } finally {
      this.ed.typing = false
    }
  }

  private input(e: InputEvent): void {
    const ed = this.ed
    const ta = this.ta
    if (ed.readOnly) {
      this.sync()
      return
    }
    const old = this.text
    const now = ta.value
    if (now === old) {
      this.selectFromTextarea()
      return
    }
    let pre = 0
    while (pre < old.length && pre < now.length && old[pre] === now[pre]) pre++
    let suf = 0
    while (
      suf < old.length - pre &&
      suf < now.length - pre &&
      old[old.length - 1 - suf] === now[now.length - 1 - suf]
    )
      suf++
    // Don't split a surrogate pair.
    if (pre > 0 && /[\uD800-\uDBFF]/.test(old[pre - 1] ?? '')) pre--
    const p = this.para
    const a = toChars(old, pre)
    const b = toChars(old, old.length - suf)
    const ins = now.slice(pre, now.length - suf)
    const ts = e.timeStamp ?? performance.now()
    let out: Outcome | null = null
    if (b > a) out = ed.doc.delete([p, a], [p, b], ts)
    if (ins && (!out || out.ok)) out = ed.insertAt([p, a], ins, ts)
    if (out && ed.apply(out)) {
      if (ed.doc.text(p) !== now) {
        // The core changed it differently (a paste split it): trust the core.
        this.para = -1
        ed.select(out.caret)
        return
      }
      this.text = now
      ed.anchor = [p, toChars(now, ta.selectionStart)]
      ed.head = [p, toChars(now, ta.selectionEnd)]
      ed.draw()
    } else {
      this.para = -1
      this.sync()
    }
  }

  setEditable(on: boolean): void {
    this.ta.readOnly = !on
    if (on) this.sync()
  }

  selectFromTextarea(): void {
    const ed = this.ed
    const p = this.para
    ed.anchor = [p, toChars(this.text, this.ta.selectionStart)]
    ed.head = [p, toChars(this.text, this.ta.selectionEnd)]
    ed.draw()
  }

  focus(): void {
    this.ta.focus({ preventScroll: true })
    // After a dialog closed by a click, Chromium focuses the textarea with a
    // stale selection and then drops the keys typed into it: put the editor's
    // caret into it again.
    this.sync()
  }

  sync(): void {
    const ed = this.ed
    if (ed.composing) return
    const p = ed.head[0]
    const text = ed.doc.text(p)
    if (p !== this.para || text !== this.ta.value) {
      this.ta.value = text
      this.para = p
    }
    this.text = text
    const a = ed.anchor[0] === p ? ed.anchor[1] : ed.head[1]
    const [s, e] = [toUnits(text, a), toUnits(text, ed.head[1])]
    this.ta.setSelectionRange(Math.min(s, e), Math.max(s, e), s <= e ? 'forward' : 'backward')
  }

  place(caret: DOMRect): void {
    const r = this.ed.host.docEl.getBoundingClientRect()
    this.ta.style.left = `${caret.left - r.left}px`
    this.ta.style.top = `${caret.top - r.top}px`
    this.ta.style.height = `${caret.height}px`
  }

  mirror(): void {}
}

/** Put a text box in at `at` (the caret when null): what the command palette and the Indsæt menu call. */
export function insertTextBox(
  ed: Editing,
  at: Pos | null,
  opts: TextBoxOptions = {},
  now = performance.now(),
): PageImage | null {
  return ed.insertTextBox(at, opts, now)
}
