// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Strikethrough, background (highlight) colour and the font: from the pill
// and the Formatér menu, as drawn, typed at the caret, and through the
// clipboard's HTML.

import { type App, expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
/** In the letter: the signature, "Byggesagsafdelingen". */
const SIGN = 15

interface Values {
  strike: boolean
  background: string | null
  direct_background: boolean
  font: string | null
  direct_font: boolean
}

function values(app: App, a: [number, number], b: [number, number]): Promise<Values> {
  return app.page.evaluate(
    ([x, y]) => {
      const doc = window.skriv.doc as unknown as {
        charValues(a: [number, number], b: [number, number]): Values
      }
      const v = doc.charValues(x, y)
      return {
        strike: v.strike,
        background: v.background,
        direct_background: v.direct_background,
        font: v.font,
        direct_font: v.direct_font,
      }
    },
    [a, b] as const,
  )
}

/** The computed look of the first drawn run of paragraph `flat` that holds `text`. */
async function drawn(app: App, flat: number, text: string) {
  const id = await app.page.evaluate((i) => window.skriv.doc.paras[i]?.id ?? '', flat)
  const run = app.page.locator(`.flow p[data-id="${id}"] span.r`, { hasText: text }).first()
  return run.evaluate((el) => {
    const s = getComputedStyle(el)
    return {
      lines: s.textDecorationLine,
      background: s.backgroundColor,
      family: s.fontFamily,
    }
  })
}

async function selectSign(app: App, n: number): Promise<void> {
  await app.select([SIGN, n], [SIGN, 0])
}

async function formatMenu(app: App, group: string, name: string | RegExp): Promise<void> {
  await app.page.locator('#format-btn').click()
  const menu = app.page.locator('#format-menu')
  await expect(menu).toBeVisible()
  await menu.getByRole('group', { name: group }).getByRole('menuitemradio', { name }).click()
  await expect(menu).toBeHidden()
}

test.describe('strikethrough', () => {
  test('the pill button strikes the selection through, and again takes it off', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const strike = page.locator('#strike')
    await selectSign(app, 5)
    await expect(strike).toHaveAttribute('aria-pressed', 'false')
    await strike.click()
    await expect.poll(async () => (await values(app, [SIGN, 0], [SIGN, 5])).strike).toBe(true)
    await expect(strike).toHaveAttribute('aria-pressed', 'true')
    // Its two attributes are one direct property.
    await expect(page.locator('#style-btn')).toHaveAttribute(
      'aria-label',
      /direkte formatering: gennemstregning$/,
    )
    expect((await values(app, [SIGN, 5], [SIGN, 10])).strike).toBe(false)
    await expect.poll(async () => (await drawn(app, SIGN, 'Bygge')).lines).toContain('line-through')
    // The text and the selection are as they were.
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen')
    expect(await app.head()).toEqual([SIGN, 5])

    // With underline too, both lines are drawn.
    await page.keyboard.press(`${MOD}+u`)
    await expect
      .poll(async () => (await drawn(app, SIGN, 'Bygge')).lines)
      .toMatch(/underline.*line-through|line-through.*underline/)

    await strike.click()
    await expect.poll(async () => (await values(app, [SIGN, 0], [SIGN, 5])).strike).toBe(false)
    await expect(strike).toHaveAttribute('aria-pressed', 'false')
    // One undo step each.
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(async () => (await values(app, [SIGN, 0], [SIGN, 5])).strike).toBe(true)
  })

  test('chosen at a caret, it applies to what is typed next', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    const n = [...(await app.text(SIGN))].length
    await page.locator('#strike').click()
    await expect(page.locator('#strike')).toHaveAttribute('aria-pressed', 'true')
    await page.keyboard.type(' slut')
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen slut')
    expect((await values(app, [SIGN, n], [SIGN, n + 5])).strike).toBe(true)
    expect((await values(app, [SIGN, 0], [SIGN, n])).strike).toBe(false)
  })
})

