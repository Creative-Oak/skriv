// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Points (the engine) to CSS pixels (the view), per-editor page stacking, and
// shared run/cell rendering helpers so multiple mounted editors never collide.

import type { Border, CellBox, Line, Run } from './core-types'

export const GAP = 24

/** CSS px per point at 100 %. */
export const PX_100 = 4 / 3

/**
 * Where a glyph's baseline sits in a `line-height: 1` box, as a fraction of
 * the font size: half the leading plus the ascent, from the fonts' hhea
 * tables (Liberation 2.1.5, units per em 2048).
 */
const BASELINE: Record<string, number> = {
  'Liberation Serif': (1 + 0.89111328125 - 0.21630859375) / 2,
  'Liberation Sans': (1 + 0.9052734375 - 0.2119140625) / 2,
  'Liberation Mono': (1 + 0.83251953125 - 0.30029296875) / 2,
  Carlito: 0.82,
  Caladea: 0.83,
}

const HEX = /^#[0-9a-fA-F]{6}$/
const n2 = (v: number) => Math.round(v * 100) / 100

/** A run's CSS `font` shorthand at scale `px`. */
export function fontAt(r: Run, px: number): string {
  return `${r[7] ? 'italic ' : ''}${r[6] ? 'bold ' : ''}${n2(r[5] * px)}px/1 "${r[4]}"`
}

/** A run's lines through and under it, colour and background, as CSS declarations. */
export function runLook(r: Run): string {
  const lines = [r[9] ? 'underline' : '', r[11] ? 'line-through' : ''].filter(Boolean).join(' ')
  const deco = lines ? `;text-decoration:${lines}` : ''
  const col = r[10] ? `;color:${r[10]}` : ''
  const bg = r[12] ? `;background-color:${r[12]}` : ''
  return `${deco}${col}${bg}`
}

/** A run's top-left offset relative to its page (or `y0`), in CSS px at scale `px`. */
export function runOffset(l: Line, r: Run, px: number, y0 = 0): { x: number; y: number } {
  const k = BASELINE[r[4]] ?? 0.84
  return { x: r[0] * px, y: y0 + (l.b - r[13] - k * r[5]) * px }
}

/** Build a positioned text run `<span>` (including optional tab leader) at scale `px`. */
export function createRunSpan(
  doc: Document,
  cls: string,
  l: Line,
  r: Run,
  text: string,
  px: number,
  y0 = 0,
): HTMLSpanElement {
  const s = doc.createElement('span')
  s.className = cls
  s.textContent = text
  const { x, y } = runOffset(l, r, px, y0)
  const ws = r[8] ? `;word-spacing:${n2(r[8] * px)}px` : ''
  s.style.cssText = `left:${n2(x)}px;top:${n2(y)}px;font:${fontAt(r, px)}${ws}${runLook(r)}`
  if (r[14]) {
    s.classList.add('leader')
    s.dataset.leader = r[14]
    s.style.cssText += `;width:${n2(r[1] * px)}px;--dot:${r[10] ?? '#000'}`
  }
  return s
}

/**
 * SVG for a page's table cells at scale `px`: shading first, then every border
 * as a line centred on the cell's edge, so neighbouring cells share one line.
 * Colours come from the document; only `#rrggbb` is let through.
 */
export function cellsSvgAt(cells: CellBox[], px: number): string {
  let fills = ''
  let lines = ''
  const edge = (b: Border | null, x1: number, y1: number, x2: number, y2: number) => {
    if (!b || !HEX.test(b.color)) return
    const sw = Math.max(b.width * px, 1)
    // Horizontal lines reach half a width past the corners.
    const ext = y1 === y2 ? sw / 2 : 0
    const dash =
      b.style === 'dotted'
        ? ` stroke-dasharray="${n2(sw)} ${n2(sw)}"`
        : b.style === 'dashed'
          ? ` stroke-dasharray="${n2(3 * sw)} ${n2(2 * sw)}"`
          : ''
    lines += `<line class="b" x1="${n2(x1 - ext)}" y1="${n2(y1)}" x2="${n2(x2 + ext)}" y2="${n2(y2)}" stroke="${b.color}" stroke-width="${n2(sw)}"${dash}/>`
  }
  for (const c of cells) {
    const [x, y, w, h] = [c.x * px, c.y * px, c.w * px, c.h * px]
    if (c.background && HEX.test(c.background))
      fills += `<rect class="f" x="${n2(x)}" y="${n2(y)}" width="${n2(w)}" height="${n2(h)}" fill="${c.background}"/>`
    edge(c.top, x, y, x + w, y)
    edge(c.bottom, x, y + h, x + w, y + h)
    edge(c.left, x, y, x, y + h)
    edge(c.right, x + w, y, x + w, y + h)
  }
  return fills + lines
}

