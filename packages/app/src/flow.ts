// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The document's DOM, as in Spike 2's view B: semantic blocks (<h1>–<h6>,
// <p>, <table>) in reading order, each paragraph's text in absolutely
// positioned runs placed by the engine. The paper lives in a separate,
// aria-hidden layer, so a screen reader reads paragraphs continuously
// across pages. Read only: built once per document (and per zoom).

import type { BlockInfo, Opened, ParaInfo, Run } from './core'
import { drawPages, font, PX, runBox } from './geometry'

export function render(doc: Opened, pagesEl: HTMLElement, flow: HTMLElement): void {
  drawPages(pagesEl, doc.spec, doc.pages.length)
  const els: Element[] = doc.structure.map((b) => (b.t === 'p' ? para(doc, b) : table(doc, b)))
  flow.replaceChildren(...els)
}

function table(doc: Opened, b: Extract<BlockInfo, { t: 'table' }>): HTMLElement {
  const t = document.createElement('table')
  for (const row of b.rows) {
    const tr = t.insertRow()
    for (const c of row) {
      const td = tr.insertCell()
      if (c.span > 1) td.colSpan = c.span
      for (const p of c.paras) td.append(para(doc, p))
    }
  }
  return t
}

function para(doc: Opened, p: ParaInfo): HTMLElement {
  const el = document.createElement(p.h ? `h${Math.min(p.h, 6)}` : 'p')
  el.dataset.flat = `${p.flat}`
  const spec = doc.spec
  const out: HTMLElement[] = []
  doc.linesOf(p.id).forEach(([l, page], i) => {
    if (i === 0 && p.label) {
      const lab = document.createElement('span')
      lab.className = 'lbl'
      lab.textContent = `${p.label} `
      // An empty paragraph has no runs: the label sits on its line box,
      // in the default body font.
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
      ]
      const box = runBox(spec, page, l, r0)
      Object.assign(lab.style, {
        left: `${box.x - 28 * PX}px`,
        top: `${box.y}px`,
        width: `${22 * PX}px`,
        font: font(r0),
      })
      out.push(lab)
    }
    for (const r of l.runs) {
      const span = document.createElement('span')
      span.className = 'r'
      span.textContent = r[2]
      const { x, y } = runBox(spec, page, l, r)
      span.style.cssText = `left:${x}px;top:${y}px;font:${font(r)}${r[8] ? `;word-spacing:${r[8] * PX}px` : ''}`
      out.push(span)
    }
    const last = l.runs[l.runs.length - 1]
    if (l.hy && last) {
      const hy = document.createElement('span')
      hy.className = 'hy'
      hy.setAttribute('aria-hidden', 'true')
      hy.textContent = '-'
      const { y } = runBox(spec, page, l, last)
      hy.style.cssText = `left:${(last[0] + last[1]) * PX}px;top:${y}px;font:${font(last)}`
      out.push(hy)
    }
  })
  el.replaceChildren(...out)
  return el
}
