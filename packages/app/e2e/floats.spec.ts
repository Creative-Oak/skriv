// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Floating pictures: the default [ht] float, the placement menu, drag and
// nudge, the anchor chip and "Vis ankre", and the clipboard (the chip
// travels with its picture; text/plain has the %fig{} token).

import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { App, expect, MOD, test } from './fixtures'
import { FILE, insertFile } from './pics'

const LETTER = 'danish-municipal-letter.odt'
const BODY = 3
const ALT = 'Kort over Aarhus'

interface Place {
  mode: string
  anchor: string
}

/** The dev hook, as far as these tests read it. */
const hook = (page: Page) =>
  page.evaluate(() => {
    const d = (window.skriv as unknown as { doc: Record<string, (...a: unknown[]) => unknown> }).doc
    return Object.keys(d).length
  })

const placement = (page: Page, flat = BODY): Promise<Place | null> =>
  page.evaluate(
    (f) =>
      (
        window.skriv as unknown as {
          doc: { picturePlacement(f: number, o: number): Place | null }
        }
      ).doc.picturePlacement(f, 0),
    flat,
  )

const chips = (page: Page) => page.locator('#doc .anchor-chip')
const pics = (page: Page) => page.locator('#doc .flow img, #doc .page-images img')

async function withPicture(app: App, alt = ALT): Promise<void> {
  await app.open(LETTER)
  await app.select([BODY, 10])
  await insertFile(app.page, FILE, alt)
  await expect(pics(app.page).first()).toBeVisible()
}

/** A click on the first picture's middle (the flow takes the events, as for text). */
async function hit(page: Page, button: 'left' | 'right' = 'left'): Promise<void> {
  const b = await pics(page).first().boundingBox()
  if (!b) throw new Error('not drawn')
  await page.mouse.click(b.x + b.width / 2, b.y + b.height / 2, { button })
}

async function choose(page: Page, label: string): Promise<void> {
  await page.locator('.pic-bar .pic-place').click()
  await page.locator('.pic-menu').getByRole('menuitemradio', { name: label, exact: true }).click()
}

test.describe('placement', () => {
  test('a new picture is an [ht] float with an anchor chip', async ({ app, page }) => {
    await withPicture(app)
    expect(await hook(page)).toBeGreaterThan(0)
    expect(await placement(page)).toEqual({ mode: 'ht', anchor: '' })
    await expect(chips(page)).toHaveCount(1)
    await expect(chips(page)).toHaveText('Figur 1')
  })

  const entries: [string, Place][] = [
    ['Flydende: her, ellers nederst', { mode: 'hb', anchor: '' }],
    ['I tekst', { mode: 'inline', anchor: '' }],
    ['Firkant', { mode: 'square', anchor: 'char' }],
    ['Over og under', { mode: 'topbottom', anchor: 'char' }],
    ['Bag tekst', { mode: 'behind', anchor: 'char' }],
    ['Foran tekst', { mode: 'front', anchor: 'char' }],
    ['Fast på siden', { mode: 'square', anchor: 'page' }],
    ['Flydende: her, ellers øverst', { mode: 'ht', anchor: '' }],
  ]
  for (const [label, want] of entries) {
    test(`"${label}" is one undo step`, async ({ app, page }) => {
      await withPicture(app)
      const before = await placement(page)
      // Start from a different rule so the choice always changes something.
      if (label === 'Flydende: her, ellers øverst') await choose(page, 'I tekst')
      const from = await placement(page)
      await choose(page, label)
      expect(await placement(page)).toMatchObject({ ...want })
      await page.keyboard.press(`${MOD}+z`)
      expect(await placement(page)).toEqual(from)
      await page.keyboard.press(`${MOD}+y`)
      expect(await placement(page)).toMatchObject({ ...want })
      expect(before).not.toBeNull()
    })
  }

  test('the context menu offers the same eight choices', async ({ app, page }) => {
    await withPicture(app)
    await hit(page, 'right')
    await expect(page.locator('.pic-menu')).toBeVisible()
    await expect(page.locator('.pic-menu [role="menuitemradio"]')).toHaveCount(8)
    await page.keyboard.press('Escape')
    await expect(page.locator('.pic-menu')).toBeHidden()
  })

  test('arrow keys nudge a wrapped picture, Shift+arrow further, one undo each', async ({
    app,
    page,
  }) => {
    await withPicture(app)
    await choose(page, 'Firkant')
    const x0 = (await pics(page).first().boundingBox())?.x ?? 0
    await hit(page)
    await page.keyboard.press('ArrowRight')
    const x1 = (await pics(page).first().boundingBox())?.x ?? 0
    expect(x1).toBeGreaterThan(x0)
    await page.keyboard.press('Shift+ArrowRight')
    const x2 = (await pics(page).first().boundingBox())?.x ?? 0
    expect(x2 - x1).toBeGreaterThan(x1 - x0)
    await page.keyboard.press(`${MOD}+z`)
    expect((await pics(page).first().boundingBox())?.x).toBeCloseTo(x1, 0)
  })

  test('dragging a wrapped picture moves it, in one undo step', async ({ app, page }) => {
    await withPicture(app)
    await choose(page, 'Firkant')
    const b = await pics(page).first().boundingBox()
    if (!b) throw new Error('not drawn')
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2)
    await page.mouse.down()
    await page.mouse.move(b.x + b.width / 2 + 40, b.y + b.height / 2 + 30, { steps: 5 })
    await page.mouse.up()
    const a = await pics(page).first().boundingBox()
    expect(Math.abs((a?.x ?? 0) - b.x) + Math.abs((a?.y ?? 0) - b.y)).toBeGreaterThan(10)
    await page.keyboard.press(`${MOD}+z`)
    const u = await pics(page).first().boundingBox()
    expect(u?.x).toBeCloseTo(b.x, 0)
    expect(u?.y).toBeCloseTo(b.y, 0)
  })
})

