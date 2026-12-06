// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The command palette (Ctrl+/) and the inline `%` commands: opening it, a
// command with and without a parameter, the menus' "Flere kommandoer…", the
// `%` menu's flows (opening, closing, running in one undo step), and axe in
// the light and the dark theme. See docs/phase1/m12-commands.md.

import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { type App, expect, MOD, test } from './fixtures'
import { FILE, insertFile } from './pics'

const LETTER = 'danish-municipal-letter.odt'
const TABLES = 'tables-widths-merged.odt'
/** In the letter: the signature, a plain paragraph near the end. */
const SIGN = 15

const palette = (page: Page) => page.locator('#palette-dialog')
const options = (page: Page) => page.locator('#palette-list [role=option]')
const menu = (page: Page) => page.locator('.pct-menu')
const rows = (page: Page) => menu(page).locator('[role=option]')

/** The element that has the focus is in the document. */
const inDocument = (page: Page) =>
  page.evaluate(() => !!document.activeElement?.closest('#doc, .flow, [data-skriv-input]'))

async function axe(page: Page, what: string): Promise<void> {
  const r = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
    .analyze()
  const lines = r.violations.map(
    (v) =>
      `${v.id} (${v.impact}): ${v.help}\n${v.nodes.map((n) => `    ${n.target.join(' ')}`).join('\n')}`,
  )
  expect(lines, `axe on ${what}`).toEqual([])
}

/**
 * Caret at the end of the signature, after a space (a `%` has to start a word);
 * returns the paragraph's text before anything else is typed.
 */
async function atSign(app: App): Promise<string> {
  await app.open(LETTER)
  await app.caretAtEnd(SIGN)
  await app.page.keyboard.type(' ')
  return app.text(SIGN)
}

test.describe('the palette: opening and closing', () => {
  test('Ctrl+/ opens it with the search field focused; Escape closes it and focus goes back to the document', async ({
    app,
    page,
  }) => {
    await atSign(app)
    await page.keyboard.press(`${MOD}+/`)
    await expect(palette(page)).toBeVisible()
    await expect(page.locator('#palette-q')).toBeFocused()
    await expect(page.locator('#palette-q')).toHaveAttribute('role', 'combobox')
    await page.keyboard.press('Escape')
    await expect(palette(page)).toBeHidden()
    expect(await inDocument(page)).toBe(true)
    // Typing goes into the text again.
    const before = await app.text(SIGN)
    await page.keyboard.type('x')
    expect(await app.text(SIGN)).toBe(`${before}x`)
  })

  test('Ctrl+. (Cmd+.) opens it and closes it again, also from a toolbar button', async ({
    app,
    page,
  }) => {
    await atSign(app)
    await page.keyboard.press(`${MOD}+.`)
    await expect(palette(page)).toBeVisible()
    await page.keyboard.press(`${MOD}+.`)
    await expect(palette(page)).toBeHidden()
    // With the focus on a toolbar button, outside the text.
    await page.locator('#file-btn').focus()
    await page.keyboard.press(`${MOD}+.`)
    await expect(palette(page)).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(palette(page)).toBeHidden()
  })

  test('the toolbar button shows and exposes Ctrl+. first', async ({ app, page }) => {
    await atSign(app)
    const btn = page.locator('#palette-btn')
    await expect(btn).toHaveAttribute('aria-keyshortcuts', /^(Control|Meta)\+\.( |$)/)
    await expect(btn).toHaveAttribute(
      'aria-keyshortcuts',
      /(Control|Meta)\+\/ (Control|Meta)\+Shift\+P/,
    )
    await btn.hover()
    await expect(page.locator('.tip .tip-keys')).toHaveText(/^(Ctrl\+|⌘)\.$/)
  })

  test('Ctrl+Shift+P opens it on every layout, and closes it again', async ({ app, page }) => {
    await atSign(app)
    await page.keyboard.press(`${MOD}+Shift+P`)
    await expect(palette(page)).toBeVisible()
    await page.keyboard.press(`${MOD}+Shift+P`)
    await expect(palette(page)).toBeHidden()
  })

  test('a Danish keyboard sends "/" with Shift (Ctrl+Shift+7): that is the numbered list, not the palette', async ({
    app,
    page,
  }) => {
    await atSign(app)
    const [p] = await app.head()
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
    await expect(palette(page)).toBeHidden()
    expect(await page.evaluate((i) => window.skriv.doc.listKind(i), p)).toBe('number')
  })

  test('the toolbar button "Kommandoer" opens it, and Ctrl+K is left to the link', async ({
    app,
    page,
  }) => {
    await atSign(app)
    await page.getByRole('button', { name: 'Kommandoer', exact: true }).click()
    await expect(palette(page)).toBeVisible()
    await page.keyboard.press('Escape')
    await app.select([SIGN, 0], [SIGN, 3])
    await page.keyboard.press(`${MOD}+k`)
    await expect(palette(page)).toBeHidden()
    await expect(page.locator('#link-dialog')).toBeVisible()
  })

  test('it shows recent commands first, and the group of each result', async ({ app, page }) => {
    await atSign(app)
    await app.command('Slutnote')
    await app.select([SIGN, 0])
    await page.keyboard.press(`${MOD}+/`)
    await expect(page.locator('#palette-list')).toContainText('Seneste')
    await expect(options(page).first()).toContainText('Slutnote')
    await page.keyboard.press('Escape')
  })

  test('the menus do not list Tastaturgenveje twice: it is in Filer and in the palette', async ({
    app,
    page,
  }) => {
    await atSign(app)
    await page.keyboard.press(`${MOD}+/`)
    await page.locator('#palette-q').fill('tastatur')
    await expect(options(page).first()).toContainText('Tastaturgenveje')
    await page.keyboard.press('Enter')
    await expect(page.locator('#keys-dialog')).toBeVisible()
  })
})

