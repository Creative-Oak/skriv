// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Live co-editing: the browser's side of the sync service's WebSocket
// (written from the protocol description, `docs/phase1/collab.md`).
//
//   binary frames: a tag byte, then Loro's bytes
//     VERSION (1): what the sender has. Each side sends one when the
//       connection opens; the other answers with an UPDATE of what is missing.
//       That one exchange catches a client up after it was offline, and
//       brings its offline edits to everyone.
//     UPDATE (2): changes. Each local commit is sent as one; the service
//       passes it on.
//   text frames (JSON): `ready`, `refused`, `here`, `gone`, `versions`,
//       `restored` from the service; `at`, `versions`, `restore` from here.
//
// A fresh address is asked for with `options.connect()` on every connect and
// every reconnect (tickets are good for one use), with backoff on failure.

import type {
  CollabConfig,
  CollabHandle,
  ConnectionState,
  EditorContext,
  StartCollab,
} from './collab-api'
import { CoreCrashed, isTrap } from './crash'
import { type Person, Presence } from './presence'
import { Replica, toBase64 } from './replica'
import { type VersionInfo, Versions } from './versions'

const VERSION = 1
const UPDATE = 2
/** A connection that has been up this long (ms) is a good one: the next failure starts the backoff over. */
const STABLE_MS = 10_000
/** Catch-up requests after a batch that would not go in, before it is given up on. */
const MAX_RESYNCS = 3

/** The status bar's words. */
const STATE_TEXT: Record<ConnectionState, string> = {
  connected: 'Forbundet',
  reconnecting: 'Forbinder igen…',
  offline: 'Offline – ændringer gemmes lokalt',
  incompatible:
    'Kan ikke deles: den delte version bygger på en anden fil eller udgave. Du kan redigere her, men ændringerne deles ikke',
}

const frame = (tag: number, bytes: Uint8Array): Uint8Array<ArrayBuffer> => {
  const out = new Uint8Array(bytes.length + 1)
  out[0] = tag
  out.set(bytes, 1)
  return out
}

type Notice =
  | { type: 'ready'; canWrite: boolean; session?: string }
  | { type: 'refused'; reason: string }
  | ({ type: 'here' } & Person)
  | { type: 'gone'; id: string }
  | { type: 'versions'; versions: VersionInfo[] }
  | { type: 'restored'; id: string }

/** Tries to reconnect after 1 s, 2 s, 4 s … up to 30 s (a little random so a restart doesn't meet everyone at once). */
function backoff(attempt: number, random = Math.random()): number {
  return Math.min(30_000, 1000 * 2 ** attempt) * (0.75 + random * 0.5)
}

class Collab implements CollabHandle {
  private ws: WebSocket | null = null
  private connectSeq = 0
  private state: ConnectionState = 'reconnecting'
  /** What the status bar was last told. */
  private shown: ConnectionState | null = null
  private attempts = 0
  private retry = 0
  private stopped = false
  private stopRetrying = false
  private canWrite = false
  private session: string | undefined
  private readonly replica: Replica
  private readonly presence: Presence
  private readonly people = new Map<string, Person>()
  private readonly undo: (() => void)[] = []
  private sendFrame = 0
  /** Updates received and not yet taken into the core: they go in once a frame, as one. */
  private incoming: Uint8Array[] = []
  private incomingFrame = 0
  private atTimer = 0
  private lastAt = ''
  private readyAt = 0
  /** The service's document grew from the same file as ours (known once its version arrives). */
  private compatible: boolean | null = null
  private resyncs = 0
  private resyncGaveUp = false
  private versionsPanel: Versions | null = null
  private waiting: {
    type: 'versions' | 'restore'
    id?: string
    resolve: (v: never) => void
    reject: (e: Error) => void
  }[] = []

