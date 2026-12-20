// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The document's DOM: semantic blocks (<h1>–<h6>, <p>, <table>) in reading
// order, each paragraph's text in absolutely positioned runs placed by the
// engine. The paper lives in a separate, aria-hidden layer, so a screen
// reader reads paragraphs continuously across pages.
//
// Two-phase updates: paragraphs on the pages in view are redrawn at once;
// the rest (pages pushed down by an edit) are queued and redrawn in idle time.

import type { BlockInfo, Doc, NotePara, PageImage, ParaInfo, Run } from './core'
import { boxEl, imageStyle } from './picbox'

/** What a picture without alternative text is announced as. */
const NO_ALT = 'Picture without alternative text'

/**
 * Cancelable idle callback: `requestIdleCallback` where supported, else a
 * post-paint `requestAnimationFrame` -> `MessageChannel` turn (Safari).
 */
function scheduleIdleWork(run: (deadline?: IdleDeadline) => void): () => void {
  if ('requestIdleCallback' in window) {
    const id = requestIdleCallback(run, { timeout: 200 })
    return () => cancelIdleCallback(id)
  }
  let cancelled = false
  let ch: MessageChannel | null = null
  const raf = requestAnimationFrame(() => {
    if (cancelled) return
    if (typeof MessageChannel !== 'undefined') {
      ch = new MessageChannel()
      ch.port1.onmessage = () => {
        if (!cancelled) run()
      }
      ch.port2.postMessage(null)
    } else {
      run()
    }
  })
  return () => {
    cancelled = true
    cancelAnimationFrame(raf)
    if (ch) {
      ch.port1.onmessage = null
      ch.port1.close()
      ch.port2.close()
      ch = null
    }
  }
}

export class Flow {
  readonly paraEls = new Map<string, HTMLElement>()
  private tableEls = new Map<string, { el: HTMLElement; ids: string }>()
  /** Runs of list items, each in a `role="list"` wrapper (keyed by the first item). */
  private listEls = new Map<string, HTMLElement>()
  /** The notes after the body, and one `role="note"` group per note (keyed by its first paragraph). */
  private notesEl: HTMLElement
  private noteEls = new Map<string, HTMLElement>()
  private queue = new Set<string>()
  private cellQueue = new Set<number>()
  private furnitureQueue = new Set<number>()
  private cancelIdle: (() => void) | null = null
  private disposed = false
  /** Pictures fixed to pages: above the paper, below the text. */
  private layer: HTMLElement
  /** Pictures fixed to pages and drawn over the text ("Foran tekst"). */
  private front: HTMLElement
  /** The anchors of floating pictures: small chips at their place in the text (screen only). */
  private chips: HTMLElement
  /** What the chips on screen say and where (see `drawChips`), and the picture of each by key. */
  private chipSig = '\u0000'
  private chipPics = new Map<string, PageImage>()
  /** A chip was pressed: select its picture. */
  onChip: ((im: PageImage) => void) | null = null
  /** Told how many anchors the document has whenever they are drawn (none: nothing for "Vis ankre" to show). */
  onAnchors: ((n: number) => void) | null = null
  private layerVersion = -1
  private sizesSeen = 0

  constructor(
    public doc: Doc,
    readonly docEl: HTMLElement,
    readonly pagesEl: HTMLElement,
    readonly flow: HTMLElement,
  ) {
    const ownerDoc = docEl.ownerDocument
    this.layer = ownerDoc.createElement('div')
    this.layer.className = 'page-images'
    docEl.insertBefore(this.layer, flow)
    this.front = ownerDoc.createElement('div')
    this.front.className = 'page-images front'
    this.chips = ownerDoc.createElement('div')
    this.chips.className = 'anchor-layer'
    this.chips.setAttribute('aria-hidden', 'true')
    flow.after(this.front, this.chips)
    // No box of its own: the note paragraphs keep the flow as their
    // containing block, as list wrappers do.
    this.notesEl = ownerDoc.createElement('div')
    this.notesEl.className = 'notes'
  }

  private get ownerDoc(): Document {
    return this.docEl.ownerDocument
  }

