// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Accessibility: an axe audit (WCAG 2.1 A and AA) of every screen and menu,
// the keyboard model (F6 regions, the shortcuts dialog), the live-region
// announcements and what the document exposes in the accessibility tree.
// A screen reader itself can't be automated: see docs/phase1/m7-accessibility.md.

import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'
import { expect, MOD, test } from './fixtures'

const LETTER = 'danish-municipal-letter.odt'
const TABLES = 'tables-widths-merged.odt'
const LISTS = 'lists-multilevel-numbering.odt'
const FIGURES = 'figures-captions-fields.odt'
/** In the letter: the signature, a plain paragraph near the end. */
const SIGN = 15

/** Run axe (WCAG 2.1 A and AA) on the page and fail with a readable list. */
async function audit(page: Page, what: string): Promise<void> {
  const r = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
    .analyze()
  const lines = r.violations.map(
    (v) =>
      `${v.id} (${v.impact}): ${v.help}\n${v.nodes
        .map((n) => `    ${n.target.join(' ')}  ${n.failureSummary?.split('\n')[1] ?? ''}`)
        .join('\n')}`,
  )
  expect(lines, `axe on ${what}`).toEqual([])
}

// In the light and the dark theme (the chrome follows the system's choice).
for (const scheme of ['light', 'dark'] as const)
  test.describe(`axe (WCAG 2.1 A and AA), ${scheme} theme`, () => {
    test.use({ colorScheme: scheme })

    test('the start screen', async ({ app, page }) => {
      await app.start()
      await audit(page, 'the start screen')
    })

    test('the recent-documents list', async ({ app, page }) => {
      await app.open(LETTER)
      await app.kept()
      await app.start()
      await expect(page.locator('#recent-list li')).toHaveCount(1)
      await audit(page, 'the recent-documents list')
    })

    test('an open document', async ({ app, page }) => {
      await app.open(LETTER)
      await audit(page, 'the municipal letter')
    })

    test('the Filer menu', async ({ app, page }) => {
      await app.open(LETTER)
      await page.locator('#file-btn').click()
      await expect(page.locator('#file-menu')).toBeVisible()
      await audit(page, 'the Filer menu')
    })

    test('the Formatér menu', async ({ app, page }) => {
      await app.open(LETTER)
      await app.caretAtEnd(SIGN)
      await page.locator('#format-btn').click()
      await expect(page.locator('#format-menu')).toBeVisible()
      await audit(page, 'the Formatér menu')
    })

    test('the Tabel menu', async ({ app, page }) => {
      await app.open(TABLES)
      const cell = (await app.tables())[0]?.[1]?.[1] as number
      await app.select([cell, 0])
      await page.locator('#table-btn').click()
      await expect(page.locator('#table-menu')).toBeVisible()
      await audit(page, 'the Tabel menu')
    })

    test('the style menu', async ({ app, page }) => {
      await app.open(LETTER)
      await app.caretAtEnd(SIGN)
      await page.locator('#style-btn').click()
      await expect(page.locator('#style-menu')).toBeVisible()
      await audit(page, 'the style menu')
    })

    test('the spelling suggestions menu', async ({ app, page }) => {
      await app.open(LETTER)
      await page.waitForFunction(
        () =>
          window.skriv.proofing.state === 'ready' && window.skriv.proofing.stats.bulkMs !== null,
      )
      await app.caretAtEnd(SIGN)
      await page.keyboard.type(' kommunne ')
      await expect(page.locator('#doc .squig').last()).toBeVisible({ timeout: 8000 })
      const p = await app.pointAt(SIGN, 'Byggesagsafdelingen '.length + 4)
      await page.mouse.click(p.x, p.y, { button: 'right' })
      await expect(page.locator('#spell-menu')).toBeVisible()
      await expect(page.locator('#spell-menu .sug').first()).toBeVisible({ timeout: 8000 })
      await audit(page, 'the spelling menu')
    })

    test('the "Ikke vist" panel', async ({ app, page }) => {
      await app.open('comments-ranged.odt')
      const b = page.locator('#st-omitted')
      await expect(b).toBeVisible()
      await b.click()
      await expect(page.locator('#omitted-panel')).toBeVisible()
      await audit(page, 'the "Ikke vist" panel')
    })

    test('the keyboard shortcuts dialog', async ({ app, page }) => {
      await app.open(LETTER)
      await page.locator('#file-btn').click()
      await page
        .locator('#file-menu')
        .getByRole('menuitem', { name: /Tastaturgenveje/ })
        .click()
      await expect(page.locator('#keys-dialog')).toBeVisible()
      await audit(page, 'the shortcuts dialog')
    })

    test('the find bar, with matches and with the replace row', async ({ app, page }) => {
      await app.open(LETTER)
      await page.keyboard.press(`${MOD}+f`)
      await page.locator('#find-q').fill('kommune')
      await expect(page.locator('#find-count')).toHaveText(/^1 af \d+$/)
      await audit(page, 'the find bar')
      await page.keyboard.press(`${MOD}+h`)
      await expect(page.locator('#find-replace-row')).toBeVisible()
      await page.locator('#find-r').fill('kommunen')
      await audit(page, 'the find bar with the replace row')
      // Nothing found says so in the bar as well.
      await page.locator('#find-q').fill('zzzqqq')
      await expect(page.locator('#find-count')).toHaveText('Ingen resultater')
      await audit(page, 'the find bar with no results')
      // Regular expressions: an invalid pattern and an invalid replacement, marked and described.
      await page.locator('#find-regex').check()
      await page.locator('#find-q').fill('(')
      await expect(page.locator('#find-q')).toHaveAttribute('aria-invalid', 'true')
      await audit(page, 'the find bar with an invalid pattern')
      await page.locator('#find-q').fill('(kommune)')
      await page.locator('#find-r').fill('$2')
      await expect(page.locator('#find-r-error')).toBeVisible()
      await audit(page, 'the find bar with an invalid replacement')
    })
  })