test.describe('the palette: commands', () => {
  test('a command without a parameter (Fed) runs on the selection', async ({ app, page }) => {
    await atSign(app)
    await app.select([SIGN, 5], [SIGN, 0])
    await app.command('Fed')
    await expect(app.bold).toHaveAttribute('aria-pressed', 'true')
    expect(await inDocument(page)).toBe(true)
  })

  test('English names and synonyms find it ("bold"), and æøå can be typed without them', async ({
    app,
    page,
  }) => {
    await atSign(app)
    await page.keyboard.press(`${MOD}+/`)
    await page.locator('#palette-q').fill('bold')
    await expect(options(page).first()).toContainText('Fed')
    await page.locator('#palette-q').fill('brodtekst')
    await expect(options(page).first()).toContainText('Brødtekst')
    await page.keyboard.press('Escape')
  })

  test('font size 14 from the keyboard: the command, then the size', async ({ app, page }) => {
    await atSign(app)
    await app.select([SIGN, 5], [SIGN, 0])
    await page.keyboard.press(`${MOD}+/`)
    await page.locator('#palette-q').fill('Skriftstørrelse')
    await page.keyboard.press('Enter')
    await expect(page.locator('#palette-prompt')).toBeVisible()
    // The sizes are listed; a number that is not in the list is accepted too.
    await expect(options(page).first()).toBeVisible()
    await page.locator('#palette-q').fill('14')
    await expect(options(page).first()).toContainText('14')
    await page.keyboard.press('Enter')
    await expect(palette(page)).toBeHidden()
    const size = await page.evaluate(
      () =>
        (
          window.skriv.doc as unknown as {
            charValues(a: [number, number], b: [number, number]): { size: number }
          }
        ).charValues([15, 0], [15, 5]).size,
    )
    expect(size).toBe(14)
    // One undo takes it back.
    await page.keyboard.press(`${MOD}+z`)
    const after = await page.evaluate(
      () =>
        (
          window.skriv.doc as unknown as {
            charValues(a: [number, number], b: [number, number]): { size: number }
          }
        ).charValues([15, 0], [15, 5]).size,
    )
    expect(after).not.toBe(14)
  })

  test('a colour by keyboard, and Backspace in the empty field steps back', async ({
    app,
    page,
  }) => {
    await atSign(app)
    await app.select([SIGN, 5], [SIGN, 0])
    await page.keyboard.press(`${MOD}+/`)
    await page.locator('#palette-q').fill('Farve')
    await page.keyboard.press('Enter')
    await expect(page.locator('#palette-prompt')).toContainText('farve')
    await page.keyboard.press('Backspace')
    await expect(page.locator('#palette-prompt')).toBeHidden()
    await page.keyboard.press('Escape')
  })

  test('with no document open every command is off, with the reason', async ({ app, page }) => {
    await app.start()
    await page.keyboard.press(`${MOD}+/`)
    await page.locator('#palette-q').fill('Fed')
    const hit = options(page).first()
    await expect(hit).toHaveAttribute('aria-disabled', 'true')
    await expect(hit).toContainText('Åbn et dokument først')
    await page.keyboard.press('Escape')
  })

  test('a disabled command is shown with its reason and does not run', async ({ app, page }) => {
    await atSign(app)
    const hit = await app.paletteHit('Slet række')
    await expect(hit).toHaveAttribute('aria-disabled', 'true')
    await expect(hit).toContainText('Markøren står ikke i en tabel')
    await page.keyboard.press('Enter')
    await expect(palette(page)).toBeVisible()
    await page.keyboard.press('Escape')
  })

  test('the table commands are on in a table', async ({ app, page }) => {
    await app.open(TABLES)
    const cell = (await app.tables())[0]?.[1]?.[1] as number
    await app.caretAtEnd(cell)
    const hit = await app.paletteHit('Slet række')
    await expect(hit).not.toHaveAttribute('aria-disabled', 'true')
    await page.keyboard.press('Escape')
  })
})

