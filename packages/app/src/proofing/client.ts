// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The page's side of the proofing worker: promises for checks and
// suggestions. Nothing here waits for the worker for ever. A suggestion that
// takes too long is abandoned (the worker is left to finish it: it is bounded
// in the checker, so checking is only held up briefly). A worker that crashes
// (a wasm trap) or does not answer a check is replaced, and the page is told
// so it can ask again for what was lost.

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
/** A check no worker answers in this time means the worker is stuck. */
const CHECK_TIMEOUT_MS = 5000
/**
 * Replacements in a row, none of which got a check through, after which the
 * checker is given up (a paragraph that crashes every worker would loop).
 */
const RESTARTS_MAX = 3

/** Where the worker and its files come from. */
export interface WorkerSource {
  /** The folder `dicts/` is under (ends with a slash). */
  base: string
  /** The worker's script, where the bundler did not make it (the embed bundle). */
  script?: string
  /** The proofing wasm, where the bundler did not put it beside the worker. */
  wasm?: string
}

/**
 * A module worker from a script that may be on another origin than the
 * page (a CDN, an `assetBase` on another host): those can't be started
 * directly, so a same-origin blob imports the script.
 */
function workerFrom(script: string): Worker {
  const url = new URL(script, location.href)
  if (url.origin === location.origin) return new Worker(url, { type: 'module' })
  const blob = new Blob([`import ${JSON.stringify(url.href)}`], { type: 'text/javascript' })
  const boot = URL.createObjectURL(blob)
  const w = new Worker(boot, { type: 'module' })
  setTimeout(() => URL.revokeObjectURL(boot), 10_000)
  return w
}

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
  /** Replacements since a check last got through. */
  private restarts = 0
  private stopped = false
  /**
   * Called when a replacement worker has loaded: what was asked of the old
   * one is lost (those checks resolved null), so the page asks again.
   */
  onRestarted: (() => void) | null = null
  /** Called when the checker is given up after `RESTARTS_MAX` replacements. */
  onGaveUp: (() => void) | null = null

  constructor(private readonly src: WorkerSource) {}

  /** Stop the worker: its dictionaries and the wasm go with it. */
  terminate(): void {
    this.stopped = true
    this.worker?.terminate()
    this.worker = null
    this.flush('stopped')
  }

  /** Answer everything the worker was asked as failed (promises do not hang). */
  private flush(error: string): void {
    const waiting = [...this.waiting.values()]
    this.waiting.clear()
    for (const f of waiting) f({ t: 'failed', error })
  }

  /** Start the worker (once); resolves true when the dictionaries are loaded. */
  start(): Promise<boolean> {
    this.ready ??= new Promise<boolean>((resolve) => {
      const w = this.src.script
        ? workerFrom(this.src.script)
        : new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })
      this.worker = w
      w.onmessage = (e: MessageEvent<FromWorker>) => {
        if (this.worker !== w) return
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
          if (m.crashed) {
            console.warn(`proofing: the checker crashed: ${m.crashed}`)
            this.restart()
          }
        }
      }
      // A worker that fails after it has loaded is replaced; one that fails
      // to load answers the start.
      w.onerror = (e) => {
        if (this.worker !== w) return
        e.preventDefault()
        if (this.loaded) this.restart()
        else resolve(false)
      }
      this.post({
        t: 'init',
        base: this.src.base,
        ...(this.src.wasm ? { wasm: this.src.wasm } : {}),
      })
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

  /**
   * Misspelled ranges and grammar issues of each paragraph; null when the
   * worker is not there or was replaced meanwhile. A paragraph the worker
   * did not get to (it crashed on an earlier one) is left out of the array.
   */
  async check(items: Item[]): Promise<Checked[] | null> {
    if (!(await this.start())) return null
    const gen = this.generation
    const id = this.next++
    const m = await this.ask(id, CHECK_TIMEOUT_MS, () =>
      this.post({
        t: 'check',
        id,
        items: items.map((it, i) => [i, it.text, Array.from(it.runs)]),
      }),
    )
    if (!m) {
      // No answer: the worker is stuck (or gone); a new one takes its place.
      if (gen === this.generation) this.restart()
      return null
    }
    // A crashed worker's answer is still good for the items it got through
    // (it has been replaced by now, which is why the generation moved).
    if (m.t !== 'checked' || (gen !== this.generation && !m.crashed)) return null
    if (!m.crashed) this.restarts = 0
    const out: Checked[] = new Array(items.length)
    for (const [i, spell, grammar] of m.results) out[i] = { spell, grammar }
    return out
  }

  /** Post a request and wait for its answer: null after `ms`. */
  private ask(id: number, ms: number, send: () => void): Promise<FromWorker | null> {
    return new Promise<FromWorker | null>((resolve) => {
      const timer = setTimeout(() => {
        this.waiting.delete(id)
        resolve(null)
      }, ms)
      this.waiting.set(id, (m) => {
        clearTimeout(timer)
        resolve(m)
      })
      send()
    })
  }

  /** Suggestions for a word in the language `mode` (0 none set, 1 Danish, 2 English); empty when the worker is slow or has none. */
  async suggest(word: string, n: number, mode = 0): Promise<string[]> {
    if (!(await this.start())) return []
    const id = this.next++
    // A slow answer is given up on, not paid for with the worker: its
    // dictionaries are not loaded again, and the checks queued behind the
    // suggestion only wait (they have their own timeout).
    const m = await this.ask(id, SUGGEST_TIMEOUT_MS, () =>
      this.post({ t: 'suggest', id, word, n, mode }),
    )
    return m?.t === 'suggested' ? m.words : []
  }

  /** Stop a worker that is stuck or has crashed and start a fresh one. */
  private restart(): void {
    if (this.stopped) return
    this.worker?.terminate()
    this.worker = null
    this.ready = null
    this.loaded = null
    this.generation++
    this.flush('restarted')
    if (++this.restarts > RESTARTS_MAX) {
      console.warn('proofing: the checker keeps failing; giving it up')
      this.ready = Promise.resolve(false)
      this.onGaveUp?.()
      return
    }
    void this.start().then((ok) => {
      if (ok && !this.stopped) this.onRestarted?.()
    })
  }
}