test.describe('zoom', () => {
  // Browser zoom of 200 % on a 1280 x 900 window is a 640 x 450 viewport (WCAG 1.4.4, 1.4.10).
  test.use({ viewport: { width: 640, height: 450 } })

  test('at 200 % the toolbar stays on one row, nothing is cut off, and axe is still clean', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const fit = await page.evaluate(() => {
      const right = (sel: string) => document.querySelector(sel)?.getBoundingClientRect().right ?? 0
      return {
        page: document.documentElement.scrollWidth - innerWidth,
        tray: right('.tray'),
        pill: right('#pill'),
        trayHeight: document.querySelector('.tray')?.getBoundingClientRect().height ?? 0,
        status:
          right('#status') &&
          (document.querySelector('#status')?.getBoundingClientRect().bottom ?? 0),
        width: innerWidth,
        height: innerHeight,
      }
    })
    expect(fit.page).toBeLessThanOrEqual(0)
    expect(fit.tray).toBeLessThanOrEqual(fit.width)
    expect(fit.pill).toBeLessThanOrEqual(fit.width)
    expect(fit.status).toBeLessThanOrEqual(fit.height)
    // One row (a row is 44 px with its padding): what does not fit is in "Mere".
    expect(fit.trayHeight).toBeLessThan(50)
    await page.screenshot({ path: 'test-results/zoom-200.png' })
    await audit(page, 'the letter at 200 %')
  })
})

/** The region (`data-region`) that has focus. */
const region = (page: Page) =>
  page.evaluate(
    () => document.activeElement?.closest('[data-region]')?.getAttribute('data-region') ?? null,
  )

