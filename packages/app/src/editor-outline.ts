// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Outline sidebar, zoom / responsive fit-to-width (via ResizeObserver), anchor
// chip toggle, and deduplicated scroll handling. Uses per-editor `Geometry`
// and `Scope` preferences so multiple mounted editors never interfere.

import { ZOOMS } from './command-set'
import type { Doc } from './core'
import type { Editing } from './editing'
import type { Flow } from './flow'
import { type Geometry, PX_100 } from './geometry'
import { pref, setPref } from './prefs'
import type { Scope } from './scope'

const ZOOM_FACTORS = ZOOMS.map((z) => z / 100)
const ANCHORS_KEY = 'anchors'
const OUTLINE_KEY = 'outline'
const PHONE = 600

export interface OutlineZoomDeps {
  scope: Scope
  geo: Geometry
  root: HTMLElement
  num: Intl.NumberFormat
  getDoc(): Doc | null
  getFlow(): Flow | null
  getEditing(): Editing | null
  isDestroyed(): boolean
  isDead(): boolean
  isReadOnly?(): boolean
  onTocAction?(hasToc: boolean): void
  onZoomed(): void
  syncButtons(): void
  ui: {
    open: HTMLButtonElement
    pill: HTMLElement
    scroller: HTMLElement
    doc: HTMLElement
    zoomFit: HTMLButtonElement
    toggleOutline: HTMLButtonElement
    toggleAnchors?: HTMLButtonElement
    outline: HTMLElement
    outlineList: HTMLElement
    outlineFoot?: HTMLElement
    outlineTocBtn?: HTMLButtonElement
    stPage: HTMLElement
  }
}

export class OutlineZoomController {
  /** Zoom as a factor of 100 %; null fits the page to the scroller's width. */
  private zoom: number | null = null
  private outlineChoice: boolean | null
  private anchorsOn = false
  private anchorCount = 0
  private cancelScrollFrame: (() => void) | null = null
  private cancelResizeFrame: (() => void) | null = null
  private lastScrollerWidth = -1
  private lastPageText = ''
  private lastActiveId: string | null | undefined = undefined
  private readonly widthWatch: ResizeObserver

  constructor(private readonly d: OutlineZoomDeps) {
    const { scope, root, ui } = d
    this.outlineChoice = pref(OUTLINE_KEY, scope) === null ? null : pref(OUTLINE_KEY, scope) === '1'
    this.setAnchors(pref(ANCHORS_KEY, scope) === '1')

    const fitWidth = () => {
      const phone = root.clientWidth <= PHONE
      if (phone) root.dataset.phone = ''
      else delete root.dataset.phone
      if (phone) ui.open.dataset.tip = 'Open…'
      else delete ui.open.dataset.tip
      if (phone && !ui.pill.hidden)
        root.style.setProperty('--sk-pill-clear', `${ui.pill.offsetHeight + 16}px`)
      else root.style.removeProperty('--sk-pill-clear')
    }

    this.widthWatch = new ResizeObserver(() => {
      fitWidth()
      if (this.d.isDestroyed() || this.d.isDead()) return
      const w = ui.scroller.clientWidth
      if (w !== this.lastScrollerWidth) {
        this.lastScrollerWidth = w
        if (!this.cancelResizeFrame) {
          this.cancelResizeFrame = scope.frame(() => {
            this.cancelResizeFrame = null
            if (this.d.isDestroyed() || this.d.isDead()) return
            if (this.zoom === null && this.d.getDoc()) this.rezoom(null)
            else this.placeOutline()
          })
        }
      }
    })
    this.widthWatch.observe(root)
    this.widthWatch.observe(ui.pill)
    this.widthWatch.observe(ui.scroller)

    ui.outlineTocBtn?.addEventListener('click', () => {
      const doc = this.d.getDoc()
      if (!doc || this.d.isReadOnly?.()) return
      this.d.onTocAction?.(doc.hasToc())
    })

    ui.scroller.addEventListener(
      'scroll',
      () => {
        if (this.cancelScrollFrame || scope.isDisposed) return
        this.cancelScrollFrame = scope.frame(() => {
          this.cancelScrollFrame = null
          if (!this.d.isDestroyed() && !this.d.isDead()) this.onScroll()
        })
      },
      { passive: true },
    )
  }

  dispose(): void {
    this.widthWatch.disconnect()
    this.cancelScrollFrame?.()
    this.cancelScrollFrame = null
    this.cancelResizeFrame?.()
    this.cancelResizeFrame = null
  }

  resetScrollCache(): void {
    this.lastPageText = ''
    this.lastActiveId = undefined
  }

  // ------------------------------------------------------------- zoom

