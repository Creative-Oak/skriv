// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Shared helpers: open a sample, read the app's state through the
// development hook (`window.skriv`), and place the caret. Edits themselves
// are driven with real keyboard and mouse input in the tests.

import { execFileSync } from 'node:child_process'
import AxeBuilder from '@axe-core/playwright'
import { test as base, expect, type Locator, type Page, type TestInfo } from '@playwright/test'

export interface Options {
  /** `textarea` opens documents with `?input=textarea`. */
  input: 'default' | 'textarea'
}

/** A clipboard block, as the core and `clipboard.ts` have them. */
export interface Blk {
  runs?: { text: string; b?: boolean; i?: boolean; u?: boolean; size?: number; color?: string }[]
  style?: string
  heading?: number
  list?: { ordered: boolean; level: number }
  table?: Blk[][][]
}

/** The state the dev build exposes; only what the tests read. */
interface Hook {
  clipboard: { htmlToBlocks(html: string): Blk[]; blocksToHtml(blocks: Blk[]): string }
  doc: {
    copyBlocks(a: [number, number], b: [number, number]): Blk[]
    length(flat: number): number
    languageRuns(flat: number): Uint32Array
    paras: { id: string; label: string | null; indent: number; h: number; locked: boolean }[]
    sizes: [number, number][]
    flatOf: Map<string, number>
    text(flat: number): string
    inTable(flat: number): boolean
    tocAt(flat: number): boolean
    insertToc(at: [number, number], now: number): { ok: boolean }
    updateToc(now: number): { ok: boolean }
    readOnly: boolean
    listKind(flat: number): 'none' | 'bullet' | 'number'
    listLevel(flat: number): number
    charValues(
      a: [number, number],
      b: [number, number],
    ): {
      bold: boolean
      italic: boolean
      strike: boolean
      size: number
      background: string | null
      direct_background: boolean
      font: string | null
      direct_font: boolean
    }
    paraValues(flat: number): {
      line_kind: string
      line_value: number
      left: number
      right: number
      first: number
      before: number
      after: number
      tabs: { pos: number; kind: string }[]
      page_break: boolean
    }
    linkAt(
      at: [number, number],
    ): { href: string; text: string; from: number; to: number; safe: boolean } | null
    picturePlacement(flat: number, ord: number): { mode: string; anchor: string } | null
    pictureLook(
      flat: number,
      ord: number,
    ): { rotation: number; crop: [number, number, number, number] }
    picturesOf(flat: number): [{ t: number }, number][]
    furniture: { lines: { runs: unknown[][] }[] }[]
    paraStyle(flat: number): { name: string | null; display: string } | null
    pages: { id: string; runs: [number, number, string, number, string, number, boolean][] }[][]
    structure: { t: string; rows?: { paras: { flat: number }[] }[][] }[]
    noteParas: { flat: number; label: string; note: [number, number, number] }[]
  }
  editing: {
    host: { flowEl: HTMLElement }
    anchor: [number, number]
    head: [number, number]
    useEC: boolean
    surface: { name: string }
    focus(): void
    select(a: [number, number], h?: [number, number], keepGoal?: boolean, scroll?: boolean): void
  }
  session: {
    missing_faces(): string
    needed_faces(): string
    derivations(): string
    paste_blocks(a: number, b: number, c: number, d: number, json: string, now: number): string
  }
  find: {
    stats: {
      searchMs: number
      searches: number
      replaceMs: number
      replaceCoreMs: number
      texts: number
    }
    matches: { flat: number; a: number; b: number }[]
    current: number
  }
  fonts: { complete: boolean }
  local: { state: 'idle' | 'stored' | 'failed' | 'off' }
  print: { pages: number; ms: number; prints: number }
  proofing: {
    state: 'off' | 'loading' | 'ready' | 'failed'
    stats: { checked: number; bulkMs: number | null }
    worker: { loaded: { ms: number; fetchMs: number; parseMs: number } | null }
  }
}

declare global {
  interface Window {
    skriv: Hook
  }
}

export const MOD = 'ControlOrMeta'

export class App {
  readonly state: Locator
  readonly note: Locator
  readonly bold: Locator
  readonly italic: Locator
  readonly bullets: Locator
  readonly numbers: Locator
  readonly undo: Locator
  readonly redo: Locator
  readonly zoom: Locator
  readonly outline: Locator

