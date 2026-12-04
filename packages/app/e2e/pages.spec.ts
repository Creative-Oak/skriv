// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Page setup, and headers and footers: the Sideopsætning dialog, editing a
// header (it is drawn on every page), and the page number field.

import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { type App, expect, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'

/** The text drawn as page furniture (headers and footers) on page `i`. */
function furniture(page: Page, i: number): Promise<string> {
  return page.evaluate(
    (n) =>
      (
        window.skriv.doc as unknown as { furniture: { lines: { runs: unknown[][] }[] }[] }
      ).furniture[n]?.lines
        .map((l) => l.runs.map((r) => r[2]).join(''))
        .join('\n') ?? '',
    i,
  )
}

/** Page 1's size in points, rounded (the dialog works in centimetres). */
function size0(page: Page): Promise<[number, number] | undefined> {
  return page.evaluate(() => {
    const s = window.skriv.doc.sizes[0]
    return s && ([Math.round(s[0]), Math.round(s[1])] as [number, number])
  })
}

/** Double click the header's text (the topmost) or the footer's (the lowest) on page 1, with the mouse. */
async function dblclickFurniture(page: Page, which: 'first' | 'last'): Promise<void> {
  const spans = page.locator('.page').first().locator('.furniture .r')
  const n = await spans.count()
  let best: { i: number; y: number } | null = null
  for (let i = 0; i < n; i++) {
    const box = await spans.nth(i).boundingBox()
    if (!box || box.width < 20) continue
    const y = which === 'first' ? box.y : -box.y
    if (!best || y < best.y) best = { i, y }
  }
  if (!best) throw new Error('no furniture text')
  const target = spans.nth(best.i)
  await target.scrollIntoViewIfNeeded()
  const box = await target.boundingBox()
  if (!box) throw new Error('no furniture text')
  await page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2)
}

function pageCount(page: Page): Promise<number> {
  return page.evaluate(() => window.skriv.doc.pages.length)
}

async function openDialog(app: App): Promise<void> {
  await app.page.locator('#format-btn').click()
  await app.page.locator('#format-menu').getByRole('menuitem', { name: 'Sideopsætning…' }).click()
  await expect(app.page.locator('#page-dialog')).toBeVisible()
}

/** A body paragraph that is plain text, not in a table. */
function plainPara(page: Page): Promise<number> {
  return page.evaluate(() => {
    const { doc } = window.skriv
    const d = doc as unknown as { inTable(f: number): boolean }
    return doc.paras.findIndex(
      (p, i) => !d.inTable(i) && !p.locked && !p.h && !p.label && [...doc.text(i)].length >= 20,
    )
  })
}

/** Make the letter two pages long: a page break after the first paragraph. */
async function twoPages(app: App): Promise<void> {
  const { page } = app
  await app.select([await plainPara(page), 0])
  await page.locator('#insert-btn').click()
  await page.locator('#insert-menu').getByRole('menuitem', { name: 'Sideskift' }).click()
  await expect.poll(() => pageCount(page)).toBeGreaterThan(1)
}

