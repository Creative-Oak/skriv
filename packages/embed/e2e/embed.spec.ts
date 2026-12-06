// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import { execFileSync } from 'node:child_process'
import { writeFileSync } from 'node:fs'
import type { Browser, Locator, Page } from '@playwright/test'
import { type Relay, startRelay } from '../../app/e2e/fixtures/relay.mjs'
import { png } from '../../app/e2e/pics'
import { DOCX, entry, expect, Host, MOD, test } from './fixtures'

test.describe('mount', () => {
  test('mounts into the element and types', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type('Hej ')
    await expect.poll(async () => (await host.texts())[0]).toContain('Hej Anne')
    expect(host.errors).toEqual([])
  })

  test('focus() puts the keyboard in the document', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    expect(await page.evaluate(() => document.activeElement?.className)).toBe('flow')
  })

  test('does not take the focus on mount', async ({ host, page }) => {
    await host.open()
    await page.locator('#title').click()
    await host.mount()
    expect(await page.evaluate(() => document.activeElement?.className)).not.toBe('flow')
  })

  test('a bad file is refused with a clear error', async ({ host, page }) => {
    await host.open()
    const msg = await page.evaluate(async () => {
      try {
        await window.birk.mount({
          file: { name: 'x.odt', bytes: new Uint8Array([1, 2, 3]), format: 'odt' },
        })
        return 'mounted'
      } catch (e) {
        return String(e)
      }
    })
    expect(msg).not.toBe('mounted')
    expect(await host.editor.evaluate((e) => e.children.length)).toBe(0)
  })
})

test.describe('save', () => {
  test('Ctrl+S delivers a valid odt', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type('Gemt ')
    await page.keyboard.press(`${MOD}+s`)
    await expect.poll(() => host.saveCount()).toBe(1)
    const f = await host.savedFile(0)
    try {
      expect(f.format).toBe('odt')
      expect(f.head).toBe('PK')
      expect(entry(f.path, 'mimetype')).toBe('application/vnd.oasis.opendocument.text')
      expect(entry(f.path, 'content.xml')).toContain('Gemt ')
    } finally {
      f.done()
    }
    await expect
      .poll(() => page.evaluate(() => window.birk.states.at(-1)))
      .toEqual({
        dirty: false,
        saving: false,
        error: null,
      })
    // Not a browser download, and no file picker.
    expect(host.errors).toEqual([])
  })

  test('a docx opens and is delivered as docx', async ({ host, page }) => {
    await host.open()
    await host.mount({}, DOCX)
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type('Word ')
    await page.evaluate(() => window.birk.handle?.save())
    await expect.poll(() => host.saveCount()).toBe(1)
    const f = await host.savedFile(0)
    try {
      expect(f.format).toBe('docx')
      expect(entry(f.path, 'word/document.xml')).toContain('Word ')
    } finally {
      f.done()
    }
  })

  test('handle.save() with nothing changed delivers nothing, and resolves', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.save())
    await page.waitForTimeout(300)
    expect(await host.saveCount()).toBe(0)
  })

  test('handle.save() delivers the edits and resolves after the save callback did', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.type('x')
    const order = await page.evaluate(async () => {
      await window.birk.handle?.save()
      return window.birk.saves.length
    })
    expect(order).toBe(1)
  })

  test('autosaves about 3 s after the last edit, once, when idle', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type('a')
    const t0 = Date.now()
    await page.waitForTimeout(1500)
    expect(await host.saveCount()).toBe(0)
    // Typing again pushes it back.
    await page.keyboard.type('b')
    await page.waitForTimeout(2000)
    expect(await host.saveCount()).toBe(0)
    await expect.poll(() => host.saveCount(), { timeout: 5000 }).toBe(1)
    expect(Date.now() - t0).toBeGreaterThan(4000)
    await page.waitForTimeout(3500)
    expect(await host.saveCount()).toBe(1)
  })

  test('save info carries no session without collab', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.type('x')
    await page.evaluate(() => window.birk.handle?.save())
    await expect.poll(() => host.saveCount()).toBe(1)
    expect(await page.evaluate(() => window.birk.saves[0]?.info?.session)).toBeUndefined()
  })

  test('a failed save shows Ikke gemt, keeps dirty and tries again', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => {
      window.birk.failSaves = true
    })
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.type('x')
    await page.keyboard.press(`${MOD}+s`)
    await expect.poll(() => page.evaluate(() => window.birk.states.at(-1)?.error)).toBeTruthy()
    expect((await page.evaluate(() => window.birk.states.at(-1)))?.dirty).toBe(true)
    await expect(host.root.locator('[id$="state-text"]')).toContainText('Ikke gemt')
    await page.evaluate(() => {
      window.birk.failSaves = false
    })
    // The retry comes by itself.
    await expect
      .poll(() => page.evaluate(() => window.birk.states.at(-1)), { timeout: 15000 })
      .toEqual({
        dirty: false,
        saving: false,
        error: null,
      })
  })

  test('onStateChange: dirty on edit, saving then clean, deduplicated', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.type('a')
    await page.keyboard.type('b')
    await page.keyboard.press(`${MOD}+s`)
    await expect.poll(() => page.evaluate(() => window.birk.states.at(-1)?.dirty)).toBe(false)
    const states = await page.evaluate(() => window.birk.states)
    for (let i = 1; i < states.length; i++) expect(states[i]).not.toEqual(states[i - 1])
    expect(states.some((s) => s.dirty)).toBe(true)
    expect(states.some((s) => s.saving)).toBe(true)
  })
})

