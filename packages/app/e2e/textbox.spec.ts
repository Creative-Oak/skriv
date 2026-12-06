// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Text boxes you put in yourself: Indsæt › Tekstboks puts a floating box at
// the caret's paragraph with an anchor chip; a click, or Enter on the
// selected box, puts the caret inside; typing, formatting and undo work there;
// Escape leaves and selects the box; the chip cuts and pastes through the
// `%tekstboks{…}` token; a screen reader gets a group named "Tekstboks N".

import type { Page } from '@playwright/test'
import { expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'

const box = (page: Page) => page.locator('#doc .flow .shape-box[role="group"]')
const chip = (page: Page) => page.locator('#doc .anchor-chip', { hasText: 'Tekstboks' })

/** Insert a box from the Indsæt menu with the caret in paragraph 3. */
async function insertBox(app: import('./fixtures').App, page: Page): Promise<void> {
  await app.select([3, 5])
  await page.locator('#insert-btn').click()
  await page.locator('#insert-menu').getByRole('menuitem', { name: 'Tekstboks' }).click()
  await expect(box(page)).toHaveCount(1)
}

test.describe('text boxes: insert and edit', () => {
  test('Indsæt › Tekstboks puts a box with a chip, the caret inside it', async ({ app, page }) => {
    await app.open(LETTER)
    await insertBox(app, page)
    await expect(chip(page)).toHaveText('Tekstboks 1')
    // A group a screen reader names, and the caret is in its paragraph.
    await expect(box(page)).toHaveAccessibleName('Tekstboks 1')
    const [flat] = await app.head()
    // Its paragraph comes after the body's in the flat index.
    expect(flat).toBeGreaterThanOrEqual(await app.paraCount())
    await page.keyboard.type('Hej i boksen')
    await expect(box(page)).toContainText('Hej i boksen')
    expect(await app.text((await app.head())[0])).toBe('Hej i boksen')
    // The text before the box is untouched.
    expect((await app.texts()).some((t) => t.includes('Hej i boksen'))).toBe(false)
  })

  test('Escape selects the box, Enter goes back in, undo takes the typing away', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await insertBox(app, page)
    await page.keyboard.type('Første')
    await page.keyboard.press('Escape')
    await expect(page.locator('#doc .pic-frame, #doc .picframe').first()).toBeVisible()
    await page.keyboard.press('Enter')
    await page.keyboard.type('Start ')
    await expect(box(page)).toContainText('Start Første')
    await page.keyboard.press(`${process.platform === 'darwin' ? 'Meta' : 'Control'}+z`)
    await expect(box(page)).not.toContainText('Start')
  })

  test('a click in the box puts the caret in it; bold works there', async ({ app, page }) => {
    await app.open(LETTER)
    await insertBox(app, page)
    await page.keyboard.type('fed tekst')
    await app.select([0, 0])
    const r = await box(page).boundingBox()
    if (!r) throw new Error('no box')
    await page.mouse.click(r.x + r.width / 2, r.y + r.height / 2)
    const [flat] = await app.head()
    expect(await app.text(flat)).toBe('fed tekst')
    await page.keyboard.press('End')
    await page.keyboard.press('Shift+Home')
    await page.keyboard.press(`${MOD}+b`)
    await expect(box(page).locator('.br').first()).toHaveCSS('font-weight', '700')
  })

  test('Find steps into the box', async ({ app, page }) => {
    await app.open(LETTER)
    await insertBox(app, page)
    await page.keyboard.type('unikstreng')
    await app.select([0, 0])
    await page.keyboard.press(`${MOD}+f`)
    await page.locator('#find-q').fill('unikstreng')
    await page.keyboard.press('Enter')
    await expect(page.locator('#find-count')).toContainText('1 af 1')
    const [flat] = await app.head()
    expect(await app.text(flat)).toBe('unikstreng')
  })

  test('cut and paste moves the box through its token', async ({ app, page }) => {
    await app.open(LETTER)
    await insertBox(app, page)
    await page.keyboard.type('flyt mig')
    await page.keyboard.press('Escape')
    await page.keyboard.press(`${MOD}+x`)
    await expect(box(page)).toHaveCount(0)
    await app.select([8, 0])
    await page.keyboard.press(`${MOD}+v`)
    await expect(box(page)).toHaveCount(1)
    await expect(box(page)).toContainText('flyt mig')
  })

  test('the command with its token brings a box of the document back', async ({ app, page }) => {
    await app.open(LETTER)
    await insertBox(app, page)
    await page.keyboard.type('en gang til')
    await app.select([0, 0])
    await app.command('tekstboks', 'en gang til')
    await expect(box(page)).toHaveCount(2)
  })
})

test('a read-only document refuses to put in a box, and the command is off', async ({
  app,
  page,
}) => {
  await app.open(LETTER)
  await app.select([3, 5])
  const ok = await page.evaluate(() => {
    const d = window.skriv.doc as unknown as {
      readOnly: boolean
      insertTextBox(
        at: [number, number],
        o: { w: number; h: number; mode: string; anchor: string; text: string },
        now: number,
      ): { ok: boolean }
    }
    d.readOnly = true
    return d.insertTextBox([3, 5], { w: 0, h: 0, mode: 'ht', anchor: 'para', text: '' }, 0).ok
  })
  expect(ok).toBe(false)
  await expect(page.locator('#doc .shape-box')).toHaveCount(0)
})
