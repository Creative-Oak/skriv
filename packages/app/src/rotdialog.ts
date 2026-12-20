// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Rotation" dialog (Billede › Rotation…): a free angle in degrees,
// clockwise, for the selected picture.

import { bindModal } from './dialog'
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
  const HINT = 'Degrees clockwise. 90 is a quarter turn right, -90 to the left.'

  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: FOCUSABLE,
    cancelId: 'rot-cancel',
    restoreFocus: (opener) => {
      const ed = getEditing()
      if (ed) ed.focus()
      else if (opener) opener.focus()
      else fallback()
    },
  })

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const v = Number(angle.value)
    if (angle.value.trim() === '' || !Number.isFinite(v) || v < -360 || v > 360) {
      hint.textContent = 'Enter an angle between -360 and 360 degrees.'
      angle.setAttribute('aria-invalid', 'true')
      angle.focus()
      return
    }
    const ed = getEditing()
    modal.close()
    ed?.rotatePictureTo(((v % 360) + 360) % 360)
  })
  angle.addEventListener('input', () => {
    angle.removeAttribute('aria-invalid')
    hint.textContent = HINT
  })

  return {
    open(deg: number) {
      if (modal.isOpen) return
      angle.value = String(Math.round(deg * 100) / 100)
      angle.removeAttribute('aria-invalid')
      hint.textContent = HINT
      modal.open(() => angle)
      angle.select()
    },
  }
}