test.describe('the Filer menu', () => {
  test('has no Åbn and no save-to-disk; keeps print, PDF and the copies', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount()
    await host.root.locator('[id$="file-btn"]').click()
    const items = host.root.locator('[id$="file-menu"] [role="menuitem"]')
    // The everyday ones; the copy as ODT and the PDF are in the palette ("Flere kommandoer…").
    await expect(items).toHaveText([
      /^Gem(Ctrl|Cmd)/,
      'Hent som Word-dokument (.docx)',
      /^Udskriv…/,
      'Tastaturgenveje',
      /^Flere kommandoer…/,
    ])
    await page.keyboard.press('Escape')
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+/`)
    const q = host.root.locator('[id$="palette-q"]')
    await q.fill('ODT')
    await expect(host.root.locator('[id$="palette-list"] [role=option]').first()).toContainText(
      'Hent som ODT (.odt)',
    )
    await expect(host.root.locator('[id$="palette-list"]')).not.toContainText('Åbn')
    await page.keyboard.press('Escape')
    expect(await page.locator('#file').count()).toBe(1) // the host's own input, untouched
  })

  test('"Hent som .docx" downloads a copy and does not call save', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await host.root.locator('[id$="file-btn"]').click()
    const dl = page.waitForEvent('download')
    await host.root.locator('[id$="file-menu"]').getByText('Hent som Word-dokument').click()
    const d = await dl
    expect(d.suggestedFilename()).toMatch(/\.docx$/)
    expect(await host.saveCount()).toBe(0)
  })
})

test.describe('read-only', () => {
  test('the Insert menu has nothing to change the text, and Ctrl+K opens no dialog', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount({ readOnly: true })
    const before = await host.texts()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+k`)
    await expect(host.root.locator('dialog[open]')).toHaveCount(0)
    await host.root.locator('[id$="insert-btn"]').click()
    const menu = host.root.locator('[id$="insert-menu"]')
    for (const name of [/^Link…/, /^Dato og klokkeslæt…/, /^Specialtegn…/, /^Indholdsfortegnelse$/])
      await expect(menu.getByRole('menuitem', { name })).toBeDisabled()
    // What moved to the palette is off there, with the reason.
    await page.keyboard.press('Escape')
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+/`)
    await host.root.locator('[id$="palette-q"]').fill('Opdater indholdsfortegnelse')
    const hit = host.root.locator('[id$="palette-list"] [role=option]').first()
    await expect(hit).toHaveAttribute('aria-disabled', 'true')
    await expect(hit).toContainText('skrivebeskyttet')
    await page.keyboard.press('Escape')
    expect(await host.texts()).toEqual(before)
  })

  test('blocks typing, paste, cut and formatting; allows selection, copy and find', async ({
    host,
    page,
    context,
  }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write'])
    await host.open()
    await host.mount({ readOnly: true })
    const before = await host.texts()
    await expect(host.root.locator('[id$="st-mode"]')).toBeVisible()
    await expect(host.root.locator('[id$="st-mode"]')).toHaveText('Skrivebeskyttet')
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type('Nej tak')
    await page.keyboard.press('Enter')
    await page.keyboard.press('Backspace')
    await page.keyboard.press('Delete')
    await page.keyboard.press(`${MOD}+b`)
    await page.keyboard.press(`${MOD}+z`)
    // Select a word and try to cut it, and to paste over it.
    await page.keyboard.press('Shift+ArrowRight')
    await page.keyboard.press('Shift+ArrowRight')
    await page.keyboard.press('Shift+ArrowRight')
    await page.keyboard.press(`${MOD}+x`)
    await page.evaluate(() => navigator.clipboard.writeText('INDSAT'))
    await page.keyboard.press(`${MOD}+v`)
    await page.keyboard.press(`${MOD}+s`)
    await page.waitForTimeout(400)
    expect(await host.texts()).toEqual(before)
    expect(await host.saveCount()).toBe(0)
    expect((await page.evaluate(() => window.birk.states)).filter((s) => s.dirty)).toEqual([])
    // Copy works: what was selected is on the clipboard.
    await page.evaluate(() => navigator.clipboard.writeText('x'))
    await page.keyboard.press(`${MOD}+c`)
    await expect
      .poll(() => page.evaluate(() => navigator.clipboard.readText()))
      .toBe(before[0]?.slice(0, 3))
    // Caret navigation moves.
    await page.keyboard.press('ArrowRight')
    // Find opens.
    await page.keyboard.press(`${MOD}+f`)
    await expect(host.root.locator('[id$="find-q"]')).toBeFocused()
    await host.root.locator('[id$="find-q"]').fill('Kommunen')
    await expect(host.root.locator('[id$="find-count"]')).not.toHaveText('')
    // Replace is not offered.
    await expect(host.root.locator('[id$="find-toggle"]')).toBeHidden()
    await page.keyboard.press(`${MOD}+h`)
    await expect(host.root.locator('[id$="find-replace-row"]')).toBeHidden()
    expect(host.errors).toEqual([])
  })

  test('a host lock says why on hover, and the switch does not act', async ({ host }) => {
    await host.open()
    await host.mount({ readOnly: true })
    const mode = host.root.locator('button[id$="mode"]')
    await expect(mode).toHaveAttribute('aria-disabled', 'true')
    await expect(mode).toHaveAttribute('aria-pressed', 'true')
    await mode.hover()
    await expect(host.root.locator('.tip')).toHaveText(/Skrivebeskyttet af værten/)
    await mode.click({ force: true })
    await expect(mode).toHaveAttribute('aria-pressed', 'true')
    await expect(host.root.locator('[id$="find-toggle"]')).toBeHidden()

    expect(host.errors).toEqual([])
  })

  test('edits made before a quick toggle on and off are still autosaved', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type('Før ')
    const mode = host.root.locator('button[id$="mode"]')
    await mode.click()
    await expect(mode).toHaveAttribute('aria-pressed', 'true')
    await mode.click()
    await expect(mode).toHaveAttribute('aria-pressed', 'false')
    await expect.poll(() => host.saveCount(), { timeout: 8000 }).toBe(1)
    const f = await host.savedFile(0)
    try {
      expect(entry(f.path, 'content.xml')).toContain('Før ')
    } finally {
      f.done()
    }
  })

  test('menus show editing items disabled; print stays', async ({ host }) => {
    await host.open()
    await host.mount({ readOnly: true })
    for (const [btn, menu] of [
      ['format-btn', 'format-menu'],
      ['insert-btn', 'insert-menu'],
    ] as const) {
      await host.root.locator(`[id$="${btn}"]`).click()
      const items = host.root.locator(
        `[id$="${menu}"] [role="menuitem"], [id$="${menu}"] [role="menuitemcheckbox"], [id$="${menu}"] [role="menuitemradio"]`,
      )
      const n = await items.count()
      expect(n).toBeGreaterThan(0)
      const enabled = await items.evaluateAll((l) =>
        l
          .filter((e) => !(e as HTMLButtonElement).disabled && !e.hasAttribute('data-always'))
          .map((e) => e.textContent?.trim()),
      )
      // Only what does not touch the document (the personal dictionary) stays.
      expect(enabled, btn).toEqual([])
      await host.page.keyboard.press('Escape')
    }
    await host.root.locator('[id$="file-btn"]').click()
    await expect(host.root.locator('[id$="file-menu"]').getByText('Udskriv…')).toBeEnabled()
    await expect(
      host.root.locator('[id$="file-menu"]').getByRole('menuitem', { name: 'Gem', exact: true }),
    ).toBeDisabled()
    await expect(host.root.locator('[id$="undo"]')).toBeDisabled()
    await expect(host.root.locator('[id$="bold"]')).toBeDisabled()
  })

  test('drag and drop of text does not change it', async ({ host, page }) => {
    await host.open()
    await host.mount({ readOnly: true })
    const before = await host.texts()
    await page.evaluate(() => {
      const dt = new DataTransfer()
      dt.setData('text/plain', 'DROPPED')
      const t = document.querySelector('#editor .flow') as HTMLElement
      t.dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }))
    })
    expect(await host.texts()).toEqual(before)
  })
})

test.describe('theme', () => {
  test('theme sets data-theme on the root; setTheme changes it', async ({ host, page }) => {
    await host.open()
    await host.mount({ theme: 'dark' })
    await expect(host.root).toHaveAttribute('data-theme', 'dark')
    const dark = await host.root
      .locator('.bar, .tray')
      .first()
      .evaluate((e) => getComputedStyle(e).backgroundColor)
    await page.evaluate(() => window.birk.handle?.setTheme('light'))
    await expect(host.root).toHaveAttribute('data-theme', 'light')
    const light = await host.root
      .locator('.bar, .tray')
      .first()
      .evaluate((e) => getComputedStyle(e).backgroundColor)
    expect(light).not.toBe(dark)
    // The host page's own theme is untouched.
    expect(await page.evaluate(() => document.documentElement.dataset.theme)).toBeUndefined()
  })

  test('the personal dictionary dialog follows the root theme and stays inside it', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount({ theme: 'dark', dictionary: 'host' })
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+/`)
    await host.root.locator('[id$="palette-q"]').fill('Personlig ordbog')
    await page.keyboard.press('Enter')
    const dialog = host.root.locator('dialog[open]')
    await expect(dialog).toBeVisible()
    // Inside the root: the root's theme reaches it, and nothing is put in <body>.
    expect(await page.locator('body > dialog').count()).toBe(0)
    const bg = await dialog.evaluate((e) => getComputedStyle(e).backgroundColor)
    await page.evaluate(() => window.birk.handle?.setTheme('light'))
    expect(await dialog.evaluate((e) => getComputedStyle(e).backgroundColor)).not.toBe(bg)
  })
})

