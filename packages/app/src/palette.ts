// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The command palette (Ctrl/Cmd+/, the toolbar's "Kommandoer", and "Flere
// kommandoer…" in each menu): a card near the top of the page with a search
// field and every command of the registry under it, grouped, the ones used
// last first. A combobox over a listbox: focus stays in the field and the
// highlighted row is `aria-activedescendant`. Enter runs it; a command with a
// parameter asks for it next, in the same list (sizes, colours, languages, or
// text), so everything can be done from the keyboard alone. Escape closes it
// and focus goes back to the document. A modal `<dialog>` like the others, so
// it lives inside the mount root and is inert to the rest of the page.

import type { Announce } from './a11y'
import {
  ariaKeysOf,
  type Choice,
  type Command,
  type Ctx,
  GROUPS,
  type GroupId,
  groupName,
  keysOf,
  nameOf,
  type Registry,
} from './commands'
import { bindModal } from './dialog'
import { score } from './fuzzy'
import { type PrefScope, pref, setPref } from './prefs'
import type { Scope } from './scope'

export interface PaletteHost {
  scope: Scope
  registry: Registry
  ctx(): Ctx
  announce: Announce
  /** Run a command (the editor counts it as used and tells what went wrong). */
  run(cmd: Command, arg?: string): void
  /** Put focus back in the document. */
  focusDocument(): void
}

export interface Palette {
  /** Open it, in a group's commands, or at the values of a command that asks for one. */
  open(group?: GroupId, ask?: Command): void
  close(): void
  readonly isOpen: boolean
}

/** What a row of the list is. */
type Row =
  | { kind: 'cmd'; cmd: Command; reason: true | string }
  | {
      kind: 'choice'
      cmd: Command
      label: string
      hint?: string
      swatch?: string
      on?: boolean
      value?: string
    }

interface Section {
  id: string
  title: string
  rows: Row[]
}

const RECENT = 'recentCommands'
const MAX_RECENT = 6

function recentIds(scope?: PrefScope): string[] {
  try {
    const v = JSON.parse(pref(RECENT, scope) ?? '[]')
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []
  } catch {
    return []
  }
}

/** Remember that a command was used: it comes first in the palette next time. */
export function rememberCommand(id: string, scope?: PrefScope): void {
  try {
    const next = [id, ...recentIds(scope).filter((x) => x !== id)].slice(0, MAX_RECENT)
    setPref(RECENT, JSON.stringify(next), scope)
  } catch {
    // Not remembered: no harm.
  }
}

const countText = (n: number, one: string, many: string) =>
  n === 0 ? 'None' : n === 1 ? `1 ${one}` : `${n} ${many}`

