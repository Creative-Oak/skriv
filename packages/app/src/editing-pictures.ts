// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Picture and text-box interaction controller delegated by `Editing`:
// selection, resize handles, drag-to-move/nudge, crop mode, rotation,
// placement menu, and insertion of pictures and text boxes.

import type { Crop, Doc, Outcome, PageImage, PictureAnchor, PictureMode, Pos } from './core'
import { CropMode } from './crop'
import type { Editing } from './editing'
import {
  type PictureAction,
  type PictureAlign,
  PictureBar,
  type PictureChoice,
  type PictureState,
  WRAP_MODES,
} from './picbar'
import { PictureFrame } from './pictures'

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

export class PictureController {
  readonly frame: PictureFrame
  readonly bar: PictureBar
  readonly crop: CropMode
  /** A picture selected by a click that is not in the line (`as-char` ones are selected as their character). */
  sel: { flat: number; ord: number } | null = null
  /** A picture being dragged to another place (live-reflowing for wrapped/floating modes). */
  drag: {
    im: PageImage
    flat: number
    ord: number
    x: number
    y: number
    grabX: number
    grabY: number
    startedAt: number
    isInline: boolean
    moved: boolean
    didLiveStep: boolean
    raf: number
    pending: { clientX: number; clientY: number } | null
    lastResult: { out: Outcome; touched: Set<string> } | null
    ghost: HTMLElement
  } | null = null
  /** The picture the frame was last drawn for (announced once). */
  private shownKey = ''

  constructor(private readonly ed: Editing) {
    const { host, doc } = ed
    this.frame = new PictureFrame(
      host.overlay,
      doc.geo,
      (im, w, h) => this.resize(im, w, h, performance.now()),
      !host.readOnly,
    )
    this.bar = new PictureBar(
      host.scope,
      host.pillPic ?? host.overlay.parentElement ?? host.overlay,
      doc.geo,
      (c) => this.place(c, performance.now()),
      () => ed.focus(),
      (a) => this.action(a),
      (a) => this.align(a, performance.now()),
      (style) => this.setStyle(style, performance.now()),
    )
    this.crop = new CropMode(
      host.scope,
      host.overlay.parentElement ?? host.overlay,
      doc.geo,
      (im, crop) => this.applyCrop(im, crop, performance.now()),
      () => {
        ed.draw(false)
        ed.focus()
      },
      (t) => host.announce(t),
    )
  }

  private get doc(): Doc {
    return this.ed.doc
  }

  reset(): void {
    this.endDrag()
    if (this.crop.active) this.crop.end(false)
    this.sel = null
    this.shownKey = ''
  }

  dispose(): void {
    this.endDrag()
    if (this.crop.active) this.crop.end(false)
    this.bar.closeMenu(false)
  }

  setReadOnly(readOnly: boolean): void {
    this.frame.setHandles(!readOnly)
  }

  /** Draw frame, toolbar, and announce newly selected picture. Returns selected picture if any. */
  draw(): { im: PageImage; page: number } | null {
    const pic = this.selected()
    const cropping = this.crop.active
    this.frame.show(cropping ? null : pic)
    this.frame.setHandles(!this.ed.readOnly && !pic?.im.r)
    this.bar.show(pic && !this.ed.readOnly && !cropping ? pic : null, this.stateOf(pic))
    const key = pic ? `${pic.im.p}.${pic.im.o}` : ''
    if (key && key !== this.shownKey) {
      this.ed.host.announce(
        pic?.im.bx?.l
          ? `Text box ${this.doc.boxNumber(pic.im)} selected. Press Enter to edit, Escape to leave`
          : pic?.im.alt
            ? `Picture selected: ${pic.im.alt}`
            : 'Picture selected, no alternative text',
      )
    }
    this.shownKey = key
    return pic
  }