test.describe('keyboard', () => {
  test('F6 cycles the toolbar, the outline, the document and the status row', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    expect(await region(page)).toBe('document')
    const seen: (string | null)[] = []
    for (let i = 0; i < 4; i++) {
      await page.keyboard.press('F6')
      seen.push(await region(page))
    }
    expect(seen).toEqual(['status', 'toolbar', 'outline', 'document'])
    // Backwards, with Shift.
    await page.keyboard.press('Shift+F6')
    expect(await region(page)).toBe('outline')
    // Ctrl+F6 does the same (some browsers keep F6 for the address bar).
    await page.keyboard.press('Control+F6')
    expect(await region(page)).toBe('document')
  })

  for (const width of [390, 1280])
    test(`F6 is never trapped in the document at ${width} px`, async ({ app, page }) => {
      await page.setViewportSize({ width, height: 800 })
      await app.open(LETTER)
      await app.caretAtEnd(SIGN)
      const seen = new Set<string | null>()
      for (let i = 0; i < 8; i++) {
        await page.keyboard.press('F6')
        const at = await page.evaluate(() => {
          const el = document.activeElement
          return {
            region: el?.closest('[data-region]')?.getAttribute('data-region') ?? null,
            shown: !!el && el !== document.body && el.getClientRects().length > 0,
          }
        })
        // Focus is somewhere on screen every time, never lost to the page.
        expect(at.shown, `F6 ${i + 1}`).toBe(true)
        seen.add(at.region)
      }
      expect([...seen]).toEqual(expect.arrayContaining(['status', 'toolbar', 'document']))
    })

  test('the find bar is a labelled search landmark, F6 reaches it, and its parts have names', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.press(`${MOD}+f`)
    const bar = page.getByRole('search', { name: 'Søg og erstat' })
    await expect(bar).toBeVisible()
    await expect(bar.getByRole('textbox', { name: 'Søg' })).toBeFocused()
    // Options are real checkboxes, the toggle says whether the replace row is open.
    await expect(
      bar.getByRole('checkbox', { name: 'Forskel på store og små bogstaver' }),
    ).toBeVisible()
    await expect(bar.getByRole('checkbox', { name: 'Hele ord' })).toBeVisible()
    const toggle = bar.getByRole('button', { name: 'Vis erstat' })
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await toggle.click()
    await expect(bar.getByRole('button', { name: 'Skjul erstat' })).toHaveAttribute(
      'aria-expanded',
      'true',
    )
    await expect(bar.getByRole('textbox', { name: 'Erstat med' })).toBeVisible()
    for (const name of ['Forrige', 'Næste', 'Luk søgning', 'Erstat', 'Erstat alle'])
      await expect(bar.getByRole('button', { name, exact: true })).toBeVisible()
    // F6: from the document on to the status row, round to the toolbar and the
    // outline, then the find bar, then the document.
    await app.caretAtEnd(SIGN)
    const seen: (string | null)[] = []
    for (let i = 0; i < 5; i++) {
      await page.keyboard.press('F6')
      seen.push(await region(page))
    }
    expect(seen).toEqual(['status', 'toolbar', 'outline', 'find', 'document'])
    // The count is said politely, through the one live region.
    await page.locator('#find-q').fill('kommune')
    await expect(page.locator('#announce')).toHaveText(/^1 af \d+$/)
    await expect(page.locator('#find-count')).not.toHaveAttribute('aria-live', /.+/)
  })

  test('the shortcuts dialog lists find and replace', async ({ app, page }) => {
    await app.open(LETTER)
    await app.command('Tastaturgenveje')
    const dlg = page.locator('#keys-dialog')
    await expect(dlg.getByRole('rowheader', { name: 'Søg og erstat' })).toBeVisible()
    const text = (await dlg.textContent()) ?? ''
    for (const want of [
      'Søg i dokumentet',
      'Søg og erstat',
      'Næste resultat',
      'Forrige resultat',
      'F3',
    ])
      expect(text).toContain(want)
  })

  test('Escape in the find bar goes back to the document', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.press(`${MOD}+f`)
    expect(await region(page)).toBe('find')
    await page.keyboard.press('Escape')
    await expect(page.locator('#find')).toBeHidden()
    expect(await region(page)).toBe('document')
  })

  test('F6 from the start screen goes between the toolbar and the page', async ({ app, page }) => {
    await app.start()
    await page.keyboard.press('F6')
    const first = await region(page)
    await page.keyboard.press('F6')
    const second = await region(page)
    expect([first, second]).not.toContain(null)
    expect(first).not.toBe(second)
  })

  test('the shortcuts dialog opens from the palette, traps focus and closes on Escape', async ({
    app,
    page,
    browserName,
  }) => {
    test.skip(
      browserName === 'webkit',
      'Safari leaves buttons out of the Tab order (Option+Tab reaches them); see the manual test',
    )
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await app.command('Tastaturgenveje')
    const dlg = page.locator('#keys-dialog')
    await expect(dlg).toBeVisible()
    await expect(dlg).toHaveAttribute('aria-labelledby', 'keys-h')
    const inside = () => page.evaluate(() => !!document.activeElement?.closest('#keys-dialog'))
    expect(await inside()).toBe(true)
    for (let i = 0; i < 5; i++) {
      await page.keyboard.press('Tab')
      expect(await inside()).toBe(true)
    }
    await page.keyboard.press('Shift+Tab')
    expect(await inside()).toBe(true)
    await page.keyboard.press('Escape')
    await expect(dlg).toBeHidden()
    expect(await region(page)).toBe('document')
  })

  test('the Filer menu has "Tastaturgenveje", which opens the dialog', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#file-btn').click()
    await page
      .locator('#file-menu')
      .getByRole('menuitem', { name: /Tastaturgenveje/ })
      .click()
    await expect(page.locator('#keys-dialog')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.locator('#keys-dialog')).toBeHidden()
  })

  test('a menu returns focus to its button on Escape', async ({ app, page }) => {
    await app.open(LETTER)
    await page.locator('#file-btn').focus()
    await page.keyboard.press('Enter')
    await expect(page.locator('#file-menu')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.locator('#file-btn')).toBeFocused()
  })

  test('the outline is reachable with Tab, and Enter takes the caret to the heading', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    const link = page.locator('#outline-list a').first()
    await link.focus()
    await page.keyboard.press('Enter')
    expect(await region(page)).toBe('document')
    const h = await page.evaluate(() => window.skriv.editing.head[0])
    expect(await page.evaluate((i) => window.skriv.doc.paras[i]?.h, h)).toBeGreaterThan(0)
  })

  test('Tab goes through the header, tray and outline, and F6 on from the document to the status row', async ({
    app,
    page,
    browserName,
  }) => {
    test.skip(
      browserName === 'webkit',
      'Safari leaves buttons out of the Tab order (Option+Tab reaches them); see the manual test',
    )
    await app.open(LETTER)
    // Not in the address table (Tab there moves between cells).
    await app.caretAtEnd(SIGN)
    await page.locator('#skip').focus()
    const seen: string[] = []
    for (let i = 0; i < 60; i++) {
      // In the text Tab inserts a tab; F6 is the way out (and Shift+Tab).
      await page.keyboard.press(seen[seen.length - 1] === 'document' ? 'F6' : 'Tab')
      const r = await region(page)
      if (r && seen[seen.length - 1] !== r) seen.push(r)
      if (r === 'status') break
    }
    // The header and the tray are both "toolbar". Tab in the text types a tab, so
    // the way on is F6, which goes to the status row (the pill has its own F6 stop
    // only while text is selected: see the Afsnit tests for Tab in the text).
    expect(seen).toEqual(['toolbar', 'outline', 'document', 'status'])
  })

  test('focus is visible: a focus ring on a toolbar button', async ({ app, page, browserName }) => {
    test.skip(
      browserName === 'webkit',
      'Safari leaves buttons out of the Tab order (Option+Tab reaches them); see the manual test',
    )
    await app.start()
    await page.locator('#open').focus()
    await page.keyboard.press('Tab')
    const outline = await page.evaluate(() => {
      const s = getComputedStyle(document.activeElement as Element)
      return { w: Number.parseFloat(s.outlineWidth), style: s.outlineStyle }
    })
    expect(outline.style).not.toBe('none')
    expect(outline.w).toBeGreaterThanOrEqual(2)
  })
})

