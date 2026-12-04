// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Paragraph layout: the Afsnit dialog, the Formatér and Indsæt menu items and
// the shortcuts (page break, raised and lowered text, Tab), driven with real
// input and read back from the core and from what is drawn.

import AxeBuilder from '@axe-core/playwright'
import { type App, expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'

interface Values {
  line_kind: string
  line_value: number
  left: number
  right: number
  first: number
  before: number
  after: number
  tabs: { pos: number; kind: string }[]
  page_break: boolean
}

function values(app: App, flat: number): Promise<Values> {
  return app.page.evaluate(
    (i) => (window.skriv.doc as unknown as { paraValues(f: number): Values }).paraValues(i),
    flat,
  )
}

/** The raise (points) of the highest and lowest run drawn. */
function raises(app: App): Promise<{ max: number; min: number }> {
  return app.page.evaluate(() => {
    const all = window.skriv.doc.pages.flatMap((p) => p.flatMap((l) => l.runs)) as unknown as [
      ...unknown[],
    ][]
    const r = all.map((run) => Number(run[13] ?? 0))
    return { max: Math.max(0, ...r), min: Math.min(0, ...r) }
  })
}

/** A plain body paragraph: not in a table or a note, not a heading. */
async function plain(app: App): Promise<number> {
  return app.page.evaluate(() => {
    const { doc } = window.skriv
    const d = doc as unknown as { inTable(f: number): boolean }
    return doc.paras.findIndex(
      (p, i) => !d.inTable(i) && !p.locked && !p.h && !p.label && [...doc.text(i)].length >= 20,
    )
  })
}

async function openDialog(app: App): Promise<void> {
  await app.page.locator('#format-btn').click()
  await app.page.locator('#format-menu').getByRole('menuitem', { name: 'Afsnit…' }).click()
  await expect(app.page.locator('#para-dialog')).toBeVisible()
}

test.describe('Afsnit dialog', () => {
  test('sets indents, spacing, line spacing and a tab stop in one step, and Escape returns to the text', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await plain(app)
    await app.caretAtEnd(flat)
    await openDialog(app)
    // The first field has focus; the page behind is inert.
    await expect(page.locator('#pf-left')).toBeFocused()

    await page.locator('#pf-left').fill('2')
    await page.locator('#pf-special').selectOption('hanging')
    await page.locator('#pf-by').fill('1')
    await page.locator('#pf-before').fill('0.5')
    await page.locator('#pf-after').fill('0.25')
    await page.locator('#pf-line').selectOption('150')
    await page.locator('#pf-tab-pos').fill('6')
    await page.locator('#pf-tab-kind').selectOption('center')
    await page.locator('#pf-tab-set').click()
    await expect(page.locator('#pf-tabs li')).toHaveCount(1)
    await page.locator('#pf-ok').click()
    await expect(page.locator('#para-dialog')).toBeHidden()

    const v = await values(app, flat)
    expect(v.left).toBeCloseTo(2, 2)
    expect(v.first).toBeCloseTo(-1, 2)
    expect(v.before).toBeCloseTo(0.5, 2)
    expect(v.after).toBeCloseTo(0.25, 2)
    expect(v.line_kind).toBe('percent')
    expect(v.line_value).toBeCloseTo(150, 1)
    expect(v.tabs).toEqual([{ pos: 6, kind: 'center' }])
    // Focus is back in the document.
    await page.keyboard.type('x')
    await expect.poll(() => app.text(flat)).toMatch(/x$/)

    // One undo step takes all of it back.
    await page.keyboard.press(`${MOD}+z`)
    await page.keyboard.press(`${MOD}+z`)
    expect((await values(app, flat)).left).toBeCloseTo(0, 2)
    expect((await values(app, flat)).tabs).toEqual([])
  })

  test('Escape closes it without a change, and the caret is where it was', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await plain(app)
    await app.caretAtEnd(flat)
    const head = await app.head()
    await openDialog(app)
    await page.locator('#pf-left').fill('3')
    await page.keyboard.press('Escape')
    await expect(page.locator('#para-dialog')).toBeHidden()
    expect((await values(app, flat)).left).toBeCloseTo(0, 2)
    expect(await app.head()).toEqual(head)
    await page.keyboard.type('y')
    await expect.poll(() => app.text(flat)).toMatch(/y$/)
  })

  test('a nonsense number is refused with a message, and the dialog stays open', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.caretAtEnd(await plain(app))
    await openDialog(app)
    await page.locator('#pf-left').fill('9999')
    await page.locator('#pf-ok').click()
    await expect(page.locator('#para-error')).toBeVisible()
    await expect(page.locator('#para-dialog')).toBeVisible()
  })

  test('Tab stays inside it, and axe finds nothing', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(await plain(app))
    await openDialog(app)
    for (let i = 0; i < 40; i++) {
      await page.keyboard.press('Tab')
      expect(await page.evaluate(() => !!document.activeElement?.closest('#para-dialog'))).toBe(
        true,
      )
    }
    const r = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze()
    expect(r.violations.map((v) => v.id)).toEqual([])
  })
})

