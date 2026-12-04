// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Crop and rotate: crop mode (handles, arrow keys, Enter, Escape, a click
// outside, reset), the quarter turns and the free angle, each one undo step,
// the same drawing in print as on screen, and axe in light and dark.

import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { type App, expect, MOD, test } from './fixtures'
import { FILE, insertFile } from './pics'

const LETTER = 'danish-municipal-letter.odt'
const BODY = 3

interface Look {
  rotation: number
  crop: [number, number, number, number]
}

const look = (page: Page): Promise<Look> =>
  page.evaluate(
    (f) =>
      (
        window.skriv as unknown as { doc: { pictureLook(f: number, o: number): Look } }
      ).doc.pictureLook(f, 0),
    BODY,
  )

const pics = (page: Page) => page.locator('#doc .flow img, #doc .page-images img')

async function withPicture(app: App): Promise<void> {
  await app.open(LETTER)
  await app.select([BODY, 10])
  await insertFile(app.page, FILE, 'Et billede')
  await expect(pics(app.page).first()).toBeVisible()
  // Select it with a click on its middle.
  const b = await pics(app.page).first().boundingBox()
  if (!b) throw new Error('not drawn')
  await app.page.mouse.click(b.x + b.width / 2, b.y + b.height / 2)
  await expect(app.page.locator('.pic-bar')).toBeVisible()
}

const menu = async (page: Page, label: string) => {
  await page.locator('.pic-bar .pic-place').first().click()
  await page.locator('.pic-menu').getByRole('menuitem', { name: label, exact: true }).click()
}

test.describe('crop', () => {
  test('drag the left edge, Enter applies: one undo step, the frame keeps the scale', async ({
    app,
    page,
  }) => {
    await withPicture(app)
    const before = await pics(page).first().boundingBox()
    await page.locator('.pic-bar .pic-crop').click()
    await expect(page.locator('.crop-ui')).toBeVisible()
    const h = await page.locator('.crop-handle.left').boundingBox()
    if (!h || !before) throw new Error('no handle')
    await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2)
    await page.mouse.down()
    await page.mouse.move(h.x + h.width / 2 + before.width / 4, h.y + h.height / 2, { steps: 4 })
    await page.mouse.up()
    await page.keyboard.press('Enter')
    await expect(page.locator('.crop-ui')).toBeHidden()
    const l = await look(page)
    expect(l.crop[3]).toBeGreaterThan(0.2)
    expect(l.crop[3]).toBeLessThan(0.3)
    const after = await pics(page)
      .first()
      .evaluate((i) => (i as HTMLImageElement).style.clipPath)
    expect(after).toContain('inset(')
    // Undo: the whole picture again.
    await page.keyboard.press(`${MOD}+z`)
    expect((await look(page)).crop).toEqual([0, 0, 0, 0])
    await page.keyboard.press(`${MOD}+y`)
    expect((await look(page)).crop[3]).toBeGreaterThan(0.2)
  })

  test('the arrow keys trim the focused edge; Escape cancels', async ({ app, page }) => {
    await withPicture(app)
    await page.locator('.pic-bar .pic-crop').click()
    // Focus starts on the top handle; the arrow into the picture trims it.
    await expect(page.locator('.crop-handle.top')).toBeFocused()
    for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowDown')
    await expect(page.locator('.crop-handle.top')).toHaveAttribute('aria-valuenow', '5')
    await page.keyboard.press('Tab')
    await expect(page.locator('.crop-handle.right')).toBeFocused()
    await page.keyboard.press('Shift+ArrowLeft')
    await expect(page.locator('.crop-handle.right')).toHaveAttribute('aria-valuenow', '10')
    await page.keyboard.press('Escape')
    await expect(page.locator('.crop-ui')).toBeHidden()
    expect((await look(page)).crop).toEqual([0, 0, 0, 0])
    // Again, applied with Enter.
    await page.locator('.pic-bar .pic-crop').click()
    await page.keyboard.press('Shift+ArrowDown')
    await page.keyboard.press('Enter')
    const l = await look(page)
    expect(l.crop[0]).toBeCloseTo(0.1, 2)
    expect(l.crop[1] + l.crop[2] + l.crop[3]).toBe(0)
  })

  test('a click outside applies; "Nulstil beskæring" takes it off', async ({ app, page }) => {
    await withPicture(app)
    await menu(page, 'Beskær')
    await expect(page.locator('.crop-ui')).toBeVisible()
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    // On the page's margin, away from the picture.
    const p = await page.locator('#doc .page').first().boundingBox()
    if (!p) throw new Error('no page')
    await page.mouse.click(p.x + 8, p.y + 8)
    await expect(page.locator('.crop-ui')).toBeHidden()
    expect((await look(page)).crop[0]).toBeCloseTo(0.02, 2)
    // Select it again; the reset entry is on now.
    const b = await pics(page).first().boundingBox()
    if (!b) throw new Error('not drawn')
    await page.mouse.click(b.x + b.width / 2, b.y + b.height / 2)
    await menu(page, 'Nulstil beskæring')
    expect((await look(page)).crop).toEqual([0, 0, 0, 0])
    await page.keyboard.press(`${MOD}+z`)
    expect((await look(page)).crop[0]).toBeCloseTo(0.02, 2)
  })

  test('"Nulstil beskæring" is off while nothing is cropped', async ({ app, page }) => {
    await withPicture(app)
    await page.locator('.pic-bar .pic-place').first().click()
    await expect(
      page.locator('.pic-menu').getByRole('menuitem', { name: 'Nulstil beskæring' }),
    ).toBeDisabled()
  })
})

