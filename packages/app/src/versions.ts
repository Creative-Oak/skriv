// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// "Versioner" (Filer › Versionshistorik…): the versions the sync service
// has saved, newest first (when, and who edited since the one before), and
// restoring one. Uses scoped IDs, Safari Tab trapping, backdrop click close,
// and a request sequence guard against stale `list()`/`restore()` responses.

import './collab.css'
import type { EditorContext } from './collab-api'
import { bindModal, type Modal, trapTab } from './dialog'

export interface VersionInfo {
  id: string
  /** ISO time. */
  at: string
  by: string[]
}

export interface VersionsApi {
  list(): Promise<VersionInfo[]>
  restore(id: string): Promise<void>
  /** Restoring is for someone who may write, while connected. */
  canRestore(): boolean
  online(): boolean
}

const when = new Intl.DateTimeFormat('en', { dateStyle: 'long', timeStyle: 'short' })
const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), [tabindex]:not([tabindex="-1"])'
const X_ICON =
  '<svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6L6 18M6 6l12 12"></path></svg>'

export class Versions {
  private dialog: HTMLDialogElement | null = null
  private modal: Modal | null = null
  private opener: Element | null = null
  private reqSeq = 0

  constructor(
    private readonly ctx: EditorContext,
    private readonly api: VersionsApi,
  ) {}

  private get ownerDoc(): Document {
    return this.ctx.scope?.document ?? this.ctx.root?.ownerDocument ?? document
  }

  private id(name: string): string {
    return this.ctx.scope ? this.ctx.scope.id(name) : name
  }

  private el<K extends keyof HTMLElementTagNameMap>(
    tag: K,
    props: Partial<HTMLElementTagNameMap[K]> = {},
    ...kids: (Node | string)[]
  ): HTMLElementTagNameMap[K] {
    const e = Object.assign(this.ownerDoc.createElement(tag), props)
    e.append(...kids)
    return e
  }

  open(): void {
    if (this.dialog?.open) return
    const d = this.el('dialog', { className: 'keys versions' })
    d.setAttribute('aria-labelledby', this.id('versions-title'))
    this.dialog = d
    ;(this.ctx.root ?? this.ownerDoc.body).append(d)

    if (this.ctx.scope) {
      this.modal = bindModal({
        scope: this.ctx.scope,
        dialog: d,
        focusable: FOCUSABLE,
        onClose: () => {
          this.reqSeq++
          d.remove()
          if (this.dialog === d) {
            this.dialog = null
            this.modal = null
          }
        },
        restoreFocus: (opener) => {
          if (opener) opener.focus()
          else this.ctx.root?.focus?.()
        },
      })
      this.modal.open()
    } else {
      this.opener = this.ownerDoc.activeElement
      d.addEventListener('keydown', (e) => {
        if (e.key !== 'Tab') return
        trapTab(e, d, [...d.querySelectorAll<HTMLElement>(FOCUSABLE)])
      })
      d.addEventListener('click', (e) => {
        if (e.target === d) d.close()
      })
      d.addEventListener('close', () => {
        this.reqSeq++
        d.remove()
        if (this.dialog === d) this.dialog = null
        if (this.opener instanceof HTMLElement && this.opener.isConnected) this.opener.focus()
        else this.ctx.root?.focus?.()
        this.opener = null
      })
      d.showModal()
    }
    void this.list()
  }

  destroy(): void {
    this.reqSeq++
    this.dialog?.close()
    this.dialog?.remove()
    this.dialog = null
    this.modal = null
  }

  private close(): void {
    this.dialog?.close()
  }

  private frame(...body: Node[]): HTMLElement {
    const closeBtn = this.el('button', {
      type: 'button',
      className: 'dialog-x',
      title: 'Close (Esc)',
    })
    closeBtn.setAttribute('aria-label', 'Close')
    closeBtn.innerHTML = X_ICON
    closeBtn.addEventListener('click', () => this.close())
    const head = this.el(
      'div',
      { className: 'keys-head' },
      this.el('h2', { id: this.id('versions-title'), textContent: 'Version history' }),
      closeBtn,
    )
    return this.el('div', { className: 'versions-body' }, head, ...body)
  }

