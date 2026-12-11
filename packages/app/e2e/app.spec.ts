// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What users depend on in the editor, driven with real keyboard and mouse
// input in Chromium (EditContext and `?input=textarea`) and WebKit.

import { expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
const LISTS = 'lists-multilevel-numbering.odt'
/** In the letter: the signature, a plain paragraph near the end. */
const SIGN = 15
/** In the letter: a long body paragraph. */
const BODY = 3

test.describe('opening', () => {
  test('@production edit, download and reopen in a clean browser context', async ({
    page,
    browser,
  }, testInfo) => {
    await page.goto('/')
    await page.locator('#samples a', { hasText: 'danish municipal letter' }).click()
    await page.locator('.flow p span.r').first().click()
    await page.keyboard.type('SkrivTest')
    await expect(page.locator('#doc')).toContainText('SkrivTest')
    const downloading = page.waitForEvent('download')
    await page.locator('#save').click()
    const file = testInfo.outputPath('edited.odt')
    await (await downloading).saveAs(file)
    const fresh = await browser.newPage()
    try {
      await fresh.goto(new URL('/', page.url()).href)
      await fresh.setInputFiles('#file', file)
      await expect(fresh.locator('#doc')).toContainText('SkrivTest')
    } finally {
      await fresh.close()
    }
  })

  test('the start screen lists samples and opens one', async ({ app, page }) => {
    await page.goto('/')
    await expect(page.locator('#welcome')).toBeVisible()
    await expect(page.locator('#doc')).toBeHidden()
    await expect(page.locator('#save')).toBeHidden()
    const links = page.locator('#samples a')
    await expect(links.first()).toBeVisible()
    expect(await links.count()).toBeGreaterThanOrEqual(5)

    await page.locator('#samples a', { hasText: 'danish municipal letter' }).click()
    await app.ready()
    await expect(page.locator('#welcome')).toBeHidden()
    await expect(page.locator('#save')).toBeVisible()
    await expect(page.locator('#pill')).toBeVisible()
    await expect(app.state).toHaveText('Gemt')
    await expect(page.locator('#st-page')).toHaveText(/^Side 1 af \d+$/)
    await expect(page.locator('#st-format')).toHaveText('ODF-tekst (.odt)')
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen')
  })

  test('uses the input path the project asks for', async ({ app, page, input, browserName }) => {
    await app.open(LETTER)
    const expected = browserName === 'chromium' && input === 'default' ? 'EditContext' : 'textarea'
    const used = await page.evaluate(() => window.skriv.editing.surface.name)
    expect(used.toLowerCase()).toBe(expected.toLowerCase())
  })

  test('a figure is drawn with its alt text, and moves with its paragraph', async ({
    app,
    page,
  }) => {
    await app.open('figures-captions-fields.odt')
    const img = page.locator('.flow img')
    await expect(img).toHaveCount(1)
    await expect(img).toHaveAttribute('alt', 'Kort over matriklen')
    await expect
      .poll(() => img.evaluate((e: HTMLImageElement) => e.naturalWidth))
      .toBeGreaterThan(0)
    const flat = await page.evaluate(() => {
      const id = document.querySelector('.flow img')?.parentElement?.dataset.id ?? ''
      return window.skriv.doc.flatOf.get(id) ?? -1
    })
    expect(flat).toBeGreaterThan(0)
    const top = async () => (await img.boundingBox())?.y ?? 0
    const before = await top()
    // Enter at the end of the paragraph above: the figure moves down a line.
    await app.caretAtEnd(flat - 1)
    await page.keyboard.press('Enter')
    await expect.poll(top).toBeGreaterThan(before + 5)
    await expect(img).toHaveCount(1)
  })

  test('a file that is not an ODT gets a Danish error', async ({ app, page }) => {
    await app.start()
    await page.setInputFiles('#file', {
      name: 'regneark.txt',
      mimeType: 'text/plain',
      buffer: Buffer.from('hej'),
    })
    await expect(page.locator('#error')).toContainText('hverken en .odt- eller en .docx-fil')
  })
})

test.describe('typing', () => {
  test('Danish letters land in the document and the state turns "Ikke gemt"', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const before = await app.text(SIGN)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' blåbærgrød på øen')
    await expect.poll(() => app.text(SIGN)).toBe(`${before} blåbærgrød på øen`)
    await expect(app.state).toHaveText('Ikke gemt')
    expect(await app.head()).toEqual([SIGN, [...`${before} blåbærgrød på øen`].length])
    await expect(app.undo).toBeEnabled()
  })

  test('typing in the middle of a paragraph inserts at the caret', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([SIGN, 4])
    await page.keyboard.type('ÆØÅ')
    await expect.poll(() => app.text(SIGN)).toBe('ByggÆØÅesagsafdelingen')
  })

  test('Enter splits a paragraph and Backspace joins it again', async ({ app, page }) => {
    await app.open(LETTER)
    const n = await app.paraCount()
    await app.select([SIGN, 4])
    await page.keyboard.press('Enter')
    await expect.poll(() => app.paraCount()).toBe(n + 1)
    expect(await app.text(SIGN)).toBe('Bygg')
    expect(await app.text(SIGN + 1)).toBe('esagsafdelingen')
    expect(await app.head()).toEqual([SIGN + 1, 0])

    await page.keyboard.press('Backspace')
    await expect.poll(() => app.paraCount()).toBe(n)
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen')
    expect(await app.head()).toEqual([SIGN, 4])
  })

  test('Backspace and Delete remove single characters', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([SIGN, 4])
    await page.keyboard.press('Backspace')
    await expect.poll(() => app.text(SIGN)).toBe('Bygesagsafdelingen')
    await page.keyboard.press('Delete')
    await expect.poll(() => app.text(SIGN)).toBe('Bygsagsafdelingen')
  })
})

