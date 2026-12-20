// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Interactive horizontal ruler docked above the document page: displays
// centimeter ticks matching the active page's margins and zoom, draggable
// first-line / left / right indent handles, and click-to-add / drag-to-move
// tab stops.

import type { Doc } from './core'
import type { TabKind } from './core-types'
import type { Editing } from './editing'
import type { Scope } from './scope'

type TabStop = { pos: number; kind: TabKind }

const PT_PER_CM = 72 / 2.54
const round2 = (v: number) => Math.round(v * 100) / 100

export class HorizontalRuler {
  private readonly track: HTMLDivElement
  private readonly ticks: HTMLDivElement
  private readonly firstHandle: HTMLDivElement
  private readonly leftHandle: HTMLDivElement
  private readonly rightHandle: HTMLDivElement
  private readonly tabLayer: HTMLDivElement
  private visible = true
  private drag: {
    kind: 'first' | 'left' | 'right' | 'tab'
    tabIdx?: number
    startX: number
    startVal: number
    baseFirst: number
    baseLeft: number
    baseRight: number
    tabs: TabStop[]
  } | null = null

  constructor(
    private readonly scope: Scope,
    private readonly el: HTMLElement,
    private readonly getDoc: () => Doc | null,
    private readonly getEd: () => Editing | null,
    private readonly getDocEl: () => HTMLElement,
  ) {
    const d = scope.document
    this.track = d.createElement('div')
    this.track.className = 'ruler-track'
    this.ticks = d.createElement('div')
    this.ticks.className = 'ruler-ticks'
    this.tabLayer = d.createElement('div')
    this.tabLayer.className = 'ruler-tabs'

    const mkHandle = (cls: string, title: string) => {
      const h = d.createElement('div')
      h.className = `ruler-handle ${cls}`
      h.title = title
      h.setAttribute('role', 'slider')
      h.setAttribute('aria-label', title)
      return h
    }
    this.firstHandle = mkHandle('ruler-first', 'First-line indent')
    this.leftHandle = mkHandle('ruler-left', 'Left indent')
    this.rightHandle = mkHandle('ruler-right', 'Right indent')

    this.track.append(
      this.ticks,
      this.tabLayer,
      this.firstHandle,
      this.leftHandle,
      this.rightHandle,
    )
    el.append(this.track)

    this.bindHandle(this.firstHandle, 'first')
    this.bindHandle(this.leftHandle, 'left')
    this.bindHandle(this.rightHandle, 'right')

    // Click on empty ruler body area to add a left-aligned tab stop.
    this.track.addEventListener('pointerdown', (e) => {
      if (e.button !== 0 || (e.target !== this.track && e.target !== this.ticks)) return
      const doc = this.getDoc()
      const ed = this.getEd()
      if (!doc || !ed || ed.readOnly) return
      const m = this.metrics(doc, ed)
      if (!m) return
      const rect = this.track.getBoundingClientRect()
      const relPx = e.clientX - rect.left - m.leftPx
      if (relPx < 8 || relPx > m.bodyPx - 8) return
      const cm = round2(Math.round((relPx / m.px / PT_PER_CM) * 4) / 4)
      const pf = doc.paraValues(ed.head[0])
      const tabs: TabStop[] = [...(pf?.tabs ?? []), { pos: cm, kind: 'left' as const }].sort(
        (a, b) => a.pos - b.pos,
      )
      ed.paragraph({ tabs }, 'Tab stops', performance.now())
      this.sync()
    })

    scope.on(scope.window, 'pointermove', (e) => this.onMove(e))
    scope.on(scope.window, 'pointerup', (e) => this.onUp(e))
  }

  setVisible(on: boolean): void {
    this.visible = on
    this.el.hidden = !on
    if (on) this.sync()
  }

  isVisible(): boolean {
    return this.visible
  }

