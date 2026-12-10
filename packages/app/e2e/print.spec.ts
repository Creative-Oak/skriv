// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Print and save as PDF: one sheet per skriv page, at the page's own size,
// with the text the engine placed. The PDF is Chromium's own print output
// (`page.pdf` uses the print CSS and fires `beforeprint`), checked with
// poppler's `pdfinfo` and `pdftotext`, and against LibreOffice's PDF of the
// same file where it is installed.

import { execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, MOD, test } from './fixtures'

const POPPLER = ['/opt/homebrew/bin', '/usr/local/bin', '/usr/bin']
const bin = (name: string) => POPPLER.map((d) => join(d, name)).find((p) => existsSync(p)) ?? name
const SOFFICE = '/Applications/LibreOffice.app/Contents/MacOS/soffice'

/** Every page's size in points, from `pdfinfo`. */
function pdfSizes(file: string, n: number): [number, number][] {
  const out = execFileSync(bin('pdfinfo'), ['-f', '1', '-l', `${n}`, file], { encoding: 'utf8' })
  return [...out.matchAll(/^Page\s+\d+ size:\s+([\d.]+) x ([\d.]+) pts/gm)].map((m) => [
    Number(m[1]),
    Number(m[2]),
  ])
}

function pdfPages(file: string): number {
  const out = execFileSync(bin('pdfinfo'), [file], { encoding: 'utf8' })
  return Number(/^Pages:\s+(\d+)/m.exec(out)?.[1])
}

function pdfText(file: string, page: number): string {
  return execFileSync(bin('pdftotext'), ['-f', `${page}`, '-l', `${page}`, file, '-'], {
    encoding: 'utf8',
  })
}

const squash = (s: string) => s.replace(/\s+/g, ' ').trim()

