// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Find and replace: the bar, the count, next and previous, the highlights
// in the paper layer, the options, Danish letters, results that follow
// edits, replacing one and all (one undo step), and how fast it is.

// biome-ignore-all lint/suspicious/noTemplateCurlyInString: replacement syntax

import type { Page } from '@playwright/test'
import { type App, expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
/** In the letter: the signature, a plain paragraph near the end. */
const SIGN = 15

const field = (page: Page) => page.locator('#find-q')
const count = (page: Page) => page.locator('#find-count')

/** Type `text` at the end of the signature (the letter does not have any of the words used below). */
async function typeAfterSign(app: App, text: string): Promise<void> {
  await app.caretAtEnd(SIGN)
  await app.page.keyboard.type(text)
  await expect.poll(() => app.text(SIGN)).toContain(text.trim())
}

/** Open the bar with Ctrl+F and search for `q`. */
async function find(app: App, q: string): Promise<void> {
  const { page } = app
  await page.keyboard.press(`${MOD}+f`)
  await expect(page.locator('#find')).toBeVisible()
  await field(page).fill(q)
}

/** How many times `q` is in the document the simple way (to compare the bar's count to). */
async function occurrences(app: App, q: string): Promise<number> {
  const texts = await app.texts()
  const lower = q.toLowerCase()
  let n = 0
  for (const t of texts) {
    const s = t.toLowerCase()
    for (let i = s.indexOf(lower); i >= 0; i = s.indexOf(lower, i + lower.length)) n++
  }
  return n
}

test.describe('find', () => {
  test('Ctrl+F opens a bar with the field focused, and typing finds and counts', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await expect(page.locator('#find')).toBeHidden()
    await page.keyboard.press(`${MOD}+f`)
    await expect(page.locator('#find')).toBeVisible()
    await expect(field(page)).toBeFocused()
    const n = await occurrences(app, 'kommune')
    expect(n).toBeGreaterThan(2)
    await page.keyboard.type('kommune')
    await expect(count(page)).toHaveText(`1 af ${n}`)
    // The first match is selected in the document, and the field keeps focus.
    // (The search waits for typing to pause, and "kommun" already counts the
    // same: wait for the search of the whole word.)
    await expect
      .poll(async () => {
        const [a, h] = [await app.anchor(), await app.head()]
        return [h[0] - a[0], h[1] - a[1]]
      })
      .toEqual([0, 'kommune'.length])
    await expect(field(page)).toBeFocused()
    await expect(page.locator('#announce')).toHaveText(`1 af ${n}`)
    // Nothing found.
    await field(page).fill('zzzqqq')
    await expect(count(page)).toHaveText('Ingen resultater')
    await expect(page.locator('#doc .find-hit')).toHaveCount(0)
  })

  test('Enter and Shift+Enter, F3 and Ctrl+G go on and back, and wrap round', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await find(app, 'kommune')
    const n = await occurrences(app, 'kommune')
    await expect(count(page)).toHaveText(`1 af ${n}`)
    await page.keyboard.press('Enter')
    await expect(count(page)).toHaveText(`2 af ${n}`)
    await page.keyboard.press('Shift+Enter')
    await page.keyboard.press('Shift+Enter')
    await expect(count(page)).toHaveText(`${n} af ${n}`)
    await page.keyboard.press('Enter')
    await expect(count(page)).toHaveText(`1 af ${n}`)
    await page.keyboard.press('F3')
    await expect(count(page)).toHaveText(`2 af ${n}`)
    await page.keyboard.press(`${MOD}+g`)
    await expect(count(page)).toHaveText(`3 af ${n}`)
    await page.keyboard.press('Shift+F3')
    await expect(count(page)).toHaveText(`2 af ${n}`)
    await page.keyboard.press(`${MOD}+Shift+g`)
    await expect(count(page)).toHaveText(`1 af ${n}`)
    await page.locator('#find-next').click()
    await expect(count(page)).toHaveText(`2 af ${n}`)
    await page.locator('#find-prev').click()
    await expect(count(page)).toHaveText(`1 af ${n}`)
    await expect(field(page)).toBeFocused()
  })

  test('every match is highlighted in the overlay, the current one stronger', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await find(app, 'kommune')
    const hits = page.locator('#doc .overlay .finds .find-hit')
    await expect(hits.first()).toBeVisible()
    expect(await hits.count()).toBeGreaterThan(1)
    await expect(page.locator('#doc .find-hit.cur')).toHaveCount(1)
    // In the paper layer, hidden from assistive technology, not in the text.
    expect(await page.locator('#doc .overlay').getAttribute('aria-hidden')).toBe('true')
    expect(await page.locator('#doc .flow .find-hit').count()).toBe(0)
    // The current one moves.
    const before = await page.locator('#doc .find-hit.cur').boundingBox()
    await page.keyboard.press('Enter')
    await expect(page.locator('#doc .find-hit.cur')).toHaveCount(1)
    const after = await page.locator('#doc .find-hit.cur').boundingBox()
    expect(after && before && (after.x !== before.x || after.y !== before.y)).toBe(true)
    // Closing takes them away.
    await page.keyboard.press('Escape')
    await expect(page.locator('#doc .find-hit')).toHaveCount(0)
  })

  test('the current match is scrolled into view', async ({ app, page }) => {
    await app.open(LETTER)
    await find(app, 'Byggesagsafdelingen')
    await page.keyboard.press('Shift+Enter')
    const hit = page.locator('#doc .find-hit.cur')
    await expect(hit).toBeVisible()
    await expect(hit).toBeInViewport()
  })

  test('case and whole words, as options', async ({ app, page }) => {
    await app.open(LETTER)
    await typeAfterSign(app, ' Tjosan tjosan TJOSAN tjosans')
    await find(app, 'tjosan')
    await expect(count(page)).toContainText('af 4')
    await page.getByLabel('Forskel på store og små bogstaver').check()
    await expect(count(page)).toContainText('af 2')
    await page.getByLabel('Hele ord').check()
    await expect(count(page)).toHaveText('1 af 1')
    await page.getByLabel('Forskel på store og små bogstaver').uncheck()
    await expect(count(page)).toContainText('af 3')
    await page.getByLabel('Hele ord').uncheck()
    await expect(count(page)).toContainText('af 4')
  })

  test('Danish letters: æøå fold with ÆØÅ, whole words know them, accents compose', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await typeAfterSign(app, ' Ærø ærø ÆRØ qsøn qsønnen Ålborg ålborg xa\u030ay')
    await find(app, 'ærø')
    await expect(count(page)).toHaveText('1 af 3')
    await field(page).fill('ÅLBORG')
    await expect(count(page)).toHaveText('1 af 2')
    await page.getByLabel('Forskel på store og små bogstaver').check()
    await field(page).fill('ålborg')
    await expect(count(page)).toHaveText('1 af 1')
    await page.getByLabel('Forskel på store og små bogstaver').uncheck()
    // "ø" alone is no whole word in "søn": a letter on each side.
    await page.getByLabel('Hele ord').check()
    await field(page).fill('ø')
    await expect(count(page)).toHaveText('Ingen resultater')
    await field(page).fill('qsøn')
    await expect(count(page)).toHaveText('1 af 1')
    await page.getByLabel('Hele ord').uncheck()
    await field(page).fill('qsøn')
    await expect(count(page)).toHaveText('1 af 2')
    // A decomposed å in the text, a composed one in the field.
    await field(page).fill('xåy')
    await expect(count(page)).toHaveText('1 af 1')
  })

  test('typing in the document updates the count and the highlights', async ({ app, page }) => {
    await app.open(LETTER)
    await find(app, 'kommune')
    const n = await occurrences(app, 'kommune')
    await expect(count(page)).toHaveText(`1 af ${n}`)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' kommune kommune')
    await expect(count(page)).toHaveText(`${n + 2} resultater`)
    // And deleting brings it back.
    for (let i = 0; i < ' kommune kommune'.length; i++) await page.keyboard.press('Backspace')
    await expect(count(page)).toHaveText(`${n} resultater`)
  })

  test('Escape closes the bar, focus goes back to the document with the match selected', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await find(app, 'kommune')
    await page.keyboard.press('Enter')
    const a = await app.anchor()
    const h = await app.head()
    await page.keyboard.press('Escape')
    await expect(page.locator('#find')).toBeHidden()
    const inDoc = await page.evaluate(() => {
      const f = document.activeElement
      return !!f && !document.getElementById('find')?.contains(f) && f !== document.body
    })
    expect(inDoc).toBe(true)
    expect(await app.anchor()).toEqual(a)
    expect(await app.head()).toEqual(h)
    expect(h[1] - a[1]).toBe('kommune'.length)
    // Typing now replaces the match, as it would any selection.
    await page.keyboard.type('X')
    expect(await app.text(a[0])).toContain('X')
  })

  test('a selection becomes the search text', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await app.findPara(40)
    await app.select([flat, 6], [flat, 0])
    const word = (await app.text(flat)).slice(0, 6)
    await page.keyboard.press(`${MOD}+f`)
    await expect(field(page)).toHaveValue(word)
  })
})

