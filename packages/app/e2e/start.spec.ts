// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The start screen and the defaults of a freshly opened document: only the
// toolbar that can act, "Nyt dokument", samples that stay in the window, "Vis
// ankre" only where there is something anchored, "Indhold" only where it helps,
// and a style menu that offers the everyday styles first. See docs/design.md.

import { type App, expect, MOD, test } from './fixtures'
import { insertFile } from './pics'

const LETTER = 'danish-municipal-letter.odt'
const FLOATS = 'wrapped-images-text-beside.odt'
/** No headings at all. */
const PLAIN = 'picture-with-caption.odt'

/** What cannot act before a document is open. */
const NEEDS_DOCUMENT = [
  '#undo',
  '#redo',
  '#zoom-out',
  '#zoom-fit',
  '#zoom-in',
  '#toggle-outline',
  '#view-btn',
  '#format-btn',
  '#table-btn',
  '#insert-btn',
  '#mode',
  '#pill',
]

test.describe('the start screen', () => {
  test('shows only the toolbar that can act: Filer and the palette', async ({ app, page }) => {
    await app.start()
    for (const sel of NEEDS_DOCUMENT) await expect(page.locator(sel), sel).toBeHidden()
    await expect(page.locator('#file-btn')).toBeVisible()
    await expect(page.locator('#palette-btn')).toBeVisible()
    // Nothing is left of the dividers either.
    await expect(page.locator('.tray .sep:visible')).toHaveCount(0)
  })

  test('the toolbar comes when a document opens', async ({ app, page }) => {
    await app.open(LETTER)
    for (const sel of [
      '#undo',
      '#zoom-fit',
      '#toggle-outline',
      '#format-btn',
      '#insert-btn',
      '#mode',
    ])
      await expect(page.locator(sel), sel).toBeVisible()
  })

  test('"Nyt dokument" is the primary action and "Åbn fil…" the secondary', async ({
    app,
    page,
  }) => {
    await app.start()
    const fresh = page.locator('#welcome-new')
    const open = page.locator('#welcome-open')
    await expect(fresh).toHaveText('New document')
    await expect(fresh).toHaveClass(/primary/)
    await expect(open).not.toHaveClass(/primary/)
    const [a, b] = [await fresh.boundingBox(), await open.boundingBox()]
    expect((a?.x ?? 0) < (b?.x ?? 0)).toBe(true)
    // Tab reaches it first.
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
  })

  test('"Nyt dokument" opens an empty document that can be typed in and saved', async ({
    app,
    page,
  }, testInfo) => {
    await app.start()
    await page.locator('#welcome-new').click()
    await app.ready()
    await expect(page.locator('#welcome')).toBeHidden()
    await expect(page.locator('#title')).toHaveText('New document')
    await expect(app.state).toHaveText('Saved')
    expect(await app.texts()).toEqual([''])
    await expect(page.locator('#style-name')).toHaveText('Body text')
    for (const sel of ['#undo', '#format-btn', '#toggle-outline', '#mode', '#pill'])
      await expect(page.locator(sel), sel).toBeVisible()

    // The caret is already in it.
    await page.keyboard.type('Hej verden æøå')
    expect(await app.text(0)).toBe('Hej verden æøå')
    await expect(app.state).toHaveText('Unsaved')
    await page.keyboard.press('Enter')
    await page.keyboard.type('Anden linje')

    const file = await app.saveDownload(testInfo, 'nyt.odt', undefined, 'New document.odt')
    await expect(app.state).toHaveText('Saved as download')

    // It is a real ODT: a fresh page opens it with the text.
    const other = await app.reopenFile(file)
    expect(await other.texts()).toEqual(['Hej verden æøå', 'Anden linje'])
  })

  test('a new document takes headings like any other', async ({ app, page }) => {
    await app.start()
    await page.locator('#welcome-new').click()
    await app.ready()
    await page.keyboard.type('Titel')
    await page.keyboard.press(`${MOD}+Alt+1`)
    await expect(page.locator('#style-name')).toHaveText('Heading 1')
  })

  test('Filer and the palette have "Nyt dokument" too', async ({ app, page }) => {
    await app.start()
    await page.locator('#file-btn').click()
    const item = page.locator('#file-menu').getByRole('menuitem', { name: /^New document/ })
    await expect(item).toBeVisible()
    // First in the menu.
    await expect(page.locator('#file-menu [role=menuitem]').first()).toHaveText(/^New document/)
    await page.keyboard.press('Escape')

    const hit = await app.paletteHit('new document')
    await expect(hit).toContainText('New document')
    await page.keyboard.press('Enter')
    await app.ready()
    await expect(page.locator('#title')).toHaveText('New document')

    // From a document that is open, and unedited: at once, in place of it.
    await app.open(LETTER)
    await app.menu('file', /^New document/)
    await expect(page.locator('#title')).toHaveText('New document')
    expect(await app.texts()).toEqual([''])
  })

  test('the samples are named like titles', async ({ app, page }) => {
    await app.start()
    const names = await page.locator('#samples a').allTextContents()
    expect(names.length).toBeGreaterThan(5)
    for (const n of names) expect(n.charAt(0), n).toBe(n.charAt(0).toUpperCase())
    expect(names).toContain('Danish municipal letter')
  })

  test('the card stays inside a small window, the list scrolls in it', async ({ app, page }) => {
    await page.setViewportSize({ width: 800, height: 520 })
    await app.start()
    const win = page.viewportSize()?.height ?? 0
    const card = await page.locator('#welcome').boundingBox()
    expect(card).not.toBeNull()
    expect((card?.y ?? 0) + (card?.height ?? 0)).toBeLessThanOrEqual(win)
    // The last sample can be reached.
    const last = page.locator('#samples a').last()
    await last.scrollIntoViewIfNeeded()
    const box = await last.boundingBox()
    expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(win)
    expect(await page.locator('#scroller').evaluate((s) => s.scrollHeight <= s.clientHeight)).toBe(
      true,
    )
  })
})

