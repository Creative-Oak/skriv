// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// "Personlig ordbog": a dialog listing the words the spell checker accepts,
// with a field to add one and a button to remove each. Built here rather
// than in index.html, when it is opened, and taken out of the page when it
// closes (its status line is a live region; the app has one the rest of the
// time). It looks like the keyboard-shortcuts dialog.

import type { Scope } from '../scope'
import { cleanWord } from './personal'

/** Birk's lucide `x`, the same markup as the dialogs in index.html. */
const X_ICON =
  '<svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6L6 18M6 6l12 12"></path></svg>'

export interface DictionaryHost {
  list(): readonly string[]
  add(word: string): Promise<void>
  remove(word: string): Promise<void>
}

export class DictionaryDialog {
  private el = document.createElement('dialog')
  private list = document.createElement('ul')
  private input = document.createElement('input')
  private empty = document.createElement('p')
  private status = document.createElement('p')
  private onClose: (() => void) | null = null

  constructor(
    private readonly scope: Scope,
    private readonly host: DictionaryHost,
  ) {
    scope.onDispose(() => this.el.remove())
  }

  private build(): void {
    this.el = document.createElement('dialog')
    this.list = document.createElement('ul')
    this.input = document.createElement('input')
    this.empty = document.createElement('p')
    this.status = document.createElement('p')
    const el = this.el
    el.className = 'keys dict'
    el.id = this.scope.id('dict-dialog')
    el.setAttribute('aria-labelledby', this.scope.id('dict-h'))
    const head = document.createElement('div')
    head.className = 'keys-head'
    const h = document.createElement('h2')
    h.id = this.scope.id('dict-h')
    h.textContent = 'Personlig ordbog'
    const close = document.createElement('button')
    close.type = 'button'
    close.className = 'dialog-x'
    close.setAttribute('aria-label', 'Luk')
    close.title = 'Luk (Esc)'
    close.innerHTML = X_ICON
    close.addEventListener('click', () => {
      el.close()
      this.finish(el)
    })
    head.append(h, close)

    const note = document.createElement('p')
    note.className = 'keys-note'
    note.textContent =
      'Ord her bliver ikke markeret som stavefejl. Ordene gemmes i denne browser og gælder alle dokumenter.'

    const form = document.createElement('form')
    form.className = 'dict-add'
    form.method = 'dialog'
    this.input.type = 'text'
    this.input.id = this.scope.id('dict-word')
    this.input.autocomplete = 'off'
    this.input.autocapitalize = 'off'
    this.input.spellcheck = false
    this.input.maxLength = 64
    const label = document.createElement('label')
    label.htmlFor = this.scope.id('dict-word')
    label.textContent = 'Nyt ord'
    const add = document.createElement('button')
    add.type = 'submit'
    add.textContent = 'Tilføj'
    form.append(label, this.input, add)
    form.addEventListener('submit', (e) => {
      e.preventDefault()
      void this.add()
    })

    this.status.className = 'dict-status'
    this.status.setAttribute('role', 'status')
    this.empty.className = 'keys-note'
    this.empty.textContent = 'Ordbogen er tom.'
    this.list.className = 'dict-list'
    this.list.setAttribute('aria-label', 'Ord i ordbogen')
    el.append(head, note, form, this.status, this.empty, this.list)
    // Escape closes it too.
    el.addEventListener('close', () => this.finish(el))
    this.scope.root.append(el)
  }

  /** The dialog closed: take it out of the page and give focus back (once). */
  private finish(el: HTMLDialogElement): void {
    el.remove()
    const f = this.onClose
    this.onClose = null
    f?.()
  }

  get isOpen(): boolean {
    return this.el.isConnected && this.el.open
  }

  /** Show the dialog; `onClose` runs when it has closed (to give focus back). */
  open(onClose?: () => void): void {
    if (this.isOpen) return
    this.build()
    this.onClose = onClose ?? null
    this.render()
    this.el.showModal()
    this.input.focus()
  }

  /** The words changed from outside (or here): draw the list again. */
  render(): void {
    if (!this.el.isConnected) return
    const words = this.host.list()
    this.empty.hidden = words.length > 0
    this.list.hidden = words.length === 0
    this.list.replaceChildren(
      ...words.map((w) => {
        const li = document.createElement('li')
        const span = document.createElement('span')
        span.textContent = w
        const b = document.createElement('button')
        b.type = 'button'
        b.textContent = 'Fjern'
        b.setAttribute('aria-label', `Fjern ${w}`)
        b.addEventListener('click', () => {
          void this.host.remove(w).then(() => {
            this.status.textContent = `${w} er fjernet.`
            this.render()
            this.input.focus()
          })
        })
        li.append(span, b)
        return li
      }),
    )
  }

  private async add(): Promise<void> {
    const w = cleanWord(this.input.value)
    if (!w) {
      this.status.textContent = this.input.value.trim()
        ? 'Skriv ét ord uden mellemrum.'
        : 'Skriv det ord, der skal tilføjes.'
      return
    }
    if (this.host.list().some((x) => x.toLowerCase() === w.toLowerCase())) {
      this.status.textContent = `${w} er allerede i ordbogen.`
    } else {
      await this.host.add(w)
      this.status.textContent = `${w} er tilføjet.`
    }
    this.input.value = ''
    this.render()
    this.input.focus()
  }
}
