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
  'font-weight': 'fed',
  'font-style': 'kursiv',
  'font-size': 'skriftstørrelse',
  'font-name': 'skrifttype',
  'font-family': 'skrifttype',
  color: 'farve',
  'background-color': 'baggrund',
  'text-underline-style': 'understregning',
  'text-underline-width': 'understregning',
  'text-underline-color': 'understregning',
  'text-line-through-style': 'gennemstregning',
  'text-line-through-type': 'gennemstregning',
  'text-align': 'justering',
  'margin-left': 'indrykning',
  'margin-right': 'indrykning',
  'text-indent': 'indrykning af første linje',
  'margin-top': 'afstand over',
  'margin-bottom': 'afstand under',
  'line-height': 'linjeafstand',
  'break-before': 'sideskift',
  'keep-with-next': 'hold sammen med næste',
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
    const display = st?.display || 'Ingen typografi'
    if (ui.styleName.textContent !== display) ui.styleName.textContent = display
    const direct = [...new Set((st?.direct ?? []).map(propName))]
    ui.styleDirect.hidden = direct.length === 0
    const directText = `+${direct.length}`
    if (ui.styleDirect.textContent !== directText) ui.styleDirect.textContent = directText
    ui.styleBtn.setAttribute(
      'aria-label',
      `Typografi: ${st?.display || 'ingen'}${direct.length ? `, direkte formatering: ${direct.join(', ')}` : ''}`,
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
      if (n) this.d.announce(`${n.endnote ? 'Slutnote' : 'Fodnote'} ${n.label}`.trim())
      else if (this.caretRegion) this.d.announce('Tilbage i teksten')
      this.caretRegion = region
    }
    const c = doc.s.locate(ed.head[0], ed.head[1])
    const page = c.length >= 5 ? (c[0] as number) : -1
    if (page >= 0 && page !== this.caretPage) {
      if (this.caretPage >= 0)
        this.d.announce(
          `Side ${this.d.num.format(page + 1)} af ${this.d.num.format(doc.pages.length)}`,
        )
      this.caretPage = page
    }
    const now = performance.now()
    const flag =
      ed.collapsed() && now - this.d.getLastEdit() > 1500 ? this.d.proofing.flaggedAt(ed.head) : ''
    if (flag && flag !== this.caretFlag && now - this.flagAnnouncedAt > 1500) {
      this.flagAnnouncedAt = now
      this.d.announce(flag.startsWith('grammar') ? 'Grammatikfejl' : 'Stavefejl')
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
      note.textContent = `${st?.display || 'Afsnittet'} med direkte formatering: ${direct.join(', ')}.`
      items.push(note)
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
        h.textContent = 'Flere typografier'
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
