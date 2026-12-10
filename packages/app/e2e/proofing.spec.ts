// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Spell checking while typing: squiggles under misspelled words (Danish and
// English both accepted), the suggestions menu, and the switch.

import { type App, expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
/** In the letter: the signature, a plain paragraph near the end. */
const SIGN = 15
/** Where a word typed after the signature starts. */
const AT = 'Byggesagsafdelingen '.length

/** Open the letter, wait for the dictionaries and the first check, and type a word after the signature. */
async function typed(app: App, word: string): Promise<number> {
  await app.open(LETTER)
  const before = await app.proofingReady()
  await app.caretAtEnd(SIGN)
  await app.page.keyboard.type(` ${word} `)
  return before
}

test.describe('spell checking', () => {
  test('a misspelled word gets a wavy line within a few seconds', async ({ app, page }) => {
    const before = await typed(app, 'kommunne')
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen kommunne ')
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })
    // Under the word, not elsewhere.
    const word = await app.pointAt(SIGN, AT + 4)
    const box = await page.locator('#doc .squig').last().boundingBox()
    expect(box).not.toBeNull()
    if (box) {
      expect(word.x).toBeGreaterThan(box.x)
      expect(word.x).toBeLessThan(box.x + box.width)
      expect(Math.abs(word.y - box.y)).toBeLessThan(20)
    }
  })

  test('Danish and English words are both accepted', async ({ app, page }) => {
    await app.open(LETTER)
    const before = await app.proofingReady()
    const since = await app.proofingCount()
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' deadline sagsbehandlingstid municipality blåbærgrød ')
    await app.proofingSettled(since)
    await expect(page.locator('#doc .squig')).toHaveCount(before)
  })

  test('the word being typed is left alone until typing stops', async ({ app, page }) => {
    await page.clock.install()
    await typed(app, 'xx')
    await page.keyboard.press('Backspace')
    await page.keyboard.press('Backspace')
    const since = await app.proofingCount()
    await page.keyboard.type('kommunne')
    // Caret at the end of the word: even after the worker checks the paragraph, no line yet.
    const n = await page.locator('#doc .squig').count()
    await page.clock.fastForward(350)
    await app.proofingSettled(since)
    expect(await page.locator('#doc .squig').count()).toBe(n)
    // After the typing pause expires, it is flagged.
    await page.clock.fastForward(1000)
    await expect.poll(() => page.locator('#doc .squig').count(), { timeout: 5000 }).toBe(n + 1)
  })

  test('right-click on the word shows suggestions; choosing one replaces it in one undo step', async ({
    app,
    page,
  }) => {
    const before = await typed(app, 'kommunne')
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })
    const p = await app.pointAt(SIGN, AT + 4)
    await page.mouse.click(p.x, p.y, { button: 'right' })
    const menu = page.locator('#spell-menu')
    await expect(menu).toBeVisible()
    await expect(menu).toHaveAttribute('role', 'menu')
    const sug = menu.locator('.sug')
    await expect(sug.first()).toBeVisible({ timeout: 8000 })
    expect(await sug.count()).toBeLessThanOrEqual(5)
    await expect(sug.first()).toHaveText('kommune')
    await expect(menu.getByRole('menuitem', { name: 'Ignorer' })).toBeVisible()
    await expect(menu.getByRole('menuitem', { name: 'Tilføj til ordbog' })).toBeVisible()

    await sug.first().click()
    await expect(menu).toBeHidden()
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen kommune ')
    await expect(page.locator('#doc .squig')).toHaveCount(before, { timeout: 5000 })
    // The caret is back in the document, after the new word.
    expect(await app.head()).toEqual([SIGN, AT + 'kommune'.length])
    await page.keyboard.press(`${MOD}+z`)
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen kommunne ')
  })

  test('the menu works from the keyboard: Alt+F7, arrows, Escape', async ({ app, page }) => {
    const before = await typed(app, 'kommunne')
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })
    await app.select([SIGN, AT + 3])
    await page.keyboard.press('Alt+F7')
    const menu = page.locator('#spell-menu')
    await expect(menu).toBeVisible()
    await expect(menu.locator('.sug').first()).toBeFocused({ timeout: 8000 })
    await page.keyboard.press('ArrowDown')
    await expect(menu.locator('button:focus')).toHaveCount(1)
    await page.keyboard.press('Escape')
    await expect(menu).toBeHidden()
    // Focus is back in the document, with the word still selected: typing replaces it.
    await page.keyboard.type('x')
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen x ')
  })

  test('"Tilføj til ordbog" removes the line, and the word is remembered', async ({
    app,
    page,
  }) => {
    const before = await typed(app, 'kommunne')
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })
    const p = await app.pointAt(SIGN, AT + 4)
    await page.mouse.click(p.x, p.y, { button: 'right' })
    await page.locator('#spell-menu').getByRole('menuitem', { name: 'Tilføj til ordbog' }).click()
    await expect(page.locator('#doc .squig')).toHaveCount(before)
    const stored = await page.evaluate(() => localStorage.getItem('skriv.dictionary'))
    expect(JSON.parse(stored ?? '[]')).toContain('kommunne')
    // Still accepted after a reload.
    await app.open(LETTER)
    await app.proofingReady()
    const since = await app.proofingCount()
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' kommunne ')
    await app.proofingSettled(since)
    expect(await page.locator('#doc .squig').count()).toBe(before)
  })

  test('"Ignorer" removes the line for this session', async ({ app, page }) => {
    const before = await typed(app, 'kommunne')
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })
    const p = await app.pointAt(SIGN, AT + 4)
    await page.mouse.click(p.x, p.y, { button: 'right' })
    await page.locator('#spell-menu').getByRole('menuitem', { name: 'Ignorer' }).click()
    await expect(page.locator('#doc .squig')).toHaveCount(before)
    expect(await page.evaluate(() => localStorage.getItem('skriv.dictionary'))).toBeNull()
  })

  test('the switch in the status row hides the lines, and is remembered', async ({ app, page }) => {
    const before = await typed(app, 'kommunne')
    const toggle = page.locator('#st-proofing')
    await expect(toggle).toHaveText('Stavekontrol: dansk og engelsk')
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })
    await toggle.click()
    await expect(toggle).toHaveText('Stavekontrol: fra')
    await expect(toggle).toHaveAttribute('aria-pressed', 'false')
    await expect(page.locator('#doc .squig')).toHaveCount(0)
    // Off: nothing is drawn while typing, and no menu.
    const since = await app.proofingCount()
    await page.keyboard.type('kommunne ')
    await page.evaluate(() => new Promise(requestAnimationFrame))
    expect(await app.proofingCount()).toBe(since)
    await expect(page.locator('#doc .squig')).toHaveCount(0)
    // Remembered.
    await app.open(LETTER)
    await expect(page.locator('#st-proofing')).toHaveText('Stavekontrol: fra')
    await expect(page.locator('#doc .squig')).toHaveCount(0)
    await page.locator('#st-proofing').click()
    await expect(page.locator('#st-proofing')).toHaveText('Stavekontrol: dansk og engelsk')
    await expect.poll(() => page.locator('#doc .squig').count()).toBe(before)
  })
})
