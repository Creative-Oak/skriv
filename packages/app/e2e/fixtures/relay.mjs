// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// A small stand-in for the sync service, for skriv's own end-to-end tests: it
// speaks the same wire protocol (see docs/phase1/collab.md) so the app can be
// tested without the real service.
//
//   binary frames: one tag byte, then Loro bytes
//     1 VERSION  the sender's encoded version vector; the other side answers
//                with an UPDATE of what the sender lacks
//     2 UPDATE   a Loro update: imported, and passed on to everyone else
//   text frames (JSON)
//     service -> browser: ready, refused, here, gone, versions, restored
//     browser -> service: at, versions, restore
//
// The document is held with `loro-crdt` (MIT), as the real service does, so
// restoring a version is Loro's `revertTo`.
//
// Run: `node relay.mjs [port]`, or `import { startRelay }`. A ticket is
// `?ticket=<name>.<user>.<ro|rw>` (anything else is refused); tests make them
// with `ticket()`. `POST /versions/<room>` records a version now.

import { createServer } from 'node:http'
import { LoroDoc, VersionVector } from 'loro-crdt'
import { WebSocketServer } from 'ws'

const VERSION = 1
const UPDATE = 2
const COLOURS = 12

const frame = (tag, bytes) => {
  const out = new Uint8Array(bytes.length + 1)
  out[0] = tag
  out.set(bytes, 1)
  return out
}

/** The same text-style rules as skriv's document (crates/crdt: `configure`). */
function configure(doc) {
  doc.configDefaultTextStyle({ expand: 'after' })
  const none = { expand: 'none' }
  doc.configTextStyle({ obj: none, link: none, pid: none, embed: none, para: none })
}

export const ticket = (name, user, mode = 'rw') => encodeURIComponent(`${name}.${user}.${mode}`)

