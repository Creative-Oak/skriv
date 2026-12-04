// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Language tools: the language of a paragraph or a selection ("Sprog" in the
// Formatér menu, the status bar), grammar issues with their own underline
// and menu, and the personal dictionary ("Personlig ordbog").

import AxeBuilder from '@axe-core/playwright'
import { type App, expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
/** In the letter: the signature, a plain paragraph near the end. */
const SIGN = 15
/** Where a word typed after the signature starts. */
const AT = 'Byggesagsafdelingen '.length

/** Open the letter, wait for the checker and its first full pass. Returns the lines the letter itself has. */
async function ready(app: App): Promise<number> {
  const { page } = app
  await app.open(LETTER)
  await page.waitForFunction(
    () => window.skriv.proofing.state === 'ready' && window.skriv.proofing.stats.bulkMs !== null,
  )
  await page.waitForTimeout(500)
  return page.locator('#doc .squig').count()
}

async function sprog(app: App, name: string): Promise<void> {
  await app.page.locator('#format-btn').click()
  const menu = app.page.locator('#format-menu')
  await expect(menu).toBeVisible()
  await menu.getByRole('group', { name: 'Sprog' }).getByRole('menuitemradio', { name }).click()
  await expect(menu).toBeHidden()
}

const runs = (app: App, flat: number) =>
  app.page.evaluate((f) => [...window.skriv.doc.languageRuns(f)], flat)

test.describe('the language of text', () => {
  test('a paragraph set to Danish, English or no proofing is checked that way, in one undo step', async ({
    app,
    page,
  }) => {
    const before = await ready(app)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' municipality ')
    // Unmarked: either language is enough.
    await page.waitForTimeout(1500)
    await expect(page.locator('#doc .squig')).toHaveCount(before)
    await expect(page.locator('#st-lang')).toHaveText('Automatisk')

    await sprog(app, 'Dansk')
    await expect(page.locator('#st-lang')).toHaveText('Dansk')
    const n = [...(await app.text(SIGN))].length
    expect(await runs(app, SIGN)).toEqual([0, n, 1])
    // "municipality" is not Danish.
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })

    await sprog(app, 'Engelsk')
    await expect(page.locator('#st-lang')).toHaveText('Engelsk')
    // "Byggesagsafdelingen" is not English; "municipality" is.
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })

    await sprog(app, 'Ingen korrektur')
    await expect(page.locator('#st-lang')).toHaveText('Ingen korrektur')
    await expect(page.locator('#doc .squig')).toHaveCount(before, { timeout: 5000 })

    // Each choice was one undo step: back through English and Danish to none.
    await page.keyboard.press(`${MOD}+z`)
    await expect(page.locator('#st-lang')).toHaveText('Engelsk')
    await page.keyboard.press(`${MOD}+z`)
    await expect(page.locator('#st-lang')).toHaveText('Dansk')
    await page.keyboard.press(`${MOD}+z`)
    await expect(page.locator('#st-lang')).toHaveText('Automatisk')
    expect(await runs(app, SIGN)).toEqual([])
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen municipality ')
    await expect(page.locator('#doc .squig')).toHaveCount(before, { timeout: 5000 })
  })

  test('a selection gets the language; the status bar follows the caret', async ({ app, page }) => {
    const before = await ready(app)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' municipality ')
    // Only the typed word, as Danish.
    await app.select([SIGN, AT + 12], [SIGN, AT])
    await sprog(app, 'Dansk')
    expect(await runs(app, SIGN)).toEqual([AT, AT + 12, 1])
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })
    await app.select([SIGN, AT + 3])
    await expect(page.locator('#st-lang')).toHaveText('Dansk')
    await app.select([SIGN, 3])
    await expect(page.locator('#st-lang')).toHaveText('Automatisk')
    await app.select([SIGN, AT + 12], [SIGN, 3])
    await expect(page.locator('#st-lang')).toHaveText('Flere sprog')
  })

  test('the language is kept in the browser copy: reload and "Fortsæt"', async ({ app, page }) => {
    await ready(app)
    await app.caretAtEnd(SIGN)
    await sprog(app, 'Engelsk')
    await expect(page.locator('#st-local')).toHaveText('Gemt i browseren')
    await app.start()
    await page.locator('#resume-btn').click()
    await app.ready()
    const n = [...(await app.text(SIGN))].length
    expect(await runs(app, SIGN)).toEqual([0, n, 2])
    await app.select([SIGN, 4])
    await expect(page.locator('#st-lang')).toHaveText('Engelsk')
  })
})

