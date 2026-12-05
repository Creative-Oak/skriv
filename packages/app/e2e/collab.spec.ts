// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Co-editing, against a stand-in for the sync service (`fixtures/relay.mjs`):
// two browsers (separate contexts, so separate browser copies) type at once
// and converge; each sees the other's caret and name; a client that dropped
// off catches up; two tabs of one browser merge without a server; undo
// survives a reload; the carets and the version panel pass axe.

import AxeBuilder from '@axe-core/playwright'
import type { Browser, Page } from '@playwright/test'
import { App, expect, test } from './fixtures'
import { type Relay, startRelay } from './fixtures/relay.mjs'

/** A 2 by 2 pixel PNG. */
const PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGM4YWMDRAwQCgAlPgUBdJmUYAAAAABJRU5ErkJggg==',
  'base64',
)

const LETTER = 'danish-municipal-letter.odt'
const TABLES = 'tables-widths-merged.odt'
/** In the letter: the signature, and the paragraph above it. */
const SIGN = 15

let relay: Relay
let room = 0

test.beforeAll(async () => {
  relay = await startRelay()
})
test.afterAll(async () => {
  await relay.close()
})

interface Person {
  app: App
  page: Page
}

/** Someone in a browser of their own, in `name`'s room. */
async function join(
  browser: Browser,
  input: 'default' | 'textarea',
  doc: string,
  roomId: string,
  who: string,
  mode: 'rw' | 'ro' = 'rw',
  scheme: 'light' | 'dark' = 'light',
): Promise<Person> {
  const context = await browser.newContext({
    viewport: { width: 1280, height: 900 },
    colorScheme: scheme,
  })
  const page = await context.newPage()
  const app = new App(page, input)
  const url = relay.url(roomId, who, who.toLowerCase(), mode)
  const q = input === 'textarea' ? '&input=textarea' : ''
  await page.goto(
    `/?doc=samples/${doc}${q}&collab=${encodeURIComponent(url)}&name=${who}&user=${who.toLowerCase()}${mode === 'ro' ? '&ro=1' : ''}`,
  )
  await app.ready()
  await expect(page.locator('#st-collab')).toHaveText('Forbundet')
  return { app, page }
}

const newRoom = () => `room${++room}-${Date.now()}`

async function converged(a: Person, b: Person): Promise<string[]> {
  await expect
    .poll(async () => JSON.stringify(await a.app.texts()) === JSON.stringify(await b.app.texts()), {
      timeout: 15_000,
    })
    .toBe(true)
  return a.app.texts()
}

