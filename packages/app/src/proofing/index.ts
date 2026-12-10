// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Spell and grammar checking while typing (ADR 0009): every word is
// checked against the Danish and the English dictionary (or, in text with a
// language set, that language's alone), in a worker; misspelled words get a
// wavy red line in the overlay and grammar issues a blue dashed one.
// Paragraphs on screen are checked first, the rest in idle time; results are
// cached by paragraph text and language marks, so an edit only costs a check
// of the paragraph that changed. Nothing here reads the layout per
// keystroke: the lines are drawn from the engine's rectangles.

import type { Doc, Pos } from '../core'
import type { Editing } from '../editing'
import { pref, setPref } from '../prefs'
import type { Scope } from '../scope'
import './proofing.css'
import { type Checked, type Item, ProofingWorker, type WorkerSource } from './client'
import { DictionaryDialog } from './dictionary'
import { SpellMenu } from './menu'
import { LocalDictionary, type PersonalDictionary } from './personal'
import type { GrammarIssue } from './protocol'

const KEY_ENABLED = 'proofing'
/** After an edit, the word at the caret is left alone this long (ms). */
const TYPING_MS = 1200
const DEBOUNCE_MS = 300
/** Maximum total cached key characters across paragraphs (~2M chars LRU budget). */
const CACHE_CHAR_BUDGET = 2_000_000
const BULK_CHUNK = 40

export type ProofingState = 'off' | 'loading' | 'ready' | 'failed'

export interface ProofingHost {
  scope: Scope
  /** Where the worker and the files it loads are (see `WorkerSource`). */
  source: WorkerSource
  /** Never on: no squiggles, no worker, no menu (a read-only document is not corrected). */
  disabled?: boolean
  overlay: HTMLElement
  scroller: HTMLElement
  docEl: HTMLElement
  /** The state or the setting changed (the status row shows it). */
  state(): void
  note(msg: string): void
  /** The worker (and its dictionaries) starts when this settles: after the first page. */
  after: Promise<unknown>
  /** Where the personal dictionary is kept (default: this browser's localStorage). */
  dictionary?: PersonalDictionary
}

interface Drawn {
  key: string
  els: HTMLElement[]
}

/** A misspelled word: paragraph, character range and the word. */
interface Flag {
  kind: 'spell'
  flat: number
  a: number
  b: number
  word: string
}

/** A grammar issue in a paragraph. */
interface GFlag extends GrammarIssue {
  kind: 'grammar'
  flat: number
  /** The text it covers. */
  word: string
}

/** The cache key of a paragraph: its text and its language runs. */
function keyOf(text: string, runs: ArrayLike<number>): string {
  return runs.length ? `${text}\u0001${Array.from(runs).join(',')}` : text
}

function store<T>(read: () => T, fallback: T): T {
  try {
    return read()
  } catch {
    return fallback
  }
}

/**
 * Cancelable idle callback: `requestIdleCallback` where supported, else a
 * post-paint `requestAnimationFrame` -> `MessageChannel` turn (Safari).
 */
