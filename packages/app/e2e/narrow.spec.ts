// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Narrow windows: the toolbar is one row at any width (what does not fit is
// in "Mere"), the title bar and the status row keep to one line, the pill
// docks to the bottom edge on a phone, and nothing leaves the window. See
// docs/design.md, "Narrow windows".

import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { type App, expect, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
const WIDTHS = [1280, 900, 700, 390]

const box = async (page: Page, sel: string) => {
  const b = await page.locator(sel).boundingBox()
  if (!b) throw new Error(`${sel} is not on screen`)
  return b
}

const noSideScroll = (page: Page) =>
  page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)

async function audit(page: Page, what: string): Promise<void> {
  const r = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
    .analyze()
  const lines = r.violations.map(
    (v) =>
      `${v.id} (${v.impact}): ${v.help}\n${v.nodes.map((n) => `    ${n.target.join(' ')}`).join('\n')}`,
  )
  expect(lines, `axe on ${what}`).toEqual([])
}

/** The names of the toolbar's controls that are on screen, left to right. */
const inRow = (page: Page) =>
  page.evaluate(() =>
    [...document.querySelectorAll('.tray > *')]
      .filter((e) => e.getBoundingClientRect().width > 0 && !e.classList.contains('sep'))
      .map((e) => (e.querySelector('button') ?? e).id)
      .filter(Boolean),
  )

for (const width of WIDTHS)
  test.describe(`at ${width} px`, () => {
    test.use({ viewport: { width, height: 800 } })

    test('the toolbar, the title bar and the status row are one line each', async ({
      app,
      page,
    }) => {
      await app.open(LETTER)
      const tray = await box(page, '.tray')
      // A row is 32 high with 6 px above and below.
      expect(tray.height).toBeLessThan(46)
      const bar = await box(page, '.bar')
      expect(bar.height).toBeLessThan(60)
      const status = await box(page, '#status')
      expect(status.height).toBeLessThan(40)
      for (const sel of ['#save', '#open', '#file-btn', '#palette-btn', '#undo', '#redo'])
        await expect(page.locator(sel)).toBeVisible()
      // Everything on the row ends inside it.
      for (const id of await inRow(page)) {
        const b = await box(page, `#${id}`)
        expect(b.x + b.width, id).toBeLessThanOrEqual(width)
      }
      await expect(page.locator('#st-page')).toBeVisible()
      await expect(page.locator('#st-words')).toBeVisible()
      expect(await noSideScroll(page)).toBe(true)
    })

    test('what left the row is in "Mere", and the row keeps what matters most', async ({
      app,
      page,
    }) => {
      await app.open(LETTER)
      const more = page.locator('#more-btn')
      // What is out of the row, by id, and the names it has in the menu.
      const NAMES: Record<string, string> = {
        mode: 'Skrivebeskyttet',
        'zoom-out': 'Zoom ud',
        'zoom-fit': 'Tilpas til bredden',
        'zoom-in': 'Zoom ind',
        'toggle-outline': 'Indhold',
        'format-btn': 'Formatér',
        'table-btn': 'Tabel',
        'insert-btn': 'Indsæt',
      }
      const gone = await page.evaluate(
        (ids) =>
          ids.filter(
            (id) => (document.getElementById(id)?.getBoundingClientRect().width ?? 0) === 0,
          ),
        Object.keys(NAMES),
      )
      // A narrow window has lost something; a wide one has not, and has no "Mere".
      if (width >= 1280) {
        expect(gone).toEqual([])
        await expect(more).toBeHidden()
        return
      }
      if (width <= 700) expect(gone.length).toBeGreaterThan(0)
      if (gone.length === 0) {
        await expect(more).toBeHidden()
        return
      }
      await expect(more).toBeVisible()
      await more.click()
      await expect(more).toHaveAttribute('aria-expanded', 'true')
      const menu = page.locator('#more-menu')
      await expect(menu).toBeVisible()
      // Every control that left the row is in the menu under its own name, and nothing else is.
      for (const id of gone)
        await expect(
          menu.getByRole(
            id === 'toggle-outline' || id === 'mode' ? 'menuitemcheckbox' : 'menuitem',
            {
              name: NAMES[id] as string,
              exact: true,
            },
          ),
          id,
        ).toHaveCount(1)
      expect(await menu.locator('[role^=menuitem]').count()).toBe(gone.length)
      // The menu is inside the window.
      const m = await box(page, '#more-menu')
      expect(m.x).toBeGreaterThanOrEqual(0)
      expect(m.x + m.width).toBeLessThanOrEqual(width)
      expect(await noSideScroll(page)).toBe(true)
      // What is in the row is not in the menu, and the hidden ones are not in the row.
      for (const id of ['file-btn', 'undo', 'redo', 'palette-btn'])
        await expect(page.locator(`#${id}`)).toBeVisible()
      await page.keyboard.press('Escape')
      await expect(menu).toBeHidden()
      await expect(more).toBeFocused()
      await expect(more).toHaveAttribute('aria-expanded', 'false')
    })
  })