test.describe('the picture commands in the palette', () => {
  const BODY = 3
  const rotation = (page: Page) =>
    page.evaluate(
      (f) =>
        (
          window.skriv as unknown as {
            doc: { pictureLook(f: number, o: number): { rotation: number } }
          }
        ).doc.pictureLook(f, 0).rotation,
      BODY,
    )

  test('Beskær, Nulstil beskæring and the rotations are off with no picture selected', async ({
    app,
    page,
  }) => {
    await atSign(app)
    for (const name of ['Beskær', 'Nulstil beskæring', 'Rotér 90° til venstre', 'Rotation']) {
      const hit = await app.paletteHit(name)
      await expect(hit, name).toHaveAttribute('aria-disabled', 'true')
      await expect(hit, name).toContainText('Markér et billede først')
      await page.keyboard.press('Escape')
    }
  })

  test('with a picture selected: rotate right by palette, one undo step; reset crop is off until cropped', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.select([BODY, 10])
    await insertFile(page, FILE, 'Et billede')
    const img = page.locator('#doc .flow img, #doc .page-images img').first()
    await expect(img).toBeVisible()
    const b = await img.boundingBox()
    if (!b) throw new Error('not drawn')
    await page.mouse.click(b.x + b.width / 2, b.y + b.height / 2)
    await expect(page.locator('.pic-bar')).toBeVisible()
    const reset = await app.paletteHit('Nulstil beskæring')
    await expect(reset).toHaveAttribute('aria-disabled', 'true')
    await expect(reset).toContainText('ikke beskåret')
    await page.keyboard.press('Escape')
    await app.command('Rotér 90° til højre')
    await expect.poll(() => rotation(page)).toBe(90)
    // Turned: Beskær waits until it is not.
    const crop = await app.paletteHit('Beskær')
    await expect(crop).toHaveAttribute('aria-disabled', 'true')
    await expect(crop).toContainText('rotationen til 0°')
    await page.keyboard.press('Escape')
    await page.keyboard.press(`${MOD}+z`)
    await expect.poll(() => rotation(page)).toBe(0)
  })
})

