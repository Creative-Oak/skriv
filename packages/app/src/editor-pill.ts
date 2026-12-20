// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The floating typography pill, its paragraph-style menu (sharing `menuKeys`),
// language indicator, and polite caret-region / page / spelling announcements.

import type { Announce } from './a11y'
import { styleChoices } from './command-set'
import type { Ctx } from './commands'
import type { Doc } from './core'
import type { Editing } from './editing'
import { menuKeys } from './menus'
import type { Proofing } from './proofing'
import { languageLabel } from './proofing/language'
import type { Scope } from './scope'

const PROPS: Record<string, string> = {
  'font-weight': 'bold',
  'font-style': 'italic',
  'font-size': 'font size',
  'font-name': 'font',
  'font-family': 'font',
  color: 'color',
  'background-color': 'highlight',
  'text-underline-style': 'underline',
  'text-underline-width': 'underline',
  'text-underline-color': 'underline',
  'text-line-through-style': 'strikethrough',
  'text-line-through-type': 'strikethrough',
  'text-align': 'alignment',
  'margin-left': 'indentation',
  'margin-right': 'indentation',
  'text-indent': 'first-line indent',
  'margin-top': 'space before',
  'margin-bottom': 'space after',
  'line-height': 'line spacing',
  'break-before': 'page break',
  'keep-with-next': 'keep with next',
}
const propName = (p: string) => PROPS[p] ?? p

export interface PillDeps {
  scope: Scope
  announce: Announce
  num: Intl.NumberFormat
  proofing: Proofing
  getDoc(): Doc | null
  getEditing(): Editing | null
  getLastEdit(): number
  isDead(): boolean
  cmdCtx(): Ctx
  runById(id: string, arg?: string): void
  closeNav(): void
  syncButtons(): void
  ui: {
    pill: HTMLElement
    styleBtn: HTMLButtonElement
    styleName: HTMLElement
    styleDirect: HTMLElement
    styleMenu: HTMLElement
    stLang: HTMLElement
  }
}

export class PillController {
  private cancelFrame: (() => void) | null = null
  private caretPage = -1
  private caretFlag = ''
  private caretRegion = ''
  private flagAnnouncedAt = 0

  constructor(private readonly d: PillDeps) {
    const { scope, ui } = d
    ui.styleBtn.addEventListener('click', () => {
      if (ui.styleMenu.hidden) this.openMenu()
      else this.closeMenu(true)
    })
    ui.styleMenu.addEventListener(
      'keydown',
      menuKeys(
        ui.styleMenu,
        scope,
        (byEscape) => {
          this.closeMenu(false)
          if (byEscape) this.d.getEditing()?.focus()
        },
        { horizontal: false },
      ),
    )
  }

  dispose(): void {
    this.cancelFrame?.()
    this.cancelFrame = null
  }

  resetCaret(): void {
    this.caretPage = -1
    this.caretRegion = ''
    this.caretFlag = ''
  }

  schedule(): void {
    if (this.cancelFrame || this.d.scope.isDisposed) return
    this.cancelFrame = this.d.scope.frame(() => {
      this.cancelFrame = null
      this.update()
    })
  }

  update(): void {
    if (this.d.isDead() || this.d.scope.isDisposed) return
    const doc = this.d.getDoc()
    const ed = this.d.getEditing()
    if (!doc || !ed) return
    const { ui } = this.d
    const st = doc.paraStyle(ed.head[0])
    const display = st?.display || 'Normal'
    if (ui.styleName.textContent !== display) ui.styleName.textContent = display
    const direct = [...new Set((st?.direct ?? []).map(propName))]
    ui.styleDirect.hidden = direct.length === 0
    const directText = `+${direct.length}`
    if (ui.styleDirect.textContent !== directText) ui.styleDirect.textContent = directText
    ui.styleBtn.setAttribute(
      'aria-label',
      `Style: ${st?.display || 'Normal'}${direct.length ? `, direct formatting: ${direct.join(', ')}` : ''}`,
    )
    ui.stLang.hidden = false
    const langText = languageLabel(ed.language())
    if (ui.stLang.textContent !== langText) ui.stLang.textContent = langText
    this.d.syncButtons()
    this.announceCaret(doc, ed)
  }

