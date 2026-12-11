// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The clipboard keeps structure and formatting: what copy puts on it, what
// paste takes from skriv's own blocks, HTML from LibreOffice, Word, Google
// Docs and the web, and plain text. Paste is driven with synthetic
// ClipboardEvents (the system clipboard isn't reachable from tests).

import { readFileSync } from 'node:fs'
import { type App, type Blk, expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
const fixture = (name: string) =>
  readFileSync(new URL(`./fixtures/clipboard/${name}`, import.meta.url), 'utf8')

const text = (b: Blk) => (b.runs ?? []).map((r) => r.text).join('')

/** A block as one line: `h1 Title`, `ul1 Item`, `p Plain [b fed] [i kursiv]`, `table 2x2`. */
function line(b: Blk): string {
  if (b.table) return `table ${b.table.length}x${Math.max(...b.table.map((r) => r.length))}`
  const kind = b.heading
    ? `h${b.heading}`
    : b.list
      ? `${b.list.ordered ? 'ol' : 'ul'}${b.list.level}`
      : 'p'
  const runs = (b.runs ?? [])
    .map((r) => {
      const f = [r.b && 'b', r.i && 'i', r.u && 'u', r.color].filter(Boolean).join('')
      return f ? `[${f} ${r.text}]` : r.text
    })
    .join('')
  return `${kind} ${runs}`
}

const lines = (blocks: Blk[]) => blocks.map(line)

/** A new empty paragraph after the last one, with the caret in it; its index. */
async function emptyEnd(app: App): Promise<number> {
  const last = (await app.paraCount()) - 1
  await app.caretAtEnd(last)
  await app.page.keyboard.press('Enter')
  const n = (await app.paraCount()) - 1
  await app.select([n, 0])
  return n
}

const SOURCES: [name: string, file: string, expected: string[]][] = [
  [
    'LibreOffice',
    'libreoffice.html',
    [
      'h1 Mødereferat',
      'p Dette er en [b fed], en [i kursiv] og en [u understreget] tekst.',
      'p Ny linje i samme afsnit.',
      'h2 Punkter',
      'ul0 Første punkt',
      'ul1 Underpunkt',
      'ul0 Andet punkt',
      'ol0 Ét',
      'ol0 To',
      'table 2x2',
      'p [#cc0000 Rød tekst]',
    ],
  ],
  [
    'Word (desktop)',
    'word.html',
    [
      'h1 Mødereferat',
      'p Dette er en [b fed], en [i kursiv] og en [u understreget] tekst. Endnu en [#c00000 rød] del.',
      'ul0 Første punkt',
      'ul1 Underpunkt',
      'ol0 Nummereret',
      'table 2x2',
    ],
  ],
  [
    'Word (web)',
    'word-online.html',
    [
      'h1 Mødereferat',
      'p Dette er en [b fed], en [i kursiv][u  understreget]',
      'ul0 Første punkt',
      'ul0 Underpunkt',
      'ol0 Nummereret',
    ],
  ],
  [
    'Google Docs',
    'google-docs.html',
    [
      'h1 Mødereferat',
      'p Dette er en [b fed], en [i kursiv][u  understreget]',
      'ul0 Første punkt',
      'ul1 Underpunkt',
      'ol0 Nummereret',
      'table 2x2',
    ],
  ],
  [
    'a web page',
    'web-page.html',
    [
      'h2 Overskrift [i to]',
      'p En [b vigtig] sætning med et link og et billede i midten.',
      'p Tekst direkte i en div',
      'p efter et linjeskift',
      'p Farvet [#0070c0 blå] og sort tekst. Stor',
      'p linje et',
      'p linje to',
      'p Layout i én celle',
    ],
  ],
]

test.describe('HTML from other applications maps to blocks', () => {
  for (const [name, file, expected] of SOURCES) {
    test(`${name}`, async ({ app, page }) => {
      await app.open(LETTER)
      const blocks = await page.evaluate(
        (h) => window.skriv.clipboard.htmlToBlocks(h),
        fixture(file),
      )
      expect(lines(blocks)).toEqual(expected)
    })
  }

  test('tables keep their rows and cells, and header cells are bold', async ({ app, page }) => {
    await app.open(LETTER)
    for (const file of ['libreoffice.html', 'word.html', 'google-docs.html']) {
      const blocks = await page.evaluate(
        (h) => window.skriv.clipboard.htmlToBlocks(h),
        fixture(file),
      )
      const table = blocks.find((b) => b.table)?.table
      expect(
        table?.map((r) => r.map((c) => c.map(text).join(' '))),
        file,
      ).toEqual([
        ['Navn', 'Alder'],
        ['Anne', '42'],
      ])
      expect(table?.[0]?.[0]?.[0]?.runs?.[0]?.b, file).toBe(true)
      expect(table?.[1]?.[0]?.[0]?.runs?.[0]?.b, file).toBeFalsy()
    }
  })

  test('nothing in the HTML runs, loads or reaches the page', async ({ app, page }) => {
    await app.open(LETTER)
    const before = await page.evaluate(
      () => document.querySelectorAll('script, img, iframe').length,
    )
    await emptyEnd(app)
    await app.paste({ html: fixture('web-page.html'), text: 'x' })
    expect(await page.evaluate(() => (window as unknown as { __pwned?: boolean }).__pwned)).toBe(
      undefined,
    )
    expect(await page.evaluate(() => document.querySelectorAll('script, img, iframe').length)).toBe(
      before,
    )
    const texts = (await app.texts()).join('\n')
    expect(texts).not.toContain('Skjult')
    expect(texts).not.toContain('pwned')
    expect(texts).not.toContain('Forside')
  })
})

test.describe('paste', () => {
  for (const [name, file, expected] of SOURCES) {
    test(`${name}: lands as paragraphs, headings, lists and a table`, async ({ app }) => {
      await app.open(LETTER)
      const n = await emptyEnd(app)
      const before = await app.texts()
      await app.paste({ html: fixture(file), text: 'unformatted fallback' })
      const blocks = await app.blocks(n)
      // The same blocks, as the document holds them now (styles resolved by the core).
      // (A table that ends the paste leaves an empty paragraph to type in.)
      if (
        blocks.length > 0 &&
        !blocks[blocks.length - 1]?.runs?.length &&
        expected.at(-1)?.startsWith('table')
      )
        blocks.pop()
      expect(blocks.map((b) => (b.table ? 'table' : text(b)))).toEqual(
        expected.map((l) => (l.startsWith('table') ? 'table' : stripLine(l))),
      )
      expect(blocks.filter((b) => b.heading).map((b) => b.heading)).toEqual(
        expected.filter((l) => /^h\d/.test(l)).map((l) => Number(l[1])),
      )
      expect(blocks.filter((b) => b.list).length).toBe(
        expected.filter((l) => /^(ul|ol)\d/.test(l)).length,
      )
      if (expected.some((l) => l.startsWith('table')))
        expect(blocks.some((b) => b.table)).toBe(true)
      expect(blocks.some((b) => b.runs?.some((r) => r.b))).toBe(
        expected.some((l) => l.includes('[b')),
      )
      // One undo takes the whole paste away.
      await app.page.keyboard.press(`${MOD}+z`)
      expect(await app.texts()).toEqual(before)
    })
  }
})

/** The text of a `line()`: the runs without their brackets. */
function stripLine(l: string): string {
  return l
    .slice(l.indexOf(' ') + 1)
    .replace(/\[[^ \]]* /g, '')
    .replace(/\]/g, '')
}