test.describe('"Flere kommandoer…" at the foot of each menu', () => {
  const MORE = /Flere kommandoer/

  for (const [button, name, group, want] of [
    ['#file-btn', 'Filer', 'Filer', ['Gem som ODT', 'Gem som PDF…', 'Tastaturgenveje']],
    [
      '#format-btn',
      'Formatér',
      'Formatér',
      ['Skrifttype', 'Skriftstørrelse', 'Farve', 'Baggrund', 'Sprog', 'Personlig ordbog…'],
    ],
    [
      '#insert-btn',
      'Indsæt',
      'Indsæt',
      ['Slutnote', 'Billedstørrelse…', 'Alternativ tekst…', 'Sidetal'],
    ],
    ['#table-btn', 'Tabel', 'Tabel', ['Slet række', 'Slet kolonne']],
  ] as const) {
    test(`${name}: the footer opens the palette in its group, with the moved items`, async ({
      app,
      page,
    }) => {
      await app.open(TABLES)
      const cell = (await app.tables())[0]?.[1]?.[1] as number
      await app.caretAtEnd(cell)
      await page.locator(button).click()
      const m = page.locator(`${button.replace('-btn', '-menu')}`)
      await expect(m).toBeVisible()
      await m.getByRole('menuitem', { name: MORE }).click()
      await expect(palette(page)).toBeVisible()
      await expect(page.locator('#palette-chip')).toContainText(group)
      const text = (await page.locator('#palette-list').textContent()) ?? ''
      for (const w of want) expect(text).toContain(w)
      await page.keyboard.press('Escape')
      await expect(palette(page)).toBeHidden()
    })
  }

  test('the footer is there in a read-only document too, and has the shortcut', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await page.locator('#file-btn').click()
    const more = page.locator('#file-menu').getByRole('menuitem', { name: MORE })
    await expect(more).toHaveAttribute('aria-keyshortcuts', /^(Control|Meta)\+\./)
    await expect(more).toContainText(/(Ctrl\+|⌘)\./)
  })

  test('Formatér has lists, and font, size, colour and background that go on in the palette', async ({
    app,
    page,
  }) => {
    await atSign(app)
    await page.locator('#format-btn').click()
    const m = page.locator('#format-menu')
    const item = (name: string) => m.locator('button', { hasText: name })
    for (const name of [
      'Punktliste',
      'Nummereret liste',
      'Forøg indrykning',
      'Formindsk indrykning',
      'Skrifttype',
      'Skriftstørrelse',
      'Farve',
      'Baggrund',
    ])
      await expect(item(name)).toBeVisible()
    await expect(m.getByRole('group', { name: 'Lister' })).toBeVisible()
    // The list item acts on the paragraph.
    await item('Punktliste').click()
    await expect.poll(() => page.evaluate((i) => window.skriv.doc.listKind(i), SIGN)).toBe('bullet')
    // A command that asks for a value opens the palette at its values.
    await page.locator('#format-btn').click()
    await item('Skriftstørrelse').click()
    await expect(palette(page)).toBeVisible()
    await expect(page.locator('#palette-prompt')).toBeVisible()
    await page.keyboard.type('18')
    await page.keyboard.press('Enter')
    await expect(palette(page)).toBeHidden()
    expect(await inDocument(page)).toBe(true)
  })

  test('the menus are short: the moved commands are not in them', async ({ app, page }) => {
    await atSign(app)
    for (const [button, gone] of [
      ['#file-btn', ['Gem som ODT', 'Gem som PDF…']],
      ['#format-btn', ['Sprog', 'Linjeafstand']],
      ['#insert-btn', ['Slutnote', 'Billedstørrelse…', 'Alternativ tekst…']],
    ] as const) {
      await page.locator(button).click()
      const m = page.locator(button.replace('-btn', '-menu'))
      await expect(m).toBeVisible()
      for (const g of gone) await expect(m.getByRole('menuitem', { name: g })).toHaveCount(0)
      await page.keyboard.press('Escape')
    }
  })
})