test.describe('modified Backspace', () => {
  for (const modifier of ['Meta', 'Alt', 'Control']) {
    test(`${modifier}+Backspace closes the gap before surviving text`, async ({ app, page }) => {
      await app.open(LETTER)
      const original = await app.text(SIGN)
      const prefix = modifier === 'Meta' ? 'en to' : 'to'
      const signature = page.locator('.flow p span.r', { hasText: original }).first()
      const firstGlyph = () =>
        signature.evaluate((span, text) => {
          const node = span.firstChild as Text
          const index = node.data.indexOf(text)
          const range = document.createRange()
          range.setStart(node, index)
          range.setEnd(node, index + 1)
          return range.getBoundingClientRect().left
        }, original)
      await app.select([SIGN, 0])
      const before = await firstGlyph()
      await page.keyboard.type(prefix)
      expect(await firstGlyph()).toBeGreaterThan(before + 1)
      await page.keyboard.press(`${modifier}+Backspace`)
      expect(await app.text(SIGN)).toBe(original)
      expect(await app.head()).toEqual([SIGN, 0])
      expect(await firstGlyph()).toBeCloseTo(before, 0)
      await page.keyboard.type('X')
      expect(await app.text(SIGN)).toBe(`X${original}`)
    })
  }

  test('Option+Backspace removes only the preceding word; undo restores it', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.select([SIGN, 0])
    await page.keyboard.type('en blå ')
    await app.select([SIGN, 6])
    await page.keyboard.press('Alt+Backspace')
    expect(await app.text(SIGN)).toBe('en  Byggesagsafdelingen')
    expect(await app.head()).toEqual([SIGN, 3])
    await page.keyboard.press(`${MOD}+z`)
    expect(await app.text(SIGN)).toBe('en blå Byggesagsafdelingen')
  })

  test('Cmd+Backspace respects a wrapped line start', async ({ app, page }) => {
    await app.open(LETTER)
    const original = [...(await app.text(BODY))]
    await app.caretAtEnd(BODY)
    await page.keyboard.press('Home')
    const [, start] = await app.head()
    expect(start).toBeGreaterThan(0)
    await app.select([BODY, start + 2])
    await page.keyboard.press('Meta+Backspace')
    original.splice(start, 2)
    expect(await app.text(BODY)).toBe(original.join(''))
    expect(await app.head()).toEqual([BODY, start])
  })
})

test.describe('selection', () => {
  test('a mouse drag selects text, and Delete removes it', async ({ app, page }) => {
    await app.open(LETTER)
    const before = [...(await app.text(BODY))]
    const from = await app.pointAt(BODY, 8)
    const to = await app.pointAt(BODY, 20)
    await page.mouse.move(from.x, from.y)
    await page.mouse.down()
    await page.mouse.move((from.x + to.x) / 2, to.y, { steps: 4 })
    await page.mouse.move(to.x, to.y, { steps: 4 })
    await page.mouse.up()
    expect(await app.anchor()).toEqual([BODY, 8])
    expect(await app.head()).toEqual([BODY, 20])
    await expect(page.locator('#doc .sel').first()).toBeVisible()

    await page.keyboard.press('Delete')
    const after = [...before.slice(0, 8), ...before.slice(20)].join('')
    await expect.poll(() => app.text(BODY)).toBe(after)
    expect(await app.head()).toEqual([BODY, 8])
    await expect(page.locator('#doc .sel')).toHaveCount(0)
  })

  test('a click places the caret', async ({ app, page }) => {
    await app.open(LETTER)
    const at = await app.pointAt(BODY, 12)
    await app.select([BODY, 0], [BODY, 0], false) // no scrolling: the point stays valid
    await page.mouse.click(at.x, at.y)
    expect(await app.head()).toEqual([BODY, 12])
    expect(await app.anchor()).toEqual([BODY, 12])
  })

  test('Shift+arrows extend the selection, and typing replaces it', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([SIGN, 0])
    for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowRight')
    expect(await app.anchor()).toEqual([SIGN, 0])
    expect(await app.head()).toEqual([SIGN, 5])
    await page.keyboard.type('Æ')
    await expect.poll(() => app.text(SIGN)).toBe('Æsagsafdelingen')
  })

  test('Shift+arrows then Backspace delete the selection', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([SIGN, 0])
    for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowRight')
    await page.keyboard.press('Backspace')
    await expect.poll(() => app.text(SIGN)).toBe('sagsafdelingen')
    expect(await app.head()).toEqual([SIGN, 0])
  })

  test('a selection across paragraphs is deleted as one', async ({ app, page }) => {
    await app.open(LETTER)
    const n = await app.paraCount()
    const tail = [...(await app.text(SIGN - 1))].length
    await app.select([SIGN - 1, tail - 3]) // "Med venlig hilsen": the last 3 letters
    // Three letters to the end, then one step into the next paragraph and one more.
    for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowRight')
    expect(await app.head()).toEqual([SIGN, 1])
    await page.keyboard.press('Backspace')
    await expect.poll(() => app.paraCount()).toBe(n - 1)
    expect(await app.text(SIGN - 1)).toBe('Med venlig hilyggesagsafdelingen')
  })

  test('Select all selects the whole document', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([SIGN, 0])
    await page.keyboard.press(`${MOD}+a`)
    expect(await app.anchor()).toEqual([0, 0])
    const last = (await app.paraCount()) - 1
    expect(await app.head()).toEqual([last, [...(await app.text(last))].length])
  })
})