test.describe('replace', () => {
  test('Ctrl+H opens the replace row; "Erstat" replaces the current match and goes on', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await typeAfterSign(app, ' zork zork')
    await page.keyboard.press(`${MOD}+h`)
    await expect(page.locator('#find-replace-row')).toBeVisible()
    await expect(field(page)).toBeFocused()
    await field(page).fill('zork')
    await expect(count(page)).toHaveText('1 af 2')
    await page.locator('#find-r').fill('blå')
    await page.getByRole('button', { name: 'Erstat', exact: true }).click()
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen blå zork')
    // On to the next match, selected.
    await expect(count(page)).toHaveText('1 af 1')
    await page.getByRole('button', { name: 'Erstat', exact: true }).click()
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen blå blå')
    await expect(count(page)).toHaveText('Ingen resultater')
    await expect(page.locator('#doc .find-hit')).toHaveCount(0)
  })

  test('a replaced bold word stays bold', async ({ app, page }) => {
    await app.open(LETTER)
    await typeAfterSign(app, ' zork')
    const n = [...(await app.text(SIGN))].length
    await app.select([SIGN, n], [SIGN, n - 4])
    await page.keyboard.press(`${MOD}+b`)
    expect((await app.charState([SIGN, n - 4], [SIGN, n])).bold).toBe(true)
    await page.keyboard.press(`${MOD}+h`)
    await field(page).fill('zork')
    await page.locator('#find-r').fill('longer')
    await page.locator('#find-r').press('Enter')
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen longer')
    const m = [...(await app.text(SIGN))].length
    expect((await app.charState([SIGN, m - 6], [SIGN, m])).bold).toBe(true)
    expect((await app.charState([SIGN, 0], [SIGN, 5])).bold).toBe(false)
  })

  test('"Erstat alle" is one undo step, announced', async ({ app, page }) => {
    await app.open(LETTER)
    await typeAfterSign(app, ' zork zork zork')
    await page.keyboard.press(`${MOD}+h`)
    await field(page).fill('zork')
    await page.locator('#find-r').fill('ÆØÅ')
    await page.getByRole('button', { name: 'Erstat alle' }).click()
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen ÆØÅ ÆØÅ ÆØÅ')
    await expect(page.locator('#st-note')).toHaveText('3 erstatninger')
    await expect(page.locator('#announce')).toHaveText('3 erstatninger')
    await expect(count(page)).toHaveText('Ingen resultater')
    await page.keyboard.press('Escape')
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen zork zork zork')
    await page.keyboard.press(`${MOD}+Shift+z`)
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen ÆØÅ ÆØÅ ÆØÅ')
  })

  test('"Erstat alle" in the whole letter, with an empty replacement, deletes', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const n = await occurrences(app, 'kommune')
    expect(n).toBeGreaterThan(2)
    await page.keyboard.press(`${MOD}+h`)
    await field(page).fill('kommune')
    await page.getByRole('button', { name: 'Erstat alle' }).click()
    await expect(page.locator('#st-note')).toHaveText(`${n} erstatninger`)
    expect(await occurrences(app, 'kommune')).toBe(0)
    await page.keyboard.press('Escape')
    await page.keyboard.press(`${MOD}+z`)
    expect(await occurrences(app, 'kommune')).toBe(n)
  })

  test('the replaced text is searched again: the count follows', async ({ app, page }) => {
    await app.open(LETTER)
    await typeAfterSign(app, ' zork')
    await page.keyboard.press(`${MOD}+h`)
    await field(page).fill('zork')
    await page.locator('#find-r').fill('zork zork')
    await page.getByRole('button', { name: 'Erstat alle' }).click()
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen zork zork')
    await expect(count(page)).toContainText('2')
  })
})

