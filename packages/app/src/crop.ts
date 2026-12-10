// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Crop mode ("Beskær"): the whole picture is shown dimmed with a window on the
// part that stays, and a handle on each edge of the window. Drag a handle, or
// focus one (Tab) and use the arrow keys (1 % of the picture; Shift 10 %).
// Enter or a click outside applies, Escape cancels. The window starts where
// the picture is cropped now. Nothing here is built from document strings.

import type { Crop, PageImage } from './core-types'
import type { Geometry } from './geometry'
import type { Scope } from './scope'

type Edge = 'top' | 'right' | 'bottom' | 'left'
const EDGES: Edge[] = ['top', 'right', 'bottom', 'left']
const INDEX: Record<Edge, number> = { top: 0, right: 1, bottom: 2, left: 3 }
const LABEL: Record<Edge, string> = {
  top: 'Beskær foroven',
  right: 'Beskær til højre',
  bottom: 'Beskær forneden',
  left: 'Beskær til venstre',
}
/** The most that can be cut off one axis: something has to stay. */
const MAX = 0.9

export class CropMode {
  readonly el: HTMLDivElement
  private readonly clipper: HTMLDivElement
  private readonly ghost: HTMLImageElement
  private readonly win: HTMLDivElement
  private readonly handles = new Map<Edge, HTMLElement>()
  private state: {
    im: PageImage
    page: number
    /** The whole picture in the page's points. */
    box: { x: number; y: number; w: number; h: number }
    start: Crop
    crop: Crop
    edge: Edge
  } | null = null
  private drag: { edge: Edge; at: number; from: number; pointer: number } | null = null

  /**
   * `apply` is given the crop when it changed; `done` is called when the mode
   * ends, to put the focus back in the document.
   */
  constructor(
    scope: Scope,
    parent: HTMLElement,
    private readonly geo: Geometry,
    private readonly apply: (im: PageImage, crop: Crop) => void,
    private readonly done: () => void,
    private readonly say: (text: string) => void,
  ) {
    const ownerDoc = scope.document
    const el = ownerDoc.createElement('div')
    this.el = el
    this.clipper = ownerDoc.createElement('div')
    this.ghost = ownerDoc.createElement('img')
    this.win = ownerDoc.createElement('div')
    el.className = 'crop-ui'
    el.hidden = true
    el.setAttribute('role', 'group')
    el.setAttribute('aria-label', 'Beskær billede')
    this.clipper.className = 'crop-clip'
    this.ghost.className = 'crop-ghost'
    this.ghost.alt = ''
    this.ghost.draggable = false
    this.win.className = 'crop-window'
    this.clipper.append(this.ghost, this.win)
    el.append(this.clipper)
    for (const edge of EDGES) {
      const h = ownerDoc.createElement('div')
      h.className = `crop-handle ${edge}`
      h.tabIndex = 0
      h.setAttribute('role', 'slider')
      h.setAttribute('aria-label', LABEL[edge])
      h.setAttribute(
        'aria-orientation',
        edge === 'top' || edge === 'bottom' ? 'vertical' : 'horizontal',
      )
      h.setAttribute('aria-valuemin', '0')
      h.setAttribute('aria-valuemax', String(MAX * 100))
      h.addEventListener('pointerdown', (e) => this.down(e, edge))
      h.addEventListener('pointermove', (e) => this.move(e))
      h.addEventListener('pointerup', (e) => this.up(e))
      h.addEventListener('pointercancel', () => {
        this.drag = null
      })
      h.addEventListener('focus', () => {
        if (this.state) this.state.edge = edge
      })
      this.handles.set(edge, h)
      el.append(h)
    }
    el.addEventListener('keydown', (e) => {
      if (this.key(e)) e.stopPropagation()
    })
    parent.append(el)
    scope.onDispose(() => el.remove())
    // A click anywhere else applies the crop.
    scope.on(
      scope.window,
      'pointerdown',
      (e) => {
        if (this.state && !this.el.contains(e.target as Node)) this.end(true)
      },
      true,
    )
  }

  get active(): boolean {
    return this.state !== null
  }

  /** Start on `im` (on `page`), showing `src`, cropped to `crop` now. */
  begin(im: PageImage, page: number, src: string, crop: Crop): void {
    const vw = 1 - crop[1] - crop[3]
    const vh = 1 - crop[0] - crop[2]
    const w = im.w / vw
    const h = im.h / vh
    this.state = {
      im,
      page,
      box: { x: im.x - crop[3] * w, y: im.y - crop[0] * h, w, h },
      start: [...crop],
      crop: [...crop],
      edge: 'top',
    }
    this.ghost.src = src
    this.el.hidden = false
    this.layout()
    this.say(
      'Beskær: Tab vælger en kant, piletasterne flytter den, Enter anvender, Escape fortryder',
    )
    this.handles.get('top')?.focus()
  }

