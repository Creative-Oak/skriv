// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Afsnit" dialog: indents, space before and after, line spacing, page
// breaking and tab stops of the selected paragraphs.

import type { Announce } from './a11y'
import type { LineSpec, ParaChange, ParaValues, TabKind } from './core-types'
import { bindModal, formatCm } from './dialog'
import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), select:not(:disabled)'

const KIND_NAMES: Record<TabKind, string> = {
  left: 'left',
  center: 'center',
  right: 'right',
  decimal: 'decimal',
}

const PRESETS = ['100', '115', '150', '200']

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

  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: FOCUSABLE,
    cancelId: 'pf-cancel',
    onClose: () => {
      start = null
    },
    restoreFocus: (opener) => {
      const ed = getEditing()
      if (ed) ed.focus()
      else if (opener) opener.focus()
      else fallback()
    },
  })

  const fail = (msg: string, field?: HTMLElement) => {
    error.textContent = msg
    error.hidden = false
    announce(msg)
    field?.focus()
  }

  const drawStops = () => {
    const doc = scope.document
    f.tabs.replaceChildren(
      ...stops.map((t) => {
        const li = doc.createElement('li')
        const label = `${formatCm(t.pos)} cm, ${KIND_NAMES[t.kind]}`
        const rm = doc.createElement('button')
        rm.type = 'button'
        rm.textContent = 'Remove'
        rm.setAttribute('aria-label', `Remove tab stop at ${label}`)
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
    for (const o of f.line.querySelectorAll('option[data-extra]')) o.remove()
    if (v.line_kind === 'percent') {
      const val = `${v.line_value}`
      if (!PRESETS.includes(val)) {
        const o = scope.document.createElement('option')
        o.value = val
        o.dataset.extra = ''
        o.textContent = `${formatCm(v.line_value)}%`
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
    if (!(pos >= 0 && pos <= 100)) return fail('Enter a position between 0 and 100 cm.', f.tabPos)
    error.hidden = true
    const kind = f.tabKind.value as TabKind
    stops = [...stops.filter((t) => !same(t.pos, pos)), { pos, kind }].sort((a, b) => a.pos - b.pos)
    drawStops()
    f.tabPos.value = ''
    f.tabPos.focus()
  }
  f.tabSet.addEventListener('click', setStop)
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

  const collect = (v: ParaValues): ParaChange | string => {
    const num = (el: HTMLInputElement, what: string): number => {
      const n = el.value === '' ? 0 : el.valueAsNumber
      const [lo, hi] = [Number(el.min), Number(el.max)]
      if (Number.isFinite(n) && n >= lo && n <= hi) return n
      throw new Error(`${what}: enter a number between ${formatCm(lo)} and ${formatCm(hi)} cm.`)
    }
    const change: ParaChange = {}
    try {
      const left = num(f.left, 'Before text')
      const right = num(f.right, 'After text')
      const by = num(f.by, 'First line, by')
      const before = num(f.before, 'Before paragraph')
      const after = num(f.after, 'After paragraph')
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
    if (line === undefined) return 'Line spacing: enter a number of points between 1 and 1000.'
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
    if (!ed || !start) return modal.close()
    const change = collect(start)
    if (typeof change === 'string') return fail(change)
    if (Object.keys(change).length === 0) return modal.close()
    if (!ed.paragraph(change, 'Paragraph changed', performance.now()))
      return fail('Paragraph could not be changed.')
    modal.close()
  })

  return {
    open() {
      const ed = getEditing()
      if (!ed || modal.isOpen) return
      const v = ed.paraValues()
      if (!v) return
      start = v
      fill(v)
      modal.open(() => f.left)
    },
  }
}
