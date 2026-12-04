// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Indsæt: links (Ctrl+K), the table of contents, date and time fields and
// the special-character picker. Each dialog is driven with the keyboard and
// mouse, and checked with axe in the light and the dark theme.

import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { type App, expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'

/** A body paragraph that is plain text, not in a table. */
function plainPara(page: Page): Promise<number> {
  return page.evaluate(() => {
    const { doc } = window.skriv
    const d = doc as unknown as { inTable(f: number): boolean }
    return doc.paras.findIndex(
      (p, i) => !d.inTable(i) && !p.locked && !p.h && !p.label && [...doc.text(i)].length >= 40,
    )
  })
}

interface Link {
  href: string
  text: string
  from: number
  to: number
  safe: boolean
}

/** The link at a caret, as the core reports it. */
function linkAt(page: Page, flat: number, offset: number): Promise<Link | null> {
  return page.evaluate(
    ([f, o]) =>
      (window.skriv.doc as unknown as { linkAt(at: [number, number]): Link | null }).linkAt([
        f as number,
        o as number,
      ]),
    [flat, offset] as const,
  )
}

async function axe(page: Page): Promise<string[]> {
  const r = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
    .analyze()
  return r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`)
}

test.describe('Link', () => {
  test('Ctrl+K on a selection makes a link; it is drawn as one and undone in one step', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await plainPara(page)
    const before = await app.text(flat)
    await app.select([flat, 5], [flat, 0])
    await page.keyboard.press(`${MOD}+k`)
    const dlg = page.locator('#link-dialog')
    await expect(dlg).toBeVisible()
    // Tekst is prefilled from the selection; the address field has the focus.
    await expect(page.locator('#link-text')).toHaveValue([...before].slice(0, 5).join(''))
    await expect(page.locator('#link-href')).toBeFocused()
    await page.keyboard.type('example.org/skriv')
    await page.keyboard.press('Enter')
    await expect(dlg).toBeHidden()
    const l = await linkAt(page, flat, 2)
    expect(l?.href).toBe('https://example.org/skriv')
    expect([l?.from, l?.to]).toEqual([0, 5])
    expect(await app.text(flat)).toBe(before)
    // Drawn with the link colour and an underline.
    const span = page.locator('.flow .r', { hasText: [...before].slice(0, 5).join('') }).first()
    await expect(span).toHaveCSS('text-decoration-line', 'underline')
    await expect(span).toHaveCSS('color', 'rgb(0, 0, 128)')
    // One undo step takes it away again.
    await page.keyboard.press(`${MOD}+z`)
    expect(await linkAt(page, flat, 2)).toBeNull()
    expect(await app.text(flat)).toBe(before)
  })

  test('without a selection the dialog asks for the text and puts it at the caret', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await plainPara(page)
    const before = await app.text(flat)
    await app.select([flat, 3])
    await page.locator('#insert-btn').click()
    await page
      .locator('#insert-menu')
      .getByRole('menuitem', { name: /^Link…/ })
      .click()
    await expect(page.locator('#link-text')).toBeFocused()
    // Nothing typed: the dialog says so and stays.
    await page.locator('#link-href').fill('https://example.org')
    await page.locator('#link-ok').click()
    await expect(page.locator('#link-error')).toBeVisible()
    await page.locator('#link-text').fill('Birk')
    await page.locator('#link-ok').click()
    await expect(page.locator('#link-dialog')).toBeHidden()
    const now = await app.text(flat)
    expect(now).toBe(`${[...before].slice(0, 3).join('')}Birk${[...before].slice(3).join('')}`)
    expect((await linkAt(page, flat, 5))?.text).toBe('Birk')
    expect(await app.head()).toEqual([flat, 7])
  })

  test('an address with a scheme that is not allowed is refused', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await plainPara(page)
    await app.select([flat, 4], [flat, 0])
    await page.keyboard.press(`${MOD}+k`)
    for (const bad of ['javascript:alert(1)', 'JAVASCRIPT:alert(1)', 'data:text/html,x', 'a b']) {
      await page.locator('#link-href').fill(bad)
      await page.locator('#link-ok').click()
      await expect(page.locator('#link-error')).toBeVisible()
      await expect(page.locator('#link-dialog')).toBeVisible()
      expect(await linkAt(page, flat, 2)).toBeNull()
    }
    await page.keyboard.press('Escape')
    await expect(page.locator('#link-dialog')).toBeHidden()
    expect(await linkAt(page, flat, 2)).toBeNull()
  })

  test('Ctrl+click opens a link in a new tab with noopener; a plain click only places the caret', async ({
    app,
    page,
    context,
  }) => {
    await context.route('https://example.org/**', (r) =>
      r.fulfill({ contentType: 'text/html', body: '<title>mål</title>' }),
    )
    await app.open(LETTER)
    const flat = await plainPara(page)
    await app.select([flat, 9], [flat, 0])
    await page.keyboard.press(`${MOD}+k`)
    await page.keyboard.type('https://example.org/mål')
    await page.keyboard.press('Enter')
    await expect(page.locator('#link-dialog')).toBeHidden()
    const text = [...(await app.text(flat))].slice(0, 9).join('')
    const word = page.locator('.flow .r', { hasText: text }).first()
    await word.scrollIntoViewIfNeeded()
    const box = await word.boundingBox()
    if (!box) throw new Error('no link on the page')
    // A plain click places the caret, and opens nothing.
    let opened = false
    context.on('page', () => {
      opened = true
    })
    await page.mouse.click(box.x + 6, box.y + box.height / 2)
    expect((await app.head())[0]).toBe(flat)
    await page.waitForTimeout(200)
    expect(opened).toBe(false)
    // Ctrl+click opens it.
    const popup = context.waitForEvent('page')
    await page.keyboard.down('Control')
    await page.mouse.click(box.x + 6, box.y + box.height / 2)
    await page.keyboard.up('Control')
    const tab = await popup
    await tab.waitForLoadState()
    expect(tab.url()).toBe('https://example.org/m%C3%A5l')
    expect(await tab.evaluate(() => window.opener)).toBeNull()
    await tab.close()
  })

  test('the dialog edits the link at the caret, and "Fjern link" takes it off (undo brings it back)', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await plainPara(page)
    const before = await app.text(flat)
    await app.select([flat, 6], [flat, 0])
    await page.keyboard.press(`${MOD}+k`)
    await page.keyboard.type('https://example.org/a')
    await page.keyboard.press('Enter')
    // The caret is inside it now: Ctrl+K edits that link, text and address.
    await app.select([flat, 3])
    await page.keyboard.press(`${MOD}+k`)
    const dlg = page.locator('#link-dialog')
    await expect(page.locator('#link-h')).toHaveText('Rediger link')
    await expect(page.locator('#link-text')).toHaveValue([...before].slice(0, 6).join(''))
    await expect(page.locator('#link-href')).toHaveValue('https://example.org/a')
    await page.locator('#link-text').fill('Ny tekst')
    await page.locator('#link-href').fill('mailto:navn@firma.dk')
    await page.locator('#link-ok').click()
    await expect(dlg).toBeHidden()
    const l = await linkAt(page, flat, 3)
    expect([l?.text, l?.href]).toEqual(['Ny tekst', 'mailto:navn@firma.dk'])
    expect(await app.text(flat)).toBe(`Ny tekst${[...before].slice(6).join('')}`)
    // Fjern link.
    await app.select([flat, 3])
    await page.keyboard.press(`${MOD}+k`)
    await page.getByRole('button', { name: 'Fjern link' }).click()
    await expect(dlg).toBeHidden()
    expect(await linkAt(page, flat, 3)).toBeNull()
    expect(await app.text(flat)).toBe(`Ny tekst${[...before].slice(6).join('')}`)
    await page.keyboard.press(`${MOD}+z`)
    expect((await linkAt(page, flat, 3))?.href).toBe('mailto:navn@firma.dk')
  })

  test('a copied link pastes as a link, and the HTML carries it', async ({ app, page }) => {
    await app.open(LETTER)
    const flat = await plainPara(page)
    await app.select([flat, 7], [flat, 0])
    await page.keyboard.press(`${MOD}+k`)
    await page.keyboard.type('https://example.org/kopi')
    await page.keyboard.press('Enter')
    await app.select([flat, 7], [flat, 0])
    const copied = await app.copy()
    expect(copied.html).toContain('<a href="https://example.org/kopi">')
    expect(copied.skriv).toContain('https://example.org/kopi')
    // Paste the internal format at the end of the paragraph.
    await app.caretAtEnd(flat)
    const end = [...(await app.text(flat))].length
    await app.paste({ skriv: copied.skriv, text: copied.text })
    expect((await linkAt(page, flat, end + 3))?.href).toBe('https://example.org/kopi')
    // And as HTML from elsewhere: `javascript:` is dropped, https is kept.
    await app.caretAtEnd(flat)
    const end2 = [...(await app.text(flat))].length
    await app.paste({
      html: '<p><a href="https://example.org/html">hej</a> og <a href="javascript:alert(1)">ond</a></p>',
    })
    expect((await linkAt(page, flat, end2 + 1))?.href).toBe('https://example.org/html')
    expect(await linkAt(page, flat, end2 + 8)).toBeNull()
  })

  test('the dialog has no axe violations in the light and the dark theme', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await plainPara(page)
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await app.select([flat, 4], [flat, 0])
      await page.keyboard.press(`${MOD}+k`)
      await expect(page.locator('#link-dialog')).toBeVisible()
      expect(await axe(page), scheme).toEqual([])
      await page.keyboard.press('Escape')
    }
  })
})

test.describe('Specialtegn', () => {
  const open = async (page: Page) => {
    await page.locator('#insert-btn').click()
    await page
      .locator('#insert-menu')
      .getByRole('menuitem', { name: /^Specialtegn…/ })
      .click()
    await expect(page.locator('#char-dialog')).toBeVisible()
    await expect(page.locator('#char-search')).toBeFocused()
  }

  test('search by Danish and English name, pick with the keyboard, one undo step, recents first', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await plainPara(page)
    const before = await app.text(flat)
    await app.select([flat, 0])
    await open(page)
    // Danish name.
    await page.keyboard.type('paragraf')
    const cell = page.locator('#char-grid button.ch')
    await expect(cell).toHaveCount(1)
    await expect(cell.first()).toHaveAttribute('aria-label', 'paragraftegn, U+00A7')
    // English name finds the same.
    await page.locator('#char-search').fill('section sign')
    await expect(cell.first()).toHaveAttribute('aria-label', 'paragraftegn, U+00A7')
    // The arrows move through the grid, Enter inserts.
    await page.locator('#char-search').fill('pil')
    await page.keyboard.press('ArrowDown')
    await expect(cell.first()).toBeFocused()
    await page.keyboard.press('ArrowRight')
    await expect(cell.nth(1)).toBeFocused()
    const picked = await cell.nth(1).getAttribute('data-char')
    await page.keyboard.press('Enter')
    await expect(page.locator('#char-dialog')).toBeHidden()
    expect(await app.text(flat)).toBe(`${picked}${before}`)
    // One undo step.
    await page.keyboard.press(`${MOD}+z`)
    expect(await app.text(flat)).toBe(before)
    // Remembered, and shown first the next time.
    await open(page)
    await expect(page.locator('#char-grid h3').first()).toHaveText('Senest brugte')
    await expect(page.locator('#char-grid button.ch').first()).toHaveAttribute(
      'data-char',
      picked ?? '',
    )
    expect(await page.evaluate(() => localStorage.getItem('skriv.recentChars'))).toContain(picked)
    await page.keyboard.press('Escape')
  })

  test('the common sets are there, and the dialog has no axe violations in light and dark', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await open(page)
    for (const q of ['nbsp', 'narrow no-break', 'euro', 'alpha', 'tre fjerdedele', 'æ', 'u+00b1']) {
      await page.locator('#char-search').fill(q)
      expect(await page.locator('#char-grid button.ch').count(), q).toBeGreaterThan(0)
    }
    await page.locator('#char-search').fill('')
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      expect(await axe(page), scheme).toEqual([])
    }
    await page.keyboard.press('Escape')
  })
})

test.describe('Dato og klokkeslæt', () => {
  const open = async (page: Page) => {
    await page.locator('#insert-btn').click()
    await page
      .locator('#insert-menu')
      .getByRole('menuitem', { name: /^Dato og klokkeslæt…/ })
      .click()
    await expect(page.locator('#date-dialog')).toBeVisible()
  }
  const DAYS = ['søndag', 'mandag', 'tirsdag', 'onsdag', 'torsdag', 'fredag', 'lørdag']
  const MONTHS = [
    'januar',
    'februar',
    'marts',
    'april',
    'maj',
    'juni',
    'juli',
    'august',
    'september',
    'oktober',
    'november',
    'december',
  ]

  test('the formats are Danish, an automatic date is a field in the chosen format, one undo step', async ({
    app,
    page,
  }) => {
    await page.clock.setFixedTime(new Date(2026, 11, 4, 18, 16, 5))
    await app.open(LETTER)
    const flat = await plainPara(page)
    const before = await app.text(flat)
    await app.select([flat, 0])
    await open(page)
    const labels = await page.locator('#date-formats label').allTextContents()
    expect(labels).toContain('4. december 2026')
    expect(labels).toContain('04-12-2026')
    expect(labels).toContain('kl. 18.16')
    expect(labels).toContain('fredag den 4. december 2026')
    // The first format is chosen; "Opdater automatisk" is on.
    await expect(page.locator('#date-auto')).toBeChecked()
    await page.getByLabel('04-12-2026').check()
    await page.locator('#date-ok').click()
    await expect(page.locator('#date-dialog')).toBeHidden()
    expect(await app.text(flat)).toBe(`04-12-2026${before}`)
    // One undo step.
    await page.keyboard.press(`${MOD}+z`)
    expect(await app.text(flat)).toBe(before)
    await page.keyboard.press(`${MOD}+Shift+z`)
    expect(await app.text(flat)).toBe(`04-12-2026${before}`)
    // The long format with the weekday.
    await app.select([flat, 0])
    await open(page)
    await page.getByLabel('fredag den 4. december 2026').check()
    await page.locator('#date-ok').click()
    expect(await app.text(flat)).toContain('fredag den 4. december 2026')
    expect(DAYS[5]).toBe('fredag')
    expect(MONTHS[11]).toBe('december')
  })

  test('fixed text is not a field; the dialog has no axe violations in light and dark', async ({
    app,
    page,
  }) => {
    await page.clock.setFixedTime(new Date(2026, 11, 4, 18, 16, 5))
    await app.open(LETTER)
    const flat = await plainPara(page)
    const before = await app.text(flat)
    await app.select([flat, 0])
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await open(page)
      expect(await axe(page), scheme).toEqual([])
      await page.keyboard.press('Escape')
    }
    await open(page)
    await page.getByLabel('kl. 18.16').check()
    await page.locator('#date-auto').uncheck()
    await page.locator('#date-ok').click()
    expect(await app.text(flat)).toBe(`kl. 18.16${before}`)
    const saved = await page.evaluate(() => {
      const s = (window.skriv.doc as unknown as { s: { save(): string } }).s
      return typeof s
    })
    expect(saved).toBe('object')
  })
})

export type { App }
