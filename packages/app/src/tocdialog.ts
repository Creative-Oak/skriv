// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The "Table of Contents" dialog: insert or reconfigure a table of contents
// with title, heading depth (1-6), page numbers, leader style, font, sizes,
// colors, bold top-level headings, spacing, presets, and a live styled preview.

import type { Announce } from './a11y'
import type { DocumentMasterConfig, TocSettings } from './core-types'
import { bindModal } from './dialog'
import type { Editing } from './editing'
import type { Scope } from './scope'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), select:not(:disabled)'

type PresetStyle = Pick<
  TocSettings,
  | 'leader'
  | 'font'
  | 'title_size'
  | 'entry_size'
  | 'color'
  | 'title_color'
  | 'bold_top_level'
  | 'spacing'
>

const PRESETS: Record<string, PresetStyle> = {
  classic: {
    leader: 'dotted',
    font: 'Liberation Serif',
    title_size: 16,
    entry_size: 11,
    color: '',
    title_color: '',
    bold_top_level: true,
    spacing: 'normal',
  },
  modern: {
    leader: 'none',
    font: 'Liberation Sans',
    title_size: 16,
    entry_size: 10,
    color: '#374151',
    title_color: '#1f4f7a',
    bold_top_level: true,
    spacing: 'relaxed',
  },
  compact: {
    leader: 'dotted',
    font: '',
    title_size: 14,
    entry_size: 10,
    color: '',
    title_color: '',
    bold_top_level: false,
    spacing: 'compact',
  },
  minimal: {
    leader: 'solid',
    font: 'Liberation Sans',
    title_size: 14,
    entry_size: 10,
    color: '#5a6270',
    title_color: '#1a1d21',
    bold_top_level: false,
    spacing: 'normal',
  },
}

function previewFontFamily(font: string): string {
  if (font === 'Carlito') return 'Carlito, Calibri, system-ui, sans-serif'
  if (font === 'Liberation Sans') return 'Liberation Sans, system-ui, sans-serif'
  if (font === 'Caladea') return 'Caladea, Cambria, Georgia, serif'
  return 'Liberation Serif, Georgia, serif'
}

