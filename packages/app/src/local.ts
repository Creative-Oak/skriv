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

export class Local {
  state: LocalState = 'idle'
  /** The last snapshot's size and time, and the last write's time (for measuring). */
  stats = { snapshotMs: 0, snapshotBytes: 0, writeMs: 0, writes: 0 }
  private rec: Rec | null = null
  private timer = 0
  private idle = 0
  private dirty = false
  private chain: Promise<void> = Promise.resolve()
  private asked = false
  /** Another tab has the same document open: every write carries the base (see `shared`). */
  private sharing = false
  private noted = false
  /** The record of the document just opened is settled (it may turn out to be an entry already in the list). */
  private opening: Promise<unknown> = Promise.resolve()

  private constructor(
    private readonly store: Store | null,
    private readonly session: Session,
    private readonly hooks: Hooks,
  ) {
    if (!store) this.state = 'off'
    addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') this.flush()
    })
    addEventListener('pagehide', () => this.flush())
  }

  static async create(session: Session, hooks: Hooks): Promise<Local> {
    return new Local(await Store.open(), session, hooks)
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
    this.noted = false
    this.sharing = false
    this.opening = Promise.resolve()
    const now = Date.now()
    const store = this.store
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
      else if (this.rec === rec && !this.dirty) this.set('stored')
    })
    this.set('idle')
  }

  /** The session's document was edited: keep it a second after the last edit. */
  edited(): void {
    if (!this.rec) return
    this.dirty = true
    if (!this.store) {
      if (!this.noted) this.note()
      return
    }
    // Until the next write lands, the browser copy is behind the document.
    if (this.state === 'stored') this.set('idle')
    clearTimeout(this.timer)
    this.timer = setTimeout(() => this.whenIdle(), DEBOUNCE_MS) as unknown as number
  }

  /** Write what is pending now (the tab is hidden, the page is going away, another document opens). */
  flush(): void {
    if (this.dirty) this.snapshotNow()
  }

  /**
   * The document was saved to its file (or as a download): the saved bytes are
   * the baseline now. `rebased`: the core adopted them as its own baseline
   * (`Session.rebased`), so a snapshot taken from now on belongs to them.
   */
  saved(bytes: Uint8Array, handle: unknown, rebased: boolean): void {
    const rec = this.rec
    const store = this.store
    this.cancel()
    this.dirty = false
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
        this.set('stored')
        // The store holds the saved bytes: that is the base when rebased.
        rec.storedIsBase = rebased
      } else rec.storedIsBase = !rebased
    })
  }

  // ---------------------------------------------------------- internals

  private cancel(): void {
    clearTimeout(this.timer)
    if (this.idle && 'cancelIdleCallback' in window) cancelIdleCallback(this.idle)
    this.idle = 0
  }

  /** Snapshotting is one synchronous call into the core: do it when the browser has nothing else to do. */
  private whenIdle(): void {
    if ('requestIdleCallback' in window) {
      this.idle = requestIdleCallback(() => this.snapshotNow(), { timeout: 2000 })
    } else {
      this.snapshotNow()
    }
  }

  private snapshotNow(): void {
    this.cancel()
    const rec = this.rec
    const store = this.store
    if (!rec || !store || !this.dirty || !this.session.edited()) {
      this.dirty = false
      return
    }
    this.dirty = false
    const t0 = performance.now()
    let snapshot: Uint8Array
    try {
      snapshot = this.session.snapshot()
    } catch (e) {
      this.fail(e)
      return
    }
    this.stats.snapshotMs = performance.now() - t0
    this.stats.snapshotBytes = snapshot.length
    const now = Date.now()
    const odt = rec.storedIsBase && !this.sharing ? undefined : rec.base
    rec.storedIsBase = true
    void this.run(async () => {
      const t1 = performance.now()
      rec.meta = {
        ...rec.meta,
        editedAt: now,
        unsaved: true,
        size: rec.base.length + snapshot.length,
      }
      await store.put({ meta: rec.meta, odt, snapshot })
      this.stats.writeMs = performance.now() - t1
      this.stats.writes++
    }).then((ok) => {
      if (ok) {
        this.set('stored')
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
    const full = e instanceof DOMException && e.name === 'QuotaExceededError'
    this.set('failed')
    this.hooks.note(
      full
        ? 'Browserens lager er fuldt. Gem filen, så ændringerne ikke går tabt.'
        : 'Kunne ikke gemme i browseren. Gem filen, så ændringerne ikke går tabt.',
    )
  }

  private note(): void {
    this.noted = true
    this.hooks.note('Browseren kan ikke gemme her. Gem filen, så ændringerne ikke går tabt.')
  }

  private set(s: LocalState): void {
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