test.describe('regular expressions', () => {
  test('"Regulære udtryk" finds with a pattern and "Erstat alle" puts groups in, in one undo step', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await typeAfterSign(app, ' sag 2024/117 og sag 2025/3')
    await page.keyboard.press(`${MOD}+h`)
    await page.locator('#find-regex').check()
    await field(page).fill('(\\d{4})/(\\d+)')
    await expect(count(page)).toHaveText('1 af 2')
    await page.locator('#find-r').fill('$2-$1 ($$)')
    await expect(page.locator('#find-r')).not.toHaveAttribute('aria-invalid', 'true')
    await page.getByRole('button', { name: 'Erstat alle' }).click()
    await expect
      .poll(() => app.text(SIGN))
      .toBe('Byggesagsafdelingen sag 117-2024 ($) og sag 3-2025 ($)')
    await expect(page.locator('#st-note')).toHaveText('2 erstatninger')
    await page.keyboard.press('Escape')
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen sag 2024/117 og sag 2025/3')
  })

  test('named groups, "Erstat" one at a time, and a reference the pattern lacks is marked', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await typeAfterSign(app, ' sag 2024/117 og sag 2025/3')
    await page.keyboard.press(`${MOD}+h`)
    await page.locator('#find-regex').check()
    await field(page).fill('(?<år>\\d{4})/(?<nr>\\d+)')
    await expect(count(page)).toHaveText('1 af 2')
    await page.locator('#find-r').fill('${nr}/${x}')
    const r = page.locator('#find-r')
    await expect(r).toHaveAttribute('aria-invalid', 'true')
    await expect(page.locator('#find-r-error')).toContainText('gruppen «x»')
    const id = await r.getAttribute('aria-describedby')
    expect(id).toBe('find-r-error')
    await r.fill('${nr}/${år}')
    await expect(r).not.toHaveAttribute('aria-invalid', 'true')
    await page.getByRole('button', { name: 'Erstat', exact: true }).click()
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen sag 117/2024 og sag 2025/3')
    await expect(count(page)).toHaveText('1 af 1')
  })

  test('an invalid pattern marks the field, says why in Danish, and nothing crashes', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await page.keyboard.press(`${MOD}+f`)
    await page.locator('#find-regex').check()
    for (const bad of ['(', '[a', '*x', 'a\\', '(a+)+$']) {
      await field(page).fill(bad)
      await expect(field(page)).toHaveAttribute('aria-invalid', 'true')
      const err = page.locator('#find-q-error')
      await expect(err).toBeVisible()
      await expect(err).toContainText(
        bad === '(a+)+$' ? 'gentager en gentagelse' : 'Ugyldigt regulært udtryk',
      )
      expect(await field(page).getAttribute('aria-describedby')).toBe('find-q-error')
      await expect(count(page)).toHaveText('')
    }
    await expect(page.locator('#doc .find-hit')).toHaveCount(0)
    // A good pattern clears it, and so does leaving the option.
    await field(page).fill('kommun[a-z]*')
    await expect(field(page)).not.toHaveAttribute('aria-invalid', 'true')
    await expect(page.locator('#find-q-error')).toBeHidden()
    await expect(count(page)).toContainText('af')
    await field(page).fill('(')
    await expect(field(page)).toHaveAttribute('aria-invalid', 'true')
    await page.locator('#find-regex').uncheck()
    await expect(field(page)).not.toHaveAttribute('aria-invalid', 'true')
    await expect(count(page)).toHaveText('Ingen resultater')
    // The page still works.
    await page.keyboard.press('Escape')
    await expect(page.locator('#find')).toBeHidden()
  })

  test('case and whole words combine with a pattern, with æøå', async ({ app, page }) => {
    await app.open(LETTER)
    await typeAfterSign(app, ' Ærø ærøsk ÆRØ')
    await page.keyboard.press(`${MOD}+f`)
    await page.locator('#find-regex').check()
    await field(page).fill('ærø\\p{L}*')
    await expect(count(page)).toHaveText('1 af 3')
    await page.locator('#find-case').check()
    await expect(count(page)).toHaveText('1 af 1')
    await page.locator('#find-case').uncheck()
    await page.locator('#find-word').check()
    await field(page).fill('ærø')
    // Two whole words (Ærø, ÆRØ; not ærøsk): the search goes on from the last match.
    await expect(count(page)).toHaveText(/ af 2$/)
  })
})