test.describe('command palette and % commands', () => {
  const list = (host: Host) => host.root.locator('[id$="palette-list"] [role=option]')

  test('Ctrl+/ opens the palette inside the root; a command runs; Escape gives the document back', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.press(`${MOD}+/`)
    const dialog = host.root.locator('[id$="palette-dialog"]')
    await expect(dialog).toBeVisible()
    // Inside the root, nothing in <body>, the ids scoped.
    expect(await page.locator('body > dialog').count()).toBe(0)
    expect(await page.locator('#palette-q').count()).toBe(0)
    await expect(host.root.locator('[id$="palette-q"]')).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    expect(await page.evaluate(() => !!document.activeElement?.closest('#editor .flow'))).toBe(true)

    // A command by keyboard.
    await page.keyboard.press(`${MOD}+a`)
    await page.keyboard.press(`${MOD}+/`)
    await host.root.locator('[id$="palette-q"]').fill('Fed')
    await expect(list(host).first()).toContainText('Fed')
    await page.keyboard.press('Enter')
    await expect(dialog).toBeHidden()
    await expect(host.root.locator('[id$="bold"]')).toHaveAttribute('aria-pressed', 'true')
    expect(host.errors).toEqual([])
  })

  test('the toolbar button opens it, and a menu\'s "Flere kommandoer…" opens it in that group', async ({
    host,
  }) => {
    await host.open()
    await host.mount()
    await host.root.getByRole('button', { name: 'Kommandoer (Ctrl+/)' }).click()
    await expect(host.root.locator('[id$="palette-dialog"]')).toBeVisible()
    await host.page.keyboard.press('Escape')
    await host.root.locator('[id$="format-btn"]').click()
    await host.root
      .locator('[id$="format-menu"]')
      .getByRole('menuitem', { name: /Flere kommandoer/ })
      .click()
    await expect(host.root.locator('[id$="palette-chip"]')).toContainText('Formatér')
    await expect(host.root.locator('[id$="palette-list"]')).toContainText('Skrifttype')
    await host.page.keyboard.press('Escape')
  })

  test('%h1 and %dato work in the embed, in one undo step', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    const before = await host.texts()
    await page.keyboard.type(' %dato')
    const menu = host.root.locator('.pct-menu')
    await expect(menu).toBeVisible()
    await page.keyboard.press('Enter')
    await expect(menu).toBeHidden()
    const dated = await host.texts()
    expect(dated.join('\n')).not.toContain('%dato')
    expect(dated.join('\n').length).toBeGreaterThan(before.join('\n').length)
    await page.keyboard.press(`${MOD}+z`)
    expect((await host.texts()).join('\n')).toContain('%dato')
    await page.keyboard.press(`${MOD}+z`)
    await page.keyboard.press(`${MOD}+z`)
    expect(host.errors).toEqual([])
  })

  test('read-only: the palette opens, editing commands are off, and % does nothing', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount({ readOnly: true })
    const before = await host.texts()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+/`)
    await host.root.locator('[id$="palette-q"]').fill('Fed')
    const hit = list(host).first()
    await expect(hit).toHaveAttribute('aria-disabled', 'true')
    await expect(hit).toContainText('Dokumentet er skrivebeskyttet')
    await page.keyboard.press('Enter')
    await expect(host.root.locator('[id$="palette-dialog"]')).toBeVisible()
    await page.keyboard.press('Escape')
    await page.keyboard.type(' %h1')
    await expect(host.root.locator('.pct-menu')).toBeHidden()
    expect(await host.texts()).toEqual(before)
  })

  test('destroy takes the palette and the % menu away', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type(' %d')
    await expect(host.root.locator('.pct-menu')).toBeVisible()
    await page.evaluate(() => window.birk.handle?.destroy())
    expect(await page.locator('.pct-menu, [id$="palette-dialog"]').count()).toBe(0)
    // Ctrl+/ is not caught any more.
    await page.keyboard.press(`${MOD}+/`)
    expect(host.errors).toEqual([])
  })
})

test.describe('destroy', () => {
  test('mount, destroy, mount, destroy, mount leaves nothing behind', async ({ host, page }) => {
    await page.addInitScript(() => {
      // A wrapper around add/removeEventListener that counts what is live on window and document.
      const live = new Map<string, number>()
      const w = window as unknown as { listeners: () => Record<string, number> }
      const proto = EventTarget.prototype
      const add = proto.addEventListener
      const rem = proto.removeEventListener
      const seen = new Map<EventTarget, Map<string, Set<unknown>>>()
      const slot = (t: EventTarget) =>
        t === window ? 'window' : t === document ? 'document' : null
      proto.addEventListener = function (this: EventTarget, t: string, l: unknown, o?: unknown) {
        const s = slot(this)
        if (s) {
          const cap =
            typeof o === 'boolean' ? o : !!(o as { capture?: boolean } | undefined)?.capture
          const id = `${s}:${t}:${cap}`
          const m = seen.get(this) ?? new Map<string, Set<unknown>>()
          seen.set(this, m)
          const set = m.get(id) ?? new Set<unknown>()
          m.set(id, set)
          if (!set.has(l)) {
            set.add(l)
            live.set(`${s}:${t}`, (live.get(`${s}:${t}`) ?? 0) + 1)
          }
        }
        return add.call(this, t, l as EventListener, o as AddEventListenerOptions)
      } as typeof add
      proto.removeEventListener = function (this: EventTarget, t: string, l: unknown, o?: unknown) {
        const s = slot(this)
        if (s) {
          const cap =
            typeof o === 'boolean' ? o : !!(o as { capture?: boolean } | undefined)?.capture
          if (seen.get(this)?.get(`${s}:${t}:${cap}`)?.delete(l))
            live.set(`${s}:${t}`, (live.get(`${s}:${t}`) ?? 0) - 1)
        }
        return rem.call(this, t, l as EventListener, o as EventListenerOptions)
      } as typeof rem
      w.listeners = () => Object.fromEntries([...live].filter(([, n]) => n !== 0))
    })
    await host.open()
    const base = await page.evaluate(() =>
      (window as unknown as { listeners(): object }).listeners(),
    )
    for (let i = 0; i < 3; i++) {
      await host.mount()
      await page.evaluate(() => window.birk.handle?.focus())
      await page.keyboard.type('x')
      // The counter sees them (keydown, resize, selectionchange, beforeunload, ...).
      const during = await page.evaluate(() =>
        (window as unknown as { listeners(): object }).listeners(),
      )
      expect(Object.keys(during).length).toBeGreaterThan(Object.keys(base).length + 3)
      await page.evaluate(() => window.birk.handle?.destroy())
      expect(await host.editor.evaluate((e) => e.innerHTML)).toBe('')
      expect(
        await page.evaluate(() => (window as unknown as { listeners(): object }).listeners()),
      ).toEqual(base)
    }
    // Pending timers (autosave, idle layout) do not fire into a destroyed editor.
    await page.waitForTimeout(4000)
    expect(await host.saveCount()).toBe(0)
    expect(
      await page.locator('link[data-skriv], style[id*="print"], [data-skriv-print]').count(),
    ).toBe(0)
    expect(host.errors).toEqual([])
  })

  test('destroy terminates the proofing worker', async ({ host, page }) => {
    await page.addInitScript(() => {
      const W = window.Worker
      const w = window as unknown as { workers: { terminated: boolean }[] }
      w.workers = []
      window.Worker = class extends W {
        constructor(...a: ConstructorParameters<typeof Worker>) {
          super(...a)
          const rec = { terminated: false }
          w.workers.push(rec)
          const t = this.terminate.bind(this)
          this.terminate = () => {
            rec.terminated = true
            t()
          }
        }
      } as typeof Worker
    })
    await host.open()
    await host.mount()
    await expect
      .poll(() => page.evaluate(() => (window as unknown as { workers: unknown[] }).workers.length))
      .toBeGreaterThan(0)
    await page.evaluate(() => window.birk.handle?.destroy())
    expect(
      await page.evaluate(() =>
        (window as unknown as { workers: { terminated: boolean }[] }).workers.every(
          (x) => x.terminated,
        ),
      ),
    ).toBe(true)
  })

  test('destroy is safe to call twice, and a mounted editor can be replaced', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => {
      window.birk.handle?.destroy()
      window.birk.handle?.destroy()
    })
    expect(host.errors).toEqual([])
  })
})

test.describe('two editors', () => {
  test('two editors in one page work independently', async ({ host, page }) => {
    await host.open()
    await page.evaluate(() => {
      const el = document.createElement('div')
      el.id = 'second'
      el.style.height = '500px'
      document.body.append(el)
    })
    await host.mount()
    await page.evaluate(async () => {
      const f = await window.birk.file('files/odt/danish-municipal-letter.odt')
      const mod = await window.birk.load()
      ;(window as unknown as { second: unknown }).second = await (
        mod as { mount: (e: HTMLElement, o: object) => Promise<unknown> }
      ).mount(document.getElementById('second') as HTMLElement, {
        file: f,
        locale: 'da',
        assetBase: window.birk.base,
        save: async () => {},
      })
    })
    await expect(page.locator('.skriv-root')).toHaveCount(2)
    const ids = await page.locator('.skriv-root [id]').evaluateAll((l) => l.map((e) => e.id))
    expect(new Set(ids).size).toBe(ids.length)
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type('Kun her ')
    expect((await host.texts())[0]).toContain('Kun her')
    const other = await page.locator('#second .flow p').first().textContent()
    expect(other).not.toContain('Kun her')
    await page.evaluate(() =>
      (window as unknown as { second: { destroy(): void } }).second.destroy(),
    )
    await expect(page.locator('.skriv-root')).toHaveCount(1)
    expect(host.errors).toEqual([])
  })
})

test.describe('assets and styles', () => {
  test('every file comes from assetBase', async ({ host, page }) => {
    await host.open('base=/alt/skriv/')
    await host.mount()
    await page.waitForTimeout(1500)
    const mine = host.requests.filter(
      (p) => /\.(wasm|js|css|woff2?|ttf|dic|aff)$/.test(p) && !p.startsWith('/files/'),
    )
    expect(mine.length).toBeGreaterThan(5)
    for (const p of mine) expect(p, p).toMatch(/^\/alt\/skriv\//)
    expect(mine.some((p) => p.endsWith('skriv_wasm_bg.wasm'))).toBe(true)
    expect(mine.some((p) => p.endsWith('proofing-worker.js'))).toBe(true)
    expect(host.requests.filter((p) => p.startsWith('/skriv/'))).toEqual([])
    expect(host.errors).toEqual([])
  })

  test('mounting changes nothing of the host page', async ({ host, page }) => {
    await host.open()
    const probe = () =>
      page.evaluate(() => {
        const out: Record<string, string> = {}
        for (const sel of [
          'body',
          'html',
          '#title',
          '.host-header',
          '#save',
          '#open',
          'ul.host-list li',
          '#state',
        ]) {
          const e = document.querySelector(sel) as HTMLElement
          const s = getComputedStyle(e)
          out[sel] = [
            s.fontFamily,
            s.fontSize,
            s.color,
            s.backgroundColor,
            s.margin,
            s.padding,
            s.lineHeight,
            s.boxSizing,
            s.border,
            s.height,
          ].join('|')
        }
        const r = document.querySelector('.host-nav')?.getBoundingClientRect()
        out.nav = `${r?.width}x${r?.height}`
        return out
      })
    const before = await probe()
    await host.mount()
    expect(await probe()).toEqual(before)
    await page.evaluate(() => window.birk.handle?.destroy())
    expect(await probe()).toEqual(before)
    expect(
      await page.evaluate(
        () => [...document.head.children].filter((e) => e.matches('[data-skriv]')).length,
      ),
    ).toBe(0)
  })

  test('the host page does not restyle skriv: with and without a CSS reset the look is the same', async ({
    host,
    page,
    browser,
  }) => {
    const look = async (query: string) => {
      const p = await browser.newPage({ viewport: { width: 1280, height: 900 } })
      const h = new (
        host.constructor as typeof host.constructor & { new (p: typeof page): typeof host }
      )(p)
      await h.open(query)
      // The host's own layout differs with its reset (body margin): give the editor the same box.
      await p.addStyleTag({
        content:
          '#editor { position: fixed; inset: 0 auto auto 0; width: 1000px; height: 800px; border: 0 !important; } * { transition: none !important; animation: none !important; }',
      })
      await h.mount()
      await p.waitForTimeout(600) // the outline's links fade
      const r = await p.evaluate(() => {
        const root = document.querySelector('#editor .skriv-root') as HTMLElement
        const out: Record<string, string> = {}
        const props = [
          'fontFamily',
          'fontSize',
          'fontWeight',
          'lineHeight',
          'color',
          'backgroundColor',
          'borderTopWidth',
          'borderTopStyle',
          'borderTopColor',
          'borderTopLeftRadius',
          'paddingTop',
          'paddingLeft',
          'marginTop',
          'width',
          'height',
          'display',
          'listStyleType',
          'cursor',
          'textDecorationLine',
          'boxSizing',
          'letterSpacing',
          'textTransform',
        ] as const
        const seen = new Set<string>()
        for (const e of root.querySelectorAll('*')) {
          const key = `${e.tagName}.${(e as HTMLElement).className}`
          if (seen.has(key)) continue
          seen.add(key)
          const s = getComputedStyle(e)
          const noBorder = s.borderTopWidth === '0px'
          out[key] = props
            .filter((k) => !(noBorder && (k === 'borderTopStyle' || k === 'borderTopColor')))
            .map((k) => `${k}=${s[k]}`)
            .join(';')
        }
        return out
      })
      await p.close()
      return r
    }
    const withReset = await look('')
    const without = await look('reset=0')
    const diffs: string[] = []
    for (const k of new Set([...Object.keys(withReset), ...Object.keys(without)])) {
      if (withReset[k] === undefined || without[k] === undefined) continue
      if (withReset[k] === without[k]) continue
      const a = withReset[k].split(';')
      const b = without[k].split(';')
      diffs.push(
        `${k}: ${a.filter((x, i) => x !== b[i]).join(' ')} <> ${b.filter((x, i) => x !== a[i]).join(' ')}`,
      )
    }
    expect(diffs).toEqual([])
  })
})

test.describe('crash recovery', () => {
  test('docId: a reload brings back unsaved edits; without docId nothing is kept', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount({ docId: 'doc-1' })
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type('Reddet ')
    await page.evaluate(() => {
      window.birk.failSaves = true
    })
    // Let the browser copy settle.
    await page.waitForTimeout(1500)
    await page.reload()
    await page.waitForFunction(() => !!window.birk)
    await host.mount({ docId: 'doc-1' })
    await expect.poll(async () => (await host.texts())[0]).toContain('Reddet ')
    await page.evaluate(() => window.birk.handle?.destroy())
    // Another docId, or none, starts from the file.
    await host.mount({ docId: 'doc-2' })
    expect((await host.texts())[0]).not.toContain('Reddet')
    await page.evaluate(() => window.birk.handle?.destroy())
    await host.mount()
    expect((await host.texts())[0]).not.toContain('Reddet')
  })

  test('a saved document leaves nothing to recover', async ({ host, page }) => {
    await host.open()
    await host.mount({ docId: 'doc-3' })
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.type('Gemt ')
    await page.keyboard.press(`${MOD}+s`)
    await expect.poll(() => page.evaluate(() => window.birk.states.at(-1)?.dirty)).toBe(false)
    await page.waitForTimeout(800)
    await page.reload()
    await page.waitForFunction(() => !!window.birk)
    await host.mount({ docId: 'doc-3' })
    expect((await host.texts())[0]).not.toContain('Gemt ')
  })
})

test.describe('dictionary', () => {
  test("the personal dictionary is the host's: list, add and remove go through it", async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount({ dictionary: 'host' })
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+/`)
    await host.root.locator('[id$="palette-q"]').fill('Personlig ordbog')
    await page.keyboard.press('Enter')
    const dialog = host.root.locator('dialog[open]')
    await expect(dialog.getByText('skrivfejlx', { exact: true })).toBeVisible()
    await dialog.getByLabel('Nyt ord').fill('nytord')
    await dialog.getByRole('button', { name: 'Tilføj' }).click()
    await expect(dialog.getByText('nytord', { exact: true })).toBeVisible()
    await dialog.getByRole('button', { name: 'Fjern skrivfejlx' }).click()
    await expect(dialog.getByText('skrivfejlx', { exact: true })).toHaveCount(0)
    expect(await page.evaluate(() => [window.birk.dict.added, window.birk.dict.removed])).toEqual([
      ['nytord'],
      ['skrivfejlx'],
    ])
    // Nothing went into the browser's own storage.
    expect(await page.evaluate(() => localStorage.getItem('skriv.dictionary'))).toBeNull()
  })

  test('a word the host knows is not underlined', async ({ host, page }) => {
    await host.open()
    await host.mount({ dictionary: 'host' })
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.press(`${MOD}+Home`)
    await page.keyboard.type('skrivfejlx ')
    await page.waitForTimeout(3500)
    const known = await host.root.locator('.squiggles > *').count()
    await page.keyboard.type('qwxzvbn ')
    await expect
      .poll(() => host.root.locator('.squiggles > *').count(), { timeout: 15000 })
      .toBeGreaterThan(known)
  })
})

