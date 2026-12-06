// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Lists as in Word and Google Docs: the caret stays put through list edits,
// "- " and "1. " start a list, Backspace at the start of an item takes the
// bullet off before it merges, Ctrl/Cmd+Shift+8 and 7, and the style menu
// taking the keyboard. Driven with real input.

import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { type App, expect, MOD, test } from './fixtures'

const STYLES_DOCX = fileURLToPath(
  new URL(
    '../../../crates/docx/tests/fixtures/styles-inheritance-and-direct-formatting.docx',
    import.meta.url,
  ),
)

const LETTER = 'danish-municipal-letter.odt'

/** The first of `n` plain body paragraphs in a row (not in a table, not locked, not headings). */
function run(app: App, n = 3): Promise<number> {
  return app.page.evaluate((count) => {
    const { doc } = window.skriv
    const d = doc as unknown as { inTable(f: number): boolean }
    const ok = (i: number) => {
      const p = doc.paras[i]
      return !!p && !d.inTable(i) && !p.locked && !p.h && !p.label && doc.length(i) > 8
    }
    for (let i = 0; i + count <= doc.paras.length; i++)
      if (Array.from({ length: count }, (_, k) => ok(i + k)).every(Boolean)) return i
    return -1
  }, n)
}

const level = (app: App, flat: number): Promise<number> =>
  app.page.evaluate(
    (i) => (window.skriv.doc as unknown as { listLevel(f: number): number }).listLevel(i),
    flat,
  )

test.describe('lists keep the caret', () => {
  test('toggling a list, Tab and Shift+Tab keep the offset and the selection', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const f = await run(app)
    expect(f).toBeGreaterThanOrEqual(0)
    await app.select([f + 1, 5])
    await app.bullets.click()
    await expect
      .poll(() => page.evaluate((i) => window.skriv.doc.listKind(i), f + 1))
      .toBe('bullet')
    expect(await app.head()).toEqual([f + 1, 5])
    expect(await app.anchor()).toEqual([f + 1, 5])

    // A selection across two paragraphs keeps its anchor and head.
    await app.select([f + 2, 4], [f, 3])
    await app.numbers.click()
    expect(await app.anchor()).toEqual([f, 3])
    expect(await app.head()).toEqual([f + 2, 4])
    await app.numbers.click()
    expect(await app.anchor()).toEqual([f, 3])
    expect(await app.head()).toEqual([f + 2, 4])

    // Tab and Shift+Tab.
    await app.bullets.click()
    await app.select([f + 1, 6])
    await page.keyboard.press('Tab')
    expect(await level(app, f + 1)).toBe(1)
    expect(await app.head()).toEqual([f + 1, 6])
    await page.keyboard.press('Shift+Tab')
    expect(await level(app, f + 1)).toBe(0)
    expect(await app.head()).toEqual([f + 1, 6])

    // Forøg indrykning (from the palette) acts as Tab in a list.
    await app.command('Forøg indrykning')
    expect(await level(app, f + 1)).toBe(1)
    expect(await app.head()).toEqual([f + 1, 6])
  })
})