  scaleNow(): number {
    const doc = this.d.getDoc()
    if (!doc) return PX_100
    if (this.zoom !== null) return this.zoom * PX_100
    const style = this.d.scope.window.getComputedStyle(this.d.ui.scroller)
    const avail =
      this.d.ui.scroller.clientWidth -
      Number.parseFloat(style.paddingLeft) -
      Number.parseFloat(style.paddingRight)
    return Math.min(PX_100, avail / Math.max(1, ...doc.sizes.map(([w]) => w)))
  }

  showZoom(): void {
    const pct = Math.round((this.d.geo.px / PX_100) * 100)
    this.d.ui.zoomFit.textContent = `${pct}%`
    this.d.ui.zoomFit.setAttribute(
      'aria-label',
      this.zoom === null
        ? 'Zoom: fit to width'
        : `Zoom ${Math.round(this.zoom * 100)}%. Fit to width`,
    )
  }

  rezoom(z: number | null): void {
    const doc = this.d.getDoc()
    const flow = this.d.getFlow()
    if (!doc || !flow || this.d.isDestroyed() || this.d.isDead()) return
    const { scroller, doc: docEl } = this.d.ui
    const before = scroller.scrollTop / Math.max(1, docEl.offsetHeight)
    this.zoom = z
    this.d.geo.setScale(this.scaleNow())
    flow.build()
    this.showZoom()
    scroller.scrollTop = before * docEl.offsetHeight
    const ed = this.d.getEditing()
    ed?.measure()
    ed?.draw(false)
    this.d.onZoomed()
    this.onScroll()
    this.placeOutline()
  }

  zoomBy(dir: 'in' | 'out'): void {
    const now = this.d.geo.px / PX_100
    if (dir === 'in') {
      this.rezoom(
        ZOOM_FACTORS.find((z) => z > now + 0.01) ??
          (ZOOM_FACTORS[ZOOM_FACTORS.length - 1] as number),
      )
    } else {
      this.rezoom(
        [...ZOOM_FACTORS].reverse().find((z) => z < now - 0.01) ?? (ZOOM_FACTORS[0] as number),
      )
    }
  }

  // ------------------------------------------------------------- anchors

  get anchorsShown(): boolean {
    return this.anchorsOn
  }

  get hasAnchors(): boolean {
    return this.anchorCount > 0
  }

  private setAnchors(on: boolean): void {
    this.anchorsOn = on
    this.d.ui.toggleAnchors?.setAttribute('aria-pressed', `${on}`)
    if (on) delete this.d.ui.doc.dataset.anchors
    else this.d.ui.doc.dataset.anchors = 'off'
  }

  toggleAnchors(): void {
    const on = !this.anchorsShown
    this.setAnchors(on)
    setPref(ANCHORS_KEY, on ? '1' : '0', this.d.scope)
  }

  showAnchorsButton(n: number): void {
    this.anchorCount = n
    if (this.d.ui.toggleAnchors) this.d.ui.toggleAnchors.hidden = n === 0
    this.d.syncButtons()
  }

  // ------------------------------------------------------------- outline

  get outlineShown(): boolean {
    return this.d.ui.toggleOutline.getAttribute('aria-pressed') === 'true'
  }

  setOutline(on: boolean): void {
    this.d.ui.toggleOutline.setAttribute('aria-pressed', `${on}`)
    this.d.ui.outline.hidden = !on
    this.placeOutline()
  }

  toggleOutline(): void {
    this.outlineChoice = !this.outlineShown
    setPref(OUTLINE_KEY, this.outlineChoice ? '1' : '0', this.d.scope)
    this.setOutline(this.outlineChoice)
  }

  openOutline(doc: Doc): void {
    if (this.outlineChoice !== null) {
      this.setOutline(this.outlineChoice)
      return
    }
    this.setOutline(doc.outline.length >= 2)
    if (!this.d.ui.outline.hidden && this.d.ui.outline.classList.contains('over'))
      this.setOutline(false)
  }

  placeOutline(): void {
    const { outline, doc, scroller } = this.d.ui
    if (outline.hidden) return
    const free = doc.getBoundingClientRect().left - scroller.getBoundingClientRect().left
    outline.classList.toggle('over', free < outline.offsetWidth + 24)
  }

