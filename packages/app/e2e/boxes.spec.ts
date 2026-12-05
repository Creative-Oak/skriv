// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Text boxes and shapes from existing files: the box's text is drawn inside
// it and reached by Find and by a screen reader, the shapes are drawn with
// their fill and outline, the caption of a caption frame shows, print draws
// the same, and axe passes in light and dark.

import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'

const FILE = 'text-box-and-shapes.odt'

const boxes = (page: Page) => page.locator('#doc .flow .shape-box')

test.describe('text boxes and shapes', () => {
  test('the box text is drawn inside the box and the shapes are drawn', async ({ app, page }) => {
    await app.open(FILE)
    const tb = page.locator('#doc .shape-box[role="group"]')
    await expect(tb).toHaveCount(1)
    await expect(tb).toContainText('Inside the box')
    const r = await tb.boundingBox()
    const t = await tb.locator('.br').first().boundingBox()
    if (!r || !t) throw new Error('not drawn')
    expect(t.x).toBeGreaterThanOrEqual(r.x - 0.5)
    expect(t.x + t.width).toBeLessThanOrEqual(r.x + r.width + 0.5)
    // The fill is the file's.
    await expect(tb.locator('svg rect')).toHaveAttribute('fill', '#ffffcc')
    await expect(page.locator('#doc .shape-ellipse svg ellipse')).toHaveCount(1)
    await expect(page.locator('#doc .shape-line svg line')).toHaveCount(1)
    await expect(boxes(page)).toHaveCount(5)
  })

  test('Find counts and marks the text of a box', async ({ app, page }) => {
    await app.open(FILE)
    await page.keyboard.press('Control+f')
    await page.locator('#find-q').fill('findable')
    // The box's text is in the flat paragraphs now: Find steps into it like any text.
    await expect(page.locator('#find-count')).toContainText('1 af 1')
    await expect(page.locator('#doc .find-hit')).not.toHaveCount(0)
  })

  test('a screen reader reaches the box text where the box sits in its paragraph', async ({
    app,
    page,
  }) => {
    await app.open(FILE)
    const p = page.locator('#doc .flow p').first()
    await expect(p.locator('.shape-box[role="group"]')).toHaveAccessibleName('Tekstboks 1')
    // The shapes without text are pictures with a name; the box comes inside the paragraph.
    await expect(page.locator('#doc .shape-box[role="img"]').first()).toHaveAccessibleName(
      'Tegning',
    )
  })

  test('a caption frame shows its caption with the number', async ({ app, page }) => {
    await app.open('picture-with-caption.odt')
    await expect(page.locator('#doc .shape-box[role="group"]')).toContainText('Figur 1')
  })

  test('print draws the same boxes', async ({ app, page }) => {
    await app.open(FILE)
    await page.evaluate(() => window.dispatchEvent(new Event('beforeprint')))
    await expect(page.locator('#print-root .shape-box')).toHaveCount(5)
    await expect(page.locator('#print-root .shape-box .br').first()).toBeAttached()
    await page.evaluate(() => window.dispatchEvent(new Event('afterprint')))
  })

  for (const scheme of ['light', 'dark'] as const) {
    test(`passes axe in ${scheme}`, async ({ app, page }) => {
      await page.emulateMedia({ colorScheme: scheme })
      await app.open(FILE)
      const r = await new AxeBuilder({ page }).include('#doc').analyze()
      expect(r.violations).toEqual([])
    })
  }
})
