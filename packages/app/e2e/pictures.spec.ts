// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Pictures: Indsæt › Billede, drag and drop, paste, select, resize, delete,
// alternative text, saving and the browser copy. Driven with real keyboard
// and mouse input where there is one; files through Playwright's file
// chooser, and drops and pastes as the events the browser makes.

import type { Page } from '@playwright/test'
import { expect, test, zipEntry, zipNames } from './fixtures'
import { FILE, insertFile, png, pointsPerPx, sizeOf, withPicture } from './pics'

const LETTER = 'danish-municipal-letter.odt'
/** In the letter: a long body paragraph. */
const BODY = 3
const NO_ALT = 'Billede uden alternativ tekst'

/** The pictures of the body, as the view draws them. */
const pictures = (page: Page) => page.locator('#doc .flow img')
const chooseFile = (page: Page, file = FILE) => insertFile(page, file, null)

/** Drag a handle of the selected picture by (dx, dy) screen pixels. */
async function drag(page: Page, corner: string, dx: number, dy: number, shift = false) {
  const b = await page.locator(`#doc .pic-handle.${corner}`).boundingBox()
  if (!b) throw new Error('no handle')
  const x = b.x + b.width / 2
  const y = b.y + b.height / 2
  await page.mouse.move(x, y)
  await page.mouse.down()
  if (shift) await page.keyboard.down('Shift')
  await page.mouse.move(x + dx / 2, y + dy / 2, { steps: 3 })
  await page.mouse.move(x + dx, y + dy, { steps: 3 })
  await page.mouse.up()
  if (shift) await page.keyboard.up('Shift')
}