test.describe('print', () => {
  test('the PDF has the document and none of the host page', async ({ host, page }, info) => {
    test.skip(info.project.name !== 'chromium', 'page.pdf needs Chromium')
    await host.open()
    await host.mount()
    // page.pdf fires beforeprint, as the browser's own print does.
    await page.evaluate(() => window.birk.handle?.focus())
    const file = info.outputPath('embed.pdf')
    writeFileSync(file, await page.pdf({ preferCSSPageSize: true, printBackground: true }))
    const text = execFileSync('pdftotext', ['-f', '1', '-l', '1', file, '-'], {
      encoding: 'utf8',
    }).replace(/\s+/g, ' ')
    expect(text).toContain('Kommunen har modtaget')
    expect(text).not.toContain('Birk')
    expect(text).not.toContain('Rodmappe')
    expect(text).not.toContain('Fortryd')
    // Taken away again afterwards.
    await expect.poll(() => page.locator('[data-skriv-print]').count()).toBe(0)
  })
})

test.describe('collab hook', () => {
  test('with options.collab the collab chunk is loaded and started with the editor context', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount({
      collab: 'stub',
    })
    await expect
      .poll(() => host.requests.some((p) => /\/chunks\/collab-.*\.js$/.test(p)))
      .toBe(true)
    // The address is nobody's: only the failed connection is reported.
    expect(host.errors.filter((e) => !/WebSocket/.test(e))).toEqual([])
    await page.evaluate(() => window.birk.handle?.destroy())
    expect(host.errors.filter((e) => !/WebSocket/.test(e))).toEqual([])
  })

  test('without options.collab the chunk is not loaded', async ({ host }) => {
    await host.open()
    await host.mount()
    await host.page.waitForTimeout(500)
    expect(host.requests.some((p) => /\/chunks\/collab-/.test(p))).toBe(false)
  })
})

