// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Print and save as PDF. The screen is not printed: the document is drawn
// again, from what the engine placed, into a print-only container with one
// box per page at the page's own size, at 1 pt = 4/3 CSS px (96 dpi) and
// without anything that belongs to editing (caret, selection, squiggles,
// status notes). The pages' text, pictures, table cells, headers, footers
// and footnotes come from the `Doc` cache, which holds every page, so
// nothing depends on what the live view has drawn yet (it draws paragraphs
// outside the window in idle time). Each distinct page size gets a named `@page`.

import type { Doc, Line, PageImage, Run } from './core'
import { cellsSvg, PX, PX_100, runLook, setScale } from './geometry'
import { boxEl, imageStyle } from './picbox'
import printCss from './print.css?inline'
import type { Scope } from './scope'

const ROOT_ID = 'print-root'
const STYLE_ID = 'print-style'
const rootId = (scope: Scope) => scope.id(ROOT_ID)
const styleId = (scope: Scope) => scope.id(STYLE_ID)

/** Where a glyph's baseline sits in a `line-height: 1` box (as in geometry.ts). */
const BASELINE: Record<string, number> = {
  'Liberation Serif': (1 + 0.89111328125 - 0.21630859375) / 2,
  'Liberation Sans': (1 + 0.9052734375 - 0.2119140625) / 2,
}

/** Points to CSS px, written with two decimals. */
const px = (v: number) => `${Math.round(v * PX_100 * 100) / 100}px`

function fontCss(r: Run): string {
  return `${r[7] ? 'italic ' : ''}${r[6] ? 'bold ' : ''}${px(r[5])}/1 "${r[4]}"`
}

function runStyle(l: Line, r: Run): string {
  const top = l.b - r[13] - (BASELINE[r[4]] ?? 0.84) * r[5]
  const ws = r[8] ? `;word-spacing:${px(r[8])}` : ''
  return `left:${px(r[0])};top:${px(top)};font:${fontCss(r)}${ws}${runLook(r)}`
}

export interface Prepared {
  root: HTMLElement
  pages: number
  /** Distinct page sizes, in points. */
  sizes: [number, number][]
  /** Milliseconds it took to build. */
  ms: number
}

export function isPrepared(scope: Scope): boolean {
  return !!scope.document.getElementById(rootId(scope))
}

/** Take the print container away (after printing). */
export function dispose(scope: Scope): void {
  scope.document.getElementById(rootId(scope))?.remove()
  scope.document.getElementById(styleId(scope))?.remove()
}

function imageEl(doc: Doc, im: PageImage): HTMLElement | null {
  if (im.bx) return boxEl(im, PX_100, 0, 0, im.bx.pic ? doc.imageUrl(im.href) : null)
  const src = doc.imageUrl(im.href)
  if (!src) return null
  const el = document.createElement('img')
  el.src = src
  el.alt = ''
  if (im.f) el.classList.add('front')
  el.style.cssText = imageStyle(im, PX_100)
  return el
}

function span(cls: string, l: Line, r: Run, text: string): HTMLSpanElement {
  const s = document.createElement('span')
  s.className = cls
  s.textContent = text
  s.style.cssText = runStyle(l, r)
  if (r[14]) {
    s.classList.add('leader')
    s.dataset.leader = r[14]
    s.style.cssText += `;width:${px(r[1])};--dot:${r[10] ?? '#000'}`
  }
  return s
}

/**
 * Build the print container for `doc`: one `div.print-page` per page, and
 * a `<style>` with an `@page` per distinct size. Synchronous (it runs in
 * `beforeprint`).
 */
