// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Find and replace ("Søg og erstat"): a bar docked at the top of the
// document area (Ctrl/Cmd+F, Ctrl+H for the replace row), every match drawn
// in the paper layer of the overlay (aria-hidden, like the spelling lines),
// the current match selected in the document and scrolled into view.
//
// Searching is in the page (search.ts): the core hands over every
// paragraph's text in one call, and 1,600 paragraphs take a few
// milliseconds, so results are simply made again after each edit (debounced)
// rather than patched. Replacing is the core's: "Erstat alle" is one call,
// one undo step, one derivation (`Editor::replace_all`).

import { announce } from './a11y'
import type { Doc, Pos } from './core'
import type { Editing } from './editing'
import { GAP, PX, pageTop } from './geometry'
import { type Match, search } from './search'

const DEBOUNCE_MS = 90
const EDIT_DEBOUNCE_MS = 150
/** A selection this short (and in one paragraph) becomes the search text when the bar opens. */
const PREFILL_MAX = 200

const num = new Intl.NumberFormat('da')
const cmp = (a: Pos, b: Pos) => a[0] - b[0] || a[1] - b[1]
const plural = (n: number, one: string, many: string) => `${num.format(n)} ${n === 1 ? one : many}`

export interface FindHost {
  overlay: HTMLElement
  scroller: HTMLElement
  docEl: HTMLElement
  /** Something to say to the person: the status row and the live region. */
  note(msg: string): void
  /** The bar appeared or went away: the scroller moved. */
  layout(): void
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T

export class Find {
  /** For measuring: the last search and the last replace-all, in milliseconds. */
  stats = { searchMs: 0, searches: 0, replaceMs: 0, replaceCoreMs: 0, texts: 0 }
  matches: Match[] = []
  /** Index of the current match, or -1 (the selection is not on a match). */
  current = -1
  private doc: Doc | null = null
  private ed: Editing | null = null
  private isOpen = false
  /** Searching starts here (the caret when the bar opened, then the last match). */
  private origin: Pos = [0, 0]
  private readonly bar = $('find')
  private readonly q = $<HTMLInputElement>('find-q')
  private readonly r = $<HTMLInputElement>('find-r')
  private readonly count = $('find-count')
  private readonly caseBox = $<HTMLInputElement>('find-case')
  private readonly wordBox = $<HTMLInputElement>('find-word')
  private readonly toggle = $<HTMLButtonElement>('find-toggle')
  private readonly row = $('find-replace-row')
  private readonly layer = document.createElement('div')
  private searchTimer = 0
  private drawTimer = 0

  constructor(private readonly h: FindHost) {
    this.layer.className = 'finds'
    this.layer.setAttribute('aria-hidden', 'true')
    this.q.addEventListener('input', () => this.later(DEBOUNCE_MS, true, true))
    for (const box of [this.caseBox, this.wordBox])
      box.addEventListener('change', () => this.run({ select: true, say: true }))
    $('find-next').addEventListener('click', () => this.step(1))
    $('find-prev').addEventListener('click', () => this.step(-1))
    $('find-close').addEventListener('click', () => this.close(true))
    $('find-replace-one').addEventListener('click', () => this.replaceOne())
    $('find-replace-all').addEventListener('click', () => this.replaceAll())
    this.toggle.addEventListener('click', () => this.showReplace(this.row.hasAttribute('hidden')))
    // Buttons act without taking focus away from the field being typed in.
    for (const b of this.bar.querySelectorAll('button'))
      b.addEventListener('mousedown', (e) => e.preventDefault())
    this.bar.addEventListener('keydown', (e) => this.onBarKey(e))
    addEventListener('keydown', (e) => this.onKey(e), true)
  }

  get open(): boolean {
    return this.isOpen
  }

  /** A document is open (or opened again): no search carries over. */
  attach(doc: Doc, ed: Editing): void {
    this.doc = doc
    this.ed = ed
    if (this.isOpen) this.close(false)
    this.matches = []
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
    if (replace) this.showReplace(true)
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

  private showReplace(on: boolean): void {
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
    if (document.querySelector('dialog[open]')) return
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
    this.matches = search(
      texts,
      {
        text: this.q.value.normalize('NFC'),
        matchCase: this.caseBox.checked,
        wholeWord: this.wordBox.checked,
      },
      (flat) => doc.paras[flat]?.hidden === true,
    )
    this.stats.searchMs = performance.now() - t0
    this.stats.searches++
    this.stats.texts = texts.length
    this.current = this.onSelection()
    if (o.select && this.matches.length) {
      const from = this.matches.findIndex((m) => cmp([m.flat, m.a], this.origin) >= 0)
      this.go(Math.max(0, from), o.say)
      return
    }
    this.showCount(o.say)
    this.draw()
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
    const had = document.activeElement
    ed.select([m.flat, m.a], [m.flat, m.b])
    // Selecting must not take the cursor out of the field being typed in.
    if (had instanceof HTMLElement && had !== document.activeElement && this.bar.contains(had))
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
      const i = this.matches.findIndex((m) => cmp([m.flat, m.a], b) >= 0)
      this.go(Math.max(0, i))
    } else {
      const i = this.matches.findLastIndex((m) => cmp([m.flat, m.b], a) <= 0)
      this.go(i < 0 ? n - 1 : i)
    }
  }