test.describe('announcements', () => {
  const live = (page: Page) => page.locator('#announce')

  test('there is a single polite live region (plus the error alert)', async ({ app, page }) => {
    await app.open(LETTER)
    expect(await page.locator('[aria-live], [role=status], [role=alert]').count()).toBe(2)
    await expect(live(page)).toHaveAttribute('aria-live', 'polite')
    await expect(page.locator('#st-page, #st-note, #state')).toHaveCount(3)
    await expect(page.locator('#error')).toHaveAttribute('role', 'alert')
  })

  test('bold, heading and undo are announced', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.press(`${MOD}+b`)
    await expect(live(page)).toHaveText('Fed til')
    await page.keyboard.press(`${MOD}+b`)
    await expect(live(page)).toHaveText('Fed fra')
    await page.keyboard.press(`${MOD}+Alt+2`)
    await expect(live(page)).toHaveText('Overskrift 2')
    await page.keyboard.press(`${MOD}+z`)
    await expect(live(page)).toHaveText(/^Fortrudt: /)
    await page.keyboard.press(`${MOD}+Shift+z`)
    await expect(live(page)).toHaveText(/^Gentaget: /)
  })

  test('typing is not announced', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    // Everything the live region is ever set to while typing.
    await page.evaluate(() => {
      const heard: string[] = []
      ;(window as unknown as { heard: string[] }).heard = heard
      new MutationObserver(() => {
        const t = document.getElementById('announce')?.textContent
        if (t) heard.push(t)
      }).observe(document.getElementById('announce') as Node, {
        childList: true,
        characterData: true,
        subtree: true,
      })
    })
    await page.keyboard.type('hej, dette er en lang sætning uden stop. Og en til.')
    await page.waitForTimeout(1500)
    const heard = await page.evaluate(() => (window as unknown as { heard: string[] }).heard)
    // The autosave may be said (once); the typing, the page and the words are not.
    expect(heard.filter((t) => t !== 'Kopi i browseren')).toEqual([])
    expect(heard.length).toBeLessThanOrEqual(1)
  })

  test('saving to the browser is announced', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('a')
    await expect(live(page)).toHaveText('Kopi i browseren', { timeout: 10_000 })
  })

  test('saving the file is announced', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.keyboard.type('a')
    const download = page.waitForEvent('download')
    await page.keyboard.press(`${MOD}+s`)
    await download
    await expect(live(page)).toHaveText(/^Gemt/)
  })

  test('a list is announced', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    await page.locator('#bullets').click()
    await expect(live(page)).toHaveText('Punktliste')
  })

  test('a change of page is announced', async ({ app, page }) => {
    await app.open('landscape-page-in-the-middle.odt')
    const n = await page.evaluate(() => window.skriv.doc.pages.length)
    test.skip(n < 2, 'a one-page sample')
    await app.caretAtEnd((await app.paraCount()) - 1)
    await expect(live(page)).toHaveText(`Side ${n} af ${n}`)
  })

  test('a misspelled word is announced when the caret enters it', async ({ app, page }) => {
    await app.open(LETTER)
    await page.waitForFunction(
      () => window.skriv.proofing.state === 'ready' && window.skriv.proofing.stats.bulkMs !== null,
    )
    await app.caretAtEnd(SIGN)
    await page.keyboard.type(' kommunne ')
    await expect(page.locator('#doc .squig').last()).toBeVisible({ timeout: 8000 })
    // Clear the announcement, then arrow into the word.
    await page.waitForTimeout(1600)
    await app.select([SIGN, 'Byggesagsafdelingen '.length + 3])
    await expect(live(page)).toHaveText('Stavefejl')
  })
})

