// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The page's side of the proofing worker: a worker that crashes, does not
// answer or is slow with a suggestion must leave the checker working (or
// say it is not), and never leave a promise hanging. A scripted stand-in
// replaces the Worker.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ProofingWorker } from './client'
import type { FromWorker, ToWorker } from './protocol'

/** A worker whose answers the test writes. */
class FakeWorker {
  static all: FakeWorker[] = []
  /** What a new worker does with a message: the default answers `init` with `ready`. */
  static onPost: (w: FakeWorker, m: ToWorker) => void = (w, m) => {
    if (m.t === 'init') w.reply({ t: 'ready', ms: 1, fetchMs: 1, parseMs: 0 })
  }
  onmessage: ((e: MessageEvent<FromWorker>) => void) | null = null
  onerror: ((e: ErrorEvent) => void) | null = null
  terminated = false
  posted: ToWorker[] = []
  constructor() {
    FakeWorker.all.push(this)
  }
  postMessage(m: ToWorker): void {
    this.posted.push(m)
    FakeWorker.onPost(this, m)
  }
  terminate(): void {
    this.terminated = true
  }
  reply(m: FromWorker): void {
    this.onmessage?.({ data: m } as MessageEvent<FromWorker>)
  }
}

const item = { text: 'Hej verden', runs: [] }
const checked = (id: number, keys: number[], crashed?: string): FromWorker => ({
  t: 'checked',
  id,
  results: keys.map((k) => [k, new Uint32Array([0, 3]), []]),
  ms: 1,
  ...(crashed ? { crashed } : {}),
})

function make() {
  const w = new ProofingWorker({ base: '/' })
  const restarted = vi.fn()
  const gaveUp = vi.fn()
  w.onRestarted = restarted
  w.onGaveUp = gaveUp
  return { w, restarted, gaveUp }
}

beforeEach(() => {
  vi.useFakeTimers()
  FakeWorker.all = []
  FakeWorker.onPost = (w, m) => {
    if (m.t === 'init') w.reply({ t: 'ready', ms: 1, fetchMs: 1, parseMs: 0 })
  }
  vi.stubGlobal('Worker', FakeWorker)
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('ProofingWorker', () => {
  it('answers a check', async () => {
    const { w } = make()
    FakeWorker.onPost = (f, m) => {
      if (m.t === 'init') f.reply({ t: 'ready', ms: 1, fetchMs: 1, parseMs: 0 })
      if (m.t === 'check') f.reply(checked(m.id, [0, 1]))
    }
    const out = await w.check([item, item])
    expect(out?.length).toBe(2)
    expect(Array.from(out?.[1]?.spell ?? [])).toEqual([0, 3])
  })

  it('replaces a worker that does not answer a check, and says so', async () => {
    const { w, restarted } = make()
    const p = w.check([item])
    await vi.advanceTimersByTimeAsync(5001)
    expect(await p).toBeNull()
    expect(FakeWorker.all.length).toBe(2)
    expect(FakeWorker.all[0]?.terminated).toBe(true)
    expect(w.generation).toBe(1)
    await vi.advanceTimersByTimeAsync(0)
    expect(restarted).toHaveBeenCalledTimes(1)
    expect(w.loaded).not.toBeNull()
    // The replacement works.
    FakeWorker.onPost = (f, m) => {
      if (m.t === 'check') f.reply(checked(m.id, [0]))
    }
    expect((await w.check([item]))?.length).toBe(1)
  })

  it('keeps what a crashed worker got through, and replaces it', async () => {
    const { w, restarted } = make()
    FakeWorker.onPost = (f, m) => {
      if (m.t === 'init') f.reply({ t: 'ready', ms: 1, fetchMs: 1, parseMs: 0 })
      // Item 0 done, item 1 crashed (answered empty), item 2 never reached.
      if (m.t === 'check' && FakeWorker.all.length === 1)
        f.reply(checked(m.id, [0, 1], 'RuntimeError: unreachable'))
    }
    const out = await w.check([item, item, item])
    expect(out?.[0]).toBeDefined()
    expect(out?.[1]).toBeDefined()
    expect(out?.[2]).toBeUndefined()
    expect(FakeWorker.all.length).toBe(2)
    expect(FakeWorker.all[0]?.terminated).toBe(true)
    await vi.advanceTimersByTimeAsync(0)
    expect(restarted).toHaveBeenCalledTimes(1)
  })

  it('fails what was waiting on a worker that is replaced', async () => {
    const { w } = make()
    const stuck = w.check([item])
    const stuck2 = w.check([item])
    await vi.advanceTimersByTimeAsync(0)
    // The first times out; the second was asked of the same worker.
    await vi.advanceTimersByTimeAsync(5001)
    expect(await stuck).toBeNull()
    expect(await stuck2).toBeNull()
  })

  it('does not replace the worker for a slow suggestion', async () => {
    const { w, restarted } = make()
    const p = w.suggest('parkeringsplds', 5, 0)
    await vi.advanceTimersByTimeAsync(4001)
    expect(await p).toEqual([])
    expect(FakeWorker.all.length).toBe(1)
    expect(FakeWorker.all[0]?.terminated).toBe(false)
    expect(restarted).not.toHaveBeenCalled()
    // A late answer is ignored, and the worker still checks.
    FakeWorker.onPost = (f, m) => {
      if (m.t === 'check') f.reply(checked(m.id, [0]))
    }
    expect((await w.check([item]))?.length).toBe(1)
  })

  it('gives suggestions, and none from a crashed worker', async () => {
    const { w } = make()
    FakeWorker.onPost = (f, m) => {
      if (m.t === 'init') f.reply({ t: 'ready', ms: 1, fetchMs: 1, parseMs: 0 })
      if (m.t === 'suggest') f.reply({ t: 'suggested', id: m.id, words: ['kommune'], ms: 1 })
    }
    expect(await w.suggest('komune', 5)).toEqual(['kommune'])
    FakeWorker.onPost = (f, m) => {
      if (m.t === 'suggest')
        f.reply({ t: 'suggested', id: m.id, words: [], ms: 1, crashed: 'RuntimeError' })
    }
    expect(await w.suggest('komune', 5)).toEqual([])
    expect(FakeWorker.all[0]?.terminated).toBe(true)
  })

  it('gives up when every replacement fails too', async () => {
    const { w, gaveUp } = make()
    for (let i = 0; i < 6 && !gaveUp.mock.calls.length; i++) {
      const p = w.check([item])
      await vi.advanceTimersByTimeAsync(5001)
      expect(await p).toBeNull()
    }
    expect(gaveUp).toHaveBeenCalledTimes(1)
    // No more workers are made, and checks answer null at once.
    const n = FakeWorker.all.length
    expect(await w.check([item])).toBeNull()
    expect(FakeWorker.all.length).toBe(n)
  })

  it('does not hang a check when stopped', async () => {
    const { w } = make()
    const p = w.check([item])
    await vi.advanceTimersByTimeAsync(0)
    w.terminate()
    expect(await p).toBeNull()
  })

  it('replaces a worker whose script errors after it has loaded', async () => {
    const { w, restarted } = make()
    await w.start()
    FakeWorker.all[0]?.onerror?.({ preventDefault() {} } as ErrorEvent)
    await vi.advanceTimersByTimeAsync(0)
    expect(FakeWorker.all.length).toBe(2)
    expect(restarted).toHaveBeenCalledTimes(1)
  })
})
