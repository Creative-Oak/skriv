// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The page's side of the proofing worker: serialized promises for checks and
// suggestions. Nothing here waits for the worker for ever. A client-side FIFO
// queue (prioritizing interactive `suggest` over `check`) starts each request's
// watchdog only when it is dispatched to the single-threaded worker.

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

interface QueuedReq {
  id: number
  priority: boolean
  ms: number
  send: () => void
  resolve: (m: FromWorker | null) => void
  timer?: number
}

/**
 * A module worker from a script that may be on another origin than the
 * page (a CDN, an `assetBase` on another host): those can't be started
 * directly, so a same-origin blob imports the script. Returns a `revoke`
 * callback invoked deterministically once the worker boots, fails, or terminates.
 */
function workerFrom(script: string): { worker: Worker; revoke: () => void } {
  const url = new URL(script, location.href)
  if (url.origin === location.origin) {
    return { worker: new Worker(url, { type: 'module' }), revoke: () => {} }
  }
  const blob = new Blob([`import ${JSON.stringify(url.href)}`], { type: 'text/javascript' })
  const boot = URL.createObjectURL(blob)
  let revoked = false
  const revoke = () => {
    if (revoked) return
    revoked = true
    URL.revokeObjectURL(boot)
  }
  return { worker: new Worker(boot, { type: 'module' }), revoke }
}

export class ProofingWorker {
  private worker: Worker | null = null
  private revokeBoot: (() => void) | null = null
  private next = 1
  private queue: QueuedReq[] = []
  private active: QueuedReq | null = null
  private ready: Promise<boolean> | null = null
  private resolveReady: ((ok: boolean) => void) | null = null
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
    this.revokeBoot?.()
    this.revokeBoot = null
    this.worker?.terminate()
    this.worker = null
    this.settleReady(false)
    this.ready = null
    this.flush('stopped')
  }

  private settleReady(ok: boolean): void {
    const r = this.resolveReady
    this.resolveReady = null
    r?.(ok)
  }

  /** Answer everything the worker was asked as failed (promises do not hang). */
  private flush(error: string): void {
    const active = this.active
    this.active = null
    if (active) {
      clearTimeout(active.timer)
      active.resolve({ t: 'failed', error })
    }
    for (const q of this.queue.splice(0)) q.resolve({ t: 'failed', error })
  }

  /** Start the worker (once); resolves true when the dictionaries are loaded. */
  start(): Promise<boolean> {
    if (this.stopped) return Promise.resolve(false)
    this.ready ??= new Promise<boolean>((resolve) => {
      this.resolveReady = resolve
      let w: Worker
      if (this.src.script) {
        const created = workerFrom(this.src.script)
        w = created.worker
        this.revokeBoot = created.revoke
      } else {
        w = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })
        this.revokeBoot = null
      }
      this.worker = w
      const cleanupBoot = () => {
        this.revokeBoot?.()
        this.revokeBoot = null
      }
      w.onmessage = (e: MessageEvent<FromWorker>) => {
        if (this.worker !== w) return
        cleanupBoot()
        const m = e.data
        if (m.t === 'ready') {
          this.loaded = { ms: m.ms, fetchMs: m.fetchMs, parseMs: m.parseMs }
          this.settleReady(true)
        } else if (m.t === 'failed') {
          console.warn(`proofing: ${m.error}`)
          w.terminate()
          this.worker = null
          this.settleReady(false)
        } else {
          if (this.active && this.active.id === m.id) {
            const done = this.active
            this.active = null
            clearTimeout(done.timer)
            done.resolve(m)
          }
          if (m.crashed) {
            console.warn(`proofing: the checker crashed: ${m.crashed}`)
            this.restart()
          } else {
            this.pump()
          }
        }
      }
      // A worker that fails after it has loaded is replaced; one that fails
      // to load terminates and answers the start.
      w.onerror = (e) => {
        if (this.worker !== w) return
        e.preventDefault()
        cleanupBoot()
        if (this.loaded) {
          this.restart()
        } else {
          w.terminate()
          this.worker = null
          this.settleReady(false)
        }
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
    const m = await this.ask(id, CHECK_TIMEOUT_MS, false, () =>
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

  /** Enqueue a request so its watchdog only runs while executing on the worker. */
  private ask(
    id: number,
    ms: number,
    priority: boolean,
    send: () => void,
  ): Promise<FromWorker | null> {
    if (this.stopped || !this.worker) return Promise.resolve(null)
    return new Promise<FromWorker | null>((resolve) => {
      const req: QueuedReq = { id, priority, ms, send, resolve }
      if (priority) {
        const idx = this.queue.findIndex((q) => !q.priority)
        if (idx >= 0) this.queue.splice(idx, 0, req)
        else this.queue.push(req)
      } else {
        this.queue.push(req)
      }
      this.pump()
    })
  }

  private pump(): void {
    if (this.active || this.stopped || !this.worker) return
    const next = this.queue.shift()
    if (!next) return
    this.active = next
    next.timer = setTimeout(() => {
      if (this.active === next) {
        this.active = null
        next.resolve(null)
        this.pump()
      }
    }, next.ms) as unknown as number
    next.send()
  }

  /** Suggestions for a word in the language `mode` (0 none set, 1 Danish, 2 English); empty when the worker is slow or has none. */
  async suggest(word: string, n: number, mode = 0): Promise<string[]> {
    if (!(await this.start())) return []
    const id = this.next++
    const m = await this.ask(id, SUGGEST_TIMEOUT_MS, true, () =>
      this.post({ t: 'suggest', id, word, n, mode }),
    )
    return m?.t === 'suggested' ? m.words : []
  }

  /** Stop a worker that is stuck or has crashed and start a fresh one. */
  private restart(): void {
    if (this.stopped) return
    this.revokeBoot?.()
    this.revokeBoot = null
    this.worker?.terminate()
    this.worker = null
    this.settleReady(false)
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
