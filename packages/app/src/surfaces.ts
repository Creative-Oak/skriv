// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Text-input surfaces for the owned editor view: EditContext (Chromium) and
// a hidden textarea fallback (Firefox, Safari, or `?input=textarea`). Both
// hold the caret's paragraph so IME and autocorrect see real context, and
// share UTF-16 diffing (with surrogate-pair boundary guards) and edit commits.

import type { Outcome, Pos } from './core-types'
import type { Editing } from './editing'

/** UTF-16 offset in `text` → character offset (code points), and back. */
export function toChars(text: string, units: number): number {
  const end = Math.min(units, text.length)
  let count = 0
  for (let index = 0; index < end; count++) {
    index += (text.codePointAt(index) as number) > 0xffff ? 2 : 1
  }
  return count
}

export function toUnits(text: string, chars: number): number {
  let index = 0
  for (let count = 0; count < chars && index < text.length; count++) {
    index += (text.codePointAt(index) as number) > 0xffff ? 2 : 1
  }
  return index
}

/**
 * Common prefix and suffix lengths (in UTF-16 code units) between `old` and
 * `next`, adjusted so neither boundary ever splits a UTF-16 surrogate pair.
 */
export function diffUtf16(
  old: string,
  next: string,
  editStart = next.length,
): { pre: number; suf: number } {
  let pre = 0
  const minLen = Math.min(old.length, next.length)
  while (pre < minLen && pre < editStart && old.charCodeAt(pre) === next.charCodeAt(pre)) pre++
  if (pre > 0) {
    const prev = old.charCodeAt(pre - 1)
    if (prev >= 0xd800 && prev <= 0xdbff) pre--
  }
  let suf = 0
  const maxSuf = minLen - pre
  while (
    suf < maxSuf &&
    old.charCodeAt(old.length - 1 - suf) === next.charCodeAt(next.length - 1 - suf)
  )
    suf++
  if (suf > 0) {
    const oldStart = old.charCodeAt(old.length - suf)
    const nextStart = next.charCodeAt(next.length - suf)
    if ((oldStart >= 0xdc00 && oldStart <= 0xdfff) || (nextStart >= 0xdc00 && nextStart <= 0xdfff))
      suf--
  }
  return { pre, suf }
}

export interface Surface {
  readonly name: string
  /** The element that has the focus while editing. */
  readonly el: HTMLElement
  focus(): void
  /** Load the caret's paragraph and the selection into the surface. */
  sync(): void
  /** Tell the surface where the caret is on screen (IME windows). */
  place(caret: DOMRect): void
  /** Mirror our selection into the DOM (for assistive technology). */
  mirror(): void
  /** Take text, or stop taking it (a read-only document). */
  setEditable(on: boolean): void
  /** Detach the surface during editor teardown. */
  dispose(): void
}

export function domPoint(ed: Editing, pos: Pos): [Node, number] | null {
  const id = ed.doc.idOf(pos[0])
  const el = id ? ed.view.paraEls.get(id) : undefined
  if (!el) return null
  let best: [Node, number] | null = [el, 0]
  for (const span of el.querySelectorAll<HTMLElement>('.r')) {
    const s = Number(span.dataset.s)
    const t = span.firstChild
    if (!t) continue
    const text = t.textContent ?? ''
    const n = [...text].length
    if (pos[1] >= s && pos[1] <= s + n) best = [t, toUnits(text, pos[1] - s)]
    if (pos[1] < s + n) break
  }
  return best
}

function withTypingFlag(
  ed: Editing,
  surface: Surface,
  isTyping: boolean,
  inserted: string | null | undefined,
  ts: number,
  fn: () => void,
): void {
  ed.typing = isTyping
  try {
    fn()
    if (ed.typing && inserted === ' ' && ed.autoformatList(ts)) surface.sync()
  } finally {
    ed.typing = false
  }
}

/**
 * Commit an in-paragraph surface edit (delete `[a, b)`, insert `ins`) into the
 * core, keeping surface text/selection in sync or falling back to core state.
 */
function commitSurfaceEdit(
  ed: Editing,
  p: number,
  a: number,
  b: number,
  ins: string,
  nextText: string,
  selA: number,
  selB: number,
  ts: number,
  onSync: (text: string) => void,
  onReset: () => void,
): void {
  let out: Outcome | null = null
  if (b > a) out = ed.doc.delete([p, a], [p, b], ts)
  if (ins && (!out || out.ok)) out = ed.insertAt([p, a], ins, ts)
  if (out && ed.apply(out)) {
    if (ed.doc.text(p) !== nextText) {
      onReset()
      ed.select(out.caret)
      return
    }
    onSync(nextText)
    ed.anchor = [p, selA]
    ed.head = [p, selB]
    ed.draw()
  } else {
    onReset()
  }
}

export class EditContextSurface implements Surface {
  readonly name = 'EditContext'
  get el(): HTMLElement {
    return this.ed.host.flowEl
  }
  ec: EditContext
  para = -1
  text = ''
  /** An IME is composing (its text is not what the person typed, as the `%` menu reads it). */
  private ime = false

