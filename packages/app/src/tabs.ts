// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Two tabs, one document, no server: tabs of the same browser that have the
// same document open (the key is the document's record in the browser copy,
// `local.ts`) pass Loro updates and carets to each other over a
// BroadcastChannel, so what each types merges instead of the autosave of the
// last tab overwriting the others'. The autosave then stores the merged
// state, because every update taken in is an edit like any other.
//
// The same exchange as with the sync service, between peers: `hello` says
// what a tab has; the others answer with what it lacks (and a `hello` of
// their own once, so it sends what they lack).

import type { EditorContext } from './collab-api'
import { COLOURS, type Person, Presence } from './presence'
import { Replica, toBase64 } from './replica'
import { TONES } from './tone'

type Message =
  | { k: 'hello'; from: string; vv: Uint8Array; reply: boolean }
  | { k: 'update'; from: string; bytes: Uint8Array }
  | { k: 'at'; from: string; at: { anchor: string; head: string } | null }
  | { k: 'bye'; from: string }
  | { k: 'saved'; from: string }

export interface Tabs {
  stop(): void
  /** The document was saved from this tab (the others must write their own base again). */
  saved(): void
}

export interface TabsHooks {
  /** Another tab saved the document to its file. */
  onSaved?(): void
  /** Another tab turned up for the first time. */
  onShared?(): void
}

/** The channel name for a document. */
const channelName = (key: string) => `skriv:doc:${key}`

export function startTabs(ctx: EditorContext, key: string, hooks: TabsHooks = {}): Tabs {
  if (typeof BroadcastChannel === 'undefined') {
    return { stop() {}, saved() {} }
  }
  const me = crypto.randomUUID()
  const ch = new BroadcastChannel(channelName(key))
  const replica = new Replica(ctx)
  const presence = new Presence(ctx)
  const others = new Map<string, Person>()
  /** Tabs whose `hello` showed they share this document's seed. */
  const known = new Set<string>()
  let sharedNow = false
  let frame = 0
  let atTimer = 0
  let lastAt = ''
  let stopped = false

  const post = (m: Message) => {
    if (!stopped) ch.postMessage(m)
  }
  const meet = (from: string) => {
    if (!sharedNow) {
      sharedNow = true
      hooks.onShared?.()
    }
    if (!others.has(from)) {
      // A tab gets a colour from its id, so it keeps it.
      let h = 0
      for (const c of from) h = (h * 31 + c.charCodeAt(0)) >>> 0
      others.set(from, {
        id: from,
        user: from,
        name: 'Anden fane',
        colour: h % COLOURS,
        tone: h % TONES,
        at: null,
      })
    }
  }
  const sayWhere = () => {
    const { anchor, head } = ctx.selection()
    const s = ctx.session
    const a = s.sync_cursor(anchor[0], anchor[1])
    const h = s.sync_cursor(head[0], head[1])
    const at = a.length && h.length ? { anchor: toBase64(a), head: toBase64(h) } : null
    const text = JSON.stringify(at)
    if (text === lastAt) return
    lastAt = text
    post({ k: 'at', from: me, at })
  }

  ch.onmessage = (e: MessageEvent<Message>) => {
    const m = e.data
    if (stopped || !m || m.from === me) return
    try {
      if (m.k === 'hello') {
        // A tab whose document grew from another save of the file is not this
        // document: no merging, no carets.
        if (!ctx.session.sync_compatible(m.vv)) return
        meet(m.from)
        known.add(m.from)
        if (!m.reply) post({ k: 'hello', from: me, vv: replica.version(), reply: true })
        const missing = replica.since(m.vv)
        if (missing.length > 0) post({ k: 'update', from: me, bytes: missing })
        lastAt = ''
        sayWhere()
      } else if (m.k === 'update') {
        if (!known.has(m.from)) return
        meet(m.from)
        replica.apply(m.bytes)
        presence.redraw()
      } else if (m.k === 'at') {
        if (!known.has(m.from)) return
        meet(m.from)
        const p = others.get(m.from)
        if (p) {
          p.at = m.at
          presence.set([...others.values()])
        }
      } else if (m.k === 'bye') {
        known.delete(m.from)
        if (others.delete(m.from)) presence.set([...others.values()])
      } else if (m.k === 'saved') {
        hooks.onSaved?.()
      }
    } catch {
      // Ignore malformed cross-tab messages or calls on a dead/disposed core.
    }
  }

  const un = [
    ctx.onLocalUpdate(() => {
      presence.redraw()
      if (frame) return
      frame = requestAnimationFrame(() => {
        frame = 0
        if (stopped) return
        for (const bytes of replica.take()) post({ k: 'update', from: me, bytes })
      })
    }),
    ctx.onSelectionChange(() => {
      if (atTimer) return
      atTimer = setTimeout(() => {
        atTimer = 0
        if (!stopped) sayWhere()
      }, 120) as unknown as number
    }),
  ]
  const win = ctx.scope?.window ?? ctx.root?.ownerDocument.defaultView ?? window
  const bye = () => post({ k: 'bye', from: me })
  const onShow = (e: PageTransitionEvent) => {
    if (e.persisted && !stopped) post({ k: 'hello', from: me, vv: replica.version(), reply: false })
  }
  win.addEventListener('pagehide', bye)
  win.addEventListener('pageshow', onShow)
  post({ k: 'hello', from: me, vv: replica.version(), reply: false })

  const tabs: Tabs = {
    stop() {
      if (stopped) return
      bye()
      stopped = true
      for (const f of un) f()
      win.removeEventListener('pagehide', bye)
      win.removeEventListener('pageshow', onShow)
      cancelAnimationFrame(frame)
      clearTimeout(atTimer)
      ch.close()
      presence.destroy()
      replica.stop()
    },
    saved: () => post({ k: 'saved', from: me }),
  }
  ctx.onDispose(() => tabs.stop())
  return tabs
}
