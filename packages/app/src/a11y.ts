// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Keyboard and screen-reader support that does not belong to the editor:
// the one polite live region, F6 to move between the page's regions, and
// the "Tastaturgenveje" dialog (opened from Filer and from the command
// palette; Ctrl+/ is the palette's key now, see `palette.ts`).

import type { Scope } from './scope'

/** Say something to a screen reader. */
export type Announce = (msg: string) => void

/**
 * The editor's way to say something to a screen reader, politely (after
 * what it is reading), through its one live region. The region is emptied
 * first, so the same message twice is read twice. Not for every keystroke:
 * formatting, undo, saving, page changes, spelling.
 */
export function announcer(scope: Scope): Announce {
  const live = scope.find('announce')
  let announceTimer = 0
  let clearTimer = 0
  scope.onDispose(() => {
    clearTimeout(announceTimer)
    clearTimeout(clearTimer)
  })
  return (msg) => {
    if (!live) return
    clearTimeout(announceTimer)
    clearTimeout(clearTimer)
    live.textContent = ''
    announceTimer = setTimeout(() => {
      live.textContent = msg
      clearTimer = setTimeout(() => {
        live.textContent = ''
      }, 10_000) as unknown as number
    }, 60) as unknown as number
  }
}

// ------------------------------------------------------------- regions

/** The page's regions in the order F6 visits them (`data-region` in the HTML). */
const REGIONS = ['toolbar', 'outline', 'find', 'document', 'status'] as const
type Region = (typeof REGIONS)[number]

/** In the page: not `hidden`, and not taken out by CSS (the outline on a narrow window). */
const shown = (el: Element | null): el is HTMLElement =>
  !!el && !el.closest('[hidden]') && el.getClientRects().length > 0

/**
 * Tab inside a modal dialog: step through `items` ourselves and wrap at both
 * ends. The browser's own order cannot be trusted to stay inside: Safari skips
 * buttons unless the user has turned on "Press Tab to highlight each item", so
 * from the last field it leaves the dialog even though a button follows.
 */
export function trapTab(e: KeyboardEvent, dlg: HTMLElement, items: HTMLElement[]): void {
  const list = items.filter(shown)
  if (list.length === 0) return
  e.preventDefault()
  const at = list.indexOf(dlg.ownerDocument.activeElement as HTMLElement)
  const step = e.shiftKey ? -1 : 1
  const next = at < 0 ? (e.shiftKey ? list.length - 1 : 0) : (at + step + list.length) % list.length
  list[next]?.focus()
}

export interface RegionHost {
  /** Focus the document (its caret), or false when none is open. */
  focusDocument(): boolean
  /** Menus are closed when focus leaves for another region. */
  closeMenus(): void
}

function target(scope: Scope, name: Region): HTMLElement | null {
  const q = (sel: string) => scope.query(sel)
  switch (name) {
    case 'toolbar': {
      const first = q('#file-btn')
      return shown(first) ? first : q('#open')
    }
    case 'find': {
      const f = q('#find-q')
      return shown(f) ? f : null
    }
    case 'outline': {
      const o = q('#outline')
      if (!shown(o)) return null
      return o.querySelector<HTMLElement>('a[aria-current]') ?? o.querySelector<HTMLElement>('a')
    }
    case 'document':
      return scope.queryAll('#welcome :is(button, a):not(:disabled)').find(shown) ?? q('#scroller')
    case 'status':
      return scope.queryAll('#status button:not(:disabled)').find(shown) ?? scope.find('status')
  }
}

/** The region focus is in, or -1. */
function current(scope: Scope): number {
  const r = scope.document.activeElement?.closest('[data-region]')?.getAttribute('data-region')
  return REGIONS.indexOf(r as Region)
}

/** F6 (Ctrl+F6) moves focus to the next region, Shift+F6 to the previous one. */
export function regions(scope: Scope, host: RegionHost): (name: Region) => void {
  const go = (name: Region): boolean => {
    host.closeMenus()
    if (name === 'document' && host.focusDocument()) return true
    const el = target(scope, name)
    if (!el) return false
    el.focus()
    // A control that cannot take focus (hidden by CSS, say) does not count: on to the next region.
    return scope.document.activeElement === el
  }
  scope.on(
    scope.window,
    'keydown',
    (e) => {
      if (e.key !== 'F6' || e.altKey || e.metaKey || !scope.owns(e)) return
      e.preventDefault()
      e.stopPropagation()
      const step = e.shiftKey ? -1 : 1
      let i = current(scope)
      for (let n = 0; n < REGIONS.length; n++) {
        i =
          i < 0 ? (step > 0 ? 0 : REGIONS.length - 1) : (i + step + REGIONS.length) % REGIONS.length
        if (go(REGIONS[i] as Region)) return
      }
    },
    true,
  )
  return go
}

// ------------------------------------------------------------- shortcuts dialog

const FOCUSABLE = 'button:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])'

/**
 * The "Tastaturgenveje" dialog: a modal `<dialog>` (the rest of the page is
 * inert while it is open), Tab kept inside it, Escape closes it, and focus
 * goes back to where it was; `fallback` when that place is gone (the menu
 * item that opened it).
 */
export function keysDialog(scope: Scope, fallback: () => void): { open(): void } {
  const dlg = scope.$<HTMLDialogElement>('keys-dialog')
  let opener: HTMLElement | null = null
  dlg.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab') return
    const items = [...dlg.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
      (x) => !x.closest('[hidden]'),
    )
    const first = items[0]
    const last = items[items.length - 1]
    if (!first || !last) return
    const at = scope.document.activeElement
    if (e.shiftKey && (at === first || !dlg.contains(at))) {
      e.preventDefault()
      last.focus()
    } else if (!e.shiftKey && (at === last || !dlg.contains(at))) {
      e.preventDefault()
      first.focus()
    }
  })
  dlg.addEventListener('close', () => {
    if (opener?.isConnected && shown(opener)) opener.focus()
    else fallback()
    opener = null
  })
  dlg.querySelector('[data-close]')?.addEventListener('click', () => dlg.close())
  // A click on the backdrop (the dialog element itself) closes it too.
  dlg.addEventListener('click', (e) => {
    if (e.target === dlg) dlg.close()
  })
  const open = () => {
    if (dlg.open) return
    opener = scope.document.activeElement as HTMLElement | null
    dlg.showModal()
    dlg.querySelector<HTMLElement>('[data-close]')?.focus()
  }
  return { open }
}