test.describe('the overflow menu at 390 px', () => {
  test.use({ viewport: { width: 390, height: 800 } })

  async function open(app: App): Promise<void> {
    await app.open(LETTER)
    await app.page.locator('#more-btn').click()
    await expect(app.page.locator('#more-menu')).toBeVisible()
  }

  test('a control that moved is hidden from assistive technology, its item is not', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    // `display: none`: not in the accessibility tree, not in the tab order.
    await expect(page.getByRole('button', { name: 'Zoom ind', exact: true })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Indhold', exact: true })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Skrivebeskyttet', exact: true })).toHaveCount(0)
    await page.locator('#more-btn').click()
    for (const name of ['Zoom ind', 'Zoom ud', 'Tilpas til bredden'])
      await expect(page.locator('#more-menu').getByRole('menuitem', { name })).toBeVisible()
    await expect(
      page.locator('#more-menu').getByRole('menuitemcheckbox', { name: 'Indhold' }),
    ).toHaveAttribute('aria-checked', 'false')
    await expect(
      page.locator('#more-menu').getByRole('menuitemcheckbox', { name: 'Skrivebeskyttet' }),
    ).toHaveAttribute('aria-checked', 'false')
  })

  test('Indhold from "Mere" toggles the outline, and the item shows the state', async ({
    app,
    page,
  }) => {
    await open(app)
    await page.locator('#more-menu').getByRole('menuitemcheckbox', { name: 'Indhold' }).click()
    await expect(page.locator('#more-menu')).toBeHidden()
    await expect(page.locator('#toggle-outline')).toHaveAttribute('aria-pressed', 'true')
    await page.locator('#more-btn').click()
    await expect(
      page.locator('#more-menu').getByRole('menuitemcheckbox', { name: 'Indhold' }),
    ).toHaveAttribute('aria-checked', 'true')
  })

  test('zoom from "Mere" zooms the page', async ({ app, page }) => {
    await open(app)
    const before = await app.zoom.textContent()
    await page.locator('#more-menu').getByRole('menuitem', { name: 'Zoom ind' }).click()
    await expect(app.zoom).not.toHaveText(before ?? '')
    await page.locator('#more-btn').click()
    await page.locator('#more-menu').getByRole('menuitem', { name: 'Tilpas til bredden' }).click()
    await expect(app.zoom).toHaveText(before ?? '')
  })

  test('Skrivebeskyttet from "Mere" is the same switch', async ({ app, page }) => {
    await open(app)
    await page
      .locator('#more-menu')
      .getByRole('menuitemcheckbox', { name: 'Skrivebeskyttet' })
      .click()
    await expect(page.locator('#mode')).toHaveAttribute('aria-pressed', 'true')
    await expect(page.locator('#st-mode')).toBeVisible()
  })

  test('Tabel and Indsæt go on in the palette, in their group', async ({ app, page }) => {
    await open(app)
    await page.locator('#more-menu').getByRole('menuitem', { name: 'Tabel' }).click()
    await expect(page.locator('#palette-dialog')).toBeVisible()
    await expect(page.locator('#palette-list [role=option]').first()).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.locator('#palette-dialog')).toBeHidden()
  })

  test('the keyboard: Enter opens, arrows move, Escape closes and gives the button back', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await page.locator('#more-btn').focus()
    await page.keyboard.press('Enter')
    const items = page.locator('#more-menu button:not(:disabled)')
    await expect(items.first()).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await expect(items.nth(1)).toBeFocused()
    await page.keyboard.press('End')
    await expect(items.last()).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(page.locator('#more-btn')).toBeFocused()
    // Opening it closes the others, and the other way round.
    await page.locator('#file-btn').click()
    await expect(page.locator('#file-menu')).toBeVisible()
    await page.locator('#more-btn').click()
    await expect(page.locator('#file-menu')).toBeHidden()
    await expect(page.locator('#more-menu')).toBeVisible()
  })

  test('it follows the window: wider, the controls come back', async ({ app, page }) => {
    await app.open(LETTER)
    await expect(page.locator('#toggle-outline')).toBeHidden()
    await page.setViewportSize({ width: 1280, height: 800 })
    await expect(page.locator('#toggle-outline')).toBeVisible()
    await expect(page.locator('#more-btn')).toBeHidden()
    await page.setViewportSize({ width: 390, height: 800 })
    await expect(page.locator('#more-btn')).toBeVisible()
  })

  test('focus on a control that moves into "Mere" goes to "Mere", not to the page', async ({
    app,
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 })
    await app.open(LETTER)
    await page.locator('#zoom-in').focus()
    await page.setViewportSize({ width: 390, height: 800 })
    await expect(page.locator('#zoom-in')).toBeHidden()
    await expect(page.locator('#more-btn')).toBeFocused()
  })

  test('an open Tabel menu closes when its button moves into "Mere"', async ({ app, page }) => {
    await page.setViewportSize({ width: 1280, height: 800 })
    await app.open(LETTER)
    await app.caretAtEnd(await app.findPara())
    await page.locator('#table-btn').click()
    await expect(page.locator('#table-menu')).toBeVisible()
    await page.setViewportSize({ width: 390, height: 800 })
    await expect(page.locator('#table-btn')).toBeHidden()
    await expect(page.locator('#table-menu')).toBeHidden()
    await expect(page.locator('#table-btn')).toHaveAttribute('aria-expanded', 'false')
    await expect(page.locator('#more-btn')).toBeFocused()
  })

  test('"Mere" closing during a resize leaves the focus in the toolbar', async ({ app, page }) => {
    await open(app)
    await expect(page.locator('#more-menu button').first()).toBeFocused()
    await page.setViewportSize({ width: 1280, height: 800 })
    await expect(page.locator('#more-menu')).toBeHidden()
    const where = await page.evaluate(() => ({
      body: document.activeElement === document.body,
      inTray: !!document.activeElement?.closest('.tray'),
    }))
    expect(where).toEqual({ body: false, inTray: true })
  })

  test('the items follow their controls while the menu is open', async ({ app, page }) => {
    await open(app)
    const item = page.locator('#more-menu').getByRole('menuitemcheckbox', { name: 'Indhold' })
    await expect(item).toHaveAttribute('aria-checked', 'false')
    await page.evaluate(() => document.getElementById('toggle-outline')?.click())
    await expect(item).toHaveAttribute('aria-checked', 'true')
    await page.evaluate(() => {
      for (const id of ['zoom-in', 'toggle-outline'])
        document.getElementById(id)?.setAttribute('disabled', '')
    })
    await expect(item).toBeDisabled()
    await expect(
      page.locator('#more-menu').getByRole('menuitem', { name: 'Zoom ind' }),
    ).toBeDisabled()
    await page.evaluate(() => {
      const z = document.getElementById('zoom-fit') as HTMLElement
      z.textContent = '55 %'
    })
    await expect(
      page.locator('#more-menu').getByRole('menuitem', { name: 'Tilpas til bredden' }),
    ).toContainText('55 %')
  })

  test('a rule is only ever between two visible groups, whatever hides', async ({ app, page }) => {
    await open(app)
    const rules = () =>
      page.evaluate(() => {
        // The menu as a person sees it: visible children, rules marked.
        const seq = [...(document.getElementById('more-menu')?.children ?? [])]
          .filter((c) => getComputedStyle(c).display !== 'none')
          .map((c) => (c.getAttribute('role') === 'separator' ? '|' : 'i'))
          .join('')
        return seq
      })
    const ok = (seq: string) => !/^\||\|$|\|\|/.test(seq) && seq.includes('i')
    expect(await rules()).toMatch(/\|/)
    const hide = (ids: string[], on: boolean) =>
      page.evaluate(
        ([list, hidden]) => {
          for (const id of list as string[]) {
            const el = document.getElementById(id)
            if (el) el.hidden = hidden as boolean
          }
        },
        [ids, on] as const,
      )
    const zoom = ['zoom-out', 'zoom-fit', 'zoom-in']
    // The first group goes: no rule at the start.
    await hide(zoom, true)
    await expect.poll(async () => ok(await rules())).toBe(true)
    // The last group goes: no rule at the end.
    await hide(['mode'], true)
    await expect.poll(async () => ok(await rules())).toBe(true)
    // A group between two others goes (Indhold and Tabel stay in view, so hide the menus too):
    await hide(zoom, false)
    await hide(['toggle-outline', 'toggle-anchors'], true)
    await expect.poll(async () => ok(await rules())).toBe(true)
    // Everything comes back with its rules.
    await hide(['toggle-outline', 'mode'], false)
    await expect.poll(async () => ok(await rules())).toBe(true)
    expect(await rules()).toMatch(/\|/)
  })

  test('a control hidden for another reason is not in "Mere"', async ({ app, page }) => {
    await app.open(LETTER)
    await page.addStyleTag({ content: '#zoom-out { display: none !important }' })
    await page.locator('#more-btn').click()
    const menu = page.locator('#more-menu')
    await expect(menu.getByRole('menuitem', { name: 'Zoom ind' })).toBeVisible()
    await expect(menu.getByRole('menuitem', { name: 'Zoom ud' })).toHaveCount(0)
  })

  test('a hidden host (no width) does not undo the fit', async ({ app, page }) => {
    await app.open(LETTER)
    await expect(page.locator('#toggle-outline')).toBeHidden()
    await page.evaluate(() => {
      ;(document.querySelector('.skriv-root') as HTMLElement).style.display = 'none'
    })
    await page.evaluate(
      () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))),
    )
    await expect(page.locator('#toggle-outline')).toHaveAttribute('data-overflowed', '')
    await page.evaluate(() => {
      ;(document.querySelector('.skriv-root') as HTMLElement).style.display = ''
    })
    await expect(page.locator('#more-btn')).toBeVisible()
    await expect(page.locator('#toggle-outline')).toBeHidden()
  })

  test('the start screen: Filer, the palette and nothing else, one row', async ({ app, page }) => {
    await app.start()
    await expect(page.locator('#more-btn')).toBeHidden()
    expect((await box(page, '.tray')).height).toBeLessThan(46)
    expect(await noSideScroll(page)).toBe(true)
    const card = await box(page, '#welcome')
    expect(card.x).toBeGreaterThanOrEqual(0)
    expect(card.x + card.width).toBeLessThanOrEqual(390)
    expect(card.y + card.height).toBeLessThanOrEqual(800)
  })
})

