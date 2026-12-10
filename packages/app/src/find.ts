// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Find and replace ("Søg og erstat"): a bar docked at the top of the
// document area (Ctrl/Cmd+F, Ctrl+H for the replace row), every match drawn
// in the paper layer of the overlay, the current match selected and scrolled
// into view. Texts, furniture texts, and reading-order rank are cached per
// document revision, and scroll redraws coalesce via `scope.frame()`.

import type { Announce } from './a11y'
import type { Doc, FurnitureText, Pos } from './core'
import type { Editing } from './editing'
import type { Scope } from './scope'
import { expand, type Found, find as findIn, type Match, type Template, template } from './search'
import { matches as matchesShortcut } from './shortcuts'

const DEBOUNCE_MS = 90
const EDIT_DEBOUNCE_MS = 150
/** A selection this short (and in one paragraph) becomes the search text when the bar opens. */
const PREFILL_MAX = 200

const num = new Intl.NumberFormat('da')
const plural = (n: number, one: string, many: string) => `${num.format(n)} ${n === 1 ? one : many}`

/** A match in a header or footer paragraph, on one page. */
interface HfHit {
  page: number
  id: string
  a: number
  b: number
}

export interface FindHost {
  scope: Scope
  announce: Announce
  /** Search only: no replace row, no replacing (a read-only document). */
  readOnly?: boolean
  overlay: HTMLElement
  scroller: HTMLElement
  docEl: HTMLElement
  /** Whether the core has trapped/disposed. */
  isDead?(): boolean
  /** Something to say to the person: the status row and the live region. */
  note(msg: string): void
  /** The bar appeared or went away: the scroller moved. */
  layout(): void
}

export class Find {
  /** For measuring: the last search and the last replace-all, in milliseconds. */
  stats = { searchMs: 0, searches: 0, replaceMs: 0, replaceCoreMs: 0, texts: 0 }
  /** The matches in the text (body and notes), in reading order. */
  matches: Match[] = []
  /** Matches in headers and footers, on every page that draws them. */
  hf: HfHit[] = []
  /** Matches in the headers' and footers' own text (flat indices after the notes'): replaced, not stepped to. */
  private hfMatches: Match[] = []
  /** How many there are in each (one for a paragraph that every page shows). */
  hfCount = { header: 0, footer: 0, box: 0 }
  /** Index of the current match, or -1 (the selection is not on a match). */
  current = -1
  private doc: Doc | null = null
  private ed: Editing | null = null
  private isOpen = false
  /** Searching starts here (the caret when the bar opened, then the last match). */
  private origin: Pos = [0, 0]
  /** Flat index → place in reading order. */
  private rank: number[] = []
  private cachedRev = -1
  private cachedTexts: string[] | null = null
  private cachedFurniture: FurnitureText[] | null = null
  private matchesByFlat = new Map<number, [Match, number][]>()
  private matchesVersion = 0
  private lastDrawKey = ''
  private found: Found | null = null
  private tpl: Template | null = null
  private lastError = ''
  private readonly $: <T extends HTMLElement = HTMLElement>(id: string) => T
  private readonly bar: HTMLElement
  private readonly q: HTMLInputElement
  private readonly r: HTMLInputElement
  private readonly count: HTMLElement
  private readonly caseBox: HTMLInputElement
  private readonly wordBox: HTMLInputElement
  private readonly regexBox: HTMLInputElement
  private readonly qError: HTMLElement
  private readonly rError: HTMLElement
  private readonly toggle: HTMLButtonElement
  private readonly row: HTMLElement
  private readonly layer: HTMLDivElement
  private cancelSearch: (() => void) | null = null
  private cancelDraw: (() => void) | null = null