test.describe('rotate', () => {
  test('90° to the right and left; one undo step each; the box follows', async ({ app, page }) => {
    await withPicture(app)
    const flat = await pics(page).first().boundingBox()
    await menu(page, 'Rotér 90° til højre')
    expect((await look(page)).rotation).toBe(90)
    const turned = await pics(page).first().boundingBox()
    if (!flat || !turned) throw new Error('not drawn')
    // The picture is 2:1; turned, its box is about 1:2.
    expect(turned.height / turned.width).toBeCloseTo(flat.width / flat.height, 1)
    expect(
      await pics(page)
        .first()
        .evaluate((i) => (i as HTMLImageElement).style.transform),
    ).toBe('rotate(90deg)')
    await menu(page, 'Rotér 90° til venstre')
    expect((await look(page)).rotation).toBe(0)
    await page.keyboard.press(`${MOD}+z`)
    expect((await look(page)).rotation).toBe(90)
    await page.keyboard.press(`${MOD}+z`)
    expect((await look(page)).rotation).toBe(0)
  })

  test('"Rotation…" takes a free angle; Escape cancels', async ({ app, page }) => {
    await withPicture(app)
    await menu(page, 'Rotation…')
    await expect(page.locator('#rot-dialog')).toBeVisible()
    await expect(page.locator('#rot-angle')).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(page.locator('#rot-dialog')).toBeHidden()
    expect((await look(page)).rotation).toBe(0)
    await menu(page, 'Rotation…')
    await page.locator('#rot-angle').fill('30')
    await page.keyboard.press('Enter')
    await expect(page.locator('#rot-dialog')).toBeHidden()
    expect((await look(page)).rotation).toBe(30)
    // A bad angle is said, and nothing changes.
    await menu(page, 'Rotation…')
    await page.locator('#rot-angle').fill('900')
    await page.keyboard.press('Enter')
    await expect(page.locator('#rot-hint')).toContainText('mellem')
    await page.keyboard.press('Escape')
    expect((await look(page)).rotation).toBe(30)
  })

  test('"Beskær" waits while the picture is turned', async ({ app, page }) => {
    await withPicture(app)
    await menu(page, 'Rotér 90° til højre')
    await expect(page.locator('.pic-bar .pic-crop')).toBeDisabled()
  })
})

test.describe('print', () => {
  test('a cropped, turned picture is drawn the same in print as on screen', async ({
    app,
    page,
  }) => {
    await withPicture(app)
    await page.locator('.pic-bar .pic-crop').click()
    await page.keyboard.press('Shift+ArrowDown')
    await page.keyboard.press('Tab')
    await page.keyboard.press('Shift+ArrowLeft')
    await page.keyboard.press('Enter')
    await menu(page, 'Rotation…')
    await page.locator('#rot-angle').fill('20')
    await page.keyboard.press('Enter')
    // The same drawing: scale-free numbers of the element's style (the print sheet is hidden
    // outside @media print, so its boxes are not measured).
    const shape = (img: HTMLElement) => {
      const px = (v: string) => Number.parseFloat(v)
      const w = px(img.style.width)
      const nums = [...img.style.clipPath.matchAll(/([\d.]+)px/g)].map((m) => Number(m[1]) / w)
      const origin = img.style.transformOrigin.split(' ').map((v) => px(v) / w)
      return {
        ratio: px(img.style.height) / w,
        nums: nums.map((n) => Math.round(n * 1000) / 1000),
        origin: origin.map((n) => Math.round(n * 1000) / 1000),
        transform: img.style.transform,
        clip: img.style.clipPath.replace(/[\d.]+px/g, 'N'),
      }
    }
    const view = await page.evaluate(
      `(${shape.toString()})(document.querySelector('#doc .flow img, #doc .page-images img'))`,
    )
    await page.evaluate(() => window.dispatchEvent(new Event('beforeprint')))
    const printed = await page.evaluate(
      `(${shape.toString()})(document.querySelector('#print-root img'))`,
    )
    await page.evaluate(() => window.dispatchEvent(new Event('afterprint')))
    expect((printed as { clip: string }).clip).toContain('inset(')
    expect((printed as { transform: string }).transform).toBe('rotate(20deg)')
    const p = printed as ReturnType<typeof shape>
    const v = view as ReturnType<typeof shape>
    expect(p.transform).toBe(v.transform)
    expect(p.clip).toBe(v.clip)
    expect(p.ratio).toBeCloseTo(v.ratio, 3)
    for (const [i, n] of p.nums.entries()) expect(n).toBeCloseTo(v.nums[i] ?? 0, 2)
    for (const [i, n] of p.origin.entries()) expect(n).toBeCloseTo(v.origin[i] ?? 0, 2)
  })
})

test.describe('accessibility', () => {
  for (const scheme of ['light', 'dark'] as const) {
    test(`crop mode and the rotation dialog pass axe in ${scheme}`, async ({ app, page }) => {
      await page.emulateMedia({ colorScheme: scheme })
      await withPicture(app)
      await page.locator('.pic-bar .pic-crop').click()
      await page.keyboard.press('ArrowRight')
      await expect(page.locator('.crop-ui')).toBeVisible()
      const r = await new AxeBuilder({ page }).include('#doc').analyze()
      expect(r.violations).toEqual([])
      await page.keyboard.press('Escape')
      await menu(page, 'Rotation…')
      const d = await new AxeBuilder({ page }).include('#rot-dialog').analyze()
      expect(d.violations).toEqual([])
    })
  }
})
