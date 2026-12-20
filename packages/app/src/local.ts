// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Local-first: the open document is kept in the browser as it is edited, so
// a reload or a crash loses nothing. After the last edit (a second later),
// when the tab is hidden and when the page goes away, the core's snapshot of
// the document is written to IndexedDB next to the original ODT (`store.ts`).
// Opening a document from there restores both. Saving to the file makes the
// saved bytes the stored ODT and drops the snapshot; the core adopts the saved
// bytes as its baseline too (`Session.rebased`), so later snapshots belong to
// them and the stored ODT never has to be written again.
//
// Nothing here may get in the way of typing: the snapshot is taken when the
// browser is idle, and every failure (no IndexedDB, a full disk, private
// mode) becomes a quiet note while editing carries on.

import type { Session } from '@skriv/core'
import type { Scope } from './scope'
import { type Meta, Store, type Stored, sha256 } from './store'

/** `off`: no store at all; `failed`: the last write failed; `stored`: the last write succeeded. */
export type LocalState = 'idle' | 'stored' | 'failed' | 'off'

export interface Hooks {
  /** The browser copy's state changed. */
  status(state: LocalState): void
  /** A quiet message for the status row. */
  note(msg: string): void
}

/** A document the app has just opened. */
export interface Opened {
  name: string
  title: string
  /** The bytes the core opened. */
  odt: Uint8Array
  handle: unknown
  /** Set when it was restored from the store: its record is kept. */
  restored?: Stored | undefined
  /** Keyed mode: SHA-256 of the file the host gave (recovery only applies to that very file). */
  origin?: string
}

export interface LocalOptions {
  scope: Scope
  /**
   * Keyed mode, for a host that gives the document an id: one record, under
   * that id, and only while there is something to recover: no list of
   * documents, no copy of a document nobody has edited, and the record goes
   * when the host has the saved file. Without an id there is no recovery in
   * an embed at all (the caller doesn't make a `Local`).
   */
  id?: string
  /** No browser copy at all, and nothing said about it (an embed without a document id). */
  disabled?: boolean
}

/** The document in the session: its record, and the bytes its snapshot belongs to. */
interface Rec {
  meta: Meta
  /** The ODT the session was opened from: a snapshot is only valid with it. */
  base: Uint8Array
  /** The stored ODT is `base` (after a save the core couldn't rebase on, it is the saved file instead). */
  storedIsBase: boolean
}

const DEBOUNCE_MS = 1000
/**
 * Typing without a pause (a held key, dictation, an IME streaming text) must
 * not hold the snapshot back for ever: this long after the first unsaved
 * edit, it is taken whatever the typing is doing.
 */
export const MAX_WAIT_MS = 8000

/** When the snapshot timer fires: after the pause, but no later than `MAX_WAIT_MS` after the first edit. */
export function snapshotDelay(since: number, now: number): number {
  return Math.max(0, Math.min(DEBOUNCE_MS, MAX_WAIT_MS - (now - since)))
}

export class Local {
  state: LocalState = 'idle'
  /** The last snapshot's size and time, and the last write's time (for measuring). */
  stats = { snapshotMs: 0, snapshotBytes: 0, writeMs: 0, writes: 0 }
  private rec: Rec | null = null
  private timer = 0
  private cancelIdle: (() => void) | null = null
  private dirty = false
  /** Keyed mode: a save has been handed to the host and not yet confirmed delivered. */
  private awaitingDelivery = false
  /** When the oldest edit that is not in a snapshot was made (ms). */
  private dirtySince = 0
  /** Counts every edit: a save is of the count it started at, and edits made while it ran stay unsaved. */
  private gen = 0
  private chain: Promise<void> = Promise.resolve()
  private asked = false
  /** Another tab has the same document open: every write carries the base (see `shared`). */
  private sharing = false
  private noted = false
  /** The record of the document just opened is settled (it may turn out to be an entry already in the list). */
  private opening: Promise<unknown> = Promise.resolve()