test.describe('notes', () => {
  test('a footnote match is found, highlighted in the note area, and replaced with the rest as one undo step', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const note = await app.paraCount()
    expect(await app.text(note)).toBe('Jf. byggelovens § 16.')
    await typeAfterSign(app, ' Jf. her')
    await page.keyboard.press(`${MOD}+h`)
    await field(page).fill('jf.')
    await expect(count(page)).toHaveText('1 af 2')
    // The count says nothing about notes: they are text. The first match is
    // where the footnote's citation is, the second in the signature.
    const heads = []
    heads.push((await app.head())[0])
    await page.keyboard.press('Enter')
    await expect(count(page)).toHaveText('2 af 2')
    heads.push((await app.head())[0])
    expect(heads).toEqual([note, SIGN])
    // Highlights: the footnote's is drawn in the note area, below the body text of its page.
    await expect(page.locator('#doc .find-hit')).not.toHaveCount(0)
    await page.locator('#find-r').fill('Se')
    await page.getByRole('button', { name: 'Erstat alle' }).click()
    await expect(page.locator('#st-note')).toContainText('2 erstatninger')
    await expect.poll(() => app.text(note)).toBe('Se byggelovens § 16.')
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen Se her')
    await page.keyboard.press('Escape')
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => app.text(note)).toBe('Jf. byggelovens § 16.')
    await expect.poll(() => app.text(SIGN)).toBe('Byggesagsafdelingen Jf. her')
  })

  test('next and previous read a footnote right after the paragraph that cites it', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const note = await app.paraCount()
    const cite = await page.evaluate(() => window.skriv.doc.noteParas[0]?.note[0] ?? -1)
    expect(cite).toBeGreaterThanOrEqual(0)
    expect(cite).toBeLessThan(SIGN)
    await typeAfterSign(app, ' zork')
    await app.caretAtEnd(note)
    await page.keyboard.type(' zork')
    await expect.poll(() => app.text(note)).toContain('zork')
    // The caret goes to the start, so the first match is the first in reading order.
    await app.select([0, 0])
    await page.keyboard.press(`${MOD}+f`)
    await field(page).fill('zork')
    await expect(count(page)).toHaveText('1 af 2')
    // The citing paragraph is before the signature: its footnote comes first.
    expect((await app.head())[0]).toBe(note)
    await page.keyboard.press('Enter')
    await expect(count(page)).toHaveText('2 af 2')
    expect((await app.head())[0]).toBe(SIGN)
    await page.keyboard.press('Shift+Enter')
    expect((await app.head())[0]).toBe(note)
    await page.keyboard.press('Enter')
    await page.keyboard.press('Enter')
    await expect(count(page)).toHaveText('1 af 2')
  })

  test('"Erstat" in a footnote replaces and goes on', async ({ app, page }) => {
    await app.open(LETTER)
    const note = await app.paraCount()
    await page.keyboard.press(`${MOD}+h`)
    await field(page).fill('byggelovens')
    await expect(count(page)).toHaveText('1 af 1')
    await page.locator('#find-r').fill('planloven')
    await page.getByRole('button', { name: 'Erstat', exact: true }).click()
    await expect.poll(() => app.text(note)).toBe('Jf. planloven § 16.')
  })
})