test.describe('the chip', () => {
  test('"Vis ankre" hides and shows it; it is never in print', async ({ app, page }) => {
    await withPicture(app)
    // Off until asked for: the chips are noise to most people.
    const btn = page.locator('#toggle-anchors')
    await expect(btn).toBeVisible()
    await expect(btn).toHaveAttribute('aria-pressed', 'false')
    await expect(chips(page)).toBeHidden()
    await btn.click()
    await expect(chips(page)).toBeVisible()
    await btn.click()
    await expect(chips(page)).toBeHidden()
    await btn.click()
    await expect(chips(page)).toBeVisible()
    // The print drawing is made from the pages, not the view: no chips in it.
    await page.evaluate(() => window.dispatchEvent(new Event('beforeprint')))
    await expect(page.locator('#print-root')).toHaveCount(1)
    await expect(page.locator('#print-root .anchor-chip')).toHaveCount(0)
    await expect(page.locator('#print-root img')).not.toHaveCount(0)
    await page.evaluate(() => window.dispatchEvent(new Event('afterprint')))
  })

  test('Backspace after the picture removes it, as one undo step', async ({ app, page }) => {
    await withPicture(app)
    const len = (await app.text(BODY)).length
    await hit(page)
    await page.keyboard.press('Delete')
    await expect(pics(page)).toHaveCount(0)
    await expect(chips(page)).toHaveCount(0)
    expect((await app.text(BODY)).length).toBe(len - 1)
    await page.keyboard.press(`${MOD}+z`)
    await expect(pics(page)).toHaveCount(1)
    await page.keyboard.press(`${MOD}+y`)
    await expect(pics(page)).toHaveCount(0)
  })
})

test.describe('clipboard', () => {
  test('text/plain has the token, text/html a real <img>', async ({ app }) => {
    await withPicture(app)
    await app.select([BODY, 10], [BODY, 11])
    const c = await app.copy()
    expect(c.text).toContain(`%fig{${ALT}}`)
    expect(c.html).toContain('<img')
    expect(c.skriv).not.toBe('')
  })

  test('cut the chip, paste it two pages later: the picture moves and keeps its rule', async ({
    app,
    page,
  }) => {
    await withPicture(app)
    await choose(page, 'Flydende: her, ellers nederst')
    const pages0 = await page.evaluate(() => window.skriv.doc.sizes.length)
    await app.select([BODY, 10], [BODY, 11])
    const c = await app.copy(true)
    await expect(pics(page)).toHaveCount(0)
    // Two page breaks further on.
    await app.select([BODY, 0])
    await page.keyboard.press(`${MOD}+Enter`)
    await page.keyboard.press(`${MOD}+Enter`)
    expect(await page.evaluate(() => window.skriv.doc.sizes.length)).toBeGreaterThan(pages0)
    await app.paste(c)
    await expect(pics(page)).toHaveCount(1)
    await expect(chips(page)).toHaveCount(1)
    const mine = await page.evaluate(() => {
      const d = (
        window.skriv as unknown as {
          doc: { paras: unknown[]; picturePlacement(f: number, o: number): Place | null }
        }
      ).doc
      for (let f = 0; f < d.paras.length; f++) {
        const p = d.picturePlacement(f, 0)
        if (p) return p
      }
      return null
    })
    expect(mine).toEqual({ mode: 'hb', anchor: '' })
    await page.keyboard.press(`${MOD}+z`)
    await expect(pics(page)).toHaveCount(0)
  })

  test('the token pasted back re-creates the picture; an unknown token stays text', async ({
    app,
    page,
  }) => {
    await withPicture(app)
    await app.select([BODY, 10], [BODY, 11])
    const c = await app.copy()
    await app.select([BODY, 0])
    await app.paste({ text: c.text })
    await expect(pics(page)).toHaveCount(2)
    await app.select([BODY, 0])
    await app.paste({ text: '%fig{ukendt}' })
    await expect(pics(page)).toHaveCount(2)
    expect(await app.text(BODY)).toContain('%fig{ukendt}')
  })

  test('copy and paste into a second tab of the app', async ({ app, context }) => {
    await withPicture(app)
    await app.select([BODY, 10], [BODY, 11])
    const c = await app.copy()
    const second = await context.newPage()
    const other = new App(second, app.input)
    await other.open(LETTER)
    const before = await second.locator('#doc .flow img, #doc .page-images img').count()
    await other.select([BODY, 0])
    const chips0 = await second.locator('#doc .anchor-chip').count()
    await other.paste(c)
    await expect(second.locator('#doc .flow img, #doc .page-images img')).toHaveCount(before + 1)
    await expect(second.locator('#doc .anchor-chip')).toHaveCount(chips0 + 1)
  })
})

test.describe('accessibility', () => {
  for (const scheme of ['light', 'dark'] as const) {
    test(`chip, bar and menu pass axe in ${scheme}`, async ({ app, page }) => {
      await page.emulateMedia({ colorScheme: scheme })
      await withPicture(app)
      await page.locator('.pic-bar .pic-place').click()
      await expect(page.locator('.pic-menu')).toBeVisible()
      const r = await new AxeBuilder({ page }).include('#doc').include('.pic-menu').analyze()
      expect(r.violations).toEqual([])
    })
  }
})