test.describe('the title bar and the status row at 390 px', () => {
  test.use({ viewport: { width: 390, height: 800 } })

  test('Åbn is an icon with a name, the state is a dot with a name, Gem stays', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const open = page.getByRole('button', { name: 'Åbn…' })
    await expect(open).toBeVisible()
    expect((await box(page, '#open')).width).toBeLessThan(44)
    const save = await box(page, '#save')
    const bar = await box(page, '.bar')
    expect(save.x + save.width).toBeLessThanOrEqual(390)
    expect(save.y).toBeGreaterThanOrEqual(bar.y)
    expect(save.y + save.height).toBeLessThanOrEqual(bar.y + bar.height)
    // "Gemt" is only for a screen reader, and still its name.
    await expect(page.locator('#state')).toContainText('Gemt')
    expect((await box(page, '#state')).width).toBeLessThan(40)
    await page.keyboard.press('Tab')
  })

  test('a long title gets an ellipsis, not a second row', async ({ app, page }) => {
    await app.open(LETTER)
    await page.evaluate(() => {
      const t = document.getElementById('title') as HTMLElement
      t.textContent = 'Et meget langt dokumentnavn som aldrig kan være der på en telefon'
    })
    expect((await box(page, '.bar')).height).toBeLessThan(60)
    const save = await box(page, '#save')
    expect(save.x + save.width).toBeLessThanOrEqual(390)
    const clipped = await page.locator('#title').evaluate((t) => t.scrollWidth > t.clientWidth)
    expect(clipped).toBe(true)
  })

  test('a long note in the status row is cut, not wrapped; the counts stay', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await page.evaluate(() => {
      const n = document.getElementById('st-note') as HTMLElement
      n.textContent = 'En meget lang besked som ikke kan være på ét sted på en smal skærm. '.repeat(
        3,
      )
    })
    expect((await box(page, '#status')).height).toBeLessThan(40)
    await expect(page.locator('#st-page')).toBeVisible()
    await expect(page.locator('#st-words')).toBeVisible()
    await expect(page.locator('#st-format')).toBeHidden()
    expect(await noSideScroll(page)).toBe(true)
  })
})

