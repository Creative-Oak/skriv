// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The command registry: every action of skriv is defined once, here, and is
// reached from the menus, the toolbar, the command palette (Ctrl+/) and the
// inline `%` menu. A command says what it is called (Danish and English, and
// what else people may call it), where it belongs, whether it has a `%`
// keyword and a shortcut, whether it takes a parameter, when it can run and
// what it does. The menus, the palette and the `%` menu only draw and call.
//
// To add a command (another module's, say "Beskær"):
//
//     register({ id: 'crop', da: 'Beskær', en: 'Crop', group: 'insert', edits: true,
//                run: (ctx) => edit(ctx, (ed) => ed.crop()) })
//
// No DOM here: the registry and the search are tested without a browser.

import type { Doc, Outcome } from './core'
import type { Editing } from './editing'
import { type Field, score } from './fuzzy'
import type { PrefScope } from './prefs'
import { type ShortcutId, ariaLabel as shortcutAria, label as shortcutLabel } from './shortcuts'

/** The palette's groups: the menus' names, and the rest of what skriv can do. */
export type GroupId = 'file' | 'edit' | 'view' | 'format' | 'table' | 'insert' | 'help'

/** In the order the palette shows them. */
export const GROUPS: readonly { id: GroupId; da: string; en: string }[] = [
  { id: 'file', da: 'File', en: 'File' },
  { id: 'edit', da: 'Edit', en: 'Edit' },
  { id: 'view', da: 'View', en: 'View' },
  { id: 'format', da: 'Format', en: 'Format' },
  { id: 'table', da: 'Table', en: 'Table' },
  { id: 'insert', da: 'Insert', en: 'Insert' },
  { id: 'help', da: 'Help', en: 'Help' },
]

export const groupName = (id: GroupId): string => GROUPS.find((g) => g.id === id)?.en ?? id

/** What the editor offers a command to work with. */
export interface Ctx {
  /** The editing of the open document, or null when none is open. */
  readonly ed: Editing | null
  readonly doc: Doc | null
  readonly readOnly: boolean
  /** Mounted by a host page (no files on disk). */
  readonly embed: boolean
  /** A sync service with version history is connected. */
  readonly versions: boolean
  readonly app: Actions
  /** Editor scope for per-instance preferences. */
  readonly scope?: PrefScope
  /** Brand palette colors passed by the host (e.g. Frank& brand kit). */
  readonly brandColors?: readonly { name: string; hex: string }[]
  /** Something to say to the person: the status row and the screen reader. */
  say(msg: string): void
}

/** What only the editor itself can do: files, dialogs, the view. */
export interface Actions {
  open(): void
  newDocument(): void
  save(): void
  saveAs(format: 'docx' | 'odt'): void
  print(pdf: boolean): void
  exportPdf(): void
  keys(): void
  versions(): void
  paragraph(): void
  pageSetup(): void
  pageNumbers(): void
  applyMaster(): void
  headerFooter(kind: 'header' | 'footer'): void
  tocDialog(configure?: boolean): void
  link(): void
  date(): void
  reference(): void
  chars(): void
  dictionary(): void
  pickPicture(): void
  altEditor(size: boolean): void
  toggleOutline(): void
  toggleAnchors(): void
  toggleInvisibles(): void
  toggleRuler(): void
  zoom(z: 'in' | 'out' | 'fit' | number): void
  find(replace: boolean): void
  toggleProofing(): void
  readonly outlineShown: boolean
  readonly anchorsShown: boolean
  readonly invisiblesShown: boolean
  readonly rulerShown: boolean
  /** The document has anything anchored (the "Vis ankre" button is there). */
  readonly hasAnchors: boolean
  readonly hasMaster: boolean
  readonly proofingOn: boolean
}

/** One of the values a choice parameter offers. */
export interface Choice {
  value: string
  label: string
  /** A little more, to the right ("Niveau 1"). */
  hint?: string
  /** A colour to show beside it. */
  swatch?: string
  /** It is the current value. */
  on?: boolean
  /** The pill's style menu draws it in this style (`body`, `h1`, `title`…). */
  preview?: string
  /** It goes under the menu's "Flere typografier". */
  more?: boolean
  /** More names to find it by. */
  synonyms?: readonly string[]
}

export type Param =
  | {
      kind: 'choice'
      /** What to ask: "Vælg størrelse". */
      prompt: string
      choices(ctx: Ctx): Choice[]
      /** Also accept a typed value that is not in the list (a font size, a zoom): its label, and its value or null. */
      custom?: { label(text: string): string; parse(text: string): string | null }
      /** The command can run without a value: this is what that row says ("Standard (3 × 3)"). */
      optional?: string
    }
  | {
      kind: 'text'
      prompt: string
      /** A hint of the form ("3x4"). */
      example?: string
      optional?: string
    }