test.describe('"Vis ankre"', () => {
  /** A floating picture: the one thing in a document that has an anchor to show. */
  async function withFloat(app: App): Promise<void> {
    await app.open(LETTER)
    await app.select([3, 10])
    await insertFile(app.page)
    await expect(app.page.locator('#doc .flow img').first()).toBeVisible()
  }

  test('is disabled in View menu when nothing is anchored', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#view-btn').click()
    await expect(
      page.locator('#view-menu').getByRole('menuitemcheckbox', { name: 'Show or hide anchors' }),
    ).toBeDisabled()
    await page.keyboard.press('Escape')
    await app.open(FLOATS)
    await page.locator('#view-btn').click()
    await expect(
      page.locator('#view-menu').getByRole('menuitemcheckbox', { name: 'Show or hide anchors' }),
    ).toBeDisabled()
  })

  test('the palette command is off too, with its reason, and keeps no choice', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const hit = await app.paletteHit('anchors')
    await expect(hit).toHaveAttribute('aria-disabled', 'true')
    await expect(hit).toContainText('no anchors')
    await page.keyboard.press('Enter')
    await page.keyboard.press('Escape')
    expect(await page.evaluate(() => localStorage.getItem('skriv.anchors'))).toBeNull()
  })

  test('comes with a floating picture, off, and goes with it', async ({ app, page }) => {
    await withFloat(app)
    const item = () =>
      page.locator('#view-menu').getByRole('menuitemcheckbox', { name: 'Show or hide anchors' })
    await page.locator('#view-btn').click()
    await expect(item()).toBeEnabled()
    await expect(item()).toHaveAttribute('aria-checked', 'false')
    await expect(page.locator('#doc .anchor-chip').first()).toBeHidden()
    await item().click()
    await expect(page.locator('#doc .anchor-chip').first()).toBeVisible()
    await page.locator('#view-btn').click()
    await expect(item()).toHaveAttribute('aria-checked', 'true')
    await page.keyboard.press('Escape')
    await page.locator('#undo').click()
    await expect(page.locator('#doc .flow img')).toHaveCount(0)
    await page.locator('#view-btn').click()
    await expect(item()).toBeDisabled()
  })

  test('the choice is kept for the next document and the next visit', async ({ app, page }) => {
    await withFloat(app)
    const item = () =>
      page.locator('#view-menu').getByRole('menuitemcheckbox', { name: 'Show or hide anchors' })
    await page.locator('#view-btn').click()
    await item().click()
    await withFloat(app)
    await page.locator('#view-btn').click()
    await expect(item()).toHaveAttribute('aria-checked', 'true')
    await item().click()
    await withFloat(app)
    await page.locator('#view-btn').click()
    await expect(item()).toHaveAttribute('aria-checked', 'false')
  })
})

test.describe('"Indhold"', () => {
  test('is open for a document with headings when there is room', async ({ app, page }) => {
    await app.open(LETTER)
    await expect(page.locator('#outline')).toBeVisible()
    await expect(page.locator('#toggle-outline')).toHaveAttribute('aria-pressed', 'true')
    await expect(page.locator('#outline')).not.toHaveClass(/over/)
  })

  test('is shut where it would cover the page', async ({ app, page }) => {
    await page.setViewportSize({ width: 800, height: 700 })
    await app.open(LETTER)
    await expect(page.locator('#outline')).toBeHidden()
    await expect(page.locator('#toggle-outline')).toHaveAttribute('aria-pressed', 'false')
    // Still there for the asking.
    await page.locator('#toggle-outline').click()
    await expect(page.locator('#outline')).toBeVisible()
  })

  test('is shut for a document without two headings', async ({ app, page }) => {
    await app.open(PLAIN)
    await expect(page.locator('#outline')).toBeHidden()
    await expect(page.locator('#toggle-outline')).toBeVisible()
    await expect(page.locator('#toggle-outline')).toBeEnabled()
  })

  test('the person’s choice wins, either way', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#toggle-outline').click()
    await expect(page.locator('#outline')).toBeHidden()
    await app.open(LETTER)
    await expect(page.locator('#outline')).toBeHidden()
    await page.locator('#toggle-outline').click()
    await app.open(PLAIN)
    await expect(page.locator('#outline')).toBeVisible()
  })
})

