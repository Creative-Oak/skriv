// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Link" dialog (Indsæt › Link…, Ctrl+K): the link's text and address,
// prefilled from the selection or from the link the caret is in. It adds,
// edits and removes ("Fjern link"). A modal <dialog>: the rest of the page is
// inert while it is open, Tab stays inside it, Escape closes it, and focus
// goes back to the document. What the address may be is the core's rule
// (`check_href`: http, https, mailto and #bookmark; `javascript:` and other
// schemes are refused); the dialog only says why in Danish.

import type { Announce } from './a11y'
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
  let opener: HTMLElement | null = null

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
    if (!ed || !start) return dlg.close()
    const typed = href.value.trim()
    if (!typed) return fail(WHY.empty, href)
    const check = ed.doc.checkLink(typed)
    if ('error' in check) return fail(WHY[check.error], href)
    const shown = start.several ? '' : text.value
    if (!shown.trim() && start.a[0] === start.b[0] && start.a[1] === start.b[1])
      return fail('Skriv den tekst, linket skal vise.', text)
    // Nothing changed: nothing to undo.
    if (start.link && check.href === start.href && (start.several || shown === start.text))
      return dlg.close()
    dlg.close()
    ed.setLink(start.a, start.b, shown, check.href, performance.now())
  })

  $('link-cancel').addEventListener('click', () => dlg.close())
  dlg.querySelector('[data-close]')?.addEventListener('click', () => dlg.close())
  remove.addEventListener('click', () => {
    const ed = getEditing()
    const t = start
    dlg.close()
    if (!ed || !t) return
    // The caret was in the link or the selection was part of one: take it off that range.
    ed.select(t.a, t.b)
    ed.removeLink(performance.now())
  })

  dlg.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab') return
    const items = [...dlg.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
      (x) => !x.closest('[hidden]'),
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
    start = null
  })
  dlg.addEventListener('click', (e) => {
    if (e.target === dlg) dlg.close()
  })

  return {
    open() {
      const ed = getEditing()
      if (!ed || dlg.open) return
      if (!ed.canEditHere()) {
        announce('Her kan der ikke indsættes et link')
        return
      }
      opener = scope.document.activeElement as HTMLElement | null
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
      dlg.showModal()
      // Text first where there is none to prefill from the selection; else the address.
      ;(start.text && !start.several ? href : text.disabled ? href : text).focus()
      if (scope.document.activeElement === href) href.select()
    },
  }
}
