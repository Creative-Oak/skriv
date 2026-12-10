// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The proofing worker: loads @skriv/proofing (wasm) and the Danish and
// English dictionaries, then checks paragraphs and makes suggestions on
// request. The page never waits for it (ADR 0009: Danish suggestions can
// take seconds).

import init, { Proofer } from '@skriv/proofing'
import type { FromWorker, GrammarIssue, ToWorker } from './protocol'

const scope = self as unknown as {
  postMessage(m: FromWorker, transfer?: Transferable[]): void
  onmessage: ((e: MessageEvent<ToWorker>) => void) | null
}
let proofer: Proofer | null = null
/** The personal dictionary, kept for when the dictionaries have loaded. */
let personal: string[] = []

async function load(base: string, wasm?: string): Promise<void> {
  const t0 = performance.now()
  const get = async (file: string) => {
    const r = await fetch(`${base}dicts/${file}`)
    if (!r.ok) throw new Error(`${file}: ${r.status}`)
    return new Uint8Array(await r.arrayBuffer())
  }
  const [, daAff, daDic, enAff, enDic] = await Promise.all([
    wasm ? init({ module_or_path: wasm }) : init(),
    get('da_DK.aff'),
    get('da_DK.dic'),
    get('en_US.aff'),
    get('en_US.dic'),
  ])
  const t1 = performance.now()
  const p = new Proofer()
  try {
    p.load('da', daAff as Uint8Array, daDic as Uint8Array)
    p.load('en', enAff as Uint8Array, enDic as Uint8Array)
    p.set_personal(personal)
  } catch (err) {
    p.free()
    throw err
  }
  proofer = p
  const t2 = performance.now()
  scope.postMessage({ t: 'ready', ms: t2 - t0, fetchMs: t1 - t0, parseMs: t2 - t1 })
}

/** An exception as text for the page. */
const errorText = (err: unknown): string =>
  err instanceof Error ? `${err.name}: ${err.message}` : String(err)

/**
 * Check the items of a request. An item that throws (a wasm trap, which a
 * Rust panic is, leaves the instance unusable) ends the request: it is
 * answered with no flags so it is not asked for again, those after it are
 * left out for the page to ask again of the replacement worker, and `crashed`
 * tells the page to replace this one.
 */
function check(m: Extract<ToWorker, { t: 'check' }>): void {
  const t0 = performance.now()
  const results: [number, Uint32Array, GrammarIssue[]][] = []
  let crashed: string | undefined
  for (const [key, text, runs] of m.items) {
    try {
      const r = Uint32Array.from(runs)
      const grammar = proofer?.grammar(text, r) ?? '[]'
      results.push([
        key,
        proofer?.misspelled_in(text, r) ?? new Uint32Array(0),
        grammar === '[]' ? [] : (JSON.parse(grammar) as GrammarIssue[]),
      ])
    } catch (err) {
      results.push([key, new Uint32Array(0), []])
      crashed = errorText(err)
      proofer = null
      break
    }
  }
  scope.postMessage(
    {
      t: 'checked',
      id: m.id,
      results,
      ms: performance.now() - t0,
      ...(crashed ? { crashed } : {}),
    },
    results.map(([, r]) => r.buffer),
  )
}

function suggest(m: Extract<ToWorker, { t: 'suggest' }>): void {
  const t0 = performance.now()
  try {
    const words = proofer?.suggest_in(m.word, m.n, m.mode) ?? []
    scope.postMessage({ t: 'suggested', id: m.id, words, ms: performance.now() - t0 })
  } catch (err) {
    proofer = null
    scope.postMessage({
      t: 'suggested',
      id: m.id,
      words: [],
      ms: performance.now() - t0,
      crashed: errorText(err),
    })
  }
}

scope.onmessage = (e) => {
  const m = e.data
  if (m.t === 'init') {
    load(m.base, m.wasm).catch((err: unknown) =>
      scope.postMessage({ t: 'failed', error: String(err) }),
    )
  } else if (m.t === 'words') {
    personal = m.words
    try {
      proofer?.set_personal(personal)
    } catch (err) {
      console.warn(`proofing: ${errorText(err)}`)
    }
  } else if (m.t === 'check') {
    check(m)
  } else if (m.t === 'suggest') {
    suggest(m)
  }
}