  private announceCaret(doc: Doc, ed: Editing): void {
    const n = doc.noteOf(ed.head[0])
    const region = n ? `${n.note[0]}.${n.note[1]}` : ''
    if (region !== this.caretRegion) {
      if (n) this.d.announce(`${n.endnote ? 'Endnote' : 'Footnote'} ${n.label}`.trim())
      else if (this.caretRegion) this.d.announce('Back in text')
      this.caretRegion = region
    }
    const c = doc.s.locate(ed.head[0], ed.head[1])
    const page = c.length >= 5 ? (c[0] as number) : -1
    if (page >= 0 && page !== this.caretPage) {
      if (this.caretPage >= 0)
        this.d.announce(
          `Page ${this.d.num.format(page + 1)} of ${this.d.num.format(doc.pages.length)}`,
        )
      this.caretPage = page
    }
    const now = performance.now()
    const flag =
      ed.collapsed() && now - this.d.getLastEdit() > 1500 ? this.d.proofing.flaggedAt(ed.head) : ''
    if (flag && flag !== this.caretFlag && now - this.flagAnnouncedAt > 1500) {
      this.flagAnnouncedAt = now
      this.d.announce(flag.startsWith('grammar') ? 'Grammar error' : 'Spelling error')
    }
    this.caretFlag = flag
  }

  openMenu(): void {
    const doc = this.d.getDoc()
    const ed = this.d.getEditing()
    if (!doc || !ed) return
    const { scope, ui } = this.d
    const ownerDoc = scope.document
    this.d.closeNav()
    const st = doc.paraStyle(ed.head[0])
    const items: HTMLElement[] = []
    const direct = [...new Set((st?.direct ?? []).map(propName))]
    if (direct.length) {
      const note = ownerDoc.createElement('div')
      note.className = 'menu-note'
      note.textContent = `${st?.display || 'Paragraph'} with direct formatting: ${direct.join(', ')}.`
      items.push(note)
      const actions = ownerDoc.createElement('div')
      actions.className = 'style-menu-actions'
      const upd = ownerDoc.createElement('button')
      upd.type = 'button'
      upd.className = 'style-menu-act'
      upd.setAttribute('role', 'menuitem')
      upd.textContent = `Update "${st?.display || 'Normal'}" to match`
      upd.addEventListener('click', () => {
        this.closeMenu(false)
        this.d.runById('update-style')
        this.d.getEditing()?.focus()
      })
      const clr = ownerDoc.createElement('button')
      clr.type = 'button'
      clr.className = 'style-menu-act'
      clr.setAttribute('role', 'menuitem')
      clr.textContent = 'Clear direct formatting'
      clr.addEventListener('click', () => {
        this.closeMenu(false)
        this.d.runById('clear-formatting')
        this.d.getEditing()?.focus()
      })
      actions.append(upd, clr)
      items.push(actions)
    }
    let more: HTMLElement | null = null
    for (const s of styleChoices(this.d.cmdCtx())) {
      const b = ownerDoc.createElement('button')
      b.type = 'button'
      b.setAttribute('role', 'menuitemradio')
      b.setAttribute('aria-checked', `${!!s.on}`)
      const label = ownerDoc.createElement('span')
      label.className = 'preview'
      if (s.preview) label.dataset.preview = s.preview
      label.textContent = s.label
      b.append(label)
      if (s.hint && s.preview === 'h4') {
        const lvl = ownerDoc.createElement('span')
        lvl.className = 'lvl'
        lvl.textContent = s.hint
        b.append(lvl)
      }
      b.addEventListener('click', () => {
        this.closeMenu(false)
        this.d.runById('style', s.value)
        this.d.getEditing()?.focus()
      })
      if (s.more && !more) {
        more = ownerDoc.createElement('div')
        more.className = 'more-styles'
        more.setAttribute('role', 'group')
        more.setAttribute('aria-labelledby', scope.id('style-more'))
        const h = ownerDoc.createElement('div')
        h.className = 'heading'
        h.id = scope.id('style-more')
        h.textContent = 'More styles'
        more.append(h)
        items.push(more)
      }
      if (s.more) more?.append(b)
      else items.push(b)
    }
    ui.styleMenu.replaceChildren(...items)
    ui.styleMenu.hidden = false
    ui.styleBtn.setAttribute('aria-expanded', 'true')
    const checked = ui.styleMenu.querySelector<HTMLElement>('[aria-checked="true"]:not(:disabled)')
    const first = ui.styleMenu.querySelector<HTMLElement>('button:not(:disabled)')
    ;(checked ?? first ?? ui.styleBtn).focus()
    checked?.scrollIntoView({ block: 'nearest' })
  }

  closeMenu(refocus: boolean): void {
    const { ui } = this.d
    if (ui.styleMenu.hidden) return
    ui.styleMenu.hidden = true
    ui.styleBtn.setAttribute('aria-expanded', 'false')
    if (refocus) ui.styleBtn.focus()
  }
}
