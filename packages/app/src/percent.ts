// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The inline `%` commands. Typing `%` where a word starts opens a small menu
// at the caret with the commands people use most; letters after it filter
// (`%fig`, `%dato`, `%h1`). Enter or Tab runs the highlighted command, the
// typed `%word` is taken out and the command runs, together one step for undo.
// A space, a digit, other punctuation or Escape closes it and leaves the text
// as it is, so "25 %" and "50%" stay text; `%%` types a literal `%`. A command with arguments takes them in braces,
// `%fig{label}`, the clipboard token's syntax (`clipboard.ts`): braces keep
// the menu open and what is in them is the command's argument.
//
// Only commands with a `%` keyword are in it (the registry, `commands.ts`).
// Keys are taken before the editor's own only while the menu is open; an IME
// composing, a selection, a read-only document and the proofing menus are
// left alone. A combobox and listbox as seen from assistive technology: the
// text field the person types in is the combobox, `aria-activedescendant` the
// highlighted row, the count is announced.

import type { Announce } from './a11y'
import { type Choice, type Command, type Ctx, nameOf, type Registry, resolveArg } from './commands'
import type { Editing } from './editing'
import { fold, fuzzy } from './fuzzy'
import type { Scope } from './scope'

/** What was typed before the caret: `%` + a name, and the `{...}` that may follow. */
export interface Token {
  /** The `%`'s offset in characters (code points) in the paragraph. */
  start: number
  /** The keyword typed so far, as typed. */
  name: string
  /** What is in the braces so far, or null when no `{` was typed. */
  args: string | null
  /** The closing `}` was typed. */
  closed: boolean
}

/**
 * The token that ends `before` (the paragraph up to the caret), or null.
 * `%` must start a word (not follow a letter, a digit or another `%`); a bare
 * `%` is a token with an empty name (the menu of everything), and so is a
 * `%` that follows a number and a space ("Rabat 25 %" is a percentage). A
 * letter directly after it starts the name: "%dato". Braces after the name
 * hold an argument and may contain anything but braces.
 */
export function tokenAt(before: string): Token | null {
  const m = /(?<![\p{L}\p{N}%])%(?:(\p{L}[\p{L}\p{N}]*)(?:\{([^{}\n]*)(\})?)?)?$/u.exec(before)
  if (!m) return null
  if (m[1] === undefined && /\p{N}\s+$/u.test(before.slice(0, m.index))) return null
  return {
    start: [...before.slice(0, m.index)].length,
    name: m[1] ?? '',
    args: m[2] ?? null,
    closed: m[3] !== undefined,
  }
}

/**
 * Typing `%` after this makes a literal `%`: a `%` that could open the menu is
 * already waiting. "25 %" is a percentage, not a waiting `%`, so a `%` typed
 * after it is just a `%`.
 */
export const waitingPercent = (before: string): boolean => tokenAt(before)?.name === ''

/** What `%` alone shows first: the commands people reach for in the text; the rest follow in the registry's order. */
const COMMON = [
  'heading-1',
  'heading-2',
  'heading-3',
  'body-text',
  'bullets',
  'numbers',
  'table-insert',
  'picture',
  'footnote',
  'link',
  'date',
]

const MODES = ['plain', 'ascii', 'digraph'] as const
const startsWith = (q: string, t: string): boolean =>
  MODES.some((m) => fold(t, m).startsWith(fold(q, m)))

/**
 * The commands that `name` (what is typed after `%`) stands for, best first:
 * keywords it is the start of ("%f": `%fig`, `%fodnote`), then commands with a
 * Danish or English name that has a word starting with it ("%date",
 * "%footnote"). Only when neither finds anything are the letters taken in
 * order, scattered over the keyword ("%dto" finds `%dato`). Empty: the common
 * ones, then all. With braces only a command with that very keyword and a
 * parameter.
 */
const allKeywords = (c: Command): string[] =>
  [c.percent, ...(c.percentAliases ?? [])].filter((x): x is string => !!x)