test.describe('undo and redo', () => {
  test('a typing burst is one step; redo brings it back', async ({ app, page }) => {
    await app.open(LETTER)
    const before = await app.text(SIGN)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' og så videre')
    await expect.poll(() => app.text(SIGN)).toBe(`${before} og så videre`)

    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => app.text(SIGN)).toBe(before)
    await expect(app.redo).toBeEnabled()

    await page.keyboard.press(`${MOD}+Shift+z`)
    await expect.poll(() => app.text(SIGN)).toBe(`${before} og så videre`)
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => app.text(SIGN)).toBe(before)
    await page.keyboard.press(`${MOD}+y`)
    await expect.poll(() => app.text(SIGN)).toBe(`${before} og så videre`)
  })

  test('Enter is a step of its own', async ({ app, page }) => {
    await app.open(LETTER)
    const n = await app.paraCount()
    const before = await app.text(SIGN)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('xx')
    await page.keyboard.press('Enter')
    await page.keyboard.type('yy')
    await expect.poll(() => app.paraCount()).toBe(n + 1)
    expect(await app.text(SIGN + 1)).toBe('yy')

    // First step back: the second burst.
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => app.text(SIGN + 1)).toBe('')
    expect(await app.paraCount()).toBe(n + 1)
    // Then the Enter.
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => app.paraCount()).toBe(n)
    expect(await app.text(SIGN)).toBe(`${before}xx`)
    // Then the first burst.
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => app.text(SIGN)).toBe(before)

    // And forward again: burst, Enter, burst.
    await page.keyboard.press(`${MOD}+y`)
    await expect.poll(() => app.text(SIGN)).toBe(`${before}xx`)
    await page.keyboard.press(`${MOD}+y`)
    await expect.poll(() => app.paraCount()).toBe(n + 1)
    await page.keyboard.press(`${MOD}+y`)
    await expect.poll(() => app.text(SIGN + 1)).toBe('yy')
  })

  test('the toolbar buttons undo and redo', async ({ app, page }) => {
    await app.open(LETTER)
    await expect(app.undo).toBeDisabled()
    await expect(app.redo).toBeDisabled()
    const before = await app.text(SIGN)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('!')
    await expect(app.undo).toBeEnabled()
    await app.undo.click()
    await expect.poll(() => app.text(SIGN)).toBe(before)
    await expect(app.undo).toBeDisabled()
    await app.redo.click()
    await expect.poll(() => app.text(SIGN)).toBe(`${before}!`)
    await expect(app.redo).toBeDisabled()
  })
})

test.describe('formatting', () => {
  test('Ctrl/Cmd+B makes a selection bold, and again takes it off', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([SIGN, 0])
    for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowRight')
    expect((await app.charState([SIGN, 0], [SIGN, 5])).bold).toBe(false)
    await expect(app.bold).toHaveAttribute('aria-pressed', 'false')

    await page.keyboard.press(`${MOD}+b`)
    await expect.poll(async () => (await app.charState([SIGN, 0], [SIGN, 5])).bold).toBe(true)
    await expect(app.bold).toHaveAttribute('aria-pressed', 'true')
    // Only the selection: the rest of the paragraph is untouched.
    expect((await app.charState([SIGN, 6], [SIGN, 12])).bold).toBe(false)
    // The selection stays, and the text is unchanged.
    expect(await app.head()).toEqual([SIGN, 5])
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen')
    await expect(app.state).toHaveText('Ikke gemt')

    await page.keyboard.press(`${MOD}+b`)
    await expect.poll(async () => (await app.charState([SIGN, 0], [SIGN, 5])).bold).toBe(false)
    await expect(app.bold).toHaveAttribute('aria-pressed', 'false')
  })

  test('the bold and italic buttons act on the selection', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([SIGN, 0])
    for (let i = 0; i < 5; i++) await page.keyboard.press('Shift+ArrowRight')
    await app.bold.click()
    await app.italic.click()
    await expect
      .poll(() => app.charState([SIGN, 0], [SIGN, 5]))
      .toEqual({ bold: true, italic: true })
    await expect(app.italic).toHaveAttribute('aria-pressed', 'true')
    // Each formatting command is its own undo step.
    await page.keyboard.press(`${MOD}+z`)
    await expect
      .poll(() => app.charState([SIGN, 0], [SIGN, 5]))
      .toEqual({ bold: true, italic: false })
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(async () => (await app.charState([SIGN, 0], [SIGN, 5])).bold).toBe(false)
  })

  test('the style menu applies "Overskrift 2" and the outline gains the heading', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const items = app.outline.locator('li a')
    const headings = await items.count()
    expect(headings).toBeGreaterThanOrEqual(2)

    await app.select([SIGN - 1, 0]) // "Med venlig hilsen"
    await expect(page.locator('#style-name')).not.toHaveText('Overskrift 2')
    await page.locator('#style-btn').click()
    await expect(page.locator('#style-menu')).toBeVisible()
    await page.locator('#style-menu button', { hasText: /^Overskrift 2/ }).click()

    await expect(page.locator('#style-name')).toHaveText('Overskrift 2')
    await expect(items).toHaveCount(headings + 1)
    await expect(app.outline).toContainText('Med venlig hilsen')
    await expect(page.locator('#style-menu')).toBeHidden()
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, SIGN - 1)).toBe(2)
  })

  test('a heading in the outline moves the caret there', async ({ app }) => {
    await app.open(LETTER)
    await app.outline.locator('a', { hasText: 'Klagevejledning' }).click()
    expect(await app.head()).toEqual([10, 0])
  })
})