  /** A picture, placed on its page. */
  private imageEl(im: PageImage, page: number, boxNums?: Map<string, number>): HTMLElement | null {
    const geo = this.doc.geo
    if (im.bx) {
      const el = boxEl(
        im,
        geo.px,
        0,
        geo.pageTop(page),
        im.bx.pic ? this.doc.imageUrl(im.href) : null,
        this.ownerDoc,
      )
      if (!el) return null
      // A box with text is a group a screen reader reads in turn, in reading
      // order; a shape without text is a picture; what is not drawn says so.
      if (im.bx.l || im.in?.length) {
        el.setAttribute('role', 'group')
        const n = boxNums ? (boxNums.get(`${im.p}.${im.o}`) ?? 0) : this.doc.boxNumber(im)
        el.setAttribute(
          'aria-label',
          im.bx.pic ? 'Picture with caption' : n ? `Text box ${n}` : 'Text box',
        )
      } else {
        el.setAttribute('role', 'img')
        el.setAttribute(
          'aria-label',
          im.bx.k === 'ph' ? 'Content that cannot be displayed' : 'Drawing',
        )
      }
      return el
    }
    const src = this.doc.imageUrl(im.href)
    if (!src) return null
    const el = this.ownerDoc.createElement('img')
    el.src = src
    // A picture in the text with no alternative text says so, so a screen
    // reader doesn't pass over it as if it were decoration.
    el.alt = im.alt || (im.p >= 0 ? NO_ALT : '')
    el.draggable = false
    if (im.f) el.classList.add('front')
    if (im.st) el.dataset.picStyle = im.st
    el.style.cssText = imageStyle(im, geo.px, 0, geo.pageTop(page))
    return el
  }

  /** The chips of the pictures that have one: "Figur N" in the order of the text, at their anchors. */
  private drawChips(): void {
    const all: PageImage[] = []
    for (const ims of this.doc.images) {
      for (const im of ims) if (im.c && im.p >= 0) all.push(im)
    }
    // No picture has a chip (most documents): nothing to draw, and nothing to take away unless there was one.
    if (all.length === 0) {
      if (this.chipSig !== '') {
        this.chipSig = ''
        this.chipPics.clear()
        this.chips.replaceChildren()
        // The last chip went: "Vis ankre" has nothing left to show.
        this.onAnchors?.(0)
      }
      return
    }
    const geo = this.doc.geo
    const boxNums = this.doc.boxNumbers()
    this.chipPics.clear()
    all.sort((a, b) => a.p - b.p || a.t - b.t)
    const seen = new Set<string>()
    const entries: { key: string; text: string; title: string; left: string; top: string }[] = []
    const sig: string[] = []
    let n = 0
    for (const im of all) {
      const key = `${im.p}.${im.o}`
      if (seen.has(key)) continue
      seen.add(key)
      const box = !!im.bx?.l
      if (!box) n++
      const c = this.doc.locate(im.p, im.t)
      if (c.length < 5) continue
      const [page, , x, y] = c as unknown as number[]
      const text = box ? `Text box ${boxNums.get(key) ?? 0}` : `Figure ${n}`
      const title = box
        ? 'Anchor for a text box'
        : im.alt
          ? `Anchor: ${im.alt}`
          : 'Anchor for a picture'
      const left = `${(x as number) * geo.px}px`
      const top = `${geo.pageTop(page as number) + (y as number) * geo.px}px`
      this.chipPics.set(key, im)
      sig.push(`${key}|${text}|${title}|${left}|${top}`)
      entries.push({ key, text, title, left, top })
    }
    // Typing moves no chip most of the time: build DOM only when the signature changes.
    const joined = sig.join('\n')
    if (joined === this.chipSig) return
    this.chipSig = joined
    const ownerDoc = this.ownerDoc
    const out = entries.map((e) => {
      const el = ownerDoc.createElement('span')
      el.className = 'anchor-chip'
      el.textContent = e.text
      el.title = e.title
      el.style.left = e.left
      el.style.top = e.top
      el.addEventListener('pointerdown', (ev) => {
        ev.preventDefault()
        ev.stopPropagation()
        const pic = this.chipPics.get(e.key)
        if (pic) this.onChip?.(pic)
      })
      return el
    })
    this.chips.replaceChildren(...out)
    this.onAnchors?.(out.length)
  }

