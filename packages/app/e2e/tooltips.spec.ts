// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The styled tooltips of the icon buttons: after a short hover or at once on
// keyboard focus, name and shortcut, away on Escape, a press or the pointer
// leaving, and never over the button.

import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
/** "Ctrl+B" or "⌘B" by the system. */
const KEYS = /(Ctrl\+|⌘)B/

const tip = (page: Page) => page.locator('.tip')

/** Select a word so the pill is there. */
async function withPill(app: import('./fixtures').App): Promise<void> {
  await app.open(LETTER)
  await app.select([15, 0], [15, 4])
  await expect(app.page.locator('#pill')).toBeVisible()
}

test.describe('tooltips', () => {
  test('hovering a button shows its name and shortcut after a moment, beside it, not on it', async ({
    app,
    page,
  }) => {
    await withPill(app)
    const bold = page.locator('#bold')
    // No native tooltip is left.
    await expect(bold).not.toHaveAttribute('title', /.*/)
    await bold.hover()
    // Not at once.
    await expect(tip(page)).toBeHidden()
    await expect(tip(page)).toBeVisible()
    await expect(tip(page)).toContainText('Fed')
    await expect(tip(page).locator('.tip-keys')).toHaveText(KEYS)
    const font = await tip(page)
      .locator('.tip-keys')
      .evaluate((e) => getComputedStyle(e).fontFamily)
    expect(font).toMatch(/mono/i)
    const [t, b] = await Promise.all([tip(page).boundingBox(), bold.boundingBox()])
    if (!t || !b) throw new Error('no boxes')
    const overlap =
      t.x < b.x + b.width && t.x + t.width > b.x && t.y < b.y + b.height && t.y + t.height > b.y
    expect(overlap).toBe(false)
    // The button's name and shortcut are for assistive technology as they were; the tip is not read.
    await expect(bold).toHaveAttribute('aria-label', 'Fed')
    await expect(bold).toHaveAttribute('aria-keyshortcuts', /(Meta|Control)\+B/)
    await expect(tip(page)).toHaveAttribute('aria-hidden', 'true')
    // The pointer leaving takes it away.
    await page.mouse.move(5, 300)
    await expect(tip(page)).toBeHidden()
  })

  test('a press takes it away and it does not come back for that hover', async ({ app, page }) => {
    await page.clock.install()
    await withPill(app)
    await page.locator('#bold').hover()
    await expect(tip(page)).toBeVisible()
    await page.mouse.down()
    await expect(tip(page)).toBeHidden()
    await page.mouse.up()
    await page.clock.fastForward(700)
    await expect(tip(page)).toBeHidden()
  })

  test('keyboard focus shows it at once; Escape takes it away', async ({ app, page }) => {
    await app.open(LETTER)
    // Focus that a key gave (the last thing was the keyboard), not a click.
    await page.keyboard.press('Shift')
    await page.locator('#palette-btn').focus()
    await expect(page.locator('#palette-btn')).toBeFocused()
    await expect(tip(page)).toBeVisible({ timeout: 300 })
    await expect(tip(page)).toContainText('Kommandoer')
    await expect(tip(page).locator('.tip-keys')).toHaveText(/(Ctrl\+|⌘)\./)
    await page.keyboard.press('Escape')
    await expect(tip(page)).toBeHidden()
    // Still focused, still no tip.
    await expect(page.locator('#palette-btn')).toBeFocused()
    await expect(tip(page)).toBeHidden()
  })

  test('in the dark theme it is on the inverse surface and readable', async ({ app, page }) => {
    await page.emulateMedia({ colorScheme: 'dark' })
    await withPill(app)
    await page.locator('#italic').hover()
    await expect(tip(page)).toBeVisible()
    const [bg, fg] = await tip(page).evaluate((e) => {
      const s = getComputedStyle(e)
      return [s.backgroundColor, s.color]
    })
    expect(bg).not.toBe(fg)
    expect(bg).not.toBe('rgba(0, 0, 0, 0)')
  })

  test('aria-keyshortcuts uses spec names, and the find buttons name only keys that work anywhere', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await expect(page.locator('#find-close')).toHaveAttribute('aria-keyshortcuts', 'Escape')
    await expect(page.locator('#find-next')).toHaveAttribute('aria-keyshortcuts', 'F3')
    await expect(page.locator('#find-prev')).toHaveAttribute('aria-keyshortcuts', 'Shift+F3')
    // The tip still shows the Enter keys the field takes.
    expect(await page.locator('#find-next').getAttribute('data-tip-keys')).toContain('enter')
  })

  test('buttons added later get their aria-keyshortcuts', async ({ app, page }) => {
    await app.open(LETTER)
    await page.evaluate(() => {
      const b = document.createElement('button')
      b.id = 'late'
      b.dataset.tip = 'Sent'
      b.dataset.tipKeys = 'mod+shift+x'
      document.querySelector('#find-next')?.parentElement?.append(b)
    })
    await expect(page.locator('#late')).toHaveAttribute('aria-keyshortcuts', /\+Shift\+X$/)
  })

  test('the tip goes when its button is disabled or hidden', async ({ app, page }) => {
    await withPill(app)
    const bold = page.locator('#bold')
    await bold.hover()
    await expect(tip(page)).toBeVisible()
    await bold.evaluate((e) => e.setAttribute('disabled', ''))
    await expect(tip(page)).toBeHidden()
    await bold.evaluate((e) => e.removeAttribute('disabled'))
    await page.mouse.move(5, 300)
    await bold.hover()
    await expect(tip(page)).toBeVisible()
    await page.locator('#pill').evaluate((e) => e.setAttribute('hidden', ''))
    await expect(tip(page)).toBeHidden()
  })
})
