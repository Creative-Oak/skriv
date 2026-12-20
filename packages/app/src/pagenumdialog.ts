// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Page Numbers" dialog: turn page numbers on/off, choose header or footer,
// alignment, display format ("1", "Page 1", "Page 1 of N", "1 / N"), numbering
// style (1, i, I, a, A), start page number, hide on first page, and text style
// (font, size, color, bold, italic) with a live styled preview.

import type { Announce } from './a11y'
import type { PageNumberSettings } from './core-types'
import { bindModal } from './dialog'
import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), select:not(:disabled)'

function formatNum(n: number, fmt: PageNumberSettings['format']): string {
  const v = Math.max(0, Math.floor(n))
  if (fmt === 'a' || fmt === 'A') {
    if (v === 0) return ''
    let x = v
    let out = ''
    while (x > 0) {
      x--
      out = String.fromCharCode(97 + (x % 26)) + out
      x = Math.floor(x / 26)
    }
    return fmt === 'A' ? out.toUpperCase() : out
  }
  if (fmt === 'i' || fmt === 'I') {
    const table: [number, string][] = [
      [1000, 'm'],
      [900, 'cm'],
      [500, 'd'],
      [400, 'cd'],
      [100, 'c'],
      [90, 'xc'],
      [50, 'l'],
      [40, 'xl'],
      [10, 'x'],
      [9, 'ix'],
      [5, 'v'],
      [4, 'iv'],
      [1, 'i'],
    ]
    let x = Math.min(v, 3999)
    let out = ''
    for (const [val, sym] of table) {
      while (x >= val) {
        out += sym
        x -= val
      }
    }
    return fmt === 'I' ? out.toUpperCase() : out
  }
  return String(v)
}

function renderSample(
  pageIndex: number,
  total: number,
  cfg: Pick<PageNumberSettings, 'template' | 'format' | 'start'>,
): string {
  const n = Math.max(0, pageIndex + cfg.start)
  const num = formatNum(n, cfg.format) || '0'
  const tot = formatNum(Math.max(total, 2), cfg.format) || String(Math.max(total, 2))
  switch (cfg.template) {
    case 'page':
      return `Page ${num}`
    case 'of':
      return `Page ${num} of ${tot}`
    case 'slash':
      return `${num} / ${tot}`
    default:
      return num
  }
}

function previewFontFamily(font: string): string {
  if (font === 'Liberation Sans') return 'Liberation Sans, system-ui, sans-serif'
  if (font === 'Liberation Serif') return 'Liberation Serif, Georgia, serif'
  return 'Liberation Serif, Georgia, serif'
}