test.describe('lists', () => {
  /** Three new paragraphs after the signature, typed for real, selected. */
  async function threeParagraphs(
    app: import('./fixtures').App,
    page: import('@playwright/test').Page,
  ) {
    await app.caretAtEnd(SIGN)
    for (const w of ['æble', 'pære', 'blomme']) {
      await page.keyboard.press('Enter')
      await page.keyboard.type(w)
    }
    await expect.poll(() => app.text(SIGN + 3)).toBe('blomme')
    for (let i = 0; i < 2; i++) await page.keyboard.press('Shift+ArrowUp')
    await page.keyboard.press('Shift+Home')
  }

  test('three paragraphs become a bulleted list; Tab and Shift+Tab change level', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await threeParagraphs(app, page)
    await app.bullets.click()
    for (const i of [1, 2, 3]) await expect.poll(() => app.label(SIGN + i)).toBe('•')
    await expect(app.bullets).toHaveAttribute('aria-pressed', 'true')
    await expect(app.numbers).toHaveAttribute('aria-pressed', 'false')
    expect(await app.label(SIGN)).toBeNull()
    const level0 = await app.indent(SIGN + 2)

    await app.select([SIGN + 2, 2])
    await page.keyboard.press('Tab')
    await expect.poll(() => app.indent(SIGN + 2)).toBeGreaterThan(level0)
    // The neighbours stay where they were.
    expect(await app.indent(SIGN + 1)).toBe(level0)
    expect(await app.indent(SIGN + 3)).toBe(level0)

    await page.keyboard.press('Shift+Tab')
    await expect.poll(() => app.indent(SIGN + 2)).toBe(level0)

    // Pressing the button again takes the list off.
    await app.bullets.click()
    await expect.poll(() => app.label(SIGN + 2)).toBeNull()
    await expect(app.bullets).toHaveAttribute('aria-pressed', 'false')
    expect(await app.label(SIGN + 1)).toBe('•')
    expect(await app.label(SIGN + 3)).toBe('•')
  })

  test('numbered lists count', async ({ app, page }) => {
    await app.open(LETTER)
    await threeParagraphs(app, page)
    await app.numbers.click()
    await expect.poll(() => app.label(SIGN + 1)).toBe('1.')
    expect(await app.label(SIGN + 2)).toBe('2.')
    expect(await app.label(SIGN + 3)).toBe('3.')
    await expect(app.numbers).toHaveAttribute('aria-pressed', 'true')
  })

  test('Tab on the first item is refused in Danish', async ({ app, page }) => {
    await app.open(LETTER)
    await threeParagraphs(app, page)
    await app.bullets.click()
    await expect.poll(() => app.label(SIGN + 1)).toBe('•')
    await app.select([SIGN + 1, 1])
    await page.keyboard.press('Tab')
    await expect(app.note).toHaveText('Det første punkt i en liste kan ikke rykkes ind.')
    expect(await app.indent(SIGN + 1)).toBe(await app.indent(SIGN + 3))
  })

  test('lists in a sample keep their numbering and levels', async ({ app }) => {
    await app.open(LISTS)
    expect(await app.label(1)).toBe('1.')
    expect(await app.label(7)).toBe('•')
    expect(await app.indent(4)).toBeGreaterThan(await app.indent(2))
    await app.select([3, 0])
    await expect(app.numbers).toHaveAttribute('aria-pressed', 'true')
    await app.select([8, 0])
    await expect(app.bullets).toHaveAttribute('aria-pressed', 'true')
  })

  test('a list in a table is refused in Danish', async ({ app, page }) => {
    await app.open('tables-widths-merged.odt')
    await app.select([1, 0]) // "Sagstype", in the table
    await app.bullets.click()
    await expect(app.note).toHaveText('Lister i tabeller kan ikke laves endnu.')
    expect(await app.label(1)).toBeNull()
    await expect(page.locator('#state-text')).toHaveText('Gemt')
  })
})

