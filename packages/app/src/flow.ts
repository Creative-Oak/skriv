// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The document's DOM, from Spike 2's view B (`prototypes/view/web/src/b/flow.ts`):
// semantic blocks (<h1>–<h6>, <p>, <table>) in reading order, each
// paragraph's text in absolutely positioned runs placed by the engine. The
// paper lives in a separate, aria-hidden layer, so a screen reader reads
// paragraphs continuously across pages. Footnotes and endnotes follow the
// body, one `role="note"` group per note: their paragraphs are text like the
// body's (the caret goes in them), drawn where the engine put them in the
// note area.
//
// Two-phase updates: paragraphs on the pages in view are redrawn at once;
// the rest (pages pushed down by an edit) are queued and redrawn in idle
// time.

import type { BlockInfo, Doc, NotePara, PageImage, ParaInfo, Run } from './core'
import { cellsSvg, drawPages, font, PX, pageAt, pageTop, runBox, runLook, runPos } from './geometry'
import { boxEl, imageStyle } from './picbox'

/** What a picture without alternative text is announced as. */
export const NO_ALT = 'Billede uden alternativ tekst'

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
  private idle = 0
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
    this.layer = document.createElement('div')
    this.layer.className = 'page-images'
    docEl.insertBefore(this.layer, flow)
    this.front = document.createElement('div')
    this.front.className = 'page-images front'
    this.chips = document.createElement('div')
    this.chips.className = 'anchor-layer'
    this.chips.setAttribute('aria-hidden', 'true')
    flow.after(this.front, this.chips)
    // No box of its own: the note paragraphs keep the flow as their
    // containing block, as list wrappers do.
    this.notesEl = document.createElement('div')
    this.notesEl.className = 'notes'
  }

  /** A picture, placed on its page. */
  private imageEl(im: PageImage, page: number): HTMLElement | null {
    if (im.bx) {
      const el = boxEl(im, PX, 0, pageTop(page), im.bx.pic ? this.doc.imageUrl(im.href) : null)
      if (!el) return null
      // A box with text is a group a screen reader reads in turn, in reading
      // order; a shape without text is a picture; what is not drawn says so.
      if (im.bx.l || im.in?.length) {
        el.setAttribute('role', 'group')
        const n = this.doc.boxNumber(im)
        el.setAttribute(
          'aria-label',
          im.bx.pic ? 'Billede med billedtekst' : n ? `Tekstboks ${n}` : 'Tekstboks',
        )
      } else {
        el.setAttribute('role', 'img')
        el.setAttribute('aria-label', im.bx.k === 'ph' ? 'Indhold, der ikke kan vises' : 'Tegning')
      }
      return el
    }
    const src = this.doc.imageUrl(im.href)
    if (!src) return null
    const el = document.createElement('img')
    el.src = src
    // A picture in the text with no alternative text says so, so a screen
    // reader doesn't pass over it as if it were decoration.
    el.alt = im.alt || (im.p >= 0 ? NO_ALT : '')
    el.draggable = false
    if (im.f) el.classList.add('front')
    el.style.cssText = imageStyle(im, PX, 0, pageTop(page))
    return el
  }

  /** The chips of the pictures that have one: "Figur N" in the order of the text, at their anchors. */
  private drawChips(): void {
    const all: [PageImage, number][] = []
    this.doc.images.forEach((ims, page) => {
      for (const im of ims) if (im.c && im.p >= 0) all.push([im, page])
    })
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
    const out: HTMLElement[] = []
    const sig: string[] = []
    this.chipPics.clear()
    let n = 0
    // One chip per picture, in document order (a picture fixed to another page shows on its anchor's).
    all.sort((a, b) => a[0].p - b[0].p || a[0].t - b[0].t)
    const seen = new Set<string>()
    for (const [im] of all) {
      const key = `${im.p}.${im.o}`
      if (seen.has(key)) continue
      seen.add(key)
      const box = !!im.bx?.l
      if (!box) n++
      const c = this.doc.locate(im.p, im.t)
      if (c.length < 5) continue
      const [page, , x, y] = c as unknown as number[]
      const el = document.createElement('span')
      el.className = 'anchor-chip'
      el.textContent = box ? `Tekstboks ${this.doc.boxNumber(im)}` : `Figur ${n}`
      el.title = box
        ? 'Ankeret til en tekstboks'
        : im.alt
          ? `Anker: ${im.alt}`
          : 'Ankeret til et billede'
      el.style.left = `${(x as number) * PX}px`
      el.style.top = `${pageTop(page as number) + (y as number) * PX}px`
      // The picture is looked up when pressed: the chip may outlive the read that made it.
      this.chipPics.set(key, im)
      el.addEventListener('pointerdown', (e) => {
        e.preventDefault()
        e.stopPropagation()
        const pic = this.chipPics.get(key)
        if (pic) this.onChip?.(pic)
      })
      sig.push(`${key}|${el.textContent}|${el.title}|${el.style.left}|${el.style.top}`)
      out.push(el)
    }
    // Typing moves no chip most of the time: the DOM is only touched when one changed.
    const joined = sig.join('\n')
    if (joined === this.chipSig) return
    this.chipSig = joined
    this.chips.replaceChildren(...out)
    this.onAnchors?.(out.length)
  }

  /**
   * A page's header and footer, inside its paper (the paper layer is hidden
   * from assistive technology: repeated furniture is decoration, not part
   * of the reading order; the body is). Not editable: a click on it puts the
   * caret in the nearest body text.
   */
  private drawFurniture(page: HTMLElement, i: number): void {
    page.querySelector(':scope > .furniture')?.remove()
    const f = this.doc.furniture[i]
    const n = this.doc.notes[i]
    // The notes' text is in the flow; the paper has their rule and numbers.
    const labels = n?.lines.filter((l) => l.p < 0) ?? []
    const hasNotes = labels.length > 0 || !!n?.rule
    if ((!f || (!f.lines.length && !f.images.length)) && !hasNotes) return
    const host = document.createElement('div')
    host.className = 'furniture'
    // Footnotes (or endnotes): the rule and the notes' lines, drawn as the
    // header and footer are, in the paper layer.
    if (n?.rule) {
      const rule = document.createElement('div')
      rule.className = 'note-rule'
      rule.style.cssText = `left:${n.rule.x * PX}px;top:${n.rule.y * PX}px;width:${n.rule.w * PX}px;height:${Math.max(n.rule.h * PX, 1)}px`
      host.append(rule)
    }
    for (const l of labels) {
      for (const r of l.runs) {
        const span = document.createElement('span')
        span.className = 'r note-label'
        span.textContent = r[2]
        const { x, y } = runPos(l, r)
        const ws = r[8] ? `;word-spacing:${r[8] * PX}px` : ''
        span.style.cssText = `left:${x}px;top:${y}px;font:${font(r)}${ws}${runLook(r)}`
        if (r[14]) {
          span.classList.add('leader')
          span.dataset.leader = r[14]
          span.style.cssText += `;width:${r[1] * PX}px;--dot:${r[10] ?? 'var(--sk-doc-ink)'}`
        }
        host.append(span)
      }
    }
    for (const im of f?.images ?? []) {
      const src = this.doc.imageUrl(im.href)
      if (!src) continue
      const el = document.createElement('img')
      el.src = src
      el.alt = ''
      el.draggable = false
      el.style.cssText = imageStyle(im, PX)
      host.append(el)
    }
    for (const l of f?.lines ?? []) {
      for (const r of l.runs) {
        const span = document.createElement('span')
        span.className = 'r'
        span.textContent = r[2]
        const { x, y } = runPos(l, r)
        const ws = r[8] ? `;word-spacing:${r[8] * PX}px` : ''
        span.style.cssText = `left:${x}px;top:${y}px;font:${font(r)}${ws}${runLook(r)}`
        host.append(span)
      }
    }
    page.append(host)
  }

  private drawLayer(): void {
    this.layerVersion = this.doc.pageImages
    const out: HTMLElement[] = []
    this.doc.images.forEach((ims, page) => {
      for (const im of ims) {
        if (im.a !== 'page' || im.f) continue
        const el = this.imageEl(im, page)
        if (el) out.push(el)
      }
    })
    this.layer.replaceChildren(...out)
    const over: HTMLElement[] = []
    this.doc.images.forEach((ims, page) => {
      for (const im of ims) {
        if (im.a !== 'page' || !im.f) continue
        const el = this.imageEl(im, page)
        if (el) over.push(el)
      }
    })
    this.front.replaceChildren(...over)
  }

  /** Draw everything (a new document, or a new scale). */
  build(): void {
    this.queue.clear()
    this.cellQueue.clear()
    this.doc.cellsDirty.clear()
    this.sizesSeen = this.doc.sizesVersion
    drawPages(this.pagesEl, this.doc.pages.length)
    for (let i = 0; i < this.doc.pages.length; i++) this.drawCells(i)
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
    // Not '' (no chips): the new document's first draw must report its anchors, none included.
    this.chipSig = '\u0000'
    this.flow.replaceChildren()
    this.build()
  }

  private makePara(p: ParaInfo): HTMLElement {
    const el = document.createElement(p.h ? `h${Math.min(p.h, 6)}` : 'p')
    el.dataset.id = p.id
    if (p.locked) el.dataset.locked = ''
    // Hidden text takes no room and has no lines: keep it out of the
    // accessibility tree too.
    if (p.hidden) el.hidden = true
    this.paraEls.set(p.id, el)
    return el
  }

  private makeNotePara(n: NotePara): HTMLElement {
    const el = document.createElement('p')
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
    // The note paragraphs come in flat order, each note's together.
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
        g = document.createElement('div')
        g.setAttribute('role', 'note')
        this.noteEls.set(first.id, g)
      }
      const label = `${first.endnote ? 'Slutnote' : 'Fodnote'} ${first.label}`.trim()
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
    const t = document.createElement('table')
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
    // A paragraph that became a heading, or stopped being one, needs a new element.
    for (const p of this.doc.paras) {
      const el = this.paraEls.get(p.id)
      if (el && el.tagName !== (p.h ? `H${Math.min(p.h, 6)}` : 'P')) {
        el.replaceWith(this.makePara(p))
      }
    }
    // Consecutive list items go into one `role="list"` wrapper, so a screen
    // reader announces a list (and its length) and not loose paragraphs. The
    // wrapper has no box of its own: the paragraphs keep the flow as their
    // containing block.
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
    // A set: a long list-heavy document has a wrapper per run, and `includes` made this quadratic.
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

  /** The wrapper for a run of list items: the one the run's first item had, if any. */
  private listEl(items: HTMLElement[]): HTMLElement {
    const key = items[0]?.dataset.id ?? ''
    let w = this.listEls.get(key)
    if (!w) {
      w = document.createElement('div')
      w.setAttribute('role', 'list')
      this.listEls.set(key, w)
    }
    place(w, items)
    return w
  }

  /** Whether a paragraph's element sits where its list-ness says (after an edit that did not restructure). */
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
    const flat = this.doc.flatOf.get(id)
    const info = flat === undefined ? undefined : this.doc.paras[flat]
    const out: HTMLElement[] = []
    // Pictures at the paragraph come first, in reading order; those in a
    // line go with its text, by position.
    const inline: [PageImage, number][] = []
    for (const [im, page] of this.doc.imagesOf(id)) {
      if (im.a === 'char') {
        inline.push([im, page])
        continue
      }
      const el = this.imageEl(im, page)
      if (el) out.push(el)
    }
    this.doc.linesOf(id).forEach(([l, page], i) => {
      if (i === 0 && info?.label) {
        const lab = document.createElement('span')
        lab.className = 'lbl'
        lab.textContent = `${info.label} `
        // A bullet is what `role="listitem"` already says; a number or a
        // letter is read, before the item's text.
        if (/^[\p{P}\p{S}\s]+$/u.test(info.label)) lab.setAttribute('aria-hidden', 'true')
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
          false,
          null,
          false,
          null,
          0,
        ]
        const box = runBox(page, l, [...r0.slice(0, 13), 0] as unknown as Run)
        Object.assign(lab.style, {
          left: `${box.x - 28 * PX}px`,
          top: `${box.y}px`,
          width: `${22 * PX}px`,
          font: font(r0),
        })
        out.push(lab)
      }
      // Pictures in this line stand on its baseline.
      const here: [number, HTMLElement][] = []
      for (const [im, p] of inline) {
        if (p !== page || Math.abs(im.y + im.h - l.b) > 0.01) continue
        const el = this.imageEl(im, page)
        if (el) here.push([im.x, el])
      }
      here.sort((a, b) => a[0] - b[0])
      for (const r of l.runs) {
        const span = document.createElement('span')
        span.className = 'r'
        span.dataset.s = `${r[3]}`
        span.textContent = r[2]
        const { x, y } = runBox(page, l, r)
        const ws = r[8] ? `;word-spacing:${r[8] * PX}px` : ''
        span.style.cssText = `left:${x}px;top:${y}px;font:${font(r)}${ws}${runLook(r)}`
        // Keep reading order across the line: pictures before the run they precede.
        while (here.length && (here[0] as [number, HTMLElement])[0] <= r[0] + 0.01) {
          out.push((here.shift() as [number, HTMLElement])[1])
        }
        out.push(span)
      }
      for (const [, el] of here) out.push(el)
      const last = l.runs[l.runs.length - 1]
      if (l.hy && last) {
        const hy = document.createElement('span')
        hy.className = 'hy'
        hy.setAttribute('aria-hidden', 'true')
        hy.textContent = '-'
        const { y } = runBox(page, l, last)
        hy.style.cssText = `left:${(last[0] + last[1]) * PX}px;top:${y}px;font:${font(last)}${last[10] ? `;color:${last[10]}` : ''}`
        out.push(hy)
      }
    })
    el.replaceChildren(...out)
    this.queue.delete(id)
  }

  /** Pages (indices) currently on screen, plus one either side. */
  visiblePages(): [number, number] {
    // The scroller is what shows the pages (not the window: an embedded editor is somewhere in a page).
    const s = this.docEl.parentElement
    const top = (s ? s.getBoundingClientRect().top : 0) - this.docEl.getBoundingClientRect().top
    const a = Math.max(0, pageAt(top) - 1)
    const b = pageAt(top + (s?.clientHeight || window.innerHeight)) + 1
    return [a, b]
  }

  /** Redraw touched paragraphs: those in view now, the rest when idle. */
  update(touched: Set<string>, pageCountChanged: boolean): void {
    if (pageCountChanged || this.sizesSeen !== this.doc.sizesVersion) {
      this.sizesSeen = this.doc.sizesVersion
      drawPages(this.pagesEl, this.doc.pages.length)
    }
    if (this.layerVersion !== this.doc.pageImages) this.drawLayer()
    const [a, b] = this.visiblePages()
    // Table cells: pages in view now, the rest when idle.
    for (const i of this.doc.cellsDirty) {
      if (i >= a && i <= b) this.drawCells(i)
      else this.cellQueue.add(i)
    }
    this.doc.cellsDirty.clear()
    this.drawChips()
    // A paragraph that joined or left a list without a restructuring edit.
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
    if ((this.queue.size || this.cellQueue.size) && !this.idle) this.scheduleIdle()
  }

  /** Draw page `i`'s table cells (shading and borders) in the paper layer. */
  drawCells(i: number): void {
    this.cellQueue.delete(i)
    const page = this.pagesEl.children[i] as HTMLElement | undefined
    if (!page) return
    this.drawFurniture(page, i)
    const cells = [...(this.doc.cells[i] ?? []), ...(this.doc.furniture[i]?.cells ?? [])]
    let svg = page.querySelector('svg.cells')
    if (!cells.length) {
      svg?.remove()
      return
    }
    if (!svg) {
      svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
      svg.setAttribute('class', 'cells')
      page.prepend(svg)
    }
    svg.innerHTML = cellsSvg(cells)
  }

  /** Stop drawing in idle time (the editor is destroyed). */
  dispose(): void {
    this.disposed = true
    if (this.idle) {
      if ('cancelIdleCallback' in window) cancelIdleCallback(this.idle)
      clearTimeout(this.idle)
    }
    this.idle = 0
  }

  private scheduleIdle(): void {
    if (this.disposed) return
    const run = (deadline?: IdleDeadline) => {
      this.idle = 0
      if (this.disposed) return
      const until = performance.now() + 8
      const out = () => (deadline ? deadline.timeRemaining() < 1 : performance.now() > until)
      for (const i of this.cellQueue) {
        this.drawCells(i)
        if (out()) break
      }
      for (const id of this.queue) {
        this.renderPara(id)
        if (out()) break
      }
      if (this.queue.size || this.cellQueue.size) this.scheduleIdle()
    }
    this.idle =
      'requestIdleCallback' in window
        ? requestIdleCallback(run, { timeout: 200 })
        : (setTimeout(run, 16) as unknown as number)
  }

  /** Document point (CSS px from the doc's top-left) → page and point in pt. */
  toPage(xDoc: number, yDoc: number): { page: number; x: number; y: number } {
    const page = Math.max(0, Math.min(this.doc.pages.length - 1, pageAt(yDoc)))
    return { page, x: xDoc / PX, y: (yDoc - pageTop(page)) / PX }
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
