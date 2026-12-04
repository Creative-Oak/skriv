// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Selecting with the mouse: a double click selects a word, a triple click
// the paragraph, and dragging from there goes by words or paragraphs. And
// the caret on a new, empty line stands where its text will start.

import { expect, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
/** In the letter: the signature, "Byggesagsafdelingen". */
const SIGN = 15
/** In the letter: a long body paragraph. */
const BODY = 3

test.describe('clicks', () => {
  test('a double click selects the word under the pointer', async ({ app, page }) => {
    await app.open(LETTER)
    const text = await app.text(BODY)
    const at = text.indexOf('ansøgning') + 3
    const { x, y } = await app.pointAt(BODY, at)
    await app.select([BODY, 0])
    await page.mouse.dblclick(x + 1, y)
    await expect.poll(() => app.anchor()).toEqual([BODY, text.indexOf('ansøgning')])
    expect(await app.head()).toEqual([BODY, text.indexOf('ansøgning') + 'ansøgning'.length])
  })

  test('a triple click selects the paragraph', async ({ app, page }) => {
    await app.open(LETTER)
    const n = [...(await app.text(BODY))].length
    await app.select([BODY, 0])
    const { x, y } = await app.pointAt(BODY, 30)
    await page.mouse.click(x + 1, y, { clickCount: 3 })
    await expect.poll(() => app.anchor()).toEqual([BODY, 0])
    expect(await app.head()).toEqual([BODY, n])
  })

  test('two clicks apart in time are two carets, not a word', async ({ app, page }) => {
    await app.open(LETTER)
    const { x, y } = await app.pointAt(SIGN, 4)
    await page.mouse.click(x + 1, y)
    await page.waitForTimeout(600)
    await page.mouse.click(x + 1, y)
    const head = await app.head()
    expect(await app.anchor()).toEqual(head)
  })

  test('dragging after a double click extends by whole words', async ({ app, page }) => {
    await app.open(LETTER)
    const text = await app.text(BODY)
    const first = text.indexOf('ansøgning')
    const second = text.indexOf('byggetilladelse')
    const a = await app.pointAt(BODY, first + 3)
    const b = await app.pointAt(BODY, second + 4)
    await app.select([BODY, 0])
    await page.mouse.click(a.x + 1, a.y)
    await page.mouse.down({ clickCount: 2 })
    await page.mouse.move(b.x + 1, b.y, { steps: 4 })
    await page.mouse.up()
    expect(await app.anchor()).toEqual([BODY, first])
    expect(await app.head()).toEqual([BODY, second + 'byggetilladelse'.length])
  })
})

test.describe('the caret on an empty line', () => {
  test('stands where the text typed there starts', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.press('Enter')
    await expect.poll(() => app.head()).toEqual([SIGN + 1, 0])
    const caret = page.locator('#doc .caret')
    const before = await caret.boundingBox()
    await page.keyboard.type('x')
    await expect.poll(() => app.text(SIGN + 1)).toBe('x')
    const id = await page.evaluate((i) => window.skriv.doc.paras[i]?.id ?? '', SIGN + 1)
    const run = await page.locator(`.flow p[data-id="${id}"] span.r`).first().boundingBox()
    expect(before && run).toBeTruthy()
    expect(Math.abs((before?.x ?? 0) - (run?.x ?? 0))).toBeLessThan(1.5)
  })
})