export function palette(h: PaletteHost): Palette {
  const { scope } = h
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('palette-dialog')
  const input = $<HTMLInputElement>('palette-q')
  const chip = $('palette-chip')
  const prompt = $('palette-prompt')
  const list = $('palette-list')
  /** What a screen reader is told (the count, why a row cannot run): there only while the palette is open. */
  let status: HTMLElement | null = null
  const say = (msg: string) => {
    if (status) status.textContent = msg
  }

  let group: GroupId | undefined
  /** The command whose parameter is being asked for, or null: the commands are listed. */
  let asking: Command | null = null
  let options: { el: HTMLElement; row: Row }[] = []
  let active = -1
  let serial = 0

  const ctx = () => h.ctx()

  // ------------------------------------------------------------- what is listed

  function commandSections(query: string): Section[] {
    const c = ctx()
    const found = h.registry.search(query, c, group)
    const row = (cmd: Command): Row => ({ kind: 'cmd', cmd, reason: cmd.enabled(c) })
    if (query.trim()) {
      // Groups in the order of their best match, each with its matches best first.
      const by = new Map<GroupId, Command[]>()
      for (const cmd of found) by.set(cmd.group, [...(by.get(cmd.group) ?? []), cmd])
      return [...by].map(([id, cmds]) => ({
        id: `g-${id}`,
        title: groupName(id),
        rows: cmds.map(row),
      }))
    }
    const out: Section[] = []
    const pool = new Set(found.map((x) => x.id))
    const recent = recentIds(scope)
      .filter((id) => pool.has(id))
      .map((id) => h.registry.get(id))
      .filter((x): x is Command => !!x)
    if (recent.length) out.push({ id: 'recent', title: 'Recent', rows: recent.map(row) })
    for (const g of GROUPS) {
      const cmds = found.filter((x) => x.group === g.id)
      if (cmds.length) out.push({ id: `g-${g.id}`, title: groupName(g.id), rows: cmds.map(row) })
    }
    return out
  }

  function choiceSections(cmd: Command, query: string): Section[] {
    const p = cmd.param
    if (!p) return []
    const rows: Row[] = []
    const text = query.trim()
    if (p.optional) rows.push({ kind: 'choice', cmd, label: p.optional })
    if (p.kind === 'choice') {
      const all = p.choices(ctx())
      const hits = text
        ? all
            .map((x): [Choice, number | null] => [
              x,
              score(text, [
                { text: x.label, weight: 1 },
                { text: x.value, weight: 0.9 },
                ...(x.hint ? [{ text: x.hint, weight: 0.7 }] : []),
                ...(x.synonyms ?? []).map((t) => ({ text: t, weight: 0.85 })),
              ]),
            ])
            .filter((x): x is [Choice, number] => x[1] !== null)
            .sort((a, b) => b[1] - a[1])
            .map(([x]) => x)
        : all
      for (const x of hits)
        rows.push({
          kind: 'choice',
          cmd,
          label: x.label,
          value: x.value,
          ...(x.hint ? { hint: x.hint } : {}),
          ...(x.swatch ? { swatch: x.swatch } : {}),
          ...(x.on ? { on: true } : {}),
        })
      // A typed value that is not in the list (a size of 13, a zoom of 130 %).
      const typed = text && p.custom?.parse(text)
      if (typed && !hits.some((x) => x.value === typed))
        rows.push({ kind: 'choice', cmd, label: p.custom?.label(text) ?? text, value: typed })
    } else if (text) {
      rows.push({ kind: 'choice', cmd, label: `Use “${text}”`, value: text })
    }
    return [{ id: 'values', title: '', rows }]
  }

  // ------------------------------------------------------------- drawing

  function render(keep = false): void {
    const query = input.value
    const sections = asking ? choiceSections(asking, query) : commandSections(query)
    const previous = keep ? options[active]?.row : undefined
    list.replaceChildren()
    options = []
    const base = scope.id(`pal-${++serial}`)
    for (const s of sections) {
      const box = scope.document.createElement('div')
      box.className = 'pal-group'
      box.setAttribute('role', 'group')
      if (s.title) {
        const head = scope.document.createElement('div')
        head.className = 'pal-head'
        head.id = `${base}-${s.id}`
        head.textContent = s.title
        box.setAttribute('aria-labelledby', head.id)
        box.append(head)
      } else box.setAttribute('aria-label', asking ? nameOf(asking, ctx()) : 'Commands')
      for (const row of s.rows) {
        const el = optionEl(row, `${base}-${options.length}`)
        box.append(el)
        options.push({ el, row })
      }
      list.append(box)
    }
    if (
      asking &&
      (asking.id === 'color' || asking.id === 'background' || asking.id === 'table-bg')
    ) {
      const cmd = asking
      const bar = scope.document.createElement('div')
      bar.className = 'pal-color-bar'
      const lbl = scope.document.createElement('label')
      lbl.className = 'pal-color-lbl'
      lbl.textContent = 'Custom color:'
      const picker = scope.document.createElement('input')
      picker.type = 'color'
      picker.className = 'pal-color-input'
      picker.value = cmd.id === 'background' ? '#fff176' : '#1f4f7a'
      picker.setAttribute('aria-label', 'Pick custom color')
      const apply = scope.document.createElement('button')
      apply.type = 'button'
      apply.className = 'pal-color-apply'
      apply.textContent = 'Apply'
      apply.addEventListener('click', () => finish(cmd, picker.value))
      bar.append(lbl, picker, apply)
      list.append(bar)
    }
    const n = options.length
    const same = previous ? options.findIndex((o) => sameRow(o.row, previous)) : -1
    const first = options.findIndex((o) => o.row.kind === 'choice' && o.row.on)
    const enabled = options.findIndex((o) => o.row.kind === 'choice' || o.row.reason === true)
    setActive(same >= 0 ? same : asking && first >= 0 ? first : enabled >= 0 ? enabled : n ? 0 : -1)
    $('palette-empty').hidden = n > 0
    $('palette-empty').textContent = asking ? 'No matching options' : 'No matching commands'
    // Said after the typing pauses, so it does not talk over what is being typed.
    cancelCount?.()
    cancelCount = scope.timeout(() => {
      cancelCount = null
      if (dlg.open)
        say(asking ? countText(n, 'option', 'options') : countText(n, 'command', 'commands'))
    }, 250)
  }
  let cancelCount: (() => void) | null = null
  let cancelSayFrame: (() => void) | null = null

  const sameRow = (a: Row, b: Row) =>
    a.kind === b.kind &&
    a.cmd.id === b.cmd.id &&
    (a.kind === 'choice' && b.kind === 'choice' ? a.value === b.value && a.label === b.label : true)

  function optionEl(row: Row, id: string): HTMLElement {
    const el = scope.document.createElement('div')
    el.id = id
    el.className = 'pal-row'
    el.setAttribute('role', 'option')
    el.setAttribute('aria-selected', 'false')
    const name = scope.document.createElement('span')
    name.className = 'pal-name'
    if (row.kind === 'cmd') {
      name.textContent = nameOf(row.cmd, ctx())
      el.append(name)
      const keys = keysOf(row.cmd)
      if (row.cmd.param) {
        const more = scope.document.createElement('span')
        more.className = 'pal-more'
        more.setAttribute('aria-hidden', 'true')
        more.textContent = '›'
        el.append(more)
      }
      if (row.reason !== true) {
        el.setAttribute('aria-disabled', 'true')
        el.classList.add('off')
        const why = scope.document.createElement('span')
        why.className = 'pal-why'
        why.id = `${id}-why`
        why.textContent = row.reason
        el.setAttribute('aria-describedby', why.id)
        el.append(why)
      }
      if (row.cmd.percent) {
        const pct = scope.document.createElement('span')
        pct.className = 'shortcut pal-pct'
        pct.setAttribute('aria-hidden', 'true')
        pct.textContent = `%${row.cmd.percent}`
        el.append(pct)
      }
      if (keys) {
        const k = scope.document.createElement('span')
        k.className = 'shortcut'
        k.setAttribute('aria-hidden', 'true')
        k.textContent = keys
        el.append(k)
        el.setAttribute('aria-keyshortcuts', ariaKeysOf(row.cmd))
      }
    } else {
      if (row.swatch) {
        const sw = scope.document.createElement('span')
        sw.className = 'swatch'
        sw.setAttribute('aria-hidden', 'true')
        sw.style.setProperty('--c', row.swatch)
        el.append(sw)
      }
      name.textContent = row.label
      el.append(name)
      if (row.hint) {
        const hint = scope.document.createElement('span')
        hint.className = 'pal-why'
        hint.textContent = row.hint
        el.append(hint)
      }
      if (row.on) {
        el.dataset.current = ''
        const tick = scope.document.createElement('span')
        tick.className = 'pal-current'
        tick.textContent = 'current'
        tick.setAttribute('aria-label', 'current')
        el.append(tick)
      }
    }
    // The mouse picks and highlights; focus stays in the field.
    el.addEventListener('mousedown', (e) => e.preventDefault())
    el.addEventListener('click', () => {
      const i = options.findIndex((o) => o.el === el)
      if (i >= 0) {
        setActive(i, false)
        choose()
      }
    })
    el.addEventListener('pointermove', () => {
      const i = options.findIndex((o) => o.el === el)
      if (i !== active && i >= 0) setActive(i, false)
    })
    return el
  }

  function setActive(i: number, scroll = true): void {
    if (active >= 0) options[active]?.el.setAttribute('aria-selected', 'false')
    active = i
    const o = options[i]
    if (!o) {
      input.removeAttribute('aria-activedescendant')
      return
    }
    o.el.setAttribute('aria-selected', 'true')
    input.setAttribute('aria-activedescendant', o.el.id)
    if (scroll) o.el.scrollIntoView({ block: 'nearest' })
  }

  // ------------------------------------------------------------- choosing

  function choose(): void {
    const o = options[active]
    if (!o) return
    const { row } = o
    if (row.kind === 'cmd') {
      if (row.reason !== true) {
        cancelSayFrame?.()
        say('')
        const msg = `${nameOf(row.cmd, ctx())}: ${row.reason}`
        cancelSayFrame = scope.frame(() => {
          cancelSayFrame = null
          if (dlg.open) say(msg)
        })
        return
      }
      if (row.cmd.param) {
        ask(row.cmd)
        return
      }
      finish(row.cmd)
      return
    }
    finish(row.cmd, row.value)
  }

  /** A command was chosen: the palette closes, focus is in the document, and then the command runs (and may take the focus on). */
  let ran = false
  function finish(cmd: Command, arg?: string): void {
    ran = true
    modal.close()
    h.focusDocument()
    h.run(cmd, arg)
  }

  /** The parameter step: the same list, now of values. */
  function ask(cmd: Command): void {
    asking = cmd
    input.value = ''
    showMode()
    render()
  }

  function showMode(): void {
    const c = ctx()
    if (asking) {
      chip.hidden = false
      chip.textContent = nameOf(asking, c)
      prompt.hidden = false
      prompt.textContent = asking.param?.prompt ?? ''
      input.placeholder = asking.param?.prompt ?? ''
      input.setAttribute('aria-label', `${nameOf(asking, c)}: ${asking.param?.prompt ?? ''}`)
    } else if (group) {
      chip.hidden = false
      chip.textContent = groupName(group)
      prompt.hidden = true
      input.placeholder = `Search in ${groupName(group)}…`
      input.setAttribute('aria-label', `Search for a command in ${groupName(group)}`)
    } else {
      chip.hidden = true
      prompt.hidden = true
      input.placeholder = 'Search for a command…'
      input.setAttribute('aria-label', 'Search for a command')
    }
  }

  // ------------------------------------------------------------- keys

  input.addEventListener('input', () => render())
  input.addEventListener('keydown', (e) => {
    if (e.isComposing || e.keyCode === 229) return
    const n = options.length
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp': {
        e.preventDefault()
        if (n) setActive((active + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n)
        break
      }
      case 'PageDown':
      case 'PageUp': {
        e.preventDefault()
        if (n) setActive(Math.max(0, Math.min(n - 1, active + (e.key === 'PageDown' ? 8 : -8))))
        break
      }
      case 'Enter':
        e.preventDefault()
        choose()
        break
      case 'Backspace':
        // Nothing left to delete: back out of the parameter, then out of the group.
        if (input.value === '' && (asking || group)) {
          e.preventDefault()
          if (asking) asking = null
          else group = undefined
          showMode()
          render()
        }
        break
    }
  })
  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: 'input',
    onClose() {
      cancelCount?.()
      cancelCount = null
      cancelSayFrame?.()
      cancelSayFrame = null
      asking = null
      group = undefined
      options = []
      list.replaceChildren()
      input.value = ''
      input.removeAttribute('aria-activedescendant')
      status?.remove()
      status = null
    },
    restoreFocus() {
      if (!ran && !scope.root.querySelector('dialog[open]')) h.focusDocument()
      ran = false
    },
  })

  return {
    open(g, cmd) {
      if (dlg.open) return
      group = g
      asking = cmd ?? null
      input.value = ''
      status = scope.document.createElement('p')
      status.className = 'sr-only'
      status.setAttribute('role', 'status')
      status.setAttribute('aria-live', 'polite')
      dlg.append(status)
      showMode()
      render()
      modal.open(() => input)
    },
    close: modal.close,
    get isOpen() {
      return dlg.open
    },
  }
}
