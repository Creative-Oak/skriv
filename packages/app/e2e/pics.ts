// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Helpers for the picture specs: a PNG made on the spot, and Indsæt › Billede….

import { crc32, deflateSync } from 'node:zlib'
import type { Locator, Page } from '@playwright/test'
import { type App, expect } from './fixtures'

/** A PNG of `w` by `h` pixels (96 dpi: `w * 0.75` points wide). */
export function png(w: number, h: number, rgb = [200, 60, 60]): Buffer {
  const row = Buffer.alloc(1 + w * 3)
  for (let x = 0; x < w; x++) Buffer.from(x % 32 < 16 ? rgb : [240, 240, 240]).copy(row, 1 + x * 3)
  const raw = Buffer.concat(Array.from({ length: h }, () => row))
  const chunk = (type: string, data: Buffer) => {
    const len = Buffer.alloc(4)
    len.writeUInt32BE(data.length)
    const crc = Buffer.alloc(4)
    crc.writeUInt32BE(crc32(Buffer.concat([Buffer.from(type), data])))
    return Buffer.concat([len, Buffer.from(type), data, crc])
  }
  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(w, 0)
  ihdr.writeUInt32BE(h, 4)
  ihdr[8] = 8
  ihdr[9] = 2
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ])
}

export const FILE = { name: 'billede.png', mimeType: 'image/png', buffer: png(192, 96) }

/** Every drawn body or page-anchored picture in the open document. */
export const pics = (page: Page): Locator => page.locator('#doc .flow img, #doc .page-images img')

/** Page 1's points-per-CSS-pixel scale factor. */
export async function pointsPerPx(page: Page): Promise<number> {
  const box = await page.locator('#doc .pages .page').first().boundingBox()
  const w = await page.evaluate(() => window.skriv.doc.sizes[0]?.[0] ?? 595.28)
  return w / (box?.width ?? 1)
}

export async function sizeOf(el: Locator): Promise<{ w: number; h: number; x: number; y: number }> {
  const b = await el.boundingBox()
  if (!b) throw new Error('not drawn')
  return { w: b.width, h: b.height, x: b.x, y: b.y }
}

/**
 * Indsæt › Billede… with `file` through the file chooser.
 * When `alt === null`, leaves the alternative-text panel untouched (or absent if refused);
 * otherwise enters `alt` (or cancels if `''`) and waits for `#alt-editor` to close.
 */
export async function insertFile(
  page: Page,
  file: { name: string; mimeType: string; buffer: Buffer } = FILE,
  alt: string | null = '',
): Promise<void> {
  await page.locator('#insert-btn').click()
  const chooser = page.waitForEvent('filechooser')
  await page.locator('#insert-menu').getByRole('menuitem', { name: 'Billede…' }).click()
  await (await chooser).setFiles(file)
  if (alt === null) return
  await expect(page.locator('#alt-editor')).toBeVisible()
  if (alt) {
    await expect(page.locator('#alt-text')).toBeFocused()
    await page.keyboard.type(alt)
    await page.keyboard.press('ControlOrMeta+Enter')
  } else await page.locator('#alt-cancel').click()
  await expect(page.locator('#alt-editor')).toBeHidden()
}

/** Open the municipal letter, insert one picture in paragraph 3 with `alt`, and optionally click to select it. */
export async function withPicture(
  app: App,
  alt = 'Kort over Aarhus',
  select = false,
): Promise<Locator> {
  await app.open('danish-municipal-letter.odt')
  await app.select([3, 10])
  await insertFile(app.page, FILE, alt)
  const img = app.page.locator(`#doc .flow img[alt="${alt}"]`)
  await expect(img).toHaveCount(1)
  await expect.poll(() => img.evaluate((e: HTMLImageElement) => e.naturalWidth)).toBeGreaterThan(0)
  if (select) {
    const b = await sizeOf(img)
    await app.page.mouse.click(b.x + b.w / 2, b.y + b.h / 2)
    await expect(app.page.locator('.pic-bar')).toBeVisible()
  }
  return img
}