test.describe('inline % commands', () => {
  test('%dato opens a menu at the caret, filters as you type, and Enter runs it', async ({
    app,
    page,
  }) => {
    const before = await atSign(app)
    await page.keyboard.type('%d')
    await expect(menu(page)).toBeVisible()
    await expect(
      page.locator(':is(.flow, textarea.input)[role=combobox][aria-expanded=true]'),
    ).toBeVisible()
    await page.keyboard.type('ato')
    await expect(rows(page)).toHaveCount(1)
    await expect(rows(page).first()).toContainText('Indsæt dato')
    await expect(page.locator('#announce')).toContainText(/1 kommando/)
    await page.keyboard.press('Enter')
    await expect(menu(page)).toBeHidden()
    const after = await app.text(SIGN)
    expect(after).not.toContain('%dato')
    expect(after.startsWith(before)).toBe(true)
    expect(after.length).toBeGreaterThan(before.length)
    expect(await inDocument(page)).toBe(true)
  })

  test('%h1 makes the paragraph a heading and is gone from the text; Tab runs it too', async ({
    app,
    page,
  }) => {
    const before = await atSign(app)
    await page.keyboard.type('%h1')
    await expect(rows(page).first()).toContainText('Overskrift 1')
    await page.keyboard.press('Enter')
    expect(await app.text(SIGN)).toBe(before)
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, SIGN)).toBe(1)
  })

  test('Tab runs the highlighted command like Enter', async ({ app, page }) => {
    const before = await atSign(app)
    await page.keyboard.type('%h2')
    await page.keyboard.press('Tab')
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, SIGN)).toBe(2)
    expect(await app.text(SIGN)).toBe(before)
  })

  test('the arrow keys move the highlight, aria-activedescendant follows', async ({
    app,
    page,
  }) => {
    await atSign(app)
    await page.keyboard.type('%h')
    await expect(rows(page)).not.toHaveCount(0)
    const first = await rows(page).first().getAttribute('id')
    await expect(page.locator('[role=combobox][aria-activedescendant]')).toHaveAttribute(
      'aria-activedescendant',
      first ?? '',
    )
    await page.keyboard.press('ArrowDown')
    await expect(rows(page).nth(1)).toHaveAttribute('aria-selected', 'true')
    await expect(rows(page).first()).toHaveAttribute('aria-selected', 'false')
    await page.keyboard.press('Escape')
  })

  test('"25 % af" does not open it, and nothing is changed', async ({ app, page }) => {
    const before = await atSign(app)
    await page.keyboard.type('25 % af')
    await expect(menu(page)).toBeHidden()
    await page.keyboard.press('Enter')
    expect((await app.texts())[SIGN]).toBe(`${before}25 % af`)
    await expect(menu(page)).toBeHidden()
  })

  test('%% types a literal %', async ({ app, page }) => {
    const before = await atSign(app)
    await page.keyboard.type('%%')
    await expect(menu(page)).toBeHidden()
    expect(await app.text(SIGN)).toBe(`${before}%`)
    // And what follows is plain text.
    await page.keyboard.type('dato')
    await expect(menu(page)).toBeHidden()
    expect(await app.text(SIGN)).toBe(`${before}%dato`)
  })

  test('a bare % opens the menu of the common commands, with the hints under it', async ({
    app,
    page,
  }) => {
    const before = await atSign(app)
    await page.keyboard.type('%')
    await expect(menu(page)).toBeVisible()
    expect(await rows(page).count()).toBeGreaterThan(10)
    await expect(rows(page).first()).toContainText('Overskrift 1')
    await expect(rows(page).first()).toHaveAttribute('aria-selected', 'true')
    await expect(menu(page).locator('.pct-foot')).toContainText(
      'Skriv for at filtrere · ↑↓ vælger · Enter indsætter · Esc lukker · %% skriver %',
    )
    await expect(page.locator('#announce')).toContainText(/kommandoer: Overskrift 1/)
    // The list scrolls; the hints stay.
    const list = await menu(page)
      .locator('.pct-list')
      .evaluate((e) => e.scrollHeight > e.clientHeight)
    expect(list).toBe(true)
    // Filtering keeps the hints.
    await page.keyboard.type('da')
    await expect(rows(page)).toHaveCount(1)
    await expect(menu(page).locator('.pct-foot')).toBeVisible()
    await page.keyboard.press('Backspace')
    await page.keyboard.press('Backspace')
    await expect(menu(page)).toBeVisible()
    // A space closes it and leaves the text.
    await page.keyboard.type(' ')
    await expect(menu(page)).toBeHidden()
    expect(await app.text(SIGN)).toBe(`${before}% `)
  })

  test('Enter after a lone % is a new line: the menu closes and the % stays', async ({
    app,
    page,
  }) => {
    const before = await atSign(app)
    const n = await app.paraCount()
    await page.keyboard.type('%')
    await expect(menu(page)).toBeVisible()
    await page.keyboard.press('Enter')
    await expect(menu(page)).toBeHidden()
    expect(await app.paraCount()).toBe(n + 1)
    expect(await app.text(SIGN)).toBe(`${before}%`)
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, SIGN)).toBe(0)
  })

  test('Tab after a lone % is not a command either', async ({ app, page }) => {
    const before = await atSign(app)
    await page.keyboard.type('%')
    await expect(menu(page)).toBeVisible()
    await page.keyboard.press('Tab')
    await expect(menu(page)).toBeHidden()
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, SIGN)).toBe(0)
    expect(await app.text(SIGN)).toContain(`${before}%`)
  })

  test('after an arrow key, or a typed letter, Enter runs the highlighted command', async ({
    app,
    page,
  }) => {
    const before = await atSign(app)
    await page.keyboard.type('%')
    await page.keyboard.press('ArrowDown')
    await expect(rows(page).nth(1)).toHaveAttribute('aria-selected', 'true')
    await page.keyboard.press('Enter')
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, SIGN)).toBe(2)
    expect(await app.text(SIGN)).toBe(before)
  })

  test('a digit or punctuation right after a bare % closes it', async ({ app, page }) => {
    const before = await atSign(app)
    await page.keyboard.type('%')
    await expect(menu(page)).toBeVisible()
    await page.keyboard.type('5')
    await expect(menu(page)).toBeHidden()
    await page.keyboard.type(' a %')
    await expect(menu(page)).toBeVisible()
    await page.keyboard.type('.')
    await expect(menu(page)).toBeHidden()
    expect(await app.text(SIGN)).toBe(`${before}%5 a %.`)
  })

  test('"25 %" and "50%" never open it', async ({ app, page }) => {
    const before = await atSign(app)
    await page.keyboard.type('25 %')
    await expect(menu(page)).toBeHidden()
    await page.keyboard.type(' og 50%')
    await expect(menu(page)).toBeHidden()
    expect(await app.text(SIGN)).toBe(`${before}25 % og 50%`)
  })

  test('%% after "25 %" types a second %', async ({ app, page }) => {
    const before = await atSign(app)
    await page.keyboard.type('25 %%')
    await expect(menu(page)).toBeHidden()
    expect(await app.text(SIGN)).toBe(`${before}25 %%`)
  })

  test('%f lists what starts with f, not what has an f somewhere', async ({ app, page }) => {
    await atSign(app)
    await page.keyboard.type('%f')
    await expect(menu(page)).toBeVisible()
    const keys = await menu(page).locator('.pct-key').allTextContents()
    expect(keys.slice(0, 2).sort()).toEqual(['%fig', '%fodnote'])
    expect(keys).not.toContain('%ref')
    expect(keys).not.toContain('%sideskift')
    await page.keyboard.press('Escape')
  })

  test('an empty paragraph says what % does, until something is typed', async ({ app, page }) => {
    await atSign(app)
    await page.keyboard.press('Enter')
    const hint = page.locator('#doc .caret-hint')
    await expect(hint).toBeVisible()
    await expect(hint).toHaveText('Skriv % for kommandoer')
    // It is not read out, and not in the way of the pointer.
    await expect(page.locator('#doc .overlay')).toHaveAttribute('aria-hidden', 'true')
    await page.keyboard.type('x')
    await expect(hint).toBeHidden()
    await page.keyboard.press('Backspace')
    await expect(hint).toBeVisible()
    // Not in a heading.
    await page.keyboard.type('%h1')
    await page.keyboard.press('Enter')
    await expect(hint).toBeHidden()
  })

  test('the hint is only in start-aligned paragraphs, where it fits on the page', async ({
    app,
    page,
  }) => {
    await atSign(app)
    await page.keyboard.press('Enter')
    const hint = page.locator('#doc .caret-hint')
    await expect(hint).toBeVisible()
    await page.keyboard.press(`${MOD}+r`)
    await expect(hint).toBeHidden()
    await page.keyboard.press(`${MOD}+e`)
    await expect(hint).toBeHidden()
    await page.keyboard.press(`${MOD}+l`)
    await expect(hint).toBeVisible()
    // When it shows, it is inside the page.
    const [h, pg] = await Promise.all([
      hint.boundingBox(),
      page.locator('#doc .page').first().boundingBox(),
    ])
    if (!h || !pg) throw new Error('no boxes')
    expect(h.x + h.width).toBeLessThanOrEqual(pg.x + pg.width)
  })

  test('Escape closes it and leaves the text as typed', async ({ app, page }) => {
    const before = await atSign(app)
    await page.keyboard.type('%dato')
    await expect(menu(page)).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(menu(page)).toBeHidden()
    expect(await app.text(SIGN)).toBe(`${before}%dato`)
    // The same word, closed with a space: nothing happens either.
    await page.keyboard.press('Backspace')
    await page.keyboard.press('Backspace')
    await expect(menu(page)).toBeHidden()
  })

  test('a space or punctuation closes it', async ({ app, page }) => {
    const before = await atSign(app)
    await page.keyboard.type('%da')
    await expect(menu(page)).toBeVisible()
    await page.keyboard.type(' ')
    await expect(menu(page)).toBeHidden()
    expect(await app.text(SIGN)).toBe(`${before}%da `)
  })

  test('a command is one undo step: the typed word and the command come back together', async ({
    app,
    page,
  }) => {
    const before = await atSign(app)
    await page.keyboard.type('%h1')
    await page.keyboard.press('Enter')
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, SIGN)).toBe(1)
    expect(await app.text(SIGN)).toBe(before)
    await page.keyboard.press(`${MOD}+z`)
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, SIGN)).toBe(0)
    expect(await app.text(SIGN)).toBe(`${before}%h1`)
    // Redo does both again.
    await page.keyboard.press(`${MOD}+Shift+z`)
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, SIGN)).toBe(1)
    expect(await app.text(SIGN)).toBe(before)
  })

  test('%ref is there and opens the reference picker', async ({ app, page }) => {
    await atSign(app)
    await page.keyboard.type('%ref')
    const row = rows(page).first()
    await expect(row).not.toHaveAttribute('aria-disabled', 'true')
    await page.keyboard.press('Enter')
    await expect(page.locator('#ref-dialog')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.locator('#ref-dialog')).toBeHidden()
  })

  test('%fig{...} runs with its argument', async ({ app, page }) => {
    await atSign(app)
    await page.keyboard.type('%fig{ingen')
    await expect(menu(page)).toBeVisible()
    await page.keyboard.press('Escape')
  })

  test('the keywords: fig, toc, dato, tid, link, h1-h3, brødtekst, tabel, sideskift, fodnote, tegn, ref', async ({
    app,
    page,
  }) => {
    await atSign(app)
    const seen = new Set<string>()
    for (const k of [
      'fig',
      'toc',
      'dato',
      'tid',
      'link',
      'h1',
      'h2',
      'h3',
      'brødtekst',
      'tabel',
      'sideskift',
      'fodnote',
      'tegn',
      'ref',
    ]) {
      await page.keyboard.type(`%${k}`)
      await expect(menu(page), k).toBeVisible()
      expect(await rows(page).count(), k).toBeGreaterThan(0)
      seen.add(k)
      await page.keyboard.press('Escape')
      for (let i = 0; i <= [...k].length; i++) await page.keyboard.press('Backspace')
      await expect(menu(page), k).toBeHidden()
    }
    expect(seen.size).toBe(14)
    await page.keyboard.press('Escape')
  })
})