  private readonly key: string | undefined
  private closed = false
  private flushing = false
  /** The core trapped: nothing more is read from it or written, what the store has is what there is. */
  private halted = false

  private constructor(
    private readonly store: Store | null,
    private readonly session: Session,
    private readonly hooks: Hooks,
    private readonly opts: LocalOptions,
  ) {
    this.key = opts.id
    if (!store) this.state = 'off'
    const { scope } = opts
    scope.on(scope.document, 'visibilitychange', () => {
      if (scope.document.visibilityState === 'hidden') this.flush()
    })
    scope.on(scope.window, 'pagehide', () => this.flush())
    scope.onDispose(() => this.close())
  }

  static async create(session: Session, hooks: Hooks, opts: LocalOptions): Promise<Local> {
    return new Local(opts.disabled ? null : await Store.open(), session, hooks, opts)
  }

  /**
   * The editor is being destroyed: what is pending is written, then the
   * database is let go of. Nothing is written after this.
   */
  private close(): void {
    if (this.closed) return
    this.flush()
    this.closed = true
    this.cancel()
    // Writes already started finish first; the connection closes behind them.
    const store = this.store
    void this.chain.then(() => store?.close())
  }

  /**
   * The core is dead (see `crash.ts`): stop reading snapshots from it. What
   * is already in the browser copy stays as it is, and is what a reload
   * recovers; writes already started still finish.
   */
  halt(): void {
    this.halted = true
    this.dirty = false
    this.awaitingDelivery = false
    this.cancel()
  }

  /**
   * A record whose snapshot would not open: keep a copy under an id of its
   * own (never dropped from the list: it is marked unsaved) and, in keyed
   * mode, take the original away so the next mount does not meet it again.
   * Without a key the record stays where it is, listed, as it was. Returns
   * whether the copy is safe.
   */
  async setAside(stored: Stored): Promise<boolean> {
    const store = this.store
    if (!store) return false
    if (!this.key) return true
    const id = `${stored.meta.id}~${Date.now()}`
    const meta: Meta = {
      ...stored.meta,
      id,
      name: `${stored.meta.name} (could not be restored)`,
      unsaved: true,
    }
    return this.run(async () => {
      await store.put({ meta, odt: stored.odt, snapshot: stored.snapshot })
      await store.remove(stored.meta.id)
    })
  }

  /**
   * Keyed mode: the edits a crash or a closed tab left, if they belong to
   * this very file (`file`: the bytes the host gave now). A record made
   * from another version of the file is stale: it is dropped.
   */
  async recover(file: Uint8Array): Promise<Stored | null> {
    const id = this.key
    if (!id || !this.store) return null
    const stored = await this.load(id)
    if (!stored) return null
    const origin = await sha256(file)
    if (stored.meta.origin === origin && (stored.snapshot || stored.meta.unsaved)) return stored
    await this.remove(id)
    return null
  }

  /**
   * The open document's record in the browser copy: what tabs with the same
   * document share. Known once the record is settled: opening the same file
   * again takes the entry that is in the list already.
   */
  async docKey(): Promise<string | null> {
    const rec = this.rec
    await this.opening
    return rec && this.rec === rec ? rec.meta.id : null
  }

  /**
   * Another tab has the same document open. Each of them writes snapshots
   * into the one record, and one may save the file (new base bytes) while
   * the others don't know: so from now on every snapshot is written with
   * the bytes it belongs to, and a record is never a base of one and a
   * snapshot of another.
   */
  shared(): void {
    this.sharing = true
    if (this.rec) this.rec.storedIsBase = false
  }

  /** Another tab saved the file: the stored bytes aren't ours any more. */
  baseChanged(): void {
    this.shared()
  }

  /** The number of edits so far; give it back to `saved`/`delivered` as it was when the bytes were made. */
  get generation(): number {
    return this.gen
  }

  /** Whether edits are being kept in the browser (so leaving loses nothing). */
  safe(): boolean {
    return this.store !== null && this.state !== 'failed'
  }

