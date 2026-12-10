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
  /** A picture being dragged to another place. */
  drag: {
    im: PageImage
    x: number
    y: number
    moved: boolean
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
      host.overlay.parentElement ?? host.overlay,
      doc.geo,
      (c) => this.place(c, performance.now()),
      () => ed.focus(),
      (a) => this.action(a),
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
          ? `Tekstboks ${this.doc.boxNumber(pic.im)} markeret. Enter går ind i den, Escape forlader den`
          : pic?.im.alt
            ? `Billede markeret: ${pic.im.alt}`
            : 'Billede markeret, uden alternativ tekst',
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
    this.ed.host.announce('I tekstboksen')
    this.ed.focus()
  }

  leaveBox(): boolean {
    const b = this.doc.boxOf(this.ed.head[0])
    if (!b) return false
    const f = this.doc.picturesOf(b[0]).find(([im]) => im.o === b[1])
    if (!f) return false
    this.select(f[0])
    this.ed.host.announce('Tekstboksen er valgt')
    return true
  }

  under(e: { clientX: number; clientY: number }): PageImage | null {
    const r = this.ed.host.docEl.getBoundingClientRect()
    const { page, x, y } = this.ed.view.toPage(e.clientX - r.left, e.clientY - r.top)
    const im = this.doc.pictureAt(page, x, y)
    if (!im) return null
    if (im.c && this.doc.picturePlacement(im.p, im.o)?.mode === 'behind') return null
    return im
  }

  delete(pic: { im: PageImage }, now: number): void {
    const { im } = pic
    this.ed.namedEdit('Sletning', () =>
      im.a === 'char' || im.c
        ? this.doc.delete([im.p, im.t], [im.p, im.t + 1], now)
        : this.doc.removePicture(im.p, im.o, now),
    )
  }

  resize(im: PageImage, w: number, h: number, now: number): void {
    this.ed.keepPicture('Billedstørrelse', () => this.doc.resizePicture(im.p, im.o, w, h, now))
    this.ed.host.announce(
      `Billedet er ${Math.round((w / 72) * 2.54 * 10) / 10} gange ${Math.round((h / 72) * 2.54 * 10) / 10} cm`,
    )
  }

  setAlt(im: PageImage, text: string, now: number): void {
    this.ed.keepPicture('Alternativ tekst', () => this.doc.setPictureAlt(im.p, im.o, text, now))
  }

  place(c: PictureChoice, now: number): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    const { im } = pic
    const flat = im.p
    if (
      !this.ed.namedEdit('Billedplacering', () =>
        this.doc.setPicturePlacement(flat, im.o, c.mode, c.anchor, now),
      )
    )
      return
    this.ed.host.announce(`Billedet er sat til: ${c.label}`)
    const f = this.doc.picturesOf(flat).find(([x]) => x.o === im.o)
    if (f) this.select(f[0])
  }

  nudgeable(im: PageImage): boolean {
    const p = this.doc.picturePlacement(im.p, im.o)
    return !!p && WRAP_MODES.includes(p.mode)
  }

  nudge(im: PageImage, dx: number, dy: number, now: number): void {
    this.ed.keepPicture('Billedet flyttet', () => this.doc.nudgePicture(im.p, im.o, dx, dy, now))
    this.ed.host.announce('Billedet er flyttet')
  }

  startDrag(im: PageImage, e: PointerEvent): void {
    const ghost = this.ed.host.scope.document.createElement('div')
    ghost.className = 'pic-ghost'
    this.drag = { im, x: e.clientX, y: e.clientY, moved: false, ghost }
  }

  moveDrag(e: PointerEvent): void {
    const d = this.drag
    if (!d) return
    const dx = e.clientX - d.x
    const dy = e.clientY - d.y
    if (!d.moved && Math.hypot(dx, dy) < 5) return
    if (!d.moved) {
      d.moved = true
      this.ed.host.overlay.append(d.ghost)
    }
    const geo = this.doc.geo
    const page = this.doc.picturesOf(d.im.p).find(([im]) => im.o === d.im.o)?.[1] ?? 0
    Object.assign(d.ghost.style, {
      left: `${d.im.x * geo.px + dx}px`,
      top: `${geo.pageTop(page) + d.im.y * geo.px + dy}px`,
      width: `${d.im.w * geo.px}px`,
      height: `${d.im.h * geo.px}px`,
    })
  }

  endDrag(): void {
    this.drag?.ghost.remove()
    this.drag = null
  }

  dropDrag(e: PointerEvent): void {
    const d = this.drag
    this.endDrag()
    if (!d?.moved || this.ed.readOnly) return
    const { im } = d
    const px = this.doc.geo.px
    const dx = (e.clientX - d.x) / px
    const dy = (e.clientY - d.y) / px
    const to = this.ed.posAt(e)
    const pl = this.doc.picturePlacement(im.p, im.o)
    const wrapped = !!pl && WRAP_MODES.includes(pl.mode)
    if (wrapped && (pl.anchor === 'page' || (to && to[0] === im.p))) {
      this.ed.keepPicture('Billedet flyttet', () =>
        this.doc.nudgePicture(im.p, im.o, dx, dy, performance.now()),
      )
    } else if (to && !(to[0] === im.p && (to[1] === im.t || to[1] === im.t + 1))) {
      if (
        !this.ed.namedEdit('Billedet flyttet', () =>
          this.doc.movePicture(im.p, im.o, to, performance.now()),
        )
      )
        return
      const [flat, off] = this.ed.head
      const f = this.doc.picturesOf(flat).find(([x]) => (x.a === 'char' || x.c) && x.t === off - 1)
      if (f) this.select(f[0])
    } else return
    this.ed.host.announce('Billedet er flyttet')
  }

  stateOf(pic: { im: PageImage } | null): PictureState {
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
    if (a === 'crop') {
      this.beginCrop()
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

  rotateTo(deg: number): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    const { im } = pic
    if (
      this.ed.keepPicture('Rotation', () =>
        this.doc.rotatePicture(im.p, im.o, deg, performance.now()),
      )
    )
      this.ed.host.announce(`Billedet er drejet til ${Math.round(deg * 10) / 10}°`)
  }

  beginCrop(): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    const { im, page } = pic
    const look = this.doc.pictureLook(im.p, im.o)
    if (look.rotation !== 0) {
      this.ed.host.announce('Sæt rotationen til 0° for at beskære billedet')
      return
    }
    const src = this.doc.imageUrl(im.href)
    if (!src) return
    this.crop.begin(im, page, src, look.crop)
    this.ed.draw(false)
  }

  private applyCrop(im: PageImage, crop: Crop, now: number): void {
    if (this.ed.keepPicture('Beskæring', () => this.doc.cropPicture(im.p, im.o, crop, now)))
      this.ed.host.announce('Billedet er beskåret')
  }

  openMenu(x: number, y: number): void {
    const pic = this.selected()
    if (!pic || this.ed.readOnly) return
    this.bar.openMenu(x, y, this.stateOf(pic))
  }

  insertPicture(bytes: Uint8Array, at: Pos | null, now: number): PageImage | null {
    if (at) this.ed.select(at, at, false, false)
    else this.ed.deleteSelection(now)
    if (!this.ed.namedEdit('Billede', () => this.doc.insertPicture(this.ed.head, bytes, now)))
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
    if (!this.ed.namedEdit('Tekstboks', () => this.doc.insertTextBox(this.ed.head, o, now)))
      return null
    const f = this.doc.picturesOf(flat).find(([im]) => im.bx?.l && !before.has(im.o))
    if (!f) return null
    this.select(f[0])
    this.enterBox(f[0])
    return f[0]
  }
}
