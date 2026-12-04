// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The page's side of the proofing worker: promises for checks and
// suggestions. Nothing here waits for the worker. A suggestion that takes
// too long (Danish compounds can take seconds) is abandoned and the
// worker restarted, so checking is never stuck behind it.

import type { FromWorker, GrammarIssue, ToWorker } from './protocol'

/** What the worker found in one paragraph. */
export interface Checked {
  /** Misspelled words: `[start, end, …]` in characters. */
  spell: Uint32Array
  grammar: GrammarIssue[]
}

/** A paragraph to check: its text and its language runs (see `ToWorker`). */
export interface Item {
  text: string
  runs: ArrayLike<number>
}

export interface LoadTimes {
  ms: number
  fetchMs: number
  parseMs: number
}

const SUGGEST_TIMEOUT_MS = 4000

export class ProofingWorker {
  private worker: Worker | null = null
  private next = 1
  private waiting = new Map<number, (m: FromWorker) => void>()
  private ready: Promise<boolean> | null = null
  /** How long the dictionaries took to load, once they have. */
  loaded: LoadTimes | null = null
  /** Counts up when the worker is replaced: results of the old one are void. */
  generation = 0
  /** The personal dictionary, sent again to a replacement worker. */
  private personal: string[] = []

  /** Start the worker (once); resolves true when the dictionaries are loaded. */
  start(): Promise<boolean> {
    this.ready ??= new Promise<boolean>((resolve) => {
      const w = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })
      this.worker = w
      w.onmessage = (e: MessageEvent<FromWorker>) => {
        const m = e.data
        if (m.t === 'ready') {
          this.loaded = { ms: m.ms, fetchMs: m.fetchMs, parseMs: m.parseMs }
          resolve(true)
        } else if (m.t === 'failed') {
          console.warn(`proofing: ${m.error}`)
          resolve(false)
        } else {
          this.waiting.get(m.id)?.(m)
          this.waiting.delete(m.id)
        }
      }
      w.onerror = () => resolve(false)
      this.post({ t: 'init', base: import.meta.env.BASE_URL })
      this.post({ t: 'words', words: this.personal })
    })
    return this.ready
  }

  private post(m: ToWorker): void {
    this.worker?.postMessage(m)
  }

  /** The personal dictionary: words that are right. Replaces the earlier list. */
  setPersonal(words: string[]): void {
    this.personal = words
    this.post({ t: 'words', words })
  }

  /** Misspelled ranges and grammar issues of each paragraph. */
  async check(items: Item[]): Promise<Checked[] | null> {
    if (!(await this.start())) return null
    const gen = this.generation
    const id = this.next++
    const m = await new Promise<FromWorker>((resolve) => {
      this.waiting.set(id, resolve)
      this.post({
        t: 'check',
        id,
        items: items.map((it, i) => [i, it.text, Array.from(it.runs)]),
      })
    })
    if (m.t !== 'checked' || gen !== this.generation) return null
    const out: Checked[] = new Array(items.length)
    for (const [i, spell, grammar] of m.results) out[i] = { spell, grammar }
    return out
  }

  /** Suggestions for a word in the language `mode` (0 none set, 1 Danish, 2 English); empty when the worker is slow or has none. */
  async suggest(word: string, n: number, mode = 0): Promise<string[]> {
    if (!(await this.start())) return []
    const id = this.next++
    const reply = new Promise<FromWorker | null>((resolve) => {
      this.waiting.set(id, resolve)
      setTimeout(() => resolve(null), SUGGEST_TIMEOUT_MS)
    })
    this.post({ t: 'suggest', id, word, n, mode })
    const m = await reply
    this.waiting.delete(id)
    if (m?.t === 'suggested') return m.words
    this.restart()
    return []
  }

  /** Stop a worker that is stuck and start a fresh one. */
  private restart(): void {
    this.worker?.terminate()
    this.worker = null
    this.ready = null
    this.loaded = null
    this.generation++
    for (const f of this.waiting.values()) f({ t: 'failed', error: 'restarted' })
    this.waiting.clear()
    void this.start()
  }
}
