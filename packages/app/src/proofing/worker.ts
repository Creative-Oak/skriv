// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The proofing worker: loads @skriv/proofing (wasm) and the Danish and
// English dictionaries, then checks paragraphs and makes suggestions on
// request. The page never waits for it (ADR 0009: Danish suggestions can
// take seconds).

import init, { Proofer } from '@skriv/proofing'
import type { FromWorker, ToWorker } from './protocol'

const scope = self as unknown as {
  postMessage(m: FromWorker, transfer?: Transferable[]): void
  onmessage: ((e: MessageEvent<ToWorker>) => void) | null
}
let proofer: Proofer | null = null

async function load(base: string): Promise<void> {
  const t0 = performance.now()
  const get = async (file: string) => {
    const r = await fetch(`${base}dicts/${file}`)
    if (!r.ok) throw new Error(`${file}: ${r.status}`)
    return new Uint8Array(await r.arrayBuffer())
  }
  const [, daAff, daDic, enAff, enDic] = await Promise.all([
    init(),
    get('da_DK.aff'),
    get('da_DK.dic'),
    get('en_US.aff'),
    get('en_US.dic'),
  ])
  const t1 = performance.now()
  const p = new Proofer()
  p.load('da', daAff as Uint8Array, daDic as Uint8Array)
  p.load('en', enAff as Uint8Array, enDic as Uint8Array)
  proofer = p
  const t2 = performance.now()
  scope.postMessage({ t: 'ready', ms: t2 - t0, fetchMs: t1 - t0, parseMs: t2 - t1 })
}

scope.onmessage = (e) => {
  const m = e.data
  if (m.t === 'init') {
    load(m.base).catch((err: unknown) => scope.postMessage({ t: 'failed', error: String(err) }))
  } else if (m.t === 'check') {
    const t0 = performance.now()
    const results: [number, Uint32Array][] = []
    for (const [key, text] of m.items)
      results.push([key, proofer?.misspelled(text) ?? new Uint32Array(0)])
    scope.postMessage(
      { t: 'checked', id: m.id, results, ms: performance.now() - t0 },
      results.map(([, r]) => r.buffer),
    )
  } else if (m.t === 'suggest') {
    const t0 = performance.now()
    const words = proofer?.suggest(m.word, m.n) ?? []
    scope.postMessage({ t: 'suggested', id: m.id, words, ms: performance.now() - t0 })
  }
}
