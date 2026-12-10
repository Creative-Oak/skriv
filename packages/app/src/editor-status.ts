// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Status bar, error banner, saved/local-copy indicators, word count,
// transient status notes, and the omissions disclosure panel.

import type { Announce } from './a11y'
import type { ConnectionState } from './collab-api'
import type { Doc, Omissions } from './core'
import type { Local, LocalState } from './local'
import type { Scope } from './scope'

const ELEMENT_NAMES: Record<string, string> = {
  'text:table-of-content': 'indholdsfortegnelse',
  'text:alphabetical-index': 'stikordsregister',
  'text:illustration-index': 'figurfortegnelse',
  'text:table-index': 'tabelfortegnelse',
  'text:bibliography': 'litteraturliste',
  'draw:custom-shape': 'figur (tegning)',
  'draw:g': 'gruppe af tegninger',
  'draw:line': 'streg (tegning)',
  'draw:rect': 'rektangel (tegning)',
  'office:annotation': 'kommentar',
}

export interface StatusDeps {
  scope: Scope
  announce: Announce
  local: Local
  num: Intl.NumberFormat
  isDestroyed(): boolean
  ui: {
    error: HTMLElement
    state: HTMLElement
    stateText: HTMLElement
    stLocal: HTMLElement
    stWords: HTMLElement
    stNote: HTMLElement
    stCollab: HTMLElement
    stOmitted: HTMLButtonElement
    omittedPanel: HTMLElement
  }
}

export class StatusController {
  private cancelNote: (() => void) | null = null
  private localAnnouncedAt = -Infinity

  constructor(private readonly d: StatusDeps) {
    const { scope, ui } = d
    ui.stOmitted.addEventListener('click', () => {
      const open = ui.omittedPanel.hidden
      ui.omittedPanel.hidden = !open
      ui.stOmitted.setAttribute('aria-expanded', `${open}`)
    })
    scope.on(scope.window, 'keydown', (e) => {
      if (e.key === 'Escape' && !ui.omittedPanel.hidden && scope.owns(e)) {
        ui.omittedPanel.hidden = true
        ui.stOmitted.setAttribute('aria-expanded', 'false')
        ui.stOmitted.focus()
      }
    })
  }

  dispose(): void {
    this.cancelNote?.()
    this.cancelNote = null
  }

  showError(msg: string): void {
    if (this.d.isDestroyed()) return
    this.d.ui.error.textContent = msg
    this.d.ui.error.hidden = false
  }

  note(msg: string): void {
    if (this.d.isDestroyed()) return
    this.d.ui.stNote.textContent = msg
    this.d.announce(msg)
    this.cancelNote?.()
    this.cancelNote = this.d.scope.timeout(() => {
      this.cancelNote = null
      this.d.ui.stNote.textContent = ''
    }, 5000)
  }

  updateWords(doc: Doc | null): void {
    if (doc) this.d.ui.stWords.textContent = `${this.d.num.format(doc.summary.words)} ord`
  }

  setSaved(saved: boolean, text?: string): void {
    const { ui } = this.d
    ui.state.hidden = false
    if (saved) ui.state.dataset.saved = ''
    else delete ui.state.dataset.saved
    ui.stateText.textContent = text ?? (saved ? 'Gemt' : 'Ikke gemt')
    this.showLocal(this.d.local.state)
  }

  showLocal(s: LocalState): void {
    if (this.d.isDestroyed()) return
    const { ui } = this.d
    const saved = ui.state.dataset.saved !== undefined
    const failed = !saved && (s === 'failed' || s === 'off')
    const stored = !saved && s === 'stored'
    const text = stored ? 'Kopi i browseren' : failed ? 'Ingen kopi i browseren' : ''
    if (text !== ui.stLocal.textContent && text) {
      const now = performance.now()
      if (failed || now - this.localAnnouncedAt > 20_000) {
        this.localAnnouncedAt = now
        this.d.announce(text)
      }
    }
    ui.stLocal.textContent = text
    ui.stLocal.title = stored
      ? 'Ændringerne er gemt i browseren, ikke i filen'
      : failed
        ? 'Ændringerne kan ikke gemmes i browseren. Gem filen for ikke at miste noget.'
        : ''
    if (failed) ui.stLocal.dataset.failed = ''
    else delete ui.stLocal.dataset.failed
    ui.state.title = saved
      ? 'Gemt i filen'
      : failed
        ? 'Ikke gemt i filen, og kan ikke gemmes i browseren. Gem filen for ikke at miste noget.'
        : 'Ikke gemt i filen. Dine ændringer gemmes i browseren, så de overlever en genindlæsning.'
  }

  showConnection(state: ConnectionState, text: string): void {
    if (this.d.isDestroyed()) return
    this.d.ui.stCollab.hidden = false
    this.d.ui.stCollab.textContent = text
    this.d.ui.stCollab.dataset.state = state
  }

  private plural(n: number, one: string, many: string): string {
    return `${this.d.num.format(n)} ${n === 1 ? one : many}`
  }

  private omissionItems(o: Omissions, notes: string[] = []): string[] {
    const out: string[] = [...notes]
    if (o.images) out.push(this.plural(o.images, 'billede', 'billeder'))
    if (o.frames)
      out.push(this.plural(o.frames, 'tekstfelt eller ramme', 'tekstfelter eller rammer'))
    if (o.comments) out.push(this.plural(o.comments, 'kommentar', 'kommentarer'))
    if (o.footnotes) out.push(`teksten i ${this.plural(o.footnotes, 'fodnote', 'fodnoter')}`)
    if (o.columns)
      out.push(`spalter (${this.plural(o.columns, 'sted', 'steder')} vist som én spalte)`)
    if (o.tracked_changes) out.push('registrerede ændringer (slettet tekst)')
    for (const [k, n] of Object.entries(o.other)) {
      const name = ELEMENT_NAMES[k] ?? `andet indhold (${k})`
      out.push(n === 1 ? name : `${this.d.num.format(n)} × ${name}`)
    }
    return out
  }

  showOmissions(o: Omissions, notes: string[] = []): void {
    const { ui, scope } = this.d
    const doc = scope.document
    const items = this.omissionItems(o, notes)
    ui.omittedPanel.hidden = true
    ui.stOmitted.setAttribute('aria-expanded', 'false')
    ui.stOmitted.hidden = items.length === 0
    if (!items.length) return
    const short = items.slice(0, 2).join(', ')
    ui.stOmitted.textContent = `Ikke vist: ${short}${items.length > 2 ? ` og ${items.length - 2} mere` : ''}`
    const h = doc.createElement('h2')
    h.textContent = 'Det her viser skriv ikke endnu'
    const p = doc.createElement('p')
    p.textContent =
      'Det er stadig i filen, og det bliver der, når du gemmer; det er kun visningen, der springer det over. Åbn filen i LibreOffice for at se det.'
    const ul = doc.createElement('ul')
    ul.append(
      ...items.map((t) => {
        const li = doc.createElement('li')
        li.textContent = t
        return li
      }),
    )
    ui.omittedPanel.replaceChildren(h, p, ul)
  }
}