  buildOutline(): void {
    const doc = this.d.getDoc()
    if (!doc) return
    const ownerDoc = this.d.scope.document
    this.placeOutline()
    this.lastActiveId = undefined
    if (doc.outline.length === 0) {
      const li = ownerDoc.createElement('li')
      li.className = 'empty'
      li.textContent = 'No headings'
      this.d.ui.outlineList.replaceChildren(li)
      return
    }
    let dragFlat: number | null = null
    const canDrag = !this.d.isReadOnly?.()
    this.d.ui.outlineList.replaceChildren(
      ...doc.outline.map((h) => {
        const li = ownerDoc.createElement('li')
        const a = ownerDoc.createElement('a')
        a.href = '#'
        a.dataset.id = h.id
        a.dataset.flat = `${h.flat}`
        a.style.paddingLeft = `${12 + (Math.min(h.level, 6) - 1) * 14}px`
        if (canDrag) {
          a.draggable = true
          a.addEventListener('dragstart', (e) => {
            dragFlat = h.flat
            li.classList.add('is-dragging')
            e.dataTransfer?.setData('text/plain', String(h.flat))
            if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move'
          })
          a.addEventListener('dragend', () => {
            dragFlat = null
            li.classList.remove('is-dragging')
            for (const el of this.d.ui.outlineList.querySelectorAll('.drop-before'))
              el.classList.remove('drop-before')
          })
          li.addEventListener('dragover', (e) => {
            if (dragFlat === null || dragFlat === h.flat) return
            e.preventDefault()
            if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
            for (const el of this.d.ui.outlineList.querySelectorAll('.drop-before'))
              if (el !== li) el.classList.remove('drop-before')
            li.classList.add('drop-before')
          })
          li.addEventListener('dragleave', () => li.classList.remove('drop-before'))
          li.addEventListener('drop', (e) => {
            e.preventDefault()
            li.classList.remove('drop-before')
            const from = dragFlat
            dragFlat = null
            if (from === null || from === h.flat) return
            const ed = this.d.getEditing()
            if (ed?.moveSection(from, h.flat, performance.now())) {
              this.buildOutline()
              ed.focus()
            }
          })
        }
        const n = ownerDoc.createElement('span')
        n.className = 'num'
        n.textContent = h.label ?? ''
        n.hidden = !h.label
        const t = ownerDoc.createElement('span')
        t.className = 'label'
        t.textContent = h.text
        const at = doc.where(h.flat)
        const pg = ownerDoc.createElement('span')
        pg.className = 'pg'
        pg.textContent = at ? String(at.page + 1) : ''
        pg.hidden = !at
        a.title = at ? `${h.text} (page ${at.page + 1})` : h.text
        a.append(n, t, pg)
        a.addEventListener('click', (e) => {
          e.preventDefault()
          this.goTo(h.id)
        })
        li.append(a)
        return li
      }),
    )
    this.syncOutlineFooter()
    this.onScroll()
  }

  syncOutlineFooter(): void {
    const { outlineFoot, outlineTocBtn } = this.d.ui
    if (!outlineFoot || !outlineTocBtn) return
    const doc = this.d.getDoc()
    if (!doc || this.d.isReadOnly?.()) {
      outlineFoot.hidden = true
      return
    }
    outlineFoot.hidden = false
    const hasToc = doc.hasToc()
    const stale = hasToc && doc.tocIsStale()
    outlineTocBtn.textContent = !hasToc
      ? 'Insert table of contents…'
      : stale
        ? 'Update table of contents •'
        : 'Update table of contents'
    outlineTocBtn.classList.toggle('is-stale', stale)
  }

  goTo(id: string): void {
    const doc = this.d.getDoc()
    const flat = doc?.flatOf.get(id)
    if (!doc || flat === undefined) return
    const at = doc.where(flat)
    if (!at) return
    const { scroller, doc: docEl } = this.d.ui
    scroller.scrollTop = docEl.offsetTop + this.d.geo.pageTop(at.page) + at.y * this.d.geo.px - 16
    const ed = this.d.getEditing()
    ed?.measure()
    ed?.select([flat, 0], [flat, 0], false, false)
    ed?.focus()
  }

  onScroll(): void {
    const doc = this.d.getDoc()
    if (!doc) return
    const { scroller, doc: docEl, stPage, outlineList } = this.d.ui
    const geo = this.d.geo
    const probe = scroller.scrollTop - docEl.offsetTop + scroller.clientHeight / 3
    const page = Math.max(0, Math.min(doc.pages.length - 1, geo.pageAt(probe)))
    const pageText = `Page ${this.d.num.format(page + 1)} of ${this.d.num.format(doc.pages.length)}`
    if (pageText !== this.lastPageText) {
      this.lastPageText = pageText
      stPage.textContent = pageText
    }
    let active: string | null = null
    for (const h of doc.outline) {
      const at = doc.where(h.flat)
      if (!at) continue
      if (geo.pageTop(at.page) + at.y * geo.px <= probe) active = h.id
      else break
    }
    if (active !== this.lastActiveId) {
      this.lastActiveId = active
      for (const a of outlineList.querySelectorAll<HTMLElement>('a')) {
        if (a.dataset.id === active) a.setAttribute('aria-current', 'true')
        else a.removeAttribute('aria-current')
      }
    }
  }
}