test.describe('copy and paste inside skriv', () => {
  test('cut without a writable clipboard keeps the selection intact', async ({ app, page }) => {
    await app.open(LETTER)
    await app.select([15, 4], [15, 0])
    await page.evaluate(() => {
      window.skriv.editing.host.flowEl.dispatchEvent(
        new ClipboardEvent('cut', { bubbles: true, cancelable: true }),
      )
    })
    expect(await app.text(15)).toBe('Byggesagsafdelingen')
    expect(await app.head()).toEqual([15, 4])
    expect(await app.anchor()).toEqual([15, 0])
  })

  test('deleting the first of two identical letters keeps the second letter’s formatting', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const flat = await emptyEnd(app)
    await app.paste({ html: '<p>a<b>a</b></p>', text: 'aa' })
    await app.select([flat, 1])
    await page.keyboard.press('Backspace')
    expect(await app.text(flat)).toBe('a')
    expect(lines(await app.blocks(flat))).toEqual(['p [b a]'])
    expect(await app.head()).toEqual([flat, 0])
  })

  test('a formatted range is copied as text, HTML and skriv blocks', async ({ app }) => {
    await app.open(LETTER)
    const p = await app.findPara(60)
    await app.select([p, 10], [p, 2])
    await app.page.keyboard.press(`${MOD}+b`)
    await app.select([p, 6], [p, 3])
    await app.page.keyboard.press(`${MOD}+i`)
    await app.select([p + 1, 4], [p, 0])
    const { text: plain, html, skriv } = await app.copy()
    expect(plain.split('\n')).toHaveLength(2)
    expect(html).toContain('data-skriv=')
    expect(html).toMatch(/<b>.*<\/b>/)
    expect(html).toMatch(/<i>/)
    expect(html).toMatch(/<p>/)
    expect(html).not.toContain('<script')
    const blocks = JSON.parse(skriv) as Blk[]
    expect(blocks).toHaveLength(2)
    expect(blocks[0]?.runs?.some((r) => r.b)).toBe(true)
    expect(blocks[0]?.runs?.some((r) => r.i)).toBe(true)
  })

  test('paste elsewhere keeps the formatting and the list', async ({ app }) => {
    await app.open(LETTER)
    const p = await app.findPara(60)
    await app.select([p, 10], [p, 2])
    await app.page.keyboard.press(`${MOD}+b`)
    await app.bullets.click()
    await app.select([p, await app.page.evaluate((i) => window.skriv.doc.length(i), p)], [p, 0])
    const clip = await app.copy()
    expect(clip.html).toMatch(/<ul>\s*<li>/)

    // Each way the formatting can arrive: the private flavour, the HTML with
    // `data-skriv`, and the same HTML as a foreign application would give it.
    const foreign = clip.html.replace(/ data-skriv="[^"]*"/, '')
    expect(foreign).not.toContain('data-skriv')
    const ways: [string, { text: string; html?: string; skriv?: string }][] = [
      ['skriv flavour', { text: clip.text, html: clip.html, skriv: clip.skriv }],
      ['data-skriv in the HTML', { text: clip.text, html: clip.html }],
      ['HTML only', { text: clip.text, html: foreign }],
    ]
    for (const [way, data] of ways) {
      await app.open(LETTER)
      const q = await app.findPara(60)
      await app.select([q, 10], [q, 2])
      await app.page.keyboard.press(`${MOD}+b`)
      await app.bullets.click()
      const n = await emptyEnd(app)
      const before = await app.texts()
      await app.paste(data)
      const blocks = await app.blocks(n)
      expect(blocks[0]?.list, way).toBeTruthy()
      expect(text(blocks[0] as Blk), way).toBe(clip.text)
      expect(
        blocks[0]?.runs?.some((r) => r.b),
        way,
      ).toBe(true)
      expect(await app.page.evaluate((i) => window.skriv.doc.listKind(i), n), way).toBe('bullet')
      await app.page.keyboard.press(`${MOD}+z`)
      expect(await app.texts(), way).toEqual(before)
    }
  })

  test('cut puts the same on the clipboard and removes the selection', async ({ app }) => {
    await app.open(LETTER)
    const p = await app.findPara(60)
    const was = await app.text(p)
    await app.select([p, 8], [p, 2])
    await app.page.keyboard.press(`${MOD}+b`)
    const clip = await app.copy(true)
    expect(clip.html).toContain('<b>')
    expect(await app.text(p)).toBe(
      [...was]
        .slice(0, 2)
        .concat([...was].slice(8))
        .join(''),
    )
    await app.page.keyboard.press(`${MOD}+z`)
    expect(await app.text(p)).toBe(was)
  })

  test('a selection spanning paragraphs is replaced in one undo step', async ({ app }) => {
    await app.open(LETTER)
    const p = await app.findPara(60)
    const before = await app.texts()
    await app.select([p + 1, 3], [p, 5])
    await app.paste({ html: '<p>ét</p><h2>to</h2><p>tre <b>fed</b></p>', text: 'ét\nto\ntre fed' })
    const after = await app.texts()
    expect(after[p]?.endsWith('ét')).toBe(true)
    expect(after[p + 1]).toBe('to')
    expect(after[p + 2]?.startsWith('tre fed')).toBe(true)
    expect((await app.blocks(p))[1]?.heading).toBe(2)
    await app.page.keyboard.press(`${MOD}+z`)
    expect(await app.texts()).toEqual(before)
  })
})

