// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Other people's carets and selections: drawn in the overlay in each
// person's colour with their name, and listed for screen readers (the
// overlay is hidden from them). Where a person is, is two Loro cursors
// (base64); they are resolved again whenever the text changes, so the caret
// follows the text.

import './collab.css'
import type { EditorContext } from './collab-api'
import type { Pos } from './core'
import { PX, pageTop } from './geometry'
import { fromBase64 } from './replica'

import { TONES, toneOf } from './tone'

/**
 * How many colour indices the sync service hands out (`COLOURS` in
 * `@birk/sheets-client`). They are a room's own numbering (the lowest nobody
 * has), not the person's: a caret is drawn in the tone of the person's name
 * (`tone.ts`, as Birk's avatar), see `collab.css`.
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
}

export class Presence {
  private people = new Map<string, Person>()
  private shown = new Map<string, Shown>()
  private frame = 0
  private list: HTMLElement

  constructor(private readonly ctx: EditorContext) {
    this.list = document.createElement('div')
    this.list.className = 'collab-people'
    this.list.setAttribute('role', 'group')
    this.list.setAttribute('aria-label', 'Andre i dokumentet')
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
    const gone = new Set(this.shown.keys())
    const names: string[] = []
    if (doc) {
      for (const p of this.people.values()) {
        gone.delete(p.id)
        const a = p.at ? this.resolve(p.at.anchor) : null
        const h = p.at ? this.resolve(p.at.head) : null
        const where = h ?? a
        const c = where ? doc.locate(where[0], where[1]) : []
        const s = this.element(p)
        if (!where || c.length < 5) {
          s.group.hidden = true
          names.push(`${p.name}: ingen markør`)
          continue
        }
        s.group.hidden = false
        const [page, , x, y, hgt] = c as unknown as number[]
        Object.assign(s.caret.style, {
          left: `${(x as number) * PX}px`,
          top: `${pageTop(page as number) + (y as number) * PX}px`,
          height: `${(hgt as number) * PX}px`,
        })
        for (const r of s.rects) r.remove()
        s.rects = []
        if (a && h && (a[0] !== h[0] || a[1] !== h[1])) {
          const [from, to] = a[0] < h[0] || (a[0] === h[0] && a[1] < h[1]) ? [a, h] : [h, a]
          const rs = doc.selectionRects(from, to)
          for (let i = 0; i + 4 < rs.length; i += 5) {
            const el = document.createElement('div')
            el.className = 'remote-sel'
            Object.assign(el.style, {
              left: `${(rs[i + 1] as number) * PX}px`,
              top: `${pageTop(rs[i] as number) + (rs[i + 2] as number) * PX}px`,
              width: `${(rs[i + 3] as number) * PX}px`,
              height: `${(rs[i + 4] as number) * PX}px`,
            })
            s.group.prepend(el)
            s.rects.push(el)
          }
        }
        const para = (where[0] + 1).toLocaleString('da-DK')
        const sel = a && h && (a[0] !== h[0] || a[1] !== h[1]) ? ', har markeret tekst' : ''
        names.push(`${p.name}: afsnit ${para}${sel}`)
        s.caret.setAttribute('aria-label', `${p.name}s markør i afsnit ${para}`)
      }
    }
    for (const id of gone) {
      this.shown.get(id)?.group.remove()
      this.shown.delete(id)
    }
    this.list.replaceChildren(
      ...names.map((n) => {
        const d = document.createElement('div')
        d.textContent = n
        return d
      }),
    )
  }

  private element(p: Person): Shown {
    let s = this.shown.get(p.id)
    if (!s) {
      const group = document.createElement('div')
      group.className = 'remote'
      const caret = document.createElement('div')
      caret.className = 'remote-caret'
      caret.setAttribute('role', 'img')
      const flag = document.createElement('span')
      flag.className = 'remote-flag'
      caret.append(flag)
      group.append(caret)
      this.ctx.overlay.append(group)
      s = { group, caret, flag, rects: [] }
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