  constructor(
    private readonly ctx: EditorContext,
    private readonly config: CollabConfig,
  ) {
    this.replica = new Replica(ctx)
    this.presence = new Presence(ctx)
    this.undo.push(ctx.onLocalUpdate(() => this.scheduleSend()))
    this.undo.push(ctx.onSelectionChange(() => this.scheduleAt()))
    const online = () => {
      if (this.state !== 'connected') this.reconnectNow()
    }
    const offline = () => {
      if (this.state !== 'connected') this.setState('offline')
    }
    const win = ctx.scope?.window ?? ctx.root?.ownerDocument.defaultView ?? window
    win.addEventListener('online', online)
    win.addEventListener('offline', offline)
    this.undo.push(() => {
      win.removeEventListener('online', online)
      win.removeEventListener('offline', offline)
    })
    ctx.onDispose(() => this.stop())
    this.setState('reconnecting')
    void this.connect()
  }

  /**
   * The room's session id, only while this editor is really sharing in it: connected,
   * the first sync done and compatible, allowed to write. A client that is refused
   * (incompatible, read-only) or has not synced yet must not make the host think the
   * room was saved.
   */
  sessionId(): string | undefined {
    if (this.stopped || this.state !== 'connected') return undefined
    if (this.compatible !== true || !this.canWrite) return undefined
    return this.session
  }

  openVersions(): void {
    this.versionsPanel ??= new Versions(this.ctx, {
      list: () => this.ask<VersionInfo[]>('versions', { type: 'versions' }),
      restore: (id) => this.ask<void>('restore', { type: 'restore', id }, id),
      canRestore: () => this.canWrite && this.state === 'connected',
      online: () => this.state === 'connected',
    })
    this.versionsPanel.open()
  }

  stop(): void {
    if (this.stopped) return
    this.stopped = true
    this.connectSeq++
    clearTimeout(this.retry)
    clearTimeout(this.atTimer)
    cancelAnimationFrame(this.sendFrame)
    cancelAnimationFrame(this.incomingFrame)
    this.incoming = []
    for (const u of this.undo) u()
    this.ws?.close(1000)
    this.ws = null
    this.presence.destroy()
    this.versionsPanel?.destroy()
    this.replica.stop()
    for (const w of this.waiting.splice(0)) w.reject(new Error('stopped'))
  }

  // ------------------------------------------------------------ connecting

  private setState(s: ConnectionState): void {
    if (this.shown === s) return
    this.shown = s
    this.state = s
    this.ctx.setConnectionState?.(s, STATE_TEXT[s])
  }

  private async connect(): Promise<void> {
    if (this.stopped || this.stopRetrying) return
    const seq = ++this.connectSeq
    let target: { url: string; readOnly: boolean }
    try {
      target = await this.config.connect()
    } catch {
      if (seq !== this.connectSeq || this.stopped) return
      return this.failed()
    }
    if (seq !== this.connectSeq || this.stopped || this.stopRetrying) return
    let ws: WebSocket
    try {
      ws = new WebSocket(target.url)
    } catch {
      return this.failed()
    }
    const prev = this.ws
    this.ws = ws
    prev?.close(1000)
    ws.binaryType = 'arraybuffer'
    let opened = false
    ws.addEventListener('open', () => {
      if (this.ws !== ws || this.stopped) {
        ws.close(1000)
        return
      }
      opened = true
      this.compatible = null
      // A read-only ticket: the editor stops taking edits at once (the
      // service refuses them anyway).
      this.canWrite = !target.readOnly
      this.ctx.setReadOnly(target.readOnly)
      this.takeIn()
      ws.send(frame(VERSION, this.replica.version()))
    })
    ws.addEventListener('message', (e) => this.message(ws, e))
    ws.addEventListener('close', () => {
      if (this.ws !== ws) return
      this.ws = null
      if (this.readyAt > 0 && performance.now() - this.readyAt >= STABLE_MS) this.attempts = 0
      this.readyAt = 0
      if (opened) this.people.clear()
      this.presence.set([])
      for (const w of this.waiting.splice(0)) w.reject(new Error('closed'))
      this.failed()
    })
    ws.addEventListener('error', () => {
      /* followed by close */
    })
  }

