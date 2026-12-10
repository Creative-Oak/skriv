// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Helpers for the embed tests: the host test page (demo/host.html) and its
// `window.birk`, and what a save left behind.

import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test as base, expect, type Locator, type Page } from '@playwright/test'

export { expect }
export const MOD = 'ControlOrMeta'

export const ODT = 'files/odt/danish-municipal-letter.odt'
export const DOCX = 'files/docx/danish-municipal-letter.docx'

interface Birk {
  saves: {
    bytes: Uint8Array
    format: 'odt' | 'docx'
    info?: { session?: string; version?: string }
  }[]
  states: { dirty: boolean; saving: boolean; error: string | null }[]
  failSaves: boolean
  base: string
  connects: number
  dict: { words: string[]; added: string[]; removed: string[] }
  load(): Promise<unknown>
  handle: {
    destroy(): void
    save(): Promise<void>
    focus(): void
    setTheme(t: string): void
  } | null
  mount(over?: Record<string, unknown>, into?: HTMLElement): Promise<unknown>
  file(path: string): Promise<{ name: string; bytes: Uint8Array; format: string }>
}

declare global {
  interface Window {
    birk: Birk
  }
}

export class Host {
  readonly errors: string[] = []
  readonly requests: string[] = []
  readonly editor: Locator
  readonly root: Locator

  constructor(readonly page: Page) {
    this.editor = page.locator('#editor')
    this.root = page.locator('#editor .skriv-root')
    page.on('pageerror', (e) => this.errors.push(`pageerror: ${e.message}`))
    page.on('console', (m) => {
      if (m.type() === 'error') this.errors.push(`console.error: ${m.text()}`)
    })
    page.on('request', (r) => this.requests.push(new URL(r.url()).pathname))
  }

  /** Open the host page (query: `theme`, `reset`, `base`, `readonly`, `doc`); nothing is mounted yet. */
  async open(query = ''): Promise<void> {
    await this.page.goto(`/host.html${query ? `?${query}` : ''}`)
    await this.page.waitForFunction(() => !!window.birk)
  }

  /** Mount in #editor (opening `/host.html` first if not yet open) and wait until laid out. */
  async mount(over: Record<string, unknown> = {}, file = ODT): Promise<void> {
    if (this.page.url() === 'about:blank') await this.open()
    await this.page.evaluate(
      async ([o, f]) => {
        const doc = await window.birk.file(f as string)
        await window.birk.mount({ file: doc, ...(o as object) })
      },
      [over, file] as const,
    )
    await this.laidOut()
  }

  /** Open `/host.html` (if needed), mount in `#editor`, and focus the document. */
  async mountFocused(over: Record<string, unknown> = {}, file = ODT): Promise<void> {
    await this.mount(over, file)
    await this.focus()
  }

  async focus(): Promise<void> {
    await this.page.evaluate(() => window.birk.handle?.focus())
  }

  async save(): Promise<void> {
    await this.page.evaluate(() => window.birk.handle?.save())
  }

  async destroy(): Promise<void> {
    await this.page.evaluate(() => window.birk.handle?.destroy())
  }

  async laidOut(): Promise<void> {
    await expect(this.root.locator('.doc')).toBeVisible()
    await expect(this.root.locator('.page').first()).toBeVisible()
    await expect(this.root.locator('.flow p').first()).toHaveText(/\S/)
    await this.page.waitForFunction(
      () =>
        [...document.fonts].filter(
          (f) => /Liberation (Serif|Sans)/.test(f.family) && f.status === 'loaded',
        ).length >= 8,
    )
  }

  /** Whether IndexedDB (`skriv` › `meta`) holds a crash-recovery record for `docId`. */
  async hasStoredCopy(docId: string): Promise<boolean> {
    return this.page.evaluate(
      (id) =>
        new Promise<boolean>((ok) => {
          const req = indexedDB.open('skriv', 1)
          req.onerror = () => ok(false)
          req.onsuccess = () => {
            const db = req.result
            if (!db.objectStoreNames.contains('meta')) {
              db.close()
              return ok(false)
            }
            const get = db.transaction('meta', 'readonly').objectStore('meta').get(id)
            get.onsuccess = () => {
              db.close()
              ok(get.result !== undefined)
            }
            get.onerror = () => {
              db.close()
              ok(false)
            }
          }
        }),
      docId,
    )
  }

  /** The document's paragraphs as text. */
  async texts(): Promise<string[]> {
    return this.root.locator('.flow p, .flow h1, .flow h2, .flow h3').allTextContents()
  }

  /** Put the caret at the end of the first paragraph with some text and focus the document. */
  async caretAtEndOfText(): Promise<void> {
    const p = this.root.locator('.flow p', { hasText: /\S{4}/ }).first()
    const box = await p.boundingBox()
    if (!box) throw new Error('no paragraph to click')
    await this.page.mouse.click(box.x + 5, box.y + box.height / 2)
    await this.page.keyboard.press(`${MOD}+End`)
  }

  async saveCount(): Promise<number> {
    return this.page.evaluate(() => window.birk.saves.length)
  }

  /** The bytes of save number `i`, written to a temp file: the way to look inside them. */
  async savedFile(
    i: number,
  ): Promise<{ path: string; format: string; head: string; done(): void }> {
    const { b64, format } = await this.page.evaluate((n) => {
      const s = window.birk.saves[n]
      if (!s) throw new Error(`no save ${n}`)
      let bin = ''
      for (let k = 0; k < s.bytes.length; k += 0x8000)
        bin += String.fromCharCode(...s.bytes.subarray(k, k + 0x8000))
      return { b64: btoa(bin), format: s.format }
    }, i)
    const dir = mkdtempSync(join(tmpdir(), 'skriv-embed-'))
    const path = join(dir, `saved.${format}`)
    const buf = Buffer.from(b64, 'base64')
    writeFileSync(path, buf)
    return {
      path,
      format,
      head: buf.subarray(0, 2).toString('latin1'),
      done: () => rmSync(dir, { recursive: true }),
    }
  }
}

/** A file of the zip, as text. */
export function entry(zip: string, name: string): string {
  return execFileSync('unzip', ['-p', zip, name], { maxBuffer: 64 * 1024 * 1024 }).toString()
}

export const test = base.extend<{ host: Host }>({
  host: async ({ page }, use) => {
    await use(new Host(page))
  },
})