test.describe('tables', () => {
  const TABLES = 'tables-widths-merged.odt'
  const borders = (page: import('@playwright/test').Page) =>
    page.locator('.pages svg.cells line.b').count()

  test('borders are drawn on the paper, and are no longer reported as missing', async ({
    app,
    page,
  }) => {
    await app.open(TABLES)
    await expect.poll(() => borders(page)).toBeGreaterThan(4)
    await expect(page.locator('#st-omitted')).not.toContainText('kanter')
  })

  test('the Tabel menu inserts a row, and undo takes it away again', async ({ app, page }) => {
    await app.open(TABLES)
    const before = (await app.tables())[0] as number[][]
    const cell = before[1]?.[1] as number
    await app.select([cell, 0])
    await expect(page.locator('#table-btn')).toBeEnabled()
    await app.tableMenu('Indsæt række under')
    await expect
      .poll(async () => ((await app.tables())[0] as number[][]).length)
      .toBe(before.length + 1)
    // The caret is in the new row, same column; the row is drawn.
    const now = (await app.tables())[0] as number[][]
    expect((await app.head())[0]).toBe(now[2]?.[1])
    expect(await app.text(now[2]?.[1] as number)).toBe('')
    await expect(app.state).toHaveText('Ikke gemt')
    await page.locator('#undo').click()
    await expect
      .poll(async () => ((await app.tables())[0] as number[][]).length)
      .toBe(before.length)
  })

  test('the Tabel menu: row and column items wait for a table; arrows and Escape work', async ({
    app,
    page,
  }) => {
    await app.open(TABLES)
    await app.select([0, 0])
    await page.locator('#table-btn').click()
    const menu = page.locator('#table-menu')
    await expect(menu).toBeVisible()
    await expect(menu.getByRole('menuitem', { name: 'Indsæt tabel' })).toBeEnabled()
    await expect(menu.getByRole('menuitem', { name: 'Slet række' })).toBeDisabled()
    await expect(menu.getByRole('menuitem', { name: 'Indsæt kolonne til højre' })).toBeDisabled()
    await expect(menu.getByRole('menuitem', { name: 'Indsæt tabel' })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(menu).toBeHidden()
    // In a table every item is on, and arrows move between them.
    const t = (await app.tables())[0] as number[][]
    await app.select([t[0]?.[0] as number, 0])
    await page.locator('#table-btn').click()
    await expect(menu.getByRole('menuitem', { name: 'Slet række' })).toBeEnabled()
    await page.keyboard.press('ArrowDown')
    await expect(menu.getByRole('menuitem', { name: 'Indsæt række over' })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(menu).toBeHidden()
  })

  test('Tab moves between cells, Shift+Tab back, and Tab in the last cell adds a row', async ({
    app,
    page,
  }) => {
    await app.open(TABLES)
    const t = (await app.tables())[0] as number[][]
    await app.select([t[0]?.[0] as number, 0])
    await page.keyboard.press('Tab')
    expect((await app.head())[0]).toBe(t[0]?.[1])
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
    expect((await app.head())[0]).toBe(t[1]?.[0])
    await page.keyboard.press('Shift+Tab')
    expect((await app.head())[0]).toBe(t[0]?.[2])
    await expect(app.state).not.toHaveText('Ikke gemt')
    // Walk to the end: the last Tab adds a row.
    const last = t[t.length - 1]?.[(t[t.length - 1]?.length ?? 1) - 1] as number
    await app.select([last, 0])
    await page.keyboard.press('Tab')
    await expect.poll(async () => ((await app.tables())[0] as number[][]).length).toBe(t.length + 1)
    const now = (await app.tables())[0] as number[][]
    expect((await app.head())[0]).toBe(now[t.length]?.[0])
    await expect(app.state).toHaveText('Ikke gemt')
  })

  test('Indsæt tabel makes a bordered 3×3 table you can type in', async ({ app, page }) => {
    await app.open(LETTER)
    const tables = (await app.tables()).length
    const lines = await borders(page)
    await app.select([SIGN, 0])
    await app.tableMenu('Indsæt tabel')
    await expect.poll(async () => (await app.tables()).length).toBe(tables + 1)
    const made = (await app.tables()).find(
      (t) => t.length === 3 && t[0]?.length === 3,
    ) as number[][]
    expect((await app.head())[0]).toBe(made[0]?.[0])
    await expect.poll(() => borders(page)).toBeGreaterThan(lines + 8)
    await page.keyboard.type('Hej')
    expect(await app.text(made[0]?.[0] as number)).toBe('Hej')
    await page.keyboard.press('Tab')
    await page.keyboard.type('Dig')
    expect(await app.text(made[0]?.[1] as number)).toBe('Dig')
  })
})

test.describe('view', () => {
  test('the zoom buttons change the percentage', async ({ app }) => {
    await app.open(LETTER)
    const pct = async () => Number.parseInt((await app.zoom.textContent()) ?? '', 10)
    const start = await pct()
    expect(start).toBeGreaterThan(0)

    await app.page.locator('#zoom-in').click()
    await expect.poll(pct).toBeGreaterThan(start)
    await app.page.locator('#zoom-out').click()
    await app.page.locator('#zoom-out').click()
    await expect.poll(pct).toBeLessThan(start)
    await app.page.locator('#zoom-fit').click()
    await expect.poll(pct).toBe(start)
    // The text still reads the same after re-laying out.
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen')
  })

  test('editing still works after zooming', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#zoom-out').click()
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('å')
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingenå')
  })

  test('the outline can be hidden', async ({ app, page }) => {
    await app.open(LETTER)
    await expect(page.locator('#outline')).toBeVisible()
    await page.locator('#toggle-outline').click()
    await expect(page.locator('#outline')).toBeHidden()
    await expect(page.locator('#toggle-outline')).toHaveAttribute('aria-pressed', 'false')
    expect(await app.outline.count()).toBe(1)
  })

  test('the outline floats: toggling it never moves or resizes the page', async ({ app, page }) => {
    await app.open(LETTER)
    const box = () => page.locator('#doc').boundingBox()
    const open = await box()
    await page.locator('#toggle-outline').click()
    expect(await box()).toEqual(open)
    await page.locator('#toggle-outline').click()
    expect(await box()).toEqual(open)
    // Bare on the canvas where there is room, a card over the page when not.
    await expect(page.locator('#outline')).not.toHaveClass(/over/)
    await page.setViewportSize({ width: 900, height: 800 })
    await expect(page.locator('#outline')).toHaveClass(/over/)
  })

  test('every dialog closes with its X ("Luk") and with Escape', async ({ app, page }) => {
    await app.open(LETTER)
    const keys = page.locator('#keys-dialog')
    await app.command('Tastaturgenveje')
    await expect(keys).toBeVisible()
    await keys.getByRole('button', { name: 'Luk', exact: true }).click()
    await expect(keys).toBeHidden()
    await app.command('Tastaturgenveje')
    await expect(keys).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(keys).toBeHidden()
    // The palette closes with Escape too.
    await page.keyboard.press(`${MOD}+/`)
    await expect(page.locator('#palette-dialog')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.locator('#palette-dialog')).toBeHidden()
  })
})

test.describe('page styles, headers and footers', () => {
  const HEAD = 'letterhead-letter-first-page.odt'
  const WIDE = 'landscape-page-in-the-middle.odt'

  test('every page shows its footer with its own page number', async ({ app, page }) => {
    await app.open(HEAD)
    const n = await page.locator('.pages .page').count()
    expect(n).toBeGreaterThanOrEqual(2)
    for (let i = 0; i < n; i++) {
      await expect(page.locator('.pages .page').nth(i).locator('.furniture')).toContainText(
        `Side ${i + 1} af ${n}`,
      )
    }
    // The first page has the letterhead with its logo, the others the running head.
    const first = page.locator('.pages .page').first().locator('.furniture')
    await expect(first).toContainText('Teknik og Miljø')
    await expect(first.locator('img')).toHaveCount(1)
    await expect(page.locator('.pages .page').nth(1).locator('.furniture')).toContainText(
      'Byggesag 2026-0193',
    )
    // Furniture is not text of the document: not in the flow, hidden from readers.
    await expect(page.locator('.flow')).not.toContainText('Side 1 af')
    await expect(page.locator('.pages')).toHaveAttribute('aria-hidden', 'true')
  })

  test('a click in the header puts the caret in the body', async ({ app, page }) => {
    await app.open(HEAD)
    const box = await page
      .locator('.pages .page')
      .first()
      .locator('.furniture span')
      .first()
      .boundingBox()
    expect(box).not.toBeNull()
    await page.mouse.click((box?.x ?? 0) + 4, (box?.y ?? 0) + 4)
    const [flat] = await app.head()
    expect(flat).toBeGreaterThanOrEqual(0)
    await page.keyboard.type('x')
    await expect.poll(() => app.text(flat)).toContain('x')
  })

  test('a landscape page is wider, and the page count follows the sizes', async ({ app, page }) => {
    await app.open(WIDE)
    const widths = await page
      .locator('.pages .page')
      .evaluateAll((els) => els.map((e) => (e as HTMLElement).offsetWidth))
    const heights = await page
      .locator('.pages .page')
      .evaluateAll((els) => els.map((e) => (e as HTMLElement).offsetHeight))
    expect(new Set(widths).size).toBe(2)
    const wide = widths.indexOf(Math.max(...widths))
    expect(widths[wide]).toBeGreaterThan(heights[wide] as number)
    expect(widths[0]).toBeLessThan(heights[0] as number)
    // Every page sits below the one before, whatever its size.
    const tops = await page
      .locator('.pages .page')
      .evaluateAll((els) => els.map((e) => (e as HTMLElement).offsetTop))
    for (let i = 1; i < tops.length; i++)
      expect(tops[i]).toBeGreaterThan((tops[i - 1] as number) + (heights[i - 1] as number) - 1)
    // The status row names the page in view.
    await page.locator('#scroller').evaluate((el, y) => {
      el.scrollTop = y
    }, tops[wide] as number)
    await expect(page.locator('#st-page')).toHaveText(`Side ${wide + 1} af ${widths.length}`)
    // The caret and text on the landscape page are placed on it.
    const heading = await page.evaluate(() =>
      window.skriv.doc.paras.findIndex((_, i) =>
        window.skriv.doc.text(i).startsWith('Række 1, kolonne 1'),
      ),
    )
    await app.select([heading, 2])
    const pageBox = await page.locator('.pages .page').nth(wide).boundingBox()
    const caret = await page.locator('.caret').boundingBox()
    expect(caret?.y ?? 0).toBeGreaterThan(pageBox?.y ?? 0)
    expect(caret?.y ?? 0).toBeLessThan((pageBox?.y ?? 0) + (pageBox?.height ?? 0))
  })
})

test.describe('footnotes and endnotes', () => {
  const paper = (page: import('@playwright/test').Page, i = 0) =>
    page.locator('.pages .page').nth(i).locator('.furniture')
  const note = (page: import('@playwright/test').Page, name: string) =>
    page.locator('.flow .notes').getByRole('note', { name, exact: true })
  /** The flat index of the first paragraph of the note whose label is `label`. */
  const noteFlat = (page: import('@playwright/test').Page, label: string) =>
    page.evaluate(
      (l) => window.skriv.doc.noteParas.find((n) => n.label === l && n.note[2] === 0)?.flat ?? -1,
      label,
    )

  test("the letter's footnote is text at the foot of page 1, under the rule", async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const first = page.locator('.pages .page').first()
    // The text is in the flow, after the body, as a note named by its number.
    await expect(note(page, 'Fodnote 1')).toHaveText('Jf. byggelovens § 16.')
    // The paper has the short rule and the number.
    await expect(paper(page).locator('.note-rule')).toBeVisible()
    await expect(paper(page).locator('.note-label')).toHaveText('1')
    await expect(paper(page)).not.toContainText('Jf. byggelovens')
    const rule = await paper(page).locator('.note-rule').boundingBox()
    const text = await note(page, 'Fodnote 1').locator('.r').first().boundingBox()
    const sheet = await first.boundingBox()
    const body = await page.locator('.flow > p span.r').last().boundingBox()
    expect(rule && text && sheet && body).toBeTruthy()
    expect(text?.y ?? 0).toBeGreaterThan(rule?.y ?? 1e9)
    expect(text?.y ?? 0).toBeGreaterThan(body?.y ?? 1e9)
    expect((text?.y ?? 0) + (text?.height ?? 0)).toBeLessThanOrEqual(
      (sheet?.y ?? 0) + (sheet?.height ?? 0),
    )
    await expect(page.locator('#st-omitted')).not.toContainText('fodnote')
  })

  test('Indsæt › Fodnote puts the caret in the new note, its text is typed there, and undo removes it', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await app.findPara(60)
    await app.select([flat, 10])
    await app.menu('insert', 'Fodnote')
    // The citation comes before the letter's own note: it is 1, and that one 2.
    await expect.poll(() => app.text(flat)).toContain('1')
    const own = await noteFlat(page, '1')
    expect(own).toBeGreaterThan(0)
    expect(await app.head()).toEqual([own, 0])
    await page.keyboard.type('Se også § 7.')
    await page.keyboard.press('Enter')
    await page.keyboard.type('Stk. 2.')
    await expect(note(page, 'Fodnote 1').locator('p')).toHaveText(['Se også § 7.', 'Stk. 2.'])
    await expect(note(page, 'Fodnote 2')).toHaveText('Jf. byggelovens § 16.')
    await expect(app.state).toHaveText('Ikke gemt')
    // The body is untouched by the typing.
    expect(await app.text(flat)).not.toContain('Se også')
    // Undo: the second paragraph's text, the paragraph, the first's text, the note.
    for (let i = 0; i < 3; i++) await app.undo.click()
    await expect(note(page, 'Fodnote 1')).toHaveText('')
    await app.undo.click()
    await expect(page.locator('.flow .notes [role=note]')).toHaveCount(1)
    // The letter's own note is 1 again.
    await expect(note(page, 'Fodnote 1')).toHaveText('Jf. byggelovens § 16.')
    expect(await app.text(flat)).not.toContain('1')
  })

  test("a click in a note's text puts the caret there; the note keeps to itself", async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await noteFlat(page, '1')
    const end = [...'Jf. byggelovens § 16.'].length
    const at = await app.pointAt(flat, end)
    // The caret elsewhere first, without scrolling away from the note.
    await app.select([0, 0], [0, 0], false)
    await page.mouse.click(at.x + 1, at.y)
    expect(await app.head()).toEqual([flat, end])
    await page.keyboard.type(' Stk. 2.')
    await expect(note(page, 'Fodnote 1')).toHaveText('Jf. byggelovens § 16. Stk. 2.')
    // Backspace at the note's start, Delete at its end, and the arrow keys
    // don't leave it; select all is the note's text.
    await page.keyboard.press('Delete')
    await app.select([flat, 0])
    await page.keyboard.press('Backspace')
    await page.keyboard.press('ArrowLeft')
    expect(await app.head()).toEqual([flat, 0])
    await expect(note(page, 'Fodnote 1')).toHaveText('Jf. byggelovens § 16. Stk. 2.')
    await page.keyboard.press(`${MOD}+a`)
    expect(await app.anchor()).toEqual([flat, 0])
    expect(await app.head()).toEqual([flat, [...'Jf. byggelovens § 16. Stk. 2.'].length])
    // Bold works in a note as in the body.
    await page.keyboard.press(`${MOD}+b`)
    await expect(app.bold).toHaveAttribute('aria-pressed', 'true')
  })

  test('Indsæt › Tilbage til teksten and Gå til noten move between a citation and its note', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await noteFlat(page, '1')
    await app.select([flat, 3])
    await page.locator('#insert-btn').click()
    const menu = page.locator('#insert-menu')
    // A note can't hold a note.
    await expect(menu.getByRole('menuitem', { name: 'Fodnote' })).toBeDisabled()
    await page.keyboard.press('Escape')
    await app.command('Tilbage til teksten')
    const [citing, off] = await app.head()
    expect(citing).toBeLessThan(flat)
    expect(await app.text(citing)).toContain('1')
    await app.command('Gå til noten')
    expect(await app.head()).toEqual([flat, [...'Jf. byggelovens § 16.'].length])
    expect(off).toBeGreaterThan(0)
  })

  test('Indsæt › Slutnote puts the note on a page after the body, typed in place', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const before = await page.locator('.pages .page').count()
    const flat = await app.findPara(60)
    await app.select([flat, 5])
    await app.command('Slutnote')
    await page.keyboard.type('Kilde: kommunens sagsdatabase.')
    await expect(page.locator('.pages .page')).toHaveCount(before + 1)
    // Numbered as the letter's settings say: i, ii, …
    await expect(note(page, 'Slutnote i')).toHaveText('Kilde: kommunens sagsdatabase.')
    await expect(paper(page, before).locator('.note-label')).toHaveText('i')
    await expect(page.locator('.pages .page').nth(before).locator('.note-rule')).toHaveCount(0)
    // The note's text is on that page.
    const sheet = await page.locator('.pages .page').nth(before).boundingBox()
    const text = await note(page, 'Slutnote i').locator('.r').first().boundingBox()
    expect(text?.y ?? 0).toBeGreaterThan(sheet?.y ?? 1e9)
  })

  test('a note that wraps is drawn line by line, each character once', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await noteFlat(page, '1')
    const long =
      ' Denne note er gjort lang med vilje, så den bryder over flere linjer i noteområdet nederst på siden, og hver linje tegnes for sig.'
    await app.caretAtEnd(flat)
    await page.keyboard.type(long)
    const runs = note(page, 'Fodnote 1').locator('.r')
    await expect.poll(() => runs.count()).toBeGreaterThan(1)
    await expect(note(page, 'Fodnote 1')).toHaveText(`Jf. byggelovens § 16.${long}`)
    // The lines stack: each run below the one before.
    const ys = await runs.evaluateAll((els) => els.map((e) => e.getBoundingClientRect().top))
    for (let i = 1; i < ys.length; i++) expect(ys[i]).toBeGreaterThan(ys[i - 1] as number)
  })
})

