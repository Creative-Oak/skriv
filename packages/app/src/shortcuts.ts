// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The keys of the commands, in one place. Birk may want Ctrl+K for its own
// search: change the key here and the handler, the menu's shortcut slot, the
// command palette's and the "Tastaturgenveje" dialog (its `data-shortcut`
// cells, filled at start) all follow. A command names its shortcut by id
// (`commands.ts`); the ones the editor handles itself (`Editing.onKey`, the
// find bar) are listed here so the palette and the menus can show them.

export interface Shortcut {
  /** `KeyboardEvent.key`, lower case. */
  key: string
  /** Ctrl (Cmd on a Mac) is held. */
  mod: boolean
  /** Held, or not held (the default); `any`: either (a key that is Shift+7 on some keyboards). */
  shift?: boolean | 'any'
  alt?: boolean
  /** `KeyboardEvent.code` that also counts. */
  code?: string
  /** How it is read, where that is not the key in capitals ("Enter"). */
  text?: string
}

export const SHORTCUTS = {
  /** Indsæt › Link… */
  link: { key: 'k', mod: true },
  /**
   * The command palette. Ctrl/Cmd+/ matched on the character, so on a Danish
   * keyboard it is Ctrl+Shift+7 (Shift is allowed, not required).
   */
  palette: { key: '/', mod: true, shift: 'any', code: 'Slash' },
  save: { key: 's', mod: true },
  print: { key: 'p', mod: true },
  undo: { key: 'z', mod: true },
  redo: { key: 'y', mod: true },
  find: { key: 'f', mod: true },
  replace: { key: 'h', mod: true },
  selectAll: { key: 'a', mod: true },
  bold: { key: 'b', mod: true },
  italic: { key: 'i', mod: true },
  underline: { key: 'u', mod: true },
  superscript: { key: '=', mod: true, shift: true },
  subscript: { key: '=', mod: true },
  alignLeft: { key: 'l', mod: true },
  alignCenter: { key: 'e', mod: true },
  alignRight: { key: 'r', mod: true },
  justify: { key: 'j', mod: true },
  /** Matched on the key's place: Shift+8 is `*`, `(` or something else by layout. */
  bullets: { key: '8', mod: true, shift: true, code: 'Digit8' },
  numbers: { key: '7', mod: true, shift: true, code: 'Digit7' },
  pageBreak: { key: 'enter', mod: true, text: 'Enter' },
  heading1: { key: '1', mod: true, alt: true },
  heading2: { key: '2', mod: true, alt: true },
  heading3: { key: '3', mod: true, alt: true },
} as const satisfies Record<string, Shortcut>

export type ShortcutId = keyof typeof SHORTCUTS

const isMac = (): boolean =>
  typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform)

/** Whether `e` is the shortcut `id`. */
export function matches(e: KeyboardEvent, id: ShortcutId): boolean {
  const s: Shortcut = SHORTCUTS[id]
  return (
    (e.ctrlKey || e.metaKey) === s.mod &&
    (s.shift === 'any' || e.shiftKey === (s.shift ?? false)) &&
    e.altKey === (s.alt ?? false) &&
    (e.key.toLowerCase() === s.key || (s.code !== undefined && e.code === s.code))
  )
}

/** The shortcut as people read it: "Ctrl+K" ("Cmd+K" on a Mac). */
export function label(id: ShortcutId): string {
  const s: Shortcut = SHORTCUTS[id]
  const parts: string[] = []
  if (s.mod) parts.push(isMac() ? 'Cmd' : 'Ctrl')
  if (s.alt) parts.push('Alt')
  if (s.shift === true) parts.push('Skift')
  parts.push(s.text ?? (s.key.length === 1 ? s.key.toUpperCase() : s.key))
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
