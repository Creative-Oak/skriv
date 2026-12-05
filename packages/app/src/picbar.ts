// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The picture bar and the picture menu. With a picture selected a small
// toolbar stands over its frame with one button, "Placering", which opens
// the menu of the eight ways a picture can sit; a right click on a picture
// (or Shift+F10 / the menu key with one selected) opens the same menu.
// Same pattern as the other menus: role="menu", arrow keys, Escape, focus
// back in the document. Nothing here is built from document strings.

import type { PageImage, PictureAnchor, PictureMode, PicturePlacement } from './core'
import { PX, pageTop } from './geometry'
import type { Scope } from './scope'

export interface PictureChoice {
  label: string
  mode: PictureMode
  anchor: PictureAnchor | ''
}

/** What else the menu does with a picture: trim it and turn it. */
export type PictureAction =
  | 'crop'
  | 'reset-crop'
  | 'rotate-left'
  | 'rotate-right'
  | 'rotation'
  | 'caption'

export const ACTIONS: { label: string; action: PictureAction }[] = [
  { label: 'Beskær', action: 'crop' },
  { label: 'Nulstil beskæring', action: 'reset-crop' },
  { label: 'Rotér 90° til venstre', action: 'rotate-left' },
  { label: 'Rotér 90° til højre', action: 'rotate-right' },
  { label: 'Rotation…', action: 'rotation' },
  { label: 'Billedtekst…', action: 'caption' },
]

/** What the menu needs to know of the picture to switch entries off. */
export interface PictureState {
  placement: PicturePlacement | null
  /** Something is cut off it ("Nulstil beskæring" has something to do). */
  cropped: boolean
  /** It is turned ("Beskær" waits until it is not). */
  turned: boolean
  /** A text box: no crop or turning (its text is not a picture). */
  box?: boolean
  /** It has a caption ("Billedtekst…" has nothing to do). */
  captioned?: boolean
}

/** What the menu offers, in order. */
export const PLACEMENTS: PictureChoice[] = [
  { label: 'Flydende: her, ellers øverst', mode: 'ht', anchor: '' },
  { label: 'Flydende: her, ellers nederst', mode: 'hb', anchor: '' },
  { label: 'I tekst', mode: 'inline', anchor: '' },
  { label: 'Firkant', mode: 'square', anchor: 'char' },
  { label: 'Over og under', mode: 'topbottom', anchor: 'char' },
  { label: 'Bag tekst', mode: 'behind', anchor: 'char' },
  { label: 'Foran tekst', mode: 'front', anchor: 'char' },
  { label: 'Fast på siden', mode: 'square', anchor: 'page' },
]

/** The modes with an offset from their anchor: the arrow keys nudge these. */
export const WRAP_MODES: PictureMode[] = ['square', 'topbottom', 'behind', 'front']

/** Which menu entry a placement is: the one it was chosen as (a page anchor is "Fast på siden"). */
export function choiceOf(p: PicturePlacement | null): number {
  if (!p) return -1
  if (p.anchor === 'page' && WRAP_MODES.includes(p.mode)) {
    // Behind or in front, fixed to the page, are still those; any other is "Fast på siden".
    return p.mode === 'behind' || p.mode === 'front'
      ? PLACEMENTS.findIndex((c) => c.mode === p.mode)
      : PLACEMENTS.length - 1
  }
  return PLACEMENTS.findIndex((c) => c.mode === p.mode)
}

export class PictureBar {
  readonly el = document.createElement('div')
  private readonly button = document.createElement('button')
  private readonly menu = document.createElement('div')
  private onClose: (() => void) | null = null
  private readonly cropButton = document.createElement('button')
  private current: PictureState = { placement: null, cropped: false, turned: false }