test.describe('co-editing', () => {
  test('two browsers type at once and converge (text, Enter)', async ({ browser, input }) => {
    const r = newRoom()
    const anna = await join(browser, input, LETTER, r, 'Anna')
    const ben = await join(browser, input, LETTER, r, 'Ben')
    const start = await anna.app.texts()
    // Same paragraph, both at once, and an Enter by each elsewhere.
    await anna.app.caretAtEnd(SIGN)
    await ben.app.select([SIGN, 0])
    await Promise.all([
      anna.page.keyboard.type('Anna skriver'),
      ben.page.keyboard.type('Ben skriver'),
    ])
    await anna.page.keyboard.press('Enter')
    await ben.app.caretAtEnd(SIGN - 1)
    await ben.page.keyboard.press('Enter')
    await ben.page.keyboard.type('fra Ben')
    const texts = await converged(anna, ben)
    expect(texts.length).toBe(start.length + 2)
    const all = texts.join('\n')
    expect(all).toContain('Anna skriver')
    expect(all).toContain('Ben skriver')
    expect(all).toContain('fra Ben')
    // The caret each of them has stays in the text they were typing in.
    expect((await ben.app.head())[0]).toBeGreaterThanOrEqual(SIGN - 1)
  })

  test('two people typing in the same text box converge', async ({ browser, input }) => {
    const r = newRoom()
    const anna = await join(browser, input, LETTER, r, 'Anna')
    const ben = await join(browser, input, LETTER, r, 'Ben')
    await anna.app.select([3, 5])
    await anna.page.locator('#insert-btn').click()
    await anna.page.locator('#insert-menu').getByRole('menuitem', { name: 'Tekstboks' }).click()
    await anna.page.keyboard.type('midten')
    const boxOf = (p: Person) => p.page.locator('#doc .flow .shape-box[role="group"]')
    await expect(boxOf(ben)).toContainText('midten', { timeout: 15_000 })
    // Ben puts his caret in the box (a click), at its start; Anna goes to its end.
    const rect = await boxOf(ben).boundingBox()
    if (!rect) throw new Error('no box')
    await ben.page.mouse.click(rect.x + 4, rect.y + 12)
    await anna.page.keyboard.press('End')
    await Promise.all([ben.page.keyboard.type('Ben '), anna.page.keyboard.type(' Anna')])
    await expect
      .poll(async () => [await boxOf(anna).textContent(), await boxOf(ben).textContent()], {
        timeout: 15_000,
      })
      .toEqual(['Ben midten Anna', 'Ben midten Anna'])
    // Undo takes back only one's own typing: Ben's stays.
    await anna.page.keyboard.press('Control+z')
    await expect
      .poll(async () => [await boxOf(anna).textContent(), await boxOf(ben).textContent()], {
        timeout: 15_000,
      })
      .toEqual([expect.stringMatching(/^Ben midten/), expect.stringMatching(/^Ben midten/)])
    expect(await boxOf(ben).textContent()).toBe(await boxOf(anna).textContent())
    expect(await boxOf(ben).textContent()).not.toBe('Ben midten Anna')
  })

  test('a picture put in by one arrives at the other, bytes and all', async ({
    browser,
    input,
  }) => {
    const r = newRoom()
    const anna = await join(browser, input, LETTER, r, 'Anna')
    const ben = await join(browser, input, LETTER, r, 'Ben')
    const before = await ben.page.locator('#doc .flow img').count()
    await anna.app.select([3, 10])
    await anna.page.locator('#insert-btn').click()
    const chooser = anna.page.waitForEvent('filechooser')
    await anna.page.locator('#insert-menu').getByRole('menuitem', { name: 'Billede…' }).click()
    await (await chooser).setFiles({ name: 'b.png', mimeType: 'image/png', buffer: PNG })
    const img = ben.page.locator('#doc .flow img')
    await expect(img).toHaveCount(before + 1, { timeout: 15_000 })
    // Not only its place: the image itself is drawn.
    await expect
      .poll(() =>
        img.evaluateAll((els) => els.some((e) => (e as HTMLImageElement).naturalWidth === 2)),
      )
      .toBe(true)
    // A third person who joins later gets it from the room's state.
    const cleo = await join(browser, input, LETTER, r, 'Cleo')
    await expect(cleo.page.locator('#doc .flow img')).toHaveCount(before + 1, { timeout: 15_000 })
  })

  test('a table row inserted by one arrives at the other', async ({ browser, input }) => {
    const r = newRoom()
    const anna = await join(browser, input, TABLES, r, 'Anna')
    const ben = await join(browser, input, TABLES, r, 'Ben')
    const before = (await anna.app.tables())[0] as number[][]
    const cell = before[1]?.[0] as number
    await anna.app.select([cell, 0])
    await anna.app.tableMenu('Indsæt række under')
    await expect
      .poll(async () => ((await ben.app.tables())[0] as number[][]).length, { timeout: 15_000 })
      .toBe(before.length + 1)
    // Typing into the new row on one side shows on the other.
    const row = ((await ben.app.tables())[0] as number[][])[2]?.[0] as number
    await ben.app.select([row, 0])
    await ben.page.keyboard.type('ny celle')
    await converged(anna, ben)
    expect(await anna.app.text(row)).toBe('ny celle')
  })

  test('each sees the other caret, in their colour, with their name', async ({
    browser,
    input,
  }) => {
    const r = newRoom()
    const anna = await join(browser, input, LETTER, r, 'Anna')
    const ben = await join(browser, input, LETTER, r, 'Ben')
    await anna.app.select([SIGN, 4])
    const flag = ben.page.locator('#doc .remote-caret .remote-flag')
    await expect(flag).toHaveText('Anna')
    await ben.app.select([SIGN - 1, 3], [SIGN - 1, 9])
    await expect(anna.page.locator('#doc .remote-caret .remote-flag')).toHaveText('Ben')
    await expect(anna.page.locator('#doc .remote-sel').first()).toBeVisible()
    // The caret is where the text is: one line, in a colour from the palette.
    const where = await ben.page.evaluate(() => {
      const c = document.querySelector('#doc .remote-caret') as HTMLElement
      return { colour: getComputedStyle(c).backgroundColor, h: c.getBoundingClientRect().height }
    })
    expect(where.h).toBeGreaterThan(8)
    expect(where.colour).not.toBe('rgba(0, 0, 0, 0)')
    // Different people, different colours.
    const [ca, cb] = [
      await ben.page.evaluate(() =>
        getComputedStyle(document.querySelector('#doc .remote') as Element).getPropertyValue(
          '--who',
        ),
      ),
      await anna.page.evaluate(() =>
        getComputedStyle(document.querySelector('#doc .remote') as Element).getPropertyValue(
          '--who',
        ),
      ),
    ]
    expect(ca).not.toBe(cb)
    // For a screen reader: a list of who is where; joins are announced.
    await expect(ben.page.locator('.collab-people')).toContainText('Anna: afsnit')
    const late = await join(browser, input, LETTER, r, 'Carl')
    await expect(anna.page.locator('#announce')).toHaveText('Carl er kommet med i dokumentet')
    await late.page.close()
    await expect(anna.page.locator('#announce')).toHaveText('Carl har forladt dokumentet')
    // The caret follows the text: Anna types before Ben's caret, it moves with it.
    await ben.app.select([SIGN, 2])
    await anna.app.select([SIGN, 0])
    await anna.page.keyboard.type('XX')
    await converged(anna, ben)
    expect((await ben.app.head())[1]).toBe(4)
  })

  test('a client that drops off catches up, and its offline edits arrive', async ({
    browser,
    input,
  }) => {
    const r = newRoom()
    const anna = await join(browser, input, LETTER, r, 'Anna')
    const ben = await join(browser, input, LETTER, r, 'Ben')
    await ben.page.context().setOffline(true)
    relay.drop()
    await expect(ben.page.locator('#st-collab')).toHaveText('Offline – ændringer gemmes lokalt')
    await ben.app.caretAtEnd(SIGN)
    await ben.page.keyboard.type(' (Ben offline)')
    await anna.app.select([SIGN - 1, 0])
    await anna.page.keyboard.type('Anna imens ')
    await anna.page.keyboard.press('Enter')
    await ben.page.context().setOffline(false)
    await expect(ben.page.locator('#st-collab')).toHaveText('Forbundet', { timeout: 20_000 })
    await expect(anna.page.locator('#st-collab')).toHaveText('Forbundet', { timeout: 20_000 })
    const texts = await converged(anna, ben)
    const all = texts.join('\n')
    expect(all).toContain('Anna imens ')
    expect(all).toContain('(Ben offline)')
  })

  test('a read-only person follows but cannot edit', async ({ browser, input }) => {
    const r = newRoom()
    const anna = await join(browser, input, LETTER, r, 'Anna')
    const ben = await join(browser, input, LETTER, r, 'Ben', 'ro')
    await anna.app.caretAtEnd(SIGN)
    await anna.page.keyboard.type(' set')
    await expect.poll(() => ben.app.text(SIGN), { timeout: 15_000 }).toContain(' set')
    const before = await ben.app.texts()
    await ben.app.caretAtEnd(SIGN)
    await ben.page.keyboard.type('nej')
    await ben.page.keyboard.press('Enter')
    expect(await ben.app.texts()).toEqual(before)
    await expect(ben.page.locator('#st-note')).toContainText('læse')
    expect(await anna.app.texts()).toEqual(before)
  })

  test('a read-only person has the editing commands off in the palette, with the reason', async ({
    browser,
    input,
  }) => {
    const r = newRoom()
    const ben = await join(browser, input, LETTER, r, 'Ben', 'ro')
    await ben.app.caretAtEnd(SIGN)
    const hit = await ben.app.paletteHit('Fed')
    await expect(hit).toHaveAttribute('aria-disabled', 'true')
    await expect(hit).toContainText('Dokumentet er skrivebeskyttet')
    await ben.page.keyboard.press('Escape')
    // The palette still works for what only reads: the shortcuts dialog.
    await ben.app.command('Tastaturgenveje')
    await expect(ben.page.locator('#keys-dialog')).toBeVisible()
  })

  test('the version list restores a version; read-only cannot', async ({ browser, input }) => {
    const r = newRoom()
    const anna = await join(browser, input, LETTER, r, 'Anna')
    const ben = await join(browser, input, LETTER, r, 'Ben', 'ro')
    const start = await anna.app.texts()
    await anna.app.caretAtEnd(SIGN)
    await anna.page.keyboard.type(' første')
    await expect.poll(() => ben.app.text(SIGN), { timeout: 15_000 }).toContain('første')
    // The service records a version (as it does when the last person leaves).
    await fetch(`http://127.0.0.1:${relay.port}/versions/${r}`, { method: 'POST' })
    await anna.page.keyboard.type(' anden')
    await expect.poll(() => ben.app.text(SIGN), { timeout: 15_000 }).toContain('anden')
    const open = async (p: Person) => {
      await p.page.locator('#file-btn').click()
      await p.page.getByRole('menuitem', { name: 'Versionshistorik…' }).click()
    }
    // Read-only: the list, but no Gendan.
    await open(ben)
    const dlg = ben.page.getByRole('dialog', { name: 'Versionshistorik' })
    await expect(dlg.getByRole('listitem')).toHaveCount(1)
    await expect(dlg.getByRole('button', { name: /Gendan/ })).toBeDisabled()
    await dlg.getByRole('button', { name: 'Luk' }).click()
    // Anna: the dialog passes axe, restoring asks first.
    await open(anna)
    const d = anna.page.getByRole('dialog', { name: 'Versionshistorik' })
    await expect(d.getByRole('listitem')).toHaveCount(1)
    const axe = await new AxeBuilder({ page: anna.page })
      .include('dialog.versions')
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze()
    expect(axe.violations.map((v) => v.id)).toEqual([])
    await d.getByRole('button', { name: /Gendan/ }).click()
    await expect(d).toContainText('Gendan versionen')
    await d.getByRole('button', { name: 'Annuller' }).click()
    await d.getByRole('button', { name: /Gendan/ }).click()
    await d.getByRole('button', { name: 'Gendan', exact: true }).click()
    await expect(d).toBeHidden()
    const texts = await converged(anna, ben)
    expect(texts[SIGN]).toContain('første')
    expect(texts[SIGN]).not.toContain('anden')
    expect(texts.length).toBe(start.length)
  })

  test('the version panel and the carets pass axe in the dark theme too', async ({
    browser,
    input,
  }) => {
    const r = newRoom()
    const anna = await join(browser, input, LETTER, r, 'Anna', 'rw', 'dark')
    const ben = await join(browser, input, LETTER, r, 'Ben', 'rw', 'dark')
    await anna.app.select([SIGN, 2], [SIGN, 8])
    await expect(ben.page.locator('#doc .remote-caret')).toBeVisible()
    await anna.app.caretAtEnd(SIGN)
    await anna.page.keyboard.type(' x')
    await fetch(`http://127.0.0.1:${relay.port}/versions/${r}`, { method: 'POST' })
    await ben.page.locator('#file-btn').click()
    await ben.page.getByRole('menuitem', { name: 'Versionshistorik…' }).click()
    const d = ben.page.getByRole('dialog', { name: 'Versionshistorik' })
    await expect(d.getByRole('listitem')).toHaveCount(1)
    for (const page of [ben.page]) {
      const axe = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
        .analyze()
      expect(
        axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`),
      ).toEqual([])
    }
    await d.getByRole('button', { name: /Gendan/ }).click()
    await expect(d).toContainText('Gendan versionen')
    const confirm = await new AxeBuilder({ page: ben.page })
      .include('dialog.versions')
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze()
    expect(confirm.violations.map((v) => v.id)).toEqual([])
  })

  test('the carets pass axe', async ({ browser, input }) => {
    const r = newRoom()
    const anna = await join(browser, input, LETTER, r, 'Anna')
    const ben = await join(browser, input, LETTER, r, 'Ben')
    await anna.app.select([SIGN, 2], [SIGN, 8])
    await expect(ben.page.locator('#doc .remote-caret')).toBeVisible()
    const axe = await new AxeBuilder({ page: ben.page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze()
    expect(
      axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`),
    ).toEqual([])
  })
})