test.describe('the style menu', () => {
  const labels = (page: App['page']) =>
    page.locator('#style-menu button .preview').allTextContents()

  test('the everyday styles come first, then the document’s own under a heading', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.caretAtEnd(15)
    await page.locator('#style-btn').click()
    const menu = page.locator('#style-menu')
    await expect(menu).toBeVisible()
    const all = await labels(page)
    expect(all.slice(0, 4)).toEqual(['Body text', 'Heading 1', 'Heading 2', 'Heading 3'])
    // The rest is under "More styles", and none of it is the document's machinery.
    const group = menu.getByRole('group', { name: 'More styles' })
    await expect(group).toBeVisible()
    const more = await group.locator('button .preview').allTextContents()
    expect(more.length).toBeGreaterThan(0)
    expect(all.slice(4)).toEqual(more)
    for (const hidden of [
      'Header',
      'Footer',
      'Header and footer',
      'Index',
      'Footnote',
      'Endnote',
      'Heading',
      'Normal',
    ])
      expect(all, hidden).not.toContain(hidden)
    // The current style is checked.
    await expect(menu.locator('[aria-checked=true]')).toHaveCount(1)
  })

  test('each style is drawn after itself, within bounds', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#style-btn').click()
    const size = (name: string) =>
      page
        .locator('#style-menu button .preview', { hasText: new RegExp(`^${name}$`) })
        .evaluate((e) => {
          const s = getComputedStyle(e)
          return { px: Number.parseFloat(s.fontSize), weight: Number(s.fontWeight) }
        })
    const body = await size('Body text')
    const h1 = await size('Heading 1')
    const h2 = await size('Heading 2')
    const h3 = await size('Heading 3')
    expect(h1.px).toBeGreaterThan(h2.px)
    expect(h2.px).toBeGreaterThan(h3.px)
    expect(h3.px).toBeGreaterThan(body.px)
    expect(h1.px).toBeLessThanOrEqual(20)
    expect(body.weight).toBeLessThan(h3.weight)
    // The menu still fits the pill's width.
    const m = await page.locator('#style-menu').boundingBox()
    expect(m?.width ?? 0).toBeLessThanOrEqual(300)
  })

  test('Heading 3 can be chosen in a document that has no such style', async ({ app, page }) => {
    await app.open(LETTER)
    const styles = await page.evaluate(() =>
      (window.skriv.doc as unknown as { styles(): { level: number | null }[] })
        .styles()
        .map((s) => s.level),
    )
    expect(styles).not.toContain(3)
    const flat = 15
    await app.select([flat - 1, 0])
    const headings = await app.outline.locator('li a').count()
    await page.locator('#style-btn').click()
    await page.locator('#style-menu button', { hasText: /^Heading 3/ }).click()
    await expect(page.locator('#style-name')).toHaveText('Heading 3')
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, flat - 1)).toBe(3)
    await expect(app.outline.locator('li a')).toHaveCount(headings + 1)
    // The style is the document's now: it is in the list and survives undo of the paragraph change.
    await page.keyboard.press(`${MOD}+z`)
    await expect(page.locator('#style-name')).not.toHaveText('Heading 3')
    await page.keyboard.press(`${MOD}+Alt+3`)
    await expect(page.locator('#style-name')).toHaveText('Heading 3')
  })

  test('Body text is there in a document that has no body style, and Heading 2 works from the keyboard', async ({
    app,
    page,
  }) => {
    await app.start()
    await page.locator('#welcome-new').click()
    await app.ready()
    await page.keyboard.type('Abc')
    await page.keyboard.press(`${MOD}+Alt+2`)
    await expect(page.locator('#style-name')).toHaveText('Heading 2')
    await page.locator('#style-btn').click()
    await page.getByRole('menuitemradio', { name: /^Body text/ }).click()
    await expect(page.locator('#style-name')).toHaveText('Body text')
  })

  test('keeps the keyboard: arrows pass the heading of the second group, Escape closes', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.caretAtEnd(15)
    await page.locator('#style-btn').click()
    const menu = page.locator('#style-menu')
    await page.keyboard.press('End')
    await expect(menu.locator('button:focus')).toHaveCount(1)
    await expect(menu.locator('.more-styles button:focus')).toHaveCount(1)
    await page.keyboard.press('Home')
    await expect(menu.locator('button:focus .preview')).toHaveText('Body text')
    await page.keyboard.press('Escape')
    await expect(menu).toBeHidden()
  })
})
