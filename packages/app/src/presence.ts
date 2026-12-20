// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Other people's carets and selections: drawn in the overlay in each
// person's colour with their name, and listed for screen readers (the
// overlay is hidden from them). Where a person is, is two Loro cursors
// (base64); they are resolved again whenever the text changes, so the caret
// follows the text. Resolved coordinates and SR list signatures are cached so
// local keystrokes don't rebuild unchanged remote DOM nodes.

import './collab.css'
import type { EditorContext } from './collab-api'
import type { Pos } from './core-types'
import { fromBase64 } from './replica'
import { TONES, toneOf } from './tone'

/**
 * How many colour indices the sync service hands out (`COLOURS` in
 * `@birk/sheets-client`).
 */
export const COLOURS = 12

export interface Person {
  id: string
  /** One person in two tabs or windows is two entries with one `user`. */
  user: string
  name: string
  /** An index below `COLOURS`, the room's. */
  colour: number
  /** The tone (below `TONES`) when not the one the name has: two tabs of one person need two. */
  tone?: number
  /** Where they are: two base64 cursors, or nowhere. */
  at: { anchor: string; head: string } | null
}

interface Shown {
  group: HTMLElement
  caret: HTMLElement
  flag: HTMLElement
  rects: HTMLElement[]
  sig: string
}

export class Presence {
  private people = new Map<string, Person>()
  private shown = new Map<string, Shown>()
  private frame = 0
  private list: HTMLElement
  private namesSig = ''

  constructor(private readonly ctx: EditorContext) {
    const ownerDoc = ctx.overlay.ownerDocument
    this.list = ownerDoc.createElement('div')
    this.list.className = 'collab-people'
    this.list.setAttribute('role', 'group')
    this.list.setAttribute('aria-label', 'Others in the document')
    ctx.overlay.parentElement?.append(this.list)
  }

  /** Everyone else, as the service last said (replaces the list). */
  set(people: Person[]): void {
    this.people = new Map(people.map((p) => [p.id, p]))
    this.redraw()
  }

  /** Where the text moved or the pages changed: resolve and draw again, once a frame. */
  redraw(): void {
    if (this.frame) return
    this.frame = requestAnimationFrame(() => {
      this.frame = 0
      this.draw()
    })
  }

  destroy(): void {
    cancelAnimationFrame(this.frame)
    for (const s of this.shown.values()) s.group.remove()
    this.shown.clear()
    this.list.remove()
  }

  private resolve(c: string): Pos | null {
    const bytes = fromBase64(c)
    if (!bytes.length) return null
    const p = this.ctx.session.sync_locate(bytes)
    return p.length === 2 ? [p[0] as number, p[1] as number] : null
  }

  private draw(): void {
    const doc = this.ctx.doc()
    const ownerDoc = this.ctx.overlay.ownerDocument
    const gone = new Set(this.shown.keys())
    const names: string[] = []
    if (doc) {
      const geo = doc.geo
      for (const p of this.people.values()) {
        gone.delete(p.id)
        const a = p.at ? this.resolve(p.at.anchor) : null
        const h = p.at ? this.resolve(p.at.head) : null
        const where = h ?? a
        const c = where ? doc.locate(where[0], where[1]) : []
        const s = this.element(p)
        if (!where || c.length < 5) {
          if (!s.group.hidden) s.group.hidden = true
          s.sig = 'hidden'
          names.push(`${p.name}: no cursor`)
          continue
        }
        const [page, , x, y, hgt] = c as unknown as number[]
        const hasSel = !!(a && h && (a[0] !== h[0] || a[1] !== h[1]))
        let rs: Float32Array | null = null
        let selSig = ''
        if (hasSel && a && h) {
          const [from, to] = a[0] < h[0] || (a[0] === h[0] && a[1] < h[1]) ? [a, h] : [h, a]
          rs = doc.selectionRects(from, to)
          selSig = Array.from(rs).join(',')
        }
        const sig = `${geo.px}|${page}|${x}|${y}|${hgt}|${where[0]}|${selSig}`
        const para = (where[0] + 1).toLocaleString('en')
        names.push(`${p.name}: paragraph ${para}${hasSel ? ', has text selected' : ''}`)
        if (s.sig === sig && !s.group.hidden) continue
        s.sig = sig
        s.group.hidden = false
        Object.assign(s.caret.style, {
          left: `${(x as number) * geo.px}px`,
          top: `${geo.pageTop(page as number) + (y as number) * geo.px}px`,
          height: `${(hgt as number) * geo.px}px`,
        })
        for (const r of s.rects) r.remove()
        s.rects = []
        if (rs) {
          for (let i = 0; i + 4 < rs.length; i += 5) {
            const el = ownerDoc.createElement('div')
            el.className = 'remote-sel'
            Object.assign(el.style, {
              left: `${(rs[i + 1] as number) * geo.px}px`,
              top: `${geo.pageTop(rs[i] as number) + (rs[i + 2] as number) * geo.px}px`,
              width: `${(rs[i + 3] as number) * geo.px}px`,
              height: `${(rs[i + 4] as number) * geo.px}px`,
            })
            s.group.prepend(el)
            s.rects.push(el)
          }
        }
        s.caret.setAttribute('aria-label', `${p.name}'s cursor in paragraph ${para}`)
      }
    }
    for (const id of gone) {
      this.shown.get(id)?.group.remove()
      this.shown.delete(id)
    }
    const nextNamesSig = names.join('\n')
    if (nextNamesSig !== this.namesSig) {
      this.namesSig = nextNamesSig
      this.list.replaceChildren(
        ...names.map((n) => {
          const d = ownerDoc.createElement('div')
          d.textContent = n
          return d
        }),
      )
    }
  }

  private element(p: Person): Shown {
    let s = this.shown.get(p.id)
    if (!s) {
      const ownerDoc = this.ctx.overlay.ownerDocument
      const group = ownerDoc.createElement('div')
      group.className = 'remote'
      const caret = ownerDoc.createElement('div')
      caret.className = 'remote-caret'
      caret.setAttribute('role', 'img')
      const flag = ownerDoc.createElement('span')
      flag.className = 'remote-flag'
      caret.append(flag)
      group.append(caret)
      this.ctx.overlay.append(group)
      s = { group, caret, flag, rects: [], sig: '' }
      this.shown.set(p.id, s)
    }
    const tone = p.tone === undefined ? toneOf(p.name) : ((p.tone % TONES) + TONES) % TONES
    s.group.style.setProperty('--who', `var(--collab-${tone})`)
    s.group.style.setProperty('--who-text', `var(--collab-${tone}-text)`)
    s.group.dataset.user = p.user
    if (s.flag.textContent !== p.name) s.flag.textContent = p.name
    return s
  }
}
