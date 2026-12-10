// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Tooltips for the icon buttons of the toolbar, the typography pill and the
// find bar, in place of the browser's `title`. A button names its tip in the
// markup: `data-tip="Fed"` and either `data-tip-key="bold"` (a shortcut by id,
// `shortcuts.ts`) or `data-tip-keys="shift+enter shift+f3"` (keys written out).
// The tip shows after half a second of hovering with a mouse, or at once when
// the button gets the focus from the keyboard; Escape, a press, a scroll or
// the pointer leaving take it away, and so does the button turning off or
// going away under it. The button keeps its `aria-label` as its
// name and gets its shortcut as `aria-keyshortcuts`: the tip itself is hidden
// from assistive technology, so nothing is said twice.

import type { Scope } from './scope'
import {
  ariaKeys,
  ariaLabel,
  formatKeys,
  label,
  parseKeys,
  SHORTCUTS,
  type ShortcutId,
} from './shortcuts'

/** How long the pointer rests on a button before its tip shows (ms). */
const TIP_DELAY = 500
/** The gap between the button and its tip (px). */
const GAP = 8

/** The shortcuts a button's tip shows, as written for this system; [] for none. */
function tipKeys(el: HTMLElement): string[] {
  const id = el.dataset.tipKey
  if (id && id in SHORTCUTS) return [label(id as ShortcutId)]
  return (el.dataset.tipKeys ?? '')
    .split(/\s+/)
    .filter(Boolean)
    .map((k) => formatKeys(parseKeys(k)))
}

/**
 * The same for `aria-keyshortcuts` (a space-separated list). `data-tip-aria`
 * names the keys that work anywhere, where the tip also shows keys that work
 * only in a field (Enter in the find field).
 */
function tipAria(el: HTMLElement): string {
  const id = el.dataset.tipKey
  if (id && id in SHORTCUTS) return ariaLabel(id as ShortcutId)
  return (el.dataset.tipAria ?? el.dataset.tipKeys ?? '')
    .split(/\s+/)
    .filter(Boolean)
    .map((k) => ariaKeys(parseKeys(k)))
    .join(' ')
}

export function tooltips(scope: Scope): void {
  const doc = scope.document
  const tip = doc.createElement('div')
  tip.className = 'tip'
  tip.hidden = true
  tip.setAttribute('aria-hidden', 'true')
  scope.root.append(tip)
  scope.onDispose(() => {
    clearTimeout(timer)
    tip.remove()
  })

  const applyAria = (el: HTMLElement): void => {
    const aria = tipAria(el)
    if (aria) el.setAttribute('aria-keyshortcuts', aria)
  }
  for (const el of scope.root.querySelectorAll<HTMLElement>('[data-tip]')) applyAria(el)

  let timer = 0
  let current: HTMLElement | null = null
  /** The button whose tip Escape or a press took away: it stays away until the pointer or focus has left. */
  let dismissed: HTMLElement | null = null

  const target = (e: Event): HTMLElement | null =>
    e.target instanceof Element ? (e.target.closest<HTMLElement>('[data-tip]') ?? null) : null

  /** Off, or in something hidden: no tip (a hidden pill's buttons have no box). */
  const unavailable = (el: HTMLElement): boolean =>
    el.matches(':disabled') ||
    // A button that is locked on purpose says why (`data-tip-locked`).
    (el.getAttribute('aria-disabled') === 'true' && el.dataset.tipLocked === undefined) ||
    !el.checkVisibility()

  const docEl = scope.find('doc')
  const watch = new MutationObserver((records) => {
    for (const r of records) {
      if (docEl?.contains(r.target)) continue
      if (r.type === 'childList') {
        for (const n of r.addedNodes) {
          if (!(n instanceof HTMLElement)) continue
          if (n.matches('[data-tip]')) applyAria(n)
          for (const el of n.querySelectorAll<HTMLElement>('[data-tip]')) applyAria(el)
        }
      }
    }
    if (current && unavailable(current)) hide()
  })
  watch.observe(scope.root, {
    attributes: true,
    attributeFilter: ['disabled', 'hidden', 'aria-disabled'],
    childList: true,
    subtree: true,
  })
  scope.onDispose(() => watch.disconnect())

  function hide(): void {
    clearTimeout(timer)
    tip.hidden = true
    current = null
  }

  function show(el: HTMLElement): void {
    if (el === dismissed || unavailable(el)) return
    current = el
    tip.replaceChildren()
    const name = doc.createElement('span')
    name.textContent = el.dataset.tip ?? ''
    tip.append(name)
    const keys = tipKeys(el)
    if (keys.length) {
      const k = doc.createElement('span')
      k.className = 'tip-keys'
      k.textContent = keys.join(', ')
      tip.append(k)
    }
    tip.hidden = false
    // Under the button, or over it where the window ends: never on it.
    const r = el.getBoundingClientRect()
    const { innerWidth: w, innerHeight: h } = scope.window
    const t = tip.getBoundingClientRect()
    const left = Math.max(8, Math.min(r.left + r.width / 2 - t.width / 2, w - t.width - 8))
    const below = r.bottom + GAP
    const top = below + t.height > h - 8 ? Math.max(8, r.top - t.height - GAP) : below
    tip.style.left = `${left}px`
    tip.style.top = `${top}px`
  }

  scope.on(scope.root, 'pointerover', (e: PointerEvent) => {
    const el = target(e)
    if (!el || e.pointerType === 'touch') return
    if (el === current) return
    hide()
    clearTimeout(timer)
    timer = setTimeout(() => show(el), TIP_DELAY) as unknown as number
  })
  scope.on(scope.root, 'pointerout', (e: PointerEvent) => {
    const el = target(e)
    if (!el) return
    const to = e.relatedTarget instanceof Node ? e.relatedTarget : null
    if (to && el.contains(to)) return
    if (dismissed === el) dismissed = null
    hide()
  })
  scope.on(scope.root, 'focusin', (e: FocusEvent) => {
    const el = target(e)
    if (!el) return
    // Only a key focuses with a tip; a click on the button has its pressing.
    if (!el.matches(':focus-visible')) return
    hide()
    show(el)
  })
  scope.on(scope.root, 'focusout', (e: FocusEvent) => {
    const el = target(e)
    if (el && dismissed === el) dismissed = null
    hide()
  })
  scope.on(
    scope.root,
    'pointerdown',
    () => {
      if (current) dismissed = current
      hide()
    },
    true,
  )
  scope.on(
    scope.document,
    'keydown',
    (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || !current) return
      dismissed = current
      hide()
    },
    true,
  )
  scope.on(scope.window, 'scroll', () => hide(), true)
  scope.on(scope.window, 'blur', () => hide())
}
