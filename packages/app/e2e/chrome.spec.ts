// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Floating chrome and its states: the typography pill never hides the work
// (the caret and the last line stay clear of it, clicks beside it reach the
// page), the find bar floats and keeps the current match clear of it, the
// header and the status row say one thing about saving, and "Skrivebeskyttet"
// is a real switch. See docs/design.md.

import type { Page } from '@playwright/test'
import { type App, expect, MOD, test } from './fixtures'
import { FILE } from './pics'

const LETTER = 'danish-municipal-letter.odt'
/** In the letter: the signature, a plain paragraph near the end. */
const SIGN = 15

const box = async (page: Page, sel: string) => {
  const b = await page.locator(sel).boundingBox()
  if (!b) throw new Error(`${sel} is not on screen`)
  return b
}

/** Scroll the document as far down as it goes. */
async function toEnd(page: Page): Promise<void> {
  await page.evaluate(() => {
    const s = document.getElementById('scroller') as HTMLElement
    s.scrollTop = s.scrollHeight
  })
}

async function lastPara(app: App): Promise<number> {
  return (await app.paraCount()) - 1
}

test.describe('the typography pill', () => {
  test('the last line can be scrolled above it', async ({ app, page }) => {
    await app.open(LETTER)
    await toEnd(page)
    const pill = await box(page, '#pill')
    // The page's bottom edge, drawn by the last page, is above the pill's top.
    const pages = await page.locator('#doc .pages > *').last().boundingBox()
    expect(pages).not.toBeNull()
    expect((pages?.y ?? 0) + (pages?.height ?? 0)).toBeLessThanOrEqual(pill.y)
  })

  test('the caret stays above it when Enter is pressed at the end', async ({ app, page }) => {
    await app.open(LETTER)
    const last = await lastPara(app)
    await app.caretAtEnd(last)
    for (let i = 0; i < 25; i++) {
      await page.keyboard.press('Enter')
      const caret = await box(page, '#doc .caret')
      const pill = await box(page, '#pill')
      expect(caret.y + caret.height, `after Enter ${i + 1}`).toBeLessThanOrEqual(pill.y)
    }
  })

  test('arrow keys into its band scroll the caret clear of it', async ({ app, page }) => {
    await app.open(LETTER)
    // Put the caret at the top of the document, then walk down with the keyboard.
    await app.select([0, 0])
    await page.keyboard.press(`${MOD}+End`)
    for (let i = 0; i < 6; i++) {
      await page.keyboard.press('ArrowUp')
    }
    for (let i = 0; i < 12; i++) {
      await page.keyboard.press('ArrowDown')
      const caret = await box(page, '#doc .caret')
      const pill = await box(page, '#pill')
      expect(caret.y + caret.height).toBeLessThanOrEqual(pill.y)
    }
  })

  test('a click beside the pill reaches the page', async ({ app, page }) => {
    await app.open(LETTER)
    await toEnd(page)
    const pill = await box(page, '#pill')
    // Left of the pill, at its height: the page (or the grey beside it), not the pill's surroundings.
    const hit = await page.evaluate(
      ([x, y]) => {
        const el = document.elementFromPoint(x as number, y as number)
        if (el?.closest('#pill')) return 'pill'
        // It has to be the page or the grey beside it, not just something other than the pill.
        return el?.closest('#doc, #scroller') ? 'page' : (el?.id ?? el?.className ?? 'nothing')
      },
      [pill.x - 12, pill.y + pill.height / 2],
    )
    expect(hit).toBe('page')
  })
})

test.describe('the find bar floats', () => {
  test('opening and closing it does not move the page', async ({ app, page }) => {
    await app.open(LETTER)
    const before = await box(page, '#doc')
    await page.keyboard.press(`${MOD}+f`)
    await expect(page.locator('#find')).toBeVisible()
    expect(await box(page, '#doc')).toEqual(before)
    await page.locator('#find-toggle').click()
    await expect(page.locator('#find-r')).toBeVisible()
    expect(await box(page, '#doc')).toEqual(before)
    await page.keyboard.press('Escape')
    await expect(page.locator('#find')).toBeHidden()
    expect(await box(page, '#doc')).toEqual(before)
  })

  test('is positioned over the viewport, not in the flow', async ({ app, page }) => {
    await app.open(LETTER)
    await page.keyboard.press(`${MOD}+f`)
    await expect(page.locator('#find')).toHaveCSS('position', 'absolute')
    const find = await box(page, '#find')
    const scroller = await box(page, '#scroller')
    expect(find.y).toBeGreaterThanOrEqual(scroller.y)
    expect(find.x + find.width).toBeLessThanOrEqual(scroller.x + scroller.width)
  })

  test('keeps clear of the outline in a narrow window', async ({ app, page }) => {
    await page.setViewportSize({ width: 800, height: 700 })
    await app.open(LETTER)
    // Shut by default where it would cover the page; here it is asked for.
    await page.locator('#toggle-outline').click()
    await expect(page.locator('#outline')).toBeVisible()
    await page.keyboard.press(`${MOD}+f`)
    await expect(page.locator('#find')).toBeVisible()
    const outline = await box(page, '#outline')
    const find = await box(page, '#find')
    expect(find.x).toBeGreaterThanOrEqual(outline.x + outline.width)
    expect(find.x + find.width).toBeLessThanOrEqual(800)
  })

  test('the current match is never under the bar', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([0, 0])
    await page.keyboard.press(`${MOD}+f`)
    await page.locator('#find-q').fill('e')
    await expect
      .poll(() => page.evaluate(() => window.skriv.find.matches.length))
      .toBeGreaterThan(10)
    for (let i = 0; i < 25; i++) {
      await page.keyboard.press('Enter')
      const cur = page.locator('#doc .find-hit.cur').first()
      await expect(cur).toBeVisible()
      const m = await cur.boundingBox()
      const bar = await box(page, '#find')
      if (!m) throw new Error('no current match drawn')
      const overlaps =
        m.x < bar.x + bar.width &&
        m.x + m.width > bar.x &&
        m.y < bar.y + bar.height &&
        m.y + m.height > bar.y
      expect(overlaps, `match ${i + 1} under the bar`).toBe(false)
    }
  })
})