function scheduleIdle(f: () => void): () => void {
  if ('requestIdleCallback' in window) {
    const id = requestIdleCallback(f, { timeout: 500 })
    return () => cancelIdleCallback(id)
  }
  let cancelled = false
  let ch: MessageChannel | null = null
  const raf = requestAnimationFrame(() => {
    if (cancelled) return
    if (typeof MessageChannel !== 'undefined') {
      ch = new MessageChannel()
      ch.port1.onmessage = () => {
        if (!cancelled) f()
      }
      ch.port2.postMessage(null)
    } else {
      f()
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

export class Proofing {
  readonly worker: ProofingWorker
  state: ProofingState
  /** For measuring: paragraphs checked, and how long the whole document took. */
  stats = { checked: 0, bulkMs: null as number | null }
  /** The person's choice (the status row's button), kept in the browser. */
  private pref: boolean

  /** Checking is on: chosen, and the document is one that is corrected (not a read-only one). */
  private get enabled(): boolean {
    return this.pref && !this.h.disabled
  }
  private doc: Doc | null = null
  private ed: Editing | null = null
  private cache = new Map<string, Checked>()
  private cacheChars = 0
  private inflight = new Set<string>()
  private readonly layer: HTMLDivElement
  private drawn = new Map<string, Drawn>()
  private ignored = new Set<string>()
  /** The personal dictionary's words, as the dialog lists them. */
  private words: string[] = []
  private wordsSeq = 0
  /** Counts up when the personal dictionary changes: results of an older check are void. */
  private version = 0
  private readonly store: PersonalDictionary
  private readonly dialog: DictionaryDialog
  private typingUntil = 0
  private timer = 0
  private renderQueued = false
  private bulkGen = 0
  private cancelBulkIdle: (() => void) | null = null
  private bulk: { running: boolean; done: boolean; cursor: number; start: number } = {
    running: false,
    done: false,
    cursor: 0,
    start: 0,
  }
  private readonly menu: SpellMenu

  private disposed = false

  constructor(private readonly h: ProofingHost) {
    this.worker = new ProofingWorker(h.source)
    this.pref = store(() => pref(KEY_ENABLED, h.scope) !== 'off', true)
    this.store = h.dictionary ?? LocalDictionary.forScope(h.scope)
    this.dialog = new DictionaryDialog(h.scope, {
      list: () => this.words,
      add: (w) => this.addWord(w),
      remove: (w) => this.removeWord(w),
    })
    void this.loadWords()
    this.worker.onRestarted = () => this.restarted()
    this.worker.onGaveUp = () => {
      this.inflight.clear()
      if (!this.disposed) this.setState('failed')
    }
    this.state = this.enabled ? 'loading' : 'off'
    this.layer = h.scope.document.createElement('div')
    this.layer.className = 'squiggles'
    this.layer.setAttribute('aria-hidden', 'true')
    this.menu = new SpellMenu(h.scope)
    const el = h.docEl
    el.addEventListener('contextmenu', (e) => this.onContextMenu(e))
    el.addEventListener('keydown', (e) => this.onKey(e))
  }

  /** Stop: the timers, the worker and its dictionaries. The squiggles go with the page's DOM. */
  dispose(): void {
    this.disposed = true
    this.stopBulk()
    clearTimeout(this.timer)
    this.worker.terminate()
  }

  get on(): boolean {
    return this.enabled
  }

  private stopBulk(): void {
    this.bulkGen++
    this.cancelBulkIdle?.()
    this.cancelBulkIdle = null
    this.bulk.running = false
  }

  /** A document is open (or re-opened). */
  open(doc: Doc, ed: Editing): void {
    this.stopBulk()
    this.doc = doc
    this.ed = ed
    this.ignored.clear()
    this.menu.close(false)
    this.clear()
    this.h.overlay.prepend(this.layer)
    this.bulk = { running: false, done: false, cursor: 0, start: 0 }
    this.stats.bulkMs = null
    if (this.enabled) this.begin()
  }

  /** The document became read-only or editable again: checking stops or starts. */
  disabledChanged(): void {
    this.menu.close(false)
    if (this.enabled) this.begin()
    else {
      this.stopBulk()
      clearTimeout(this.timer)
      this.clear()
      this.setState('off')
    }
  }

  setEnabled(on: boolean): void {
    if (this.h.disabled) return
    this.pref = on
    store(() => setPref(KEY_ENABLED, on ? 'on' : 'off', this.h.scope), undefined)
    this.menu.close(false)
    if (on) this.begin()
    else {
      this.stopBulk()
      clearTimeout(this.timer)
      this.clear()
      this.setState('off')
    }
  }

  private setState(s: ProofingState): void {
    this.state = s
    this.h.state()
  }

  private begin(): void {
    this.setState(this.worker.loaded ? 'ready' : 'loading')
    void this.h.after
      .then(() => (this.disposed || !this.enabled ? false : this.worker.start()))
      .then((ok) => {
        if (!this.enabled || this.disposed) return
        this.setState(ok ? 'ready' : 'failed')
        if (ok) this.scheduleSoon()
      })
  }

  // ------------------------------------------------------------- scheduling

  private restarted(): void {
    this.inflight.clear()
    this.stopBulk()
    this.bulk = { running: false, done: false, cursor: 0, start: 0 }
    if (this.disposed || !this.enabled) return
    this.setState('ready')
    this.scheduleSoon()
  }

  /** Coalesced microtask render trigger (replaces zero-delay setTimeout yields). */
  private scheduleSoon(): void {
    if (this.renderQueued || this.disposed) return
    this.renderQueued = true
    queueMicrotask(() => {
      this.renderQueued = false
      if (!this.disposed) this.render()
    })
  }

  /** Look at what is on screen again, after `ms` (later calls replace earlier ones). */
  schedule(ms = DEBOUNCE_MS): void {
    clearTimeout(this.timer)
    if (ms <= 0) {
      this.scheduleSoon()
      return
    }
    this.timer = setTimeout(() => {
      if (!this.disposed) this.render()
    }, ms) as unknown as number
  }

  /** The zoom changed: every rectangle is wrong. */
  refresh(): void {
    this.clear()
    this.scheduleSoon()
  }

  /**
   * After an edit. Paragraphs whose lines moved are redrawn at once from
   * the cache; the paragraph that was typed in has new text, so its lines
   * go until it has been checked again.
   */
  onEdit(touched: Set<string>, caret: Pos): void {
    const doc = this.doc
    if (!doc || !this.enabled) return
    this.typingUntil = performance.now() + TYPING_MS
    const typed = doc.paras[caret[0]]?.id
    if (typed) this.drop(typed)
    for (const id of touched) {
      const d = this.drawn.get(id)
      const flat = doc.flatOf.get(id)
      if (!d || flat === undefined) continue
      this.drop(id)
      const text = doc.text(flat)
      const key = keyOf(text, doc.languageRuns(flat))
      const checked = this.cacheGet(key)
      if (checked) this.draw(id, flat, text, key, checked)
    }
    this.schedule()
  }

  // ------------------------------------------------------------- LRU cache

  private cacheGet(key: string): Checked | undefined {
    const v = this.cache.get(key)
    if (v === undefined) return undefined
    // Promote to most-recently-used.
    this.cache.delete(key)
    this.cache.set(key, v)
    return v
  }

  private cacheSet(key: string, val: Checked): void {
    if (this.cache.has(key)) {
      this.cache.delete(key)
    } else {
      this.cacheChars += key.length
    }
    this.cache.set(key, val)
    while (this.cacheChars > CACHE_CHAR_BUDGET && this.cache.size > 1) {
      const oldest = this.cache.keys().next().value
      if (oldest === undefined) break
      this.cache.delete(oldest)
      this.cacheChars -= oldest.length
    }
  }

  private cacheClear(): void {
    this.cache.clear()
    this.cacheChars = 0
  }

  // ------------------------------------------------------------- checking

  /** Paragraphs on screen and a half-screen either side: ID and flat index. */
  private visible(): [string, number][] {
    const doc = this.doc
    if (!doc) return []
    const { first, last } = doc.geo.visiblePageRange(
      this.h.scroller,
      this.h.docEl,
      doc.pages.length,
      0.5,
    )
    const out: [string, number][] = []
    const seen = new Set<string>()
    for (let p = first; p <= last; p++)
      for (const l of doc.pages[p] ?? []) {
        const flat = doc.flatOf.get(l.id)
        if (flat === undefined || seen.has(l.id)) continue
        seen.add(l.id)
        out.push([l.id, flat])
      }
    return out
  }

  private render(): void {
    const doc = this.doc
    if (this.disposed || !doc || !this.enabled || !this.worker.loaded) return
    const want = new Map<string, Item>()
    const seen = new Set<string>()
    for (const [id, flat] of this.visible()) {
      seen.add(id)
      const text = doc.text(flat)
      const runs = doc.languageRuns(flat)
      const key = keyOf(text, runs)
      const checked = this.cacheGet(key)
      if (checked) this.draw(id, flat, text, key, checked)
      else if (text.length > 1 && !this.inflight.has(key)) want.set(key, { text, runs })
    }
    for (const id of [...this.drawn.keys()]) if (!seen.has(id)) this.drop(id)
    if (want.size) void this.request(want, true)
    this.startBulk()
    const wait = this.typingUntil - performance.now()
    if (wait > 0) this.schedule(wait)
  }

  /** Send paragraphs to the worker; keep what comes back and redraw visible paragraphs when `redraw`. */
  private async request(items: Map<string, Item>, redraw: boolean): Promise<void> {
    const keys = [...items.keys()]
    const version = this.version
    for (const k of keys) this.inflight.add(k)
    let res: Awaited<ReturnType<ProofingWorker['check']>> = null
    try {
      res = await this.worker.check(keys.map((k) => items.get(k) as Item))
    } finally {
      for (const k of keys) this.inflight.delete(k)
    }
    if (!res || version !== this.version || this.disposed) return
    keys.forEach((k, i) => {
      const r = res[i]
      if (r) this.cacheSet(k, r)
    })
    this.stats.checked += keys.length
    if (redraw && this.enabled) this.scheduleSoon()
  }

  /** The rest of the document, a few paragraphs at a time while the page is idle. */
  private startBulk(): void {
    const b = this.bulk
    if (b.running || b.done || this.disposed) return
    b.running = true
    const gen = ++this.bulkGen
    if (b.cursor === 0) b.start = performance.now()
    const step = () => {
      this.cancelBulkIdle = null
      const doc = this.doc
      if (this.disposed || gen !== this.bulkGen || !doc || !this.enabled) {
        b.running = false
        return
      }
      const items = new Map<string, Item>()
      while (b.cursor < doc.paras.length && items.size < BULK_CHUNK) {
        const flat = b.cursor++
        if (doc.paras[flat]?.locked) continue
        const t = doc.text(flat)
        if (t.length <= 1) continue
        const runs = doc.languageRuns(flat)
        const key = keyOf(t, runs)
        if (!this.cache.has(key) && !this.inflight.has(key)) items.set(key, { text: t, runs })
      }
      if (items.size === 0) {
        if (b.cursor < doc.paras.length) {
          this.cancelBulkIdle = scheduleIdle(step)
          return
        }
        b.running = false
        b.done = true
        this.stats.bulkMs = performance.now() - b.start
        return
      }
      void this.request(items, false).then(() => {
        if (this.disposed || gen !== this.bulkGen || !this.enabled) {
          b.running = false
          return
        }
        this.cancelBulkIdle = scheduleIdle(step)
      })
    }
    this.cancelBulkIdle = scheduleIdle(step)
  }

  // ------------------------------------------------------------- drawing

  private known(word: string): boolean {
    return this.ignored.has(word.toLowerCase())
  }

  /** A grammar issue the person has chosen to ignore (this session). */
  private gknown(rule: string, covered: string): boolean {
    return this.ignored.has(`${rule}|${covered}`)
  }

  /** The flagged word's start the caret is in while typing: left alone. */
  private quiet(flat: number, flags: Uint32Array): number {
    const ed = this.ed
    if (!ed || performance.now() >= this.typingUntil || !ed.collapsed() || ed.head[0] !== flat)
      return -1
    const o = ed.head[1]
    for (let i = 0; i < flags.length; i += 2)
      if ((flags[i] as number) <= o && o <= (flags[i + 1] as number)) return flags[i] as number
    return -1
  }

  /** Grammar is left alone, too, while the caret is in the issue and the person is typing. */
  private gquiet(flat: number, issues: GrammarIssue[]): number {
    const ed = this.ed
    if (!ed || performance.now() >= this.typingUntil || !ed.collapsed() || ed.head[0] !== flat)
      return -1
    const o = ed.head[1]
    const g = issues.find((i) => i.a <= o && o <= i.b)
    return g ? g.a : -1
  }

  private rects(flat: number, a: number, b: number, cls: string): HTMLElement[] {
    const doc = this.doc
    if (!doc) return []
    const geo = doc.geo
    const out: HTMLElement[] = []
    const rs = doc.s.selection_rects(flat, a, flat, b)
    for (let k = 0; k + 4 < rs.length; k += 5) {
      const el = this.h.scope.document.createElement('div')
      el.className = cls
      const page = rs[k] as number
      const y = geo.pageTop(page) + ((rs[k + 2] as number) + (rs[k + 4] as number)) * geo.px
      Object.assign(el.style, {
        left: `${(rs[k + 1] as number) * geo.px}px`,
        top: `${y - (cls === 'squig' ? 3 : 2)}px`,
        width: `${(rs[k + 3] as number) * geo.px}px`,
      })
      out.push(el)
    }
    return out
  }

  private draw(id: string, flat: number, text: string, ckey: string, checked: Checked): void {
    const doc = this.doc
    if (!doc) return
    const flags = checked.spell
    const quiet = this.quiet(flat, flags)
    const gquiet = this.gquiet(flat, checked.grammar)
    const key = `${ckey}|${quiet}|${gquiet}|${this.ignored.size}`
    const d = this.drawn.get(id)
    if (d?.key === key) return
    if (d) for (const el of d.els) el.remove()
    const els: HTMLElement[] = []
    const chars = flags.length || checked.grammar.length ? [...text] : []
    for (let i = 0; i < flags.length; i += 2) {
      const a = flags[i] as number
      const b = flags[i + 1] as number
      if (a === quiet || this.known(chars.slice(a, b).join(''))) continue
      els.push(...this.rects(flat, a, b, 'squig'))
    }
    for (const g of checked.grammar) {
      if (g.a === gquiet || this.gknown(g.rule, chars.slice(g.a, g.b).join(''))) continue
      els.push(...this.rects(flat, g.a, g.b, 'gsquig'))
    }
    if (els.length) this.layer.append(...els)
    this.drawn.set(id, { key, els })
  }

  private drop(id: string): void {
    const d = this.drawn.get(id)
    if (!d) return
    for (const el of d.els) el.remove()
    this.drawn.delete(id)
  }

  private clear(): void {
    this.layer.replaceChildren()
    this.drawn.clear()
  }

  // ------------------------------------------------------------- suggestions

  /** What the worker found for paragraph `flat`, if it has. */
  private checkedAt(flat: number): { checked: Checked; chars: string[] } | null {
    const doc = this.doc
    if (!doc) return null
    const text = doc.text(flat)
    const checked = this.cacheGet(keyOf(text, doc.languageRuns(flat)))
    return checked ? { checked, chars: [...text] } : null
  }

  /**
   * The flagged word or grammar issue at `pos` (a caret in or at an edge of
   * it), if any; with `next`, else the next one in the paragraph. Spelling
   * comes before grammar where both touch the caret.
   */
  private flagAt(pos: Pos, next = false): Flag | GFlag | null {
    const c = this.checkedAt(pos[0])
    if (!c) return null
    const { checked, chars } = c
    let after: Flag | GFlag | null = null
    const consider = (f: Flag | GFlag): Flag | GFlag | null => {
      if (f.a <= pos[1] && pos[1] <= f.b) return f
      if (next && f.a > pos[1] && (!after || f.a < after.a)) after = f
      return null
    }
    for (let i = 0; i < checked.spell.length; i += 2) {
      const a = checked.spell[i] as number
      const b = checked.spell[i + 1] as number
      const word = chars.slice(a, b).join('')
      if (this.known(word)) continue
      const hit = consider({ kind: 'spell', flat: pos[0], a, b, word })
      if (hit) return hit
    }
    for (const g of checked.grammar) {
      const word = chars.slice(g.a, g.b).join('')
      if (this.gknown(g.rule, word)) continue
      const hit = consider({ ...g, kind: 'grammar', flat: pos[0], word })
      if (hit) return hit
    }
    return after
  }

  /** The misspelled word or grammar issue the caret is in (or at an edge of), for the announcement; '' when none. */
  flaggedAt(pos: Pos): string {
    if (!this.enabled || this.state !== 'ready') return ''
    const f = this.flagAt(pos)
    return f ? `${f.kind}:${f.flat}:${f.a}` : ''
  }

  private onContextMenu(e: MouseEvent): void {
    const ed = this.ed
    if (!ed || !this.enabled || this.state !== 'ready' || e.shiftKey) return
    const pos = ed.posAt(e)
    const flag = pos && this.flagAt(pos)
    if (!flag) return
    e.preventDefault()
    this.open_(flag, e.clientX, e.clientY)
  }

  private onKey(e: KeyboardEvent): void {
    if (e.isComposing || !this.ed || !this.enabled) return
    const key =
      e.key === 'ContextMenu' ||
      (e.key === 'F10' && e.shiftKey) ||
      // Ctrl+. used to be here too; it is the command palette's key now (`shortcuts.ts`).
      (e.key === 'F7' && e.altKey)
    if (!key) return
    e.preventDefault()
    const flag = this.flagAt(this.ed.head, true)
    if (!flag) {
      this.h.note('Ingen stave- eller grammatikfejl ved markøren.')
      return
    }
    const doc = this.doc
    const rs = doc?.s.selection_rects(flag.flat, flag.a, flag.flat, flag.b)
    if (!doc || !rs || rs.length < 5) return
    const geo = doc.geo
    // Under the word's first line.
    const r = this.h.docEl.getBoundingClientRect()
    const x = r.left + (rs[1] as number) * geo.px
    const y =
      r.top + geo.pageTop(rs[0] as number) + ((rs[2] as number) + (rs[4] as number)) * geo.px
    this.open_(flag, x, y)
  }

  /** The language mark at character `at` of paragraph `flat` (0 none set, 1 Danish, 2 English, 3 not proofed). */
  private modeAt(flat: number, at: number): number {
    const runs = this.doc?.languageRuns(flat)
    if (!runs) return 0
    for (let i = 0; i + 2 < runs.length; i += 3)
      if ((runs[i] as number) <= at && at < (runs[i + 1] as number)) return runs[i + 2] as number
    return 0
  }

  private open_(flag: Flag | GFlag, x: number, y: number): void {
    const ed = this.ed
    if (!ed) return
    // Mark the word, as the menu's choice acts on it.
    ed.select([flag.flat, flag.a], [flag.flat, flag.b], false, false)
    const replace = (w: string) => {
      const now = performance.now()
      const chars = [...(this.doc?.text(flag.flat) ?? '')]
      if (chars.slice(flag.a, flag.b).join('') === flag.word)
        ed.replaceRange(flag.flat, flag.a, flag.b, w, now)
      ed.focus()
    }
    if (flag.kind === 'grammar') {
      this.menu.open({
        x,
        y,
        word: flag.word,
        label: 'Grammatik',
        message: flag.msg,
        suggest: async (n) => flag.sug.slice(0, n),
        pick: replace,
        ignore: () => {
          this.ignored.add(`${flag.rule}|${flag.word}`)
          this.redrawAll()
          ed.focus()
        },
        close: () => ed.focus(),
      })
      return
    }
    const mode = this.modeAt(flag.flat, flag.a)
    this.menu.open({
      x,
      y,
      word: flag.word,
      suggest: (n) => this.worker.suggest(flag.word, n, mode),
      pick: replace,
      ignore: () => {
        this.ignored.add(flag.word.toLowerCase())
        this.redrawAll()
        ed.focus()
      },
      add: () => {
        void this.addWord(flag.word).then(() => ed.focus())
      },
      close: () => ed.focus(),
    })
  }

  private redrawAll(): void {
    this.clear()
    this.render()
  }

  // ------------------------------------------------------------- the personal dictionary

  /** Show the "Personlig ordbog" dialog; `onClose` runs when it closes. */
  openDictionary(onClose?: () => void): void {
    this.menu.close(false)
    this.dialog.open(onClose)
  }

  async addWord(word: string): Promise<void> {
    await this.store.add(word)
    await this.loadWords()
  }

  async removeWord(word: string): Promise<void> {
    await this.store.remove(word)
    await this.loadWords()
  }

  /**
   * Read the words from the store, hand them to the checker and check again:
   * a word added or removed shows at once, in every paragraph.
   */
  private async loadWords(): Promise<void> {
    const seq = ++this.wordsSeq
    const words = await this.store.list()
    if (this.disposed || seq !== this.wordsSeq) return
    const same = words.length === this.words.length && words.every((w, i) => w === this.words[i])
    this.words = words
    this.dialog.render()
    if (same) return
    this.version++
    this.worker.setPersonal(words)
    // What was checked used the old list.
    this.cacheClear()
    this.inflight.clear()
    this.stopBulk()
    this.bulk = { running: false, done: false, cursor: 0, start: 0 }
    if (this.doc && this.enabled && this.worker.loaded) this.redrawAll()
  }
}