test.describe('inserting', () => {
  test('Indsæt › Billede… puts the picture in the line at the caret, at its own size', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const before = await pictures(page).count()
    const len = (await app.text(BODY)).length
    await app.select([BODY, 10])
    await chooseFile(page)
    // The picture is one character; the caret is after it, and the picture is selected.
    await expect(pictures(page)).toHaveCount(before + 1)
    expect((await app.text(BODY)).length).toBe(len + 1)
    expect(await app.head()).toEqual([BODY, 11])
    const img = pictures(page).filter({ hasNot: page.locator('[alt^="x"]') })
    const mine = page.locator(`#doc .flow img[alt="${NO_ALT}"]`)
    await expect(mine).toHaveCount(1)
    await expect(page.locator('#doc .pic-frame')).toBeVisible()
    // 192 by 96 pixels at 96 dpi: 144 by 72 points.
    const k = await pointsPerPx(page)
    const s = await sizeOf(mine)
    expect(s.w * k).toBeCloseTo(144, 0)
    expect(s.h * k).toBeCloseTo(72, 0)
    await expect(app.state).toHaveText('Ikke gemt')
    expect(await img.count()).toBeGreaterThan(0)
    // The line makes room for it: the text after the picture is on the same line, lower.
    // The panel asks for the alternative text; Annullér leaves the picture without.
    await expect(page.locator('#alt-editor')).toBeVisible()
    await page.locator('#alt-cancel').click()
    await expect(page.locator('#alt-editor')).toBeHidden()
    await expect(mine).toHaveCount(1)
  })

  test('a picture wider than the text is scaled down to fit it', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([BODY, 0])
    await chooseFile(page, { ...FILE, buffer: png(1600, 400) })
    await page.keyboard.press('Escape')
    const mine = page.locator(`#doc .flow img[alt="${NO_ALT}"]`)
    await expect(mine).toHaveCount(1)
    const k = await pointsPerPx(page)
    const s = await sizeOf(mine)
    const text = await page.evaluate(() => {
      const [w] = window.skriv.doc.sizes[0] ?? [595.28]
      return w
    })
    expect(s.w * k).toBeLessThan(text - 100)
    expect(s.w / s.h).toBeCloseTo(4, 1)
  })

  test('dropping an image file on the page puts it in where it is dropped', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const where = await app.pointAt(BODY, 20)
    const dt = await page.evaluateHandle(async (b64) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))
      const d = new DataTransfer()
      d.items.add(new File([bytes], 'slap.png', { type: 'image/png' }))
      return d
    }, FILE.buffer.toString('base64'))
    await page.locator('#doc').dispatchEvent('dragenter', { dataTransfer: dt })
    await expect(page.locator('#drop')).toContainText('Slip billedet for at sætte det ind')
    await page.locator('#doc').dispatchEvent('drop', {
      dataTransfer: dt,
      clientX: where.x,
      clientY: where.y,
    })
    await expect(page.locator(`#doc .flow img[alt="${NO_ALT}"]`)).toHaveCount(1)
    expect((await app.head())[0]).toBe(BODY)
    // Not opened as a document.
    await expect(page.locator('#error')).toBeHidden()
    await expect(page.locator('#alt-editor')).toBeVisible()
  })

  test('pasting an image puts it in at the caret', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([BODY, 5])
    const text = await app.text(BODY)
    await page.evaluate((b64) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))
      const dt = new DataTransfer()
      dt.items.add(new File([bytes], 'image.png', { type: 'image/png' }))
      // A copied picture often comes with an <img> in HTML: the file wins.
      dt.setData('text/html', '<img src="https://example.org/x.png">')
      window.skriv.editing.host.flowEl.dispatchEvent(
        new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }),
      )
    }, FILE.buffer.toString('base64'))
    await expect(page.locator(`#doc .flow img[alt="${NO_ALT}"]`)).toHaveCount(1)
    expect((await app.text(BODY)).length).toBe(text.length + 1)
    expect(await app.head()).toEqual([BODY, 6])
  })

  test('other files and files over 20 MB are refused in Danish, and nothing is inserted', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.select([BODY, 5])
    const before = await pictures(page).count()
    await chooseFile(page, {
      name: 'noter.txt',
      mimeType: 'text/plain',
      buffer: Buffer.from('hej'),
    })
    await expect(app.note).toContainText('«noter.txt» er ikke et billede')
    // A name and type that say picture over bytes that are not one: the core says no.
    await chooseFile(page, {
      name: 'falsk.png',
      mimeType: 'image/png',
      buffer: Buffer.from('hej'),
    })
    await expect(app.note).toContainText('Filen er ikke et billede')
    await chooseFile(page, {
      name: 'stort.png',
      mimeType: 'image/png',
      buffer: Buffer.alloc(21 * 1024 * 1024),
    })
    await expect(app.note).toContainText('«stort.png» er for stort')
    await expect(pictures(page)).toHaveCount(before)
    await expect(page.locator('#alt-editor')).toBeHidden()
    await expect(app.state).toHaveText('Gemt')
  })

  test('undo takes the picture out in one step, redo puts it back', async ({ app, page }) => {
    await app.open(LETTER)
    const before = await pictures(page).count()
    const text = await app.text(BODY)
    await app.select([BODY, 10])
    await insertFile(page)
    await expect(pictures(page)).toHaveCount(before + 1)
    await app.undo.click()
    await expect(pictures(page)).toHaveCount(before)
    expect(await app.text(BODY)).toBe(text)
    await app.redo.click()
    await expect(pictures(page)).toHaveCount(before + 1)
  })
})