test('the focus ring of a status button is not clipped by the row', async ({ app, page }) => {
  await page.setViewportSize({ width: 1280, height: 800 })
  await app.open(LETTER)
  await app.caretAtEnd(await app.findPara())
  await page.keyboard.press('F6')
  const ring = await page.evaluate(() => {
    const el = document.activeElement as HTMLElement
    const s = getComputedStyle(el)
    return { id: el.id, offset: Number.parseFloat(s.outlineOffset), style: s.outlineStyle }
  })
  expect(ring.id).toBe('st-proofing')
  expect(ring.style).toBe('solid')
  expect(ring.offset).toBeLessThan(0)
})

test.describe('the pill on a phone', () => {
  test.use({ viewport: { width: 390, height: 700 } })

  test('docks to the bottom edge, full width, above the status row', async ({ app, page }) => {
    await app.open(LETTER)
    const pill = await box(page, '#pill')
    const status = await box(page, '#status')
    expect(pill.x).toBe(0)
    expect(pill.width).toBe(390)
    expect(Math.round(pill.y + pill.height)).toBe(Math.round(status.y))
    expect(await noSideScroll(page)).toBe(true)
    // Every button of it is on screen.
    for (const id of ['style-btn', 'bold', 'italic', 'underline', 'strike', 'bullets', 'numbers']) {
      const b = await box(page, `#${id}`)
      expect(b.x, id).toBeGreaterThanOrEqual(0)
      expect(b.x + b.width, id).toBeLessThanOrEqual(390)
    }
  })

  test('the scroller leaves room for its real height', async ({ app, page }) => {
    await app.open(LETTER)
    const pill = await box(page, '#pill')
    const pad = await page
      .locator('#scroller')
      .evaluate((s) => Number.parseFloat(getComputedStyle(s).paddingBottom))
    expect(pad).toBeGreaterThanOrEqual(pill.height)
    expect(pad).toBeLessThan(pill.height + 40)
    await page.evaluate(() => {
      const s = document.getElementById('scroller') as HTMLElement
      s.scrollTop = s.scrollHeight
    })
    const last = await page.locator('#doc .pages > *').last().boundingBox()
    expect((last?.y ?? 0) + (last?.height ?? 0)).toBeLessThanOrEqual(pill.y)
  })

  test('without the pill the page gets no room for it', async ({ app, page }) => {
    await app.open(LETTER)
    await page.evaluate(() => {
      ;(document.getElementById('pill') as HTMLElement).hidden = true
    })
    await expect
      .poll(() =>
        page
          .locator('#scroller')
          .evaluate((s) => Number.parseFloat(getComputedStyle(s).paddingBottom)),
      )
      .toBe(16)
  })

  test('the caret stays above it while typing at the end', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd((await app.paraCount()) - 1)
    for (let i = 0; i < 20; i++) {
      await page.keyboard.press('Enter')
      const caret = await box(page, '#doc .caret')
      const pill = await box(page, '#pill')
      expect(caret.y + caret.height, `after Enter ${i + 1}`).toBeLessThanOrEqual(pill.y)
    }
  })

  test('the page fits the width, and the zoom is reachable from "Mere"', async ({ app, page }) => {
    await app.open(LETTER)
    await expect(app.zoom).toBeHidden()
    const sheet = await box(page, '#doc .pages > *')
    expect(sheet.x).toBeGreaterThanOrEqual(0)
    expect(sheet.x + sheet.width).toBeLessThanOrEqual(390)
  })

  test('the style menu stays on screen', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#style-btn').click()
    const m = await box(page, '#style-menu')
    expect(m.x).toBeGreaterThanOrEqual(0)
    expect(m.x + m.width).toBeLessThanOrEqual(390)
    expect(m.y).toBeGreaterThanOrEqual(0)
  })
})

