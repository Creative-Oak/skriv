// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The toolbar is one row at any width. What does not fit goes into "Mere"
// (⋯) at the row's right end, the least important first: each control in the
// markup says in `data-ov` how long it stays (a higher number goes sooner:
// the mode switch 1, "Vis ankre" 2, the zoom group 3, "Indhold" 4, Tabel 5,
// Indsæt 6, Formatér 7; Filer, undo, redo and the palette never go). The
// editor can sit in any element of a host page, so this is measured, with a
// ResizeObserver on the row, not tied to the window's width.
//
// A control that has moved is `display: none` (style.css): out of the row and
// out of assistive technology. "Mere" lists it again as a menu item with the
// same name and state, and choosing it clicks the control that is still there.
// (A menu button, Formatér and the others, opens the palette in its group
// instead: a menu cannot open from a control that has no place on screen.)

import { menuKeys } from './menus'
import type { Scope } from './scope'

const MAX = 7

export interface Overflow {
  /** Measure again (a control came, went or changed width). */
  refit(): void
  /** Close "Mere" (and give the focus back to its button). */
  close(refocus?: boolean): void
  stop(): void
}

export interface OverflowDeps {
  scope: Scope
  tray: HTMLElement
  /** The wrapper of "Mere": the button and its menu, hidden while everything fits. */
  wrap: HTMLElement
  button: HTMLButtonElement
  menu: HTMLElement
  /** A menu button that has moved was chosen: open what it would have opened. */
  openMenuOf(button: HTMLButtonElement): void
  /** The menu is about to open: the other menus close. */
  opening(): void
}

export function trayOverflow(d: OverflowDeps): Overflow {
  const { scope, tray, wrap, button, menu } = d
  const parts = [...tray.children].filter((c): c is HTMLElement => c.hasAttribute('data-ov'))
  let level = 0
  let frame = 0

  const apply = (n: number) => {
    level = n
    for (const p of parts) p.toggleAttribute('data-overflowed', Number(p.dataset.ov) <= n)
    wrap.hidden = n === 0
  }

  /** Whether the row's last control ends inside the row. */
  const fits = (): boolean => {
    const box = tray.getBoundingClientRect()
    const limit = box.right - Number.parseFloat(scope.window.getComputedStyle(tray).paddingRight)
    let right = 0
    for (const c of tray.children) {
      if (c.classList.contains('grow')) continue
      const r = c.getBoundingClientRect()
      if (r.width > 0) right = Math.max(right, r.right)
    }
    return right <= limit + 0.5
  }

  const refit = () => {
    const was = level
    // From the full row each time: what fits does not depend on how it got here.
    let n = 0
    apply(0)
    while (n < MAX && !fits()) apply(++n)
    if (n !== was && !menu.hidden) close(false)
  }

  // ---------------------------------------------------------- the menu

  const sources = () =>
    parts.filter((p) => p.hasAttribute('data-overflowed') && !p.hidden && !p.matches('.sep'))

  function item(src: HTMLElement): HTMLButtonElement {
    const doc = scope.document
    const menuWrap = src.matches('.menu-wrap')
    const real = (menuWrap ? src.querySelector('button') : src) as HTMLButtonElement
    const b = doc.createElement('button')
    b.type = 'button'
    const pressed = real.getAttribute('aria-pressed')
    b.setAttribute('role', pressed !== null ? 'menuitemcheckbox' : 'menuitem')
    if (pressed !== null) b.setAttribute('aria-checked', pressed)
    const name =
      src.dataset.ovLabel ?? real.getAttribute('aria-label') ?? (real.textContent ?? '').trim()
    b.append(name)
    if (menuWrap) {
      // It goes on in the palette.
      b.setAttribute('aria-haspopup', 'dialog')
      const m = doc.createElement('span')
      m.className = 'shortcut'
      m.setAttribute('aria-hidden', 'true')
      m.textContent = '›'
      b.append(m)
    } else if (src.dataset.ovLabel) {
      // The zoom button's own text is the zoom, "47 %".
      const m = doc.createElement('span')
      m.className = 'shortcut'
      m.setAttribute('aria-hidden', 'true')
      m.textContent = (real.textContent ?? '').trim()
      b.append(m)
    }
    if (real.disabled || real.getAttribute('aria-disabled') === 'true') {
      b.disabled = true
    }
    b.addEventListener('click', () => {
      close(false)
      if (menuWrap) d.openMenuOf(real)
      else {
        button.focus()
        real.click()
      }
    })
    return b
  }

  function open(): void {
    d.opening()
    const out: HTMLElement[] = []
    let group = ''
    for (const s of sources()) {
      const g = s.dataset.ovGroup ?? ''
      if (out.length && g !== group) {
        const rule = scope.document.createElement('div')
        rule.className = 'rule'
        rule.setAttribute('role', 'separator')
        out.push(rule)
      }
      group = g
      out.push(item(s))
    }
    menu.replaceChildren(...out)
    menu.hidden = false
    button.setAttribute('aria-expanded', 'true')
    ;(menu.querySelector('button:not(:disabled)') as HTMLElement | null)?.focus()
  }

  function close(refocus = false): void {
    if (menu.hidden) return
    menu.hidden = true
    button.setAttribute('aria-expanded', 'false')
    if (refocus) button.focus()
  }

  button.addEventListener('click', () => {
    if (menu.hidden) open()
    else close(true)
  })
  menu.addEventListener(
    'keydown',
    menuKeys(menu, scope, (byEscape) => close(byEscape)),
  )

  // ---------------------------------------------------------- when to measure

  const soon = () => {
    if (frame) return
    frame = scope.window.requestAnimationFrame(() => {
      frame = 0
      refit()
    })
  }
  const ro = new ResizeObserver(refit)
  ro.observe(tray)
  // A control that appears or goes (Vis ankre, the whole row at the start screen).
  // (Not what this module itself does to "Mere".)
  const mo = new MutationObserver((records) => {
    if (records.some((r) => !wrap.contains(r.target))) soon()
  })
  mo.observe(tray, { subtree: true, attributes: true, attributeFilter: ['hidden'] })
  mo.observe(scope.root, { attributes: true, attributeFilter: ['data-start'] })
  // Labels are wider once the interface font is there.
  void scope.document.fonts?.ready.then(soon)
  refit()

  return {
    refit,
    close,
    stop() {
      ro.disconnect()
      mo.disconnect()
      scope.window.cancelAnimationFrame(frame)
    },
  }
}