  constructor(private readonly h: FindHost) {
    const sc = h.scope
    this.$ = (id) => sc.$(id)
    this.bar = this.$('find')
    this.q = this.$('find-q')
    this.r = this.$('find-r')
    this.count = this.$('find-count')
    this.caseBox = this.$('find-case')
    this.wordBox = this.$('find-word')
    this.regexBox = this.$('find-regex')
    this.qError = this.$('find-q-error')
    this.rError = this.$('find-r-error')
    this.toggle = this.$('find-toggle')
    this.row = this.$('find-replace-row')
    this.syncReadOnly(!!h.readOnly)
    this.layer = sc.document.createElement('div')
    this.layer.className = 'finds'
    this.layer.setAttribute('aria-hidden', 'true')
    this.q.addEventListener('input', () => this.later(DEBOUNCE_MS, true, true))
    for (const box of [this.caseBox, this.wordBox, this.regexBox])
      box.addEventListener('change', () => {
        if (!this.bar.contains(this.bar.ownerDocument.activeElement)) this.q.focus()
        this.run({ select: true, say: true })
      })
    this.r.addEventListener('input', () => this.checkReplacement())
    this.$('find-next').addEventListener('click', () => this.step(1))
    this.$('find-prev').addEventListener('click', () => this.step(-1))
    this.$('find-close').addEventListener('click', () => this.close(true))
    this.$('find-replace-one').addEventListener('click', () => this.replaceOne())
    this.$('find-replace-all').addEventListener('click', () => this.replaceAll())
    this.toggle.addEventListener('click', () => this.showReplace(this.row.hasAttribute('hidden')))
    for (const b of this.bar.querySelectorAll('button'))
      b.addEventListener('mousedown', (e) => e.preventDefault())
    this.bar.addEventListener('keydown', (e) => this.onBarKey(e))
    sc.on(sc.window, 'keydown', (e) => this.onKey(e), true)
  }

  /** The editor is destroyed: no search or drawing is still waiting. */
  dispose(): void {
    this.cancelSearch?.()
    this.cancelSearch = null
    this.cancelDraw?.()
    this.cancelDraw = null
  }

  private invalidateCache(): void {
    this.cachedRev = -1
    this.cachedTexts = null
    this.cachedFurniture = null
    this.lastDrawKey = ''
  }

  /** A document is open (or opened again): no search carries over. */
  attach(doc: Doc, ed: Editing): void {
    this.doc = doc
    this.ed = ed
    this.invalidateCache()
    if (this.isOpen) this.close(false)
    this.matches = []
    this.matchesByFlat.clear()
    this.hfMatches = []
    this.hf = []
    this.current = -1
  }

  // ------------------------------------------------------------- the bar

  show(replace = false): void {
    const ed = this.ed
    if (!ed || !this.doc) return
    if (!this.isOpen) {
      this.isOpen = true
      this.bar.hidden = false
      this.h.layout()
      this.h.overlay.prepend(this.layer)
      this.origin = ed.ordered()[0]
    }
    if (replace && !this.h.readOnly) this.showReplace(true)
    const [a, b] = ed.ordered()
    if (a[0] === b[0] && b[1] > a[1] && b[1] - a[1] <= PREFILL_MAX) {
      const text = [...this.doc.text(a[0])].slice(a[1], b[1]).join('')
      if (text.trim() && !/\s{2}|[\n\0]/.test(text)) this.q.value = text
    }
    this.q.focus()
    this.q.select()
    this.run({ select: this.q.value !== '', say: true })
  }

  syncReadOnly(readOnly: boolean): void {
    this.toggle.hidden = readOnly
    if (!readOnly || this.row.hidden) return
    this.row.hidden = true
    this.toggle.setAttribute('aria-expanded', 'false')
    this.toggle.setAttribute('aria-label', 'Vis erstat')
    if (this.bar.contains(this.h.scope.document.activeElement) && !this.q.matches(':focus'))
      this.q.focus()
    if (this.isOpen) this.h.layout()
  }

  private showReplace(on: boolean): void {
    if (this.h.readOnly) on = false
    this.row.hidden = !on
    this.toggle.setAttribute('aria-expanded', `${on}`)
    this.toggle.setAttribute('aria-label', on ? 'Skjul erstat' : 'Vis erstat')
    this.h.layout()
    if (on && !this.q.matches(':focus')) this.r.focus()
  }

  close(focusDoc: boolean): void {
    if (!this.isOpen) return
    this.isOpen = false
    this.dispose()
    this.bar.hidden = true
    this.layer.replaceChildren()
    this.matches = []
    this.matchesByFlat.clear()
    this.hfMatches = []
    this.hf = []
    this.current = -1
    this.lastDrawKey = ''
    this.h.layout()
    if (focusDoc) this.ed?.focus()
  }