test.describe('background colour', () => {
  test('the Formatér menu highlights the selection, and "Ingen" takes it away', async ({ app }) => {
    await app.open(LETTER)
    await selectSign(app, 5)
    await formatMenu(app, 'Baggrund', 'Gul baggrund')
    await expect
      .poll(() => values(app, [SIGN, 0], [SIGN, 5]))
      .toMatchObject({ background: '#fff176', direct_background: true })
    expect((await values(app, [SIGN, 5], [SIGN, 10])).background).toBeNull()
    await expect
      .poll(async () => (await drawn(app, SIGN, 'Bygge')).background)
      .toBe('rgb(255, 241, 118)')

    // The menu shows what is chosen.
    await app.page.locator('#format-btn').click()
    await expect(
      app.page.locator('#format-menu').getByRole('menuitemradio', { name: 'Gul baggrund' }),
    ).toHaveAttribute('aria-checked', 'true')
    await app.page.keyboard.press('Escape')

    await selectSign(app, 5)
    await formatMenu(app, 'Baggrund', 'Ingen baggrund')
    await expect.poll(async () => (await values(app, [SIGN, 0], [SIGN, 5])).background).toBeNull()
    await expect
      .poll(async () => (await drawn(app, SIGN, 'Bygge')).background)
      .toBe('rgba(0, 0, 0, 0)')
  })
})

test.describe('font', () => {
  test('the Formatér menu sets the font, and "Som typografien" takes it away', async ({ app }) => {
    await app.open(LETTER)
    const before = (await values(app, [SIGN, 0], [SIGN, 5])).font
    expect(before).not.toBeNull()
    const other = before === 'Liberation Sans' ? 'Liberation Serif' : 'Liberation Sans'
    await selectSign(app, 5)
    await formatMenu(app, 'Skrifttype', new RegExp(`^${other}`))
    await expect
      .poll(() => values(app, [SIGN, 0], [SIGN, 5]))
      .toMatchObject({ font: other, direct_font: true })
    expect((await values(app, [SIGN, 5], [SIGN, 10])).font).toBe(before)
    await expect.poll(async () => (await drawn(app, SIGN, 'Bygge')).family).toContain(other)
    // Nothing waits for faces: the font is drawn, not a fallback.
    expect(await app.page.evaluate(() => window.skriv.session.missing_faces())).toBe('[]')

    await selectSign(app, 5)
    await formatMenu(app, 'Skrifttype', 'Som typografien')
    await expect
      .poll(() => values(app, [SIGN, 0], [SIGN, 5]))
      .toMatchObject({ font: before, direct_font: false })
  })
})

test.describe('clipboard', () => {
  test('HTML strikethrough and highlight come in, and go out', async ({ app }) => {
    await app.open(LETTER)
    const blocks = await app.page.evaluate(() =>
      window.skriv.clipboard.htmlToBlocks(
        '<p>a <s>b</s> <del>c</del> <span style="text-decoration:line-through">d</span> ' +
          '<mark>e</mark> <span style="background-color:#bfdcf5">f</span> ' +
          '<span style="background-color:rgba(0,0,0,0.05)">g</span> ' +
          '<span style="background-color:#ffffff">h</span></p>',
      ),
    )
    const runs = (blocks[0]?.runs ?? []) as { text: string; s?: boolean; bg?: string }[]
    const of = (t: string) => runs.find((r) => r.text.includes(t))
    expect(of('b')?.s).toBe(true)
    expect(of('c')?.s).toBe(true)
    expect(of('d')?.s).toBe(true)
    expect(of('e')?.bg).toBe('#fff176')
    expect(of('f')?.bg).toBe('#bfdcf5')
    // A faint or white background is the page's, not a highlight.
    expect(of('g')?.bg).toBeUndefined()
    expect(of('h')?.bg).toBeUndefined()

    const html = await app.page.evaluate(() =>
      window.skriv.clipboard.blocksToHtml([
        {
          runs: [{ text: 'x', s: true, bg: '#fff176', font: 'Liberation Sans' }],
        } as never,
      ]),
    )
    expect(html).toContain('<s>')
    expect(html).toContain('background-color:#fff176')
    expect(html).toContain("font-family:'Liberation Sans'")
  })

  test('pasted HTML keeps strikethrough and highlight in the document', async ({ app }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    const n = [...(await app.text(SIGN))].length
    await app.paste({ html: '<p><s>ud</s><mark>gul</mark></p>' })
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingenudgul')
    const struck = await values(app, [SIGN, n], [SIGN, n + 2])
    expect(struck.strike).toBe(true)
    const marked = await values(app, [SIGN, n + 2], [SIGN, n + 5])
    expect(marked).toMatchObject({ strike: false, background: '#fff176' })
  })
})