export function prepare(scope: Scope, doc: Doc): Prepared {
  const t0 = performance.now()
  dispose(scope)
  // The cells' SVG is written in px at the view's current scale: draw it at 100 %.
  const was = PX
  setScale(PX_100)
  const root = document.createElement('div')
  root.id = rootId(scope)
  root.setAttribute('data-skriv-print', '')
  root.setAttribute('aria-hidden', 'true')
  const named = new Map<string, number>()
  const sizes: [number, number][] = []
  const seen = new Set<string>()
  const frag = document.createDocumentFragment()
  try {
    for (let i = 0; i < doc.pages.length; i++) {
      const [w, h] = doc.sizes[i] ?? [doc.spec.width, doc.spec.height]
      const key = `${w}x${h}`
      let n = named.get(key)
      if (n === undefined) {
        n = named.size
        named.set(key, n)
        sizes.push([w, h])
      }
      const page = document.createElement('div')
      page.className = 'print-page'
      page.style.cssText = `width:${w}pt;height:${h}pt;page:p${n}`

      const cells = [...(doc.cells[i] ?? []), ...(doc.furniture[i]?.cells ?? [])]
      if (cells.length) {
        const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
        svg.setAttribute('class', 'cells')
        svg.innerHTML = cellsSvg(cells)
        page.append(svg)
      }

      // Pictures fixed to the page lie under the text; the rest with it.
      const images = doc.images[i] ?? []
      const ordered = [
        ...images.filter((m) => m.a === 'page'),
        ...images.filter((m) => m.a !== 'page'),
      ]
      for (const im of [...ordered, ...(doc.furniture[i]?.images ?? [])]) {
        const el = imageEl(doc, im)
        if (el) page.append(el)
      }

      for (const l of doc.pages[i] ?? []) {
        const first = !seen.has(l.id)
        seen.add(l.id)
        const flat = doc.flatOf.get(l.id)
        const label = first && flat !== undefined ? doc.paras[flat]?.label : null
        if (label) {
          const r0: Run = l.runs[0] ?? [
            l.x0,
            0,
            '',
            l.s,
            'Liberation Serif',
            l.h / 1.15,
            false,
            false,
            0,
            false,
            null,
            false,
            null,
            0,
          ]
          // The label in the first run's font, without its lines or highlight (as on screen).
          const plain: Run = [...r0]
          plain[9] = false
          plain[11] = false
          plain[12] = null
          plain[13] = 0
          const lab = span('lbl', l, plain, `${label} `)
          lab.style.left = px(r0[0] - 28)
          lab.style.width = px(22)
          page.append(lab)
        }
        for (const r of l.runs) page.append(span('r', l, r, r[2]))
        const last = l.runs[l.runs.length - 1]
        if (l.hy && last) {
          const hy = span('r', l, last, '-')
          hy.style.left = px(last[0] + last[1])
          page.append(hy)
        }
      }
      for (const l of doc.furniture[i]?.lines ?? [])
        for (const r of l.runs) page.append(span('r', l, r, r[2]))
      // Footnotes (or endnotes): the rule, the numbers and the text.
      const notes = doc.notes[i]
      if (notes?.rule) {
        const rule = document.createElement('div')
        rule.className = 'note-rule'
        const { x, y, w, h } = notes.rule
        rule.style.cssText = `left:${px(x)};top:${px(y)};width:${px(w)};height:${px(Math.max(h, 0.5))}`
        page.append(rule)
      }
      for (const l of notes?.lines ?? []) for (const r of l.runs) page.append(span('r', l, r, r[2]))
      frag.append(page)
    }
  } finally {
    setScale(was)
  }
  root.append(frag)

  const style = document.createElement('style')
  style.id = styleId(scope)
  // Named pages `p0`, `p1` … one per distinct size, sizes in points.
  style.textContent = `${printCss}\n@page { margin: 0 }\n${sizes
    .map(([w, h], n) => `@page p${n} { size: ${w}pt ${h}pt; margin: 0 }`)
    .join('\n')}`
  document.head.append(style)
  document.body.append(root)
  return { root, pages: doc.pages.length, sizes, ms: performance.now() - t0 }
}

/** Resolves when every picture in the print container has loaded (or failed). */
export async function imagesReady(root: HTMLElement): Promise<void> {
  const imgs = [...root.querySelectorAll('img')]
  await Promise.all(imgs.map((im) => im.decode().catch(() => undefined)))
}