  constructor(
    readonly page: Page,
    readonly input: Options['input'],
  ) {
    this.state = page.locator('#state-text')
    this.note = page.locator('#st-note')
    this.bold = page.locator('#bold')
    this.italic = page.locator('#italic')
    this.bullets = page.locator('#bullets')
    this.numbers = page.locator('#numbers')
    this.undo = page.locator('#undo')
    this.redo = page.locator('#redo')
    this.zoom = page.locator('#zoom-fit')
    this.outline = page.locator('#outline-list')
  }

  /** Open a sample from the generated corpus and wait until it is laid out (see `ready`). */
  async open(name: string, opts: { faces?: boolean } = {}): Promise<void> {
    const q = this.input === 'textarea' ? '&input=textarea' : ''
    await this.page.goto(`/?doc=samples/${name}${q}`)
    await this.ready(opts)
  }

  /** Wait until the browser copy of the open document is stored (so a reload can find it). */
  async kept(): Promise<void> {
    await this.page.waitForFunction(() => window.skriv.local.state === 'stored')
  }

  /** The start screen, with the core started and the app's handlers attached. */
  async start(): Promise<void> {
    await this.page.goto('/')
    await expect(this.page.locator('#samples a').first()).toBeVisible()
  }

  /** Return to the start screen and click `#resume-btn`, waiting for layout and fonts. */
  async resume(): Promise<void> {
    await this.start()
    await expect(this.page.locator('#resume-btn')).toBeVisible()
    await this.page.locator('#resume-btn').click()
    await this.ready()
  }

  /**
   * Wait until the document is laid out and, unless `faces` is false, every
   * font face is in. The page is drawn with only the faces its text uses;
   * the rest arrive in the background, and until they do, bold, italic,
   * styles and formatted pastes are put off (`Editing.waitForFaces`). A
   * test that made such an edit and read the document at once would race
   * the font fetch, and lose it when the machine is busy. Only the tests of
   * that waiting itself (`fonts.spec.ts`) pass `faces: false`.
   */
  async ready({ faces = true }: { faces?: boolean } = {}): Promise<void> {
    await this.page.waitForFunction(() => !!window.skriv && window.skriv.doc.pages.length > 0)
    await expect(this.page.locator('#doc')).toBeVisible()
    if (faces) await this.page.waitForFunction(() => window.skriv.fonts.complete)
  }

  /** The text of paragraph `flat`. */
  text(flat: number): Promise<string> {
    return this.page.evaluate((i) => window.skriv.doc.text(i), flat)
  }

  paraCount(): Promise<number> {
    return this.page.evaluate(() => window.skriv.doc.paras.length)
  }

  /** The whole document's text, a paragraph per element. */
  async texts(): Promise<string[]> {
    return this.page.evaluate(() => window.skriv.doc.paras.map((_, i) => window.skriv.doc.text(i)))
  }

  head(): Promise<[number, number]> {
    return this.page.evaluate(() => window.skriv.editing.head)
  }

  anchor(): Promise<[number, number]> {
    return this.page.evaluate(() => window.skriv.editing.anchor)
  }

  /** Put the caret (or a selection) at flat paragraph / character offsets. */
  async select(
    head: [number, number],
    anchor: [number, number] = head,
    scroll = true,
  ): Promise<void> {
    await this.page.evaluate(
      ([a, h, s]) => {
        window.skriv.editing.focus()
        window.skriv.editing.select(a, h, false, s)
      },
      [anchor, head, scroll] as const,
    )
  }

  /** Caret at the end of paragraph `flat`. */
  async caretAtEnd(flat: number): Promise<void> {
    const n = [...(await this.text(flat))].length
    await this.select([flat, n])
  }

  /** The first paragraph that is plain, unlocked text of at least `min` characters. */
  async findPara(min = 20): Promise<number> {
    return this.page.evaluate((m) => {
      const { doc } = window.skriv
      return doc.paras.findIndex(
        (p, i) => !p.locked && !p.h && !p.label && [...doc.text(i)].length >= m,
      )
    }, min)
  }

  /** The first plain body paragraph outside tables of at least `min` characters. */
  async plainPara(min = 20): Promise<number> {
    return this.page.evaluate((m) => {
      const { doc } = window.skriv
      return doc.paras.findIndex(
        (p, i) => !doc.inTable(i) && !p.locked && !p.h && !p.label && [...doc.text(i)].length >= m,
      )
    }, min)
  }

  label(flat: number): Promise<string | null> {
    return this.page.evaluate((i) => window.skriv.doc.paras[i]?.label ?? null, flat)
  }

