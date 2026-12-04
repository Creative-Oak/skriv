// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Helpers for the picture specs: a PNG made on the spot, and Indsæt › Billede….

import { crc32, deflateSync } from 'node:zlib'
import type { Page } from '@playwright/test'
import { expect } from './fixtures'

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

/** Indsæt › Billede… with a file through the file chooser; the alternative text panel is left. */
export async function insertFile(page: Page, file = FILE, alt = ''): Promise<void> {
  await page.locator('#insert-btn').click()
  const chooser = page.waitForEvent('filechooser')
  await page.locator('#insert-menu').getByRole('menuitem', { name: 'Billede…' }).click()
  await (await chooser).setFiles(file)
  await expect(page.locator('#alt-editor')).toBeVisible()
  if (alt) {
    await page.keyboard.type(alt)
    await page.keyboard.press('ControlOrMeta+Enter')
  } else await page.locator('#alt-cancel').click()
  await expect(page.locator('#alt-editor')).toBeHidden()
}
