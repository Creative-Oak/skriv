// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The keys of the Indsæt commands, in one place. Birk may want Ctrl+K for its
// own search: change the key here and the handler, the menu's shortcut slot
// and the "Tastaturgenveje" dialog (its `data-shortcut` cells, filled at
// start) all follow.

export interface Shortcut {
  /** `KeyboardEvent.key`, lower case. */
  key: string
  /** Ctrl (Cmd on a Mac) is held. */
  mod: boolean
  shift?: boolean
  alt?: boolean
}

export const SHORTCUTS = {
  /** Indsæt › Link… */
  link: { key: 'k', mod: true },
} as const satisfies Record<string, Shortcut>

export type ShortcutId = keyof typeof SHORTCUTS

const isMac = (): boolean => /Mac|iPhone|iPad/.test(navigator.platform)

/** Whether `e` is the shortcut `id`. */
export function matches(e: KeyboardEvent, id: ShortcutId): boolean {
  const s: Shortcut = SHORTCUTS[id]
  return (
    (e.ctrlKey || e.metaKey) === s.mod &&
    e.shiftKey === (s.shift ?? false) &&
    e.altKey === (s.alt ?? false) &&
    e.key.toLowerCase() === s.key
  )
}

/** The shortcut as people read it: "Ctrl+K" ("Cmd+K" on a Mac). */
export function label(id: ShortcutId): string {
  const s: Shortcut = SHORTCUTS[id]
  const parts: string[] = []
  if (s.mod) parts.push(isMac() ? 'Cmd' : 'Ctrl')
  if (s.alt) parts.push('Alt')
  if (s.shift) parts.push('Skift')
  parts.push(s.key.length === 1 ? s.key.toUpperCase() : s.key)
  return parts.join('+')
}

/** Fill every `[data-shortcut]` element of the page with its key (the dialog's table). */
export function fillShortcuts(root: ParentNode = document): void {
  for (const el of root.querySelectorAll<HTMLElement>('[data-shortcut]')) {
    const id = el.dataset.shortcut as ShortcutId
    if (id in SHORTCUTS) el.textContent = label(id)
  }
}

/** How far the arrow keys move a selected floating picture: points, and with Shift. */
export const NUDGE = 1
export const NUDGE_FAR = 10

/** The move (dx, dy in points) an arrow key asks of a selected picture, or null if `e` is not one. */
export function pictureNudge(e: KeyboardEvent): [number, number] | null {
  if (e.ctrlKey || e.metaKey || e.altKey) return null
  const d = e.shiftKey ? NUDGE_FAR : NUDGE
  switch (e.key) {
    case 'ArrowLeft':
      return [-d, 0]
    case 'ArrowRight':
      return [d, 0]
    case 'ArrowUp':
      return [0, -d]
    case 'ArrowDown':
      return [0, d]
    default:
      return null
  }
}

/** Shift+F10 and the menu key open the picture menu with a picture selected. */
export const isMenuKey = (e: KeyboardEvent): boolean =>
  e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')