test.describe('grammar', () => {
  /** Type a repeated word at the end of the signature and wait for its line. */
  async function repeated(app: App): Promise<void> {
    const before = await ready(app)
    expect(before).toBeGreaterThanOrEqual(0)
    await app.caretAtEnd(SIGN)
    await app.page.keyboard.type(' det det ')
    await expect(app.page.locator('#doc .gsquig')).toHaveCount(1, { timeout: 5000 })
  }

  test('a repeated word gets a dashed line of its own, and a menu with the fix', async ({
    app,
    page,
  }) => {
    await repeated(app)
    // Not the red wavy line: a different element, drawn with its own pattern.
    await expect(page.locator('#doc .gsquig')).toHaveCSS('background-image', /stroke/)
    const p = await app.pointAt(SIGN, AT + 5)
    await page.mouse.click(p.x, p.y, { button: 'right' })
    const menu = page.locator('#spell-menu')
    await expect(menu).toBeVisible()
    await expect(menu).toHaveAttribute('aria-label', 'Grammatik')
    await expect(menu).toContainText('Ordet "det" står to gange.')
    await expect(menu.getByRole('menuitem', { name: 'det', exact: true })).toBeVisible()
    await expect(menu.getByRole('menuitem', { name: 'Ignorer' })).toBeVisible()
    // Grammar has no "add to dictionary".
    await expect(menu.getByRole('menuitem', { name: 'Tilføj til ordbog' })).toHaveCount(0)
    await menu.locator('.sug').first().click()
    await expect(menu).toBeHidden()
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen det ')
    await expect(page.locator('#doc .gsquig')).toHaveCount(0, { timeout: 5000 })
    // One undo step.
    await page.keyboard.press(`${MOD}+z`)
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen det det ')
    await expect(page.locator('#doc .gsquig')).toHaveCount(1, { timeout: 5000 })
  })

  test('"Ignorer" removes the line for this session; Alt+F7 opens the menu from the keyboard', async ({
    app,
    page,
  }) => {
    await repeated(app)
    await app.select([SIGN, AT + 1])
    await page.keyboard.press('Alt+F7')
    const menu = page.locator('#spell-menu')
    await expect(menu).toBeVisible()
    await expect(menu.locator('.sug').first()).toBeFocused({ timeout: 3000 })
    await menu.getByRole('menuitem', { name: 'Ignorer' }).click()
    await expect(page.locator('#doc .gsquig')).toHaveCount(0)
  })

  test('Danish "at" with a present tense verb is caught in text marked Danish', async ({
    app,
    page,
  }) => {
    await ready(app)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' Det er svært at går der. ')
    await sprog(app, 'Dansk')
    await expect(page.locator('#doc .gsquig')).toHaveCount(1, { timeout: 5000 })
    const p = await app.pointAt(SIGN, 'Byggesagsafdelingen Det er svært at '.length + 1)
    await page.mouse.click(p.x, p.y, { button: 'right' })
    await page.locator('#spell-menu').locator('.sug', { hasText: 'gå' }).click()
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen Det er svært at gå der. ')
  })
})

