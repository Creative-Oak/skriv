// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Henvisning" dialog (Indsæt › Henvisning…): everything a reference can
// point at, in groups (Figurer, Tabeller, Overskrifter, Fodnoter), each with
// the number and text it has now, a search box over them, and the form the
// reference shows.

import type { XrefFormat, XrefTarget } from './core-types'
import { bindModal } from './dialog'
import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), select:not(:disabled)'

const GROUPS: [XrefTarget['group'], string][] = [
  ['figures', 'Figures'],
  ['tables', 'Tables'],
  ['headings', 'Headings'],
  ['notes', 'Footnotes'],
]

interface RefForm {
  id: string
  label: string
  format: XrefFormat
  word?: boolean
}

function formsFor(t: XrefTarget): RefForm[] {
  const page: RefForm[] = [
    { id: 'page-word', label: 'Page number with "page" (page 4)', format: 'page', word: true },
    { id: 'page', label: 'Page number only (4)', format: 'page' },
    { id: 'direction', label: 'Above or below', format: 'direction' },
  ]
  if (t.group === 'figures' || t.group === 'tables')
    return [
      { id: 'label', label: `Label and number (${t.label})`, format: 'category-and-value' },
      { id: 'number', label: `Number only (${t.number})`, format: 'value' },
      { id: 'text', label: 'Full caption', format: 'text' },
      ...page,
    ]
  if (t.group === 'headings')
    return [
      { id: 'text', label: 'Heading text', format: 'text' },
      { id: 'number', label: 'Heading number', format: 'number' },
      ...page,
    ]
  return [{ id: 'number', label: `Note number (${t.number})`, format: 'value' }, ...page]
}

function targetLine(t: XrefTarget): string {
  if (t.group === 'figures' || t.group === 'tables')
    return t.text ? `${t.label}: ${t.text}` : t.label
  if (t.group === 'headings') return t.number ? `${t.number} ${t.text}` : t.text
  return t.text ? `${t.number}. ${t.text}` : t.number
}

export function refDialog(
  scope: Scope,
  getEditing: () => Editing | null,
  fallback: () => void,
): { open(): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('ref-dialog')
  const form = $<HTMLFormElement>('ref-form')
  const search = $<HTMLInputElement>('ref-search')
  const list = $('ref-list')
  const format = $<HTMLSelectElement>('ref-format')
  const ok = $<HTMLButtonElement>('ref-ok')
  const hint = $('ref-hint')
  let targets: XrefTarget[] = []
  const HINT = 'Figures, tables, headings, and footnotes as currently numbered.'

  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: FOCUSABLE,
    cancelId: 'ref-cancel',
    restoreFocus: (opener) => {
      const ed = getEditing()
      if (ed) ed.focus()
      else if (opener) opener.focus()
      else fallback()
    },
  })

  const chosen = (): XrefTarget | undefined => {
    const r = list.querySelector<HTMLInputElement>('input[name="ref-target"]:checked')
    return targets.find((t) => t.key === r?.value)
  }

  function fillForms(): void {
    const t = chosen()
    const forms = t ? formsFor(t) : []
    format.replaceChildren(
      ...forms.map((f) => {
        const o = scope.document.createElement('option')
        o.value = f.id
        o.textContent = f.label
        return o
      }),
    )
    format.disabled = forms.length === 0
    ok.disabled = !t
  }

  function fillList(): void {
    const q = search.value.trim().toLowerCase()
    const before = chosen()?.key
    const shown = targets.filter(
      (t) => !q || `${targetLine(t)} ${t.label}`.toLowerCase().includes(q),
    )
    const frag: HTMLElement[] = []
    for (const [g, title] of GROUPS) {
      const these = shown.filter((t) => t.group === g)
      if (these.length === 0) continue
      const fs = scope.document.createElement('fieldset')
      const lg = scope.document.createElement('legend')
      lg.textContent = title
      fs.append(lg)
      for (const t of these) {
        const label = scope.document.createElement('label')
        const input = scope.document.createElement('input')
        input.type = 'radio'
        input.name = 'ref-target'
        input.value = t.key
        label.append(input, scope.document.createTextNode(targetLine(t)))
        fs.append(label)
      }
      frag.push(fs)
    }
    if (frag.length === 0) {
      const p = scope.document.createElement('p')
      p.className = 'field-hint'
      p.textContent =
        targets.length === 0
          ? 'The document has no figures, tables, headings, or footnotes to reference.'
          : 'Nothing matches the search.'
      frag.push(p)
    }
    list.replaceChildren(...frag)
    const pick =
      list.querySelector<HTMLInputElement>(`input[value="${CSS.escape(before ?? '')}"]`) ??
      list.querySelector<HTMLInputElement>('input[name="ref-target"]')
    if (pick) pick.checked = true
    hint.textContent =
      shown.length === targets.length ? HINT : `${shown.length} of ${targets.length}`
    fillForms()
  }

  search.addEventListener('input', fillList)
  list.addEventListener('change', fillForms)
  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const t = chosen()
    const f = t && formsFor(t).find((x) => x.id === format.value)
    const ed = getEditing()
    if (!t || !f) return
    modal.close()
    ed?.insertReference(t.key, f.format, !!f.word, performance.now())
  })

  return {
    open() {
      const ed = getEditing()
      if (!ed || modal.isOpen || !ed.canEditHere()) return
      targets = ed.doc.xrefTargets()
      search.value = ''
      fillList()
      modal.open(() => search)
    },
  }
}
