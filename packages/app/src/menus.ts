// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The Filer, Formatér, Tabel and Indsæt menus, drawn from the command
// registry: which commands each shows is `MENUS` in `command-set.ts`, what a
// command is called, whether it is on or can run, and its shortcut come from
// the command. Each menu ends with "Flere kommandoer…", which opens the
// palette in that menu's group. Pattern as the other menus: role="menu", the
// arrow keys, Home and End, Escape, Tab leaving it.

import type { MenuEntry, MenuSpec } from './command-set'
import { ariaKeysOf, type Command, type Ctx, keysOf, nameOf, type Registry } from './commands'
import type { Scope } from './scope'
import { ariaLabel as shortcutAria, label as shortcutLabel } from './shortcuts'

const TICK =
  '<svg class="tick" aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5"></path></svg>'

export interface MenuDeps {
  scope: Scope
  registry: Registry
  ctx: Ctx
  /** An item was chosen. */
  pick(cmd: Command): void
  /** "Flere kommandoer…" was chosen. */
  more(): void
}

/** A command that cannot run without a value: choosing it opens the palette at its values. */
export const asks = (cmd: Command): boolean => !!cmd.param && !cmd.param.optional

/** One item: its name, its shortcut, a tick when it is on, off with the reason when it cannot run. */
function item(d: MenuDeps, cmd: Command, label?: string): HTMLButtonElement {
  const doc = d.scope.document
  const b = doc.createElement('button')
  b.type = 'button'
  b.dataset.op = cmd.id
  const kind = cmd.check?.kind
  b.setAttribute(
    'role',
    kind === 'radio' ? 'menuitemradio' : kind === 'check' ? 'menuitemcheckbox' : 'menuitem',
  )
  if (cmd.check) b.setAttribute('aria-checked', `${cmd.check.on(d.ctx)}`)
  b.append(label ?? nameOf(cmd, d.ctx))
  const keys = keysOf(cmd)
  if (keys) {
    // Said by the screen reader as the item's keyboard shortcut, not as part of its name.
    const k = doc.createElement('span')
    k.className = 'shortcut'
    k.setAttribute('aria-hidden', 'true')
    k.textContent = keys
    b.append(k)
    b.setAttribute('aria-keyshortcuts', ariaKeysOf(cmd))
  } else if (asks(cmd)) {
    // It asks for its value in the palette's list.
    const m = doc.createElement('span')
    m.className = 'shortcut'
    m.setAttribute('aria-hidden', 'true')
    m.textContent = '›'
    b.append(m)
  }
  if (cmd.check) b.insertAdjacentHTML('beforeend', TICK)
  const reason = cmd.enabled(d.ctx)
  if (reason !== true) {
    b.disabled = true
    b.title = reason
  }
  b.addEventListener('click', () => d.pick(cmd))
  return b
}

/** The menu's items (and its groups, with their headings), and the "Flere kommandoer…" row. */
export function menuItems(spec: MenuSpec, d: MenuDeps): HTMLElement[] {
  const doc = d.scope.document
  const out: HTMLElement[] = []
  const one = (e: MenuEntry): HTMLElement[] => {
    if (typeof e === 'string') {
      const cmd = d.registry.get(e)
      return cmd && !cmd.hidden?.(d.ctx) ? [item(d, cmd)] : []
    }
    if ('command' in e) {
      const cmd = d.registry.get(e.command)
      return cmd && !cmd.hidden?.(d.ctx) ? [item(d, cmd, e.label)] : []
    }
    const g = doc.createElement('div')
    g.className = 'group'
    g.setAttribute('role', 'group')
    g.setAttribute('aria-labelledby', d.scope.id(e.id))
    const h = doc.createElement('div')
    h.className = 'heading'
    h.id = d.scope.id(e.id)
    h.textContent = e.heading
    const box = doc.createElement('div')
    for (const id of e.items) {
      const cmd = d.registry.get(id)
      if (cmd && !cmd.hidden?.(d.ctx)) box.append(item(d, cmd, cmd.short))
    }
    g.append(h, box)
    return [g]
  }
  for (const e of spec.entries) out.push(...one(e))
  // The way to everything else. Always there, also in a read-only document.
  const more = doc.createElement('button')
  more.type = 'button'
  more.dataset.always = ''
  more.dataset.op = 'more'
  more.setAttribute('role', 'menuitem')
  more.append('Flere kommandoer…')
  const k = doc.createElement('span')
  k.className = 'shortcut'
  k.setAttribute('aria-hidden', 'true')
  k.textContent = shortcutLabel('palette')
  more.append(k)
  more.setAttribute('aria-keyshortcuts', shortcutAria('palette'))
  more.addEventListener('click', () => d.more())
  const foot = doc.createElement('div')
  foot.className = spec.entries.some((e) => typeof e !== 'string' && 'heading' in e)
    ? 'group more'
    : 'more'
  foot.append(more)
  out.push(foot)
  return out
}

export interface MenuKeyOptions {
  /** Also stop propagation on Escape (so a surrounding document listener ignores it). */
  stopEscape?: boolean
  /** Move with Left/Right in addition to Up/Down (default: true). */
  horizontal?: boolean
  /** Selector for navigable items (default: `button:not(:disabled)`). */
  selector?: string
}

/**
 * The keys of an open menu: arrows (and Home, End) move between its items,
 * Escape and Tab close it. `byEscape` says whether it was Escape.
 */
export function menuKeys(
  menu: HTMLElement,
  scope: Scope,
  close: (byEscape: boolean) => void,
  opts: MenuKeyOptions = {},
): (e: KeyboardEvent) => void {
  const horiz = opts.horizontal ?? true
  const sel = opts.selector ?? 'button:not(:disabled)'
  return (e) => {
    const buttons = [...menu.querySelectorAll<HTMLElement>(sel)]
    const i = buttons.indexOf(scope.document.activeElement as HTMLElement)
    const n = buttons.length
    const next = e.key === 'ArrowDown' || (horiz && e.key === 'ArrowRight')
    const prev = e.key === 'ArrowUp' || (horiz && e.key === 'ArrowLeft')
    if (next || prev) {
      if (!n) return
      e.preventDefault()
      buttons[(i + (next ? 1 : n - 1) + n) % n]?.focus()
    } else if (e.key === 'Home' || e.key === 'End') {
      if (!n) return
      e.preventDefault()
      buttons[e.key === 'Home' ? 0 : n - 1]?.focus()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      if (opts.stopEscape) e.stopPropagation()
      close(true)
    } else if (e.key === 'Tab') {
      close(false)
    }
  }
}

/** Focus: the item that is on in a menu with ticks, else the first that can be used. */
export function focusFirst(menu: HTMLElement, fallback: HTMLElement): void {
  const on = menu.querySelector<HTMLElement>('[aria-checked="true"]:not(:disabled)')
  const first = menu.querySelector<HTMLElement>('button:not(:disabled)')
  ;(on ?? first ?? fallback).focus()
}
