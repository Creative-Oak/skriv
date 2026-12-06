// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The browser's copy of the documents: what makes skriv local-first. For
// each document that was opened, the original ODT, the latest snapshot of
// the document's state (the CRDT, see `Session.snapshot`) and, where the
// browser gave one, the handle of the file it came from. IndexedDB, no
// dependencies. Every call may fail (private mode, a full disk, a blocked
// database); callers carry on without the store when it does.
//
// Three object stores: `meta` (small: what the start screen lists, read
// all at once), `odt` and `snap` (the bytes, read only when one document
// is opened, written separately so an autosave touches only the snapshot).

const DB_NAME = 'skriv'
const DB_VERSION = 1

/** What the start screen lists, and what autosave keeps current. */
export interface Meta {
  id: string
  /** The file's name, as opened. */
  name: string
  title: string
  openedAt: number
  /** The last edit that was stored; null when none. */
  editedAt: number | null
  /** The last save to the file (or as a download); null when none. */
  savedAt: number | null
  /** Edits that the file on disk doesn't have. */
  unsaved: boolean
  /** SHA-256 of the stored ODT, in hex. */
  hash: string
  /** Bytes stored for this document (ODT plus snapshot). */
  size: number
  /** The file it came from (Chromium); structured-cloned by IndexedDB. */
  handle?: unknown
  /**
   * Embedded editor only: SHA-256 of the file the host gave when editing
   * started (or last delivered). A record is only recovered for that file.
   */
  origin?: string
}

export interface Stored {
  meta: Meta
  odt: Uint8Array
  /** The state with unsaved edits; null when the ODT is the whole truth. */
  snapshot: Uint8Array | null
}

/** What to write: `odt` only when the stored one changes; `snapshot` null clears it. */
export interface Write {
  meta: Meta
  odt?: Uint8Array | undefined
  snapshot?: Uint8Array | null
}

/** Clean documents kept in the list; documents with unsaved edits are never dropped. */
export const KEEP = 12

const done = <T>(r: IDBRequest<T>): Promise<T> =>
  new Promise((ok, fail) => {
    r.onsuccess = () => ok(r.result)
    r.onerror = () => fail(r.error ?? new Error('IndexedDB'))
  })

const finished = (tx: IDBTransaction): Promise<void> =>
  new Promise((ok, fail) => {
    tx.oncomplete = () => ok()
    tx.onerror = () => fail(tx.error ?? new Error('IndexedDB'))
    tx.onabort = () => fail(tx.error ?? new Error('IndexedDB: afbrudt'))
  })

/** A copy that owns its bytes (structured clone of a view into wasm memory is fine, but be explicit). */
const own = (b: Uint8Array): Uint8Array => b.slice()

export async function sha256(bytes: Uint8Array): Promise<string> {
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes as BufferSource))
  return Array.from(d, (x) => x.toString(16).padStart(2, '0')).join('')
}

/** Open the database, creating or completing its stores. */
function openDb(): Promise<IDBDatabase> {
  return new Promise<IDBDatabase>((ok, fail) => {
    const req = indexedDB.open(DB_NAME, DB_VERSION)
    let settled = false
    req.onupgradeneeded = () => {
      const db = req.result
      // Whatever is missing is made, so a later version only has to add to this.
      if (!db.objectStoreNames.contains('meta')) db.createObjectStore('meta', { keyPath: 'id' })
      if (!db.objectStoreNames.contains('odt')) db.createObjectStore('odt')
      if (!db.objectStoreNames.contains('snap')) db.createObjectStore('snap')
    }
    req.onsuccess = () => {
      // Given up on while another tab held the old version: the connection is not wanted now.
      if (settled) return req.result.close()
      settled = true
      ok(req.result)
    }
    req.onerror = () => {
      if (settled) return
      settled = true
      fail(req.error ?? new Error('IndexedDB'))
    }
    req.onblocked = () => {
      if (settled) return
      settled = true
      fail(new Error('IndexedDB: blokeret'))
    }
  })
}

export class Store {
  private closed = false

  private constructor(private db: IDBDatabase | null) {
    this.watch(db)
  }

