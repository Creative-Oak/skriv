// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The spelling menu: a popover at a misspelled word with up to five
// suggestions, "Ignorer" (this session) and "Tilføj til ordbog" (this
// browser). The same menu serves a grammar issue: its message on top, the
// replacements, "Ignorer". The same pattern as the style menu:
// role="menu", arrow keys, Escape, focus back in the document.

import { menuKeys } from '../menus'
import type { Scope } from '../scope'

const SUGGESTIONS = 5

export interface SpellMenuOptions {
  /** Where to open it (viewport coordinates). */
  x: number
  y: number
  word: string
  /** The menu's name for assistive technology (default "Stavekontrol"). */
  label?: string
  /** A grammar issue's message: shown above the replacements. */
  message?: string
  suggest(n: number): Promise<string[]>
  pick(word: string): void
  ignore(): void
  /** "Tilføj til ordbog" (spelling only). */
  add?: () => void
  /** The menu closed without a choice: put focus back in the document. */
  close(): void
}

export class SpellMenu {
  private readonly scope: Scope
  readonly el: HTMLDivElement
  private onClose: (() => void) | null = null

  constructor(scope: Scope) {
    this.scope = scope
    const el = scope.document.createElement('div')
    this.el = el
    el.className = 'spell-menu'
    el.id = scope.id('spell-menu')
    el.setAttribute('role', 'menu')
    el.setAttribute('aria-label', 'Spell check')
    el.hidden = true
    scope.root.append(el)
    scope.onDispose(() => el.remove())
    el.addEventListener(
      'keydown',
      menuKeys(el, scope, (byEsc) => this.close(byEsc), { stopEscape: true, horizontal: false }),
    )
    scope.on(scope.window, 'pointerdown', (e) => {
      if (!el.hidden && !el.contains(e.target as Node)) this.close(false)
    })
    scope.on(scope.window, 'blur', () => this.close(false))
    scope.on(scope.window, 'scroll', () => this.close(false), { capture: true, passive: true })
    scope.on(scope.window, 'resize', () => this.close(false))
  }

  private buttons(): HTMLButtonElement[] {
    return [...this.el.querySelectorAll<HTMLButtonElement>('button:not([disabled])')]
  }

  private item(label: string, click: () => void, cls = ''): HTMLButtonElement {
    const b = this.scope.document.createElement('button')
    b.type = 'button'
    b.setAttribute('role', 'menuitem')
    if (cls) b.className = cls
    b.textContent = label
    b.addEventListener('click', () => {
      this.close(false)
      click()
    })
    return b
  }

  open(o: SpellMenuOptions): void {
    const doc = this.scope.document
    this.onClose = o.close
    this.el.setAttribute('aria-label', o.label ?? 'Spell check')
    const note = doc.createElement('div')
    note.className = 'menu-note'
    note.setAttribute('role', 'none')
    note.textContent = 'Finding suggestions…'
    const list = doc.createElement('div')
    list.setAttribute('role', 'none')
    list.append(note)
    const hr = doc.createElement('hr')
    hr.setAttribute('role', 'separator')
    const head: HTMLElement[] = []
    if (o.message) {
      const m = doc.createElement('div')
      m.className = 'menu-heading'
      m.setAttribute('role', 'none')
      m.textContent = o.message
      head.push(m)
    }
    const add = o.add
    this.el.replaceChildren(
      ...head,
      list,
      hr,
      this.item('Ignore', o.ignore),
      ...(add ? [this.item('Add to dictionary', add)] : []),
    )
    this.el.hidden = false
    // Beside the word, kept inside the window.
    const { innerWidth: w, innerHeight: h } = this.scope.window
    const r = this.el.getBoundingClientRect()
    this.el.style.left = `${Math.max(8, Math.min(o.x, w - r.width - 8))}px`
    this.el.style.top = `${Math.max(8, Math.min(o.y + 4, h - r.height - 8))}px`
    this.buttons()[0]?.focus()
    void o.suggest(SUGGESTIONS).then((words) => {
      if (this.el.hidden || !list.isConnected) return
      const focusedAtTop = this.scope.document.activeElement === this.buttons()[0]
      if (words.length === 0) {
        note.textContent = 'No suggestions'
        return
      }
      list.replaceChildren(
        ...words.slice(0, SUGGESTIONS).map((s) => this.item(s, () => o.pick(s), 'sug')),
      )
      // The first suggestion is the likely choice: focus it unless the
      // person has already moved on.
      if (focusedAtTop) this.buttons()[0]?.focus()
    })
  }

  /** Close; `refocus`: the document gets focus back. */
  close(refocus: boolean): void {
    if (this.el.hidden) return
    this.el.hidden = true
    const f = this.onClose
    this.onClose = null
    if (refocus) f?.()
  }
}