test.describe('selecting, resizing, deleting', () => {
  test('a click selects the picture, with a frame and four handles; a click elsewhere leaves it', async ({
    app,
    page,
  }) => {
    const img = await withPicture(app)
    // Nothing is selected until the caret leaves: Escape, then click.
    await page.keyboard.press('ArrowRight')
    await expect(page.locator('#doc .pic-frame')).toBeHidden()
    const b = await sizeOf(img)
    await page.mouse.click(b.x + b.w / 2, b.y + b.h / 2)
    const frame = page.locator('#doc .pic-frame')
    await expect(frame).toBeVisible()
    await expect(page.locator('#doc .pic-handle')).toHaveCount(4)
    const f = await sizeOf(frame)
    expect(Math.abs(f.w - b.w)).toBeLessThan(2)
    expect(Math.abs(f.h - b.h)).toBeLessThan(2)
    await expect(page.locator('#announce')).toContainText('Billede markeret: Kort over Aarhus')
    // Text click: back to a caret.
    await app.pointAt(BODY, 2)
    const t = await app.pointAt(BODY, 2)
    await page.mouse.click(t.x, t.y)
    await expect(frame).toBeHidden()
  })

  test('dragging a corner handle resizes it keeping the aspect ratio: one undo step', async ({
    app,
    page,
  }) => {
    const img = await withPicture(app)
    const before = await sizeOf(img)
    await page.mouse.click(before.x + before.w / 2, before.y + before.h / 2)
    await expect(page.locator('#doc .pic-frame')).toBeVisible()
    await drag(page, 'se', 60, 10)
    await expect.poll(async () => (await sizeOf(img)).w).toBeGreaterThan(before.w + 50)
    const after = await sizeOf(img)
    expect(after.w / after.h).toBeCloseTo(before.w / before.h, 1)
    // Still selected, with the frame round the new size.
    const f = await sizeOf(page.locator('#doc .pic-frame'))
    expect(Math.abs(f.w - after.w)).toBeLessThan(3)
    await app.undo.click()
    await expect.poll(async () => Math.abs((await sizeOf(img)).w - before.w)).toBeLessThan(1)
    await app.redo.click()
    await expect.poll(async () => (await sizeOf(img)).w).toBeGreaterThan(before.w + 50)
    // The corner on the other side: it gets smaller.
    await page.mouse.click(after.x + after.w / 2, after.y + after.h / 2)
    await drag(page, 'nw', 40, 0)
    await expect.poll(async () => (await sizeOf(img)).w).toBeLessThan(after.w - 30)
  })

  test('Shift while dragging frees the aspect ratio', async ({ app, page }) => {
    const img = await withPicture(app)
    const before = await sizeOf(img)
    await page.mouse.click(before.x + before.w / 2, before.y + before.h / 2)
    await drag(page, 'se', 50, 0, true)
    await expect.poll(async () => (await sizeOf(img)).w).toBeGreaterThan(before.w + 40)
    expect(Math.abs((await sizeOf(img)).h - before.h)).toBeLessThan(2)
  })

  test('Delete removes the selected picture, undo brings it back', async ({ app, page }) => {
    const img = await withPicture(app)
    const text = await app.text(BODY)
    const b = await sizeOf(img)
    await page.mouse.click(b.x + b.w / 2, b.y + b.h / 2)
    await page.keyboard.press('Delete')
    await expect(img).toHaveCount(0)
    await expect(page.locator('#doc .pic-frame')).toBeHidden()
    expect((await app.text(BODY)).length).toBe(text.length - 1)
    await app.undo.click()
    await expect(img).toHaveCount(1)
    // Backspace too.
    const c = await sizeOf(img)
    await page.mouse.click(c.x + c.w / 2, c.y + c.h / 2)
    await page.keyboard.press('Backspace')
    await expect(img).toHaveCount(0)
  })

  test('the arrow keys move the caret off the picture; Shift+Left from after it selects it', async ({
    app,
    page,
  }) => {
    const img = await withPicture(app)
    const frame = page.locator('#doc .pic-frame')
    await expect(frame).toBeVisible()
    // Selected after the insertion: Left puts the caret before it, Right after it.
    await page.keyboard.press('ArrowLeft')
    await expect(frame).toBeHidden()
    expect(await app.head()).toEqual([BODY, 10])
    await page.keyboard.press('ArrowRight')
    expect(await app.head()).toEqual([BODY, 11])
    await expect(frame).toBeHidden()
    await page.keyboard.press('Shift+ArrowLeft')
    await expect(frame).toBeVisible()
    expect(await app.anchor()).toEqual([BODY, 11])
    expect(await app.head()).toEqual([BODY, 10])
    // Escape leaves it with the caret after it.
    await page.keyboard.press('Escape')
    await expect(frame).toBeHidden()
    expect(await app.head()).toEqual([BODY, 11])
    await expect(img).toHaveCount(1)
  })
})