  /** Open (or create) the database; null when the browser won't give one. */
  static async open(): Promise<Store | null> {
    try {
      return new Store(await openDb())
    } catch {
      return null
    }
  }

  /**
   * Another tab upgrading the schema, or the browser clearing the site, makes
   * the connection close itself: the next call opens it again.
   */
  private watch(db: IDBDatabase | null): void {
    if (!db) return
    db.onversionchange = () => {
      db.close()
      if (this.db === db) this.db = null
    }
    db.onclose = () => {
      if (this.db === db) this.db = null
    }
  }

  /** The connection, opened again if it was let go of (and the store is still in use). */
  private async conn(): Promise<IDBDatabase> {
    if (this.closed) throw new Error('IndexedDB: lukket')
    if (!this.db) {
      const db = await openDb()
      if (this.closed) {
        db.close()
        throw new Error('IndexedDB: lukket')
      }
      // Another call may have reopened it meanwhile: one connection is kept.
      if (this.db) db.close()
      else {
        this.db = db
        this.watch(db)
      }
    }
    return this.db
  }

  /** Let go of the connection (the editor was destroyed). */
  close(): void {
    this.closed = true
    this.db?.close()
    this.db = null
  }

  /** Every document's meta, the most recently touched first. */
  async list(): Promise<Meta[]> {
    const tx = (await this.conn()).transaction('meta', 'readonly')
    const all = (await done(tx.objectStore('meta').getAll())) as Meta[]
    return all.sort((a, b) => touched(b) - touched(a))
  }

  async load(id: string): Promise<Stored | null> {
    const tx = (await this.conn()).transaction(['meta', 'odt', 'snap'], 'readonly')
    const [meta, odt, snap] = await Promise.all([
      done(tx.objectStore('meta').get(id)) as Promise<Meta | undefined>,
      done(tx.objectStore('odt').get(id)) as Promise<Uint8Array | undefined>,
      done(tx.objectStore('snap').get(id)) as Promise<Uint8Array | undefined>,
    ])
    if (!meta || !odt) return null
    return { meta, odt, snapshot: snap ?? null }
  }

  /** Write one document in a single transaction: all of it or none. */
  async put(w: Write): Promise<void> {
    try {
      await this.write(w, true)
    } catch (e) {
      // A handle that can't be cloned: store the rest.
      if (w.meta.handle !== undefined && e instanceof DOMException && e.name === 'DataCloneError')
        await this.write({ ...w, meta: { ...w.meta, handle: undefined } }, false)
      else throw e
    }
  }

  private async write(w: Write, withHandle: boolean): Promise<void> {
    const tx = (await this.conn()).transaction(['meta', 'odt', 'snap'], 'readwrite')
    const odt = tx.objectStore('odt')
    const snap = tx.objectStore('snap')
    const meta = { ...w.meta }
    if (!withHandle || meta.handle === undefined) delete meta.handle
    if (w.odt) odt.put(own(w.odt), meta.id)
    if (w.snapshot === null) snap.delete(meta.id)
    else if (w.snapshot) snap.put(own(w.snapshot), meta.id)
    tx.objectStore('meta').put(meta)
    await finished(tx)
  }

  /** Only the meta (opened, handle): the bytes stay. */
  async putMeta(meta: Meta): Promise<void> {
    const tx = (await this.conn()).transaction('meta', 'readwrite')
    tx.objectStore('meta').put(meta)
    await finished(tx)
  }

  async remove(id: string): Promise<void> {
    const tx = (await this.conn()).transaction(['meta', 'odt', 'snap'], 'readwrite')
    for (const s of ['meta', 'odt', 'snap']) tx.objectStore(s).delete(id)
    await finished(tx)
  }

  /** Drop the oldest clean documents beyond `KEEP`. Returns the IDs dropped. */
  async prune(keep = KEEP): Promise<string[]> {
    const clean = (await this.list()).filter((m) => !m.unsaved)
    const drop = clean.slice(keep).map((m) => m.id)
    for (const id of drop) await this.remove(id)
    return drop
  }
}

/** When a document was last used: opened or edited. */
export function touched(m: Meta): number {
  return Math.max(m.openedAt, m.editedAt ?? 0)
}