export function tocDialog(
  scope: Scope,
  announce: Announce,
  getEditing: () => Editing | null,
  fallback: () => void,
  getMaster?: () => DocumentMasterConfig | null,
): { open(configure?: boolean): void } {
  const $ = <T extends HTMLElement = HTMLElement>(id: string) => scope.$<T>(id)
  const dlg = $<HTMLDialogElement>('toc-dialog')
  const form = $<HTMLFormElement>('toc-form')
  const heading = $('toc-h')
  const hint = $('toc-hint')
  const previewEl = $('toc-preview')
  const titleInput = $<HTMLInputElement>('toc-title')
  const levelsSelect = $<HTMLSelectElement>('toc-levels')
  const leaderSelect = $<HTMLSelectElement>('toc-leader')
  const pagesCheck = $<HTMLInputElement>('toc-pages')
  const boldL1Check = $<HTMLInputElement>('toc-bold-l1')
  const fontSelect = $<HTMLSelectElement>('toc-font')
  const spacingSelect = $<HTMLSelectElement>('toc-spacing')
  const titleSizeSelect = $<HTMLSelectElement>('toc-title-size')
  const entrySizeSelect = $<HTMLSelectElement>('toc-entry-size')
  const titleColorCustom = $<HTMLInputElement>('toc-title-color-custom')
  const colorCustom = $<HTMLInputElement>('toc-color-custom')
  const removeBtn = $<HTMLButtonElement>('toc-remove')
  const okBtn = $<HTMLButtonElement>('toc-ok')
  const presetButtons = Array.from(
    $('toc-presets').querySelectorAll<HTMLButtonElement>('.style-preset-btn'),
  )
  const titleColorButtons = Array.from(
    $('toc-title-colors').querySelectorAll<HTMLButtonElement>('.swatch-btn'),
  )
  const colorButtons = Array.from(
    $('toc-colors').querySelectorAll<HTMLButtonElement>('.swatch-btn'),
  )

  let editingExisting = false
  let selectedTitleColor = ''
  let selectedColor = ''

  const bindSwatchGroup = (
    buttons: HTMLButtonElement[],
    custom: HTMLInputElement,
    setVal: (v: string) => void,
  ) => {
    const sync = (hex: string) => {
      const norm = hex.toLowerCase()
      setVal(norm)
      let matched = false
      for (const btn of buttons) {
        const hit = (btn.dataset.color ?? '').toLowerCase() === norm
        btn.setAttribute('aria-pressed', hit ? 'true' : 'false')
        if (hit) matched = true
      }
      if (norm && /^#[0-9a-f]{6}$/.test(norm)) custom.value = norm
      custom.classList.toggle('is-active', norm !== '' && !matched)
    }
    for (const btn of buttons) {
      btn.addEventListener('click', () => {
        sync(btn.dataset.color ?? '')
        updateUI()
      })
    }
    custom.addEventListener('input', () => {
      sync(custom.value)
      updateUI()
    })
    return sync
  }

  const setTitleColor = bindSwatchGroup(titleColorButtons, titleColorCustom, (v) => {
    selectedTitleColor = v
  })
  const setColor = bindSwatchGroup(colorButtons, colorCustom, (v) => {
    selectedColor = v
  })

  const modal = bindModal({
    scope,
    dialog: dlg,
    focusable: FOCUSABLE,
    cancelId: 'toc-cancel',
    restoreFocus: (opener) => {
      const ed = getEditing()
      if (ed) ed.focus()
      else if (opener) opener.focus()
      else fallback()
    },
  })

  const current = (): TocSettings => {
    const leader = leaderSelect.value
    const spacing = spacingSelect.value
    const ts = titleSizeSelect.value ? Number(titleSizeSelect.value) : null
    const es = entrySizeSelect.value ? Number(entrySizeSelect.value) : null
    return {
      title: titleInput.value.trim() || 'Table of Contents',
      levels: Math.max(1, Math.min(6, Number(levelsSelect.value) || 3)),
      show_pages: pagesCheck.checked,
      leader: leader === 'dashed' || leader === 'solid' || leader === 'none' ? leader : 'dotted',
      font: fontSelect.value,
      title_size: ts && Number.isFinite(ts) ? ts : null,
      entry_size: es && Number.isFinite(es) ? es : null,
      color: selectedColor,
      title_color: selectedTitleColor,
      bold_top_level: boldL1Check.checked,
      spacing: spacing === 'compact' || spacing === 'relaxed' ? spacing : 'normal',
    }
  }

  const syncPresets = (cfg: TocSettings) => {
    for (const btn of presetButtons) {
      const p = PRESETS[btn.dataset.preset ?? '']
      const match =
        !!p &&
        p.leader === cfg.leader &&
        p.font === cfg.font &&
        p.title_size === cfg.title_size &&
        p.entry_size === cfg.entry_size &&
        p.color === cfg.color &&
        p.title_color === cfg.title_color &&
        p.bold_top_level === cfg.bold_top_level &&
        p.spacing === cfg.spacing
      btn.setAttribute('aria-pressed', match ? 'true' : 'false')
    }
  }

  const renderPreview = (cfg: TocSettings) => {
    const doc = scope.document
    const ed = getEditing()
    const headings = (ed?.doc.outline ?? []).filter((h) => h.level <= cfg.levels)
    const sample1 = headings[0]?.text || '1. Executive Summary'
    const sample2 = headings[1]?.text || 'Background and Scope'
    const sample2L2 = headings[1] ? headings[1].level > 1 : true
    const pg1 = String((headings[0]?.page ?? 0) + 1)
    const pg2 = String((headings[1]?.page ?? 1) + 1)

    previewEl.style.fontFamily = previewFontFamily(cfg.font)
    previewEl.dataset.spacing = cfg.spacing

    const titleEl = doc.createElement('div')
    titleEl.className = 'toc-preview-title'
    titleEl.textContent = cfg.title
    titleEl.style.fontSize = `${Math.max(11, Math.min(18, (cfg.title_size ?? 16) * 0.85))}px`
    titleEl.style.color = cfg.title_color || cfg.color || '#1a1d21'

    const makeRow = (text: string, pg: string, isL2: boolean) => {
      const row = doc.createElement('div')
      row.className = `toc-preview-row${isL2 ? ' is-l2' : ''}`
      row.style.fontSize = `${Math.max(10, Math.min(14, (cfg.entry_size ?? 11) * 0.95))}px`
      row.style.color = cfg.color || '#1a1d21'
      if (!isL2 && cfg.bold_top_level) row.style.fontWeight = '700'

      const txt = doc.createElement('span')
      txt.className = 'toc-preview-text'
      txt.textContent = text
      row.append(txt)

      if (cfg.show_pages) {
        const ldr = doc.createElement('span')
        ldr.className = `toc-preview-leader is-${cfg.leader}`
        const num = doc.createElement('span')
        num.className = 'toc-preview-pg'
        num.textContent = pg
        row.append(ldr, num)
      }
      return row
    }

    previewEl.replaceChildren(
      titleEl,
      makeRow(sample1, pg1, false),
      makeRow(sample2, pg2, sample2L2),
    )
  }

  const updateUI = () => {
    const cfg = current()
    leaderSelect.disabled = !cfg.show_pages
    const ed = getEditing()
    const count = (ed?.doc.outline ?? []).filter((h) => h.level <= cfg.levels).length
    hint.textContent =
      count === 0
        ? `No headings (levels 1–${cfg.levels}) in the document yet. The table of contents will update when you add headings.`
        : count === 1
          ? `Found 1 heading in levels 1–${cfg.levels}.`
          : `Found ${count} headings in levels 1–${cfg.levels}.`
    syncPresets(cfg)
    renderPreview(cfg)
  }

  for (const btn of presetButtons) {
    btn.addEventListener('click', () => {
      const p = PRESETS[btn.dataset.preset ?? '']
      if (!p) return
      leaderSelect.value = p.leader
      fontSelect.value = p.font
      titleSizeSelect.value = p.title_size ? String(p.title_size) : ''
      entrySizeSelect.value = p.entry_size ? String(p.entry_size) : ''
      setTitleColor(p.title_color)
      setColor(p.color)
      boldL1Check.checked = p.bold_top_level
      spacingSelect.value = p.spacing
      updateUI()
    })
  }

  for (const el of [
    levelsSelect,
    leaderSelect,
    pagesCheck,
    boldL1Check,
    fontSelect,
    spacingSelect,
    titleSizeSelect,
    entrySizeSelect,
  ]) {
    el.addEventListener('change', updateUI)
  }
  titleInput.addEventListener('input', updateUI)

  removeBtn.addEventListener('click', () => {
    const ed = getEditing()
    if (!ed) return modal.close()
    ed.removeToc(performance.now())
    modal.close()
    announce('Table of contents removed')
  })

  form.addEventListener('submit', (e) => {
    e.preventDefault()
    const ed = getEditing()
    if (!ed) return modal.close()
    const cfg = current()
    if (editingExisting) {
      ed.configureToc(cfg, performance.now())
      announce('Table of contents updated')
    } else {
      ed.insertTocWith(cfg, performance.now())
      announce('Table of contents inserted')
    }
    modal.close()
  })

  return {
    open(configure = true) {
      const ed = getEditing()
      if (!ed || modal.isOpen) return
      const existing = ed.doc.tocSettings()
      editingExisting = configure && existing !== null
      const master = getMaster?.() ?? null
      const masterPreset = master?.tocPreset ? PRESETS[master.tocPreset] : undefined
      const cfg: TocSettings = existing ?? {
        title: 'Table of Contents',
        levels: 3,
        show_pages: true,
        leader: masterPreset?.leader ?? 'dotted',
        font: master?.font || masterPreset?.font || '',
        title_size: masterPreset?.title_size ?? null,
        entry_size: masterPreset?.entry_size ?? null,
        color: masterPreset?.color ?? '',
        title_color: master?.tocColor || master?.headingColor || masterPreset?.title_color || '',
        bold_top_level: masterPreset?.bold_top_level ?? false,
        spacing: masterPreset?.spacing ?? 'normal',
      }
      heading.textContent = editingExisting ? 'Table of Contents' : 'Insert Table of Contents'
      okBtn.textContent = editingExisting ? 'Apply' : 'Insert'
      removeBtn.hidden = !editingExisting
      titleInput.value = cfg.title
      levelsSelect.value = String(Math.max(1, Math.min(6, cfg.levels)))
      leaderSelect.value = cfg.leader || 'dotted'
      pagesCheck.checked = cfg.show_pages
      boldL1Check.checked = !!cfg.bold_top_level
      fontSelect.value = cfg.font || ''
      spacingSelect.value = cfg.spacing || 'normal'
      titleSizeSelect.value = cfg.title_size ? String(cfg.title_size) : ''
      entrySizeSelect.value = cfg.entry_size ? String(cfg.entry_size) : ''
      setTitleColor(cfg.title_color || '')
      setColor(cfg.color || '')
      updateUI()
      modal.open(() => titleInput)
    },
  }
}