// Timed: runs after the rest of the suite, alone (`@timing` in playwright.config.ts).
test.describe('co-editing a long document', { tag: '@timing' }, () => {
  test('a remote character on the 100-page letter costs a local one, in core and view', async ({
    browser,
    input,
  }) => {
    test.setTimeout(120_000)
    const r = newRoom()
    const anna = await join(browser, input, 'large/letter-100.odt', r, 'Anna')
    const ben = await join(browser, input, 'large/letter-100.odt', r, 'Ben')
    // Far into the document: the layout from here on is what a remote edit must not redo.
    const at = Math.floor((await ben.app.texts()).length / 2)
    const target = await ben.page.evaluate(
      ([from]) => {
        const { doc } = window.skriv
        for (let i = from as number; i < doc.paras.length; i++) {
          const p = doc.paras[i]
          if (p && !p.locked && !p.h && !p.label && [...doc.text(i)].length >= 40) return i
        }
        return -1
      },
      [at],
    )
    expect(target).toBeGreaterThan(0)
    await ben.app.select([target, 3])
    await anna.page.evaluate(() => performance.clearMeasures())
    for (const ch of 'abcdefgh') {
      await ben.page.keyboard.type(ch)
      await ben.page.waitForTimeout(80)
    }
    await expect
      .poll(async () => (await anna.app.texts())[target], { timeout: 15_000 })
      .toContain('abcdefgh')
    const ms = await anna.page.evaluate(() => {
      const of = (name: string) =>
        performance
          .getEntriesByName(name)
          .map((e) => e.duration)
          .sort((a, b) => a - b)
      const med = (v: number[]) => v[Math.floor(v.length / 2)] ?? Number.NaN
      return { core: med(of('skriv:remote:core')), view: med(of('skriv:remote:view')) }
    })
    console.log(
      `remote character on letter-100: core ${ms.core.toFixed(1)} ms, view ${ms.view.toFixed(1)} ms (median)`,
    )
    // A remote character took 180 ms in the core on a document this long (and the
    // view read the structure again each time); now it is a few ms in each.
    expect(ms.core).toBeLessThan(40)
    expect(ms.view).toBeLessThan(40)
    expect(await anna.app.texts()).toEqual(await ben.app.texts())
  })
})

