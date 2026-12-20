// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// "Personlig ordbog": a dialog listing the words the spell checker accepts,
// with a field to add one and a button to remove each. Built here rather
// than in index.html, when it is opened, and taken out of the page when it
// closes (its status line is a live region; the app has one the rest of the
// time). Uses `bindModal` for Tab trapping, backdrop close and focus restore.

import { bindModal, type Modal } from '../dialog'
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
  private el: HTMLDialogElement | null = null
  private modal: Modal | null = null
  private list!: HTMLUListElement
  private input!: HTMLInputElement
  private empty!: HTMLParagraphElement
  private status!: HTMLParagraphElement
  private onClose: (() => void) | null = null

  constructor(
    private readonly scope: Scope,
    private readonly host: DictionaryHost,
  ) {
    scope.onDispose(() => {
      this.el?.remove()
      this.el = null
      this.modal = null
    })
  }

  private build(): Modal {
    const doc = this.scope.document
    const el = doc.createElement('dialog')
    this.el = el
    this.list = doc.createElement('ul')
    this.input = doc.createElement('input')
    this.empty = doc.createElement('p')
    this.status = doc.createElement('p')

    el.className = 'keys dict'
    el.id = this.scope.id('dict-dialog')
    el.setAttribute('aria-labelledby', this.scope.id('dict-h'))
    const head = doc.createElement('div')
    head.className = 'keys-head'
    const h = doc.createElement('h2')
    h.id = this.scope.id('dict-h')
    h.textContent = 'Personal dictionary'
    const close = doc.createElement('button')
    close.type = 'button'
    close.className = 'dialog-x'
    close.setAttribute('aria-label', 'Close')
    close.title = 'Close (Esc)'
    close.innerHTML = X_ICON
    head.append(h, close)

    const note = doc.createElement('p')
    note.className = 'keys-note'
    note.textContent =
      'Words here will not be marked as spelling errors. Words are saved in this browser and apply to all documents.'

    const form = doc.createElement('form')
    form.className = 'dict-add'
    form.method = 'dialog'
    this.input.type = 'text'
    this.input.id = this.scope.id('dict-word')
    this.input.autocomplete = 'off'
    this.input.autocapitalize = 'off'
    this.input.spellcheck = false
    this.input.maxLength = 64
    const label = doc.createElement('label')
    label.htmlFor = this.scope.id('dict-word')
    label.textContent = 'New word'
    const add = doc.createElement('button')
    add.type = 'submit'
    add.textContent = 'Add'
    form.append(label, this.input, add)
    form.addEventListener('submit', (e) => {
      e.preventDefault()
      void this.add()
    })

    this.status.className = 'dict-status'
    this.status.setAttribute('role', 'status')
    this.empty.className = 'keys-note'
    this.empty.textContent = 'The dictionary is empty.'
    this.list.className = 'dict-list'
    this.list.setAttribute('aria-label', 'Words in dictionary')
    el.append(head, note, form, this.status, this.empty, this.list)
    this.scope.root.append(el)

    this.modal = bindModal({
      scope: this.scope,
      dialog: el,
      onClose: () => {
        el.remove()
        if (this.el === el) {
          this.el = null
          this.modal = null
        }
      },
      restoreFocus: () => {
        const f = this.onClose
        this.onClose = null
        f?.()
      },
    })
    return this.modal
  }

  get isOpen(): boolean {
    return !!this.el?.isConnected && this.el.open
  }

  /** Show the dialog; `onClose` runs when it has closed (to give focus back). */
  open(onClose?: () => void): void {
    if (this.isOpen) return
    const modal = this.build()
    this.onClose = onClose ?? null
    this.render()
    modal.open(() => this.input)
  }

  /** The words changed from outside (or here): draw the list again. */
  render(): void {
    if (!this.el?.isConnected) return
    const doc = this.scope.document
    const words = this.host.list()
    this.empty.hidden = words.length > 0
    this.list.hidden = words.length === 0
    this.list.replaceChildren(
      ...words.map((w) => {
        const li = doc.createElement('li')
        const span = doc.createElement('span')
        span.textContent = w
        const b = doc.createElement('button')
        b.type = 'button'
        b.textContent = 'Remove'
        b.setAttribute('aria-label', `Remove ${w}`)
        b.addEventListener('click', () => {
          void this.host.remove(w).then(() => {
            this.status.textContent = `${w} removed.`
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
        ? 'Enter a single word without spaces.'
        : 'Enter the word to add.'
      return
    }
    if (this.host.list().some((x) => x.toLowerCase() === w.toLowerCase())) {
      this.status.textContent = `${w} is already in the dictionary.`
    } else {
      await this.host.add(w)
      this.status.textContent = `${w} added.`
    }
    this.input.value = ''
    this.render()
    this.input.focus()
  }
}