  /**
   * `pick` gets the placement chosen, `act` the other thing done (crop, turn);
   * `closed` is called when the menu closes with Escape or after a choice, to
   * put focus back in the document.
   */
  constructor(
    private readonly scope: Scope,
    overlay: HTMLElement,
    private readonly pick: (c: PictureChoice) => void,
    private readonly closed: () => void,
    private readonly act: (a: PictureAction) => void = () => undefined,
  ) {
    const el = this.el
    el.className = 'pic-bar'
    el.hidden = true
    el.setAttribute('role', 'toolbar')
    el.setAttribute('aria-label', 'Billede')
    this.button.type = 'button'
    this.button.className = 'pic-place'
    this.button.setAttribute('aria-haspopup', 'menu')
    this.button.setAttribute('aria-expanded', 'false')
    this.button.textContent = 'Placering'
    this.button.addEventListener('pointerdown', (e) => e.stopPropagation())
    this.button.addEventListener('click', () => {
      const r = this.button.getBoundingClientRect()
      if (this.menu.hidden) this.openMenu(r.left, r.bottom, this.current)
      else this.closeMenu(true)
    })
    this.cropButton.type = 'button'
    this.cropButton.className = 'pic-crop'
    this.cropButton.textContent = 'Beskær'
    this.cropButton.addEventListener('pointerdown', (e) => e.stopPropagation())
    this.cropButton.addEventListener('click', () => {
      if (!this.cropButton.disabled) this.act('crop')
    })
    el.append(this.button, this.cropButton)
    overlay.append(el)
    scope.onDispose(() => el.remove())

    const m = this.menu
    m.className = 'pic-menu'
    m.setAttribute('role', 'menu')
    m.setAttribute('aria-label', 'Placering af billede')
    m.hidden = true
    scope.root.append(m)
    scope.onDispose(() => m.remove())
    m.addEventListener('keydown', (e) => this.onKey(e))
    scope.on(scope.window, 'pointerdown', (e) => {
      const t = e.target as Node
      if (!m.hidden && !m.contains(t) && !el.contains(t)) this.closeMenu(false)
    })
    scope.on(scope.window, 'blur', () => this.closeMenu(false))
    scope.on(scope.window, 'resize', () => this.closeMenu(false))
  }

  get isOpen(): boolean {
    return !this.menu.hidden
  }

  /** Stand over `sel`'s frame, or go away. */
  show(sel: { im: PageImage; page: number } | null, current: PictureState): void {
    this.current = current
    const turned = current.turned
    this.cropButton.disabled = turned
    this.cropButton.hidden = !!current.box
    this.cropButton.title = turned ? 'Sæt rotationen til 0° for at beskære' : ''
    if (!sel) {
      this.el.hidden = true
      if (!this.menu.hidden) this.closeMenu(false)
      return
    }
    const top = pageTop(sel.page) + sel.im.y * PX
    // Over the frame, or under it at the top of a page.
    const y = top > 40 ? top - 36 : top + sel.im.h * PX + 6
    Object.assign(this.el.style, { left: `${sel.im.x * PX}px`, top: `${y}px` })
    this.el.hidden = false
  }

  private buttons(): HTMLButtonElement[] {
    return [...this.menu.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')]
  }

  /** Open the menu at a point of the window; `current` is checked. */
  openMenu(x: number, y: number, current: PictureState): void {
    this.current = current
    const at = choiceOf(current.placement)
    const actions = (current.box ? ACTIONS.filter((a) => a.action === 'caption') : ACTIONS).map(
      (a) => {
        const b = document.createElement('button')
        b.type = 'button'
        b.setAttribute('role', 'menuitem')
        b.textContent = a.label
        const off =
          (a.action === 'crop' && current.turned) ||
          (a.action === 'reset-crop' && !current.cropped) ||
          (a.action === 'caption' && current.captioned)
        if (off) {
          b.disabled = true
          b.setAttribute('aria-disabled', 'true')
        }
        b.addEventListener('click', () => {
          this.closeMenu(true)
          this.act(a.action)
        })
        return b
      },
    )
    const rule = document.createElement('div')
    rule.setAttribute('role', 'separator')
    this.menu.replaceChildren(
      ...PLACEMENTS.map((c, i) => {
        const b = document.createElement('button')
        b.type = 'button'
        b.setAttribute('role', 'menuitemradio')
        b.setAttribute('aria-checked', String(i === at))
        b.textContent = c.label
        b.addEventListener('click', () => {
          this.closeMenu(true)
          this.pick(c)
        })
        return b
      }),
      ...(actions.length ? [rule] : []),
      ...actions,
    )
    this.onClose = this.closed
    this.menu.hidden = false
    this.button.setAttribute('aria-expanded', 'true')
    const { innerWidth: w, innerHeight: h } = this.scope.window
    const r = this.menu.getBoundingClientRect()
    this.menu.style.left = `${Math.max(8, Math.min(x, w - r.width - 8))}px`
    this.menu.style.top = `${Math.max(8, Math.min(y + 4, h - r.height - 8))}px`
    ;(this.buttons()[Math.max(0, at)] ?? this.buttons()[0])?.focus()
  }

  /** Close the menu; `refocus` puts focus back in the document. */
  closeMenu(refocus: boolean): void {
    if (this.menu.hidden) return
    this.menu.hidden = true
    this.button.setAttribute('aria-expanded', 'false')
    const f = this.onClose
    this.onClose = null
    if (refocus) f?.()
  }

  private onKey(e: KeyboardEvent): void {
    const bs = this.buttons()
    const i = bs.indexOf(this.scope.document.activeElement as HTMLButtonElement)
    const n = bs.length
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      bs[(i + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n]?.focus()
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault()
      bs[e.key === 'Home' ? 0 : n - 1]?.focus()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      this.closeMenu(true)
    } else if (e.key === 'Tab') {
      this.closeMenu(false)
    }
  }
}
