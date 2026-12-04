// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Rotation" dialog (Billede › Rotation…): a free angle in degrees,
// clockwise, for the selected picture. A modal <dialog>: Enter applies,
// Escape cancels, focus goes back to the document.

import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled)'

export function rotationDialog(
  scope: Scope,
  getEditing: () => Editing | null,
  fallback: () => void,
): { open(deg: number): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('rot-dialog')
  const form = $<HTMLFormElement>('rot-form')
  const angle = $<HTMLInputElement>('rot-angle')
  const hint = $('rot-hint')
  let opener: HTMLElement | null = null

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const v = Number(angle.value)
    if (angle.value.trim() === '' || !Number.isFinite(v) || v < -360 || v > 360) {
      hint.textContent = 'Skriv en vinkel mellem -360 og 360 grader'
      angle.setAttribute('aria-invalid', 'true')
      angle.focus()
      return
    }
    const ed = getEditing()
    dlg.close()
    ed?.rotatePictureTo(((v % 360) + 360) % 360)
  })
  angle.addEventListener('input', () => {
    angle.removeAttribute('aria-invalid')
    hint.textContent = 'Grader med uret. 90 er en kvart omgang til højre, -90 til venstre'
  })
  $('rot-cancel').addEventListener('click', () => dlg.close())
  dlg.querySelector('[data-close]')?.addEventListener('click', () => dlg.close())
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
    open(deg: number) {
      if (dlg.open) return
      opener = scope.document.activeElement as HTMLElement | null
      angle.value = String(Math.round(deg * 100) / 100)
      angle.removeAttribute('aria-invalid')
      hint.textContent = 'Grader med uret. 90 er en kvart omgang til højre, -90 til venstre'
      dlg.showModal()
      angle.focus()
      angle.select()
    },
  }
}