  // --------------------------------------------------------- the list

  async list(): Promise<Meta[]> {
    if (!this.store) return []
    try {
      return await this.store.list()
    } catch {
      return []
    }
  }

  async load(id: string): Promise<Stored | null> {
    if (!this.store) return null
    try {
      return await this.store.load(id)
    } catch {
      return null
    }
  }

  async remove(id: string): Promise<boolean> {
    if (!this.store) return false
    try {
      await this.store.remove(id)
      return true
    } catch {
      return false
    }
  }

  // ---------------------------------------------------- the open document

  /** A document was opened in the session: start keeping it. */
  begin(o: Opened): void {
    this.cancel()
    this.dirty = false
    this.awaitingDelivery = false
    this.noted = false
    this.sharing = false
    this.opening = Promise.resolve()
    const now = Date.now()
    const store = this.store
    if (this.key) {
      // Nothing is written until the first edit: then the base and the snapshot.
      const meta: Meta = o.restored
        ? { ...o.restored.meta, openedAt: now }
        : {
            id: this.key,
            name: o.name,
            title: o.title,
            openedAt: now,
            editedAt: null,
            savedAt: null,
            unsaved: false,
            hash: '',
            size: o.odt.length,
            ...(o.origin ? { origin: o.origin } : {}),
          }
      this.rec = { meta, base: o.odt, storedIsBase: !!o.restored }
      this.set(store ? (o.restored ? 'stored' : 'idle') : 'off')
      return
    }
    if (o.restored) {
      const meta: Meta = { ...o.restored.meta, openedAt: now }
      if (o.handle) meta.handle = o.handle
      const rec: Rec = { meta, base: o.odt, storedIsBase: true }
      this.rec = rec
      if (store) void this.run(() => store.putMeta(rec.meta))
      this.set(store ? 'stored' : 'off')
      return
    }
    const rec: Rec = {
      meta: {
        id: crypto.randomUUID(),
        name: o.name,
        title: o.title,
        openedAt: now,
        editedAt: null,
        savedAt: null,
        unsaved: false,
        hash: '',
        size: o.odt.length,
        handle: o.handle ?? undefined,
      },
      base: o.odt,
      storedIsBase: true,
    }
    this.rec = rec
    if (!store) {
      this.set('off')
      this.note()
      return
    }
    const opening = this.run(async () => {
      rec.meta.hash = await sha256(o.odt)
      // The same file again, with nothing unsaved in the list: one entry.
      const same = (await store.list()).find((m) => m.hash === rec.meta.hash && !m.unsaved)
      if (same) {
        rec.meta = { ...same, openedAt: now, title: o.title, handle: o.handle ?? same.handle }
        await store.putMeta(rec.meta)
        return
      }
      await store.put({ meta: rec.meta, odt: o.odt })
      await store.prune()
    })
    this.opening = opening
    void opening.then((ok) => {
      if (!ok) rec.storedIsBase = false
      else if (this.rec === rec && !this.dirty && rec.storedIsBase) this.set('stored')
    })
    this.set('idle')
  }

  /** The session's document was edited: keep it a second after the last edit. */
  edited(): void {
    if (this.halted || this.closed) return
    this.gen++
    if (!this.rec) return
    if (!this.dirty) this.dirtySince = performance.now()
    this.dirty = true
    if (!this.store) {
      if (!this.noted) this.note()
      return
    }
    // Until the next write lands, the browser copy is behind the document.
    if (this.state === 'stored') this.set('idle')
    clearTimeout(this.timer)
    this.timer = setTimeout(
      () => this.whenIdle(),
      snapshotDelay(this.dirtySince, performance.now()),
    ) as unknown as number
  }

  /** Write what is pending now (the tab is hidden, the page is going away, another document opens). */
  flush(): void {
    if ((!this.dirty && !this.awaitingDelivery) || this.halted) return
    this.flushing = true
    try {
      this.snapshotNow()
    } finally {
      this.flushing = false
    }
  }