  indent(flat: number): Promise<number> {
    return this.page.evaluate((i) => window.skriv.doc.paras[i]?.indent ?? 0, flat)
  }

  charState(a: [number, number], b: [number, number]): Promise<{ bold: boolean; italic: boolean }> {
    return this.page.evaluate(
      ([x, y]) => {
        const v = window.skriv.doc.charValues(x, y)
        return { bold: v.bold, italic: v.italic }
      },
      [a, b] as const,
    )
  }

  /** The tables' cells (the first paragraph's flat index of each), row by row. */
  tables(): Promise<number[][][]> {
    return this.page.evaluate(() =>
      window.skriv.doc.structure.flatMap((b) =>
        b.t === 'table' && b.rows ? [b.rows.map((r) => r.map((c) => c.paras[0]?.flat ?? -1))] : [],
      ),
    )
  }

  /** Dispatch a paste event carrying the given flavours at the document. */
  async paste(data: { text?: string; html?: string; skriv?: string }): Promise<void> {
    await this.page.evaluate((d) => {
      const dt = new DataTransfer()
      if (d.text !== undefined) dt.setData('text/plain', d.text)
      if (d.html !== undefined) dt.setData('text/html', d.html)
      if (d.skriv !== undefined) dt.setData('application/x-skriv', d.skriv)
      window.skriv.editing.host.flowEl.dispatchEvent(
        new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }),
      )
    }, data)
  }

  /** Dispatch a copy (or cut) event and return what the app put on the clipboard. */
  copy(cut = false): Promise<{ text: string; html: string; skriv: string }> {
    return this.page.evaluate((c) => {
      const dt = new DataTransfer()
      window.skriv.editing.host.flowEl.dispatchEvent(
        new ClipboardEvent(c ? 'cut' : 'copy', {
          clipboardData: dt,
          bubbles: true,
          cancelable: true,
        }),
      )
      return {
        text: dt.getData('text/plain'),
        html: dt.getData('text/html'),
        skriv: dt.getData('application/x-skriv'),
      }
    }, cut)
  }

  /** The document (or paragraphs `from` to the end) as clipboard blocks. */
  blocks(from = 0): Promise<Blk[]> {
    return this.page.evaluate((f) => {
      const { doc } = window.skriv
      const last = doc.paras.length - 1
      return doc.copyBlocks([f, 0], [last, doc.length(last)])
    }, from)
  }

  /** Open one of the top-bar menus (`file`, `format`, `insert`, `table`) and choose `label`. */
  async menu(which: 'file' | 'format' | 'insert' | 'table', label: string | RegExp): Promise<void> {
    await this.page.locator(`#${which}-btn`).click()
    await expect(this.page.locator(`#${which}-menu`)).toBeVisible()
    await this.page.locator(`#${which}-menu`).getByRole('menuitem', { name: label }).click()
  }

  /** Open the Tabel menu and choose `label`. */
  async tableMenu(label: string): Promise<void> {
    await this.menu('table', label)
  }

  /**
   * Run a command from the palette, by keyboard: open it (Ctrl+/), type `query`,
   * Enter on the first hit; for a command with a parameter, type `arg` and Enter.
   */
  async command(query: string, arg?: string): Promise<void> {
    const page = this.page
    await page.keyboard.press(`${MOD}+/`)
    const q = page.locator('#palette-q')
    await expect(q).toBeFocused()
    await q.fill(query)
    await expect(page.locator('#palette-list [role=option]').first()).toBeVisible()
    await page.keyboard.press('Enter')
    if (arg !== undefined) {
      await expect(page.locator('#palette-prompt')).toBeVisible()
      await q.fill(arg)
      await page.keyboard.press('Enter')
    }
    await expect(page.locator('#palette-dialog')).toBeHidden()
  }

  /** Open the palette on `query` and return its first hit; the caller closes it with Escape. */
  async paletteHit(query: string): Promise<Locator> {
    const page = this.page
    await page.keyboard.press(`${MOD}+/`)
    await expect(page.locator('#palette-q')).toBeFocused()
    await page.locator('#palette-q').fill(query)
    const hit = page.locator('#palette-list [role=option]').first()
    await expect(hit).toBeVisible()
    return hit
  }

  /** Screen coordinates of a position in the text, via the caret the view draws. */
  async pointAt(flat: number, offset: number): Promise<{ x: number; y: number }> {
    await this.select([flat, offset])
    const caret: Locator = this.page.locator('#doc .caret')
    const box = await caret.boundingBox()
    if (!box) throw new Error('no caret to measure')
    return { x: box.x, y: box.y + box.height / 2 }
  }

  /** Bounding box of `sel`, throwing if not rendered on screen. */
  async box(sel: string): Promise<{ x: number; y: number; width: number; height: number }> {
    const b = await this.page.locator(sel).boundingBox()
    if (!b) throw new Error(`${sel} is not on screen`)
    return b
  }

  /** Run axe (WCAG 2.1 A and AA) and fail with a readable violation summary if non-empty. */
  async audit(
    what: string,
    opts: { include?: string[]; waitTransitions?: boolean } = {},
  ): Promise<void> {
    if (opts.waitTransitions) {
      await this.page.evaluate(async () => {
        for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r))
        await Promise.all(
          document
            .getAnimations()
            .filter((a) => a instanceof CSSTransition)
            .map((a) => a.finished.catch(() => undefined)),
        )
      })
    }
    let builder = new AxeBuilder({ page: this.page }).withTags([
      'wcag2a',
      'wcag2aa',
      'wcag21a',
      'wcag21aa',
    ])
    for (const sel of opts.include ?? []) builder = builder.include(sel)
    const r = await builder.analyze()
    const lines = r.violations.map(
      (v) =>
        `${v.id} (${v.impact}): ${v.help}\n${v.nodes
          .map((n) => `    ${n.target.join(' ')}  ${n.failureSummary?.split('\n')[1] ?? ''}`)
          .join('\n')}`,
    )
    expect(lines, `axe on ${what}`).toEqual([])
  }

  /** Trigger a download (default: `#save` click), save it under `testInfo.outputPath(filename)`, and return its path. */
  async saveDownload(
    testInfo: TestInfo,
    filename: string,
    trigger?: () => Promise<unknown>,
    expectedSuggested?: string,
  ): Promise<string> {
    const downloading = this.page.waitForEvent('download')
    await (trigger ? trigger() : this.page.locator('#save').click())
    const download = await downloading
    if (expectedSuggested !== undefined)
      expect(download.suggestedFilename()).toBe(expectedSuggested)
    const file = testInfo.outputPath(filename)
    await download.saveAs(file)
    return file
  }

  /** Open a saved file in a fresh page of the same browser context and wait until laid out. */
  async reopenFile(file: string): Promise<App> {
    const again = await this.page.context().newPage()
    const other = new App(again, this.input)
    await other.start()
    await again.setInputFiles('#file', file)
    await other.ready()
    return other
  }

  /** Wait for the spell/grammar checker and its initial pass to draw; returns initial squiggle count. */
  async proofingReady(): Promise<number> {
    await this.page.waitForFunction(
      () =>
        window.skriv.proofing.state === 'ready' &&
        window.skriv.proofing.stats.bulkMs !== null &&
        (window.skriv.proofing.stats.checked > 0 ||
          window.skriv.doc.paras.every((_, i) => window.skriv.doc.text(i).length <= 1)),
    )
    await this.page.evaluate(() => new Promise(requestAnimationFrame))
    return this.page.locator('#doc .squig').count()
  }

  /** Number of paragraphs checked so far by the proofing worker. */
  proofingCount(): Promise<number> {
    return this.page.evaluate(() => window.skriv.proofing.stats.checked)
  }

  /** Wait until the proofing worker has checked at least one new batch beyond `since` and drawn it. */
  async proofingSettled(since: number): Promise<void> {
    await this.page.waitForFunction((c) => window.skriv.proofing.stats.checked > c, since)
    await this.page.evaluate(() => new Promise(requestAnimationFrame))
  }
}

/** Unpack `entry` from `file` (an ODT or DOCX zip archive) as UTF-8 text. */
export function zipEntry(file: string, entry: string): string {
  return execFileSync('unzip', ['-p', file, entry], { maxBuffer: 64 * 1024 * 1024 }).toString()
}

/** List every entry path in `file` (an ODT or DOCX zip archive). */
export function zipNames(file: string): string[] {
  return execFileSync('unzip', ['-Z1', file], { encoding: 'utf8' }).split('\n').filter(Boolean)
}

export const test = base.extend<Options & { app: App }>({
  input: ['default', { option: true }],
  app: async ({ page, input }, use) => {
    await use(new App(page, input))
  },
})

export { expect }
