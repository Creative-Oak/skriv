// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Billedtekst" dialog (Indsæt › Billedtekst…): the label ("Figur",
// "Tabel", your own), where the caption goes and its text.

import { bindModal } from './dialog'
import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled)'

export interface CaptionDefaults {
  label: string
  above: boolean
}

export function captionDialog(
  scope: Scope,
  getEditing: () => Editing | null,
  fallback: () => void,
): { open(d: CaptionDefaults): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('cap-dialog')
  const form = $<HTMLFormElement>('cap-form')
  const label = $<HTMLInputElement>('cap-label')
  const text = $<HTMLInputElement>('cap-text')
  const above = $<HTMLInputElement>('cap-above')
  const below = $<HTMLInputElement>('cap-below')
  const hint = $('cap-hint')
  const HINT =
    'The word before the number: "Figure 1" or "Table 2". Each label is numbered separately.'

  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: FOCUSABLE,
    cancelId: 'cap-cancel',
    restoreFocus: (opener) => {
      const ed = getEditing()
      if (ed) ed.focus()
      else if (opener) opener.focus()
      else fallback()
    },
  })

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const name = label.value.trim().replace(/[\n\r:]/g, ' ')
    if (!name) {
      hint.textContent = 'Enter a label, for example Figure'
      label.setAttribute('aria-invalid', 'true')
      label.focus()
      return
    }
    const ed = getEditing()
    modal.close()
    ed?.addCaption(name, above.checked, text.value.trim(), performance.now())
  })
  label.addEventListener('input', () => {
    label.removeAttribute('aria-invalid')
    hint.textContent = HINT
  })

  return {
    open(d: CaptionDefaults) {
      if (modal.isOpen) return
      label.value = d.label === 'Figur' ? 'Figure' : d.label === 'Tabel' ? 'Table' : d.label
      text.value = ''
      above.checked = d.above
      below.checked = !d.above
      label.removeAttribute('aria-invalid')
      hint.textContent = HINT
      modal.open(() => text)
    },
  }
}
