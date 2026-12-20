// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Pictures in the editor's overlay: the frame with corner handles round the
// selected picture, and dragging a handle to resize it. The picture itself
// is drawn by `flow.ts` like any other; the selection lives in `editing.ts`
// (a picture is selected when the selection is exactly its character, or
// after a click on one that is not in the line). Nothing here builds markup
// from document strings.

import type { PageImage } from './core-types'
import type { Geometry } from './geometry'

/** The picture types the core draws and LibreOffice opens in an ODT. */
export const PICTURE_TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp', 'image/svg+xml']
/** The largest picture file accepted (bytes); the core refuses more too. */
export const MAX_PICTURE_BYTES = 20 * 1024 * 1024

/** Whether a file is one we try as a picture (by its type, or its name where the type is empty). */
export function isPictureFile(f: File): boolean {
  if (f.type) return PICTURE_TYPES.includes(f.type)
  return /\.(png|jpe?g|gif|webp|svg)$/i.test(f.name)
}

type Corner = 'nw' | 'ne' | 'sw' | 'se'
const CORNERS: Corner[] = ['nw', 'ne', 'sw', 'se']

export class PictureFrame {
  readonly el: HTMLDivElement
  private current: { im: PageImage; page: number } | null = null
  private drag: {
    corner: Corner
    x: number
    y: number
    w: number
    h: number
    pointer: number
    size: [number, number]
  } | null = null

  /**
   * `resize` is called once, when a handle is let go, with the new size in
   * points (one undo step in the core).
   */
  constructor(
    private overlay: HTMLElement,
    private readonly geo: Geometry,
    private resize: (im: PageImage, w: number, h: number) => void,
    handles = true,
  ) {
    const ownerDoc = overlay.ownerDocument
    this.el = ownerDoc.createElement('div')
    this.el.className = 'pic-frame'
    this.el.hidden = true
    this.setHandles(handles)
    for (const c of CORNERS) {
      const h = ownerDoc.createElement('div')
      h.className = `pic-handle ${c}`
      h.dataset.corner = c
      h.addEventListener('pointerdown', (e) => this.down(e, c))
      h.addEventListener('pointermove', (e) => this.move(e))
      h.addEventListener('pointerup', (e) => this.up(e))
      h.addEventListener('pointercancel', (e) => this.cancel(e))
      this.el.append(h)
    }
  }

  /** Handles to resize with, or only the frame (a read-only document). */
  setHandles(on: boolean): void {
    this.el.classList.toggle('fixed', !on)
  }

  /** Show the frame round `im` (on `page`), or hide it. */
  show(sel: { im: PageImage; page: number } | null): void {
    if (this.drag) return
    this.current = sel
    if (!sel) {
      this.el.hidden = true
      return
    }
    this.place(sel.im.x, sel.im.y, sel.im.w, sel.im.h, sel.page)
    this.overlay.append(this.el)
    this.el.hidden = false
  }

  private place(x: number, y: number, w: number, h: number, page: number): void {
    const px = this.geo.px
    Object.assign(this.el.style, {
      left: `${x * px}px`,
      top: `${this.geo.pageTop(page) + y * px}px`,
      width: `${w * px}px`,
      height: `${h * px}px`,
    })
  }

  private down(e: PointerEvent, corner: Corner): void {
    if (e.button !== 0 || !this.current) return
    e.preventDefault()
    e.stopPropagation()
    const { im } = this.current
    this.drag = {
      corner,
      x: e.clientX,
      y: e.clientY,
      w: im.w,
      h: im.h,
      pointer: e.pointerId,
      size: [im.w, im.h],
    }
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
  }

  /** The size a drag to the pointer gives: the aspect kept, or free with Shift. */
  private sizeAt(e: PointerEvent): [number, number] {
    const d = this.drag as NonNullable<typeof this.drag>
    const east = d.corner.endsWith('e') ? 1 : -1
    const south = d.corner.startsWith('s') ? 1 : -1
    const px = this.geo.px
    const dx = ((e.clientX - d.x) / px) * east
    const dy = ((e.clientY - d.y) / px) * south
    const min = 8
    if (e.shiftKey) return [Math.max(min, d.w + dx), Math.max(min, d.h + dy)]
    // Project pointer drag onto the corner's outward aspect diagonal so scaling
    // up or down follows the handle smoothly without flipping direction.
    const diag2 = d.w * d.w + d.h * d.h
    const proj = diag2 > 0 ? 1 + (dx * d.w + dy * d.h) / diag2 : 1
    const s = Math.max(min / Math.min(d.w, d.h), proj)
    return [d.w * s, d.h * s]
  }

  private move(e: PointerEvent): void {
    const d = this.drag
    const cur = this.current
    if (!d || !cur || e.pointerId !== d.pointer) return
    e.stopPropagation()
    const [w, h] = this.sizeAt(e)
    d.size = [w, h]
    // The corner opposite the one dragged stays where it is.
    const { im, page } = cur
    const x = d.corner.endsWith('e') ? im.x : im.x + im.w - w
    const y = d.corner.startsWith('s') ? im.y : im.y + im.h - h
    this.place(x, y, w, h, page)
    this.el.dataset.size = `${Math.round(w)}x${Math.round(h)}`
  }

  private up(e: PointerEvent): void {
    const d = this.drag
    const cur = this.current
    if (!d || !cur || e.pointerId !== d.pointer) return
    e.stopPropagation()
    this.drag = null
    delete this.el.dataset.size
    const [w, h] = d.size
    if (Math.abs(w - cur.im.w) > 0.5 || Math.abs(h - cur.im.h) > 0.5) this.resize(cur.im, w, h)
    else this.show(cur)
  }

  private cancel(e: PointerEvent): void {
    const d = this.drag
    if (!d || e.pointerId !== d.pointer) return
    e.stopPropagation()
    this.drag = null
    delete this.el.dataset.size
    this.show(this.current)
  }
}