  private failed(): void {
    if (this.stopped || this.stopRetrying) return
    const offline = typeof navigator !== 'undefined' && navigator.onLine === false
    this.setState(offline || this.attempts >= 3 ? 'offline' : 'reconnecting')
    clearTimeout(this.retry)
    this.retry = setTimeout(
      () => void this.connect(),
      backoff(this.attempts++),
    ) as unknown as number
  }

  private reconnectNow(): void {
    if (this.stopped || this.stopRetrying || this.ws) return
    this.connectSeq++
    clearTimeout(this.retry)
    this.attempts = 0
    this.setState('reconnecting')
    void this.connect()
  }

  // -------------------------------------------------------------- messages

  private message(ws: WebSocket, e: MessageEvent): void {
    if (this.ws !== ws) return
    if (typeof e.data === 'string') {
      let n: Notice
      try {
        n = JSON.parse(e.data) as Notice
      } catch {
        return
      }
      this.takeIn()
      this.notice(n)
      return
    }
    const data = new Uint8Array(e.data as ArrayBuffer)
    const body = data.subarray(1)
    if (data[0] === VERSION) {
      // A document that grew from another file (or another save of it, or
      // from a build that seeds documents differently: `SEED_FORMAT`)
      // can't be merged with ours: the text would be in twice. Stop here:
      // nothing is sent or applied, but the person goes on editing their
      // own copy, and the status row and the screen reader say it is not
      // shared.
      this.compatible = this.ctx.session.sync_compatible(body)
      if (!this.compatible) {
        this.stopRetrying = true
        this.canWrite = false
        this.setState('incompatible')
        this.ctx.announce?.(STATE_TEXT.incompatible)
        ws.close(1000)
        return
      }
      // What the service lacks: edits made offline, or before it saved.
      if (!this.canWrite) return
      this.takeIn()
      let missing: Uint8Array
      try {
        missing = this.replica.since(body)
      } catch (e) {
        if (isTrap(e) || e instanceof CoreCrashed) throw e
        // Edits made offline can't be worked out for the service: say so, and retry with a new connection.
        this.ctx.announce?.('Dine ændringer kunne ikke sendes til den delte version. Prøver igen.')
        ws.close(1000)
        return
      }
      if (missing.length > 0) ws.send(frame(UPDATE, missing))
    } else if (data[0] === UPDATE) {
      if (this.compatible !== true) return
      // Several updates can arrive in one frame (a burst from a fast typist, or the
      // catch-up after a reconnect): they go in together, with one layout and one redraw.
      this.incoming.push(body)
      this.incomingFrame ||= requestAnimationFrame(() => this.takeIn())
    }
  }

  /** Import what has been received (now, for what needs the document as the service has it). */
  private takeIn(): void {
    cancelAnimationFrame(this.incomingFrame)
    this.incomingFrame = 0
    const batch = this.incoming.splice(0)
    if (this.stopped || batch.length === 0) return
    let ok = false
    try {
      ok = this.replica.applyAll(batch)
    } catch (e) {
      // A trap is the core's end (the editor says so); anything else is a damaged batch.
      if (isTrap(e) || e instanceof CoreCrashed) throw e
    }
    this.presence.redraw()
    if (ok && !this.replica.gap) {
      this.resyncs = 0
      this.resyncGaveUp = false
    } else this.resync()
  }

  /**
   * Part of what arrived could not be taken in (or waits for updates this copy lacks): the core
   * and the others are out of step. The service is asked again for what this copy lacks, a few
   * times; then it is said that the shared version can't be followed, and the person is left
   * editing their own copy, which the browser keeps.
   */
  private resync(): void {
    const ws = this.ws
    if (!ws || ws.readyState !== WebSocket.OPEN || this.stopped) return
    if (this.resyncs >= MAX_RESYNCS) {
      if (!this.resyncGaveUp) {
        this.resyncGaveUp = true
        this.ctx.announce?.(
          'Nogle ændringer fra de andre kunne ikke hentes. Genindlæs siden, hvis du ikke kan se deres ændringer.',
        )
      }
      return
    }
    this.resyncs++
    ws.send(frame(VERSION, this.replica.version()))
  }