  selected(): { im: PageImage; page: number } | null {
    const pics = (flat: number) => this.doc.picturesOf(flat)
    if (this.sel) {
      const sel = this.sel
      const f = pics(sel.flat).find(([im]) => im.o === sel.ord)
      return f ? { im: f[0], page: f[1] } : null
    }
    if (this.ed.collapsed()) return null
    const [a, b] = this.ed.ordered()
    if (a[0] !== b[0] || b[1] !== a[1] + 1) return null
    const f = pics(a[0]).find(([im]) => (im.a === 'char' || im.c) && im.t === a[1])
    return f ? { im: f[0], page: f[1] } : null
  }

  select(im: PageImage): void {
    if (im.a === 'char' || im.c) this.ed.select([im.p, im.t], [im.p, im.t + 1], false, false)
    else {
      this.ed.select([im.p, im.t], [im.p, im.t], false, false)
      this.sel = { flat: im.p, ord: im.o }
      this.ed.draw(false)
    }
    this.ed.focus()
  }

  isSelected(im: PageImage): boolean {
    const sel = this.selected()
    return !!sel && sel.im.p === im.p && sel.im.o === im.o
  }

  enterBox(im: PageImage): void {
    const first = this.doc.boxFirst(im.p, im.o)
    if (first < 0) return
    this.ed.select([first, 0], [first, 0])
    this.ed.host.announce('Inside text box')
    this.ed.focus()
  }

  leaveBox(): boolean {
    const b = this.doc.boxOf(this.ed.head[0])
    if (!b) return false
    const f = this.doc.picturesOf(b[0]).find(([im]) => im.o === b[1])
    if (!f) return false
    this.select(f[0])
    this.ed.host.announce('Text box selected')
    return true
  }

  under(e: { clientX: number; clientY: number; altKey?: boolean }): PageImage | null {
    const r = this.ed.host.docEl.getBoundingClientRect()
    const { page, x, y } = this.ed.view.toPage(e.clientX - r.left, e.clientY - r.top)
    const im = this.doc.pictureAt(page, x, y)
    if (!im) return null
    if (im.c && this.doc.picturePlacement(im.p, im.o)?.mode === 'behind') {
      // Allow clicking a Behind-text image when already selected, Alt-clicked,
      // or when clicking a spot on the image that does not have text directly over it.
      if (this.isSelected(im) || e.altKey) return im
      const hit = this.ed.posAt(e)
      if (hit) {
        const line = this.doc.lineAt(this.doc.locate(hit[0], hit[1]))
        if (line) {
          const textLen = this.doc.text(hit[0]).length
          if (textLen > 0 && hit[1] > line.s && hit[1] < line.e) return null
        }
      }
    }
    return im
  }

  delete(pic: { im: PageImage }, now: number): void {
    const { im } = pic
    this.ed.namedEdit('Deletion', () =>
      im.a === 'char' || im.c
        ? this.doc.delete([im.p, im.t], [im.p, im.t + 1], now)
        : this.doc.removePicture(im.p, im.o, now),
    )
  }

  resize(im: PageImage, w: number, h: number, now: number): void {
    this.ed.keepPicture('Picture size', () => this.doc.resizePicture(im.p, im.o, w, h, now))
    this.ed.host.announce(
      `Picture is ${Math.round((w / 72) * 2.54 * 10) / 10} by ${Math.round((h / 72) * 2.54 * 10) / 10} cm`,
    )
  }

  setAlt(im: PageImage, text: string, now: number): void {
    this.ed.keepPicture('Alternative text', () => this.doc.setPictureAlt(im.p, im.o, text, now))
  }

