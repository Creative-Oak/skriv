// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Dato og klokkeslæt" dialog (Indsæt › Dato og klokkeslæt…): the Danish
// formats, each shown as it reads now, and whether the field updates itself
// ("Opdater automatisk": a date or time field that shows the clock whenever
// the document is shown or printed) or is the text as it reads now. A modal
// <dialog>; the choice is a radio group, so the arrows move between formats.

import type { Editing } from './editing'
import { pref, setPref } from './prefs'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled)'

export function dateDialog(
  scope: Scope,
  getEditing: () => Editing | null,
  fallback: () => void,
): { open(): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('date-dialog')
  const form = $<HTMLFormElement>('date-form')
  const list = $('date-formats')
  const auto = $<HTMLInputElement>('date-auto')
  let opener: HTMLElement | null = null

  /** The last format chosen, kept for the next time the dialog opens. */
  const KEY = 'dateFormat'

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const ed = getEditing()
    const chosen = form.querySelector<HTMLInputElement>('input[name="date-format"]:checked')
    dlg.close()
    if (!ed || !chosen) return
    try {
      setPref(KEY, chosen.value)
    } catch {
      // Not remembered: no harm.
    }
    ed.dateTime(chosen.value, auto.checked, performance.now())
  })
  $('date-cancel').addEventListener('click', () => dlg.close())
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
      if (!ed || dlg.open) return
      if (!ed.canEditHere()) return
      opener = scope.document.activeElement as HTMLElement | null
      const formats = ed.doc.dateFormats()
      let saved: string | null = null
      try {
        saved = pref(KEY)
      } catch {
        // No storage: the first format.
      }
      const chosen = formats.some((f) => f.id === saved) ? saved : formats[0]?.id
      const group = (kind: 'date' | 'time', title: string) => {
        // A group, not a <fieldset>: WebKit lays a fieldset with a legend out 16px too
        // tall until focus moves, which slid the radios from under a click.
        const fs = scope.document.createElement('div')
        fs.className = 'group'
        fs.setAttribute('role', 'group')
        const lg = scope.document.createElement('div')
        lg.className = 'legend'
        lg.id = `date-group-${kind}`
        lg.textContent = title
        fs.setAttribute('aria-labelledby', lg.id)
        fs.append(lg)
        for (const f of formats.filter((x) => x.kind === kind)) {
          const label = scope.document.createElement('label')
          const input = scope.document.createElement('input')
          input.type = 'radio'
          input.name = 'date-format'
          input.value = f.id
          input.checked = f.id === chosen
          label.append(input, scope.document.createTextNode(f.sample))
          fs.append(label)
        }
        return fs
      }
      list.replaceChildren(group('date', 'Dato'), group('time', 'Klokkeslæt'))
      auto.checked = true
      dlg.showModal()
      list.querySelector<HTMLInputElement>('input:checked')?.focus()
    },
  }
}