export function pageNumberDialog(
  scope: Scope,
  announce: Announce,
  getEditing: () => Editing | null,
  fallback: () => void,
): { open(): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('pn-dialog')
  const form = $<HTMLFormElement>('pn-form')
  const error = $('pn-error')
  const previewMeta = $('pn-preview-meta')
  const previewSheet = $('pn-preview-sheet')
  const f = {
    enabled: $<HTMLInputElement>('pn-enabled'),
    position: $<HTMLSelectElement>('pn-position'),
    align: $<HTMLSelectElement>('pn-align'),
    template: $<HTMLSelectElement>('pn-template'),
    format: $<HTMLSelectElement>('pn-format'),
    start: $<HTMLInputElement>('pn-start'),
    hideFirst: $<HTMLInputElement>('pn-hide-first'),
    font: $<HTMLSelectElement>('pn-font'),
    size: $<HTMLSelectElement>('pn-size'),
    colorCustom: $<HTMLInputElement>('pn-color-custom'),
    bold: $<HTMLButtonElement>('pn-bold'),
    italic: $<HTMLButtonElement>('pn-italic'),
  }
  const colorButtons = Array.from($('pn-colors').querySelectorAll<HTMLButtonElement>('.swatch-btn'))
  const fieldsBox = $('pn-fields')
  const styleBox = $('pn-style-fields')
  let startCfg: PageNumberSettings | null = null
  let pageCount = 3
  let selectedColor = ''

  const setColor = (hex: string) => {
    selectedColor = hex.toLowerCase()
    let matched = false
    for (const btn of colorButtons) {
      const c = (btn.dataset.color ?? '').toLowerCase()
      const hit = c === selectedColor
      btn.setAttribute('aria-pressed', hit ? 'true' : 'false')
      if (hit) matched = true
    }
    if (selectedColor && /^#[0-9a-f]{6}$/.test(selectedColor)) {
      f.colorCustom.value = selectedColor
    }
    f.colorCustom.classList.toggle('is-active', selectedColor !== '' && !matched)
  }

  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: FOCUSABLE,
    cancelId: 'pn-cancel',
    onClose: () => {
      startCfg = null
    },
    restoreFocus: (opener) => {
      const ed = getEditing()
      if (ed) ed.focus()
      else if (opener) opener.focus()
      else fallback()
    },
  })

  const current = (): PageNumberSettings => {
    const sz = f.size.value ? Number(f.size.value) : null
    return {
      style: startCfg?.style ?? 'Standard',
      enabled: f.enabled.checked,
      position: f.position.value === 'header' ? 'header' : 'footer',
      align: f.align.value === 'left' || f.align.value === 'right' ? f.align.value : 'center',
      template:
        f.template.value === 'page' || f.template.value === 'of' || f.template.value === 'slash'
          ? f.template.value
          : 'plain',
      format:
        f.format.value === 'i' ||
        f.format.value === 'I' ||
        f.format.value === 'a' ||
        f.format.value === 'A'
          ? f.format.value
          : '1',
      start: Number.isFinite(f.start.valueAsNumber) ? Math.trunc(f.start.valueAsNumber) : 1,
      hide_first: f.hideFirst.checked,
      font: f.font.value,
      size: sz && Number.isFinite(sz) ? sz : null,
      color: selectedColor,
      bold: f.bold.getAttribute('aria-pressed') === 'true',
      italic: f.italic.getAttribute('aria-pressed') === 'true',
      locked: startCfg?.locked ?? false,
    }
  }

  const syncUI = () => {
    const on = f.enabled.checked
    const locked = startCfg?.locked ?? false
    const dis = !on || locked
    f.enabled.disabled = locked
    for (const el of [
      f.position,
      f.align,
      f.template,
      f.format,
      f.start,
      f.hideFirst,
      f.font,
      f.size,
      f.colorCustom,
      f.bold,
      f.italic,
      ...colorButtons,
    ]) {
      el.disabled = dis
    }
    fieldsBox.dataset.disabled = dis ? 'true' : 'false'
    styleBox.dataset.disabled = dis ? 'true' : 'false'
    const cfg = current()
    if (!cfg.enabled) {
      previewMeta.textContent = 'Page numbers disabled'
      previewSheet.hidden = true
      return
    }
    const p1 = cfg.hide_first ? 'Hidden' : renderSample(0, pageCount, cfg)
    const p2 = renderSample(1, pageCount, cfg)
    const where = cfg.position === 'header' ? 'Header' : 'Footer'
    const alignLabel = cfg.align === 'left' ? 'left' : cfg.align === 'right' ? 'right' : 'center'
    previewMeta.textContent = `${where} (${alignLabel}) · Page 1: ${p1} · Page 2: ${p2}`
    previewSheet.hidden = false
    previewSheet.textContent = cfg.hide_first ? p2 : p1
    previewSheet.style.textAlign = cfg.align
    previewSheet.style.fontFamily = previewFontFamily(cfg.font)
    previewSheet.style.fontSize = `${cfg.size ?? 11}pt`
    previewSheet.style.color = cfg.color || '#1a1d21'
    previewSheet.style.fontWeight = cfg.bold ? '700' : '400'
    previewSheet.style.fontStyle = cfg.italic ? 'italic' : 'normal'
  }

  for (const el of [
    f.enabled,
    f.position,
    f.align,
    f.template,
    f.format,
    f.hideFirst,
    f.font,
    f.size,
  ]) {
    el.addEventListener('change', syncUI)
  }
  f.start.addEventListener('input', syncUI)

  for (const btn of colorButtons) {
    btn.addEventListener('click', () => {
      setColor(btn.dataset.color ?? '')
      syncUI()
    })
  }
  f.colorCustom.addEventListener('input', () => {
    setColor(f.colorCustom.value)
    syncUI()
  })
  for (const btn of [f.bold, f.italic]) {
    btn.addEventListener('click', () => {
      const next = btn.getAttribute('aria-pressed') !== 'true'
      btn.setAttribute('aria-pressed', next ? 'true' : 'false')
      syncUI()
    })
  }

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const ed = getEditing()
    if (!ed || !startCfg) return modal.close()
    const cfg = current()
    if (
      cfg.enabled &&
      (!Number.isFinite(f.start.valueAsNumber) || cfg.start < 0 || cfg.start > 9999)
    ) {
      error.textContent = 'Starting number must be between 0 and 9999.'
      error.hidden = false
      announce(error.textContent)
      f.start.focus()
      return
    }
    if (!ed.setPageNumberSettings(cfg, performance.now())) {
      error.textContent = 'Page numbers could not be changed for this page style.'
      error.hidden = false
      announce(error.textContent)
      return
    }
    modal.close()
    announce(cfg.enabled ? 'Page numbers updated' : 'Page numbers removed')
  })

  return {
    open() {
      const ed = getEditing()
      if (!ed || modal.isOpen) return
      const v = ed.pageNumberSettings()
      if (!v) return
      startCfg = v
      pageCount = Math.max(2, ed.doc.pages.length)
      // When opening the dialog with page numbers currently off, default checkbox to on
      // so clicking Apply immediately enables sensible page numbers.
      f.enabled.checked = v.enabled ? true : !v.locked
      f.position.value = v.position
      f.align.value = v.align
      f.template.value = v.template
      f.format.value = v.format
      f.start.value = String(v.start)
      f.hideFirst.checked = v.hide_first
      f.font.value = v.font || ''
      f.size.value = v.size ? String(v.size) : ''
      setColor(v.color || '')
      f.bold.setAttribute('aria-pressed', v.bold ? 'true' : 'false')
      f.italic.setAttribute('aria-pressed', v.italic ? 'true' : 'false')
      error.hidden = true
      error.textContent = ''
      syncUI()
      modal.open(() => (f.enabled.checked ? f.position : f.enabled))
    },
  }
}