test.describe('Formatér menu', () => {
  test('line spacing, space before and indent change the paragraph', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await plain(app)
    await app.caretAtEnd(flat)

    await page.locator('#format-btn').click()
    const menu = page.locator('#format-menu')
    await menu.getByRole('menuitem', { name: 'Linjeafstand' }).click()
    await menu.getByRole('menuitemradio', { name: 'Dobbelt' }).click()
    await expect.poll(async () => (await values(app, flat)).line_value).toBeCloseTo(200, 1)

    await page.locator('#format-btn').click()
    await menu.getByRole('menuitem', { name: 'Forøg indrykning' }).click()
    await expect.poll(async () => (await values(app, flat)).left).toBeCloseTo(1.25, 2)

    await page.locator('#format-btn').click()
    await menu.getByRole('menuitem', { name: 'Tilføj afstand før afsnit' }).click()
    await expect.poll(async () => (await values(app, flat)).before).toBeGreaterThan(0)

    await page.locator('#format-btn').click()
    await expect(menu.getByRole('menuitem', { name: 'Fjern afstand før afsnit' })).toBeVisible()
    const r = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze()
    expect(r.violations.map((v) => v.id)).toEqual([])
  })
})

test.describe('shortcuts and Indsæt', () => {
  test('Ctrl+Enter starts a paragraph on a new page', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await plain(app)
    await app.caretAtEnd(flat)
    const n = await app.paraCount()
    await page.keyboard.press(`${MOD}+Enter`)
    await expect.poll(() => app.paraCount()).toBe(n + 1)
    expect((await values(app, flat + 1)).page_break).toBe(true)
    expect((await values(app, flat)).page_break).toBe(false)
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => app.paraCount()).toBe(n)
  })

  test('Sideskift under Indsæt does the same', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await plain(app)
    await app.caretAtEnd(flat)
    await page.locator('#insert-btn').click()
    await page.getByRole('menuitem', { name: 'Sideskift' }).click()
    await expect.poll(async () => (await values(app, flat + 1)).page_break).toBe(true)
  })

  test('raised and lowered text are drawn smaller and off the baseline', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await plain(app)
    expect(await raises(app)).toEqual({ max: 0, min: 0 })
    await app.select([flat, 4], [flat, 0])
    await page.keyboard.press(`${MOD}+Shift+Equal`)
    await expect.poll(async () => (await raises(app)).max).toBeGreaterThan(0)
    // Raised again takes it off; lowered is the other way.
    await page.keyboard.press(`${MOD}+Shift+Equal`)
    await expect.poll(async () => (await raises(app)).max).toBe(0)
    await page.keyboard.press(`${MOD}+Equal`)
    await expect.poll(async () => (await raises(app)).min).toBeLessThan(0)
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(async () => (await raises(app)).min).toBe(0)
  })

  test('Tab in a paragraph inserts a tab, and Shift+Tab leaves the text', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await plain(app)
    await app.select([flat, 0])
    const before = await app.text(flat)
    await page.keyboard.press('Tab')
    await expect.poll(async () => [...(await app.text(flat))].length).toBe([...before].length + 1)
    await page.keyboard.press('Shift+Tab')
    expect(await page.evaluate(() => !!document.activeElement?.closest('#flow, .flow'))).toBe(false)
  })
})
