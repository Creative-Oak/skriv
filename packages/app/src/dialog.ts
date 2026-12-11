// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Shared modal `<dialog>` lifecycle: Safari/WebKit radio-aware Tab trapping,
// backdrop click close, `[data-close]` and cancel wiring, and focus restoration
// on close. Also holds shared cm-field formatting used by paragraph/page setup.

import type { Scope } from './scope'

const DEFAULT_FOCUSABLE =
  'button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])'

/** Visible in the page (not inside `[hidden]`, and has layout boxes). */
export const isShown = (el: Element | null): el is HTMLElement =>
  !!el && !el.closest('[hidden]') && el.getClientRects().length > 0

/**
 * Tab inside a modal dialog: step through `items` ourselves and wrap at both
 * ends. The browser's own order cannot be trusted to stay inside: Safari skips
 * buttons unless the user has turned on "Press Tab to highlight each item", so
 * from the last field it leaves the dialog even though a button follows.
 */
export function trapTab(e: KeyboardEvent, dlg: HTMLElement, items: HTMLElement[]): void {
  const list = items.filter(isShown)
  if (list.length === 0) return
  e.preventDefault()
  const at = list.indexOf(dlg.ownerDocument.activeElement as HTMLElement)
  const step = e.shiftKey ? -1 : 1
  const next = at < 0 ? (e.shiftKey ? list.length - 1 : 0) : (at + step + list.length) % list.length
  list[next]?.focus()
}

/**
 * Filter a dialog's focusable elements so each radio group contributes only
 * its checked radio (or the first radio in the group if none is checked).
 */
function filterRadios(items: HTMLElement[]): HTMLElement[] {
  const checked = new Set<string>()
  for (const el of items) {
    if (el instanceof HTMLInputElement && el.type === 'radio' && el.name && el.checked) {
      checked.add(el.name)
    }
  }
  const seenUnchecked = new Set<string>()
  return items.filter((el) => {
    if (!(el instanceof HTMLInputElement) || el.type !== 'radio' || !el.name) return true
    if (checked.has(el.name)) return el.checked
    if (seenUnchecked.has(el.name)) return false
    seenUnchecked.add(el.name)
    return true
  })
}

export interface ModalOptions {
  scope: Scope
  dialog: HTMLDialogElement
  /** Selector for Tab-trapped elements. */
  focusable?: string
  /** Optional unprefixed id of a cancel button in addition to `[data-close]`. */
  cancelId?: string
  /** Where focus returns after close when opener is gone (or editor should take focus). */
  restoreFocus(opener: HTMLElement | null): void
  /** Cleanup hook invoked when the dialog closes. */
  onClose?(): void
}

export interface Modal {
  /** Open the modal, capturing the active element as opener and focusing `focusTarget`. */
  open(focusTarget?: () => HTMLElement | null): void
  /** Close the modal if open. */
  close(): void
  readonly isOpen: boolean
}

/**
 * Wire standard modal behavior onto a `<dialog>` element: Tab trapping (with
 * Safari button support and radio-group collapsing), backdrop click to close,
 * `[data-close]` / `.dialog-x` / optional cancel button, and focus restoration.
 */
export function bindModal(opts: ModalOptions): Modal {
  const { scope, dialog } = opts
  const selector = opts.focusable ?? DEFAULT_FOCUSABLE
  let opener: HTMLElement | null = null
  let pendingClose = false

  const finishClose = () => {
    if (!pendingClose || dialog.open || scope.isDisposed) return
    pendingClose = false
    const prev = opener
    opener = null
    opts.onClose?.()
    opts.restoreFocus(prev?.isConnected && isShown(prev) ? prev : null)
  }
  const close = () => {
    if (!dialog.open) return
    dialog.close()
    finishClose()
  }

  dialog.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab') return
    const items = filterRadios(
      [...dialog.querySelectorAll<HTMLElement>(selector)].filter((el) => !el.closest('[hidden]')),
    )
    trapTab(e, dialog, items)
  })

  dialog.addEventListener('click', (e) => {
    if (e.target === dialog) close()
  })

  for (const btn of dialog.querySelectorAll('[data-close], .dialog-x')) {
    btn.addEventListener('click', close)
  }
  if (opts.cancelId) {
    scope.find(opts.cancelId)?.addEventListener('click', close)
  }

  dialog.addEventListener('close', finishClose)
  dialog.addEventListener('cancel', (event) => {
    if (event.defaultPrevented) return
    event.preventDefault()
    close()
  })

  return {
    open(focusTarget) {
      if (dialog.open) return
      opener = scope.document.activeElement as HTMLElement | null
      dialog.showModal()
      pendingClose = true
      const target = focusTarget?.() ?? dialog.querySelector<HTMLElement>('[data-close]')
      target?.focus()
    },
    close,
    get isOpen() {
      return dialog.open
    },
  }
}

/** Centimetres to text as Danish writes them (comma, no trailing zeros). */
export const formatCm = (v: number): string => `${Math.round(v * 1000) / 1000}`.replace('.', ',')

/** Parse a Danish/English decimal number input (`""` -> null, invalid -> NaN). */
export function readDecimal(raw: string): number | null {
  const s = raw.trim().replace(',', '.')
  if (s === '') return null
  return Number(s)
}