  constructor(readonly ed: Editing) {
    const flowEl = ed.host.flowEl
    this.ec = new EditContext()
    flowEl.editContext = ed.host.readOnly ? null : this.ec
    if (ed.host.readOnly) flowEl.setAttribute('aria-readonly', 'true')
    flowEl.tabIndex = 0
    flowEl.setAttribute('role', 'textbox')
    flowEl.setAttribute('aria-multiline', 'true')
    flowEl.setAttribute('aria-label', 'Dokumenttekst')
    flowEl.addEventListener('focus', () => this.mirror())
    this.ec.addEventListener('textupdate', (e) => this.onText(e as TextUpdateEvent))
    this.ec.addEventListener('textformatupdate', (e) => {
      const fs = (e as TextFormatUpdateEvent).getTextFormats()
      const f0 = fs[0]
      ed.composing = f0 ? [this.para, toChars(this.text, f0.rangeStart)] : null
      ed.draw(false)
    })
    this.ec.addEventListener('compositionstart', () => {
      this.ime = true
    })
    this.ec.addEventListener('compositionend', () => {
      this.ime = false
      ed.composing = null
      ed.draw(false)
      ed.host.onCompositionEnd?.()
    })
    this.ec.addEventListener('characterboundsupdate', (e) => {
      const ev = e as CharacterBoundsUpdateEvent
      const rects: DOMRect[] = []
      const base = ed.docRect()
      const geo = ed.doc.geo
      for (let u = ev.rangeStart; u < ev.rangeEnd; u++) {
        const c = ed.doc.locate(this.para, toChars(this.text, u))
        const c2 = ed.doc.locate(this.para, toChars(this.text, u + 1))
        if (c.length < 5 || c2.length < 5) continue
        const [pg, , x, y, h] = c as unknown as number[]
        const x2 = (c2[1] === c[1] ? (c2[2] as number) : (x as number) + 4) * geo.px
        rects.push(
          new DOMRect(
            base.left + (x as number) * geo.px,
            base.top + geo.pageTop(pg as number) + (y as number) * geo.px,
            Math.max(1, x2 - (x as number) * geo.px),
            (h as number) * geo.px,
          ),
        )
      }
      this.ec.updateCharacterBounds(ev.rangeStart, rects)
    })
  }

  setEditable(on: boolean): void {
    const flowEl = this.ed.host.flowEl
    flowEl.editContext = on ? this.ec : null
    if (on) flowEl.removeAttribute('aria-readonly')
    else flowEl.setAttribute('aria-readonly', 'true')
    if (on) {
      this.para = -1
      this.sync()
    }
  }

  dispose(): void {
    this.ed.host.flowEl.editContext = null
  }

  onText(e: TextUpdateEvent): void {
    withTypingFlag(this.ed, this, !!e.text && !this.ime, e.text, e.timeStamp, () => {
      const ed = this.ed
      if (ed.readOnly) {
        this.sync()
        return
      }
      const a = toChars(this.text, e.updateRangeStart)
      const b = toChars(this.text, e.updateRangeEnd)
      const sel = toChars(this.ec.text, e.selectionEnd)
      commitSurfaceEdit(
        ed,
        this.para,
        a,
        b,
        e.text,
        this.ec.text,
        sel,
        sel,
        e.timeStamp,
        (t) => {
          this.text = t
        },
        () => {
          this.para = -1
          this.sync()
        },
      )
    })
  }

  focus(): void {
    this.ed.host.flowEl.focus({ preventScroll: true })
  }

  sync(): void {
    const ed = this.ed
    if (ed.composing) return
    const p = ed.head[0]
    const text = ed.doc.text(p)
    if (p !== this.para) {
      this.ec.updateText(0, this.ec.text.length, text)
    } else if (text !== this.text) {
      const { pre, suf } = diffUtf16(this.text, text)
      this.ec.updateText(pre, this.text.length - suf, text.slice(pre, text.length - suf))
    }
    this.para = p
    this.text = text
    const a = ed.anchor[0] === p ? ed.anchor[1] : ed.head[1]
    this.ec.updateSelection(toUnits(text, a), toUnits(text, ed.head[1]))
  }

  place(caret: DOMRect): void {
    this.ec.updateControlBounds(this.ed.docRect())
    this.ec.updateSelectionBounds(caret)
  }

  mirror(): void {
    const flowEl = this.ed.host.flowEl
    if (flowEl.getRootNode() instanceof Document && flowEl.ownerDocument.activeElement !== flowEl)
      return
    const a = domPoint(this.ed, this.ed.anchor)
    const h = domPoint(this.ed, this.ed.head)
    if (!a || !h) return
    getSelection()?.setBaseAndExtent(a[0], a[1], h[0], h[1])
  }
}

export class TextareaSurface implements Surface {
  readonly name = 'textarea'
  get el(): HTMLElement {
    return this.ta
  }
  ta: HTMLTextAreaElement
  para = -1
  text = ''