  /**
   * The document was saved to its file (or as a download): the saved bytes are
   * the baseline now. `rebased`: the core adopted them as its own baseline
   * (`Session.rebased`), so a snapshot taken from now on belongs to them.
   */
  saved(bytes: Uint8Array, handle: unknown, rebased: boolean, gen = this.gen): void {
    const rec = this.rec
    const store = this.store
    // Edits made while the save ran (`gen`: the count when its bytes were made) are not in the file.
    const raced = gen !== this.gen
    this.awaitingDelivery = false
    if (!raced) {
      this.cancel()
      this.dirty = false
    }
    if (!rec || !store) return
    // Rebased: the saved file is the base the next snapshot belongs to.
    if (rebased) rec.base = bytes
    rec.storedIsBase = false
    this.set('idle')
    const now = Date.now()
    void this.run(async () => {
      const hash = await sha256(bytes)
      rec.meta = {
        ...rec.meta,
        savedAt: now,
        unsaved: false,
        hash,
        size: bytes.length,
      }
      if (handle) rec.meta.handle = handle
      await store.put({ meta: rec.meta, odt: bytes, snapshot: null })
    }).then((ok) => {
      if (ok) {
        if (this.rec === rec && gen === this.gen) this.set('stored')
        // The store holds the saved bytes: that is the base when rebased.
        rec.storedIsBase = rebased
      } else rec.storedIsBase = !rebased
    })
    if (raced) this.soon()
  }

  /**
   * Keyed mode: the core has just made `odt` (a save, which may not reach
   * the host): if it adopted them as its baseline (`rebased`), the next
   * snapshot belongs to them, whether the host takes the file or not.
   */
  rebase(odt: Uint8Array, rebased: boolean): void {
    const rec = this.rec
    if (!rec) return
    if (this.key) this.awaitingDelivery = true
    if (!rebased) return
    rec.base = odt
    rec.storedIsBase = false
  }

  /**
   * Keyed mode: the host has the saved file (`origin`: its SHA-256). Nothing
   * is left to recover, so the record goes; a later edit writes a new one.
   */
  delivered(origin: string, gen = this.gen): void {
    this.awaitingDelivery = false
    if (this.closed) return
    const rec = this.rec
    const store = this.store
    const id = this.key
    if (!rec || !store || !id) return
    rec.storedIsBase = false
    if (gen !== this.gen) {
      // Edits were made while the host took the file: they exist only here, so the record stays
      // (with what it has) and a snapshot of them follows at once.
      rec.meta = { ...rec.meta, origin, unsaved: true }
      this.set('idle')
      this.soon()
      return
    }
    this.cancel()
    this.dirty = false
    rec.meta = { ...rec.meta, origin, unsaved: false, savedAt: Date.now(), editedAt: null }
    this.set('idle')
    void this.run(() => store.remove(id))
  }

  /**
   * Keyed mode: a save could not reach the host. The document as it was
   * saved (the base, and edits since go on top as snapshots) is kept, so a
   * crash now does not lose what the person has but the host does not.
   */
  undelivered(): void {
    this.awaitingDelivery = false
    if (this.closed) return
    const rec = this.rec
    const store = this.store
    if (!rec || !store) return
    const now = Date.now()
    rec.storedIsBase = true
    // From the session, not from `dirty`: a save that raced with typing cleared nothing it should not have.
    const snapshot = !this.halted && this.session.edited() ? this.session.snapshot() : null
    this.dirty = false
    rec.meta = { ...rec.meta, editedAt: now, unsaved: true, size: rec.base.length }
    const meta = rec.meta
    const base = rec.base
    void this.run(() => store.put({ meta, odt: base, snapshot })).then((ok) => {
      if (ok && !this.closed) this.set('stored')
    })
  }

  // ---------------------------------------------------------- internals

  /** A snapshot as soon as the browser is idle (after a save that edits raced with). */
  private soon(): void {
    if (this.halted || this.closed) return
    this.dirty = true
    clearTimeout(this.timer)
    this.whenIdle()
  }