test.describe('saving', () => {
  test('Gem downloads an ODT that opens again with the edits', async ({ app, page }, testInfo) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' – gemt med æøå')
    await page.keyboard.press('Enter')
    await page.keyboard.type('Ny linje')
    await app.select([SIGN - 1, 0])
    await page.keyboard.press('Shift+End')
    await page.keyboard.press(`${MOD}+b`)
    await expect(app.state).toHaveText('Ikke gemt')
    const edited = await app.texts()

    const file = await app.saveDownload(testInfo, 'saved.odt', undefined, LETTER)
    await expect(app.state).toHaveText('Gemt som download')

    // A fresh page, the file through the (hidden) file input.
    const other = await app.reopenFile(file)
    const reopened = await other.texts()
    expect(reopened).toEqual(edited)
    expect(reopened[SIGN]).toBe('Byggesagsafdelingen – gemt med æøå')
    expect(reopened[SIGN + 1]).toBe('Ny linje')
    expect((await other.charState([SIGN - 1, 0], [SIGN - 1, 3])).bold).toBe(true)
    await expect(other.state).toHaveText('Gemt')
    await expect(other.page.locator('#title')).not.toHaveText('skriv')
  })

  test('Ctrl/Cmd+S saves too', async ({ app, page }, testInfo) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('s')
    await app.saveDownload(
      testInfo,
      'shortcut-saved.odt',
      () => page.keyboard.press(`${MOD}+s`),
      LETTER,
    )
    await expect(app.state).toHaveText('Gemt som download')
  })

  test('an untouched document saves and reopens unchanged', async ({ app, page }, testInfo) => {
    await app.open(LISTS)
    const before = await app.texts()
    const file = await app.saveDownload(testInfo, 'same.odt')
    const other = await app.reopenFile(file)
    expect(await other.texts()).toEqual(before)
    expect(
      await other.page.evaluate(() => window.skriv.doc.paras.map((p) => `${p.label}|${p.indent}`)),
    ).toEqual(
      await page.evaluate(() => window.skriv.doc.paras.map((p) => `${p.label}|${p.indent}`)),
    )
  })
})

