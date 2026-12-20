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
  'text:table-of-content': 'table of contents',
  'text:alphabetical-index': 'alphabetical index',
  'text:illustration-index': 'table of figures',
  'text:table-index': 'index of tables',
  'text:bibliography': 'bibliography',
  'draw:custom-shape': 'shape (drawing)',
  'draw:g': 'group of drawings',
  'draw:line': 'line (drawing)',
  'draw:rect': 'rectangle (drawing)',
  'office:annotation': 'comment',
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
    if (doc) this.d.ui.stWords.textContent = this.plural(doc.summary.words, 'word', 'words')
  }

  setSaved(saved: boolean, text?: string): void {
    const { ui } = this.d
    ui.state.hidden = false
    if (saved) ui.state.dataset.saved = ''
    else delete ui.state.dataset.saved
    ui.stateText.textContent = text ?? (saved ? 'Saved' : 'Unsaved')
    this.showLocal(this.d.local.state)
  }

  showLocal(s: LocalState): void {
    if (this.d.isDestroyed()) return
    const { ui } = this.d
    const saved = ui.state.dataset.saved !== undefined
    const failed = !saved && (s === 'failed' || s === 'off')
    const stored = !saved && s === 'stored'
    const text = stored ? 'Saved in browser' : failed ? 'No browser copy' : ''
    if (text !== ui.stLocal.textContent && text) {
      const now = performance.now()
      if (failed || now - this.localAnnouncedAt > 20_000) {
        this.localAnnouncedAt = now
        this.d.announce(text)
      }
    }
    ui.stLocal.textContent = text
    ui.stLocal.title = stored
      ? 'Changes are saved in the browser, not in the file'
      : failed
        ? 'Changes cannot be saved in the browser. Save the file to avoid losing your work.'
        : ''
    if (failed) ui.stLocal.dataset.failed = ''
    else delete ui.stLocal.dataset.failed
    ui.state.title = saved
      ? 'Saved to file'
      : failed
        ? 'Not saved to file, and cannot be saved in the browser. Save the file to avoid losing your work.'
        : 'Not saved to file. Your changes are kept in the browser so they survive a reload.'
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
    if (o.images) out.push(this.plural(o.images, 'image', 'images'))
    if (o.frames) out.push(this.plural(o.frames, 'text box or frame', 'text boxes or frames'))
    if (o.comments) out.push(this.plural(o.comments, 'comment', 'comments'))
    if (o.footnotes) out.push(`text in ${this.plural(o.footnotes, 'footnote', 'footnotes')}`)
    if (o.columns)
      out.push(`columns (${this.plural(o.columns, 'place', 'places')} shown as a single column)`)
    if (o.tracked_changes) out.push('tracked changes (deleted text)')
    for (const [k, n] of Object.entries(o.other)) {
      const name = ELEMENT_NAMES[k] ?? `other content (${k})`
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
    ui.stOmitted.textContent = `Not shown: ${short}${items.length > 2 ? ` and ${items.length - 2} more` : ''}`
    const h = doc.createElement('h2')
    h.textContent = 'Not yet displayed by skriv'
    const p = doc.createElement('p')
    p.textContent =
      'It is still in the file and preserved when you save; only the view skips it. Open the file in LibreOffice to see it.'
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
