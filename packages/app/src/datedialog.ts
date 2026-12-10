// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Dato og klokkeslæt" dialog (Indsæt › Dato og klokkeslæt…): the Danish
// formats, each shown as it reads now, and whether the field updates itself.

import { bindModal } from './dialog'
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
  const KEY = 'dateFormat'

  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: FOCUSABLE,
    cancelId: 'date-cancel',
    restoreFocus: (opener) => {
      const ed = getEditing()
      if (ed) ed.focus()
      else if (opener) opener.focus()
      else fallback()
    },
  })

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const ed = getEditing()
    const chosen = form.querySelector<HTMLInputElement>('input[name="date-format"]:checked')
    modal.close()
    if (!ed || !chosen) return
    setPref(KEY, chosen.value, scope)
    ed.dateTime(chosen.value, auto.checked, performance.now())
  })

  return {
    open() {
      const ed = getEditing()
      if (!ed || modal.isOpen || !ed.canEditHere()) return
      const formats = ed.doc.dateFormats()
      const saved = pref(KEY, scope)
      const chosen = formats.some((f) => f.id === saved) ? saved : formats[0]?.id
      const group = (kind: 'date' | 'time', title: string) => {
        // A group, not a <fieldset>: WebKit lays a fieldset with a legend out 16px too
        // tall until focus moves, which slid the radios from under a click.
        const fs = scope.document.createElement('div')
        fs.className = 'group'
        fs.setAttribute('role', 'group')
        const lg = scope.document.createElement('div')
        lg.className = 'legend'
        lg.id = scope.id(`date-group-${kind}`)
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
      modal.open(() => list.querySelector<HTMLInputElement>('input:checked'))
    },
  }
}