test.describe('shift paste', () => {
  test('Shift+Ctrl/Cmd+V pastes plain text, no matter what else is there', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const n = await emptyEnd(app)
    await page.evaluate(() =>
      (document.activeElement ?? window.skriv.editing.host.flowEl).dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'V',
          code: 'KeyV',
          ctrlKey: true,
          metaKey: true,
          shiftKey: true,
          bubbles: true,
        }),
      ),
    )
    await app.paste({
      html: '<h1>Stor</h1><p><b>fed</b> tekst</p><ul><li>punkt</li></ul>',
      text: 'Stor\nfed tekst\npunkt',
    })
    expect((await app.texts()).slice(n)).toEqual(['Stor', 'fed tekst', 'punkt'])
    const blocks = await app.blocks(n)
    expect(blocks.every((b) => !b.heading && !b.list)).toBe(true)
    expect(blocks.every((b) => b.runs?.every((r) => !r.b))).toBe(true)
    await page.keyboard.press(`${MOD}+Shift+v`)
    await app.paste({ html: '<p><b> kun HTML</b></p>' })
    expect(await app.text(n + 2)).toMatch(/kun HTML$/)
    expect((await app.blocks(n + 2))[0]?.runs?.every((run) => !run.b)).toBe(true)
    // The next paste, without the shortcut, is formatted again.
    const m = await emptyEnd(app)
    await app.paste({ html: '<h1>Stor</h1>', text: 'Stor' })
    expect((await app.blocks(m))[0]?.heading).toBe(1)
  })
})