  private showCount(say: boolean): void {
    const n = this.matches.length
    let text = ''
    if (this.q.value === '') text = ''
    else if (n === 0) text = 'Ingen resultater'
    else if (this.current >= 0) text = `${num.format(this.current + 1)} af ${num.format(n)}`
    else text = plural(n, 'resultat', 'resultater')
    this.count.textContent = text
    if (say && text) announce(text)
  }

  // ------------------------------------------------------------- replacing

  private replacement(): string {
    return this.r.value.normalize('NFC')
  }

  /** "Erstat": the current match, then on to the next. */
  private replaceOne(): void {
    const ed = this.ed
    const doc = this.doc
    if (!ed || !doc) return
    this.flush()
    const on = this.onSelection()
    if (on < 0) {
      // Nothing is selected yet: the first press finds, as in other word processors.
      this.step(1)
      return
    }
    const m = this.matches[on] as Match
    if (doc.paras[m.flat]?.locked) {
      this.h.note('Den her tekst kan ikke redigeres endnu, så den er sprunget over.')
      this.step(1)
      return
    }
    const text = this.replacement()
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
    const next = this.matches.findIndex((x) => cmp([x.flat, x.a], this.origin) >= 0)
    this.go(Math.max(0, next))
  }

  /** "Erstat alle": every match that can be edited, as one undo step. */
  private replaceAll(): void {
    const ed = this.ed
    const doc = this.doc
    if (!ed || !doc) return
    this.flush()
    const ranges = this.matches
      .filter((m) => !doc.paras[m.flat]?.locked)
      .map((m): [number, number, number] => [m.flat, m.a, m.b])
    const locked = this.matches.length - ranges.length
    if (ranges.length === 0) {
      this.h.note(
        this.matches.length === 0
          ? 'Ingen resultater at erstatte.'
          : 'Teksten kan ikke redigeres endnu, så intet er erstattet.',
      )
      return
    }
    const t0 = performance.now()
    const out = ed.replaceAll(ranges, this.replacement(), performance.now())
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

  /** Paragraphs on pages near the screen. */
  private visible(): Set<number> {
    const doc = this.doc
    const out = new Set<number>()
    if (!doc) return out
    const sc = this.h.scroller
    const top = sc.scrollTop - this.h.docEl.offsetTop
    const ph = doc.spec.height * PX + GAP
    const first = Math.max(0, Math.floor((top - sc.clientHeight * 0.5) / ph))
    const last = Math.min(doc.pages.length - 1, Math.floor((top + sc.clientHeight * 1.5) / ph))
    for (let p = first; p <= last; p++)
      for (const l of doc.pages[p] ?? []) {
        const flat = doc.flatOf.get(l.id)
        if (flat !== undefined) out.add(flat)
      }
    return out
  }

  /** Highlight the matches on and near the screen; the current one stronger. */
  private draw(): void {
    const doc = this.doc
    if (!doc || !this.isOpen) return
    if (!this.layer.isConnected) this.h.overlay.prepend(this.layer)
    const seen = this.visible()
    const els: HTMLElement[] = []
    this.matches.forEach((m, i) => {
      if (!seen.has(m.flat)) return
      const rs = doc.s.selection_rects(m.flat, m.a, m.flat, m.b)
      for (let k = 0; k + 4 < rs.length; k += 5) {
        const el = document.createElement('div')
        el.className = i === this.current ? 'find-hit cur' : 'find-hit'
        Object.assign(el.style, {
          left: `${(rs[k + 1] as number) * PX}px`,
          top: `${pageTop(rs[k] as number) + (rs[k + 2] as number) * PX}px`,
          width: `${(rs[k + 3] as number) * PX}px`,
          height: `${(rs[k + 4] as number) * PX}px`,
        })
        els.push(el)
      }
    })
    this.layer.replaceChildren(...els)
  }
}