  private notice(n: Notice): void {
    if (n.type === 'ready') {
      this.canWrite = n.canWrite && this.canWrite
      if (!n.canWrite) this.ctx.setReadOnly(true)
      this.session = n.session
      this.readyAt = performance.now()
      this.setState('connected')
      this.lastAt = ''
      this.sayWhere()
    } else if (n.type === 'here') {
      const { type: _, ...p } = n
      const had = [...this.people.values()].some((x) => x.user === p.user)
      const known = this.people.has(p.id)
      this.people.set(p.id, p)
      this.presence.set([...this.people.values()])
      if (!had && !known && performance.now() - this.readyAt > 600) {
        this.ctx.announce?.(`${p.name} er kommet med i dokumentet`)
      }
    } else if (n.type === 'gone') {
      const p = this.people.get(n.id)
      if (this.people.delete(n.id)) {
        this.presence.set([...this.people.values()])
        if (p && ![...this.people.values()].some((x) => x.user === p.user)) {
          this.ctx.announce?.(`${p.name} har forladt dokumentet`)
        }
      }
    } else if (n.type === 'versions') {
      this.settle('versions', n.versions)
    } else if (n.type === 'restored') {
      this.settle('restore', undefined, n.id)
    } else if (n.type === 'refused') {
      if (n.reason === 'read_only') {
        this.canWrite = false
        this.ctx.setReadOnly(true)
      }
      const at = this.waiting.findIndex(
        (w) =>
          (w.type === 'restore' && n.reason !== 'bad_update') ||
          (w.type === 'versions' && n.reason === 'unsupported'),
      )
      if (at >= 0) this.waiting.splice(at, 1)[0]?.reject(new Error(n.reason))
    }
  }

  private settle(type: 'versions' | 'restore', value: unknown, id?: string): void {
    const at = this.waiting.findIndex((w) => w.type === type && (id === undefined || w.id === id))
    if (at >= 0) this.waiting.splice(at, 1)[0]?.resolve(value as never)
  }

  private ask<T>(type: 'versions' | 'restore', say: object, id?: string): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const ws = this.ws
      if (!ws || ws.readyState !== WebSocket.OPEN) return reject(new Error('not connected'))
      this.waiting.push({ type, ...(id === undefined ? {} : { id }), resolve, reject })
      ws.send(JSON.stringify(say))
    })
  }

  // --------------------------------------------------------------- sending

  /** Local commits, once a frame: batches a burst of typing into few frames. */
  private scheduleSend(): void {
    this.presence.redraw()
    if (this.sendFrame) return
    this.sendFrame = requestAnimationFrame(() => {
      this.sendFrame = 0
      this.flush()
    })
  }

  private flush(): void {
    // Always taken, so the buffer doesn't grow while offline: the next
    // connection's exchange sends what the service lacks.
    this.takeIn()
    const updates = this.replica.take()
    const ws = this.ws
    // Nothing goes out before the service's version has been checked against ours (`compatible`):
    // what was taken but not sent is sent by the exchange that follows.
    if (!ws || ws.readyState !== WebSocket.OPEN || !this.canWrite || this.compatible !== true)
      return
    for (const u of updates) ws.send(frame(UPDATE, u))
  }

  private scheduleAt(): void {
    if (this.atTimer) return
    this.atTimer = setTimeout(() => {
      this.atTimer = 0
      this.sayWhere()
    }, 120) as unknown as number
  }

  private sayWhere(): void {
    const ws = this.ws
    if (!ws || ws.readyState !== WebSocket.OPEN) return
    const { anchor, head } = this.ctx.selection()
    const s = this.ctx.session
    const a = s.sync_cursor(anchor[0], anchor[1])
    const h = s.sync_cursor(head[0], head[1])
    const at = a.length && h.length ? { anchor: toBase64(a), head: toBase64(h) } : null
    const text = JSON.stringify({ type: 'at', at })
    if (text === this.lastAt) return
    this.lastAt = text
    ws.send(text)
  }
}

export const startCollab: StartCollab = (ctx, config) => new Collab(ctx, config)
