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
  /** Held, or not held (the default). */
  shift?: boolean
  alt?: boolean
  /** `KeyboardEvent.code` that also counts. */
  code?: string
  /** How it is read, where that is not the key in capitals ("Enter"). */
  text?: string
  /**
   * The key's place counts only when it types no letter or digit: on Dvorak the
   * Period key types "e", and Ctrl+E is another shortcut there.
   */
  codeIfNotChar?: boolean
  /** Another key that does the same, named by its entry here: matched too, listed in `aria-keyshortcuts` but not in `label`. */
  also?: string
}

export const SHORTCUTS = {
  /** Indsæt › Link… */
  link: { key: 'k', mod: true },
  /**
   * The command palette: Ctrl/Cmd+. on every layout (the one shown), plus
   * Ctrl/Cmd+/ where "/" is typed without Shift (US, UK) and Ctrl/Cmd+Shift+P.
   * Why a third key: on a Danish keyboard "/" is Shift+7, and Ctrl/Cmd+Shift+7
   * is the numbered list (`numbers`), so Ctrl+/ does not open the palette there
   * (Shift is not allowed on the slash key); and Firefox and Edge keep
   * Ctrl+Shift+P for a private window, so the page never sees it. "." is
   * unshifted on the Period key of the Danish, US, UK and German layouts, and
   * Ctrl/Cmd+. is not text input, so it collides with nothing typed. On macOS
   * Cmd+. traditionally means "cancel" in some apps, but browsers do not keep
   * it for the page; Ctrl+. is not reserved by Chrome, Edge, Firefox or Safari.
   * (From knowledge, not verified in each browser.)
   */
  palette: {
    key: '.',
    mod: true,
    shift: false,
    code: 'Period',
    codeIfNotChar: true,
    also: 'paletteSlash',
  },
  /** The palette's second key; only ever read through `palette`. */
  paletteSlash: { key: '/', mod: true, shift: false, code: 'Slash', also: 'paletteP' },
  /** The palette's third key, in every layout; only ever read through `palette`. */
  paletteP: { key: 'p', mod: true, shift: true, code: 'KeyP' },
  save: { key: 's', mod: true },
  print: { key: 'p', mod: true },
  undo: { key: 'z', mod: true },
  redo: { key: 'y', mod: true, also: 'redoShift' },
  redoShift: { key: 'z', mod: true, shift: true },
  find: { key: 'f', mod: true },
  replace: { key: 'h', mod: true },
  selectAll: { key: 'a', mod: true },
  bold: { key: 'b', mod: true },
  italic: { key: 'i', mod: true },
  underline: { key: 'u', mod: true },
  superscript: { key: '=', mod: true, shift: true, code: 'Equal', also: 'superscriptPlus' },
  superscriptPlus: { key: '+', mod: true, shift: false, also: 'superscriptShiftPlus' },
  superscriptShiftPlus: { key: '+', mod: true, shift: true },
  subscript: { key: '=', mod: true, code: 'Equal' },
  alignLeft: { key: 'l', mod: true },
  alignCenter: { key: 'e', mod: true },
  alignRight: { key: 'r', mod: true },
  justify: { key: 'j', mod: true },
  /**
   * Matched on the key's place, with Shift: Shift+8 is `*`, `(` or something
   * else by layout, and on a Danish keyboard Shift+7 types "/". Ctrl/Cmd+Shift+7
   * is the numbered list on every layout (so it is not the palette's key there).
   */
  bullets: { key: '8', mod: true, shift: true, code: 'Digit8' },
  numbers: { key: '7', mod: true, shift: true, code: 'Digit7' },
  pageBreak: { key: 'enter', mod: true, text: 'Enter' },
  clearFormatting: { key: '\\', mod: true, code: 'Backslash' },
  formatPainter: { key: 'c', mod: true, alt: true, code: 'KeyC' },
  heading1: { key: '1', mod: true, alt: true },
  heading2: { key: '2', mod: true, alt: true },
  heading3: { key: '3', mod: true, alt: true },
} as const satisfies Record<string, Shortcut>

export type ShortcutId = keyof typeof SHORTCUTS

export const isMac = (): boolean =>
  typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform)

/** Whether `e` is the shortcut `id`. */
export function matches(e: KeyboardEvent, id: ShortcutId): boolean {
  const s: Shortcut = SHORTCUTS[id]
  if (s.also && matches(e, s.also as ShortcutId)) return true
  return (
    (e.ctrlKey || e.metaKey) === s.mod &&
    e.shiftKey === (s.shift ?? false) &&
    e.altKey === (s.alt ?? false) &&
    // A key with a code is matched on its place only when Shift is part of it: the
    // character moves with the layout there ("/" is Shift+7 on a Danish keyboard).
    (s.code !== undefined && s.shift === true
      ? e.code === s.code
      : e.key.toLowerCase() === s.key ||
        (s.code !== undefined &&
          e.code === s.code &&
          !(s.codeIfNotChar && /^[\p{L}\p{N}]$/u.test(e.key))))
  )
}

