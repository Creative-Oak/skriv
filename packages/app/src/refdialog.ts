// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Henvisning" dialog (Indsæt › Henvisning…): everything a reference can
// point at, in groups (Figurer, Tabeller, Overskrifter, Fodnoter), each with
// the number and text it has now, a search box over them, and the form the
// reference shows ("Figur 3", "3", "side 4", ovenfor/nedenfor, the heading's
// text). A modal <dialog>; the targets are a radio group, so the arrows move
// between them. Nothing here is built from document text except as text.

import type { XrefFormat, XrefTarget } from './core'
import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), select:not(:disabled)'

export const GROUPS: [XrefTarget['group'], string][] = [
  ['figures', 'Figurer'],
  ['tables', 'Tabeller'],
  ['headings', 'Overskrifter'],
  ['notes', 'Fodnoter'],
]

/** A form a reference can take: the value the core knows, whether "side " goes before a page number. */
export interface RefForm {
  id: string
  label: string
  format: XrefFormat
  word?: boolean
}

/** The forms a target of this group offers, as they would read. */
export function formsFor(t: XrefTarget): RefForm[] {
  const page: RefForm[] = [
    { id: 'page-word', label: 'Sidetal med "side" (side 4)', format: 'page', word: true },
    { id: 'page', label: 'Kun sidetal (4)', format: 'page' },
    { id: 'direction', label: 'Ovenfor eller nedenfor', format: 'direction' },
  ]
  if (t.group === 'figures' || t.group === 'tables')
    return [
      { id: 'label', label: `Navn og nummer (${t.label})`, format: 'category-and-value' },
      { id: 'number', label: `Kun nummer (${t.number})`, format: 'value' },
      { id: 'text', label: 'Hele billedteksten', format: 'text' },
      ...page,
    ]
  if (t.group === 'headings')
    return [
      { id: 'text', label: 'Overskriftens tekst', format: 'text' },
      { id: 'number', label: 'Overskriftens nummer', format: 'number' },
      ...page,
    ]
  return [{ id: 'number', label: `Notens nummer (${t.number})`, format: 'value' }, ...page]
}

/** How a target reads in the list: its number, then its text. */
export function targetLine(t: XrefTarget): string {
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
  let opener: HTMLElement | null = null
  const HINT = 'Figurer, tabeller, overskrifter og fodnoter, som de er nummereret nu.'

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
          ? 'Dokumentet har ingen figurer, tabeller, overskrifter eller fodnoter at henvise til.'
          : 'Intet passer til søgningen.'
      frag.push(p)
    }
    list.replaceChildren(...frag)
    const pick =
      list.querySelector<HTMLInputElement>(`input[value="${CSS.escape(before ?? '')}"]`) ??
      list.querySelector<HTMLInputElement>('input[name="ref-target"]')
    if (pick) pick.checked = true
    hint.textContent =
      shown.length === targets.length ? HINT : `${shown.length} af ${targets.length}`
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
    dlg.close()
    ed?.insertReference(t.key, f.format, !!f.word, performance.now())
  })
  $('ref-cancel').addEventListener('click', () => dlg.close())
  dlg.querySelector('[data-close]')?.addEventListener('click', () => dlg.close())
  dlg.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab') return
    const items = [...dlg.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
      (x) => !(x instanceof HTMLInputElement && x.type === 'radio' && !x.checked),
    )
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
      if (!ed || dlg.open || !ed.canEditHere()) return
      opener = scope.document.activeElement as HTMLElement | null
      targets = ed.doc.xrefTargets()
      search.value = ''
      fillList()
      dlg.showModal()
      search.focus()
    },
  }
}