test.describe('alternative text', () => {
  test('is asked for on insertion and exposed as the picture’s accessible name', async ({
    app,
    page,
  }) => {
    await withPicture(app, 'Kort over Aarhus')
    await expect(page.getByRole('img', { name: 'Kort over Aarhus' })).toHaveCount(1)
  })

  test('a picture without alternative text is announced as having none', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([BODY, 3])
    await insertFile(page)
    await expect(page.getByRole('img', { name: NO_ALT })).toHaveCount(1)
  })

  test('Indsæt › Alternativ tekst… edits it (one undo step), and is off with no picture selected', async ({
    app,
    page,
  }) => {
    const img = await withPicture(app, 'Første')
    await app.pointAt(BODY, 2)
    const off = await app.paletteHit('Alternativ tekst')
    await expect(off).toHaveAttribute('aria-disabled', 'true')
    await expect(off).toContainText('Markér et billede først')
    await page.keyboard.press('Escape')
    const b = await sizeOf(img)
    await page.mouse.click(b.x + b.w / 2, b.y + b.h / 2)
    await app.command('Alternativ tekst')
    await expect(page.locator('#alt-editor')).toBeVisible()
    await expect(page.locator('#alt-text')).toHaveValue('Første')
    await page.locator('#alt-text').fill('Anden <b>tekst</b> & mere')
    await page.locator('#alt-save').click()
    await expect(page.locator('#alt-editor')).toBeHidden()
    // The text is the label as typed, never markup.
    await expect(page.locator('#doc .flow img[alt="Anden <b>tekst</b> & mere"]')).toHaveCount(1)
    expect(await page.locator('#doc .flow b').count()).toBe(0)
    await app.undo.click()
    await expect(page.locator('#doc .flow img[alt="Første"]')).toHaveCount(1)
    // Emptied: announced as having none.
    await page.mouse.click(b.x + b.w / 2, b.y + b.h / 2)
    await app.command('Alternativ tekst')
    await page.locator('#alt-text').fill('')
    await page.locator('#alt-save').click()
    await expect(page.getByRole('img', { name: NO_ALT })).toHaveCount(1)
  })

  test('Indsæt › Billedstørrelse… sets the size in cm from the keyboard, keeping the aspect', async ({
    app,
    page,
  }) => {
    const img = await withPicture(app, 'Første')
    const b = await sizeOf(img)
    await page.mouse.click(b.x + b.w / 2, b.y + b.h / 2)
    await app.command('Billedstørrelse')
    const w = page.locator('#pic-w')
    const h = page.locator('#pic-h')
    await expect(w).toBeFocused()
    const w0 = Number(await w.inputValue())
    const h0 = Number(await h.inputValue())
    expect(w0).toBeGreaterThan(0)
    // The picture is twice as wide as it is high: the height follows.
    await w.fill(`${w0 * 2}`)
    await expect(h).toHaveValue(`${Math.round(h0 * 2 * 100) / 100}`)
    await page.keyboard.press('Enter')
    await expect(page.locator('#alt-editor')).toBeHidden()
    await expect.poll(async () => (await sizeOf(img)).w).toBeGreaterThan(b.w * 1.9)
    const big = await sizeOf(img)
    expect(Math.abs(big.w / big.h - b.w / b.h)).toBeLessThan(0.02)
    // The text was not touched: one undo step takes the size back.
    await expect(page.locator('#doc .flow img[alt="Første"]')).toHaveCount(1)
    await app.undo.click()
    await expect.poll(async () => (await sizeOf(img)).w).toBeLessThan(b.w * 1.1)

    // Without "Bevar forholdet" each side is its own; nonsense is refused.
    await page.mouse.click(b.x + b.w / 2, b.y + b.h / 2)
    await app.command('Billedstørrelse')
    await page.getByLabel('Bevar forholdet').uncheck()
    await h.fill('0')
    await page.keyboard.press('Enter')
    await expect(page.locator('#alt-editor')).toBeVisible()
    await expect(h).toBeFocused()
    await h.fill(`${h0 * 2}`)
    await expect(w).toHaveValue(`${w0}`)
    await page.keyboard.press('Enter')
    await expect(page.locator('#alt-editor')).toBeHidden()
    await expect.poll(async () => (await sizeOf(img)).h).toBeGreaterThan(b.h * 1.9)
    expect(Math.abs((await sizeOf(img)).w - b.w)).toBeLessThan(2)
  })
})

