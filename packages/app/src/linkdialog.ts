// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Link" dialog (Indsæt › Link…, Ctrl+K): the link's text and address,
// prefilled from the selection or from the link the caret is in.

import type { Announce } from './a11y'
import { bindModal } from './dialog'
import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled)'

const WHY = {
  empty: 'Skriv en adresse.',
  space: 'Adressen må ikke indeholde mellemrum eller skjulte tegn.',
  scheme:
    'Kun adresser, der begynder med http, https eller mailto, kan bruges, eller et bogmærke (#navn).',
} as const

export function linkDialog(
  scope: Scope,
  announce: Announce,
  getEditing: () => Editing | null,
  fallback: () => void,
): { open(): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('link-dialog')
  const form = $<HTMLFormElement>('link-form')
  const error = $('link-error')
  const text = $<HTMLInputElement>('link-text')
  const href = $<HTMLInputElement>('link-href')
  const remove = $<HTMLButtonElement>('link-remove')
  const title = $('link-h')
  const hint = $('link-text-hint')
  let start: ReturnType<Editing['linkTarget']> | null = null

  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: FOCUSABLE,
    cancelId: 'link-cancel',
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

  const fail = (msg: string, field: HTMLElement) => {
    error.textContent = msg
    error.hidden = false
    href.setAttribute('aria-invalid', field === href ? 'true' : 'false')
    text.setAttribute('aria-invalid', field === text ? 'true' : 'false')
    announce(msg)
    field.focus()
  }

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const ed = getEditing()
    if (!ed || !start) return modal.close()
    const typed = href.value.trim()
    if (!typed) return fail(WHY.empty, href)
    const check = ed.doc.checkLink(typed)
    if ('error' in check) return fail(WHY[check.error], href)
    const shown = start.several ? '' : text.value
    if (!shown.trim() && start.a[0] === start.b[0] && start.a[1] === start.b[1])
      return fail('Skriv den tekst, linket skal vise.', text)
    if (start.link && check.href === start.href && (start.several || shown === start.text))
      return modal.close()
    const target = start
    modal.close()
    ed.setLink(target.a, target.b, shown, check.href, performance.now())
  })

  remove.addEventListener('click', () => {
    const ed = getEditing()
    const t = start
    modal.close()
    if (!ed || !t) return
    ed.select(t.a, t.b)
    ed.removeLink(performance.now())
  })

  return {
    open() {
      const ed = getEditing()
      if (!ed || modal.isOpen) return
      if (!ed.canEditHere()) {
        announce('Her kan der ikke indsættes et link')
        return
      }
      start = ed.linkTarget()
      error.hidden = true
      error.textContent = ''
      text.removeAttribute('aria-invalid')
      href.removeAttribute('aria-invalid')
      text.value = start.text
      text.disabled = start.several
      hint.hidden = !start.several
      href.value = start.href
      remove.hidden = !start.link
      title.textContent = start.link ? 'Rediger link' : 'Indsæt link'
      const first = start.text && !start.several ? href : text.disabled ? href : text
      modal.open(() => first)
      if (scope.document.activeElement === href) href.select()
    },
  }
}