  private cancel(): void {
    clearTimeout(this.timer)
    this.cancelIdle?.()
    this.cancelIdle = null
  }

  /** Snapshotting is one synchronous call into the core: do it when the browser has nothing else to do. */
  private whenIdle(): void {
    if (this.cancelIdle || this.halted || this.closed) return
    if ('requestIdleCallback' in window) {
      const id = requestIdleCallback(
        () => {
          this.cancelIdle = null
          this.snapshotNow()
        },
        { timeout: 2000 },
      )
      this.cancelIdle = () => cancelIdleCallback(id)
    } else if (typeof MessageChannel !== 'undefined') {
      const ch = new MessageChannel()
      let alive = true
      ch.port1.onmessage = () => {
        if (!alive) return
        alive = false
        this.cancelIdle = null
        ch.port1.close()
        ch.port2.close()
        this.snapshotNow()
      }
      ch.port2.postMessage(null)
      this.cancelIdle = () => {
        alive = false
        ch.port1.onmessage = null
        ch.port1.close()
        ch.port2.close()
      }
    } else {
      const raf = requestAnimationFrame(() => {
        this.cancelIdle = null
        this.snapshotNow()
      })
      this.cancelIdle = () => cancelAnimationFrame(raf)
    }
  }

  private snapshotNow(): void {
    this.cancel()
    const rec = this.rec
    const store = this.store
    if (this.closed && !this.flushing) return
    if (this.halted) return
    if (!rec || !store || (!this.dirty && !this.awaitingDelivery)) {
      this.dirty = false
      return
    }
    const generation = this.gen
    const edited = this.dirty || this.session.edited()
    this.dirty = false
    const t0 = performance.now()
    let snapshot: Uint8Array | null = null
    if (edited) {
      try {
        snapshot = this.session.snapshot()
      } catch (e) {
        this.fail(e)
        return
      }
      this.stats.snapshotMs = performance.now() - t0
      this.stats.snapshotBytes = snapshot.length
    }
    const now = Date.now()
    const odt = rec.storedIsBase && !this.sharing && !this.awaitingDelivery ? undefined : rec.base
    rec.storedIsBase = true
    void this.run(async () => {
      const t1 = performance.now()
      rec.meta = {
        ...rec.meta,
        editedAt: now,
        unsaved: true,
        size: rec.base.length + (snapshot?.length ?? 0),
      }
      await store.put({ meta: rec.meta, odt, snapshot })
      this.stats.writeMs = performance.now() - t1
      this.stats.writes++
    }).then((ok) => {
      if (ok) {
        if (this.rec === rec && generation === this.gen && !this.dirty) this.set('stored')
        this.persist()
      } else if (odt) rec.storedIsBase = false
    })
  }

  /** Writes one after another, so a later snapshot never lands before an earlier one. */
  private run(job: () => Promise<void>): Promise<boolean> {
    const p = this.chain.then(job).then(
      () => true,
      (e: unknown) => {
        this.fail(e)
        return false
      },
    )
    this.chain = p.then(() => undefined)
    return p
  }

  private fail(e: unknown): void {
    if (this.closed) return
    const full = e instanceof DOMException && e.name === 'QuotaExceededError'
    this.set('failed')
    this.hooks.note(
      full
        ? 'Browser storage is full. Save the file so your changes are not lost.'
        : 'Could not save in browser storage. Save the file so your changes are not lost.',
    )
  }

  private note(): void {
    this.noted = true
    if (this.opts.disabled || this.closed) return
    this.hooks.note('Browser cannot save here. Save the file so your changes are not lost.')
  }

  private set(s: LocalState): void {
    if (this.closed) return
    this.state = s
    this.hooks.status(s)
  }

  /** Ask once for storage the browser won't clear. Chromium decides quietly; others are left alone. */
  private persist(): void {
    if (this.asked || !('showOpenFilePicker' in window)) return
    this.asked = true
    void navigator.storage?.persist?.().catch(() => undefined)
  }
}