  private onBarKey(e: KeyboardEvent): void {
    if (e.isComposing) return
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      this.close(true)
    } else if (e.key === 'Enter' && !e.ctrlKey && !e.metaKey && !e.altKey) {
      const t = e.target
      if (t === this.q) {
        e.preventDefault()
        this.flush()
        this.step(e.shiftKey ? -1 : 1)
      } else if (t === this.r) {
        e.preventDefault()
        this.replaceOne()
      }
    }
  }

  /** The shortcuts that work anywhere in the page while a document is open. */
  private onKey(e: KeyboardEvent): void {
    if (e.isComposing || !this.doc || !this.ed) return
    if (!this.h.scope.owns(e)) return
    if (this.h.scope.query('dialog[open]')) return
    if (matchesShortcut(e, 'find')) {
      e.preventDefault()
      e.stopPropagation()
      this.show(false)
    } else if (matchesShortcut(e, 'replace')) {
      e.preventDefault()
      e.stopPropagation()
      this.show(true)
    } else if (!e.altKey) {
      const mod = e.ctrlKey || e.metaKey
      if ((mod && e.key.toLowerCase() === 'g') || (e.key === 'F3' && !mod)) {
        e.preventDefault()
        e.stopPropagation()
        if (!this.isOpen) this.show(false)
        this.flush()
        this.step(e.shiftKey ? -1 : 1)
      }
    }
  }

  // ------------------------------------------------------------- searching

  private later(ms: number, select: boolean, say: boolean): void {
    this.cancelSearch?.()
    this.cancelSearch = this.h.scope.timeout(() => {
      this.cancelSearch = null
      if (!this.h.scope.isDisposed && !this.h.isDead?.()) this.run({ select, say })
    }, ms)
  }

  private flush(): void {
    if (!this.cancelSearch) return
    this.cancelSearch()
    this.cancelSearch = null
    this.run({ select: true, say: false })
  }

  private ensureDocCache(doc: Doc): { texts: string[]; furniture: FurnitureText[] } {
    if (this.cachedRev === doc.rev && this.cachedTexts && this.cachedFurniture) {
      return { texts: this.cachedTexts, furniture: this.cachedFurniture }
    }
    const texts = doc.allTexts()
    const furniture = doc.furnitureTexts()
    this.rank = this.readingOrder(doc.paras.length, doc.noteParas, texts.length)
    this.cachedRev = doc.rev
    this.cachedTexts = texts
    this.cachedFurniture = furniture
    return { texts, furniture }
  }

  private run(o: { select: boolean; say: boolean }): void {
    this.cancelSearch?.()
    this.cancelSearch = null
    const doc = this.doc
    const ed = this.ed
    if (!doc || !ed || !this.isOpen || this.h.scope.isDisposed || this.h.isDead?.()) return
    const t0 = performance.now()
    const { texts, furniture } = this.ensureDocCache(doc)
    const query = {
      text: this.q.value.normalize('NFC'),
      matchCase: this.caseBox.checked,
      wholeWord: this.wordBox.checked,
      regex: this.regexBox.checked,
    }
    const found = findIn(texts, query, (flat) => doc.paras[flat]?.hidden === true)
    this.found = found
    const base = doc.hfBase
    this.hfMatches = found.matches.filter((m) => m.flat >= base)
    this.matches = found.matches
      .filter((m) => m.flat < base)
      .map((m, i) => [m, i] as const)
      .sort((x, y) => (this.rank[x[0].flat] ?? 0) - (this.rank[y[0].flat] ?? 0) || x[1] - y[1])
      .map(([m]) => m)
    this.matchesByFlat.clear()
    this.matches.forEach((m, i) => {
      let arr = this.matchesByFlat.get(m.flat)
      if (!arr) {
        arr = []
        this.matchesByFlat.set(m.flat, arr)
      }
      arr.push([m, i])
    })
    this.matchesVersion++
    this.lastDrawKey = ''
    this.searchFurniture(furniture, query, found)
    this.stats.searchMs = performance.now() - t0
    this.stats.searches++
    this.stats.texts = texts.length
    this.showError(
      found.error ??
        (found.aborted
          ? 'Søgningen tog for lang tid og blev afbrudt, så ikke alle resultater er med.'
          : ''),
      o.say,
    )
    this.checkReplacement()
    this.current = this.onSelection()
    if (o.select && this.matches.length) {
      const from = this.matches.findIndex((m) => this.cmp([m.flat, m.a], this.origin) >= 0)
      this.go(Math.max(0, from), o.say)
      return
    }
    this.showCount(o.say)
    this.draw()
  }

  private cmp(a: Pos, b: Pos): number {
    return (this.rank[a[0]] ?? a[0]) - (this.rank[b[0]] ?? b[0]) || a[1] - b[1]
  }

  private readingOrder(body: number, notes: Doc['noteParas'], total: number): number[] {
    const rank = new Array<number>(total)
    const after = new Map<number, number[]>()
    const ends: number[] = []
    for (const n of notes) {
      if (n.endnote) ends.push(n.flat)
      else {
        let list = after.get(n.note[0])
        if (!list) {
          list = []
          after.set(n.note[0], list)
        }
        list.push(n.flat)
      }
    }
    let r = 0
    for (let i = 0; i < body; i++) {
      rank[i] = r++
      for (const f of after.get(i) ?? []) rank[f] = r++
    }
    for (const f of ends) rank[f] = r++
    for (let f = 0; f < total; f++) if (rank[f] === undefined) rank[f] = r++
    return rank
  }

  private searchFurniture(
    paras: FurnitureText[],
    query: Parameters<typeof findIn>[1],
    found: Found,
  ): void {
    this.hf = []
    this.hfCount = { header: 0, footer: 0, box: 0 }
    if (found.error || !query.text || paras.length === 0) return
    const hits = findIn(
      paras.map((p) => p[2]),
      query,
    ).matches
    const seen = new Set<string>()
    let last = -1
    let ordinal = 0
    for (const m of hits) {
      const [page, id, text] = paras[m.flat] as [number, string, string]
      ordinal = m.flat === last ? ordinal + 1 : 0
      last = m.flat
      this.hf.push({ page, id, a: m.a, b: m.b })
      const key = `${id}|${text.replace(/\d+/g, '#')}|${ordinal}`
      if (seen.has(key)) continue
      seen.add(key)
      this.hfCount[id.startsWith('bx:') ? 'box' : id.startsWith('hf:h') ? 'header' : 'footer']++
    }
  }

  private showError(msg: string, say: boolean): void {
    this.mark(this.q, this.qError, msg)
    if (msg && say && msg !== this.lastError) this.h.announce(msg)
    this.lastError = msg
  }

  private mark(input: HTMLInputElement, el: HTMLElement, msg: string): void {
    el.textContent = msg
    el.hidden = msg === ''
    if (msg) {
      input.setAttribute('aria-invalid', 'true')
      input.setAttribute('aria-describedby', el.id)
    } else {
      input.removeAttribute('aria-invalid')
      input.removeAttribute('aria-describedby')
    }
  }

  private checkReplacement(): void {
    const c = this.found?.compiled
    this.tpl = null
    let msg = ''
    if (this.regexBox.checked && c) {
      const t = template(this.r.value.normalize('NFC'), c.groups, c.names)
      if (t.ok) this.tpl = t
      else msg = t.message
    }
    this.mark(this.r, this.rError, msg)
  }

  private locked(flat: number): boolean {
    const d = this.doc
    return (d?.paras[flat] ?? d?.noteOf(flat))?.locked === true
  }

  private onSelection(): number {
    const ed = this.ed
    if (!ed || ed.collapsed()) return -1
    const [a, b] = ed.ordered()
    if (a[0] !== b[0]) return -1
    const list = this.matchesByFlat.get(a[0])
    if (!list) return -1
    const hit = list.find(([m]) => m.a === a[1] && m.b === b[1])
    return hit ? hit[1] : -1
  }

  onEdit(): void {
    this.invalidateCache()
    if (!this.isOpen) return
    this.layer.replaceChildren()
    this.later(EDIT_DEBOUNCE_MS, false, false)
  }

  private go(i: number, say = true): void {
    const ed = this.ed
    const n = this.matches.length
    if (!ed || n === 0) return
    const k = ((i % n) + n) % n
    const m = this.matches[k] as Match
    this.current = k
    this.origin = [m.flat, m.a]
    const had = this.h.scope.document.activeElement
    ed.select([m.flat, m.a], [m.flat, m.b])
    if (
      had instanceof HTMLElement &&
      had !== this.h.scope.document.activeElement &&
      this.bar.contains(had)
    )
      had.focus({ preventScroll: true })
    this.showCount(say)
    this.draw()
  }

  step(dir: 1 | -1): void {
    const ed = this.ed
    if (!ed) return
    const n = this.matches.length
    if (n === 0) {
      this.showCount(true)
      return
    }
    const on = this.onSelection()
    if (on >= 0) {
      this.go(on + dir)
      return
    }
    const [a, b] = ed.ordered()
    if (dir > 0) {
      const i = this.matches.findIndex((m) => this.cmp([m.flat, m.a], b) >= 0)
      this.go(Math.max(0, i))
    } else {
      const i = this.matches.findLastIndex((m) => this.cmp([m.flat, m.b], a) <= 0)
      this.go(i < 0 ? n - 1 : i)
    }
  }

  private showCount(say: boolean): void {
    const n = this.matches.length
    const { header, footer, box } = this.hfCount
    let text = ''
    if (this.q.value === '' || this.found?.error) text = ''
    else if (header + footer + box === 0) {
      if (n === 0) text = 'Ingen resultater'
      else if (this.current >= 0) text = `${num.format(this.current + 1)} af ${num.format(n)}`
      else text = plural(n, 'resultat', 'resultater')
    } else {
      const parts: string[] = []
      if (n === 0) parts.push('Ingen i teksten')
      else if (this.current >= 0)
        parts.push(`${num.format(this.current + 1)} af ${num.format(n)} i teksten`)
      else parts.push(`${num.format(n)} i teksten`)
      if (header) parts.push(`${num.format(header)} i sidehoved`)
      if (footer) parts.push(`${num.format(footer)} i sidefod`)
      if (box) parts.push(`${num.format(box)} i tekstbokse`)
      text = parts.join(', ')
    }
    this.count.textContent = text
    if (say && text) this.h.announce(text)
  }

  // ------------------------------------------------------------- replacing

  private replacement(): string {
    return this.r.value.normalize('NFC')
  }

  private replacementFor(m: Match): string | null {
    let text: string
    if (this.regexBox.checked) {
      if (!this.tpl) {
        this.h.note('Erstatningen passer ikke til udtrykket: se under feltet.')
        return null
      }
      text = expand(this.tpl as Template & { ok: true }, m)
    } else text = this.replacement()
    if (/\p{Cc}/u.test(text)) {
      this.h.note('Erstatningen må ikke have linjeskift eller andre styretegn.')
      return null
    }
    return text
  }

  private replaceOne(): void {
    const ed = this.ed
    const doc = this.doc
    if (!ed || !doc || this.h.readOnly) return
    this.flush()
    const on = this.onSelection()
    if (on < 0) {
      this.step(1)
      return
    }
    const m = this.matches[on] as Match
    if (this.locked(m.flat)) {
      this.h.note('Den her tekst kan ikke redigeres endnu, så den er sprunget over.')
      this.step(1)
      return
    }
    const text = this.replacementFor(m)
    if (text === null) return
    const t0 = performance.now()
    const out = ed.replaceAll([[m.flat, m.a, m.b]], text, performance.now())
    this.stats.replaceMs = performance.now() - t0
    if (!out?.ok) return
    this.origin = [m.flat, m.a + [...text].length]
    this.run({ select: false, say: false })
    if (this.matches.length === 0) {
      this.showCount(true)
      return
    }
    const next = this.matches.findIndex((x) => this.cmp([x.flat, x.a], this.origin) >= 0)
    this.go(Math.max(0, next))
  }

  private replaceAll(): void {
    const ed = this.ed
    const doc = this.doc
    if (!ed || !doc || this.h.readOnly) return
    this.flush()
    const all = [...this.matches, ...this.hfMatches]
    const todo = all.filter((m) => !this.locked(m.flat))
    const ranges = todo.map((m): [number, number, number] => [m.flat, m.a, m.b])
    const locked = all.length - ranges.length
    if (ranges.length === 0) {
      this.h.note(
        all.length === 0
          ? 'Ingen resultater at erstatte.'
          : 'Teksten kan ikke redigeres endnu, så intet er erstattet.',
      )
      return
    }
    const texts: string[] = []
    for (const m of todo) {
      const t = this.replacementFor(m)
      if (t === null) return
      texts.push(t)
    }
    const t0 = performance.now()
    const same = texts.every((t) => t === texts[0])
    const out = same
      ? ed.replaceAll(ranges, texts[0] as string, performance.now())
      : ed.replaceEach(ranges, texts, performance.now())
    this.stats.replaceMs = performance.now() - t0
    this.stats.replaceCoreMs = ed.lastCoreMs
    if (!out?.ok) return
    this.run({ select: false, say: false })
    const skipped = locked + (out.skipped ?? 0)
    this.h.note(
      `${plural(out.replaced, 'erstatning', 'erstatninger')}${
        skipped ? `, ${num.format(skipped)} sprunget over (kan ikke redigeres)` : ''
      }`,
    )
  }

  // ------------------------------------------------------------- drawing

  /** The zoom changed: every rectangle is wrong. */
  refresh(): void {
    this.lastDrawKey = ''
    this.layer.replaceChildren()
    this.draw()
  }

  /** The page scrolled: coalesce highlight redraw onto the next animation frame. */
  schedule(): void {
    if (!this.isOpen || this.cancelDraw) return
    this.cancelDraw = this.h.scope.frame(() => {
      this.cancelDraw = null
      if (!this.h.isDead?.()) this.draw()
    })
  }

  private visible(): { paras: Set<number>; first: number; last: number } {
    const doc = this.doc
    const paras = new Set<number>()
    if (!doc) return { paras, first: 0, last: -1 }
    const { first, last } = doc.geo.visiblePageRange(
      this.h.scroller,
      this.h.docEl,
      doc.pages.length,
      0.5,
    )
    for (let p = first; p <= last; p++) {
      for (const l of doc.pages[p] ?? []) {
        const flat = doc.flatOf.get(l.id)
        if (flat !== undefined) paras.add(flat)
      }
      for (const l of doc.notes[p]?.lines ?? []) if (l.p >= 0) paras.add(l.p)
      for (const l of doc.boxes[p]?.lines ?? []) if (l.p >= 0) paras.add(l.p)
    }
    return { paras, first, last }
  }

  private box(page: number, x: number, y: number, w: number, h: number, cls: string): HTMLElement {
    const geo = (this.doc as Doc).geo
    const el = this.h.scope.document.createElement('div')
    el.className = cls
    Object.assign(el.style, {
      left: `${x * geo.px}px`,
      top: `${geo.pageTop(page) + y * geo.px}px`,
      width: `${w * geo.px}px`,
      height: `${h * geo.px}px`,
    })
    return el
  }

  private draw(): void {
    const doc = this.doc
    if (!doc || !this.isOpen) return
    if (!this.layer.isConnected) this.h.overlay.prepend(this.layer)
    const { paras: seen, first, last } = this.visible()
    const key = `${first}|${last}|${this.current}|${this.matchesVersion}|${doc.geo.px}`
    if (key === this.lastDrawKey) return
    this.lastDrawKey = key
    const els: HTMLElement[] = []
    for (const flat of seen) {
      const list = this.matchesByFlat.get(flat)
      if (!list) continue
      for (const [m, i] of list) {
        const rs = doc.s.selection_rects(m.flat, m.a, m.flat, m.b)
        for (let k = 0; k + 4 < rs.length; k += 5)
          els.push(
            this.box(
              rs[k] as number,
              rs[k + 1] as number,
              rs[k + 2] as number,
              rs[k + 3] as number,
              rs[k + 4] as number,
              i === this.current ? 'find-hit cur' : 'find-hit',
            ),
          )
      }
    }
    for (const h of this.hf) {
      if (h.page < first || h.page > last) continue
      const rs = doc.furnitureRects(h.page, h.id, h.a, h.b)
      for (let k = 0; k + 3 < rs.length; k += 4)
        els.push(
          this.box(
            h.page,
            rs[k] as number,
            rs[k + 1] as number,
            rs[k + 2] as number,
            rs[k + 3] as number,
            'find-hit hf',
          ),
        )
    }
    this.layer.replaceChildren(...els)
  }
}