test.describe('table rows over page breaks, and text around pictures', () => {
  const SPLIT = 'table-rows-split-across-pages.odt'
  const WRAP = 'wrapped-images-text-beside.odt'

  test("a split row's continuation is drawn on the next page, with the header row repeated, and is clickable", async ({
    app,
    page,
  }) => {
    await app.open(SPLIT)
    const n = await page.locator('.pages .page').count()
    expect(n).toBeGreaterThanOrEqual(2)
    // The header row repeats on page 2, as furniture (not in the flow).
    await expect(page.locator('.pages .page').nth(1).locator('.furniture')).toContainText('Sag')
    await expect(page.locator('.pages .page').nth(1).locator('.furniture')).toContainText(
      'Afgørelse',
    )
    // Page 1 has the real header row, and no furniture.
    await expect(page.locator('.pages .page').first().locator('.furniture')).toHaveCount(0)
    // The cell's last lines are on page 2: its text there is real body text.
    const last = page.locator('.flow span.r', { hasText: 'trin 70' }).first()
    await last.scrollIntoViewIfNeeded()
    await expect(last).toBeVisible()
    const box = await last.boundingBox()
    const paper = await page.locator('.pages .page').nth(1).boundingBox()
    expect(box && paper).toBeTruthy()
    expect((box?.y ?? 0) > (paper?.y ?? 1e9)).toBe(true)
    // A click on it puts the caret in that paragraph, and typing goes there.
    await page.mouse.click((box?.x ?? 0) + 3, (box?.y ?? 0) + (box?.height ?? 0) / 2)
    const [flat] = await app.head()
    expect(await app.text(flat)).toContain('trin 70')
    await page.keyboard.type('Q')
    await expect.poll(() => app.text(flat)).toContain('Q')
    // The caret is drawn on page 2 too.
    const positions = await page.evaluate(() => {
      const sheet = document.querySelectorAll('.pages .page')[1]?.getBoundingClientRect()
      const caret = document.querySelector('.caret')?.getBoundingClientRect()
      const input = document.querySelector('textarea.input')?.getBoundingClientRect()
      if (!sheet || !caret) throw new Error('Missing second page or caret')
      return { top: sheet.top, bottom: sheet.bottom, caret: caret.top, input: input?.top }
    })
    expect(positions.caret).toBeGreaterThan(positions.top)
    expect(positions.caret).toBeLessThan(positions.bottom)
    if (positions.input !== undefined) expect(positions.input).toBeCloseTo(positions.caret, 0)
  })

  test('text beside a wrapped picture starts after it (or stops before it)', async ({
    app,
    page,
  }) => {
    await app.open(WRAP)
    const images = page.locator('.flow img')
    await expect(images).toHaveCount(3)
    const spans = await page.locator('.flow p span.r').evaluateAll((els) =>
      els.map((e) => {
        const r = e.getBoundingClientRect()
        return { x: r.x, right: r.right, y: r.y, bottom: r.bottom }
      }),
    )
    // Picture 1: at the right edge, text on its left. Picture 2: at the
    // left edge, text to its right.
    const right = await images.nth(0).boundingBox()
    const left = await images.nth(1).boundingBox()
    expect(right && left).toBeTruthy()
    const overlaps = (b: { y: number; height: number }, s: { y: number; bottom: number }) =>
      s.bottom > b.y + 1 && s.y < b.y + b.height - 1
    const besideRight = spans.filter((s) => overlaps(right as never, s))
    expect(besideRight.length).toBeGreaterThan(3)
    for (const s of besideRight) expect(s.right).toBeLessThanOrEqual((right?.x ?? 0) + 0.5)
    const besideLeft = spans.filter((s) => overlaps(left as never, s))
    expect(besideLeft.length).toBeGreaterThan(3)
    for (const s of besideLeft)
      expect(s.x).toBeGreaterThanOrEqual((left?.x ?? 0) + (left?.width ?? 0) - 0.5)
  })
})