/** A key combination to show: Ctrl (Cmd on a Mac), Alt, Shift and a key. */
export interface Keys {
  mod?: boolean
  alt?: boolean
  shift?: boolean
  /** One character, or a name ("Enter", "F3"); a lower-case one is shown capitalised. */
  key: string
}

const keyText = (k: string): string =>
  k.length <= 1 ? k.toUpperCase() : (k[0] as string).toUpperCase() + k.slice(1)

/**
 * The one way a shortcut is written, for menus, the palette, tooltips and the
 * keys dialog. A Mac gets the symbols joined without plus ("⌘B", "⌘⇧8", "⌘⌥1"),
 * anywhere else the English names ("Ctrl+B", "Ctrl+Shift+8", "Ctrl+Alt+1").
 */
export function formatKeys(k: Keys, mac: boolean = isMac()): string {
  const key = keyText(k.key)
  // Apple's order: Control, Option, Shift, Command (Ctrl is the Mac's own, never `mod`).
  if (mac) return `${k.alt ? '⌥' : ''}${k.shift ? '⇧' : ''}${k.mod ? '⌘' : ''}${key}`
  return [k.mod && 'Ctrl', k.alt && 'Alt', k.shift && 'Shift', key].filter(Boolean).join('+')
}

/** The same for `aria-keyshortcuts` ("Meta+Shift+8", "Control+Shift+8"). */
export function ariaKeys(k: Keys, mac: boolean = isMac()): string {
  // The names `aria-keyshortcuts` knows: "Escape", not "Esc".
  const key = k.key.toLowerCase() === 'esc' ? 'Escape' : keyText(k.key)
  return [k.mod && (mac ? 'Meta' : 'Control'), k.alt && 'Alt', k.shift && 'Shift', key]
    .filter(Boolean)
    .join('+')
}

/** "mod+shift+g", "shift+f3", "alt+f7": the spelling the markup uses (`data-keys`, `data-tip-keys`). */
export function parseKeys(spec: string): Keys {
  const parts = spec.toLowerCase().split('+')
  // A modifier alone ("mod", "shift") is shown without a key.
  const key = ['mod', 'shift', 'alt'].includes(parts[parts.length - 1] ?? '')
    ? ''
    : (parts.pop() ?? '')
  const k: Keys = { key }
  if (parts.includes('mod')) k.mod = true
  if (parts.includes('alt')) k.alt = true
  if (parts.includes('shift')) k.shift = true
  return k
}

/** The keys of a shortcut, as `Keys`. */
export function keysOfShortcut(id: ShortcutId): Keys {
  const s: Shortcut = SHORTCUTS[id]
  const k: Keys = { key: s.text ?? s.key }
  if (s.mod) k.mod = true
  if (s.alt) k.alt = true
  if (s.shift === true) k.shift = true
  return k
}

/** The shortcut as people read it: "Ctrl+K" ("⌘K" on a Mac). Only its own key: the others are in the keys dialog. */
export const label = (id: ShortcutId): string => formatKeys(keysOfShortcut(id))

/** The shortcut for `aria-keyshortcuts`. */
export function ariaLabel(id: ShortcutId): string {
  const also = (SHORTCUTS[id] as Shortcut).also
  const own = ariaKeys(keysOfShortcut(id))
  // `aria-keyshortcuts` lists alternatives with a space between.
  return also ? `${own} ${ariaLabel(also as ShortcutId)}` : own
}

/**
 * Fill every `[data-shortcut]` element (a shortcut by id) and `[data-keys]`
 * element (keys written out, "mod+shift+g") of the page with its keys: the
 * keys dialog's table.
 */
export function fillShortcuts(root: ParentNode = document): void {
  for (const el of root.querySelectorAll<HTMLElement>('[data-shortcut]')) {
    const id = el.dataset.shortcut as ShortcutId
    if (id in SHORTCUTS) el.textContent = label(id)
  }
  for (const el of root.querySelectorAll<HTMLElement>('[data-keys]'))
    el.textContent = formatKeys(parseKeys(el.dataset.keys ?? ''))
}

/** Ctrl/Cmd+Alt+1..6 heading level (by code, since Alt changes the character on macOS), or null. */
export function headingLevel(e: KeyboardEvent): number | null {
  if (!(e.ctrlKey || e.metaKey) || !e.altKey || e.shiftKey) return null
  const m = /^Digit([1-6])$/.exec(e.code)
  return m ? Number(m[1]) : null
}

/** How far the arrow keys move a selected floating picture: points, and with Shift. */
const NUDGE = 1
const NUDGE_FAR = 10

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