  /**
   * A page's header, footer, and footnote rule/labels inside its paper layer.
   */
  private drawFurniture(page: HTMLElement, i: number): void {
    this.furnitureQueue.delete(i)
    page.querySelector(':scope > .furniture')?.remove()
    const f = this.doc.furniture[i]
    const n = this.doc.notes[i]
    const labels = n?.lines.filter((l) => l.p < 0) ?? []
    const hasNotes = labels.length > 0 || !!n?.rule
    if ((!f || (!f.lines.length && !f.images.length)) && !hasNotes) return
    const ownerDoc = this.ownerDoc
    const geo = this.doc.geo
    const host = ownerDoc.createElement('div')
    host.className = 'furniture'
    if (n?.rule) {
      const rule = ownerDoc.createElement('div')
      rule.className = 'note-rule'
      rule.style.cssText = `left:${n.rule.x * geo.px}px;top:${n.rule.y * geo.px}px;width:${n.rule.w * geo.px}px;height:${Math.max(n.rule.h * geo.px, 1)}px`
      host.append(rule)
    }
    for (const l of labels) {
      for (const r of l.runs) {
        const span = geo.createRunSpan(ownerDoc, 'r note-label', l, r, r[2], 0)
        if (r[14] && !r[10]) span.style.setProperty('--dot', 'var(--sk-doc-ink)')
        host.append(span)
      }
    }
    for (const im of f?.images ?? []) {
      const src = this.doc.imageUrl(im.href)
      if (!src) continue
      const el = ownerDoc.createElement('img')
      el.src = src
      el.alt = ''
      el.draggable = false
      if (im.st) el.dataset.picStyle = im.st
      el.style.cssText = imageStyle(im, geo.px)
      host.append(el)
    }
    for (const l of f?.lines ?? []) {
      for (const r of l.runs) host.append(geo.createRunSpan(ownerDoc, 'r', l, r, r[2], 0))
    }
    page.append(host)
  }

  private drawLayer(): void {
    this.layerVersion = this.doc.pageImages
    const boxNums = this.doc.boxNumbers()
    const out: HTMLElement[] = []
    this.doc.images.forEach((ims, page) => {
      for (const im of ims) {
        if (im.a !== 'page' || im.f) continue
        const el = this.imageEl(im, page, boxNums)
        if (el) out.push(el)
      }
    })
    this.layer.replaceChildren(...out)
    const over: HTMLElement[] = []
    this.doc.images.forEach((ims, page) => {
      for (const im of ims) {
        if (im.a !== 'page' || !im.f) continue
        const el = this.imageEl(im, page, boxNums)
        if (el) over.push(el)
      }
    })
    this.front.replaceChildren(...over)
  }

  /** Draw everything (a new document, or a new scale). */
  build(): void {
    this.queue.clear()
    this.cellQueue.clear()
    this.furnitureQueue.clear()
    this.doc.cellsDirty.clear()
    this.doc.furnitureDirty.clear()
    this.sizesSeen = this.doc.sizesVersion
    this.doc.geo.drawPages(this.pagesEl, this.doc.pages.length)
    for (let i = 0; i < this.doc.pages.length; i++) {
      this.drawCells(i)
      const page = this.pagesEl.children[i] as HTMLElement | undefined
      if (page) this.drawFurniture(page, i)
    }
    this.reconcile()
    for (const id of this.paraEls.keys()) this.renderPara(id)
    this.drawLayer()
    this.drawChips()
  }

  /** Start over with another document. */
  reset(doc: Doc): void {
    this.doc = doc
    this.paraEls.clear()
    this.tableEls.clear()
    this.listEls.clear()
    this.noteEls.clear()
    this.queue.clear()
    this.cellQueue.clear()
    this.furnitureQueue.clear()
    // Not '' (no chips): the new document's first draw must report its anchors, none included.
    this.chipSig = '\u0000'
    this.flow.replaceChildren()
    this.build()
  }