test.describe('the personal dictionary', () => {
  async function dialog(app: App) {
    await app.page.locator('#format-btn').click()
    await app.page.getByRole('menuitem', { name: 'Personlig ordbog…' }).click()
    const d = app.page.locator('#dict-dialog')
    await expect(d).toBeVisible()
    return d
  }

  test('add a word in the dialog: it stops being flagged at once, and after a reload; remove brings the line back', async ({
    app,
    page,
  }) => {
    const before = await ready(app)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' kommunne ')
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })

    const d = await dialog(app)
    await expect(d.getByRole('heading', { name: 'Personlig ordbog' })).toBeVisible()
    await expect(d).toContainText('Ordbogen er tom.')
    await d.getByLabel('Nyt ord').fill('kommunne')
    await d.getByRole('button', { name: 'Tilføj' }).click()
    await expect(d.getByRole('list', { name: 'Ord i ordbogen' })).toContainText('kommunne')
    await expect(d).toContainText('kommunne er tilføjet.')
    // Live: the checker is told, and the line goes without a reload.
    await expect(page.locator('#doc .squig')).toHaveCount(before, { timeout: 5000 })
    expect(
      JSON.parse((await page.evaluate(() => localStorage.getItem('skriv.dictionary'))) ?? '[]'),
    ).toEqual(['kommunne'])
    // The same word again is not added twice; a bad one is refused.
    await d.getByLabel('Nyt ord').fill('Kommunne')
    await d.getByRole('button', { name: 'Tilføj' }).click()
    await expect(d).toContainText('allerede i ordbogen')
    await d.getByLabel('Nyt ord').fill('to ord')
    await d.getByRole('button', { name: 'Tilføj' }).click()
    await expect(d).toContainText('Skriv ét ord uden mellemrum.')
    await d.getByRole('button', { name: 'Luk' }).click()
    await expect(d).toBeHidden()
    // Focus is back in the document.
    await page.keyboard.type('x')
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen kommunne x')

    // After a reload: still accepted.
    await app.open(LETTER)
    await page.waitForFunction(
      () => window.skriv.proofing.state === 'ready' && window.skriv.proofing.stats.bulkMs !== null,
    )
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' kommunne ')
    await page.waitForTimeout(1500)
    expect(await page.locator('#doc .squig').count()).toBe(before)
    const d2 = await dialog(app)
    await expect(d2.getByRole('list', { name: 'Ord i ordbogen' })).toContainText('kommunne')
    // Remove it: flagged again, and gone from the list and from storage.
    await d2.getByRole('button', { name: 'Fjern kommunne' }).click()
    await expect(d2).toContainText('Ordbogen er tom.')
    await d2.getByRole('button', { name: 'Luk' }).click()
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })
    expect(
      JSON.parse((await page.evaluate(() => localStorage.getItem('skriv.dictionary'))) ?? '[]'),
    ).toEqual([])
  })

  test('"Tilføj til ordbog" in the menu shows in the dialog', async ({ app, page }) => {
    const before = await ready(app)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' Birkx ')
    await expect(page.locator('#doc .squig')).toHaveCount(before + 1, { timeout: 5000 })
    const p = await app.pointAt(SIGN, AT + 2)
    await page.mouse.click(p.x, p.y, { button: 'right' })
    await page.locator('#spell-menu').getByRole('menuitem', { name: 'Tilføj til ordbog' }).click()
    await expect(page.locator('#doc .squig')).toHaveCount(before, { timeout: 5000 })
    const d = await dialog(app)
    // As typed, capital and all; matched without regard to case.
    await expect(d.getByRole('list', { name: 'Ord i ordbogen' })).toContainText('Birkx')
  })

  test('the dialog and the Formatér menu pass axe', async ({ app, page }) => {
    await ready(app)
    await page.locator('#format-btn').click()
    const menu = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze()
    expect(
      menu.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`),
    ).toEqual([])
    await page.keyboard.press('Escape')
    await app.caretAtEnd(SIGN)
    const d = await dialog(app)
    await d.getByLabel('Nyt ord').fill('birkord')
    await d.getByRole('button', { name: 'Tilføj' }).click()
    const r = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze()
    expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual(
      [],
    )
  })
})
