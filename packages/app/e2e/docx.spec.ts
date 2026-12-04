// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Word documents (ADR 0011): a .docx opens through the file input, takes
// typing, saves as .docx (same format as opened) and opens again with the
// text in it; the File menu saves a copy in the other format.

import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { App, expect, MOD, test } from './fixtures'

const DOCX = fileURLToPath(
  new URL('../../../crates/docx/tests/fixtures/danish-municipal-letter.docx', import.meta.url),
)
const NAME = 'brev.docx'
const REVIEWED = fileURLToPath(
  new URL('../../../crates/docx/tests/fixtures/tracked-changes-two-authors.docx', import.meta.url),
)

test.describe('Word documents', () => {
  test('open a .docx, type, save as .docx, reopen: the text is there', async ({
    app,
    page,
    context,
  }, testInfo) => {
    await app.start()
    await page.setInputFiles('#file', {
      name: NAME,
      mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
      buffer: readFileSync(DOCX),
    })
    await app.ready()
    await expect(page.locator('#st-format')).toHaveText('Word-dokument (.docx)')
    const before = await app.texts()
    expect(before.join('\n')).toContain('Afgørelse om byggetilladelse')

    const para = await app.findPara()
    expect(para).toBeGreaterThan(-1)
    await app.caretAtEnd(para)
    await page.keyboard.type(' – skrevet i Word-filen æøå')
    await expect(app.state).toHaveText('Ikke gemt')
    const edited = await app.texts()
    expect(edited[para]).toMatch(/ – skrevet i Word-filen æøå$/)

    // Gem writes the format the file was opened in.
    const downloading = page.waitForEvent('download')
    await page.keyboard.press(`${MOD}+s`)
    const download = await downloading
    expect(download.suggestedFilename()).toBe(NAME)
    const file = testInfo.outputPath('saved.docx')
    await download.saveAs(file)
    const bytes = readFileSync(file)
    expect(bytes.subarray(0, 2).toString()).toBe('PK')

    const again = await context.newPage()
    await new App(again, app.input).start()
    await again.setInputFiles('#file', file)
    await again.waitForFunction(() => !!window.skriv && window.skriv.doc.pages.length > 0)
    const reopened = await again.evaluate(() =>
      window.skriv.doc.paras.map((_, i) => window.skriv.doc.text(i)),
    )
    expect(reopened[para]).toBe(edited[para])
    expect(reopened).toEqual(edited)
    await expect(again.locator('#st-format')).toHaveText('Word-dokument (.docx)')
  })

  test('a reviewed .docx lists its tracked changes under "Ikke vist" and keeps them on Gem', async ({
    app,
    page,
  }, testInfo) => {
    await app.start()
    await page.setInputFiles('#file', {
      name: 'svar.docx',
      mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
      buffer: readFileSync(REVIEWED),
    })
    await app.ready()
    await expect(page.locator('#st-omitted')).toContainText('registrerede ændringer')
    const para = await app.findPara()
    await app.caretAtEnd(para)
    await page.keyboard.type(' x')
    const downloading = page.waitForEvent('download')
    await page.keyboard.press(`${MOD}+s`)
    const file = testInfo.outputPath('reviewed.docx')
    await (await downloading).saveAs(file)
    // Zip entries are deflated: unpack to look at the changes.
    const { execFileSync } = await import('node:child_process')
    const xml = execFileSync('unzip', ['-p', file, 'word/document.xml']).toString()
    expect(xml.match(/<w:ins /g)?.length).toBe(3)
    expect(xml.match(/<w:del /g)?.length).toBe(3)
    expect(xml).toContain('w:author="Bo Jensen"')
  })

  test('the File menu saves a copy as Word or as ODT', async ({ app, page }) => {
    await app.open('danish-municipal-letter.odt')
    await expect(page.locator('#st-format')).toHaveText('ODF-tekst (.odt)')
    await page.locator('#file-btn').click()
    const docx = page.waitForEvent('download')
    await page.getByRole('menuitem', { name: 'Gem som Word-dokument (.docx)' }).click()
    const word = await docx
    expect(word.suggestedFilename()).toBe('danish-municipal-letter.docx')
    // The open file is still the ODT and still counts as unchanged.
    await expect(page.locator('#st-format')).toHaveText('ODF-tekst (.odt)')

    await page.locator('#file-btn').click()
    const odt = page.waitForEvent('download')
    await page.getByRole('menuitem', { name: 'Gem som ODT' }).click()
    expect((await odt).suggestedFilename()).toBe('danish-municipal-letter.odt')
  })
})