test.describe('paste where the caret is', () => {
  test('in a table cell: paragraphs, not lists or tables', async ({ app }) => {
    await app.open('tables-widths-merged.odt')
    const [table] = await app.tables()
    const cell = table?.[0]?.[0] as number
    await app.select([cell, 0])
    const rows = (await app.tables())[0]?.length
    await app.paste({
      html: '<h2>Rubrik</h2><ul><li>punkt</li></ul><p>sidst <b>fed</b></p>',
      text: 'x',
    })
    const texts = await app.texts()
    expect(texts.slice(cell, cell + 3).map((t) => t.slice(0, 6))).toEqual([
      'Rubrik',
      'punkt',
      'sidst ',
    ])
    expect((await app.tables())[0]?.length).toBe(rows)
    expect(await app.page.evaluate((i) => window.skriv.doc.listKind(i), cell + 1)).toBe('none')
    expect(await app.page.evaluate((i) => window.skriv.doc.paraStyle(i)?.name, cell)).toMatch(
      /Heading_20_2/,
    )
    await app.page.keyboard.press(`${MOD}+z`)
    expect((await app.texts()).includes('Rubrik')).toBe(false)
  })

  test('a whole table pastes as a table, with its text', async ({ app }) => {
    await app.open(LETTER)
    const n = await emptyEnd(app)
    const before = await app.tables()
    await app.paste({ html: fixture('word.html'), text: 'x' })
    const after = await app.tables()
    expect(after.length).toBe(before.length + 1)
    const texts = await app.texts()
    for (const t of ['Navn', 'Alder', 'Anne', '42']) expect(texts).toContain(t)
    expect(n).toBeGreaterThan(0)
  })

  test('in a list item: new items', async ({ app }) => {
    await app.open('lists-multilevel-numbering.odt')
    const item = await app.page.evaluate(() => {
      const { doc } = window.skriv
      return doc.paras.findIndex((p, i) => !!p.label && [...doc.text(i)].length > 8)
    })
    const n = await app.paraCount()
    await app.select([item, 4])
    await app.paste({ html: '<p>a</p><p>b</p><p>c</p>', text: 'a\nb\nc' })
    expect(await app.paraCount()).toBe(n + 2)
    for (const i of [item, item + 1, item + 2]) expect(await app.label(i)).not.toBeNull()
    await app.page.keyboard.press(`${MOD}+z`)
    expect(await app.paraCount()).toBe(n)
  })

  test('in a heading: the first paragraph joins it, and its style stays', async ({ app }) => {
    await app.open(LETTER)
    const p = await app.findPara(60)
    await app.select([p, 0])
    await app.page.keyboard.press('Control+Alt+Digit2')
    const h = await app.blocks(p)
    expect(h[0]?.heading).toBe(2)
    await app.select([p, 3])
    await app.paste({ html: '<p>ny <i>skråt</i></p><p>næste</p>', text: 'ny skråt\nnæste' })
    const blocks = await app.blocks(p)
    expect(blocks[0]?.heading).toBe(2)
    expect(text(blocks[0] as Blk).slice(3, 11)).toBe('ny skråt')
    expect(blocks[1] && text(blocks[1]).startsWith('næste')).toBe(true)
    // What followed the caret is still a heading, as splitting one with Enter leaves it.
    expect(blocks[1]?.heading).toBe(2)
  })
})

