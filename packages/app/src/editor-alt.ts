// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Picture file insertion and the inline alternative-text / size editor panel.

import type { Announce } from './a11y'
import type { Doc, PageImage, Pos } from './core'
import type { Editing } from './editing'
import { isPictureFile, MAX_PICTURE_BYTES } from './pictures'

const CM = 72 / 2.54
const cm = (pt: number) => `${Math.round((pt / CM) * 100) / 100}`

export interface AltPictureDeps {
  announce: Announce
  note(msg: string): void
  getDoc(): Doc | null
  getEditing(): Editing | null
  isReadOnly(): boolean
  isDestroyed(): boolean
  isDead(): boolean
  closeMenus(): void
  ui: {
    altEditor: HTMLElement
    altText: HTMLTextAreaElement
    altSave: HTMLButtonElement
    altCancel: HTMLButtonElement
    picW: HTMLInputElement
    picH: HTMLInputElement
    picKeep: HTMLInputElement
    pictureInput: HTMLInputElement
  }
}

export class AltPictureController {
  private target: PageImage | null = null

  constructor(private readonly d: AltPictureDeps) {
    const { ui } = d
    ui.pictureInput.addEventListener('change', () => {
      const files = [...(ui.pictureInput.files ?? [])]
      ui.pictureInput.value = ''
      void this.insertFiles(files, null)
    })

    for (const [from, to] of [
      [ui.picW, ui.picH],
      [ui.picH, ui.picW],
    ] as const) {
      from.addEventListener('input', () => {
        const t = this.target
        const v = Number(from.value)
        if (!t || !ui.picKeep.checked || !(v > 0)) return
        const ratio = from === ui.picW ? t.h / t.w : t.w / t.h
        to.value = `${Math.round(v * ratio * 100) / 100}`
      })
      from.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') {
          e.preventDefault()
          this.save()
        } else if (e.key === 'Escape') {
          e.preventDefault()
          this.close(true)
        }
      })
    }

    ui.altSave.addEventListener('click', () => this.save())
    ui.altCancel.addEventListener('click', () => this.close(true))
    ui.altText.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        this.close(true)
      } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
        e.preventDefault()
        this.save()
      }
    })
  }

  get isOpen(): boolean {
    return !this.d.ui.altEditor.hidden
  }

  /**
   * Insert image files at `at` (or the caret), guarding against destroy, core
   * crash, document switch, or read-only change across each file read await.
   */
  async insertFiles(files: File[], at: Pos | null): Promise<void> {
    const ed = this.d.getEditing()
    const targetDoc = this.d.getDoc()
    if (!ed || !targetDoc || this.d.isReadOnly() || this.d.isDestroyed() || this.d.isDead()) return
    let place = at
    let last: PageImage | null = null
    for (const f of files) {
      if (f.size > MAX_PICTURE_BYTES) {
        this.d.note(`«${f.name}» er for stort. Billeder må højst fylde 20 MB.`)
        continue
      }
      if (!isPictureFile(f)) {
        this.d.note(
          `«${f.name}» er ikke et billede, skriv kan indsætte. Brug PNG, JPEG, GIF, WebP eller SVG.`,
        )
        continue
      }
      const bytes = new Uint8Array(await f.arrayBuffer())
      if (
        this.d.isDestroyed() ||
        this.d.isDead() ||
        this.d.isReadOnly() ||
        this.d.getDoc() !== targetDoc ||
        this.d.getEditing() !== ed
      )
        return
      const pic = ed.insertPicture(bytes, place, performance.now())
      place = null
      if (pic) last = pic
    }
    if (last) this.open(false)
    else ed.focus()
  }

  open(size = false): void {
    const pic = this.d.getEditing()?.selectedPicture()
    if (!pic || this.d.isReadOnly()) return
    this.d.closeMenus()
    const { ui } = this.d
    this.target = pic.im
    ui.altText.value = pic.im.alt
    ui.picW.value = cm(pic.im.w)
    ui.picH.value = cm(pic.im.h)
    ui.picKeep.checked = true
    ui.altEditor.hidden = false
    if (size) {
      ui.picW.focus()
      ui.picW.select()
    } else {
      ui.altText.focus()
      ui.altText.setSelectionRange(ui.altText.value.length, ui.altText.value.length)
    }
  }

  close(refocus: boolean): void {
    const { ui } = this.d
    if (ui.altEditor.hidden) return
    ui.altEditor.hidden = true
    this.target = null
    if (refocus) this.d.getEditing()?.focus()
  }

  save(): void {
    const t = this.target
    const ed = this.d.getEditing()
    if (!t || !ed) return
    const { ui } = this.d
    const w = Number(ui.picW.value)
    const h = Number(ui.picH.value)
    const ok = (v: number) => v >= 0.1 && v <= 100
    if (!ok(w) || !ok(h)) {
      this.d.announce('Størrelsen skal være mellem 0,1 og 100 cm')
      ;(ok(w) ? ui.picH : ui.picW).focus()
      return
    }
    if (ui.picW.value !== cm(t.w) || ui.picH.value !== cm(t.h))
      ed.resizePicture(t, w * CM, h * CM, performance.now())
    if (ui.altText.value !== t.alt) ed.setPictureAlt(t, ui.altText.value, performance.now())
    this.close(true)
  }
}