  private makePara(p: ParaInfo): HTMLElement {
    const el = this.ownerDoc.createElement(p.h ? `h${Math.min(p.h, 6)}` : 'p')
    el.dataset.id = p.id
    if (p.locked) el.dataset.locked = ''
    if (p.hidden) el.hidden = true
    this.paraEls.set(p.id, el)
    return el
  }

  private makeNotePara(n: NotePara): HTMLElement {
    const el = this.ownerDoc.createElement('p')
    el.dataset.id = n.id
    el.dataset.note = ''
    if (n.locked) el.dataset.locked = ''
    this.paraEls.set(n.id, el)
    return el
  }

  /**
   * The notes, after the body: one group per note, named by its kind and
   * number ("Fodnote 2"), holding its paragraphs.
   */
  private notesBlock(): HTMLElement | null {
    const notes: NotePara[][] = []
    let key = ''
    for (const n of this.doc.noteParas) {
      const k = `${n.note[0]}.${n.note[1]}`
      if (k !== key || !notes.length) notes.push([])
      key = k
      notes[notes.length - 1]?.push(n)
    }
    const groups: HTMLElement[] = []
    const seen = new Set<string>()
    for (const paras of notes) {
      const first = paras[0] as NotePara
      let g = this.noteEls.get(first.id)
      if (!g) {
        g = this.ownerDoc.createElement('div')
        g.setAttribute('role', 'note')
        this.noteEls.set(first.id, g)
      }
      const label = `${first.endnote ? 'Endnote' : 'Footnote'} ${first.label}`.trim()
      if (g.getAttribute('aria-label') !== label) g.setAttribute('aria-label', label)
      place(
        g,
        paras.map((n) => this.paraEls.get(n.id) ?? this.makeNotePara(n)),
      )
      groups.push(g)
      seen.add(first.id)
    }
    for (const id of [...this.noteEls.keys()]) if (!seen.has(id)) this.noteEls.delete(id)
    if (!groups.length) return null
    place(this.notesEl, groups)
    return this.notesEl
  }

  private tableEl(b: Extract<BlockInfo, { t: 'table' }>): HTMLElement {
    const ids = b.rows
      .map((r) => r.map((c) => c.paras.map((p) => p.id).join(',')).join('|'))
      .join('/')
    const old = this.tableEls.get(b.id)
    if (old && old.ids === ids) return old.el
    const t = this.ownerDoc.createElement('table')
    for (const row of b.rows) {
      const tr = t.insertRow()
      for (const c of row) {
        const td = tr.insertCell()
        if (c.span > 1) td.colSpan = c.span
        for (const p of c.paras) td.append(this.paraEls.get(p.id) ?? this.makePara(p))
      }
    }
    this.tableEls.set(b.id, { el: t, ids })
    return t
  }

  /** Bring the block elements in line with the document's structure. */
  reconcile(): void {
    const live = new Set([...this.doc.paras, ...this.doc.noteParas].map((p) => p.id))
    for (const id of [...this.paraEls.keys()]) {
      if (!live.has(id)) {
        this.paraEls.get(id)?.remove()
        this.paraEls.delete(id)
      }
    }
    for (const p of this.doc.paras) {
      const el = this.paraEls.get(p.id)
      if (el && el.tagName !== (p.h ? `H${Math.min(p.h, 6)}` : 'P')) {
        el.replaceWith(this.makePara(p))
      }
    }
    const want: Element[] = []
    let run: HTMLElement[] = []
    const flush = () => {
      if (!run.length) return
      want.push(this.listEl(run))
      run = []
    }
    for (const b of this.doc.structure) {
      if (b.t === 'p') {
        const el = this.paraEls.get(b.id) ?? this.makePara(b)
        if (b.label && !b.h) {
          this.markItem(el)
          run.push(el)
          continue
        }
        el.removeAttribute('role')
        flush()
        want.push(el)
      } else {
        flush()
        want.push(this.tableEl(b))
      }
    }
    flush()
    const wanted = new Set<Element>(want)
    for (const [id, el] of [...this.listEls]) {
      if (!wanted.has(el)) this.listEls.delete(id)
    }
    const notes = this.notesBlock()
    if (notes) want.push(notes)
    place(this.flow, want)
  }

  private markItem(el: HTMLElement): void {
    el.setAttribute('role', 'listitem')
  }

