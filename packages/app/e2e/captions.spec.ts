// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Numbered captions and cross-references: Indsæt › Billedtekst… puts "Figur N:
// text" with the picture, the numbers follow document order, Indsæt ›
// Henvisning… makes a reference that follows its target and breaks when the
// target goes, Ctrl+click jumps to it, "Find brudte henvisninger" lists the
// broken ones, and axe passes in light and dark.

import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { type App, expect, MOD, test } from './fixtures'
import { insertFile } from './pics'

const LETTER = 'danish-municipal-letter.odt'

const frames = (page: Page) => page.locator('#doc .flow .shape-box[role="group"]')

/** The caption lines of the frames, in the order they are drawn. */
async function captionTexts(page: Page): Promise<string[]> {
  const n = await frames(page).count()
  const out: string[] = []
  for (let i = 0; i < n; i++) out.push(((await frames(page).nth(i).textContent()) ?? '').trim())
  return out
}

/** A picture at (flat, 5), captioned `text` with the dialog. */
async function figure(app: App, page: Page, flat: number, text: string): Promise<void> {
  await app.select([flat, 5])
  await insertFile(page)
  await page.locator('#insert-btn').click()
  await page.locator('#insert-menu').getByRole('menuitem', { name: 'Billedtekst…' }).click()
  await expect(page.locator('#cap-dialog')).toBeVisible()
  await page.locator('#cap-text').fill(text)
  await page.locator('#cap-ok').click()
  await expect(page.locator('#cap-dialog')).toBeHidden()
}

/** Where picture number `n` of paragraph `flat` has its anchor character. */
async function chipAt(page: Page, flat: number): Promise<number> {
  return page.evaluate((f) => {
    const doc = window.skriv.doc as unknown as { picturesOf(f: number): [{ t: number }, number][] }
    return doc.picturesOf(f)[0]?.[0].t ?? -1
  }, flat)
}

/** Cut the picture (and its caption) of paragraph `flat` and paste it at the start of paragraph `to`. */
async function moveFigure(app: App, page: Page, flat: number, to: number): Promise<void> {
  const t = await chipAt(page, flat)
  await app.select([flat, t + 1], [flat, t])
  const clip = await app.copy(true)
  await app.select([to, 0])
  await app.paste({ text: clip.text, html: clip.html, skriv: clip.skriv })
}

async function twoFigures(app: App, page: Page): Promise<void> {
  await app.open(LETTER)
  await figure(app, page, 6, 'Anden')
  await figure(app, page, 3, 'Første')
  await expect(frames(page)).toHaveCount(2)
}

async function pickReference(page: Page, name: RegExp | string): Promise<void> {
  await page.locator('#insert-btn').click()
  await page.locator('#insert-menu').getByRole('menuitem', { name: 'Henvisning…' }).click()
  await expect(page.locator('#ref-dialog')).toBeVisible()
  await page.locator('#ref-list label', { hasText: name }).click()
  await page.locator('#ref-ok').click()
  await expect(page.locator('#ref-dialog')).toBeHidden()
}

test.describe('captions', () => {
  test('Billedtekst… puts "Figur 1: text" with the picture, below it', async ({ app, page }) => {
    await app.open(LETTER)
    await figure(app, page, 3, 'Et billede')
    await expect(frames(page)).toHaveCount(1)
    await expect(frames(page)).toContainText('Figur 1: Et billede')
    await expect(frames(page).locator('img')).toHaveCount(1)
    // The picture is above its caption.
    const img = await frames(page).locator('img').boundingBox()
    const txt = await frames(page).locator('.br').first().boundingBox()
    if (!img || !txt) throw new Error('not drawn')
    expect(txt.y).toBeGreaterThanOrEqual(img.y + img.height - 1)
  })

  test('the palette and %billedtekst offer it', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([3, 5])
    await insertFile(page)
    await page.keyboard.press(`${MOD}+/`)
    await page.locator('#palette-q').fill('billedtekst')
    await expect(page.locator('#palette-list [role=option]').first()).toContainText('Billedtekst')
    await page.keyboard.press('Enter')
    await expect(page.locator('#cap-dialog')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.locator('#cap-dialog')).toBeHidden()
  })

  test('the picture menu has Billedtekst…, off when there is one', async ({ app, page }) => {
    await app.open(LETTER)
    await figure(app, page, 3, 'Et')
    await frames(page).first().click({ button: 'right', force: true })
    const item = page.locator('.pic-menu').getByRole('menuitem', { name: 'Billedtekst…' })
    await expect(item).toBeDisabled()
  })

  test('the number follows the order: moving a figure swaps the numbers; undo swaps back', async ({
    app,
    page,
  }) => {
    await twoFigures(app, page)
    expect(await captionTexts(page)).toEqual(['Figur 1: Første', 'Figur 2: Anden'])
    await moveFigure(app, page, 6, 2)
    await expect(frames(page)).toHaveCount(2)
    await expect.poll(() => captionTexts(page)).toEqual(['Figur 1: Anden', 'Figur 2: Første'])
    // The paste and the cut are two steps.
    await page.keyboard.press(`${MOD}+z`)
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => captionTexts(page)).toEqual(['Figur 1: Første', 'Figur 2: Anden'])
  })

  test('a caption is one undo step', async ({ app, page }) => {
    await app.open(LETTER)
    await figure(app, page, 3, 'Ét trin')
    await expect(frames(page)).toContainText('Figur 1: Ét trin')
    // The caption goes, the picture stays (a picture with no caption is not a frame).
    await page.keyboard.press(`${MOD}+z`)
    await expect(frames(page)).toHaveCount(0)
    await expect(page.locator('#doc img').first()).toBeVisible()
  })
})