export function candidates(registry: Registry, ctx: Ctx, name: string, braces: boolean): Command[] {
  const all = registry.percent(ctx)
  if (braces) {
    const k = name.toLowerCase()
    return all.filter((c) => allKeywords(c).includes(k) && c.param)
  }
  if (name === '') {
    const rank = (c: Command) => {
      const i = COMMON.indexOf(c.id)
      return i < 0 ? COMMON.length : i
    }
    return all
      .map((c, i) => [c, i] as const)
      .sort((a, b) => rank(a[0]) - rank(b[0]) || a[1] - b[1])
      .map(([c]) => c)
  }
  const kw = (c: Command) => c.percent as string
  const byKey = all.filter((c) => allKeywords(c).some((k) => startsWith(name, k)))
  const byWord = all.filter(
    (c) =>
      !byKey.includes(c) &&
      [c.da, c.en].some((l) =>
        MODES.some((m) =>
          fold(l, m)
            .split(/[^\p{L}\p{N}]+/u)
            .some((w) => w.startsWith(fold(name, m))),
        ),
      ),
  )
  if (byKey.length + byWord.length > 0) {
    // Exact keyword first, then the shorter ones; the registry's order otherwise.
    const exact = (c: Command) =>
      allKeywords(c).some((k) => MODES.some((m) => fold(k, m) === fold(name, m))) ? 0 : 1
    byKey.sort((a, b) => exact(a) - exact(b) || kw(a).length - kw(b).length)
    return [...byKey, ...byWord]
  }
  return all
    .map((c) => {
      const best = allKeywords(c).reduce<number | null>((acc, k) => {
        const s = fuzzy(name, k)
        return s !== null && (acc === null || s > acc) ? s : acc
      }, null)
      return [c, best] as const
    })
    .filter((e): e is readonly [Command, number] => e[1] !== null)
    .sort((a, b) => b[1] - a[1])
    .map(([c]) => c)
}

export interface PercentHost {
  scope: Scope
  registry: Registry
  ctx(): Ctx
  announce: Announce
  editing(): Editing | null
  /** Run a command (the editor counts it as used and tells what went wrong). */
  run(cmd: Command, arg?: string): void
}

export interface PercentMenu {
  /**
   * The caret moved or the text changed (called after the editor drew its
   * caret): `edited` says the text changed since the last call.
   */
  sync(edited: boolean): void
  /** A key before the editor's own; true when it was taken. */
  key(e: KeyboardEvent): boolean
  close(): void
}

