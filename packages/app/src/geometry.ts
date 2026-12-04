// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Points (the engine) to CSS pixels (the view), page stacking, and the CSS
// for a run so the browser draws its glyphs on the engine's baseline.
// From Spike 2's view B (`prototypes/view/web/src/shared/geometry.ts`).

import type { Border, CellBox, Line, Run } from './core'

export const GAP = 24

/** CSS px per point at 100 %. */
export const PX_100 = 4 / 3

/** CSS px per point now. */
export let PX = PX_100

export function setScale(px: number): void {
  PX = px
  stack()
}

/**
 * Pages can differ in size (page styles): each page's size in points, and
 * from them each page's top in px, cumulative, with the total after the
 * last (`tops[count]`). Pages hang from the left edge of the column, which
 * is as wide as the widest page; a narrower page is not centred.
 */
let sizes: [number, number][] = []
let tops: number[] = [0]

function stack(): void {
  tops = [0]
  let y = 0
  for (const [, h] of sizes) {
    y += h * PX + GAP
    tops.push(y)
  }
}

export function setPages(s: [number, number][]): void {
  sizes = s
  stack()
}

/** Top of a page, px from the document's top; past the last page: where the next would start. */
export function pageTop(page: number): number {
  return tops[Math.max(0, Math.min(page, tops.length - 1))] as number
}

export function pageWidth(page: number): number {
  return (sizes[page]?.[0] ?? 0) * PX
}

export function pageHeight(page: number): number {
  return (sizes[page]?.[1] ?? 0) * PX
}

/** Width of the widest page, px. */
export function docWidth(): number {
  return Math.max(0, ...sizes.map(([w]) => w)) * PX
}

/** Height of all pages with the gaps between them, px. */
export function docHeight(): number {
  return (tops[tops.length - 1] as number) - (sizes.length ? GAP : 0)
}

/** The page at `y` px from the document's top (a gap belongs to the page above it). */
export function pageAt(y: number): number {
  const n = sizes.length
  if (n === 0) return 0
  let lo = 0
  let hi = n - 1
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1
    if ((tops[mid] as number) <= y) lo = mid
    else hi = mid - 1
  }
  return lo
}

/**
 * Where a glyph's baseline sits in a `line-height: 1` box, as a fraction of
 * the font size: half the leading plus the ascent, from the fonts' hhea
 * tables (Liberation 2.1.5, units per em 2048).
 */
const BASELINE: Record<string, number> = {
  'Liberation Serif': (1 + 0.89111328125 - 0.21630859375) / 2,
  'Liberation Sans': (1 + 0.9052734375 - 0.2119140625) / 2,
}

export function font(r: Run): string {
  return `${r[7] ? 'italic ' : ''}${r[6] ? 'bold ' : ''}${r[5] * PX}px/1 "${r[4]}"`
}

/** A run's lines through and under it, colour and background, as CSS declarations. */
export function runLook(r: Run): string {
  const lines = [r[9] ? 'underline' : '', r[11] ? 'line-through' : ''].filter(Boolean).join(' ')
  const deco = lines ? `;text-decoration:${lines}` : ''
  const col = r[10] ? `;color:${r[10]}` : ''
  const bg = r[12] ? `;background-color:${r[12]}` : ''
  return `${deco}${col}${bg}`
}

/** Absolute position of a run (relative to the document's top-left). */
export function runBox(page: number, l: Line, r: Run): { x: number; y: number } {
  const k = BASELINE[r[4]] ?? 0.84
  return { x: r[0] * PX, y: pageTop(page) + (l.b - r[13] - k * r[5]) * PX }
}

/** The same relative to its page (for a page's header and footer). */
export function runPos(l: Line, r: Run): { x: number; y: number } {
  const k = BASELINE[r[4]] ?? 0.84
  return { x: r[0] * PX, y: (l.b - r[13] - k * r[5]) * PX }
}

const HEX = /^#[0-9a-fA-F]{6}$/
const n2 = (v: number) => Math.round(v * 100) / 100

/**
 * SVG for a page's table cells: shading first, then every border as a line
 * centred on the cell's edge, so neighbouring cells share one line. Colours
 * come from the document; only `#rrggbb` is let through.
 */
export function cellsSvg(cells: CellBox[]): string {
  let fills = ''
  let lines = ''
  const edge = (b: Border | null, x1: number, y1: number, x2: number, y2: number) => {
    if (!b || !HEX.test(b.color)) return
    const sw = Math.max(b.width * PX, 1)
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
    const [x, y, w, h] = [c.x * PX, c.y * PX, c.w * PX, c.h * PX]
    if (c.background && HEX.test(c.background))
      fills += `<rect class="f" x="${n2(x)}" y="${n2(y)}" width="${n2(w)}" height="${n2(h)}" fill="${c.background}"/>`
    edge(c.top, x, y, x + w, y)
    edge(c.bottom, x, y + h, x + w, y + h)
    edge(c.left, x, y, x, y + h)
    edge(c.right, x + w, y, x + w, y + h)
  }
  return fills + lines
}

/** Draw the paper: presentation only, hidden from assistive technology. */
export function drawPages(host: HTMLElement, count: number): void {
  host.setAttribute('aria-hidden', 'true')
  while (host.children.length > count) host.lastElementChild?.remove()
  for (let i = 0; i < count; i++) {
    let el = host.children[i] as HTMLElement | undefined
    if (!el) {
      el = document.createElement('div')
      el.className = 'page'
      host.append(el)
    }
    Object.assign(el.style, {
      top: `${pageTop(i)}px`,
      width: `${pageWidth(i)}px`,
      height: `${pageHeight(i)}px`,
    })
  }
  const doc = host.parentElement
  if (doc) {
    doc.style.width = `${docWidth()}px`
    doc.style.height = `${docHeight()}px`
  }
}