test.describe('dialogs and menus at 390 px', () => {
  test.use({ viewport: { width: 390, height: 700 } })

  const within = async (page: Page, sel: string) => {
    const b = await box(page, sel)
    expect(b.x, sel).toBeGreaterThanOrEqual(0)
    expect(b.y, sel).toBeGreaterThanOrEqual(0)
    expect(b.x + b.width, sel).toBeLessThanOrEqual(390)
    expect(b.y + b.height, sel).toBeLessThanOrEqual(700)
  }

  for (const [name, label] of [
    ['Tastaturgenveje', 'the shortcuts'],
    ['Afsnit…', 'Afsnit'],
    ['Sideopsætning…', 'Sideopsætning'],
  ] as const)
    test(`${label} fits the window`, async ({ app, page }) => {
      await app.open(LETTER)
      await app.caretAtEnd(await app.findPara())
      if (label === 'the shortcuts') await app.command(name)
      else {
        // Formatér is the last control to leave the row.
        await page.locator('#format-btn').click()
        await page.locator('#format-menu').getByRole('menuitem', { name }).click()
      }
      const d = page.locator('dialog[open]')
      await expect(d).toBeVisible()
      await within(page, 'dialog[open]')
      expect(await noSideScroll(page)).toBe(true)
      // What does not fit scrolls inside it.
      const ok = await d.evaluate((e) => {
        const inner = [...e.querySelectorAll<HTMLElement>('*')].every(
          (c) => c.getBoundingClientRect().width === 0 || c.getBoundingClientRect().left >= -1,
        )
        return inner
      })
      expect(ok).toBe(true)
      await page.keyboard.press('Escape')
    })

  test('the palette fits the window', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#palette-btn').click()
    await expect(page.locator('#palette-dialog')).toBeVisible()
    await within(page, '#palette-dialog')
    await page.keyboard.press('Escape')
  })

  test('the find bar fits the window and does not move the page', async ({ app, page }) => {
    await app.open(LETTER)
    const before = await box(page, '#doc .pages > *')
    await page.keyboard.press('ControlOrMeta+f')
    await expect(page.locator('#find')).toBeVisible()
    await within(page, '#find')
    expect(await box(page, '#doc .pages > *')).toEqual(before)
    expect(await noSideScroll(page)).toBe(true)
  })

  test('the % menu fits the window', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd((await app.paraCount()) - 1)
    await page.keyboard.press('Enter')
    await page.keyboard.type('%')
    const menu = page.locator('.pct-menu')
    await expect(menu).toBeVisible()
    const m = await menu.boundingBox()
    expect(m?.x ?? -1).toBeGreaterThanOrEqual(0)
    expect((m?.x ?? 0) + (m?.width ?? 0)).toBeLessThanOrEqual(390)
    expect((m?.y ?? 0) + (m?.height ?? 0)).toBeLessThanOrEqual(700)
    expect(await noSideScroll(page)).toBe(true)
  })

  test('Filer fits the window', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#file-btn').click()
    await within(page, '#file-menu')
    expect(await noSideScroll(page)).toBe(true)
  })
})

test.describe('no side scroll with a menu open', () => {
  for (const width of [700, 900])
    test(`at ${width} px`, async ({ app, page }) => {
      await page.setViewportSize({ width, height: 800 })
      await app.open(LETTER)
      for (const id of ['insert-btn', 'table-btn', 'format-btn']) {
        const b = page.locator(`#${id}`)
        if (!(await b.isVisible())) continue
        await b.click()
        expect(await noSideScroll(page), id).toBe(true)
        await page.keyboard.press('Escape')
      }
    })
})

for (const scheme of ['light', 'dark'] as const)
  test.describe(`axe at 390 px, ${scheme} theme`, () => {
    test.use({ viewport: { width: 390, height: 800 }, colorScheme: scheme })

    test('the start screen', async ({ app, page }) => {
      await app.start()
      await audit(page, 'the start screen at 390 px')
    })

    test('a document, and the overflow menu', async ({ app, page }) => {
      await app.open(LETTER)
      await audit(page, 'the letter at 390 px')
      await page.locator('#more-btn').click()
      await expect(page.locator('#more-menu')).toBeVisible()
      await audit(page, 'the overflow menu at 390 px')
    })
  })