export interface CommandDef {
  id: string
  /** The Danish name, as menus and the palette show it. */
  da: string
  en: string
  /** More names, Danish or English; search matches them too. */
  synonyms?: readonly string[]
  group: GroupId
  /** The keyword after `%` that runs it from the text. */
  percent?: string
  /** Additional `%` keywords (e.g. English aliases for Danish keywords, or vice versa). */
  percentAliases?: readonly string[]
  shortcut?: ShortcutId
  param?: Param
  /** It changes the document: off in a read-only one. */
  edits?: boolean
  /** It needs an open document (default). */
  needsDoc?: boolean
  /** Another condition: true, or the reason it cannot run now (shown in the palette). */
  enabled?(ctx: Ctx): true | string
  /** Not offered at all here (no "Åbn…" in the embed). */
  hidden?(ctx: Ctx): boolean
  /** The name as it is now, where it changes ("Tilbage til teksten"). */
  label?(ctx: Ctx): string
  /** A shorter name inside a menu that has a heading of its own ("Venstre" under "Justering"). */
  short?: string
  /** A toggle or one of a set: on now? (menus draw a tick; the toolbar presses.) */
  check?: { kind: 'check' | 'radio'; on(ctx: Ctx): boolean }
  /**
   * Do it. `arg` is the parameter: absent when none was given (a command with an
   * optional parameter then does its usual thing: asks, or uses a default).
   * Returns the core's Outcome of the edit, or null when nothing was edited
   * (a dialog opened, the view changed, it was refused).
   */
  run(ctx: Ctx, arg?: string): Outcome | null | Promise<Outcome | null>
}

export interface Command extends CommandDef {
  /** true, or why not. Read-only, no document and the command's own conditions are in it. */
  enabled(ctx: Ctx): true | string
}

export const NO_DOCUMENT = 'Open a document first'
export const READ_ONLY = 'Document is read-only'

/** The Outcome of what `f` made the editor do, or null when it did nothing to the document. */
export function edit(ctx: Ctx, f: (ed: Editing) => unknown): Outcome | null {
  const ed = ctx.ed
  if (!ed) return null
  ed.lastOutcome = null
  f(ed)
  return ed.lastOutcome
}

export class Registry {
  private readonly map = new Map<string, Command>()

  /** Add commands; a later one with the same id replaces the earlier. Returns the way to take them out again. */
  add(...defs: CommandDef[]): () => void {
    const ids: string[] = []
    for (const d of defs) {
      const needsDoc = d.needsDoc ?? true
      const own = d.enabled
      const c: Command = {
        ...d,
        enabled: (ctx) => {
          if (needsDoc && !ctx.ed) return NO_DOCUMENT
          if (d.edits && ctx.readOnly) return READ_ONLY
          return own ? own(ctx) : true
        },
      }
      this.map.set(d.id, c)
      ids.push(d.id)
    }
    return () => {
      for (const id of ids) this.map.delete(id)
    }
  }

  get(id: string): Command | undefined {
    return this.map.get(id)
  }

  /** Every command offered here, in the order they were added. */
  all(ctx?: Ctx): Command[] {
    const all = [...this.map.values()]
    return ctx ? all.filter((c) => !c.hidden?.(ctx)) : all
  }

  /** The commands that have a `%` keyword. */
  percent(ctx?: Ctx): Command[] {
    return this.all(ctx).filter((c) => c.percent)
  }

  /** The command with this `%` keyword (exactly, including aliases), if any. */
  byPercent(keyword: string): Command | undefined {
    const k = keyword.toLowerCase()
    return [...this.map.values()].find(
      (c) => c.percent === k || (c.percentAliases?.includes(k) ?? false),
    )
  }

  /**
   * The commands that match `query` (Danish or English, label, synonym or
   * keyword), best first; with no query, all of them in the order added. In
   * one group when `group` is given.
   */
  search(query: string, ctx: Ctx, group?: GroupId): Command[] {
    const pool = this.all(ctx).filter((c) => !group || c.group === group)
    if (!query.trim()) return pool
    const ranked: [Command, number][] = []
    for (const c of pool) {
      const s = score(query, fields(c, ctx))
      if (s !== null) ranked.push([c, s])
    }
    return ranked.sort((a, b) => b[1] - a[1]).map(([c]) => c)
  }
}

/** The names a command is found by. */
function fields(c: Command, ctx?: Ctx): Field[] {
  const out: Field[] = [
    { text: c.da, weight: 1 },
    { text: c.en, weight: 1 },
    ...(c.synonyms ?? []).map((text) => ({ text, weight: 0.85 })),
  ]
  const now = ctx ? c.label?.(ctx) : undefined
  if (now && now !== c.en && now !== c.da) out.push({ text: now, weight: 1 })
  if (c.percent) out.push({ text: c.percent, weight: 0.9 })
  for (const a of c.percentAliases ?? []) out.push({ text: a, weight: 0.88 })
  return out
}

/** The name to show: `label(ctx)` where it changes, else the English one. */
export const nameOf = (c: Command, ctx: Ctx): string => c.label?.(ctx) ?? c.en

/** The shortcut as people read it, or ''. */
export const keysOf = (c: Command): string => (c.shortcut ? shortcutLabel(c.shortcut) : '')

/** The same for `aria-keyshortcuts`, or ''. */
export const ariaKeysOf = (c: Command): string => (c.shortcut ? shortcutAria(c.shortcut) : '')

const same = (a: string, b: string) => a.localeCompare(b, 'en', { sensitivity: 'base' }) === 0

/**
 * The value an argument stands for: `{...}` after `%`, or what was typed in
 * the palette. A choice: the value or the label of one of them, else what
 * `custom` makes of it. Text: as it is. null: it is not a value.
 */
export function resolveArg(c: Command, ctx: Ctx, arg: string): string | null {
  const p = c.param
  const text = arg.trim()
  if (!p || !text) return null
  if (p.kind === 'text') return text
  const hit = p.choices(ctx).find((x) => same(x.value, text) || same(x.label, text))
  return hit ? hit.value : (p.custom?.parse(text) ?? null)
}

/** The registry the app uses; `command-set.ts` fills it. */
export const registry = new Registry()

/** Add a command to the app's registry: the one-liner for a new feature. */
export const register = (...defs: CommandDef[]): (() => void) => registry.add(...defs)
