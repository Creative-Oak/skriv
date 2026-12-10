// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The document as a replica: what the sync (`collab.ts`, `tabs.ts`) asks of
// the core: the version, the updates since a version, the local commits as
// they are made, and taking in a remote update with the local selection kept
// where the text it was in went.

import type { EditorContext } from './collab-api'
import type { Outcome, Pos } from './core'

/** What the core says of a batch: newer builds also count the updates taken in, and flag ones that wait for others. */
type Imported = Outcome & { applied?: number; pending?: boolean }

export class Replica {
  /** The last batch left updates waiting for ones this copy lacks (a catch-up is due). */
  gap = false

  constructor(readonly ctx: EditorContext) {
    ctx.session.sync_start()
  }

  stop(): void {
    try {
      this.ctx.session.sync_stop()
    } catch {
      // Core may already be dead or disposed during teardown.
    }
  }

  /** What this copy has: an encoded version vector. */
  version(): Uint8Array {
    return this.ctx.session.sync_version()
  }

  /** What a copy at `version` lacks. */
  since(version: Uint8Array): Uint8Array {
    return this.ctx.session.sync_updates_since(version)
  }

  /** The local commits since the last call, one update each. */
  take(): Uint8Array[] {
    const framed = this.ctx.session.sync_take()
    const out: Uint8Array[] = []
    let at = 0
    while (at + 4 <= framed.length) {
      const n = new DataView(framed.buffer, framed.byteOffset + at, 4).getUint32(0, true)
      out.push(framed.slice(at + 4, at + 4 + n))
      at += 4 + n
    }
    return out
  }

  /**
   * Take in an update from someone else and draw what changed. The local
   * selection follows the text (it is a Loro cursor while the update goes
   * in). False when the update was damaged.
   */
  apply(update: Uint8Array): boolean {
    return this.applyAll([update])
  }

  /**
   * Take in several updates that arrived together (a frame's worth): they go
   * into the core one at a time (Loro's batch import would empty the undo
   * stack), and the view is drawn once. False when an update was damaged: the
   * ones before it are in the core all the same, so the view is drawn for them
   * too, and the caller should ask the service for what is missing.
   */
  applyAll(updates: Uint8Array[]): boolean {
    const { ctx } = this
    const s = ctx.session
    const sel = ctx.selection()
    const a = s.sync_cursor(sel.anchor[0], sel.anchor[1])
    const h = s.sync_cursor(sel.head[0], sel.head[1])
    const only = updates.length === 1 ? updates[0] : undefined
    const t0 = performance.now()
    let json: string
    if (only) json = s.sync_import(only)
    else {
      const size = updates.reduce((n, u) => n + 4 + u.length, 0)
      const framed = new Uint8Array(size)
      let at = 0
      for (const u of updates) {
        new DataView(framed.buffer).setUint32(at, u.length, true)
        framed.set(u, at + 4)
        at += 4 + u.length
      }
      json = s.sync_import_batch(framed)
    }
    const out = JSON.parse(json) as Imported
    const t1 = performance.now()
    this.gap = out.pending === true
    // Updates that went in before a damaged one changed the document: draw them (an older core
    // reports nothing for those, and then there is nothing to draw).
    const progressed = (out.dirty?.length ?? 0) > 0 || !!out.structural
    if (!out.ok && !progressed) return false
    // Nothing new in it (an update seen before).
    if (out.ok && out.dirty.length === 0 && !out.structural) return true
    ctx.applyRemote(out)
    // What the last remote edit cost: the core (import, derive, layout), then the view.
    performance.measure('skriv:remote:core', { start: t0, end: t1 })
    performance.measure('skriv:remote:view', { start: t1, end: performance.now() })
    const where = (c: Uint8Array, was: Pos): Pos => {
      const p = c.length ? s.sync_locate(c) : []
      return p.length === 2 ? [p[0] as number, p[1] as number] : was
    }
    const anchor = where(a, sel.anchor)
    const head = where(h, sel.head)
    ctx.select(anchor, head, false)
    return out.ok
  }
}

const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'

/** Base64 (standard alphabet, padded). */
export function toBase64(bytes: Uint8Array): string {
  let out = ''
  for (let i = 0; i < bytes.length; i += 3) {
    const n = ((bytes[i] ?? 0) << 16) | ((bytes[i + 1] ?? 0) << 8) | (bytes[i + 2] ?? 0)
    out += B64[(n >> 18) & 63] ?? ''
    out += B64[(n >> 12) & 63] ?? ''
    out += i + 1 < bytes.length ? (B64[(n >> 6) & 63] ?? '') : '='
    out += i + 2 < bytes.length ? (B64[n & 63] ?? '') : '='
  }
  return out
}

export function fromBase64(text: string): Uint8Array {
  const clean = text.replace(/-/g, '+').replace(/_/g, '/').replace(/=+$/, '')
  const out = new Uint8Array(Math.floor((clean.length * 3) / 4))
  let bits = 0
  let acc = 0
  let at = 0
  for (const c of clean) {
    const v = B64.indexOf(c)
    if (v < 0) return new Uint8Array(0)
    acc = (acc << 6) | v
    bits += 6
    if (bits >= 8) {
      bits -= 8
      out[at++] = (acc >> bits) & 255
    }
  }
  return out.slice(0, at)
}
