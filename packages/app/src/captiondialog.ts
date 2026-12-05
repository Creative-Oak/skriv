// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Billedtekst" dialog (Indsæt › Billedtekst…): the label ("Figur",
// "Tabel", your own), where the caption goes and its text. A modal <dialog>:
// Enter applies, Escape cancels, focus goes back to the document.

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
  const HINT = 'Ordet før nummeret: "Figur 1" eller "Tabel 2". Hvert navn tæller for sig.'
  let opener: HTMLElement | null = null

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const name = label.value.trim().replace(/[\n\r:]/g, ' ')
    if (!name) {
      hint.textContent = 'Skriv et navn, for eksempel Figur'
      label.setAttribute('aria-invalid', 'true')
      label.focus()
      return
    }
    const ed = getEditing()
    dlg.close()
    ed?.addCaption(name, above.checked, text.value.trim(), performance.now())
  })
  label.addEventListener('input', () => {
    label.removeAttribute('aria-invalid')
    hint.textContent = HINT
  })
  $('cap-cancel').addEventListener('click', () => dlg.close())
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
    open(d: CaptionDefaults) {
      if (dlg.open) return
      opener = scope.document.activeElement as HTMLElement | null
      label.value = d.label
      text.value = ''
      above.checked = d.above
      below.checked = !d.above
      label.removeAttribute('aria-invalid')
      hint.textContent = HINT
      dlg.showModal()
      text.focus()
    },
  }
}