test.describe('keeping it', () => {
  test('Gem writes an ODT that opens again with the picture, its size and its alt text', async ({
    app,
    page,
  }, testInfo) => {
    const img = await withPicture(app)
    const b = await sizeOf(img)
    await page.mouse.click(b.x + b.w / 2, b.y + b.h / 2)
    await drag(page, 'se', 40, 0)
    await expect.poll(async () => (await sizeOf(img)).w).toBeGreaterThan(b.w + 30)
    const size = await sizeOf(img)
    const file = await app.saveDownload(testInfo, 'with-picture.odt')
    await expect(app.state).toHaveText('Gemt som download')

    // The package: the picture's part and its manifest entry.
    const part = zipNames(file).find((n) => /^Pictures\/[0-9a-f]{32}\.png$/.test(n))
    expect(part).toBeTruthy()
    expect(zipEntry(file, 'META-INF/manifest.xml')).toContain(
      `manifest:full-path="${part}" manifest:media-type="image/png"`,
    )
    expect(zipEntry(file, 'content.xml')).toContain('<svg:desc>Kort over Aarhus</svg:desc>')

    const other = await app.reopenFile(file)
    const back = other.page.locator('#doc .flow img[alt="Kort over Aarhus"]')
    await expect(back).toHaveCount(1)
    await expect.poll(() => back.evaluate((e: HTMLImageElement) => e.naturalWidth)).toBe(192)
    const s = await sizeOf(back)
    expect(Math.abs(s.w - size.w)).toBeLessThan(1.5)
  })

  test('a reload brings the picture back from the browser copy', async ({
    app,
    page,
  }, testInfo) => {
    await withPicture(app)
    await expect(page.locator('#st-local')).toHaveText('Kopi i browseren')
    await app.resume()
    const back = page.locator('#doc .flow img[alt="Kort over Aarhus"]')
    await expect(back).toHaveCount(1)
    // Its bytes came back too: the browser draws it.
    await expect.poll(() => back.evaluate((e: HTMLImageElement) => e.naturalWidth)).toBe(192)
    // And it saves from there.
    await app.saveDownload(testInfo, 'resumed-picture.odt')
    await expect(app.state).toHaveText('Gemt som download')
  })
})

test.describe('accessibility', () => {
  test('axe finds nothing with a picture selected and the alt panel open', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.select([BODY, 3])
    await chooseFile(page)
    await expect(page.locator('#alt-editor')).toBeVisible()
    await app.audit('the alt panel')
    await page.locator('#alt-cancel').click()
    await expect(page.locator('#doc .pic-frame')).toBeVisible()
    await app.audit('a selected picture without alternative text')
    await page.locator('#insert-btn').click()
    await expect(page.locator('#insert-menu')).toBeVisible()
    await app.audit('the Indsæt menu')
  })
})