export function percentMenu(h: PercentHost): PercentMenu {
  const { scope } = h
  const box = scope.document.createElement('div')
  box.className = 'pct-menu'
  box.hidden = true
  // The listbox scrolls; the hints under it stay.
  const rowsEl = scope.document.createElement('div')
  rowsEl.className = 'pct-list'
  rowsEl.id = scope.id('pct-menu')
  rowsEl.setAttribute('role', 'listbox')
  rowsEl.setAttribute('aria-label', 'Commands with %')
  const foot = scope.document.createElement('p')
  foot.className = 'pal-foot pct-foot'
  foot.setAttribute('aria-hidden', 'true')
  foot.textContent = 'Type to filter · ↑↓ choose · Enter insert · Esc close · %% inserts %'
  box.append(rowsEl, foot)
  scope.root.append(box)
  scope.onDispose(() => {
    restore()
    box.remove()
  })

  let token: Token | null = null
  let flat = -1
  let list: { cmd: Command; el: HTMLElement; reason: true | string; choice?: Choice }[] = []
  let active = 0
  /** An arrow key chose a row: only then does Enter or Tab run a command from a bare `%`. */
  let chosen = false
  let serial = 0
  /** The `%` that `%%` made literal: no menu for the word after it. */
  let literal: { flat: number; start: number } | null = null
  /** The field's own ARIA, put back when the menu closes. */
  let saved: { role: string | null; multiline: string | null } | null = null
  let field: HTMLElement | null = null

  const isOpen = () => !box.hidden

  /** The text before the caret, if it is a plain caret in an editable paragraph. */
  function before(ed: Editing): string | null {
    if (ed.readOnly || ed.composing || !ed.collapsed() || !ed.canEditHere()) return null
    return [...ed.doc.text(ed.head[0])].slice(0, ed.head[1]).join('')
  }

  function open(ed: Editing): void {
    box.hidden = false
    const el = ed.inputEl
    if (field !== el) restore()
    if (!saved) {
      field = el
      saved = { role: el.getAttribute('role'), multiline: el.getAttribute('aria-multiline') }
      el.setAttribute('role', 'combobox')
      el.removeAttribute('aria-multiline')
      el.setAttribute('aria-autocomplete', 'list')
      el.setAttribute('aria-haspopup', 'listbox')
      el.setAttribute('aria-controls', rowsEl.id)
    }
    el.setAttribute('aria-expanded', 'true')
  }

  /** Put the field's ARIA back as it was. */
  function restore(): void {
    const el = field
    if (!el || !saved) return
    if (saved.role === null) el.removeAttribute('role')
    else el.setAttribute('role', saved.role)
    if (saved.multiline !== null) el.setAttribute('aria-multiline', saved.multiline)
    for (const a of [
      'aria-autocomplete',
      'aria-haspopup',
      'aria-controls',
      'aria-expanded',
      'aria-activedescendant',
    ])
      el.removeAttribute(a)
    saved = null
    field = null
  }

  function close(): void {
    if (!isOpen()) return
    box.hidden = true
    rowsEl.replaceChildren()
    list = []
    token = null
    chosen = false
    restore()
  }

  function setActive(i: number): void {
    list[active]?.el.setAttribute('aria-selected', 'false')
    active = i
    const o = list[i]
    if (!o) return
    o.el.setAttribute('aria-selected', 'true')
    field?.setAttribute('aria-activedescendant', o.el.id)
    o.el.scrollIntoView({ block: 'nearest' })
  }

  function draw(ed: Editing, cmds: Command[], keep: string | undefined, t: Token): void {
    const c = h.ctx()
    rowsEl.replaceChildren()
    const base = scope.id(`pct-${++serial}`)
    // Live `{...}` argument choice autocomplete when the command has a choice param!
    const single = cmds.length === 1 ? cmds[0] : undefined
    if (t.args !== null && single && single.param?.kind === 'choice') {
      const q = t.args.trim()
      const all = single.param.choices(c)
      const filtered = q
        ? all.filter(
            (ch) =>
              startsWith(q, ch.label) ||
              startsWith(q, ch.value) ||
              (ch.hint ? startsWith(q, ch.hint) : false) ||
              fuzzy(q, ch.label) !== null ||
              fuzzy(q, ch.value) !== null,
          )
        : all
      const reason = single.enabled(c)
      list = filtered.slice(0, 14).map((choice, i) => {
        const el = scope.document.createElement('div')
        el.id = `${base}-${i}`
        el.className = 'pct-row'
        el.setAttribute('role', 'option')
        el.setAttribute('aria-selected', 'false')
        if (choice.swatch) {
          const sw = scope.document.createElement('span')
          sw.className = 'swatch'
          sw.style.setProperty('--c', choice.swatch)
          el.append(sw)
        }
        const name = scope.document.createElement('span')
        name.className = 'pal-name'
        name.textContent = choice.label
        el.append(name)
        if (choice.hint) {
          const hint = scope.document.createElement('span')
          hint.className = 'pal-why'
          hint.textContent = choice.hint
          el.append(hint)
        }
        el.addEventListener('mousedown', (e) => e.preventDefault())
        el.addEventListener('click', () => {
          active = i
          run()
          ed.focus()
        })
        rowsEl.append(el)
        return { cmd: single, el, reason, choice }
      })
      if (list.length > 0) {
        setActive(0)
        place(ed)
        return
      }
    }
    list = cmds.map((cmd, i) => {
      const reason = cmd.enabled(c)
      const el = scope.document.createElement('div')
      el.id = `${base}-${i}`
      el.className = 'pct-row'
      el.setAttribute('role', 'option')
      el.setAttribute('aria-selected', 'false')
      const key = scope.document.createElement('span')
      key.className = 'shortcut pct-key'
      key.textContent = `%${cmd.percent}`
      const name = scope.document.createElement('span')
      name.className = 'pal-name'
      name.textContent = nameOf(cmd, c)
      el.append(key, name)
      if (reason !== true) {
        el.setAttribute('aria-disabled', 'true')
        el.classList.add('off')
        const why = scope.document.createElement('span')
        why.className = 'pal-why'
        why.id = `${el.id}-why`
        why.textContent = reason
        el.setAttribute('aria-describedby', why.id)
        el.append(why)
      }
      el.addEventListener('mousedown', (e) => e.preventDefault())
      el.addEventListener('click', () => {
        active = i
        run()
        ed.focus()
      })
      rowsEl.append(el)
      return { cmd, el, reason }
    })
    const kept = keep ? list.findIndex((o) => o.cmd.id === keep) : -1
    const first = list.findIndex((o) => o.reason === true)
    setActive(kept >= 0 ? kept : Math.max(0, first))
    place(ed)
  }

  /** Under the caret, or over it where the page ends. */
  function place(ed: Editing): void {
    const r = ed.caretRect
    if (!r) return
    const { innerWidth: w, innerHeight: hgt } = scope.window
    const b = box.getBoundingClientRect()
    const below = r.bottom + 4
    box.style.left = `${Math.max(8, Math.min(r.left, w - b.width - 8))}px`
    box.style.top = `${below + b.height > hgt - 8 ? Math.max(8, r.top - b.height - 4) : below}px`
  }

  let counted = ''
  function sync(edited: boolean): void {
    const ed = h.editing()
    if (!ed) {
      close()
      return
    }
    const text = before(ed)
    const t = text === null ? null : tokenAt(text)
    // A `%` that `%%` made literal stays one: no menu for the word after it.
    if (
      literal &&
      (literal.flat !== ed.head[0] || (text !== null && [...text][literal.start] !== '%'))
    )
      literal = null
    if (!t || (literal && t.start === literal.start)) {
      close()
      return
    }
    // It opens on typing; a caret that merely arrives at a `%word` leaves it alone.
    if (!isOpen() && !(edited && ed.typing)) return
    const cmds = candidates(h.registry, h.ctx(), t.name, t.args !== null)
    if (cmds.length === 0) {
      close()
      return
    }
    const keep =
      isOpen() && token?.start === t.start && flat === ed.head[0] ? list[active]?.cmd.id : undefined
    if (!(isOpen() && token?.start === t.start && flat === ed.head[0] && token.name === t.name))
      chosen = false
    token = t
    flat = ed.head[0]
    open(ed)
    draw(ed, cmds, keep, t)
    const say = `${cmds.length === 1 ? '1 command' : `${cmds.length} commands`}: ${nameOf(
      (list[active] as { cmd: Command }).cmd,
      h.ctx(),
    )}`
    if (say !== counted) {
      counted = say
      h.announce(say)
    }
  }

  function run(): void {
    const ed = h.editing()
    const t = token
    const o = list[active]
    if (!ed || !t || !o) return
    const { cmd } = o
    if (o.reason !== true) {
      h.announce(`${nameOf(cmd, h.ctx())}: ${o.reason}`)
      return
    }
    let arg: string | undefined
    if (o.choice) {
      arg = o.choice.value
    } else if (t.args !== null && t.args.trim() !== '') {
      const v = resolveArg(cmd, h.ctx(), t.args)
      if (v === null) {
        h.announce(`“${t.args}” cannot be used with ${nameOf(cmd, h.ctx())}`)
        return
      }
      arg = v
    }
    const [at, end] = [t.start, ed.head[1]]
    const p = ed.head[0]
    close()
    counted = ''
    // The `%word` goes and the command runs: one step for undo.
    ed.compound(nameOf(cmd, h.ctx()), () => {
      if (!ed.removeText(p, at, end, performance.now())) return
      h.run(cmd, arg)
    })
  }

  scope.on(scope.window, 'pointerdown', (e) => {
    if (isOpen() && !box.contains(e.target as Node)) close()
  })
  scope.on(scope.window, 'blur', () => close())

  function key(e: KeyboardEvent): boolean {
    const mod = e.ctrlKey || e.metaKey || e.altKey
    // `%%`: the second `%` is not typed; the first is a literal `%`.
    if (e.key === '%' && !mod) {
      const ed = h.editing()
      const text = ed && before(ed)
      if (ed && text !== null && waitingPercent(text)) {
        e.preventDefault()
        literal = { flat: ed.head[0], start: ed.head[1] - 1 }
        close()
        return true
      }
    }
    if (!isOpen() || mod) return false
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp': {
        e.preventDefault()
        const n = list.length
        if (n) setActive((active + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n)
        chosen = true
        return true
      }
      case 'Enter':
      case 'Tab':
        if (e.shiftKey) return false
        // A lone `%` with nothing chosen is not a request: Enter is a new line,
        // Tab is Tab, and the `%` stays.
        if (token?.name === '' && !chosen) {
          close()
          return false
        }
        e.preventDefault()
        run()
        return true
      case 'Escape':
        e.preventDefault()
        close()
        return true
    }
    return false
  }

  return {
    sync,
    key,
    close,
  }
}