test.describe('cross-references', () => {
  test('Henvisning… makes "Figur 2" that follows a reorder', async ({ app, page }) => {
    await twoFigures(app, page)
    await app.select([9, 0])
    await pickReference(page, 'Anden')
    await expect.poll(() => app.text(9)).toContain('Figur 2')
    await moveFigure(app, page, 6, 2)
    await expect.poll(() => captionTexts(page)).toEqual(['Figur 1: Anden', 'Figur 2: Første'])
    await expect.poll(() => app.text(9)).toContain('Figur 1')
  })

  test('the picker lists targets with their numbers and searches', async ({ app, page }) => {
    await twoFigures(app, page)
    await app.select([9, 0])
    await page.locator('#insert-btn').click()
    await page.locator('#insert-menu').getByRole('menuitem', { name: 'Henvisning…' }).click()
    await expect(page.locator('#ref-list legend', { hasText: 'Figurer' })).toBeVisible()
    await expect(page.locator('#ref-list legend', { hasText: 'Overskrifter' })).toBeVisible()
    await expect(page.locator('#ref-list label', { hasText: 'Figur 1: Første' })).toBeVisible()
    await page.locator('#ref-search').fill('anden')
    await expect(page.locator('#ref-list input[name="ref-target"]')).toHaveCount(1)
    await page.locator('#ref-search').fill('')
    await page.keyboard.press('Escape')
    await expect(page.locator('#ref-dialog')).toBeHidden()
  })

  test('a reference to a deleted figure is broken, listed, and Ctrl+click follows a good one', async ({
    app,
    page,
  }) => {
    await twoFigures(app, page)
    await app.select([9, 0])
    await pickReference(page, 'Første')
    // Ctrl+click on the reference: the caret goes to the figure's paragraph.
    const before = await app.head()
    expect(before[0]).toBe(9)
    const t = await app.text(9)
    expect(t).toContain('Figur 1')
    const r = await page.locator('#doc .flow .r', { hasText: 'Figur 1' }).last().boundingBox()
    if (!r) throw new Error('not drawn')
    await page.keyboard.down('Control')
    await page.mouse.click(r.x + 4, r.y + r.height / 2)
    await page.keyboard.up('Control')
    await expect.poll(async () => (await app.head())[0]).not.toBe(9)
    // Delete the first figure: the reference breaks.
    const tc = await chipAt(page, 3)
    await app.select([3, tc + 1], [3, tc])
    await page.keyboard.press('Delete')
    await expect.poll(() => app.text(9)).toContain('Fejl: henvisning ikke fundet')
    // The command lists it.
    await page.keyboard.press(`${MOD}+/`)
    await page.locator('#palette-q').fill('brudte henvisninger')
    await page.keyboard.press('Enter')
    await expect(page.locator('#palette-list [role=option]').first()).toContainText('Fejl')
    await page.keyboard.press('Enter')
    await expect.poll(async () => (await app.head())[0]).toBe(9)
  })

  test('a copied reference is a token and pastes back as a reference', async ({ app, page }) => {
    await twoFigures(app, page)
    await app.select([9, 0])
    await pickReference(page, 'Første')
    const n = [...(await app.text(9))].length
    const len = [...'Figur 1'].length
    await app.select([9, len], [9, 0])
    const clip = await app.copy()
    expect(clip.text).toBe('%ref{Figur 1}')
    await app.select([11, 0])
    await app.paste({ text: clip.text })
    await expect.poll(() => app.text(11)).toContain('Figur 1')
    expect(n).toBeGreaterThan(0)
  })
})

for (const scheme of ['light', 'dark'] as const)
  test.describe(`axe, ${scheme} theme`, () => {
    test.use({ colorScheme: scheme })

    async function audit(page: Page, what: string): Promise<void> {
      const r = await new AxeBuilder({ page })
        .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
        .analyze()
      const lines = r.violations.map(
        (v) =>
          `${v.id} (${v.impact}): ${v.help}\n${v.nodes.map((n) => `    ${n.target.join(' ')}`).join('\n')}`,
      )
      expect(lines, `axe on ${what}`).toEqual([])
    }

    test('a captioned figure, the caption dialog and the reference picker', async ({
      app,
      page,
    }) => {
      await twoFigures(app, page)
      await audit(page, 'captioned figures')
      await app.select([9, 0])
      await page.locator('#insert-btn').click()
      await page.locator('#insert-menu').getByRole('menuitem', { name: 'Henvisning…' }).click()
      await expect(page.locator('#ref-dialog')).toBeVisible()
      await audit(page, 'the reference picker')
      await page.keyboard.press('Escape')
      await app.select([3, 5])
      await insertFile(page)
      await page.locator('#insert-btn').click()
      await page.locator('#insert-menu').getByRole('menuitem', { name: 'Billedtekst…' }).click()
      await expect(page.locator('#cap-dialog')).toBeVisible()
      await audit(page, 'the caption dialog')
      await page.keyboard.press('Escape')
    })
  })