export async function startRelay(port = 0) {
  /** @type {Map<string, any>} */
  const rooms = new Map()
  let nextId = 1
  const room = (key) => {
    let r = rooms.get(key)
    if (!r) {
      const doc = new LoroDoc()
      configure(doc)
      r = {
        doc,
        members: new Set(),
        versions: [],
        colours: new Map(),
        editors: new Map(),
        changed: false,
        session: `s${Date.now().toString(36)}`,
      }
      rooms.set(key, r)
    }
    return r
  }
  const record = (r) => {
    if (!r.changed) return
    r.versions.push({
      id: String(r.versions.length + 1),
      at: new Date().toISOString(),
      by: [...new Set(r.editors.values())],
      frontiers: r.doc.frontiers(),
    })
    r.changed = false
    r.editors.clear()
  }
  const send = (m, v) => m.ws.readyState === 1 && m.ws.send(typeof v === 'string' ? v : v)
  const notify = (m, n) => send(m, JSON.stringify(n))
  const here = (m) => ({
    type: 'here',
    id: m.id,
    user: m.user,
    name: m.name,
    colour: m.colour,
    at: m.at,
  })

  const http = createServer((req, res) => {
    const m = /^\/versions\/([\w-]+)$/.exec(req.url ?? '')
    if (req.method === 'POST' && m) {
      const r = rooms.get(m[1])
      if (r) {
        r.changed = true
        record(r)
      }
      res.writeHead(204).end()
    } else res.writeHead(404).end()
  })
  const wss = new WebSocketServer({ noServer: true, maxPayload: 64 << 20 })
  http.on('upgrade', (req, socket, head) => {
    const url = new URL(req.url ?? '/', 'http://relay')
    const path = /^\/docs\/([\w-]+)$/.exec(url.pathname)
    const [name, user, mode] = (url.searchParams.get('ticket') ?? '').split('.')
    if (!path || !name || !user || (mode !== 'ro' && mode !== 'rw')) {
      socket.write('HTTP/1.1 401 Unauthorized\r\n\r\n')
      return socket.destroy()
    }
    wss.handleUpgrade(req, socket, head, (ws) => {
      const r = room(path[1])
      const canWrite = mode === 'rw'
      let colour = r.colours.get(user)
      if (colour === undefined) {
        const taken = new Set(r.colours.values())
        colour = 0
        while (colour < COLOURS && taken.has(colour)) colour++
        if (colour === COLOURS) colour = r.colours.size % COLOURS
        r.colours.set(user, colour)
      }
      const m = { ws, id: `c${nextId++}`, user, name, colour, at: null, canWrite }
      r.members.add(m)
      notify(m, { type: 'ready', canWrite, session: r.session })
      for (const o of r.members) if (o !== m) notify(m, here(o))
      for (const o of r.members) if (o !== m) notify(o, here(m))
      send(m, frame(VERSION, r.doc.version().encode()))
      ws.on('message', (data, isBinary) => {
        if (!isBinary) {
          let said
          try {
            said = JSON.parse(String(data))
          } catch {
            return
          }
          if (said.type === 'at') {
            m.at = said.at
            for (const o of r.members) if (o !== m) notify(o, here(m))
          } else if (said.type === 'versions') {
            notify(m, {
              type: 'versions',
              versions: r.versions.map(({ id, at, by }) => ({ id, at, by })).reverse(),
            })
          } else if (said.type === 'restore') {
            if (!canWrite) return notify(m, { type: 'refused', reason: 'read_only' })
            const v = r.versions.find((x) => x.id === said.id)
            if (!v) return notify(m, { type: 'refused', reason: 'no_such_version' })
            record(r)
            const before = r.doc.oplogVersion()
            r.doc.revertTo(v.frontiers)
            r.doc.commit()
            const update = r.doc.export({ mode: 'update', from: before })
            if (update.length > 0) for (const o of r.members) send(o, frame(UPDATE, update))
            notify(m, { type: 'restored', id: said.id })
          }
          return
        }
        const bytes = new Uint8Array(data)
        const tag = bytes[0]
        const body = bytes.subarray(1)
        if (tag === VERSION) {
          let theirs
          try {
            theirs = VersionVector.decode(body)
          } catch {
            return notify(m, { type: 'refused', reason: 'bad_update' })
          }
          const missing = r.doc.export({ mode: 'update', from: theirs })
          if (missing.length > 0) send(m, frame(UPDATE, missing))
        } else if (tag === UPDATE) {
          if (!canWrite) return notify(m, { type: 'refused', reason: 'read_only' })
          const before = JSON.stringify(r.doc.frontiers())
          try {
            r.doc.import(body)
          } catch {
            return notify(m, { type: 'refused', reason: 'bad_update' })
          }
          for (const o of r.members) if (o !== m) send(o, bytes)
          if (JSON.stringify(r.doc.frontiers()) !== before) {
            r.changed = true
            r.editors.set(user, name)
          }
        }
      })
      const end = () => {
        if (!r.members.delete(m)) return
        for (const o of r.members) notify(o, { type: 'gone', id: m.id })
        if (r.members.size === 0) record(r)
      }
      ws.on('close', end)
      ws.on('error', end)
    })
  })
  await new Promise((ok) => http.listen(port, '127.0.0.1', ok))
  const actual = http.address().port
  return {
    port: actual,
    url: (room, name, user, mode = 'rw') =>
      `ws://127.0.0.1:${actual}/docs/${room}?ticket=${ticket(name, user, mode)}`,
    /** Close every connection (a network drop). */
    drop() {
      for (const ws of wss.clients) ws.terminate()
    },
    rooms,
    close: () =>
      new Promise((ok) => {
        for (const ws of wss.clients) ws.terminate()
        http.close(() => ok(undefined))
      }),
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const r = await startRelay(Number(process.argv[2] ?? 4100))
  console.log(`relay on ws://127.0.0.1:${r.port}`)
}