  private listEl(items: HTMLElement[]): HTMLElement {
    const key = items[0]?.dataset.id ?? ''
    let w = this.listEls.get(key)
    if (!w) {
      w = this.ownerDoc.createElement('div')
      w.setAttribute('role', 'list')
      this.listEls.set(key, w)
    }
    place(w, items)
    return w
  }

  private misplaced(id: string): boolean {
    const el = this.paraEls.get(id)
    const flat = this.doc.flatOf.get(id)
    const p = flat === undefined ? undefined : this.doc.paras[flat]
    if (!el || !p || el.closest('td')) return false
    return (!!p.label && !p.h) !== (el.getAttribute('role') === 'listitem')
  }

  renderPara(id: string): void {
    const el = this.paraEls.get(id)
    if (!el) return
    const ownerDoc = this.ownerDoc
    const geo = this.doc.geo
    const flat = this.doc.flatOf.get(id)
    const info = flat === undefined ? undefined : this.doc.paras[flat]
    const out: HTMLElement[] = []
    const inline: [PageImage, number][] = []
    for (const [im, page] of this.doc.imagesOf(id)) {
      if (im.a === 'char') {
        inline.push([im, page])
        continue
      }
      const imgEl = this.imageEl(im, page)
      if (imgEl) out.push(imgEl)
    }
    this.doc.linesOf(id).forEach(([l, page], i) => {
      const y0 = geo.pageTop(page)
      if (i === 0 && info?.label) {
        const lab = ownerDoc.createElement('span')
        lab.className = 'lbl'
        lab.textContent = `${info.label} `
        if (/^[\p{P}\p{S}\s]+$/u.test(info.label)) lab.setAttribute('aria-hidden', 'true')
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
        const box = geo.runBox(page, l, [...r0.slice(0, 13), 0] as unknown as Run)
        Object.assign(lab.style, {
          left: `${box.x - 28 * geo.px}px`,
          top: `${box.y}px`,
          width: `${22 * geo.px}px`,
          font: geo.font(r0),
        })
        out.push(lab)
      }
      const here: [number, HTMLElement][] = []
      for (const [im, p] of inline) {
        if (p !== page || Math.abs(im.y + im.h - l.b) > 0.01) continue
        const imgEl = this.imageEl(im, page)
        if (imgEl) here.push([im.x, imgEl])
      }
      here.sort((a, b) => a[0] - b[0])
      for (const r of l.runs) {
        const span = geo.createRunSpan(ownerDoc, 'r', l, r, r[2], y0)
        span.dataset.s = `${r[3]}`
        if (r[14] && !r[10]) span.style.setProperty('--dot', 'var(--sk-doc-ink)')
        while (here.length && (here[0] as [number, HTMLElement])[0] <= r[0] + 0.01) {
          out.push((here.shift() as [number, HTMLElement])[1])
        }
        out.push(span)
      }
      for (const [, imgEl] of here) out.push(imgEl)
      const last = l.runs[l.runs.length - 1]
      if (l.hy && last) {
        const hy = ownerDoc.createElement('span')
        hy.className = 'hy'
        hy.setAttribute('aria-hidden', 'true')
        hy.textContent = '-'
        const { y } = geo.runBox(page, l, last)
        hy.style.cssText = `left:${(last[0] + last[1]) * geo.px}px;top:${y}px;font:${geo.font(last)}${last[10] ? `;color:${last[10]}` : ''}`
        out.push(hy)
      }
    })
    el.replaceChildren(...out)
    this.queue.delete(id)
  }

  /** Pages (indices) currently on screen, plus one either side. */
  visiblePages(): [number, number] {
    const s = this.docEl.parentElement
    const geo = this.doc.geo
    if (!s) return [0, Math.max(0, this.doc.pages.length - 1)]
    const top = s.scrollTop - this.docEl.offsetTop
    const a = Math.max(0, geo.pageAt(top) - 1)
    const b = geo.pageAt(top + (s.clientHeight || window.innerHeight)) + 1
    return [a, b]
  }