test.describe('typing a marker starts a list', () => {
  for (const [typed, kind] of [
    ['- ', 'bullet'],
    ['* ', 'bullet'],
    ['1. ', 'number'],
    ['1) ', 'number'],
  ] as const) {
    test(`"${typed}" at the start of a paragraph makes a ${kind} item, and undo gives the text back`, async ({
      app,
      page,
    }) => {
      await app.open(LETTER)
      const f = await run(app, 1)
      const before = await app.text(f)
      await app.select([f, 0])
      await page.keyboard.type(typed)
      await expect.poll(() => page.evaluate((i) => window.skriv.doc.listKind(i), f)).toBe(kind)
      expect(await app.text(f)).toBe(before)
      expect(await app.head()).toEqual([f, 0])
      // Typing goes on in the item.
      await page.keyboard.type('x')
      expect(await app.text(f)).toBe(`x${before}`)
      await page.keyboard.press(`${MOD}+z`)
      expect(await app.text(f)).toBe(before)
      // One more undo gives back the typed marker.
      await page.keyboard.press(`${MOD}+z`)
      expect(await page.evaluate((i) => window.skriv.doc.listKind(i), f)).toBe('none')
      expect(await app.text(f)).toBe(`${typed}${before}`)
      expect(await app.head()).toEqual([f, typed.length])
    })
  }

  test('a dash that is not at the start of the paragraph stays text', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app, 1)
    const before = await app.text(f)
    await app.select([f, 1])
    await page.keyboard.type('- ')
    expect(await page.evaluate((i) => window.skriv.doc.listKind(i), f)).toBe('none')
    expect(await app.text(f)).toBe(`${before[0]}- ${before.slice(1)}`)
  })

  test('not in a heading', async ({ app, page }) => {
    await app.open(LETTER)
    const h = await page.evaluate(() => window.skriv.doc.paras.findIndex((p) => p.h > 0))
    expect(h).toBeGreaterThanOrEqual(0)
    await app.select([h, 0])
    await page.keyboard.type('- ')
    expect(await page.evaluate((i) => window.skriv.doc.listKind(i), h)).toBe('none')
    expect((await app.text(h)).startsWith('- ')).toBe(true)
  })
})

test.describe('typing a marker only starts a list in body text', () => {
  for (const style of ['Billedtekst', 'Fodnote', 'Indeks', 'Liste']) {
    test(`not in ${style}`, async ({ app, page }) => {
      await app.open(LETTER)
      const f = await run(app, 1)
      await app.select([f, 0])
      await app.command('Typografi', style)
      const before = await app.text(f)
      await page.keyboard.type('- ')
      expect(await page.evaluate((i) => window.skriv.doc.listKind(i), f)).toBe('none')
      expect(await app.text(f)).toBe(`- ${before}`)
    })
  }

  test('still in Brødtekst and Standard', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app, 1)
    await app.select([f, 0])
    await app.command('Typografi', 'Standard')
    await page.keyboard.type('- ')
    await expect.poll(() => page.evaluate((i) => window.skriv.doc.listKind(i), f)).toBe('bullet')
  })
})

test.describe('Backspace at the start of a list item', () => {
  test('takes the bullet off, keeping the text; the next one merges', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app)
    const texts = await app.texts()
    await app.select([f + 1, 0], [f, 0])
    await app.bullets.click()
    await app.select([f + 1, 0])
    await page.keyboard.press('Backspace')
    expect(await page.evaluate((i) => window.skriv.doc.listKind(i), f + 1)).toBe('none')
    expect(await app.texts()).toEqual(texts)
    expect(await app.head()).toEqual([f + 1, 0])
    // Now an ordinary paragraph: Backspace merges it into the one before.
    await page.keyboard.press('Backspace')
    expect(await app.text(f)).toBe(`${texts[f]}${texts[f + 1]}`)
  })

  test('outdents a nested item first', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app)
    await app.select([f + 1, 0], [f, 0])
    await app.numbers.click()
    await app.select([f + 1, 3])
    await page.keyboard.press('Tab')
    expect(await level(app, f + 1)).toBe(1)
    await app.select([f + 1, 0])
    await page.keyboard.press('Backspace')
    expect(await level(app, f + 1)).toBe(0)
    expect(await page.evaluate((i) => window.skriv.doc.listKind(i), f + 1)).toBe('number')
    await page.keyboard.press('Backspace')
    expect(await page.evaluate((i) => window.skriv.doc.listKind(i), f + 1)).toBe('none')
  })
})

