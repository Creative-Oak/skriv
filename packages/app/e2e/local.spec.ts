// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Local-first: edits are kept in the browser and survive a reload, the start
// screen lists what was opened, and "Ikke gemt" keeps meaning "not saved to
// the file". Every test runs in a fresh browser context, so the IndexedDB
// database starts empty.

import { App, expect, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
/** In the letter: the signature, a plain paragraph near the end. */
const SIGN = 15

/** Type at the end of the signature and wait until the browser copy has it. */
async function edit(app: App, text = ' – og videre'): Promise<string[]> {
  await app.open(LETTER)
  await app.caretAtEnd(SIGN)
  await app.page.keyboard.type(text)
  await expect(app.state).toHaveText('Ikke gemt')
  await expect(app.page.locator('#st-local')).toHaveText('Kopi i browseren')
  return app.texts()
}

test.describe('local-first', () => {
  test('edits are kept in the browser: reload, "Fortsæt", and they are back', async ({
    app,
    page,
  }) => {
    const edited = await edit(app)
    expect(edited[SIGN]).toBe('Byggesagsafdelingen – og videre')
    // "Ikke gemt" still means the file; the tooltip says the work is safe.
    await expect(page.locator('#state')).toHaveAttribute('title', /gemmes i browseren/)

    await app.start()
    await expect(page.locator('#resume')).toBeVisible()
    await expect(page.locator('#resume-btn')).toHaveText(`Fortsæt med ${LETTER}`)
    // Not opened by itself.
    await expect(page.locator('#doc')).toBeHidden()

    await page.locator('#resume-btn').click()
    await app.ready()
    expect(await app.texts()).toEqual(edited)
    await expect(app.state).toHaveText('Ikke gemt')
    await expect(page.locator('#title')).not.toHaveText('skriv')
    // It edits on from there.
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('!')
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen – og videre!')
  })

  test('structure and formatting come back too', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.press('Enter')
    await page.keyboard.type('Ny linje')
    await app.select([SIGN - 1, 0])
    await page.keyboard.press('Shift+End')
    await page.keyboard.press('ControlOrMeta+b')
    await expect(page.locator('#st-local')).toHaveText('Kopi i browseren')
    const edited = await app.texts()

    await app.start()
    await page.locator('#resume-btn').click()
    await app.ready()
    expect(await app.texts()).toEqual(edited)
    expect(await app.charState([SIGN - 1, 0], [SIGN - 1, 3])).toMatchObject({ bold: true })
  })

  test('the recent list shows the document, and opens it', async ({ app, page }) => {
    await app.open(LETTER)
    await app.kept()
    // Opened, not edited: listed, and nothing to continue.
    await expect(page.locator('#st-local')).toHaveText('')
    await app.start()
    const item = page.locator('#recent-list li')
    await expect(item).toHaveCount(1)
    await expect(item).toContainText(LETTER)
    await expect(item).toContainText(/Åbnet/)
    await expect(item).not.toContainText('Ikke gemt i filen')
    await expect(page.locator('#resume')).toBeHidden()

    await item.getByRole('button', { name: new RegExp(`^Åbn ${LETTER}`) }).click()
    await app.ready()
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen')
    await expect(app.state).toHaveText('Gemt')
    // Opening the same file again does not add an entry.
    await app.start()
    await expect(page.locator('#recent-list li')).toHaveCount(1)
  })

  test('an entry with edits the file lacks says so, and the list is above the samples', async ({
    app,
    page,
  }) => {
    await edit(app)
    await app.start()
    const item = page.locator('#recent-list li')
    await expect(item).toContainText('Ikke gemt i filen')
    await expect(item).toContainText(/Redigeret/)
    const recent = await page.locator('#recent').boundingBox()
    const samples = await page.locator('#samples').boundingBox()
    expect(recent && samples && recent.y < samples.y).toBe(true)
  })

  test('removing an entry: clean ones at once, unsaved ones after a confirmation', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.kept()
    await app.start()
    await expect(page.locator('#recent-list li')).toHaveCount(1)
    await page.getByRole('button', { name: `Fjern ${LETTER} fra listen` }).click()
    await expect(page.locator('#recent-list li')).toHaveCount(0)
    await expect(page.locator('#recent')).toBeHidden()
    await app.start()
    await expect(page.locator('#recent')).toBeHidden()

    await edit(app)
    await app.start()
    const remove = page.getByRole('button', { name: `Fjern ${LETTER} fra listen` })
    // The page's JavaScript is blocked while `confirm()` is open, and so is
    // the click that opened it: a click that is awaited before the dialog is
    // answered can wait for the answer that it is itself holding up. So the
    // answer is given by a handler, registered before the click, and the test
    // looks at what was asked afterwards.
    const asked: string[] = []
    const answer = (accept: boolean) =>
      page.once('dialog', (d) => {
        asked.push(d.message())
        void (accept ? d.accept() : d.dismiss())
      })
    // Say no: it stays.
    answer(false)
    await remove.click()
    await expect.poll(() => asked.length).toBe(1)
    expect(asked[0]).toContain('ikke er gemt i filen')
    await expect(page.locator('#recent-list li')).toHaveCount(1)
    // Say yes: it goes, and with it the offer to continue.
    answer(true)
    await remove.click()
    await expect.poll(() => asked.length).toBe(2)
    await expect(page.locator('#recent-list li')).toHaveCount(0)
    await expect(page.locator('#resume')).toBeHidden()
  })

  test('saving to the file resets "Ikke gemt i filen"', async ({
    app,
    page,
    context,
  }, testInfo) => {
    const edited = await edit(app)
    const downloading = page.waitForEvent('download')
    await page.locator('#save').click()
    const download = await downloading
    await expect(app.state).toHaveText('Gemt som download')
    // The browser copy no longer claims unsaved edits.
    await expect(page.locator('#st-local')).toHaveText('')
    await app.kept()
    await app.start()
    await expect(page.locator('#resume')).toBeHidden()
    const item = page.locator('#recent-list li')
    await expect(item).toHaveCount(1)
    await expect(item).not.toContainText('Ikke gemt i filen')

    // What the browser kept is the saved file: it opens with the edit, as saved.
    await item.getByRole('button', { name: /^Åbn / }).click()
    await app.ready()
    expect(await app.texts()).toEqual(edited)
    await expect(app.state).toHaveText('Gemt')

    // Editing on after the save is kept again, with the saved file as baseline.
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('!')
    await expect(app.state).toHaveText('Ikke gemt')
    await expect(page.locator('#st-local')).toHaveText('Kopi i browseren')
    await app.start()
    await expect(page.locator('#resume-btn')).toBeVisible()
    await page.locator('#resume-btn').click()
    await app.ready()
    expect((await app.texts())[SIGN]).toBe('Byggesagsafdelingen – og videre!')

    // And the file that was saved reads back with the edit.
    const file = testInfo.outputPath('saved.odt')
    await download.saveAs(file)
    const again = await context.newPage()
    await new App(again, app.input).start()
    await again.setInputFiles('#file', file)
    await again.waitForFunction(() => !!window.skriv && window.skriv.doc.pages.length > 0)
    expect(await again.evaluate(() => window.skriv.doc.text(15))).toBe(
      'Byggesagsafdelingen – og videre',
    )
  })

  test('editing on after a save in the same session: the saved file is the baseline, and a reload restores it', async ({
    app,
    page,
    context,
  }, testInfo) => {
    await edit(app)
    const first = page.waitForEvent('download')
    await page.locator('#save').click()
    await first
    await expect(app.state).toHaveText('Gemt som download')
    await app.kept()

    // Keep editing in the same session: more text, and a structural edit.
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' to')
    await page.keyboard.press('Enter')
    await page.keyboard.type('Ny linje')
    await expect(app.state).toHaveText('Ikke gemt')
    await expect(page.locator('#st-local')).toHaveText('Kopi i browseren')
    const edited = await app.texts()
    expect(edited[SIGN]).toBe('Byggesagsafdelingen – og videre to')
    expect(edited[SIGN + 1]).toBe('Ny linje')

    // Reload: the stored ODT is the saved file, the snapshot belongs to it.
    await app.start()
    await expect(page.locator('#resume-btn')).toBeVisible()
    await page.locator('#resume-btn').click()
    await app.ready()
    expect(await app.texts()).toEqual(edited)

    // A second save, and it reads back with everything.
    const second = page.waitForEvent('download')
    await page.locator('#save').click()
    const download = await second
    const file = testInfo.outputPath('second.odt')
    await download.saveAs(file)
    const again = await context.newPage()
    await new App(again, app.input).start()
    await again.setInputFiles('#file', file)
    await again.waitForFunction(() => !!window.skriv && window.skriv.doc.pages.length > 0)
    const texts = await again.evaluate(() =>
      window.skriv.doc.paras.map((_, i) => window.skriv.doc.text(i)),
    )
    expect(texts).toEqual(edited)
  })

  test('saving after a reload keeps the untouched parts and the restored edits', async ({
    app,
    page,
    context,
  }, testInfo) => {
    const edited = await edit(app)
    await app.start()
    await page.locator('#resume-btn').click()
    await app.ready()
    const downloading = page.waitForEvent('download')
    await page.locator('#save').click()
    const download = await downloading
    const file = testInfo.outputPath('restored.odt')
    await download.saveAs(file)
    const again = await context.newPage()
    await new App(again, app.input).start()
    await again.setInputFiles('#file', file)
    await again.waitForFunction(() => !!window.skriv && window.skriv.doc.pages.length > 0)
    const texts = await again.evaluate(() =>
      window.skriv.doc.paras.map((_, i) => window.skriv.doc.text(i)),
    )
    expect(texts).toEqual(edited)
  })

  test('a storage failure leaves editing alone and says so quietly', async ({ app, page }) => {
    await page.addInitScript(() => {
      IDBFactory.prototype.open = () => {
        throw new DOMException('no storage here', 'SecurityError')
      }
    })
    await app.open(LETTER)
    await expect(page.locator('#st-note')).toContainText('Browseren kan ikke gemme her')
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' virker stadig')
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen virker stadig')
    await expect(app.state).toHaveText('Ikke gemt')
    await expect(page.locator('#st-local')).toHaveText('Ingen kopi i browseren')
    await expect(page.locator('#state')).toHaveAttribute('title', /kan ikke gemmes i browseren/)
    // The start screen has no list, and works.
    await app.start()
    await expect(page.locator('#recent')).toBeHidden()
    await expect(page.locator('#welcome-open')).toBeVisible()
  })

  test('a write that fails later is a note, and typing carries on', async ({ app, page }) => {
    await app.open(LETTER)
    // The database opens; its writes are refused (a full disk).
    await page.evaluate(() => {
      IDBObjectStore.prototype.put = () => {
        throw new DOMException('full', 'QuotaExceededError')
      }
    })
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' mere')
    await expect(page.locator('#st-note')).toContainText('Browserens lager er fuldt')
    await expect(page.locator('#st-local')).toHaveText('Ingen kopi i browseren')
    await page.keyboard.type(' og mere')
    expect(await app.text(SIGN)).toBe('Byggesagsafdelingen mere og mere')
  })
})