/**
 * Per-editor page geometry: scale (`px` CSS pixels per point), each page's
 * size in points, and cumulative page tops. Every mounted editor owns its own
 * `Geometry` instance so zooming or opening a document in one never affects another.
 */
export class Geometry {
  /** CSS px per point now. */
  px = PX_100
  private sizes: [number, number][] = []
  private tops: number[] = [0]

  private stack(): void {
    this.tops = [0]
    let y = 0
    for (const [, h] of this.sizes) {
      y += h * this.px + GAP
      this.tops.push(y)
    }
  }

  setScale(px: number): void {
    this.px = px
    this.stack()
  }

  setPages(s: [number, number][]): void {
    this.sizes = s
    this.stack()
  }

  /** Top of a page, px from the document's top; past the last page: where the next would start. */
  pageTop(page: number): number {
    return this.tops[Math.max(0, Math.min(page, this.tops.length - 1))] as number
  }

  pageWidth(page: number): number {
    return (this.sizes[page]?.[0] ?? 0) * this.px
  }

  pageHeight(page: number): number {
    return (this.sizes[page]?.[1] ?? 0) * this.px
  }

  /** Width of the widest page, px. */
  docWidth(): number {
    let max = 0
    for (const [w] of this.sizes) if (w > max) max = w
    return max * this.px
  }

  /** Height of all pages with the gaps between them, px. */
  docHeight(): number {
    return (this.tops[this.tops.length - 1] as number) - (this.sizes.length ? GAP : 0)
  }

  /** The page at `y` px from the document's top (a gap belongs to the page above it). */
  pageAt(y: number): number {
    const n = this.sizes.length
    if (n === 0) return 0
    let lo = 0
    let hi = n - 1
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1
      if ((this.tops[mid] as number) <= y) lo = mid
      else hi = mid - 1
    }
    return lo
  }

  /** First and last page indices overlapping `scroller`'s viewport plus `margin` viewport heights each side. */
  visiblePageRange(
    scroller: HTMLElement,
    docEl: HTMLElement,
    count: number,
    margin = 0.5,
  ): { first: number; last: number } {
    if (count <= 0) return { first: 0, last: -1 }
    const top = scroller.scrollTop - docEl.offsetTop
    const h = scroller.clientHeight
    const pad = h * margin
    const first = Math.max(0, this.pageAt(top - pad))
    const last = Math.min(count - 1, this.pageAt(top + h + pad))
    return { first, last }
  }

  font(r: Run): string {
    return fontAt(r, this.px)
  }

  /** Absolute position of a run (relative to the document's top-left). */
  runBox(page: number, l: Line, r: Run): { x: number; y: number } {
    return runOffset(l, r, this.px, this.pageTop(page))
  }

  /** The same relative to its page (for a page's header and footer). */
  runPos(l: Line, r: Run): { x: number; y: number } {
    return runOffset(l, r, this.px, 0)
  }

  cellsSvg(cells: CellBox[]): string {
    return cellsSvgAt(cells, this.px)
  }

  createRunSpan(
    doc: Document,
    cls: string,
    l: Line,
    r: Run,
    text: string,
    y0 = 0,
  ): HTMLSpanElement {
    return createRunSpan(doc, cls, l, r, text, this.px, y0)
  }

  /** Draw the paper: presentation only, hidden from assistive technology. */
  drawPages(host: HTMLElement, count: number): void {
    host.setAttribute('aria-hidden', 'true')
    const ownerDoc = host.ownerDocument
    while (host.children.length > count) host.lastElementChild?.remove()
    for (let i = 0; i < count; i++) {
      let el = host.children[i] as HTMLElement | undefined
      if (!el) {
        el = ownerDoc.createElement('div')
        el.className = 'page'
        host.append(el)
      }
      Object.assign(el.style, {
        top: `${this.pageTop(i)}px`,
        width: `${this.pageWidth(i)}px`,
        height: `${this.pageHeight(i)}px`,
      })
    }
    const doc = host.parentElement
    if (doc) {
      doc.style.width = `${this.docWidth()}px`
      doc.style.height = `${this.docHeight()}px`
    }
  }
}
