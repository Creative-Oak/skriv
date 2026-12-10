// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// "Versioner" (Filer › Versionshistorik…): the versions the sync service
// has saved, newest first (when, and who edited since the one before), and
// restoring one. Uses scoped IDs, Safari Tab trapping, backdrop click close,
// and a request sequence guard against stale `list()`/`restore()` responses.

import './collab.css'
import { trapTab } from './a11y'
import type { EditorContext } from './collab-api'
import { bindModal, type Modal } from './dialog'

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

const when = new Intl.DateTimeFormat('da-DK', { dateStyle: 'long', timeStyle: 'short' })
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
      title: 'Luk (Esc)',
    })
    closeBtn.setAttribute('aria-label', 'Luk')
    closeBtn.innerHTML = X_ICON
    closeBtn.addEventListener('click', () => this.close())
    const head = this.el(
      'div',
      { className: 'keys-head' },
      this.el('h2', { id: this.id('versions-title'), textContent: 'Versionshistorik' }),
      closeBtn,
    )
    return this.el('div', { className: 'versions-body' }, head, ...body)
  }

  private show(...body: Node[]): void {
    this.dialog?.replaceChildren(this.frame(...body))
  }

  private closeRow(): HTMLElement {
    const b = this.el('button', { type: 'button', textContent: 'Luk' })
    b.addEventListener('click', () => this.close())
    return this.el('div', { className: 'row-buttons' }, b)
  }

  private async list(): Promise<void> {
    const seq = ++this.reqSeq
    this.show(
      this.el('p', { className: 'keys-note', role: 'status', textContent: 'Henter versioner…' }),
      this.closeRow(),
    )
    this.dialog?.querySelector<HTMLElement>('.row-buttons button')?.focus()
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
            ? 'Versionerne kunne ikke hentes.'
            : 'Versionerne kan kun ses, mens du er forbundet.',
        }),
        this.closeRow(),
      )
      this.dialog?.querySelector<HTMLElement>('.row-buttons button')?.focus()
      return
    }
    if (seq !== this.reqSeq || !this.dialog?.open) return
    const can = this.api.canRestore()
    const items = versions.map((v) => {
      const t = new Date(v.at)
      const label = Number.isNaN(t.getTime()) ? v.at : when.format(t)
      const b = this.el('button', {
        type: 'button',
        textContent: 'Gendan',
        disabled: !can,
      })
      b.setAttribute('aria-label', `Gendan versionen fra ${label}`)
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
            textContent: v.by.length ? v.by.join(', ') : 'ukendt',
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
            ? 'Du kan kun læse dette dokument, så versioner kan ikke gendannes.'
            : 'Versioner kan kun gendannes, mens du er forbundet.',
        })
      : null
    this.show(
      ...(note ? [note] : []),
      ...(versions.length
        ? [
            this.el('h3', {
              id: listTitleId,
              className: 'versions-heading',
              textContent: 'Gemte versioner',
            }),
            list,
          ]
        : [
            this.el('p', {
              className: 'keys-note',
              textContent: 'Der er ikke gemt nogen versioner endnu.',
            }),
          ]),
      this.closeRow(),
    )
    ;(
      this.dialog?.querySelector(
        'ul button:not(:disabled), .row-buttons button',
      ) as HTMLElement | null
    )?.focus()
  }

  private confirm(v: VersionInfo, label: string): void {
    this.reqSeq++
    const no = this.el('button', { type: 'button', textContent: 'Annuller' })
    const yes = this.el('button', { type: 'button', className: 'primary', textContent: 'Gendan' })
    no.addEventListener('click', () => void this.list())
    yes.addEventListener('click', () => void this.restore(v, label))
    this.show(
      this.el('p', {
        className: 'keys-note',
        textContent: `Gendan versionen fra ${label}? Dokumentet sættes tilbage til, som det var dengang, for alle der arbejder i det. Det senere arbejde bliver gemt som en version, så du kan hente det igen.`,
      }),
      this.el('div', { className: 'confirm' }, no, yes),
    )
    no.focus()
  }

  private async restore(v: VersionInfo, label: string): Promise<void> {
    const seq = ++this.reqSeq
    this.show(this.el('p', { className: 'keys-note', role: 'status', textContent: 'Gendanner…' }))
    try {
      await this.api.restore(v.id)
    } catch {
      if (seq !== this.reqSeq || !this.dialog?.open) return
      this.show(
        this.el('p', {
          className: 'para-error',
          role: 'status',
          textContent: 'Versionen kunne ikke gendannes.',
        }),
        this.closeRow(),
      )
      this.dialog?.querySelector<HTMLElement>('.row-buttons button')?.focus()
      return
    }
    if (seq !== this.reqSeq || !this.dialog?.open) return
    this.ctx.announce?.(`Versionen fra ${label} er gendannet`)
    this.close()
  }
}