  constructor(readonly ed: Editing) {
    const ta = ed.host.scope.document.createElement('textarea')
    this.ta = ta
    ta.className = 'input'
    ta.setAttribute('aria-label', 'Dokumenttekst ved markøren')
    ta.setAttribute('aria-multiline', 'true')
    ed.host.flowEl.setAttribute('role', 'document')
    ed.host.flowEl.setAttribute('aria-label', 'Dokumentets tekst')
    ta.spellcheck = false
    ta.readOnly = ed.host.readOnly
    ed.host.docEl.append(ta)
    ta.addEventListener('beforeinput', (e) => this.onBeforeInput(e))
    ta.addEventListener('input', (e) => this.onInput(e as InputEvent))
    ta.addEventListener('compositionstart', () => {
      if (!ed.collapsed() && ed.anchor[0] !== ed.head[0]) ed.deleteSelection(performance.now())
      ed.composing = [this.para, toChars(ta.value, ta.selectionStart)]
    })
    ta.addEventListener('compositionend', (e) => {
      ed.composing = null
      this.onInput(e as unknown as InputEvent)
      ed.host.onCompositionEnd?.()
    })
    ta.addEventListener('keydown', (e) => ed.onKey(e))
  }

  dispose(): void {
    this.ta.remove()
  }

  onBeforeInput(e: InputEvent): void {
    const ed = this.ed
    const t = e.inputType
    const ta = this.ta
    const atStart = ta.selectionStart === 0 && ta.selectionEnd === 0
    const atEnd = ta.selectionStart === ta.value.length && ta.selectionEnd === ta.value.length
    if (t === 'insertParagraph' || t === 'insertLineBreak') {
      e.preventDefault()
      ed.enter(e.timeStamp)
    } else if (
      !ed.collapsed() &&
      ed.anchor[0] !== ed.head[0] &&
      !e.isComposing &&
      t !== 'insertCompositionText'
    ) {
      e.preventDefault()
      if (t.startsWith('delete')) ed.deleteSelection(e.timeStamp)
      else if (e.data) ed.typeText(e.data, e.timeStamp)
    } else if (t === 'deleteContentBackward' && atStart && ed.collapsed()) {
      e.preventDefault()
      ed.backspace(e.timeStamp)
    } else if (t === 'deleteContentForward' && atEnd && ed.collapsed()) {
      e.preventDefault()
      ed.forwardDelete(e.timeStamp)
    }
  }

  onInput(e: InputEvent): void {
    withTypingFlag(
      this.ed,
      this,
      e.inputType === 'insertText' && !e.isComposing,
      e.data,
      e.timeStamp,
      () => this.input(e),
    )
  }

  private input(e: InputEvent): void {
    const ed = this.ed
    const ta = this.ta
    if (ed.readOnly) {
      this.sync()
      return
    }
    const old = this.text
    const now = ta.value
    if (now === old) {
      this.selectFromTextarea()
      return
    }
    const inserted = e.inputType === 'insertText' ? (e.data?.length ?? 0) : 0
    const { pre, suf } = diffUtf16(old, now, Math.max(0, ta.selectionStart - inserted))
    const a = toChars(old, pre)
    const b = toChars(old, old.length - suf)
    const ins = now.slice(pre, now.length - suf)
    const ts = e.timeStamp ?? performance.now()
    commitSurfaceEdit(
      ed,
      this.para,
      a,
      b,
      ins,
      now,
      toChars(now, ta.selectionStart),
      toChars(now, ta.selectionEnd),
      ts,
      (t) => {
        this.text = t
      },
      () => {
        this.para = -1
        this.sync()
      },
    )
  }

  setEditable(on: boolean): void {
    this.ta.readOnly = !on
    if (on) this.sync()
  }

  selectFromTextarea(): void {
    const ed = this.ed
    const p = this.para
    ed.anchor = [p, toChars(this.text, this.ta.selectionStart)]
    ed.head = [p, toChars(this.text, this.ta.selectionEnd)]
    ed.draw()
  }

  focus(): void {
    this.ta.focus({ preventScroll: true })
    this.sync()
  }

  sync(): void {
    const ed = this.ed
    if (ed.composing) return
    const p = ed.head[0]
    const text = ed.doc.text(p)
    if (p !== this.para || text !== this.ta.value) {
      this.ta.value = text
      this.para = p
    }
    this.text = text
    const a = ed.anchor[0] === p ? ed.anchor[1] : ed.head[1]
    const [s, e] = [toUnits(text, a), toUnits(text, ed.head[1])]
    this.ta.setSelectionRange(Math.min(s, e), Math.max(s, e), s <= e ? 'forward' : 'backward')
  }

  place(caret: DOMRect): void {
    const r = this.ed.docRect()
    this.ta.style.left = `${caret.left - r.left}px`
    this.ta.style.top = `${caret.top - r.top}px`
    this.ta.style.height = `${caret.height}px`
  }

  mirror(): void {}
}