  private show(...body: Node[]): void {
    this.dialog?.replaceChildren(this.frame(...body))
  }

  private async list(): Promise<void> {
    const seq = ++this.reqSeq
    this.show(
      this.el('p', { className: 'keys-note', role: 'status', textContent: 'Loading versions…' }),
    )
    this.dialog?.querySelector<HTMLElement>('.dialog-x')?.focus()
    let versions: VersionInfo[]
    try {
      versions = await this.api.list()
    } catch {
      if (seq !== this.reqSeq || !this.dialog?.open) return
      this.show(
        this.el('p', {
          className: 'para-error',
          role: 'status',
          textContent: this.api.online()
            ? 'Could not load versions.'
            : 'Versions can only be viewed while connected.',
        }),
      )
      this.dialog?.querySelector<HTMLElement>('.dialog-x')?.focus()
      return
    }
    if (seq !== this.reqSeq || !this.dialog?.open) return
    const can = this.api.canRestore()
    const items = versions.map((v) => {
      const t = new Date(v.at)
      const label = Number.isNaN(t.getTime()) ? v.at : when.format(t)
      const b = this.el('button', {
        type: 'button',
        textContent: 'Restore',
        disabled: !can,
      })
      b.setAttribute('aria-label', `Restore version from ${label}`)
      b.addEventListener('click', () => this.confirm(v, label))
      return this.el(
        'li',
        {},
        this.el(
          'span',
          {},
          this.el('time', { dateTime: v.at, textContent: label }),
          this.el('span', {
            className: 'who',
            textContent: v.by.length ? v.by.join(', ') : 'unknown',
          }),
        ),
        b,
      )
    })
    const listTitleId = this.id('versions-list-title')
    const list = this.el('ul', {}, ...items)
    list.setAttribute('aria-labelledby', listTitleId)
    const note = !can
      ? this.el('p', {
          className: 'keys-note',
          role: 'status',
          textContent: this.api.online()
            ? 'You have read-only access to this document, so versions cannot be restored.'
            : 'Versions can only be restored while connected.',
        })
      : null
    this.show(
      ...(note ? [note] : []),
      ...(versions.length
        ? [
            this.el('h3', {
              id: listTitleId,
              className: 'versions-heading',
              textContent: 'Saved versions',
            }),
            list,
          ]
        : [
            this.el('p', {
              className: 'keys-note',
              textContent: 'No versions have been saved yet.',
            }),
          ]),
    )
    ;(
      this.dialog?.querySelector('ul button:not(:disabled), .dialog-x') as HTMLElement | null
    )?.focus()
  }

  private confirm(v: VersionInfo, label: string): void {
    this.reqSeq++
    const no = this.el('button', { type: 'button', textContent: 'Cancel' })
    const yes = this.el('button', { type: 'button', className: 'primary', textContent: 'Restore' })
    no.addEventListener('click', () => void this.list())
    yes.addEventListener('click', () => void this.restore(v, label))
    this.show(
      this.el('p', {
        className: 'keys-note',
        textContent: `Restore the version from ${label}? The document will be reverted to how it looked then for everyone working in it. Later work will be saved as a version so you can recover it.`,
      }),
      this.el('div', { className: 'confirm' }, no, yes),
    )
    no.focus()
  }

  private async restore(v: VersionInfo, label: string): Promise<void> {
    const seq = ++this.reqSeq
    this.show(this.el('p', { className: 'keys-note', role: 'status', textContent: 'Restoring…' }))
    try {
      await this.api.restore(v.id)
    } catch {
      if (seq !== this.reqSeq || !this.dialog?.open) return
      this.show(
        this.el('p', {
          className: 'para-error',
          role: 'status',
          textContent: 'Could not restore version.',
        }),
      )
      this.dialog?.querySelector<HTMLElement>('.dialog-x')?.focus()
      return
    }
    if (seq !== this.reqSeq || !this.dialog?.open) return
    this.ctx.announce?.(`Version from ${label} restored`)
    this.close()
  }
}
