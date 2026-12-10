// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The toolbar is one row at any width. What does not fit goes into "Mere"
// (⋯) at the row's right end, the least important first: each control in the
// markup says in `data-ov` how long it stays (a lower number goes sooner:
// the mode switch 1 first, then "Vis ankre" 2, the zoom group 3, "Indhold" 4,
// Tabel 5, Indsæt 6, Formatér 7 last; Filer, undo, redo and the palette never go). The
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
  /** A menu button is leaving the row: its menu, if open, closes. */
  closeMenuOf(button: HTMLButtonElement): void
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

  let cachedWrapWidth = 0

  /** Single-pass calculation of minimal overflow level `n` (avoids up to 8 write-read reflow cycles). */
  const computeLevel = (): number => {
    const cs = scope.window.getComputedStyle(tray)
    const padL = Number.parseFloat(cs.paddingLeft) || 0
    const padR = Number.parseFloat(cs.paddingRight) || 0
    const gap = Number.parseFloat(cs.columnGap) || 0
    const box = tray.getBoundingClientRect()
    const limit = box.right - padR
    let right = 0
    const items: { ov: number; w: number }[] = []
    for (const c of tray.children) {
      if (c === wrap || c.classList.contains('grow')) continue
      const r = c.getBoundingClientRect()
      if (r.width <= 0) continue
      right = Math.max(right, r.right)
      const ovAttr = (c as HTMLElement).dataset.ov
      items.push({ ov: ovAttr ? Number(ovAttr) : MAX + 1, w: r.width })
    }
    if (right <= limit + 0.5) return 0
    if (!cachedWrapWidth) {
      wrap.hidden = false
      cachedWrapWidth = wrap.getBoundingClientRect().width
      wrap.hidden = true
    }
    const avail = box.width - padL - padR
    for (let n = 1; n <= MAX; n++) {
      let used = cachedWrapWidth
      let count = 1
      for (const it of items) {
        if (it.ov > n) {
          used += it.w
          count++
        }
      }
      if (used + Math.max(0, count - 1) * gap <= avail + 0.5) return n
    }
    return MAX
  }

  /** Whether the row's last control ends inside the row (fallback verification). */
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
    // A host's hidden tab: nothing to measure, and what is measured now would be wrong.
    if (tray.getBoundingClientRect().width === 0) return
    const was = level
    const active = scope.document.activeElement
    // From the full row once, compute `n` arithmetically, then apply once.
    apply(0)
    let n = computeLevel()
    if (n > 0) {
      apply(n)
      while (n < MAX && !fits()) apply(++n)
    }
    // A menu whose button has left the row has nothing to hang from.
    for (const p of parts) {
      const b = p.matches('.menu-wrap') ? p.querySelector('button') : null
      if (b && p.hasAttribute('data-overflowed') && b.getAttribute('aria-expanded') === 'true')
        d.closeMenuOf(b)
    }
    const inMenu = !!active && menu.contains(active)
    if (n !== was && !menu.hidden) close(false)
    // Focus was on a control that is no longer in the row, or in the menu that just closed:
    // it goes to "Mere", or to the first control left when there is no "Mere".
    if (active && (inMenu || active.closest('[data-overflowed]'))) {
      const to = wrap.hidden
        ? [...tray.querySelectorAll<HTMLElement>('button:not(:disabled)')].find(
            (b) => b.getClientRects().length > 0,
          )
        : button
      to?.focus()
    }
  }

  // ---------------------------------------------------------- the menu

  /** Out of the row for another reason than lack of room (the start screen, say). */
  const goneAnyway = (p: HTMLElement): boolean => {
    p.removeAttribute('data-overflowed')
    const none = scope.window.getComputedStyle(p).display === 'none'
    p.setAttribute('data-overflowed', '')
    return none
  }

  const sources = () =>
    parts.filter(
      (p) => p.hasAttribute('data-overflowed') && !p.hidden && !p.matches('.sep') && !goneAnyway(p),
    )

  /** What follows the controls while the menu is open: each item's way of looking again. */
  let syncs: (() => void)[] = []
  let watch: MutationObserver | null = null

  function item(src: HTMLElement): HTMLButtonElement {
    const doc = scope.document
    const menuWrap = src.matches('.menu-wrap')
    const real = (menuWrap ? src.querySelector('button') : src) as HTMLButtonElement
    const b = doc.createElement('button')
    b.type = 'button'
    const pressed = real.getAttribute('aria-pressed')
    b.setAttribute('role', pressed !== null ? 'menuitemcheckbox' : 'menuitem')
    const label = doc.createElement('span')
    b.append(label)
    let hint: HTMLElement | null = null
    if (menuWrap) {
      // It goes on in the palette.
      b.setAttribute('aria-haspopup', 'dialog')
      hint = doc.createElement('span')
      hint.textContent = '›'
    } else if (src.dataset.ovLabel) {
      // The zoom button's own text is the zoom, "47 %".
      hint = doc.createElement('span')
    }
    if (hint) {
      hint.className = 'shortcut'
      hint.setAttribute('aria-hidden', 'true')
      b.append(hint)
    }
    // The name, the state and whether it can be chosen, as the control has them now.
    const sync = () => {
      const on = real.getAttribute('aria-pressed')
      if (on !== null) b.setAttribute('aria-checked', on)
      label.textContent =
        src.dataset.ovLabel ?? real.getAttribute('aria-label') ?? (real.textContent ?? '').trim()
      if (hint && !menuWrap) hint.textContent = (real.textContent ?? '').trim()
      b.disabled = real.disabled || real.getAttribute('aria-disabled') === 'true'
      // (Not the `hidden` attribute: the menu's item rule sets `display`.)
      b.style.display = src.hidden || real.hidden ? 'none' : ''
    }
    sync()
    syncs.push(sync)
    watch?.observe(real, {
      attributes: true,
      attributeFilter: ['aria-pressed', 'disabled', 'aria-disabled', 'hidden', 'aria-label'],
      childList: true,
      characterData: true,
      subtree: true,
    })
    // (A second `observe` of the same node would replace the first one's options.)
    if (src !== real) watch?.observe(src, { attributes: true, attributeFilter: ['hidden'] })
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

  /**
   * A rule shows only between two visible items: an item that hides itself
   * (Vis ankre in a document without anchors, say) must not leave one at the
   * start, at the end or beside another rule.
   */
  function tidy(): void {
    const kids = [...menu.children] as HTMLElement[]
    const shown = (k: HTMLElement) => k.style.display !== 'none'
    let last: 'none' | 'item' | 'rule' = 'none'
    let pending: HTMLElement | null = null
    for (const k of kids) {
      if (k.getAttribute('role') === 'separator') {
        k.style.display = 'none'
        if (last === 'item') pending = k
        continue
      }
      if (!shown(k)) continue
      if (pending) pending.style.display = ''
      pending = null
      last = 'item'
    }
  }

  function open(): void {
    d.opening()
    syncs = []
    watch = new MutationObserver(() => {
      for (const s of syncs) s()
      tidy()
    })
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
    tidy()
    menu.hidden = false
    button.setAttribute('aria-expanded', 'true')
    ;(menu.querySelector('button:not(:disabled)') as HTMLElement | null)?.focus()
  }

  function close(refocus = false): void {
    if (menu.hidden) return
    menu.hidden = true
    watch?.disconnect()
    watch = null
    syncs = []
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
  void scope.document.fonts?.ready.then(() => {
    if (!scope.isDisposed) soon()
  })
  refit()

  return {
    stop() {
      ro.disconnect()
      mo.disconnect()
      watch?.disconnect()
      scope.window.cancelAnimationFrame(frame)
    },
  }
}