test.describe('two tabs, no server', () => {
  test('tabs of one browser merge instead of overwriting each other', async ({
    context,
    input,
  }) => {
    const a = new App(await context.newPage(), input)
    await a.open(LETTER)
    const b = new App(await context.newPage(), input)
    await b.open(LETTER)
    await a.caretAtEnd(SIGN)
    await b.select([SIGN, 0])
    await Promise.all([a.page.keyboard.type('fra A'), b.page.keyboard.type('fra B')])
    await a.page.keyboard.press('Enter')
    const same = async () => JSON.stringify(await a.texts()) === JSON.stringify(await b.texts())
    await expect.poll(same, { timeout: 15_000 }).toBe(true)
    const all = (await a.texts()).join('\n')
    expect(all).toContain('fra A')
    expect(all).toContain('fra B')
    // Each sees the other tab's caret.
    await a.select([SIGN, 1])
    await expect(b.page.locator('#doc .remote-caret .remote-flag')).toHaveText('Anden fane')
    // The browser copy holds the merged state: a reload from it has both.
    await a.kept()
    await b.kept()
    const merged = await a.texts()
    await a.page.goto('/')
    await a.page.locator('#resume-btn').click()
    await a.ready()
    expect(await a.texts()).toEqual(merged)
  })
})

test.describe('undo survives a reload', () => {
  test('typing, Enter and formatting come back undoable, in order', async ({ app, page }) => {
    await app.open(LETTER)
    const start = await app.texts()
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' ét')
    await page.waitForTimeout(1100)
    await page.keyboard.press('Enter')
    await page.keyboard.type('to')
    await app.kept()
    const typed = await app.texts()
    await app.start()
    await page.locator('#resume-btn').click()
    await app.ready()
    expect(await app.texts()).toEqual(typed)
    await expect(app.undo).toBeEnabled()
    await app.page.locator('#undo').click()
    // The typing after Enter goes first; the paragraph is still there.
    expect(await app.text(SIGN + 1)).toBe('')
    expect((await app.texts()).length).toBe(typed.length)
    await app.page.locator('#undo').click()
    expect((await app.texts()).length).toBe(start.length)
    await app.page.locator('#undo').click()
    expect(await app.texts()).toEqual(start)
    await expect(app.undo).toBeDisabled()
    await app.redo.click()
    expect((await app.text(SIGN)).endsWith(' ét')).toBe(true)
  })
})