test.describe('Sideopsætning', () => {
  test('landscape changes the paper, in one undo step', async ({ app, page }) => {
    await app.open(LETTER)
    const before = await size0(page)
    expect(before?.[0]).toBeLessThan(before?.[1] ?? 0)
    await app.select([await plainPara(page), 0])
    await openDialog(app)
    await page.locator('#ps-orient').selectOption('landscape')
    await page.locator('#ps-ok').click()
    await expect(page.locator('#page-dialog')).toBeHidden()
    await expect.poll(() => size0(page)).toEqual([before?.[1], before?.[0]])
    await page.keyboard.press('Control+z')
    await expect.poll(() => size0(page)).toEqual(before)
  })

  test('Escape closes it without a change and the caret keeps typing', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await plainPara(page)
    await app.caretAtEnd(flat)
    const before = await size0(page)
    await openDialog(app)
    await expect(page.locator('#ps-paper')).toBeFocused()
    await page.locator('#ps-orient').selectOption('landscape')
    await page.keyboard.press('Escape')
    await expect(page.locator('#page-dialog')).toBeHidden()
    expect(await size0(page)).toEqual(before)
    await page.keyboard.type('x')
    await expect.poll(() => app.text(flat)).toMatch(/x$/)
  })

  test('a margin that leaves no room is refused, and the dialog stays', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([await plainPara(page), 0])
    await openDialog(app)
    await page.locator('#ps-left').fill('15')
    await page.locator('#ps-right').fill('15')
    await page.locator('#ps-ok').click()
    await expect(page.locator('#ps-error')).toBeVisible()
    await expect(page.locator('#page-dialog')).toBeVisible()
  })

  test('Tab stays inside it, and axe finds nothing', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([await plainPara(page), 0])
    await openDialog(app)
    for (let i = 0; i < 30; i++) {
      await page.keyboard.press('Tab')
      expect(await page.evaluate(() => !!document.activeElement?.closest('#page-dialog'))).toBe(
        true,
      )
    }
    const r = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze()
    expect(r.violations.map((v) => v.id)).toEqual([])
  })
})

test.describe('headers and footers', () => {
  test('a header edit shows on page 2, and the body is untouched', async ({ app, page }) => {
    await app.open(LETTER)
    await twoPages(app)
    const bodyBefore = await app.texts()
    const head = (await furniture(page, 0)).split('\n')[0] ?? ''
    expect(head).not.toBe('')
    expect(await furniture(page, 1)).toContain(head)
    // A double click on the header's text puts the caret there.
    await dblclickFurniture(page, 'first')
    await expect
      .poll(() => page.evaluate(() => window.skriv.editing.head[0]))
      .toBeGreaterThan(bodyBefore.length - 1)
    await page.keyboard.press('Control+End')
    await page.keyboard.type(' TILFOEJET')
    await expect.poll(() => furniture(page, 1)).toContain('TILFOEJET')
    expect(await furniture(page, 0)).toContain('TILFOEJET')
    // Escape returns to the body, which is as it was.
    await page.keyboard.press('Escape')
    expect(await app.texts()).toEqual(bodyBefore)
    await page.keyboard.type('y')
    const total = (t: string[]) => t.join('').length
    await expect.poll(() => app.texts().then(total)).toBe(total(bodyBefore) + 1)
    expect(await furniture(page, 1)).not.toContain('TILFOEJETy')
  })

  test('a header edit is one undo step', async ({ app, page }) => {
    await app.open(LETTER)
    await dblclickFurniture(page, 'first')
    await page.keyboard.press('Control+End')
    await page.keyboard.type('ZZZ')
    await expect.poll(() => furniture(page, 0)).toContain('ZZZ')
    await page.keyboard.press('Control+z')
    await expect.poll(() => furniture(page, 0)).not.toContain('ZZZ')
  })

  test('Sidetal in a footer is drawn per page; in the body it is off', async ({ app, page }) => {
    await app.open(LETTER)
    await twoPages(app)
    // In the body the menu item is greyed out, with a reason.
    await app.select([await plainPara(page), 0])
    await page.locator('#insert-btn').click()
    const item = page.locator('#insert-menu').getByRole('menuitem', { name: 'Sidetal' })
    await expect(item).toBeDisabled()
    await expect(item).toHaveAttribute('title', /sidehoved eller sidefod/)
    await page.keyboard.press('Escape')
    // In the footer it works, and page 2 says 2.
    await dblclickFurniture(page, 'last')
    await page.keyboard.press('Control+End')
    await page.keyboard.type(' side ')
    await page.locator('#insert-btn').click()
    await page.locator('#insert-menu').getByRole('menuitem', { name: 'Sidetal' }).click()
    await expect.poll(() => furniture(page, 0)).toMatch(/side 1\b/)
    await expect.poll(() => furniture(page, 1)).toMatch(/side 2\b/)
  })
})
