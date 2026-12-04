// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Specialtegn" dialog (Indsæt › Specialtegn…): a search box over a grid
// of characters. The search matches Danish and English names; recently used
// characters come first (kept in localStorage). The grid is one tab stop
// (arrows, Home, End, Page Up/Down move in it), each button is named for
// screen readers ("hårdt mellemrum, U+00A0"), Enter or a click inserts the
// character as typed text (one undo step) and closes the dialog.

import type { Announce } from './a11y'
import { CHARS, type Char, codePoint, glyph, recents, remember, search } from './chars'
import type { Editing } from './editing'
import type { Scope } from './scope'

const COLS = 10

export function charDialog(
  scope: Scope,
  announce: Announce,
  getEditing: () => Editing | null,
  fallback: () => void,
): { open(): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('char-dialog')
  const query = $<HTMLInputElement>('char-search')
  const grid = $('char-grid')
  const status = $('char-status')
  const name = $('char-name')
  let opener: HTMLElement | null = null
  let cells: HTMLButtonElement[] = []

  const label = (ch: Char) => `${ch.da}, ${codePoint(ch.c)}`

  const cell = (ch: Char): HTMLButtonElement => {
    const b = scope.document.createElement('button')
    b.type = 'button'
    b.className = 'ch'
    b.tabIndex = -1
    b.dataset.char = ch.c
    b.setAttribute('aria-label', label(ch))
    b.title = `${ch.da} (${ch.en})`
    b.textContent = glyph(ch.c)
    return b
  }

  const section = (title: string, list: Char[]): HTMLElement => {
    const s = scope.document.createElement('div')
    s.setAttribute('role', 'group')
    s.className = 'ch-set'
    const h = scope.document.createElement('h3')
    h.textContent = title
    h.id = `ch-h-${Math.random().toString(36).slice(2, 8)}`
    s.setAttribute('aria-labelledby', h.id)
    const g = scope.document.createElement('div')
    g.className = 'ch-cells'
    for (const ch of list) g.append(cell(ch))
    s.append(h, g)
    return s
  }

  const render = () => {
    const q = query.value.trim()
    const recent = recents()
    const parts: HTMLElement[] = []
    if (q) {
      const found = search(q)
      const first = recent.filter((r) => found.includes(r))
      const rest = found.filter((c) => !first.includes(c))
      const all = [...first, ...rest]
      if (all.length) parts.push(section(`Søgeresultat (${all.length})`, all))
      const msg = all.length === 0 ? 'Ingen tegn passer til søgningen' : `${all.length} tegn fundet`
      status.textContent = msg
      announce(msg)
    } else {
      status.textContent = ''
      if (recent.length) parts.push(section('Senest brugte', recent))
      const groups = [...new Set(CHARS.map((c) => c.group))]
      for (const g of groups)
        parts.push(
          section(
            g,
            CHARS.filter((c) => c.group === g),
          ),
        )
    }
    grid.replaceChildren(...parts)
    cells = [...grid.querySelectorAll<HTMLButtonElement>('button.ch')]
    // One tab stop: the first character.
    if (cells[0]) cells[0].tabIndex = 0
    name.textContent = ''
  }

  const focusCell = (i: number) => {
    const c = cells[Math.max(0, Math.min(cells.length - 1, i))]
    if (!c) return
    for (const x of cells) x.tabIndex = -1
    c.tabIndex = 0
    c.focus()
    c.scrollIntoView({ block: 'nearest' })
  }

  const showName = (b: HTMLElement | null) => {
    const ch = b?.dataset.char ? CHARS.find((x) => x.c === b.dataset.char) : undefined
    name.textContent = ch ? `${ch.da} · ${ch.en} · ${codePoint(ch.c)}` : ''
  }

  const pick = (c: string) => {
    const ed = getEditing()
    remember(c)
    dlg.close()
    if (!ed) return
    ed.typeText(c, performance.now())
    announce(`${CHARS.find((x) => x.c === c)?.da ?? 'Tegn'} indsat`)
  }

  query.addEventListener('input', render)
  grid.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLButtonElement>('button.ch')
    if (b?.dataset.char) pick(b.dataset.char)
  })
  grid.addEventListener('focusin', (e) => showName((e.target as HTMLElement).closest('button.ch')))
  grid.addEventListener('mouseover', (e) =>
    showName((e.target as HTMLElement).closest('button.ch')),
  )

  /** Moves between the cells of one section by rows; across sections by order. */
  const move = (from: number, key: string): number | null => {
    const sec = cells[from]?.closest('.ch-cells')
    const inSec = sec ? cells.filter((c) => c.closest('.ch-cells') === sec) : cells
    const at = inSec.indexOf(cells[from] as HTMLButtonElement)
    const start = cells.indexOf(inSec[0] as HTMLButtonElement)
    switch (key) {
      case 'ArrowRight':
        return from + 1
      case 'ArrowLeft':
        return from - 1
      case 'ArrowDown':
        return at + COLS < inSec.length
          ? from + COLS
          : Math.min(cells.length - 1, start + inSec.length)
      case 'ArrowUp':
        return at - COLS >= 0 ? from - COLS : start - 1 >= 0 ? start - 1 : null
      case 'Home':
        return e0(start)
      case 'End':
        return start + inSec.length - 1
      case 'PageDown':
        return from + COLS * 4
      case 'PageUp':
        return from - COLS * 4
      default:
        return null
    }
  }
  const e0 = (n: number) => n

  grid.addEventListener('keydown', (e) => {
    const i = cells.indexOf(scope.document.activeElement as HTMLButtonElement)
    if (i < 0) return
    if (e.key === 'ArrowUp' && i < COLS && !cells[i]?.closest('.ch-set')?.previousElementSibling) {
      e.preventDefault()
      query.focus()
      return
    }
    const to = move(i, e.key)
    if (to === null) return
    e.preventDefault()
    focusCell(to)
  })

  query.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown' || (e.key === 'Enter' && cells.length)) {
      e.preventDefault()
      if (e.key === 'Enter' && query.value.trim() && cells[0]?.dataset.char) {
        pick(cells[0].dataset.char)
        return
      }
      focusCell(0)
    }
  })

  dlg.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab') return
    const items = [
      ...dlg.querySelectorAll<HTMLElement>('input, button:not([tabindex="-1"]):not(:disabled)'),
    ]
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
  $('char-cancel').addEventListener('click', () => dlg.close())
  dlg.querySelector('[data-close]')?.addEventListener('click', () => dlg.close())
  dlg.addEventListener('close', () => {
    const ed = getEditing()
    if (ed) ed.focus()
    else if (opener?.isConnected) opener.focus()
    else fallback()
    opener = null
  })
  dlg.addEventListener('click', (e) => {
    if (e.target === dlg) dlg.close()
  })

  return {
    open() {
      const ed = getEditing()
      if (!ed || dlg.open) return
      if (!ed.canEditHere()) {
        announce('Her kan der ikke indsættes tegn')
        return
      }
      opener = scope.document.activeElement as HTMLElement | null
      query.value = ''
      render()
      dlg.showModal()
      query.focus()
    },
  }
}