test.describe('headers and footers', () => {
  const SAMPLE = 'letterhead-letter-first-page.odt'

  /** A word of a running header or footer, and what the bar should count for it. */
  async function furnitureWord(
    page: Page,
  ): Promise<{ word: string; kind: 'sidehoved' | 'sidefod'; pages: number; expected: number }> {
    return page.evaluate(() => {
      type Furn = { furnitureTexts(): [number, string, string][] }
      const paras = (window.skriv.doc as unknown as Furn).furnitureTexts()
      const mask = (t: string) => t.replace(/\d+/g, '#')
      for (const [, id, text] of paras) {
        for (const word of text.match(/\p{L}{4,}/gu) ?? []) {
          // Every paragraph that has the word is this same one (digits aside).
          const all = paras.filter((p) => p[2].includes(word))
          if (new Set(all.map((p) => `${p[1]}|${mask(p[2])}`)).size !== 1) continue
          if (all.length < 2) continue
          if (all.some((p) => p[2].split(word).length !== text.split(word).length)) continue
          return {
            word,
            kind: id.startsWith('hf:h') ? ('sidehoved' as const) : ('sidefod' as const),
            pages: new Set(all.map((p) => p[0])).size,
            expected: text.split(word).length - 1,
          }
        }
      }
      throw new Error('no word that only a repeated header or footer paragraph has')
    })
  }

  test('a match in a repeated header or footer is counted once and drawn on every page that shows it', async ({
    app,
    page,
  }) => {
    await app.open(SAMPLE)
    const f = await furnitureWord(page)
    expect(f.pages).toBeGreaterThan(1)
    await page.keyboard.press(`${MOD}+h`)
    await field(page).fill(f.word)
    // Counted once, however many pages show it: "…i sidehoved" or "…i sidefod".
    await expect(count(page)).toContainText(`${f.expected} i ${f.kind}`)
    await expect(count(page)).toContainText('i teksten')
    await expect(count(page)).not.toContainText(`${f.expected * f.pages} i ${f.kind}`)
    // Drawn where the header or footer is, on the pages on screen.
    await expect(page.locator('#doc .find-hit.hf').first()).toBeVisible()
    expect(await page.locator('#doc .find-hit.hf').count()).toBeGreaterThanOrEqual(f.expected)
    // They are replaced like the text: one step, on every page, and no note says otherwise.
    await expect(page.locator('#find-hf-note')).toHaveCount(0)
    await page.locator('#find-r').fill('xyz')
    const furniture = () =>
      page.evaluate(() =>
        (window.skriv.doc as unknown as { furnitureTexts(): [number, string, string][] })
          .furnitureTexts()
          .map((p) => p[2])
          .join('\n'),
      )
    const before = await furniture()
    expect(before).toContain(f.word)
    await page.getByRole('button', { name: 'Erstat alle' }).click()
    await expect(page.locator('#st-note')).toContainText('erstatning')
    await expect(page.locator('#st-note')).not.toContainText('erstattes ikke')
    await expect.poll(furniture).not.toContain(f.word)
    expect(await furniture()).toContain('xyz')
    // The count follows: nothing left for the word.
    await field(page).fill(f.word)
    await expect(count(page)).toHaveText('Ingen resultater')
    // One undo step puts it all back, on every page.
    await app.undo.click()
    await expect.poll(furniture).toBe(before)
  })

  test('"Erstat alle" counts the text and the header together', async ({ app, page }) => {
    await app.open(SAMPLE)
    const f = await furnitureWord(page)
    // Every paragraph the core edits: the text's, the notes' and the master pages'.
    const every = await page.evaluate(() =>
      (window.skriv.doc as unknown as { allTexts(): string[] }).allTexts(),
    )
    await page.keyboard.press(`${MOD}+h`)
    await field(page).fill(f.word)
    await page.locator('#find-r').fill('xyz')
    await page.getByRole('button', { name: 'Erstat alle' }).click()
    const n = every.reduce((sum, t) => sum + t.split(f.word).length - 1, 0)
    // Each occurrence in a master page's paragraph is one replacement, however many pages draw it.
    expect(n).toBeGreaterThanOrEqual(f.expected)
    await expect(page.locator('#st-note')).toHaveText(
      `${n} ${n === 1 ? 'erstatning' : 'erstatninger'}`,
    )
  })

  test('no header match, no note: the count is the plain one', async ({ app, page }) => {
    await app.open(SAMPLE)
    await page.keyboard.press(`${MOD}+h`)
    await field(page).fill('zzzqqq')
    await expect(count(page)).toHaveText('Ingen resultater')
  })
})