  /** Redraw touched paragraphs: those in view now, the rest when idle. */
  update(touched: Set<string>, pageCountChanged: boolean): void {
    if (pageCountChanged || this.sizesSeen !== this.doc.sizesVersion) {
      this.sizesSeen = this.doc.sizesVersion
      this.doc.geo.drawPages(this.pagesEl, this.doc.pages.length)
    }
    if (this.layerVersion !== this.doc.pageImages) this.drawLayer()
    const [a, b] = this.visiblePages()
    for (const i of this.doc.cellsDirty) {
      if (i >= a && i <= b) this.drawCells(i)
      else this.cellQueue.add(i)
    }
    this.doc.cellsDirty.clear()
    for (const i of this.doc.furnitureDirty) {
      if (i >= a && i <= b) {
        const page = this.pagesEl.children[i] as HTMLElement | undefined
        if (page) this.drawFurniture(page, i)
      } else {
        this.furnitureQueue.add(i)
      }
    }
    this.doc.furnitureDirty.clear()
    this.drawChips()
    for (const id of touched) {
      if (this.misplaced(id)) {
        this.reconcile()
        break
      }
    }
    for (const id of touched) {
      const pages = this.doc.pagesOf(id)
      const inView = !pages || pages.size === 0 || [...pages].some((p) => p >= a && p <= b)
      if (inView) this.renderPara(id)
      else this.queue.add(id)
    }
    if ((this.queue.size || this.cellQueue.size || this.furnitureQueue.size) && !this.cancelIdle) {
      this.scheduleIdle()
    }
  }

  /** Draw page `i`'s table cells (shading and borders) in the paper layer. */
  drawCells(i: number): void {
    this.cellQueue.delete(i)
    const page = this.pagesEl.children[i] as HTMLElement | undefined
    if (!page) return
    const cells = [...(this.doc.cells[i] ?? []), ...(this.doc.furniture[i]?.cells ?? [])]
    let svg = page.querySelector('svg.cells')
    if (!cells.length) {
      svg?.remove()
      return
    }
    if (!svg) {
      svg = this.ownerDoc.createElementNS('http://www.w3.org/2000/svg', 'svg')
      svg.setAttribute('class', 'cells')
      page.prepend(svg)
    }
    svg.innerHTML = this.doc.geo.cellsSvg(cells)
  }

  /** Stop drawing in idle time (the editor is destroyed). */
  dispose(): void {
    this.disposed = true
    this.cancelIdle?.()
    this.cancelIdle = null
  }

  private scheduleIdle(): void {
    if (this.disposed || this.cancelIdle) return
    this.cancelIdle = scheduleIdleWork((deadline) => {
      this.cancelIdle = null
      if (this.disposed) return
      const until = performance.now() + 8
      const out = () => (deadline ? deadline.timeRemaining() < 1 : performance.now() > until)
      for (const i of this.cellQueue) {
        this.drawCells(i)
        if (out()) break
      }
      if (!out()) {
        for (const i of this.furnitureQueue) {
          const page = this.pagesEl.children[i] as HTMLElement | undefined
          if (page) this.drawFurniture(page, i)
          else this.furnitureQueue.delete(i)
          if (out()) break
        }
      }
      if (!out()) {
        for (const id of this.queue) {
          this.renderPara(id)
          if (out()) break
        }
      }
      if (this.queue.size || this.cellQueue.size || this.furnitureQueue.size) this.scheduleIdle()
    })
  }

  /** Document point (CSS px from the doc's top-left) → page and point in pt. */
  toPage(xDoc: number, yDoc: number): { page: number; x: number; y: number } {
    const geo = this.doc.geo
    const page = Math.max(0, Math.min(this.doc.pages.length - 1, geo.pageAt(yDoc)))
    return { page, x: xDoc / geo.px, y: (yDoc - geo.pageTop(page)) / geo.px }
  }
}

/** Make `parent`'s children exactly `want`, in order, moving as little as possible. */
function place(parent: HTMLElement, want: Element[]): void {
  const keep = new Set(want)
  for (const el of [...parent.children]) if (!keep.has(el)) el.remove()
  let cur = parent.firstElementChild as Element | null
  for (const el of want) {
    if (cur === el) {
      cur = cur.nextElementSibling
      continue
    }
    parent.insertBefore(el, cur)
  }
}
