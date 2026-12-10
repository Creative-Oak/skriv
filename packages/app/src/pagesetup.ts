// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Sideopsætning" dialog: paper size, orientation, margins, and whether
// there is a header, a footer and a different first page.

import type { Announce } from './a11y'
import type { PageSetup } from './core-types'
import { bindModal, formatCm } from './dialog'
import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), select:not(:disabled)'

/** Paper sizes in centimetres, standing. */
const PAPER: Record<string, [number, number]> = {
  a4: [21, 29.7],
  a5: [14.8, 21],
  a3: [29.7, 42],
  letter: [21.59, 27.94],
  legal: [21.59, 35.56],
}

const near = (a: number, b: number): boolean => Math.abs(a - b) < 0.06

export function pageSetupDialog(
  scope: Scope,
  announce: Announce,
  getEditing: () => Editing | null,
  fallback: () => void,
): { open(): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('page-dialog')
  const form = $<HTMLFormElement>('page-form')
  const error = $('ps-error')
  const f = {
    paper: $<HTMLSelectElement>('ps-paper'),
    width: $<HTMLInputElement>('ps-width'),
    height: $<HTMLInputElement>('ps-height'),
    orient: $<HTMLSelectElement>('ps-orient'),
    top: $<HTMLInputElement>('ps-top'),
    bottom: $<HTMLInputElement>('ps-bottom'),
    left: $<HTMLInputElement>('ps-left'),
    right: $<HTMLInputElement>('ps-right'),
    header: $<HTMLInputElement>('ps-header'),
    footer: $<HTMLInputElement>('ps-footer'),
    first: $<HTMLInputElement>('ps-first'),
  }
  let start: PageSetup | null = null

  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: FOCUSABLE,
    cancelId: 'ps-cancel',
    onClose: () => {
      start = null
    },
    restoreFocus: (opener) => {
      const ed = getEditing()
      if (ed) ed.focus()
      else if (opener) opener.focus()
      else fallback()
    },
  })

  const fail = (msg: string, field?: HTMLElement) => {
    error.textContent = msg
    error.hidden = false
    announce(msg)
    field?.focus()
  }

  const paperMode = () => {
    const custom = f.paper.value === 'custom'
    f.width.disabled = !custom
    f.height.disabled = !custom
    const size = PAPER[f.paper.value]
    if (size) {
      f.width.value = `${size[0]}`
      f.height.value = `${size[1]}`
    }
  }
  f.paper.addEventListener('change', paperMode)

  const fill = (v: PageSetup) => {
    const [w, h] = v.landscape ? [v.height, v.width] : [v.width, v.height]
    const known = Object.entries(PAPER).find(([, [pw, ph]]) => near(pw, w) && near(ph, h))
    f.paper.value = known ? known[0] : 'custom'
    f.width.value = `${known ? known[1][0] : w}`
    f.height.value = `${known ? known[1][1] : h}`
    paperMode()
    if (!known) {
      f.width.value = `${w}`
      f.height.value = `${h}`
    }
    f.orient.value = v.landscape ? 'landscape' : 'portrait'
    f.top.value = `${v.top}`
    f.bottom.value = `${v.bottom}`
    f.left.value = `${v.left}`
    f.right.value = `${v.right}`
    f.header.checked = v.header
    f.footer.checked = v.footer
    f.first.checked = v.first_different
    for (const el of [f.header, f.footer]) el.disabled = v.locked
    $('ps-scope').textContent = v.whole
      ? 'Ændringerne gælder hele dokumentet.'
      : `Ændringerne gælder alle sider med sidetypen “${v.name}”, som denne side bruger.`
    error.hidden = true
    error.textContent = ''
  }

  const number = (el: HTMLInputElement, what: string): number => {
    const n = el.valueAsNumber
    const [lo, hi] = [Number(el.min), Number(el.max)]
    if (Number.isFinite(n) && n >= lo && n <= hi) return n
    throw new Error(`${what}: skriv et tal mellem ${formatCm(lo)} og ${formatCm(hi)} cm.`)
  }

  const collect = (v: PageSetup): PageSetup | string => {
    try {
      const w = number(f.width, 'Bredde')
      const h = number(f.height, 'Højde')
      const landscape = f.orient.value === 'landscape'
      const top = number(f.top, 'Top')
      const bottom = number(f.bottom, 'Bund')
      const left = number(f.left, 'Venstre')
      const right = number(f.right, 'Højre')
      const [width, height] = landscape ? [h, w] : [w, h]
      if (left + right >= width - 1)
        throw new Error('Venstre og højre margen er for store til papirets bredde.')
      if (top + bottom >= height - 1)
        throw new Error('Top og bund margen er for store til papirets højde.')
      return {
        ...v,
        width,
        height,
        landscape,
        top,
        bottom,
        left,
        right,
        header: f.header.checked,
        footer: f.footer.checked,
        first_different: f.first.checked,
      }
    } catch (e) {
      return (e as Error).message
    }
  }

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const ed = getEditing()
    if (!ed || !start) return modal.close()
    const next = collect(start)
    if (typeof next === 'string') return fail(next)
    const same = JSON.stringify(next) === JSON.stringify(start)
    if (same) return modal.close()
    if (!ed.setPageSetup(next, performance.now())) return fail('Sideopsætningen kunne ikke ændres.')
    modal.close()
    announce('Sideopsætning ændret')
  })

  return {
    open() {
      const ed = getEditing()
      if (!ed || modal.isOpen) return
      const v = ed.pageSetup()
      if (!v) return
      start = v
      fill(v)
      modal.open(() => f.paper)
    },
  }
}