test.describe('list shortcuts', () => {
  test('Mod+Shift+8 toggles bullets and Mod+Shift+7 numbers', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app, 1)
    await app.select([f, 4])
    const kind = () => page.evaluate((i) => window.skriv.doc.listKind(i), f)
    await page.keyboard.press(`${MOD}+Shift+8`)
    expect(await kind()).toBe('bullet')
    await page.keyboard.press(`${MOD}+Shift+8`)
    expect(await kind()).toBe('none')
    await page.keyboard.press(`${MOD}+Shift+7`)
    expect(await kind()).toBe('number')
    await page.keyboard.press(`${MOD}+Shift+7`)
    expect(await kind()).toBe('none')
    expect(await app.head()).toEqual([f, 4])
  })

  test('Mod+Shift+7 as a Danish keyboard sends it ("/" with Shift) makes numbers, not the palette', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const f = await run(app, 1)
    await app.select([f, 4])
    await page.evaluate(() => {
      document.activeElement?.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: '/',
          code: 'Digit7',
          shiftKey: true,
          ctrlKey: true,
          metaKey: false,
          bubbles: true,
          cancelable: true,
        }),
      )
    })
    expect(await page.evaluate((i) => window.skriv.doc.listKind(i), f)).toBe('number')
    await expect(page.locator('#palette-dialog')).toBeHidden()
  })

  test('they are in the palette and the shortcuts dialog', async ({ app, page }) => {
    await app.open(LETTER)
    const hit = await app.paletteHit('punktliste')
    await expect(hit).toContainText(/(Ctrl\+Skift\+|⇧⌘)8/)
    await page.keyboard.press('Escape')
    const cells = page.locator(
      '#keys-dialog [data-shortcut="bullets"], #keys-dialog [data-shortcut="numbers"]',
    )
    await expect(cells).toHaveCount(2)
  })
})

test.describe('the style menu', () => {
  test('takes the keyboard: arrows, Enter, and Escape back to the text', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app, 1)
    const before = await app.text(f)
    await app.select([f, 2])
    await page.locator('#style-btn').click()
    const menu = page.locator('#style-menu')
    await expect(menu).toBeVisible()
    await expect(menu.locator('button:focus')).toHaveCount(1)
    // Typing goes nowhere near the document.
    await page.keyboard.type('qq')
    expect(await app.text(f)).toBe(before)
    await page.keyboard.press('ArrowDown')
    await expect(menu.locator('button:focus')).toHaveCount(1)
    await page.keyboard.press('Escape')
    await expect(menu).toBeHidden()
    await page.keyboard.type('z')
    expect(await app.text(f)).toBe(`${before.slice(0, 2)}z${before.slice(2)}`)

    // Enter on an item applies it and the focus returns to the document.
    await page.locator('#style-btn').click()
    await menu.getByRole('menuitemradio', { name: /^Overskrift 2/ }).focus()
    await page.keyboard.press('Enter')
    await expect(menu).toBeHidden()
    await expect(page.locator('#style-name')).toHaveText('Overskrift 2')
    await page.keyboard.type('y')
    expect((await app.text(f)).includes('y')).toBe(true)
  })
})