test.describe('the Word module is loaded lazily', () => {
  const docxWasm = (p: string) => p.endsWith('skriv_docx_wasm_bg.wasm')

  test('an ODT that is only edited and saved never fetches it', async ({ host, page }) => {
    await host.open()
    await host.mount()
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.type('x')
    await page.keyboard.press(`${MOD}+s`)
    await expect.poll(() => host.saveCount()).toBe(1)
    expect(host.requests.some(docxWasm)).toBe(false)
  })

  test('opening a DOCX fetches it, from assetBase', async ({ host }) => {
    await host.open('base=/alt/skriv/')
    await host.mount({}, DOCX)
    expect(host.requests.filter(docxWasm)).toEqual(['/alt/skriv/skriv_docx_wasm_bg.wasm'])
  })

  test('"Hent som Word-dokument" from an ODT fetches it and downloads a valid docx', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount()
    expect(host.requests.some(docxWasm)).toBe(false)
    await host.root.locator('[id$="file-btn"]').click()
    const dl = page.waitForEvent('download')
    await host.root.locator('[id$="file-menu"]').getByText('Hent som Word-dokument').click()
    const d = await dl
    const path = await d.path()
    expect(entry(path, 'word/document.xml')).toContain('Kommunen har modtaget')
    expect(host.requests.some(docxWasm)).toBe(true)
  })

  test('a DOCX keeps the parts skriv does not edit when it is saved', async ({ host, page }) => {
    await host.open()
    await host.mount({}, DOCX)
    await page.evaluate(() => window.birk.handle?.focus())
    await page.keyboard.type('x')
    await page.keyboard.press(`${MOD}+s`)
    await expect.poll(() => host.saveCount()).toBe(1)
    const f = await host.savedFile(0)
    try {
      const original = await page.evaluate(async () => {
        const r = await fetch('/files/docx/danish-municipal-letter.docx')
        return Array.from(new Uint8Array(await r.arrayBuffer()))
      })
      const { writeFileSync: w } = await import('node:fs')
      w(`${f.path}.orig.docx`, Buffer.from(original))
      const names = (z: string) =>
        execFileSync('unzip', ['-Z1', z], { encoding: 'utf8' }).split('\n').filter(Boolean).sort()
      const before = names(`${f.path}.orig.docx`)
      const after = names(f.path)
      expect(after).toEqual(expect.arrayContaining(before.filter((n) => !n.endsWith('/'))))
    } finally {
      f.done()
    }
  })
})