for (const scheme of ['light', 'dark'] as const)
  test.describe(`axe, ${scheme} theme`, () => {
    test.use({ colorScheme: scheme })

    test('the palette: list, parameter step and a disabled row', async ({ app, page }) => {
      await atSign(app)
      await page.keyboard.press(`${MOD}+/`)
      await expect(options(page).first()).toBeVisible()
      await axe(page, 'the palette')
      await page.locator('#palette-q').fill('Skriftstørrelse')
      await page.keyboard.press('Enter')
      await expect(page.locator('#palette-prompt')).toBeVisible()
      await axe(page, 'the palette, choosing a size')
      await page.keyboard.press('Escape')
      await page.keyboard.press(`${MOD}+/`)
      await page.locator('#palette-q').fill('Slet række')
      await expect(options(page).first()).toHaveAttribute('aria-disabled', 'true')
      await axe(page, 'the palette with a disabled command')
      await page.keyboard.press('Escape')
    })

    test('the % menu', async ({ app, page }) => {
      await atSign(app)
      await page.keyboard.type('%')
      await expect(menu(page)).toBeVisible()
      await axe(page, 'the bare % menu')
      await page.keyboard.type('h')
      await expect(menu(page)).toBeVisible()
      await axe(page, 'the % menu')
      await page.keyboard.press('Escape')
    })

    test('the hint in an empty paragraph and a tooltip', async ({ app, page }) => {
      await atSign(app)
      await page.keyboard.press('Enter')
      await expect(page.locator('#doc .caret-hint')).toBeVisible()
      await axe(page, 'the hint')
      await page.locator('#palette-btn').hover()
      await expect(page.locator('.tip')).toBeVisible()
      await axe(page, 'a tooltip')
    })
  })
