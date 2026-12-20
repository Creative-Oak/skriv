// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Non-printing formatting marks overlay (`¶` paragraph ends, `↵` soft line
// breaks, `→` tabs, `·` spaces, `°` non-breaking spaces) rendered only for
// pages currently intersecting the viewport.

import type { Doc } from './core'
import { pref, setPref } from './prefs'
import type { Scope } from './scope'

const PREF_KEY = 'invisibles'

export interface InvisiblesDeps {
  scope: Scope
  overlay: HTMLElement
  scroller: HTMLElement
  docEl: HTMLElement
  getDoc(): Doc | null
}

export class InvisiblesOverlay {
  private readonly layer: HTMLElement
  private enabled: boolean
  private cancelFrame: (() => void) | null = null

  constructor(private readonly d: InvisiblesDeps) {
    this.enabled = pref(PREF_KEY, d.scope) === '1'
    this.layer = d.scope.document.createElement('div')
    this.layer.className = 'invisibles-layer'
    this.layer.setAttribute('aria-hidden', 'true')
    this.layer.hidden = !this.enabled
    d.overlay.append(this.layer)
    d.scroller.addEventListener('scroll', () => this.schedule(), { passive: true })
  }

  get on(): boolean {
    return this.enabled
  }

  toggle(): boolean {
    this.setEnabled(!this.enabled)
    return this.enabled
  }

  setEnabled(on: boolean): void {
    this.enabled = on
    setPref(PREF_KEY, on ? '1' : '0', this.d.scope)
    this.layer.hidden = !on
    if (!on) {
      this.layer.replaceChildren()
      return
    }
    this.schedule()
  }

  schedule(): void {
    if (!this.enabled || this.cancelFrame || this.d.scope.isDisposed) return
    this.cancelFrame = this.d.scope.frame(() => {
      this.cancelFrame = null
      this.draw()
    })
  }

  dispose(): void {
    this.cancelFrame?.()
    this.cancelFrame = null
    this.layer.remove()
  }

  private draw(): void {
    if (!this.enabled) return
    const doc = this.d.getDoc()
    if (!doc) {
      this.layer.replaceChildren()
      return
    }
    const { scroller, docEl } = this.d
    const geo = doc.geo
    const px = geo.px
    const viewTop = scroller.scrollTop - docEl.offsetTop - 200
    const viewBot = viewTop + scroller.clientHeight + 400
    const ownerDoc = this.d.scope.document
    const frag = ownerDoc.createDocumentFragment()

    const addMark = (
      ch: string,
      xPt: number,
      yPt: number,
      sizePt: number,
      pageTopPx: number,
      cls = '',
    ) => {
      const s = ownerDoc.createElement('span')
      s.className = cls ? `inv-mark ${cls}` : 'inv-mark'
      s.textContent = ch
      s.style.left = `${xPt * px}px`
      s.style.top = `${pageTopPx + yPt * px}px`
      s.style.fontSize = `${Math.max(8, sizePt * px)}px`
      frag.append(s)
    }

    for (let pi = 0; pi < doc.pages.length; pi++) {
      const pageTop = geo.pageTop(pi)
      const pageH = geo.pageHeight(pi)
      if (pageTop + pageH < viewTop || pageTop > viewBot) continue
      const page = doc.pages[pi]
      if (!page) continue

      for (let li = 0; li < page.length; li++) {
        const line = page[li]
        if (!line) continue
        const text = doc.text(line.p)
        const chars = [...text]
        const firstRun = line.runs[0]
        const lastRun = line.runs[line.runs.length - 1]
        const sizePt = firstRun ? firstRun[5] : 11
        const endX = lastRun ? lastRun[0] + lastRun[1] : line.x0

        // Tabs and spaces inside runs
        for (const run of line.runs) {
          const [rx, rw, rtext, rstart, , rsize] = run
          if (rtext === '' && rw > 1 && chars[rstart] === '\t') {
            addMark(
              '→',
              rx + Math.min(2, rw * 0.2),
              line.y,
              Math.min(rsize, 10),
              pageTop,
              'inv-tab',
            )
          } else if (rtext.includes(' ') || rtext.includes('\u00a0')) {
            const rchars = [...rtext]
            let marks = 0
            for (let k = 0; k < rchars.length && marks < 48; k++) {
              const ch = rchars[k]
              if (ch !== ' ' && ch !== '\u00a0') continue
              const off = rstart + k
              const loc = doc.locate(line.p, off)
              if (loc.length >= 5 && loc[0] === pi) {
                addMark(
                  ch === '\u00a0' ? '°' : '·',
                  (loc[2] as number) + 0.3,
                  line.y,
                  rsize,
                  pageTop,
                  'inv-sp',
                )
                marks++
              }
            }
          }
        }

        // Soft line break (`\n`) vs paragraph end (`¶`)
        const prevCh = line.e > 0 ? chars[line.e - 1] : ''
        if (prevCh === '\n') {
          addMark('↵', endX + 1.5, line.y, sizePt, pageTop, 'inv-br')
        } else if (line.e >= chars.length) {
          const nextLine = page[li + 1]
          if (!nextLine || nextLine.p !== line.p) {
            addMark('¶', endX + 1.5, line.y, sizePt, pageTop, 'inv-pilcrow')
          }
        }
      }
    }

    this.layer.replaceChildren(frag)
  }
}