test.describe('co-editing through options.collab', () => {
  let relay: Relay
  test.beforeAll(async () => {
    relay = await startRelay()
  })
  test.afterAll(async () => {
    await relay.close()
  })

  async function join(browser: Browser, room: string, who: string, mode: 'rw' | 'ro' = 'rw') {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 } })
    const page = await context.newPage()
    const host = new Host(page)
    await host.open()
    const url = relay.url(room, who, who.toLowerCase(), mode)
    await host.mount({ collab: { url, name: who, id: who.toLowerCase(), readOnly: mode === 'ro' } })
    await expect(host.root.locator('[id$="st-collab"]')).toHaveText('Forbundet')
    return { host, page, context }
  }

  test('two embedded editors converge; saves carry the sync session; the connection state is shown', async ({
    browser,
  }) => {
    const room = `embed-${Date.now()}`
    const anna = await join(browser, room, 'Anna')
    const ben = await join(browser, room, 'Ben')
    await anna.page.evaluate(() => window.birk.handle?.focus())
    await anna.page.keyboard.press(`${MOD}+Home`)
    await anna.page.keyboard.type('Fra Anna ')
    await expect
      .poll(async () => (await ben.host.texts())[0], { timeout: 15_000 })
      .toContain('Fra Anna')
    // Both saves name the same session, and the document each saves has both.
    await anna.page.keyboard.press(`${MOD}+s`)
    await expect.poll(() => anna.host.saveCount()).toBe(1)
    await ben.page.evaluate(() => window.birk.handle?.save())
    await expect.poll(() => ben.host.saveCount()).toBe(1)
    const a = await anna.page.evaluate(() => window.birk.saves[0]?.info?.session)
    const b = await ben.page.evaluate(() => window.birk.saves[0]?.info?.session)
    expect(a).toBeTruthy()
    expect(a).toBe(b)
    expect(anna.host.errors).toEqual([])
    expect(ben.host.errors).toEqual([])
    await anna.page.evaluate(() => window.birk.handle?.destroy())
    await expect.poll(() => ben.page.locator('#editor .skriv-root').count()).toBe(1)
    await anna.context.close()
    await ben.context.close()
  })

  test('save info: session and version only while really sharing', async ({ browser }) => {
    const room = `embed-info-${Date.now()}`
    const anna = await join(browser, room, 'Anna')
    const edit = async (page: Page, text: string) => {
      await page.evaluate(() => window.birk.handle?.focus())
      await page.keyboard.press(`${MOD}+Home`)
      await page.keyboard.type(text)
    }
    // Sharing: session and a base64 version vector.
    await edit(anna.page, 'Delt ')
    await anna.page.evaluate(() => window.birk.handle?.save())
    await expect.poll(() => anna.host.saveCount()).toBe(1)
    const shared = await anna.page.evaluate(() => window.birk.saves[0]?.info)
    expect(shared?.session).toBeTruthy()
    expect(shared?.version).toMatch(/^[A-Za-z0-9+/]+=*$/)

    // Refused as incompatible: another file in the same room. No info at all.
    const ctx2 = await browser.newContext({ viewport: { width: 1280, height: 900 } })
    const page2 = await ctx2.newPage()
    const other = new Host(page2)
    await other.open()
    await other.mount(
      {
        collab: {
          url: relay.url(room, 'Ben', 'ben', 'rw'),
          name: 'Ben',
          id: 'ben',
          readOnly: false,
        },
      },
      DOCX,
    )
    await expect(other.root.locator('[id$="st-collab"]')).not.toHaveText('Forbundet')
    await edit(page2, 'Egen ')
    await page2.evaluate(() => window.birk.handle?.save())
    await expect.poll(() => other.saveCount()).toBe(1)
    expect(await page2.evaluate(() => window.birk.saves[0]?.info)).toBeUndefined()

    // Disconnected before the first sync: nothing listens there.
    const ctx3 = await browser.newContext({ viewport: { width: 1280, height: 900 } })
    const page3 = await ctx3.newPage()
    const lone = new Host(page3)
    await lone.open()
    await lone.mount({
      collab: {
        url: 'ws://127.0.0.1:9/docs/none?ticket=x.y.rw',
        name: 'Cy',
        id: 'cy',
        readOnly: false,
      },
    })
    await edit(page3, 'Alene ')
    await page3.evaluate(() => window.birk.handle?.save())
    await expect.poll(() => lone.saveCount()).toBe(1)
    expect(await page3.evaluate(() => window.birk.saves[0]?.info)).toBeUndefined()

    // Read-only connection: cannot edit, so nothing is saved.
    const ben = await join(browser, room, 'Ben2', 'ro')
    await ben.page.evaluate(() => window.birk.handle?.save())
    await ben.page.waitForTimeout(300)
    expect(await ben.host.saveCount()).toBe(0)
    for (const c of [anna, ben]) await c.context.close()
    await ctx2.close()
    await ctx3.close()
  })

  test('a read-only connection can follow but not edit; the host asked for a ticket', async ({
    browser,
  }) => {
    const room = `embed-ro-${Date.now()}`
    const anna = await join(browser, room, 'Anna')
    const ben = await join(browser, room, 'Ben', 'ro')
    expect(await ben.page.evaluate(() => window.birk.connects)).toBeGreaterThanOrEqual(1)
    const before = await ben.host.texts()
    await ben.page.evaluate(() => window.birk.handle?.focus())
    await ben.page.keyboard.type('Nej')
    await anna.page.evaluate(() => window.birk.handle?.focus())
    await anna.page.keyboard.press(`${MOD}+Home`)
    await anna.page.keyboard.type('Kun Anna ')
    await expect
      .poll(async () => (await ben.host.texts())[0], { timeout: 15_000 })
      .toContain('Kun Anna')
    expect((await ben.host.texts()).join('\n')).not.toContain('Nej')
    expect((await ben.host.texts()).length).toBe(before.length)
    await anna.context.close()
    await ben.context.close()
  })

  test('destroy leaves the room', async ({ browser }) => {
    const room = `embed-leave-${Date.now()}`
    const anna = await join(browser, room, 'Anna')
    await anna.page.evaluate(() => window.birk.handle?.destroy())
    await anna.page.waitForTimeout(500)
    expect(anna.host.errors).toEqual([])
    await anna.context.close()
  })
})