test.describe('plain text still works', () => {
  test('a line of text is typed, several lines are paragraphs', async ({ app }) => {
    await app.open(LETTER)
    const p = await app.findPara(40)
    await app.select([p, 5])
    const was = await app.text(p)
    await app.paste({ text: 'ét' })
    expect(await app.text(p)).toBe(
      `${[...was].slice(0, 5).join('')}ét${[...was].slice(5).join('')}`,
    )
    await app.paste({ text: 'to\ntre' })
    expect((await app.text(p)).includes('to')).toBe(true)
    expect((await app.text(p + 1)).startsWith('tre')).toBe(true)
  })

  test('over a selection: the replacement is one undo step', async ({ app }) => {
    await app.open(LETTER)
    const p = await app.findPara(40)
    const before = await app.texts()
    await app.select([p, 8], [p, 2])
    await app.paste({ text: 'erstat\nher' })
    expect((await app.text(p)).slice(2, 8)).toBe('erstat')
    await app.page.keyboard.press(`${MOD}+z`)
    expect(await app.texts()).toEqual(before)
  })
})

test.describe('paste performance', { tag: '@timing' }, () => {
  test('50 formatted paragraphs into the 100-page letter stay incremental', async ({
    app,
    page,
  }, info) => {
    test.setTimeout(120_000)
    await app.open('large/letter-100.odt')
    const mid = Math.floor((await app.paraCount()) / 2)
    const p = await page.evaluate((m) => {
      const { doc } = window.skriv
      let i = m
      while (i < doc.paras.length && (doc.paras[i]?.locked || [...doc.text(i)].length < 20)) i++
      return i
    }, mid)
    await app.select([p, 10])
    const blocks = Array.from({ length: 50 }, (_, i) =>
      i % 10 === 0
        ? `<h2>Rubrik ${i}</h2>`
        : `<p>Afsnit ${i}: <b>fed</b>, <i>kursiv</i> og <u>understreget</u> tekst som fylder lidt.</p>`,
    ).join('')
    const before = await app.paraCount()
    const [d0] = JSON.parse(await page.evaluate(() => window.skriv.session.derivations()))
    const full0 = JSON.parse(await page.evaluate(() => window.skriv.session.derivations()))[1]
    const ms = await page.evaluate((html) => {
      const dt = new DataTransfer()
      dt.setData('text/html', html)
      dt.setData('text/plain', 'x')
      const t0 = performance.now()
      window.skriv.editing.host.flowEl.dispatchEvent(
        new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }),
      )
      return performance.now() - t0
    }, blocks)
    expect(await app.paraCount()).toBeGreaterThan(before + 45)
    const [d1, full1] = JSON.parse(await page.evaluate(() => window.skriv.session.derivations()))
    expect(full1, 'no full derive').toBe(full0)
    expect(d1).toBeGreaterThan(d0)
    // The core alone: the same blocks again, one step.
    const core = await page.evaluate((html) => {
      const { session, editing } = window.skriv
      const blocks = window.skriv.clipboard.htmlToBlocks(html)
      const at = editing.head
      const t0 = performance.now()
      session.paste_blocks(at[0], at[1], at[0], at[1], JSON.stringify(blocks), 5000)
      return performance.now() - t0
    }, blocks)
    info.annotations.push({
      type: 'paste-ms',
      description: `event ${ms.toFixed(0)} core ${core.toFixed(0)}`,
    })
    console.log(
      `paste of 50 paragraphs into letter-100: ${ms.toFixed(0)} ms (event), ${core.toFixed(0)} ms (core)`,
    )
    expect(ms).toBeLessThan(2000)
  })
})
