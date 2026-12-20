// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Fonts on demand: a document's first page needs only the faces its text
// uses, the other faces come after it, every file is fetched once, and a
// face is never missing when a layout needs it.

import type { Page } from '@playwright/test'
import { expect, MOD, test } from './fixtures'

/** A generated sample whose text is all Liberation Serif Regular. */
const REGULAR_ONLY = 'sections-columns.odt'
const REGULAR = 'LiberationSerif-Regular.ttf'
const BOLD = 'LiberationSerif-Bold.ttf'
const ALL = 20

/**
 * Serve every font file except the regular serif only when `release()` is
 * called, and note each request. The page cannot depend on what is held.
 */
async function hold(page: import('@playwright/test').Page) {
  const requests: string[] = []
  let release!: () => void
  const gate = new Promise<void>((r) => {
    release = r
  })
  await page.route('**/fonts/*.ttf', async (route) => {
    const file = route.request().url().split('/').pop() ?? ''
    requests.push(file)
    if (file !== REGULAR) await gate
    await route.continue()
  })
  return { requests, release }
}

const used = (page: import('@playwright/test').Page) =>
  page.evaluate(() => JSON.parse(window.skriv.session.needed_faces()) as string[])

/** The document's faces the page has registered (the chrome's Instrument Sans left out). */
function layoutFaces(page: Page): Promise<number> {
  return page.evaluate(
    () =>
      [...document.fonts].filter((f) =>
        /^(Liberation|Carlito|Caladea)/.test(f.family.replace(/"/g, '')),
      ).length,
  )
}

test.describe('fonts on demand', () => {
  test('a delayed formatted paste cannot overwrite a later selection', async ({ app, page }) => {
    const gate = await hold(page)
    await app.open(REGULAR_ONLY, { faces: false })
    const flat = await app.findPara(20)
    const before = await app.text(flat)
    await app.select([flat, 2])
    await app.paste({ html: '<b>forsinket</b>', text: 'forsinket' })
    await app.select([flat, 12], [flat, 8])
    gate.release()
    await app.ready()
    expect(await app.text(flat)).toBe(before)
    expect(await app.anchor()).toEqual([flat, 8])
    expect(await app.head()).toEqual([flat, 12])
  })

  test('a regular-only document draws its first page with one face', async ({ app, page }) => {
    const h = await hold(page)
    await app.open(REGULAR_ONLY, { faces: false })
    // The page is up (text drawn) while the other seven faces are still held.
    await expect(page.locator('.flow .r').first()).toBeVisible()
    expect(await used(page)).toEqual([REGULAR])
    expect(await layoutFaces(page)).toBe(1)
    h.release()
    // Then the rest come, each file once.
    await expect.poll(() => layoutFaces(page)).toBe(ALL)
    expect([...h.requests].sort()).toEqual([...new Set(h.requests)].sort())
    expect(h.requests.length).toBe(ALL)
  })

  test('a document that uses sans and bold asks for those first', async ({ app, page }) => {
    const h = await hold(page)
    await page.goto('/?doc=samples/danish-municipal-letter.odt')
    // The page waits for the sans faces it needs, not for the other five.
    await expect.poll(() => h.requests.length).toBeGreaterThanOrEqual(1)
    h.release()
    await app.ready()
    expect((await used(page)).sort()).toEqual([
      'LiberationSans-Bold.ttf',
      'LiberationSans-Regular.ttf',
      REGULAR,
    ])
    await expect.poll(() => layoutFaces(page)).toBe(ALL)
    expect(h.requests.length).toBe(ALL)
  })

  test('bold made before its face has arrived waits for it, then shows bold glyphs', async ({
    app,
    page,
  }) => {
    const h = await hold(page)
    await app.open(REGULAR_ONLY, { faces: false })
    const p = await app.findPara(20)
    await app.select([p, 5], [p, 0])
    await page.keyboard.press(`${MOD}+b`)
    // Nothing was laid out with the wrong face: still not bold, and the core
    // never lacked a face it needed.
    await expect.poll(() => h.requests).toContain(BOLD)
    expect((await app.charState([p, 0], [p, 5])).bold).toBe(false)
    h.release()
    await expect.poll(async () => (await app.charState([p, 0], [p, 5])).bold).toBe(true)
    expect(await page.evaluate(() => window.skriv.session.missing_faces())).toBe('[]')
    expect(await used(page)).toContain(BOLD)
    // The line's first run is bold in the core's output, in the face the
    // browser has loaded.
    const run = await page.evaluate((i) => {
      const id = window.skriv.doc.paras[i]?.id
      return window.skriv.doc.pages.flat().find((l) => l.id === id)?.runs[0]
    }, p)
    expect(run?.[6]).toBe(true)
    expect(
      await page.evaluate(() =>
        [...document.fonts].some(
          (f) => f.family.includes('Liberation Serif') && f.weight === 'bold',
        ),
      ),
    ).toBe(true)
  })

  test('bold after the background fetch is applied at once', async ({ app, page }) => {
    await app.open(REGULAR_ONLY)
    await expect.poll(() => layoutFaces(page)).toBe(ALL)
    const p = await app.findPara(20)
    await app.select([p, 5], [p, 0])
    await page.keyboard.press(`${MOD}+b`)
    await expect.poll(async () => (await app.charState([p, 0], [p, 5])).bold).toBe(true)
    expect(await page.evaluate(() => window.skriv.session.missing_faces())).toBe('[]')
  })
})