  private layout(): void {
    const s = this.state
    if (!s) return
    const { box, crop } = s
    const px = this.geo.px
    Object.assign(this.el.style, {
      left: `${box.x * px}px`,
      top: `${this.geo.pageTop(s.page) + box.y * px}px`,
      width: `${box.w * px}px`,
      height: `${box.h * px}px`,
    })
    const l = crop[3] * box.w * px
    const t = crop[0] * box.h * px
    const r = (1 - crop[1]) * box.w * px
    const b = (1 - crop[2]) * box.h * px
    Object.assign(this.win.style, {
      left: `${l}px`,
      top: `${t}px`,
      width: `${r - l}px`,
      height: `${b - t}px`,
    })
    const place = (edge: Edge, x: number, y: number, w: number, h: number) => {
      const el = this.handles.get(edge)
      if (!el) return
      Object.assign(el.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` })
      const v = Math.round((crop[INDEX[edge]] ?? 0) * 100)
      el.setAttribute('aria-valuenow', String(v))
      el.setAttribute('aria-valuetext', `${v} procent`)
    }
    const hit = 14
    place('top', l, t - hit / 2, r - l, hit)
    place('bottom', l, b - hit / 2, r - l, hit)
    place('left', l - hit / 2, t, hit, b - t)
    place('right', r - hit / 2, t, hit, b - t)
  }

  /** One edge to `value` (a fraction of the picture), as far as something is left. */
  private set(edge: Edge, value: number): void {
    const s = this.state
    if (!s) return
    const i = INDEX[edge]
    const opposite = s.crop[(i + 2) % 4] ?? 0
    s.crop[i] = Math.min(Math.max(0, value), MAX - opposite)
    this.layout()
  }

  private down(e: PointerEvent, edge: Edge): void {
    const s = this.state
    if (!s || e.button !== 0) return
    e.preventDefault()
    e.stopPropagation()
    s.edge = edge
    const horizontal = edge === 'left' || edge === 'right'
    this.drag = {
      edge,
      at: horizontal ? e.clientX : e.clientY,
      from: s.crop[INDEX[edge]] ?? 0,
      pointer: e.pointerId,
    }
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    ;(e.currentTarget as HTMLElement).focus()
  }

  private move(e: PointerEvent): void {
    const d = this.drag
    const s = this.state
    if (!d || !s || e.pointerId !== d.pointer) return
    const horizontal = d.edge === 'left' || d.edge === 'right'
    const pt = ((horizontal ? e.clientX : e.clientY) - d.at) / this.geo.px
    const whole = horizontal ? s.box.w : s.box.h
    // Left and top trim by moving inward (positive); right and bottom by moving back.
    const sign = d.edge === 'left' || d.edge === 'top' ? 1 : -1
    this.set(d.edge, d.from + (sign * pt) / whole)
  }

  private up(e: PointerEvent): void {
    if (this.drag?.pointer === e.pointerId) this.drag = null
  }

  /** A key in crop mode; whether it was one of ours. */
  key(e: KeyboardEvent): boolean {
    const s = this.state
    if (!s) return false
    if (e.key === 'Enter') {
      e.preventDefault()
      this.end(true)
      return true
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      this.end(false)
      return true
    }
    const dir: Record<string, [number, number]> = {
      ArrowLeft: [-1, 0],
      ArrowRight: [1, 0],
      ArrowUp: [0, -1],
      ArrowDown: [0, 1],
    }
    const d = dir[e.key]
    if (!d || e.ctrlKey || e.metaKey || e.altKey) return false
    e.preventDefault()
    // The arrow that points into the picture trims the edge it is on; the one
    // that points out gives it back. Along an edge, the key does nothing.
    const edge = s.edge
    const step = e.shiftKey ? 0.1 : 0.01
    const inward = { left: d[0], right: -d[0], top: d[1], bottom: -d[1] }[edge]
    if (inward !== 0) {
      this.set(edge, (s.crop[INDEX[edge]] ?? 0) + inward * step)
      this.say(`${LABEL[edge]} ${Math.round((s.crop[INDEX[edge]] ?? 0) * 100)} procent`)
    }
    return true
  }

  /** Leave the mode: `keep` applies what was done. */
  end(keep: boolean): void {
    const s = this.state
    if (!s) return
    this.state = null
    this.drag = null
    this.el.hidden = true
    const changed = s.crop.some((v, i) => Math.abs(v - (s.start[i] ?? 0)) > 1e-4)
    if (keep && changed) this.apply(s.im, s.crop)
    else if (!keep) this.say('Beskæring fortrudt')
    this.done()
  }
}