test.describe('what the document exposes', () => {
  test('the letter: an editable multi-line text area; headings, no furniture', async ({
    app,
    page,
  }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    const useEC = await page.evaluate(() => window.skriv.editing.useEC)
    if (useEC) {
      const host = page.locator('#doc .flow')
      await expect(host).toHaveAttribute('role', 'textbox')
      await expect(host).toHaveAttribute('aria-multiline', 'true')
      await expect(host).toHaveAttribute('aria-label', 'Dokumenttekst')
      // What the browser exposes: a text box with its headings inside.
      const snap = await host.ariaSnapshot()
      expect(snap).toContain('textbox')
      expect(snap).toMatch(/heading "[^"]+" \[level=1\]/)
    } else {
      // A textarea is multi-line and editable by nature; it holds the caret's paragraph.
      const ta = page.locator('#doc textarea.input')
      await expect(ta).toHaveAttribute('aria-label', /Dokumenttekst/)
      expect(await ta.inputValue()).toBe(await app.text(SIGN))
      await app.caretAtEnd(SIGN - 1)
      expect(await ta.inputValue()).toBe(await app.text(SIGN - 1))
      // The document itself, in reading order, is a region with the headings.
      const snap = await page.locator('#doc .flow').ariaSnapshot()
      expect(snap).toMatch(/heading "[^"]+" \[level=1\]/)
    }
    // The paper, the overlay (caret, selection, squiggles) and the furniture are
    // not in the reading order.
    await expect(page.locator('#doc .pages')).toHaveAttribute('aria-hidden', 'true')
    await expect(page.locator('#doc .overlay')).toHaveAttribute('aria-hidden', 'true')
    // Headings keep their level.
    const heads = await page.evaluate(() =>
      [...document.querySelectorAll('#doc .flow :is(h1,h2,h3,h4,h5,h6)')].map((h) =>
        Number(h.tagName[1]),
      ),
    )
    const levels = await page.evaluate(() =>
      window.skriv.doc.paras.filter((p) => p.h).map((p) => Math.min(p.h, 6)),
    )
    expect(heads.length).toBeGreaterThan(0)
    expect(heads).toEqual(levels)
  })

  test('list items are exposed as a list, with their numbers in the text', async ({
    app,
    page,
  }) => {
    await app.open(LISTS)
    const items = page.locator('#doc .flow [role=list] > [role=listitem]')
    expect(await items.count()).toBeGreaterThan(2)
    // Every labelled paragraph is a list item, and none other is.
    const mismatch = await page.evaluate(() => {
      const { doc } = window.skriv
      let bad = 0
      for (const el of document.querySelectorAll<HTMLElement>('#doc .flow [data-id]')) {
        const p = doc.paras[doc.flatOf.get(el.dataset.id ?? '') ?? -1]
        if (!p || el.closest('td')) continue
        if ((!!p.label && !p.h) !== (el.getAttribute('role') === 'listitem')) bad++
      }
      return bad
    })
    expect(mismatch).toBe(0)
    // A numbered label is read as part of the item, before its text.
    const numbered = await page.evaluate(
      () =>
        [...document.querySelectorAll('#doc .flow [role=listitem]')].filter((e) =>
          /^\d+[.)]/.test(e.textContent?.trim() ?? ''),
        ).length,
    )
    expect(numbered).toBeGreaterThan(0)
    const snap = await page.locator('#doc .flow').ariaSnapshot()
    expect(snap).toContain('listitem')
  })

  test('the list wrappers follow a list being made and undone', async ({ app, page }) => {
    await app.open(LETTER)
    await app.caretAtEnd(SIGN)
    const lists = page.locator('#doc .flow [role=list]')
    const before = await lists.count()
    await page.locator('#bullets').click()
    await expect(lists).toHaveCount(before + 1)
    await page.keyboard.press(`${MOD}+z`)
    await expect(lists).toHaveCount(before)
  })

  test('a table is a table, an image has its alt text', async ({ app, page }) => {
    await app.open(TABLES)
    // The table is a <table> in the flow (zero-sized: the engine places the text).
    expect(await page.locator('#doc .flow table td').count()).toBeGreaterThan(2)
    const snap = await page.locator('#doc .flow').ariaSnapshot()
    expect(snap).toMatch(/table|grid/)
    expect(snap).toContain('row')
    await app.open(FIGURES)
    await expect(page.locator('#doc img[alt="Kort over matriklen"]')).toHaveCount(1)
  })

  test('the caret is mirrored into the DOM selection (EditContext)', async ({ app, page }) => {
    await app.open(LETTER)
    test.skip(!(await page.evaluate(() => window.skriv.editing.useEC)), 'EditContext path only')
    await app.select([SIGN, 3])
    const sel = await page.evaluate(() => {
      const s = getSelection()
      return {
        inside: !!s?.anchorNode && !!document.querySelector('#doc .flow')?.contains(s.anchorNode),
        offset: s?.anchorOffset,
        collapsed: s?.isCollapsed,
      }
    })
    expect(sel).toEqual({ inside: true, offset: 3, collapsed: true })
    await app.select([SIGN, 6], [SIGN, 2])
    expect(await page.evaluate(() => getSelection()?.toString())).toBe(
      (await app.text(SIGN)).slice(2, 6),
    )
  })
})
