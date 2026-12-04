// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The inline `%` commands. Typing `%` directly followed by a letter opens a
// small menu at the caret that filters as you type (`%fig`, `%dato`, `%h1`);
// Enter or Tab runs the highlighted command, the typed `%word` is taken out and
// the command runs, together one step for undo. A space, other punctuation
// or Escape closes it and leaves the text as it is, so "25 %" never triggers;
// `%%` types a literal `%`. A command with arguments takes them in braces,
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
import { type Command, type Ctx, nameOf, type Registry, resolveArg } from './commands'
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
 * `%` must start a word (not follow a letter, a digit or another `%`) and a
 * letter must follow it directly: "25 %" and "50%" are not tokens, "%dato" is.
 * Braces after the name hold an argument and may contain anything but braces.
 */
export function tokenAt(before: string): Token | null {
  const m = /(?<![\p{L}\p{N}%])%(\p{L}[\p{L}\p{N}]*)(?:\{([^{}\n]*)(\})?)?$/u.exec(before)
  if (!m) return null
  return {
    start: [...before.slice(0, m.index)].length,
    name: m[1] as string,
    args: m[2] ?? null,
    closed: m[3] !== undefined,
  }
}

/** Typing `%` after this makes a literal `%`: a `%` at the start of a word is already waiting. */
export const waitingPercent = (before: string): boolean => /(?<![\p{L}\p{N}%])%$/u.test(before)

/**
 * The commands that `name` (what is typed after `%`) stands for, best first:
 * keywords it is the start of or its letters are in, then words that
 * start the Danish or English name ("%date", "%footnote"). With braces typed
 * only a command with that very keyword and a parameter.
 */
export function candidates(registry: Registry, ctx: Ctx, name: string, braces: boolean): Command[] {
  const all = registry.percent(ctx)
  if (braces) {
    const k = name.toLowerCase()
    return all.filter((c) => c.percent === k && c.param)
  }
  const q = fold(name, 'ascii')
  const ranked: [Command, number][] = []
  for (const c of all) {
    const key = fuzzy(name, c.percent as string)
    const word = [c.da, c.en].some((l) =>
      fold(l, 'ascii')
        .split(/[^\p{L}\p{N}]+/u)
        .some((w) => w.startsWith(q)),
    )
    const s = Math.max(key ?? Number.NEGATIVE_INFINITY, word ? 300 : Number.NEGATIVE_INFINITY)
    if (s > Number.NEGATIVE_INFINITY) ranked.push([c, s])
  }
  return ranked.sort((a, b) => b[1] - a[1]).map(([c]) => c)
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
  readonly isOpen: boolean
}

export function percentMenu(h: PercentHost): PercentMenu {
  const { scope } = h
  const box = scope.document.createElement('div')
  box.className = 'pct-menu'
  box.id = scope.id('pct-menu')
  box.setAttribute('role', 'listbox')
  box.setAttribute('aria-label', 'Kommandoer med %')
  box.hidden = true
  scope.root.append(box)
  scope.onDispose(() => {
    restore()
    box.remove()
  })

  let token: Token | null = null
  let flat = -1
  let list: { cmd: Command; el: HTMLElement; reason: true | string }[] = []
  let active = 0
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
      el.setAttribute('aria-controls', box.id)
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
    box.replaceChildren()
    list = []
    token = null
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

  function draw(ed: Editing, cmds: Command[], keep: string | undefined): void {
    const c = h.ctx()
    box.replaceChildren()
    const base = scope.id(`pct-${++serial}`)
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
      box.append(el)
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
    token = t
    flat = ed.head[0]
    open(ed)
    draw(ed, cmds, keep)
    const say = `${cmds.length === 1 ? '1 kommando' : `${cmds.length} kommandoer`}: ${nameOf(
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
    if (t.args !== null && t.args.trim() !== '') {
      const v = resolveArg(cmd, h.ctx(), t.args)
      if (v === null) {
        h.announce(`«${t.args}» kan ikke bruges til ${nameOf(cmd, h.ctx())}`)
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
    if (!isOpen()) {
      // `%%`: the second `%` is not typed; the first is a literal `%`.
      if (e.key === '%' && !mod) {
        const ed = h.editing()
        const text = ed && before(ed)
        if (ed && text !== null && waitingPercent(text)) {
          e.preventDefault()
          literal = { flat: ed.head[0], start: ed.head[1] - 1 }
          return true
        }
      }
      return false
    }
    if (mod) return false
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp': {
        e.preventDefault()
        const n = list.length
        if (n) setActive((active + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n)
        return true
      }
      case 'Enter':
      case 'Tab':
        if (e.shiftKey) return false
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
    get isOpen() {
      return isOpen()
    },
  }
}