test.describe('print', () => {
  test.beforeEach(({ browserName }, info) => {
    test.skip(
      !/^chromium(-timing)?$/.test(info.project.name) || browserName !== 'chromium',
      'page.pdf needs Chromium',
    )
  })

  for (const name of [
    'danish-municipal-letter.odt',
    'landscape-page-in-the-middle.odt',
    'letterhead-letter-first-page.odt',
  ]) {
    test(`${name}: the PDF has skriv's pages, at their sizes`, async ({ app, page }, info) => {
      await app.open(name)
      const mine = await page.evaluate(() => ({
        sizes: window.skriv.doc.sizes,
        first: window.skriv.doc.text(0),
      }))
      const file = info.outputPath(`${name}.pdf`)
      writeFileSync(file, await page.pdf({ preferCSSPageSize: true, printBackground: true }))
      expect(pdfPages(file)).toBe(mine.sizes.length)
      const sizes = pdfSizes(file, mine.sizes.length)
      mine.sizes.forEach(([w, h], i) => {
        expect(sizes[i]?.[0]).toBeCloseTo(w, 0)
        expect(sizes[i]?.[1]).toBeCloseTo(h, 0)
      })
      // The first paragraph's opening words are on page 1 (a letterhead's
      // first paragraph may be a header line; the words come from the body).
      const words = squash(mine.first).split(' ').slice(0, 3).join(' ')
      expect(squash(pdfText(file, 1))).toContain(words)
      // Nothing of the app is on the paper.
      expect(pdfText(file, 1)).not.toContain('Fortryd')
      expect(pdfText(file, 1)).not.toContain('Formatér')

      // The container is gone again once printing is over (`afterprint`).
      await expect(page.locator('#print-root')).toHaveCount(0)

      if (existsSync(SOFFICE)) {
        const dir = mkdtempSync(join(tmpdir(), 'skriv-lo-'))
        execFileSync(
          SOFFICE,
          [
            `-env:UserInstallation=file://${dir}/profile`,
            '--headless',
            '--convert-to',
            'pdf',
            '--outdir',
            dir,
            join('public/samples', name),
          ],
          { timeout: 120_000 },
        )
        const lo = join(dir, name.replace(/\.odt$/, '.pdf'))
        const loSizes = pdfSizes(lo, pdfPages(lo))
        info.annotations.push({
          type: 'libreoffice',
          description: `skriv ${mine.sizes.length} pages, LibreOffice ${loSizes.length}; first ${sizes[0]?.join('x')} vs ${loSizes[0]?.join('x')}`,
        })
        // Page sizes are what the page styles say; the count follows the
        // engine's pagination (a known difference in a few files).
        expect(loSizes[0]?.[0]).toBeCloseTo(sizes[0]?.[0] as number, 0)
        expect(loSizes[0]?.[1]).toBeCloseTo(sizes[0]?.[1] as number, 0)
        expect(pdfPages(file)).toBe(loSizes.length)
      }
    })
  }

  test("the letter's footnote is printed at the foot of page 1", async ({ app, page }, info) => {
    await app.open('danish-municipal-letter.odt')
    const file = info.outputPath('footnote.pdf')
    writeFileSync(file, await page.pdf({ preferCSSPageSize: true, printBackground: true }))
    expect(squash(pdfText(file, 1))).toContain('Jf. byggelovens § 16.')
  })

  test('the landscape page prints landscape, in the middle', async ({ app, page }, info) => {
    await app.open('landscape-page-in-the-middle.odt')
    const file = info.outputPath('landscape.pdf')
    writeFileSync(file, await page.pdf({ preferCSSPageSize: true, printBackground: true }))
    const n = pdfPages(file)
    const sizes = pdfSizes(file, n)
    expect(sizes.some(([w, h]) => w > h)).toBe(true)
    expect(sizes.some(([w, h]) => w < h)).toBe(true)
    expect(readFileSync(file).length).toBeGreaterThan(1000)
  })

  test('Ctrl+P and Filer → Udskriv… print the page as drawn for print', async ({ app, page }) => {
    await app.open('danish-municipal-letter.odt')
    await page.evaluate(() => {
      const w = window as unknown as { printed: number; seen: number; kept: number }
      w.printed = 0
      w.seen = 0
      w.kept = 0
      window.print = () => {
        w.printed++
        // What window.print would print: the container, one box per page.
        w.seen = document.querySelectorAll('#print-root .print-page').length
        w.kept = document.querySelectorAll('#print-root .caret, #print-root .sq').length
      }
    })
    await page.keyboard.press(`${MOD}+p`)
    await expect
      .poll(() => page.evaluate(() => (window as never as { printed: number }).printed))
      .toBe(1)
    const pages = await page.evaluate(() => window.skriv.doc.pages.length)
    expect(await page.evaluate(() => (window as never as { seen: number }).seen)).toBe(pages)
    expect(await page.evaluate(() => (window as never as { kept: number }).kept)).toBe(0)

    await page.locator('#file-btn').click()
    const menu = page.locator('#file-menu')
    await expect(menu).toBeVisible()
    // The everyday ones; ODT and PDF are in the palette, reached by "Flere kommandoer…".
    await expect(menu.getByRole('menuitem')).toHaveText([
      /^Nyt dokument/,
      /^Åbn…/,
      /^Gem(Ctrl|⌘)/,
      'Gem som Word-dokument (.docx)',
      /^Udskriv…/,
      'Tastaturgenveje',
      /^Flere kommandoer…/,
    ])
    await page.keyboard.press('Escape')
    await app.command('Gem som PDF…')
    await expect(app.note).toContainText('Gem som PDF')
    await expect
      .poll(() => page.evaluate(() => (window as never as { printed: number }).printed))
      .toBe(2)
  })

  test('the Filer menu works from the keyboard', async ({ app, page }) => {
    await app.open('danish-municipal-letter.odt')
    await page.locator('#file-btn').focus()
    await page.keyboard.press('Enter')
    const menu = page.locator('#file-menu')
    await expect(menu).toBeVisible()
    await expect(menu.getByRole('menuitem', { name: 'Nyt dokument' })).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await expect(menu.getByRole('menuitem', { name: 'Åbn…' })).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await expect(menu.getByRole('menuitem', { name: 'Gem', exact: true })).toBeFocused()
    await page.keyboard.press('End')
    await expect(menu.getByRole('menuitem', { name: /Flere kommandoer/ })).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await expect(menu.getByRole('menuitem', { name: 'Nyt dokument' })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(menu).toBeHidden()
    await expect(page.locator('#file-btn')).toBeFocused()
  })

  test(
    'a 100-page letter prepares quickly and prints every page',
    { tag: '@timing' },
    async ({ app, page }, info) => {
      test.setTimeout(180_000)
      await app.open('large/letter-100.odt')
      const pages = await page.evaluate(() => window.skriv.doc.pages.length)
      expect(pages).toBeGreaterThan(50)
      const t0 = Date.now()
      const file = info.outputPath('letter-100.pdf')
      writeFileSync(file, await page.pdf({ preferCSSPageSize: true, printBackground: true }))
      const total = Date.now() - t0
      const prep = await page.evaluate(() => window.skriv.print.ms)
      info.annotations.push({
        type: 'timing',
        description: `${pages} pages: prepare ${Math.round(prep)} ms, whole page.pdf ${total} ms`,
      })
      expect(pdfPages(file)).toBe(pages)
      expect(prep).toBeLessThan(3000)
    },
  )
})