  private metrics(doc: Doc, ed: Editing) {
    const loc = doc.locate(ed.head[0], ed.head[1]) as unknown as number[]
    const page = loc.length >= 5 ? (loc[0] as number) : 0
    const px = doc.geo.px
    const pageW = doc.geo.pageWidth(page)
    const [wPt] = doc.sizes[page] ?? [doc.spec.width]
    const leftPx = doc.spec.left * px
    const rightPx = doc.spec.right * px
    const bodyPt = Math.max(40, wPt - doc.spec.left - doc.spec.right)
    const bodyPx = bodyPt * px
    return { page, px, pageW, leftPx, rightPx, bodyPt, bodyPx }
  }

  private bindHandle(h: HTMLElement, kind: 'first' | 'left' | 'right'): void {
    h.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return
      const doc = this.getDoc()
      const ed = this.getEd()
      if (!doc || !ed || ed.readOnly) return
      e.preventDefault()
      e.stopPropagation()
      const pf = doc.paraValues(ed.head[0])
      const baseLeft = pf?.left ?? 0
      const baseFirst = pf?.first ?? 0
      const baseRight = pf?.right ?? 0
      this.drag = {
        kind,
        startX: e.clientX,
        startVal: kind === 'first' ? baseLeft + baseFirst : kind === 'left' ? baseLeft : baseRight,
        baseFirst,
        baseLeft,
        baseRight,
        tabs: [...(pf?.tabs ?? [])],
      }
      h.setPointerCapture(e.pointerId)
    })
  }

  private onMove(e: PointerEvent): void {
    const d = this.drag
    if (!d) return
    const doc = this.getDoc()
    const ed = this.getEd()
    if (!doc || !ed) return
    const m = this.metrics(doc, ed)
    if (!m) return
    const dCm = (e.clientX - d.startX) / m.px / PT_PER_CM
    const bodyCm = m.bodyPt / PT_PER_CM
    if (d.kind === 'left') {
      const next = Math.max(0, Math.min(bodyCm - 2, round2(d.baseLeft + dCm)))
      this.leftHandle.style.left = `${m.leftPx + next * PT_PER_CM * m.px}px`
      this.firstHandle.style.left = `${m.leftPx + (next + d.baseFirst) * PT_PER_CM * m.px}px`
    } else if (d.kind === 'first') {
      const abs = Math.max(0, Math.min(bodyCm - 2, round2(d.startVal + dCm)))
      this.firstHandle.style.left = `${m.leftPx + abs * PT_PER_CM * m.px}px`
    } else if (d.kind === 'right') {
      const next = Math.max(0, Math.min(bodyCm - 2, round2(d.baseRight - dCm)))
      this.rightHandle.style.left = `${m.leftPx + m.bodyPx - next * PT_PER_CM * m.px}px`
    }
  }

  private onUp(e: PointerEvent): void {
    const d = this.drag
    if (!d) return
    this.drag = null
    const doc = this.getDoc()
    const ed = this.getEd()
    if (!doc || !ed || ed.readOnly) return
    const m = this.metrics(doc, ed)
    if (!m) return
    const dCm = (e.clientX - d.startX) / m.px / PT_PER_CM
    if (Math.abs(dCm) < 0.05) {
      this.sync()
      return
    }
    const bodyCm = m.bodyPt / PT_PER_CM
    const snap = (v: number) => round2(Math.round(v * 4) / 4)
    if (d.kind === 'left') {
      const next = Math.max(0, Math.min(bodyCm - 2, snap(d.baseLeft + dCm)))
      ed.paragraph({ left: next }, 'Left indent', performance.now())
    } else if (d.kind === 'first') {
      const abs = Math.max(0, Math.min(bodyCm - 2, snap(d.startVal + dCm)))
      ed.paragraph({ first: round2(abs - d.baseLeft) }, 'First-line indent', performance.now())
    } else if (d.kind === 'right') {
      const next = Math.max(0, Math.min(bodyCm - 2, snap(d.baseRight - dCm)))
      ed.paragraph({ right: next }, 'Right indent', performance.now())
    } else if (d.kind === 'tab' && d.tabIdx !== undefined) {
      const rect = this.track.getBoundingClientRect()
      const tabs = [...d.tabs]
      if (e.clientY > rect.bottom + 18 || e.clientY < rect.top - 18) {
        tabs.splice(d.tabIdx, 1)
      } else {
        const next = Math.max(0.25, Math.min(bodyCm - 0.25, snap(d.startVal + dCm)))
        const cur = tabs[d.tabIdx]
        if (cur) tabs[d.tabIdx] = { ...cur, pos: next }
        tabs.sort((a, b) => a.pos - b.pos)
      }
      ed.paragraph({ tabs }, 'Tab stops', performance.now())
    }
    this.sync()
    ed.focus()
  }

  sync(): void {
    if (!this.visible || this.drag) return
    const doc = this.getDoc()
    const ed = this.getEd()
    if (!doc || !ed) {
      this.el.hidden = true
      return
    }
    this.el.hidden = false
    const m = this.metrics(doc, ed)
    const docRect = this.getDocEl().getBoundingClientRect()
    const elRect = this.el.getBoundingClientRect()
    const offsetLeft = Math.round(docRect.left - elRect.left)

    Object.assign(this.track.style, {
      width: `${Math.round(m.pageW)}px`,
      marginLeft: `${offsetLeft}px`,
      background: `linear-gradient(to right, var(--sk-sunken) 0 ${Math.round(m.leftPx)}px, var(--sk-surface) ${Math.round(m.leftPx)}px ${Math.round(m.leftPx + m.bodyPx)}px, var(--sk-sunken) ${Math.round(m.leftPx + m.bodyPx)}px 100%)`,
    })

    // Draw centimeter ticks inside the body span.
    const cmPx = PT_PER_CM * m.px
    const maxCm = Math.floor(m.bodyPt / PT_PER_CM)
    const d = this.scope.document
    const tickEls: HTMLElement[] = []
    for (let cm = 1; cm <= maxCm; cm++) {
      const t = d.createElement('span')
      t.className = 'ruler-tick'
      t.style.left = `${Math.round(m.leftPx + cm * cmPx)}px`
      t.textContent = String(cm)
      tickEls.push(t)
    }
    this.ticks.replaceChildren(...tickEls)

    const pf = doc.paraValues(ed.head[0])
    const leftCm = pf?.left ?? 0
    const firstCm = pf?.first ?? 0
    const rightCm = pf?.right ?? 0

    this.leftHandle.style.left = `${Math.round(m.leftPx + leftCm * cmPx)}px`
    this.firstHandle.style.left = `${Math.round(m.leftPx + (leftCm + firstCm) * cmPx)}px`
    this.rightHandle.style.left = `${Math.round(m.leftPx + m.bodyPx - rightCm * cmPx)}px`

    const tabEls: HTMLElement[] = []
    ;(pf?.tabs ?? []).forEach((tab: TabStop, idx: number) => {
      const el = d.createElement('div')
      el.className = 'ruler-tab'
      el.style.left = `${Math.round(m.leftPx + tab.pos * cmPx)}px`
      el.title = `Tab stop (${tab.pos} cm) — drag to move, drag down to remove`
      el.textContent = tab.kind === 'right' ? '┘' : tab.kind === 'center' ? '┴' : '└'
      el.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || ed.readOnly) return
        e.preventDefault()
        e.stopPropagation()
        this.drag = {
          kind: 'tab',
          tabIdx: idx,
          startX: e.clientX,
          startVal: tab.pos,
          baseFirst: firstCm,
          baseLeft: leftCm,
          baseRight: rightCm,
          tabs: [...(pf?.tabs ?? [])],
        }
        el.setPointerCapture(e.pointerId)
      })
      tabEls.push(el)
    })
    this.tabLayer.replaceChildren(...tabEls)
  }
}