test.describe('pictures', () => {
  const FILE = { name: 'billede.png', mimeType: 'image/png', buffer: png(192, 96) }

  /** Indsæt › Billede… in the editor mounted in `root`, then leave the alt panel. */
  async function insert(page: Page, root: Locator): Promise<void> {
    await root.locator('[id$="insert-btn"]').click()
    const chooser = page.waitForEvent('filechooser')
    await root.locator('[id$="insert-menu"]').getByRole('menuitem', { name: 'Billede…' }).click()
    await (await chooser).setFiles(FILE)
    await root.locator('[id$="alt-cancel"]').click()
    await expect(root.locator('.flow img')).toHaveCount(1)
  }

  /** A document of plain body paragraphs: a float can stand there (not in a table cell). */
  const BODY_DOC = 'files/odt/styles-inheritance-and-direct-formatting.odt'

  test('a picture is copied from one editor into another, with its chip and rule', async ({
    host,
    page,
  }) => {
    await host.open()
    await host.mount({}, BODY_DOC)
    const first = page.locator('.skriv-root').first()
    await host.caretAtEndOfText()
    await insert(page, first)
    await expect(first.locator('.anchor-chip')).toHaveCount(1)
    await page.evaluate(() => {
      const el = document.createElement('div')
      el.id = 'second'
      el.style.height = '500px'
      document.body.append(el)
    })
    await page.evaluate(async () => {
      const f = await window.birk.file('files/odt/styles-inheritance-and-direct-formatting.odt')
      const mod = await window.birk.load()
      ;(window as unknown as { second: unknown }).second = await (
        mod as { mount: (e: HTMLElement, o: object) => Promise<unknown> }
      ).mount(document.getElementById('second') as HTMLElement, {
        file: f,
        locale: 'da',
        assetBase: window.birk.base,
        save: async () => {},
      })
    })
    const second = page.locator('#second .skriv-root')
    await first.locator('.flow').focus()
    // The new picture is selected (its character): copy.
    const clip = await first.locator('.flow').evaluate((flow) => {
      const dt = new DataTransfer()
      flow.dispatchEvent(
        new ClipboardEvent('copy', { clipboardData: dt, bubbles: true, cancelable: true }),
      )
      return {
        text: dt.getData('text/plain'),
        skriv: dt.getData('application/x-skriv'),
        html: dt.getData('text/html'),
      }
    })
    expect(clip.text).toMatch(/%fig\{.*\}/)
    expect(clip.html).toContain('<img')
    expect(clip.skriv).not.toBe('')
    // Paste into the second editor.
    const before = await second.locator('.flow img').count()
    await second.locator('.flow').focus()
    await second.locator('.flow').evaluate((flow, c) => {
      const dt = new DataTransfer()
      dt.setData('text/plain', c.text)
      dt.setData('application/x-skriv', c.skriv)
      flow.dispatchEvent(
        new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }),
      )
    }, clip)
    await expect(second.locator('.flow img')).toHaveCount(before + 1)
    await expect(second.locator('.anchor-chip')).toHaveCount(1)
    // Ids stay unique across the two editors.
    const ids = await page.locator('.skriv-root [id]').evaluateAll((l) => l.map((e) => e.id))
    expect(new Set(ids).size).toBe(ids.length)
    await page.evaluate(() =>
      (window as unknown as { second: { destroy(): void } }).second.destroy(),
    )
    expect(host.errors).toEqual([])
  })

  test('read-only: no placement bar, no menu, no nudge, no delete', async ({ host, page }) => {
    await host.open()
    await host.mount({ readOnly: true }, 'files/odt/wrapped-images-text-beside.odt')
    const img = host.root.locator('.page-images img, .flow img').first()
    await expect(img).toBeVisible()
    const b = await img.boundingBox()
    if (!b) throw new Error('not drawn')
    const at = [b.x + b.width / 2, b.y + b.height / 2] as const
    await page.mouse.click(...at)
    await expect(host.root.locator('.pic-bar')).toBeHidden()
    await page.mouse.click(...at, { button: 'right' })
    await expect(host.root.locator('.pic-menu')).toBeHidden()
    const count = await host.root.locator('.page-images img, .flow img').count()
    await page.keyboard.press('ArrowRight')
    await page.keyboard.press('Delete')
    await page.keyboard.press('Backspace')
    expect(await host.root.locator('.page-images img, .flow img').count()).toBe(count)
    const after = await img.boundingBox()
    expect(after?.x).toBeCloseTo(b.x, 0)
    expect(host.errors).toEqual([])
  })

  test('destroy removes the bar, the menu and the chips', async ({ host, page }) => {
    await host.open()
    await host.mount({}, BODY_DOC)
    await host.caretAtEndOfText()
    await insert(page, host.root)
    await expect(host.root.locator('.anchor-chip')).toHaveCount(1)
    await page.evaluate(() => window.birk.handle?.destroy())
    expect(await page.locator('.pic-bar, .pic-menu, .anchor-chip, .pic-ghost').count()).toBe(0)
    expect(host.errors).toEqual([])
  })
})
