// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// "Versioner" (Filer › Versionshistorik…): the versions the sync service
// has saved, newest first (when, and who edited since the one before), and
// restoring one. A restore is a new change on top of the history (nothing
// is rewritten), so it can itself be undone by restoring a newer version.

import './collab.css'
import type { EditorContext } from './collab-api'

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

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Partial<HTMLElementTagNameMap[K]> = {},
  ...kids: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const e = Object.assign(document.createElement(tag), props)
  e.append(...kids)
  return e
}

export class Versions {
  private dialog: HTMLDialogElement | null = null
  private opener: Element | null = null

  constructor(
    private readonly ctx: EditorContext,
    private readonly api: VersionsApi,
  ) {}

  open(): void {
    if (this.dialog?.open) return
    this.opener = document.activeElement
    const d = el('dialog', { className: 'keys versions' })
    d.setAttribute('aria-labelledby', 'versions-title')
    d.addEventListener('close', () => {
      d.remove()
      this.dialog = null
      if (this.opener instanceof HTMLElement) this.opener.focus()
      else this.ctx.root?.focus?.()
    })
    this.dialog = d
    ;(this.ctx.root ?? document.body).append(d)
    d.showModal()
    void this.list()
  }

  destroy(): void {
    this.dialog?.close()
    this.dialog?.remove()
    this.dialog = null
  }

  private close(): void {
    this.dialog?.close()
  }

  private frame(...body: Node[]): HTMLElement {
    return el(
      'div',
      { className: 'versions-body' },
      el('h2', { id: 'versions-title', textContent: 'Versionshistorik' }),
      ...body,
    )
  }

  private show(...body: Node[]): void {
    this.dialog?.replaceChildren(this.frame(...body))
  }

  private closeRow(): HTMLElement {
    const b = el('button', { type: 'button', textContent: 'Luk' })
    b.addEventListener('click', () => this.close())
    return el('div', { className: 'row-buttons' }, b)
  }

  private async list(): Promise<void> {
    this.show(
      el('p', { className: 'keys-note', role: 'status', textContent: 'Henter versioner…' }),
      this.closeRow(),
    )
    this.dialog?.querySelector('button')?.focus()
    let versions: VersionInfo[]
    try {
      versions = await this.api.list()
    } catch {
      this.show(
        el('p', {
          className: 'para-error',
          role: 'status',
          textContent: this.api.online()
            ? 'Versionerne kunne ikke hentes.'
            : 'Versionerne kan kun ses, mens du er forbundet.',
        }),
        this.closeRow(),
      )
      this.dialog?.querySelector('button')?.focus()
      return
    }
    const can = this.api.canRestore()
    const items = versions.map((v) => {
      const t = new Date(v.at)
      const label = Number.isNaN(t.getTime()) ? v.at : when.format(t)
      const b = el('button', {
        type: 'button',
        textContent: 'Gendan',
        disabled: !can,
      })
      b.setAttribute('aria-label', `Gendan versionen fra ${label}`)
      b.addEventListener('click', () => this.confirm(v, label))
      return el(
        'li',
        {},
        el(
          'span',
          {},
          el('time', { dateTime: v.at, textContent: label }),
          el('span', {
            className: 'who',
            textContent: v.by.length ? v.by.join(', ') : 'ukendt',
          }),
        ),
        b,
      )
    })
    const list = el('ul', {}, ...items)
    list.setAttribute('aria-labelledby', 'versions-list-title')
    const note = !can
      ? el('p', {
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
            el('h3', {
              id: 'versions-list-title',
              className: 'versions-heading',
              textContent: 'Gemte versioner',
            }),
            list,
          ]
        : [
            el('p', {
              className: 'keys-note',
              textContent: 'Der er ikke gemt nogen versioner endnu.',
            }),
          ]),
      this.closeRow(),
    )
    ;(this.dialog?.querySelector('button:not(:disabled)') as HTMLElement | null)?.focus()
  }

  private confirm(v: VersionInfo, label: string): void {
    const no = el('button', { type: 'button', textContent: 'Annuller' })
    const yes = el('button', { type: 'button', className: 'primary', textContent: 'Gendan' })
    no.addEventListener('click', () => void this.list())
    yes.addEventListener('click', () => void this.restore(v, label))
    this.show(
      el('p', {
        className: 'keys-note',
        textContent: `Gendan versionen fra ${label}? Dokumentet sættes tilbage til, som det var dengang, for alle der arbejder i det. Det senere arbejde bliver gemt som en version, så du kan hente det igen.`,
      }),
      el('div', { className: 'confirm' }, no, yes),
    )
    no.focus()
  }

  private async restore(v: VersionInfo, label: string): Promise<void> {
    this.show(el('p', { className: 'keys-note', role: 'status', textContent: 'Gendanner…' }))
    try {
      await this.api.restore(v.id)
    } catch {
      this.show(
        el('p', {
          className: 'para-error',
          role: 'status',
          textContent: 'Versionen kunne ikke gendannes.',
        }),
        this.closeRow(),
      )
      this.dialog?.querySelector('button')?.focus()
      return
    }
    this.ctx.announce?.(`Versionen fra ${label} er gendannet`)
    this.close()
  }
}