test.describe('undo and redo of edits that leave the text alone put the selection back', () => {
  const kindOf = (page: App['page'], f: number) =>
    page.evaluate((i) => window.skriv.doc.listKind(i), f)

  test('a list toggle: the caret is where it was after undo and after redo', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const f = await run(app)
    await app.select([f + 1, 5])
    await app.bullets.click()
    await expect.poll(() => kindOf(page, f + 1)).toBe('bullet')
    await page.keyboard.press(`${MOD}+z`)
    expect(await kindOf(page, f + 1)).toBe('none')
    expect(await app.head()).toEqual([f + 1, 5])
    expect(await app.anchor()).toEqual([f + 1, 5])
    await page.keyboard.press(`${MOD}+Shift+z`)
    expect(await kindOf(page, f + 1)).toBe('bullet')
    expect(await app.head()).toEqual([f + 1, 5])
  })

  test('Tab in a list, then undo and redo', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app)
    await app.select([f + 2, 0], [f, 0])
    await app.bullets.click()
    await app.select([f + 1, 6])
    await page.keyboard.press('Tab')
    expect(await level(app, f + 1)).toBe(1)
    await page.keyboard.press(`${MOD}+z`)
    expect(await level(app, f + 1)).toBe(0)
    expect(await app.head()).toEqual([f + 1, 6])
    await page.keyboard.press(`${MOD}+Shift+z`)
    expect(await level(app, f + 1)).toBe(1)
    expect(await app.head()).toEqual([f + 1, 6])
  })

  test('Backspace taking the bullet off, then undo', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app)
    await app.select([f + 1, 0])
    await app.bullets.click()
    await app.select([f + 1, 0])
    await page.keyboard.press('Backspace')
    expect(await kindOf(page, f + 1)).toBe('none')
    await page.keyboard.press(`${MOD}+z`)
    expect(await kindOf(page, f + 1)).toBe('bullet')
    expect(await app.head()).toEqual([f + 1, 0])
    await page.keyboard.press(`${MOD}+Shift+z`)
    expect(await kindOf(page, f + 1)).toBe('none')
    expect(await app.head()).toEqual([f + 1, 0])
    expect(await app.anchor()).toEqual([f + 1, 0])
  })

  test('Tab right after typing is its own undo step, and undo puts the caret back', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const f = await run(app)
    await app.select([f + 2, 0], [f, 0])
    await app.bullets.click()
    const text = await page.evaluate((i) => window.skriv.doc.text(i), f + 1)
    await app.select([f + 1, 3])
    await page.keyboard.type('foo')
    await page.keyboard.press('Tab')
    expect(await level(app, f + 1)).toBe(1)
    await page.keyboard.press(`${MOD}+z`)
    expect(await level(app, f + 1)).toBe(0)
    expect(await app.head()).toEqual([f + 1, 6])
    await page.keyboard.press(`${MOD}+z`)
    expect(await app.head()).toEqual([f + 1, 3])
    expect(await page.evaluate((i) => window.skriv.doc.text(i), f + 1)).toBe(text)
    expect(await level(app, f + 1)).toBe(0)
  })

  test('bold on a range: undo and redo select the same range', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app)
    await app.select([f + 1, 7], [f, 2])
    await page.keyboard.press(`${MOD}+b`)
    await page.keyboard.press(`${MOD}+z`)
    expect(await app.anchor()).toEqual([f, 2])
    expect(await app.head()).toEqual([f + 1, 7])
    await page.keyboard.press(`${MOD}+Shift+z`)
    expect(await app.anchor()).toEqual([f, 2])
    expect(await app.head()).toEqual([f + 1, 7])
  })

  test('typing and Enter: undo leaves the caret where the core puts it', async ({ app, page }) => {
    await app.open(LETTER)
    const f = await run(app)
    const before = await app.text(f)
    await app.select([f, 3])
    await page.keyboard.type('xy')
    await page.keyboard.press('Enter')
    await page.keyboard.press(`${MOD}+z`)
    expect(await app.text(f)).toBe(`${before.slice(0, 3)}xy${before.slice(3)}`)
    expect(await app.head()).toEqual([f, 5])
    await page.keyboard.press(`${MOD}+z`)
    expect(await app.text(f)).toBe(before)
    expect(await app.head()).toEqual([f, 3])
  })
})

test.describe("a Word document's own body style starts a list too", () => {
  test('a custom body style does, a title and a caption do not', async ({ app, page }) => {
    await app.start()
    await page.setInputFiles('#file', {
      name: 'stil.docx',
      mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
      buffer: readFileSync(STYLES_DOCX),
    })
    await app.ready()
    const styles = await page.evaluate(() =>
      (window.skriv.doc as unknown as { styles(): { name: string; display: string }[] }).styles(),
    )
    const custom = styles.find((s) => s.name.startsWith('Brdtekstkommune'))
    expect(custom).toBeTruthy()
    const f = await run(app, 1)
    const typeIn = async (display: string) => {
      await app.select([f, 0])
      await app.command('Typografi', display)
      await page.keyboard.type('- ')
    }
    await typeIn(custom?.display ?? '')
    await expect.poll(() => page.evaluate((i) => window.skriv.doc.listKind(i), f)).toBe('bullet')
    await page.keyboard.press(`${MOD}+z`)
    await page.keyboard.press(`${MOD}+z`)
    for (const display of ['Billedtekst', 'Overskrift 1', 'Indeks']) {
      await typeIn(display)
      expect(await page.evaluate((i) => window.skriv.doc.listKind(i), f)).toBe('none')
      await page.keyboard.press('Backspace')
      await page.keyboard.press('Backspace')
    }
  })
})