// Timed: runs after the rest of the suite, alone (`@timing` in playwright.config.ts).
test.describe('speed', { tag: '@timing' }, () => {
  test('search as you type and replace all on the 100-page letter', async ({ app, page }) => {
    test.setTimeout(120_000)
    await app.open('large/letter-100.odt')
    const sample = await app.texts()
    // A word with plenty of matches.
    const counts = new Map<string, number>()
    for (const t of sample)
      for (const w of t.split(/[^\p{L}]+/u))
        if (w.length >= 3) counts.set(w, (counts.get(w) ?? 0) + 1)
    const best = [...counts].filter(([, c]) => c >= 500).sort((a, b) => a[1] - b[1])[0]
    expect(best, 'a word that comes 500 times or more').toBeTruthy()
    const [word, total] = best as [string, number]
    await page.keyboard.press(`${MOD}+h`)
    // Typing it letter by letter: each search is timed by the app.
    await field(page).pressSequentially(word, { delay: 30 })
    await expect(count(page)).toContainText('af ')
    const s = await page.evaluate(() => window.skriv.find.stats)
    // A fresh search of the whole document, timed in the page.
    const ms = await page.evaluate(async () => {
      const q = document.getElementById('find-q') as HTMLInputElement
      const runs: number[] = []
      for (let i = 0; i < 20; i++) {
        const prev = window.skriv.find.stats.searches
        q.dispatchEvent(new Event('input', { bubbles: true }))
        while (window.skriv.find.stats.searches === prev)
          await new Promise((r) => requestAnimationFrame(r))
        runs.push(window.skriv.find.stats.searchMs)
      }
      runs.sort((a, b) => a - b)
      return { median: runs[10] as number, max: runs[19] as number }
    })
    console.log(
      `find on letter-100 (${s.texts} paragraphs, "${word}": ${total} matches): median ${ms.median.toFixed(1)} ms, worst ${ms.max.toFixed(1)} ms (texts + search)`,
    )
    expect(ms.median).toBeLessThan(20)
    // Exactly 500 replacements (the core call and the view update), three
    // times (the first is the cold one), each undone.
    const runs = await page.evaluate(() => {
      const w = window as unknown as {
        skriv: {
          find: { matches: { flat: number; a: number; b: number }[] }
          editing: {
            lastCoreMs: number
            replaceAll(r: [number, number, number][], t: string, n: number): { replaced: number }
            undo(): void
          }
        }
      }
      const ranges = w.skriv.find.matches
        .slice(0, 500)
        .map((m): [number, number, number] => [m.flat, m.a, m.b])
      const out: { ms: number; core: number; replaced: number }[] = []
      for (const text of ['ÆØÅ', 'blåbærgrød', 'x']) {
        const t0 = performance.now()
        const r = w.skriv.editing.replaceAll(ranges, text, performance.now())
        const ms = performance.now() - t0
        out.push({ ms, core: w.skriv.editing.lastCoreMs, replaced: r?.replaced ?? 0 })
        w.skriv.editing.undo()
      }
      return out
    })
    console.log(
      `replace 500 in letter-100 (core call, whole edit with view update): ${runs
        .map((r) => `${r.core.toFixed(0)}, ${r.ms.toFixed(0)} ms`)
        .join(' | ')}`,
    )
    for (const r of runs) expect(r.replaced).toBe(500)
    // The aim is 100 ms (docs/phase1/m9-find.md has the numbers on an idle machine); the test
    // only catches a regression, with room for a busier machine than that.
    expect(Math.min(...runs.map((r) => r.ms))).toBeLessThan(160)
    // Replace all of them, from the button.
    await page.locator('#find-r').fill('ÆØÅ')
    const before = await app.texts()
    const t = await page.evaluate(() => {
      const t0 = performance.now()
      document.getElementById('find-replace-all')?.click()
      return performance.now() - t0
    })
    await expect(page.locator('#st-note')).toContainText('erstatninger')
    const st = await page.evaluate(() => window.skriv.find.stats)
    console.log(
      `replace all of ${total} in letter-100: ${t.toFixed(0)} ms for the click; edit ${st.replaceMs.toFixed(0)} ms (core call ${st.replaceCoreMs.toFixed(0)} ms, view ${(st.replaceMs - st.replaceCoreMs).toFixed(0)} ms)`,
    )
    const after = await app.texts()
    expect(after.length).toBe(before.length)
    expect(after.join('\n')).toContain('ÆØÅ')
    expect(t).toBeLessThan(200)
    // One undo puts them all back.
    await page.keyboard.press('Escape')
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(async () => (await app.texts()).join('\n')).toBe(before.join('\n'))
  })
})
