// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Find and replace ("Søg og erstat"): a bar docked at the top of the
// document area (Ctrl/Cmd+F, Ctrl+H for the replace row), every match drawn
// in the paper layer of the overlay (aria-hidden, like the spelling lines),
// the current match selected in the document and scrolled into view.
//
// Searching is in the page (search.ts): the core hands over every
// paragraph's text in one call (the body's, then the footnotes' and
// endnotes'), and 1,600 paragraphs take a few milliseconds, so results are
// simply made again after each edit (debounced) rather than patched.
// Replacing is the core's: "Erstat alle" is one call, one undo step, one
// derivation (`Editor::replace_all`, or `replace_each` when each match has
// a replacement of its own, as with regular-expression groups).
//
// Reading order: the body's paragraphs in order, each footnote right after
// the paragraph that cites it (where the citation is met; not where the
// page happens to put it, which an edit can change), and the endnotes after
// the body, in citation order, where they are printed. Headers and footers
// are searched too, counted once however many pages show them, and
// highlighted where they are drawn, but they are not a stop for next and
// previous (they can't be selected) and are not replaced.

import type { Announce } from './a11y'
import type { Doc, Pos } from './core'
import type { Editing } from './editing'
import { GAP, PX, pageTop } from './geometry'
import type { Scope } from './scope'
import { expand, type Found, find as findIn, type Match, type Template, template } from './search'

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
  /** Flat index → place in reading order (see the top). */
  private rank: number[] = []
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
  private readonly layer = document.createElement('div')
  private searchTimer = 0
  private drawTimer = 0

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
    this.layer.className = 'finds'
    this.layer.setAttribute('aria-hidden', 'true')
    this.q.addEventListener('input', () => this.later(DEBOUNCE_MS, true, true))
    for (const box of [this.caseBox, this.wordBox, this.regexBox])
      box.addEventListener('change', () => {
        // Safari does not focus a checkbox on click, so focus would fall to the page
        // and Escape would no longer reach the bar. Keep it in the search field.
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
    // Buttons act without taking focus away from the field being typed in.
    for (const b of this.bar.querySelectorAll('button'))
      b.addEventListener('mousedown', (e) => e.preventDefault())
    this.bar.addEventListener('keydown', (e) => this.onBarKey(e))
    sc.on(sc.window, 'keydown', (e) => this.onKey(e), true)
  }

  get open(): boolean {
    return this.isOpen
  }

  /** The editor is destroyed: no search or drawing is still waiting. */
  dispose(): void {
    clearTimeout(this.searchTimer)
    clearTimeout(this.drawTimer)
  }

  /** A document is open (or opened again): no search carries over. */
  attach(doc: Doc, ed: Editing): void {
    this.doc = doc
    this.ed = ed
    if (this.isOpen) this.close(false)
    this.matches = []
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
    // A short selection in one paragraph is what to look for.
    const [a, b] = ed.ordered()
    if (a[0] === b[0] && b[1] > a[1] && b[1] - a[1] <= PREFILL_MAX) {
      const text = [...this.doc.text(a[0])].slice(a[1], b[1]).join('')
      if (text.trim() && !/\s{2}|[\n\0]/.test(text)) this.q.value = text
    }
    this.q.focus()
    this.q.select()
    this.run({ select: this.q.value !== '', say: true })
  }

  /**
   * The document became read-only or editable again (the person's toggle or a
   * host's lock): the replace toggle and row follow, whether the bar is open or not.
   */
  syncReadOnly(readOnly: boolean): void {
    this.toggle.hidden = readOnly
    if (!readOnly || this.row.hidden) return
    this.row.hidden = true
    this.toggle.setAttribute('aria-expanded', 'false')
    this.toggle.setAttribute('aria-label', 'Vis erstat')
    // Focus inside the row that just went away would be lost.
    if (this.bar.contains(document.activeElement) && !this.q.matches(':focus')) this.q.focus()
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
    clearTimeout(this.searchTimer)
    clearTimeout(this.drawTimer)
    this.bar.hidden = true
    this.layer.replaceChildren()
    this.matches = []
    this.hfMatches = []
    this.hf = []
    this.current = -1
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
    if (e.isComposing || !this.doc || !this.ed || e.altKey) return
    if (!this.h.scope.owns(e)) return
    if (this.h.scope.query('dialog[open]')) return
    const mod = e.ctrlKey || e.metaKey
    const k = e.key.toLowerCase()
    if (mod && !e.shiftKey && k === 'f') {
      e.preventDefault()
      e.stopPropagation()
      this.show(false)
    } else if (mod && !e.shiftKey && k === 'h') {
      e.preventDefault()
      e.stopPropagation()
      this.show(true)
    } else if ((mod && k === 'g') || (e.key === 'F3' && !mod)) {
      e.preventDefault()
      e.stopPropagation()
      if (!this.isOpen) this.show(false)
      this.flush()
      this.step(e.shiftKey ? -1 : 1)
    }
  }

  // ------------------------------------------------------------- searching

  /** Search after `ms` of quiet (later calls replace earlier ones). */
  private later(ms: number, select: boolean, say: boolean): void {
    clearTimeout(this.searchTimer)
    this.searchTimer = setTimeout(() => this.run({ select, say }), ms) as unknown as number
  }

  /** A search that was waiting happens now. */
  private flush(): void {
    if (!this.searchTimer) return
    clearTimeout(this.searchTimer)
    this.searchTimer = 0
    this.run({ select: true, say: false })
  }

  /**
   * Search the whole document. With `select`, the first match from the
   * origin on becomes the current one; otherwise the current one is only
   * the match the selection is on (an edit must not move the selection).
   */
  private run(o: { select: boolean; say: boolean }): void {
    clearTimeout(this.searchTimer)
    this.searchTimer = 0
    const doc = this.doc
    const ed = this.ed
    if (!doc || !ed || !this.isOpen) return
    const t0 = performance.now()
    const texts = doc.allTexts()
    const query = {
      text: this.q.value.normalize('NFC'),
      matchCase: this.caseBox.checked,
      wholeWord: this.wordBox.checked,
      regex: this.regexBox.checked,
    }
    const found = findIn(texts, query, (flat) => doc.paras[flat]?.hidden === true)
    this.found = found
    this.rank = this.readingOrder(doc.paras.length, doc.noteParas, texts.length)
    // Headers and footers come last in the flat numbering: they are edited
    // (replaced) like the text, but stepped to and counted as their own.
    const base = doc.hfBase
    this.hfMatches = found.matches.filter((m) => m.flat >= base)
    // Paragraphs come by flat index; the notes among them by reading order.
    this.matches = found.matches
      .filter((m) => m.flat < base)
      .map((m, i) => [m, i] as const)
      .sort((x, y) => (this.rank[x[0].flat] ?? 0) - (this.rank[y[0].flat] ?? 0) || x[1] - y[1])
      .map(([m]) => m)
    this.searchFurniture(doc, query, found)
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

  /** Where position `a` is against `b` in reading order. */
  private cmp(a: Pos, b: Pos): number {
    return (this.rank[a[0]] ?? a[0]) - (this.rank[b[0]] ?? b[0]) || a[1] - b[1]
  }

  /**
   * Place of each paragraph in reading order: the body's in order, each
   * footnote's right after the paragraph citing it, the endnotes last.
   */
  private readingOrder(body: number, notes: Doc['noteParas'], total: number): number[] {
    const rank = new Array<number>(total)
    const after = new Map<number, number[]>()
    const ends: number[] = []
    for (const n of notes) {
      if (n.endnote) ends.push(n.flat)
      else after.set(n.note[0], [...(after.get(n.note[0]) ?? []), n.flat])
    }
    let r = 0
    for (let i = 0; i < body; i++) {
      rank[i] = r++
      for (const f of after.get(i) ?? []) rank[f] = r++
    }
    for (const f of ends) rank[f] = r++
    // Anything not placed above (a note whose citation isn't in the body).
    for (let f = 0; f < total; f++) if (rank[f] === undefined) rank[f] = r++
    return rank
  }

  /**
   * Headers and footers, as drawn on each page: every hit is kept for
   * drawing, and counted once per paragraph and variant (a page number
   * differs from page to page, so digits are not told apart).
   */
  private searchFurniture(doc: Doc, query: Parameters<typeof findIn>[1], found: Found): void {
    this.hf = []
    this.hfCount = { header: 0, footer: 0, box: 0 }
    if (found.error || !query.text) return
    const paras = doc.furnitureTexts()
    if (paras.length === 0) return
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

  /** The search pattern is wrong: say so, in words, on the field. */
  private showError(msg: string, say: boolean): void {
    this.mark(this.q, this.qError, msg)
    if (msg && say && msg !== this.lastError) this.h.announce(msg)
    this.lastError = msg
  }

  /** A message under a field, which is marked invalid and described by it. */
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

  /** With regular expressions, the replacement's `$1` and `${navn}` must name groups the pattern has. */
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

  /** Whether paragraph `flat` can't be edited (held as opaque, in the body or a note). */
  private locked(flat: number): boolean {
    const d = this.doc
    return (d?.paras[flat] ?? d?.noteOf(flat))?.locked === true
  }

  /** The match the selection is exactly on, or -1. */
  private onSelection(): number {
    const ed = this.ed
    if (!ed || ed.collapsed()) return -1
    const [a, b] = ed.ordered()
    if (a[0] !== b[0]) return -1
    return this.matches.findIndex((m) => m.flat === a[0] && m.a === a[1] && m.b === b[1])
  }

  /** After an edit: the matches are made again, without moving anything. */
  onEdit(): void {
    if (!this.isOpen) return
    // The lines moved: what is drawn is wrong until the search is made again.
    this.layer.replaceChildren()
    this.later(EDIT_DEBOUNCE_MS, false, false)
  }

  /** Make the current match the one at `i` (wrapping): select it, show it. */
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
    // Selecting must not take the cursor out of the field being typed in.
    if (
      had instanceof HTMLElement &&
      had !== this.h.scope.document.activeElement &&
      this.bar.contains(had)
    )
      had.focus({ preventScroll: true })
    this.showCount(say)
    this.draw()
  }

  /** Next (1) or previous (-1) match from the selection. */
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
      // "12 i teksten, 1 i sidehoved": the text, then what no search can step to.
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

  /**
   * What `m` is replaced with: the text in the field, or with regular
   * expressions that text with the match's groups put in. Null when it
   * can't be made (a message says why).
   */
  private replacementFor(m: Match): string | null {
    let text: string
    if (this.regexBox.checked) {
      if (!this.tpl) {
        this.h.note('Erstatningen passer ikke til udtrykket: se under feltet.')
        return null
      }
      text = expand(this.tpl as Template & { ok: true }, m)
    } else text = this.replacement()
    // Nothing in a replacement may be a line break or another control character.
    if (/\p{Cc}/u.test(text)) {
      this.h.note('Erstatningen må ikke have linjeskift eller andre styretegn.')
      return null
    }
    return text
  }

  /** "Erstat": the current match, then on to the next. */
  private replaceOne(): void {
    const ed = this.ed
    const doc = this.doc
    if (!ed || !doc || this.h.readOnly) return
    this.flush()
    const on = this.onSelection()
    if (on < 0) {
      // Nothing is selected yet: the first press finds, as in other word processors.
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
    // The text changed under the selection: search again from after it.
    this.run({ select: false, say: false })
    if (this.matches.length === 0) {
      this.showCount(true)
      return
    }
    const next = this.matches.findIndex((x) => this.cmp([x.flat, x.a], this.origin) >= 0)
    this.go(Math.max(0, next))
  }

  /** "Erstat alle": every match that can be edited, as one undo step. */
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
    // The same text for all (the usual case, and a plain replacement) is the
    // one-call path; a text of its own for each match is `replace_each`.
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
    this.layer.replaceChildren()
    this.draw()
  }

  /** The page scrolled: draw what is on screen now. */
  schedule(ms = 60): void {
    if (!this.isOpen) return
    clearTimeout(this.drawTimer)
    this.drawTimer = setTimeout(() => this.draw(), ms) as unknown as number
  }

  /** The pages near the screen, and the paragraphs (body and notes) on them. */
  private visible(): { paras: Set<number>; first: number; last: number } {
    const doc = this.doc
    const paras = new Set<number>()
    if (!doc) return { paras, first: 0, last: -1 }
    const sc = this.h.scroller
    const top = sc.scrollTop - this.h.docEl.offsetTop
    const ph = doc.spec.height * PX + GAP
    const first = Math.max(0, Math.floor((top - sc.clientHeight * 0.5) / ph))
    const last = Math.min(doc.pages.length - 1, Math.floor((top + sc.clientHeight * 1.5) / ph))
    for (let p = first; p <= last; p++) {
      for (const l of doc.pages[p] ?? []) {
        const flat = doc.flatOf.get(l.id)
        if (flat !== undefined) paras.add(flat)
      }
      // Footnotes and endnotes are drawn on their pages with the flat index of their paragraph.
      for (const l of doc.notes[p]?.lines ?? []) if (l.p >= 0) paras.add(l.p)
      // So are the paragraphs of text boxes.
      for (const l of doc.boxes[p]?.lines ?? []) if (l.p >= 0) paras.add(l.p)
    }
    return { paras, first, last }
  }

  /** A tinted box at `rect` (`x, y, w, h` in page points) on `page`. */
  private box(page: number, x: number, y: number, w: number, h: number, cls: string): HTMLElement {
    const el = document.createElement('div')
    el.className = cls
    Object.assign(el.style, {
      left: `${x * PX}px`,
      top: `${pageTop(page) + y * PX}px`,
      width: `${w * PX}px`,
      height: `${h * PX}px`,
    })
    return el
  }

  /** Highlight the matches on and near the screen; the current one stronger. */
  private draw(): void {
    const doc = this.doc
    if (!doc || !this.isOpen) return
    if (!this.layer.isConnected) this.h.overlay.prepend(this.layer)
    const { paras: seen, first, last } = this.visible()
    const els: HTMLElement[] = []
    this.matches.forEach((m, i) => {
      if (!seen.has(m.flat)) return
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
    })
    // Headers and footers, on every page that draws them.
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