test.describe('one story about saving', () => {
  test('the title bar speaks of the file, the status row of the browser copy', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('x')
    await expect(app.state).toHaveText('Ikke gemt')
    await expect(page.locator('#st-local')).toHaveText('Kopi i browseren', { timeout: 10_000 })
    // Neither says "gemt" about the other's subject.
    await expect(page.locator('#st-local')).not.toContainText('Gemt')
    await expect(page.locator('#st-local')).toHaveAttribute('title', /ikke i filen/)
    await expect(page.locator('#state')).toHaveAttribute('title', /Ikke gemt i filen/)
  })
})

test.describe('Skrivebeskyttet', () => {
  test('is a switch: on refuses typing, off edits again', async ({ app, page }) => {
    await app.open(LETTER)
    const mode = page.locator('#mode')
    await expect(mode).toHaveRole('button')
    await expect(mode).toHaveAttribute('aria-pressed', 'false')
    await expect(page.locator('#st-mode')).toBeHidden()
    const before = await app.text(SIGN)

    await mode.click()
    await expect(mode).toHaveAttribute('aria-pressed', 'true')
    await expect(page.locator('#st-mode')).toBeVisible()
    await expect(page.locator('#style-btn')).toBeDisabled()
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('nej')
    expect(await app.text(SIGN)).toBe(before)

    await mode.click()
    await expect(mode).toHaveAttribute('aria-pressed', 'false')
    await expect(page.locator('#st-mode')).toBeHidden()
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('ja')
    expect(await app.text(SIGN)).toBe(`${before}ja`)
  })

  test('is off until a document is open', async ({ app, page }) => {
    await app.start()
    await expect(page.locator('#mode')).toBeHidden()
  })

  test('the find bar follows it: replace goes away when it is on and comes back when off', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await page.keyboard.press(`${MOD}+h`)
    await expect(page.locator('#find-replace-row')).toBeVisible()
    await expect(page.locator('#find-toggle')).toBeVisible()
    const before = await box(page, '#doc')

    await page.locator('#mode').click()
    await expect(page.locator('#find')).toBeVisible()
    await expect(page.locator('#find-replace-row')).toBeHidden()
    await expect(page.locator('#find-toggle')).toBeHidden()
    await expect(page.locator('#find-replace-one')).toBeHidden()
    await expect(page.locator('#find-replace-all')).toBeHidden()
    // The bar floats: the page did not move.
    expect(await box(page, '#doc')).toEqual(before)
    // Searching still works while read-only.
    await page.locator('#find-q').fill('kommune')
    await expect(page.locator('#find-count')).toHaveText(/^\d+ af \d+$/)

    await page.locator('#mode').click()
    await expect(page.locator('#find-toggle')).toBeVisible()
    // It comes back closed, and opens by its toggle, and Ctrl+H.
    await expect(page.locator('#find-replace-row')).toBeHidden()
    await page.locator('#find-toggle').click()
    await expect(page.locator('#find-replace-row')).toBeVisible()
    await expect(page.locator('#find-replace-one')).toBeVisible()
  })

  test('half-typed picture text is saved by the switch, not thrown away', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([3, 10])
    await page.locator('#insert-btn').click()
    const chooser = page.waitForEvent('filechooser')
    await page.locator('#insert-menu').getByRole('menuitem', { name: 'Billede…' }).click()
    await (await chooser).setFiles(FILE)
    await expect(page.locator('#alt-editor')).toBeVisible()
    await page.keyboard.type('Et halvskrevet billede')
    await page.locator('#mode').click()
    await expect(page.locator('#alt-editor')).toBeHidden()
    await expect(page.locator('#mode')).toHaveAttribute('aria-pressed', 'true')
    await expect(page.locator('#doc .flow img[alt="Et halvskrevet billede"]')).toHaveCount(1)
  })

  test('the switch has its tip when it can be used', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#mode').hover()
    await expect(page.locator('.tip')).toHaveText(/Skift til skrivebeskyttet visning/)
  })
})
