// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Afsnit" dialog: indents, space before and after, line spacing, page
// breaking and tab stops of the selected paragraphs. A modal <dialog>: the
// rest of the page is inert while it is open, Tab stays inside it, Escape
// closes it, and focus goes back to the document.

import type { Announce } from './a11y'
import type { LineSpec, ParaChange, ParaValues, TabKind } from './core'
import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), select:not(:disabled)'

const KIND_NAMES: Record<TabKind, string> = {
  left: 'venstre',
  center: 'centreret',
  right: 'højre',
  decimal: 'decimal',
}

const PRESETS = ['100', '115', '150', '200']

/** Centimetres as Danes write them: "1,25". */
const cm = (v: number): string => `${Math.round(v * 1000) / 1000}`.replace('.', ',')

const same = (a: number, b: number): boolean => Math.abs(a - b) < 0.0005

type Stop = { pos: number; kind: TabKind }

export function paragraphDialog(
  scope: Scope,
  announce: Announce,
  getEditing: () => Editing | null,
  fallback: () => void,
): { open(): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('para-dialog')
  const form = $<HTMLFormElement>('para-form')
  const error = $('para-error')
  const f = {
    left: $<HTMLInputElement>('pf-left'),
    right: $<HTMLInputElement>('pf-right'),
    special: $<HTMLSelectElement>('pf-special'),
    by: $<HTMLInputElement>('pf-by'),
    before: $<HTMLInputElement>('pf-before'),
    after: $<HTMLInputElement>('pf-after'),
    line: $<HTMLSelectElement>('pf-line'),
    linePt: $<HTMLInputElement>('pf-line-pt'),
    pageBreak: $<HTMLInputElement>('pf-break'),
    keepNext: $<HTMLInputElement>('pf-keep-next'),
    keepTogether: $<HTMLInputElement>('pf-keep-together'),
    tabPos: $<HTMLInputElement>('pf-tab-pos'),
    tabKind: $<HTMLSelectElement>('pf-tab-kind'),
    tabSet: $<HTMLButtonElement>('pf-tab-set'),
    tabs: $('pf-tabs'),
    tabClear: $<HTMLButtonElement>('pf-tab-clear'),
  }
  let start: ParaValues | null = null
  let stops: Stop[] = []
  let opener: HTMLElement | null = null

  const fail = (msg: string, field?: HTMLElement) => {
    error.textContent = msg
    error.hidden = false
    announce(msg)
    field?.focus()
  }

  const drawStops = () => {
    f.tabs.replaceChildren(
      ...stops.map((t) => {
        const li = document.createElement('li')
        const label = `${cm(t.pos)} cm, ${KIND_NAMES[t.kind]}`
        const rm = document.createElement('button')
        rm.type = 'button'
        rm.textContent = 'Fjern'
        rm.setAttribute('aria-label', `Fjern tabulator ved ${label}`)
        rm.addEventListener('click', () => {
          stops = stops.filter((x) => x !== t)
          drawStops()
          ;(f.tabs.querySelector<HTMLElement>('button') ?? f.tabPos).focus()
        })
        li.append(`${label} `, rm)
        return li
      }),
    )
    f.tabClear.disabled = stops.length === 0
  }

  /** Line spacing as the select and the points field say it; null: the style's. */
  const lineSpec = (): LineSpec | null | undefined => {
    const v = f.line.value
    if (v === 'style') return null
    if (v === 'exact' || v === 'atleast') {
      const pt = f.linePt.valueAsNumber
      if (!(pt >= 1 && pt <= 1000)) return undefined
      return { kind: v, value: pt }
    }
    return { kind: 'percent', value: Number(v) }
  }

  const lineMode = () => {
    const pt = f.line.value === 'exact' || f.line.value === 'atleast'
    f.linePt.disabled = !pt
    if (!pt) f.linePt.value = ''
  }
  f.line.addEventListener('change', () => {
    lineMode()
    if (!f.linePt.disabled && !f.linePt.value) f.linePt.value = '14'
  })
  f.special.addEventListener('change', () => {
    f.by.disabled = f.special.value === 'none'
    if (!f.by.disabled && !(f.by.valueAsNumber > 0)) f.by.value = '1.25'
  })

  const fill = (v: ParaValues) => {
    f.left.value = `${v.left}`
    f.right.value = `${v.right}`
    f.special.value = v.first > 0 ? 'first' : v.first < 0 ? 'hanging' : 'none'
    f.by.value = `${Math.abs(v.first)}`
    f.by.disabled = v.first === 0
    f.before.value = `${v.before}`
    f.after.value = `${v.after}`
    // A line spacing the select has no entry for gets one.
    for (const o of f.line.querySelectorAll('option[data-extra]')) o.remove()
    if (v.line_kind === 'percent') {
      const val = `${v.line_value}`
      if (!PRESETS.includes(val)) {
        const o = document.createElement('option')
        o.value = val
        o.dataset.extra = ''
        o.textContent = `${cm(v.line_value)} %`
        f.line.prepend(o)
      }
      f.line.value = val
      f.linePt.value = ''
    } else {
      f.line.value = v.line_kind
      f.linePt.value = `${v.line_value}`
    }
    lineMode()
    f.pageBreak.checked = v.page_break
    f.keepNext.checked = v.keep_next
    f.keepTogether.checked = v.keep_together
    stops = v.tabs.map((t) => ({ pos: t.pos, kind: t.kind }))
    f.tabPos.value = ''
    f.tabKind.value = 'left'
    drawStops()
    error.hidden = true
    error.textContent = ''
  }

  const setStop = () => {
    const pos = f.tabPos.valueAsNumber
    if (!(pos >= 0 && pos <= 100)) return fail('Skriv en position mellem 0 og 100 cm.', f.tabPos)
    error.hidden = true
    const kind = f.tabKind.value as TabKind
    stops = [...stops.filter((t) => !same(t.pos, pos)), { pos, kind }].sort((a, b) => a.pos - b.pos)
    drawStops()
    f.tabPos.value = ''
    f.tabPos.focus()
  }
  f.tabSet.addEventListener('click', setStop)
  // Enter in the position field sets the stop; it doesn't close the dialog.
  f.tabPos.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter') return
    e.preventDefault()
    setStop()
  })
  f.tabClear.addEventListener('click', () => {
    stops = []
    drawStops()
    f.tabPos.focus()
  })

  /** What changed since the dialog opened, or a message saying why not. */
  const collect = (v: ParaValues): ParaChange | string => {
    const num = (el: HTMLInputElement, what: string): number => {
      const n = el.value === '' ? 0 : el.valueAsNumber
      const [lo, hi] = [Number(el.min), Number(el.max)]
      if (Number.isFinite(n) && n >= lo && n <= hi) return n
      throw new Error(`${what}: skriv et tal mellem ${cm(lo)} og ${cm(hi)} cm.`)
    }
    const change: ParaChange = {}
    try {
      const left = num(f.left, 'Før tekst')
      const right = num(f.right, 'Efter tekst')
      const by = num(f.by, 'Første linje, med')
      const before = num(f.before, 'Før afsnit')
      const after = num(f.after, 'Efter afsnit')
      if (!same(left, v.left)) change.left = left
      if (!same(right, v.right)) change.right = right
      const first = f.special.value === 'none' ? 0 : f.special.value === 'first' ? by : -by
      if (!same(first, v.first)) change.first = first
      if (!same(before, v.before)) change.before = before
      if (!same(after, v.after)) change.after = after
    } catch (e) {
      return (e as Error).message
    }
    const line = lineSpec()
    if (line === undefined) return 'Linjeafstand: skriv et antal punkt mellem 1 og 1000.'
    if (line === null) change.line = null
    else if (line.kind !== v.line_kind || Math.abs(line.value - v.line_value) > 0.05)
      change.line = line
    if (f.pageBreak.checked !== v.page_break) change.page_break = f.pageBreak.checked
    if (f.keepNext.checked !== v.keep_next) change.keep_next = f.keepNext.checked
    if (f.keepTogether.checked !== v.keep_together) change.keep_together = f.keepTogether.checked
    const key = (t: Stop) => `${Math.round(t.pos * 1000) / 1000}|${t.kind}`
    if (stops.map(key).join() !== v.tabs.map(key).join()) change.tabs = stops
    return change
  }

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const ed = getEditing()
    if (!ed || !start) return dlg.close()
    const change = collect(start)
    if (typeof change === 'string') return fail(change)
    if (Object.keys(change).length === 0) return dlg.close()
    // `tabs` rides in the same change: one undo step for all of it.
    if (!ed.paragraph(change, 'Afsnit ændret', performance.now()))
      return fail('Afsnittet kunne ikke ændres.')
    dlg.close()
  })
  $('pf-cancel').addEventListener('click', () => dlg.close())
  dlg.querySelector('.dialog-x')?.addEventListener('click', () => dlg.close())

  dlg.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab') return
    const items = [...dlg.querySelectorAll<HTMLElement>(FOCUSABLE)]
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
  // Escape (the dialog's own "cancel") and every other way of closing it end up
  // here: back to the document.
  dlg.addEventListener('close', () => {
    const ed = getEditing()
    if (ed) ed.focus()
    else if (opener?.isConnected) opener.focus()
    else fallback()
    opener = null
    start = null
  })
  dlg.addEventListener('click', (e) => {
    if (e.target === dlg) dlg.close()
  })

  return {
    open() {
      const ed = getEditing()
      if (!ed || dlg.open) return
      const v = ed.paraValues()
      if (!v) return
      opener = scope.document.activeElement as HTMLElement | null
      start = v
      fill(v)
      dlg.showModal()
      f.left.focus()
    },
  }
}