  place(c: PictureChoice, now: number): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    const { im } = pic
    const flat = im.p
    if (
      !this.ed.namedEdit('Picture placement', () =>
        this.doc.setPicturePlacement(flat, im.o, c.mode, c.anchor, now),
      )
    ) {
      const err = this.ed.lastOutcome?.error
      if (err && err !== 'nothing changed') this.ed.host.announce(err)
      return
    }
    this.ed.host.announce(`Picture placement set to: ${c.label}`)
    const f = this.doc.picturesOf(flat).find(([x]) => x.o === im.o)
    if (f) this.select(f[0])
  }

  nudgeable(im: PageImage): boolean {
    const p = this.doc.picturePlacement(im.p, im.o)
    return !!p && WRAP_MODES.includes(p.mode)
  }

  nudge(im: PageImage, dx: number, dy: number, now: number): void {
    this.ed.keepPicture('Move picture', () => this.doc.nudgePicture(im.p, im.o, dx, dy, now))
    this.ed.host.announce('Picture moved')
  }

  align(a: PictureAlign, now: number): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    const { im, page } = pic
    const pl = this.doc.picturePlacement(im.p, im.o)
    const wrapped = !!pl && WRAP_MODES.includes(pl.mode)
    if (!wrapped) {
      const mode: PictureMode = a === 'center' ? 'topbottom' : 'square'
      if (
        !this.ed.namedEdit('Picture placement', () =>
          this.doc.setPicturePlacement(im.p, im.o, mode, 'char', now),
        )
      )
        return
    }
    const after = this.doc.picturesOf(im.p).find(([x]) => x.o === im.o)
    const cur = after ? after[0] : im
    const curPage = after ? after[1] : page
    const { left, right } = this.doc.spec
    const pageWpt = this.doc.geo.pageWidth(curPage) / this.doc.geo.px
    const bodyW = Math.max(20, pageWpt - left - right)
    const targetX =
      a === 'left'
        ? left
        : a === 'right'
          ? left + Math.max(0, bodyW - cur.w)
          : left + Math.max(0, (bodyW - cur.w) / 2)
    const dx = targetX - cur.x
    if (Math.abs(dx) > 0.5) {
      this.ed.keepPicture('Align picture', () => this.doc.nudgePicture(cur.p, cur.o, dx, 0, now))
    }
    const final = this.doc.picturesOf(im.p).find(([x]) => x.o === im.o)
    if (final) this.select(final[0])
    this.ed.host.announce(
      a === 'left' ? 'Aligned left' : a === 'right' ? 'Aligned right' : 'Centered on page',
    )
  }

  startDrag(im: PageImage, e: PointerEvent): void {
    const doc = this.ed.host.scope.document
    const ghost = doc.createElement('div')
    ghost.className = 'pic-ghost'
    const tag = doc.createElement('span')
    tag.className = 'pic-ghost-tag'
    const pl = this.doc.picturePlacement(im.p, im.o)
    const isInline = !pl || pl.mode === 'inline' || !this.canFloatPara(im.p)
    tag.textContent = 'Drop in text to move'
    ghost.append(tag)
    const docRect = this.ed.host.docEl.getBoundingClientRect()
    const downPt = this.ed.view.toPage(e.clientX - docRect.left, e.clientY - docRect.top)
    this.drag = {
      im,
      flat: im.p,
      ord: im.o,
      x: e.clientX,
      y: e.clientY,
      grabX: downPt.x - im.x,
      grabY: downPt.y - im.y,
      startedAt: performance.now(),
      isInline,
      moved: false,
      didLiveStep: false,
      raf: 0,
      pending: null,
      lastResult: null,
      ghost,
    }
  }

  private applyLiveDragAt(clientX: number, clientY: number): void {
    const d = this.drag
    if (!d || d.isInline || this.ed.readOnly) return
    const docRect = this.ed.host.docEl.getBoundingClientRect()
    const pt = this.ed.view.toPage(clientX - docRect.left, clientY - docRect.top)
    const wantX = pt.x - d.grabX
    const wantY = pt.y - d.grabY
    const targetPara = this.paraAtY(pt.page, Math.max(0, wantY)) ?? d.flat
    const res = this.ed.liveDragStep(
      () => this.doc.dragPicture(d.flat, d.ord, targetPara, wantX, wantY, pt.page, d.startedAt),
      !d.didLiveStep,
    )
    if (!res) return
    d.didLiveStep = true
    d.lastResult = res
    const [flat, off] = res.out.caret
    const moved =
      this.doc.picturesOf(flat).find(([x]) => (x.a === 'char' || x.c) && x.t === off - 1) ??
      this.doc.picturesOf(flat).find(([x]) => x.o === d.ord) ??
      this.doc.picturesOf(flat)[0]
    if (moved) {
      d.flat = moved[0].p
      d.ord = moved[0].o
      d.im = moved[0]
      if (moved[0].a === 'char' || moved[0].c) {
        this.ed.anchor = [moved[0].p, moved[0].t]
        this.ed.head = [moved[0].p, moved[0].t + 1]
        this.sel = null
      } else {
        this.sel = { flat: moved[0].p, ord: moved[0].o }
      }
      this.frame.show({ im: moved[0], page: moved[1] })
      this.bar.show(
        { im: moved[0], page: moved[1] },
        this.stateOf({ im: moved[0], page: moved[1] }),
      )
    }
  }

  moveDrag(e: PointerEvent): void {
    const d = this.drag
    if (!d) return
    const dx = e.clientX - d.x
    const dy = e.clientY - d.y
    if (!d.moved && Math.hypot(dx, dy) < 5) return
    if (!d.moved) {
      d.moved = true
      if (d.isInline) this.ed.host.overlay.append(d.ghost)
    }
    if (d.isInline) {
      const geo = this.doc.geo
      const page = this.doc.picturesOf(d.im.p).find(([im]) => im.o === d.im.o)?.[1] ?? 0
      Object.assign(d.ghost.style, {
        left: `${d.im.x * geo.px + dx}px`,
        top: `${geo.pageTop(page) + d.im.y * geo.px + dy}px`,
        width: `${d.im.w * geo.px}px`,
        height: `${d.im.h * geo.px}px`,
      })
      return
    }
    // Live 60fps reflow while dragging wrapped/floating images: apply first frame
    // immediately so text moves right away, then pace subsequent updates via rAF.
    if (!d.didLiveStep) {
      this.applyLiveDragAt(e.clientX, e.clientY)
      return
    }
    d.pending = { clientX: e.clientX, clientY: e.clientY }
    if (!d.raf) {
      d.raf = this.ed.host.scope.window.requestAnimationFrame(() => {
        if (!this.drag) return
        this.drag.raf = 0
        const p = this.drag.pending
        this.drag.pending = null
        if (p) this.applyLiveDragAt(p.clientX, p.clientY)
      })
    }
  }

  endDrag(): void {
    if (this.drag?.raf) {
      this.ed.host.scope.window.cancelAnimationFrame(this.drag.raf)
    }
    if (this.drag?.didLiveStep) {
      this.doc.endPictureDrag()
    }
    this.drag?.ghost.remove()
    this.drag = null
  }

  private canFloatPara(flat: number): boolean {
    const para = this.doc.paras[flat]
    if (!para || para.locked || para.hidden) return false
    return (
      !this.doc.inTable(flat) &&
      this.doc.listKind(flat) === 'none' &&
      !this.doc.noteOf(flat) &&
      !this.doc.boxOf(flat)
    )
  }

  /** Find the body paragraph at vertical coordinate `yPt` on `page` for re-anchoring wrapped drags. */
  private paraAtY(page: number, yPt: number): number | null {
    const lines = this.doc.pages[page] ?? []
    let best: number | null = null
    let bestDist = Infinity
    let firstValid: number | null = null
    for (const l of lines) {
      if (l.p < 0 || !this.canFloatPara(l.p)) continue
      if (firstValid === null) firstValid = l.p
      if (yPt >= l.y && yPt <= l.y + l.h) return l.p
      if (l.y <= yPt) {
        const d = yPt - l.y
        if (d < bestDist) {
          bestDist = d
          best = l.p
        }
      }
    }
    return best ?? firstValid
  }

  dropDrag(e: PointerEvent): void {
    const d = this.drag
    if (!d) return
    if (d.raf) {
      this.ed.host.scope.window.cancelAnimationFrame(d.raf)
      d.raf = 0
    }
    if (!d.moved || this.ed.readOnly) {
      this.endDrag()
      return
    }
    if (!d.isInline) {
      this.applyLiveDragAt(e.clientX, e.clientY)
      const finalFlat = d.flat
      const finalOrd = d.ord
      const last = d.lastResult
      this.endDrag()
      if (last) this.ed.finishLiveDrag(last.out, last.touched)
      const final =
        this.doc.picturesOf(finalFlat).find(([x]) => x.o === finalOrd) ??
        this.doc.picturesOf(finalFlat)[0]
      if (final) this.select(final[0])
      this.ed.host.announce('Picture moved')
      return
    }
    const { im } = d
    this.endDrag()
    const to = this.ed.posAt(e)
    if (to && !(to[0] === im.p && (to[1] === im.t || to[1] === im.t + 1))) {
      if (
        !this.ed.namedEdit('Move picture', () =>
          this.doc.movePicture(im.p, im.o, to, performance.now()),
        )
      )
        return
      const [flat, off] = this.ed.head
      const f = this.doc.picturesOf(flat).find(([x]) => (x.a === 'char' || x.c) && x.t === off - 1)
      if (f) this.select(f[0])
      this.ed.host.announce('Picture moved')
    }
  }

  private alignOf(
    pic: { im: PageImage; page: number },
    pl: PictureState['placement'],
  ): PictureAlign | null {
    if (!pl || !WRAP_MODES.includes(pl.mode)) return null
    const { left, right } = this.doc.spec
    const pageWpt = this.doc.geo.pageWidth(pic.page) / this.doc.geo.px
    const bodyW = Math.max(20, pageWpt - left - right)
    const { x, w } = pic.im
    if (bodyW - w < 6) return 'center'
    const leftX = left
    const centerX = left + (bodyW - w) / 2
    const rightX = left + (bodyW - w)
    const tol = 6
    if (Math.abs(x - centerX) <= tol) return 'center'
    if (Math.abs(x - leftX) <= tol) return 'left'
    if (Math.abs(x - rightX) <= tol) return 'right'
    return null
  }

  stateOf(pic: { im: PageImage; page: number } | null): PictureState {
    if (!pic) return { placement: null, align: null, cropped: false, turned: false }
    const placement = this.doc.picturePlacement(pic.im.p, pic.im.o)
    const align = this.alignOf(pic, placement)
    const inlineOnly =
      this.doc.inTable(pic.im.p) ||
      this.doc.listKind(pic.im.p) !== 'none' ||
      !!this.doc.noteOf(pic.im.p) ||
      !!this.doc.boxOf(pic.im.p) ||
      this.ed.inHeaderFooter()
    if (pic.im.bx?.l)
      return {
        placement,
        align,
        inlineOnly,
        cropped: false,
        turned: false,
        box: true,
        captioned: !this.doc.captionDefaults(pic.im.p, pic.im.o),
      }
    const look = this.doc.pictureLook(pic.im.p, pic.im.o)
    return {
      placement,
      align,
      inlineOnly,
      cropped: look.crop.some((v) => v > 0.0001),
      turned: look.rotation !== 0,
      captioned: !this.doc.captionDefaults(pic.im.p, pic.im.o),
      style: pic.im.st ?? '',
    }
  }

  lookState(): { cropped: boolean; turned: boolean } | null {
    const pic = this.selected()
    if (!pic) return null
    const { cropped, turned } = this.stateOf(pic)
    return { cropped, turned }
  }

  action(a: PictureAction): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    const { im } = pic
    const keep = (name: string, say: string, f: () => Outcome) => {
      if (this.ed.keepPicture(name, f)) this.ed.host.announce(say)
    }
    if (a === 'snap-top' || a === 'snap-bottom') {
      const edge = a === 'snap-top' ? 'top' : 'bottom'
      const now = performance.now()
      if (
        this.ed.namedEdit('Picture placement', () =>
          this.doc.snapPicturePage(im.p, im.o, edge, now),
        )
      ) {
        const f = this.doc.picturesOf(im.p).find(([x]) => x.o === im.o)
        if (f) this.select(f[0])
        this.ed.host.announce(edge === 'top' ? 'Pinned to top of page' : 'Pinned to bottom of page')
      }
      return
    }
    if (a === 'crop') {
      this.beginCrop()
      return
    }
    if (a === 'size') {
      this.ed.host.picSize?.()
      return
    }
    if (a === 'caption') {
      this.ed.openCaption()
      return
    }
    if (a === 'rotation') {
      this.ed.host.rotation(this.doc.pictureLook(im.p, im.o).rotation)
      return
    }
    if (a === 'reset-crop') {
      keep('Reset crop', 'Crop reset', () => this.doc.resetCrop(im.p, im.o, performance.now()))
      return
    }
    const by = a === 'rotate-left' ? -90 : 90
    keep('Rotation', `Picture rotated 90° ${by < 0 ? 'left' : 'right'}`, () =>
      this.doc.rotatePictureBy(im.p, im.o, by, performance.now()),
    )
  }

  setStyle(style: string | null, now: number): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    const { im } = pic
    if (
      this.ed.keepPicture('Picture style', () => this.doc.setPictureStyle(im.p, im.o, style, now))
    )
      this.ed.host.announce(style ? `Picture style: ${style}` : 'Picture style cleared')
  }

  rotateTo(deg: number): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    const { im } = pic
    if (
      this.ed.keepPicture('Rotation', () =>
        this.doc.rotatePicture(im.p, im.o, deg, performance.now()),
      )
    )
      this.ed.host.announce(`Picture rotated to ${Math.round(deg * 10) / 10}°`)
  }

  beginCrop(): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    const { im, page } = pic
    const look = this.doc.pictureLook(im.p, im.o)
    if (look.rotation !== 0) {
      this.ed.host.announce('Set rotation to 0° to crop the picture')
      return
    }
    const src = this.doc.imageUrl(im.href)
    if (!src) return
    this.crop.begin(im, page, src, look.crop)
    this.ed.draw(false)
  }

  private applyCrop(im: PageImage, crop: Crop, now: number): void {
    if (this.ed.keepPicture('Crop', () => this.doc.cropPicture(im.p, im.o, crop, now)))
      this.ed.host.announce('Picture cropped')
  }

  openMenu(x: number, y: number): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    this.bar.openMenu(x, y, this.stateOf(pic), true)
  }

  insertPicture(bytes: Uint8Array, at: Pos | null, now: number): PageImage | null {
    if (at) this.ed.select(at, at, false, false)
    else this.ed.deleteSelection(now)
    if (!this.ed.namedEdit('Picture', () => this.doc.insertPicture(this.ed.head, bytes, now)))
      return null
    const [flat, off] = this.ed.head
    const f = this.doc
      .picturesOf(flat)
      .find(([im]) => (im.a === 'char' || im.c) && im.t === off - 1)
    if (!f) return null
    this.select(f[0])
    return f[0]
  }

  insertTextBox(at: Pos | null, opts: TextBoxOptions, now: number): PageImage | null {
    if (at) this.ed.select(at, at, false, false)
    else this.ed.deleteSelection(now)
    const o = {
      w: opts.width ?? 0,
      h: opts.height ?? 0,
      mode: opts.mode ?? 'ht',
      anchor: opts.anchor ?? 'para',
      text: opts.text ?? '',
    }
    const flat = this.ed.head[0]
    const before = new Set(this.doc.picturesOf(flat).map(([im]) => im.o))
    if (!this.ed.namedEdit('Text box', () => this.doc.insertTextBox(this.ed.head, o, now)))
      return null
    const f = this.doc.picturesOf(flat).find(([im]) => im.bx?.l && !before.has(im.o))
    if (!f) return null
    this.select(f[0])
    this.enterBox(f[0])
    return f[0]
  }
}
