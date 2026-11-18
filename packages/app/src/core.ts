// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// skriv's core (Rust → wasm, `@skriv/core`) and what the view reads from
// it: the block structure, each page's lines and the outline.

import init, { Viewer } from '@skriv/core'

/**
 * A run on a line: x, width, text, start offset, font, size, bold, italic,
 * and the width added to each space (justified lines), all in points.
 */
export type Run = [number, number, string, number, string, number, boolean, boolean, number]

export interface Line {
  id: string
  p: number
  y: number
  h: number
  b: number
  s: number
  e: number
  hy: boolean
  x0: number
  runs: Run[]
}

export interface ParaInfo {
  id: string
  flat: number
  h: number
  label: string | null
  indent: number
}

export type BlockInfo =
  | ({ t: 'p' } & ParaInfo)
  | {
      t: 'table'
      id: string
      cols: number[]
      rows: { span: number; paras: ParaInfo[] }[][]
    }

export interface PageSpec {
  width: number
  height: number
  top: number
  bottom: number
  left: number
  right: number
}

export interface Heading {
  flat: number
  id: string
  level: number
  label: string | null
  text: string
  page: number | null
}

export interface Omissions {
  images: number
  frames: number
  comments: number
  tracked_changes: boolean
  header_footer: boolean
  footnotes: number
  table_borders: number
  columns: number
  page_styles: number
  other: Record<string, number>
}

export interface Summary {
  title: string | null
  pages: number
  paragraphs: number
  words: number
  omitted: Omissions
}

/** The layout fonts: the files the engine lays out with, drawn by the browser too. */
const FONTS: [file: string, family: string, weight: string, style: string][] = [
  ['LiberationSerif-Regular.ttf', 'Liberation Serif', 'normal', 'normal'],
  ['LiberationSerif-Bold.ttf', 'Liberation Serif', 'bold', 'normal'],
  ['LiberationSerif-Italic.ttf', 'Liberation Serif', 'normal', 'italic'],
  ['LiberationSerif-BoldItalic.ttf', 'Liberation Serif', 'bold', 'italic'],
  ['LiberationSans-Regular.ttf', 'Liberation Sans', 'normal', 'normal'],
  ['LiberationSans-Bold.ttf', 'Liberation Sans', 'bold', 'normal'],
  ['LiberationSans-Italic.ttf', 'Liberation Sans', 'normal', 'italic'],
  ['LiberationSans-BoldItalic.ttf', 'Liberation Sans', 'bold', 'italic'],
]

/**
 * Start the core: fetch each font once and give the same bytes to the
 * engine and to the browser, so what is drawn is what was measured.
 */
export async function start(): Promise<Viewer> {
  await init()
  const viewer = new Viewer()
  const bufs = await Promise.all(
    FONTS.map(async ([file]) => {
      const r = await fetch(`${import.meta.env.BASE_URL}fonts/${file}`)
      if (!r.ok) throw new Error(`font ${file}: ${r.status}`)
      return r.arrayBuffer()
    }),
  )
  await Promise.all(
    FONTS.map(async ([, family, weight, style], i) => {
      const buf = bufs[i] as ArrayBuffer
      viewer.add_font(new Uint8Array(buf))
      const face = new FontFace(family, buf, { weight, style })
      document.fonts.add(await face.load())
    }),
  )
  return viewer
}

/** An opened document: its summary, structure and pages, read once. */
export class Opened {
  readonly summary: Summary
  readonly spec: PageSpec
  readonly structure: BlockInfo[]
  readonly outline: Heading[]
  /** Lines per page. */
  readonly pages: Line[][] = []
  /** Pages each paragraph (by ID) has lines on. */
  readonly paraPages = new Map<string, number[]>()
  /** Flat index → paragraph info. */
  readonly paras: ParaInfo[] = []

  constructor(
    readonly viewer: Viewer,
    bytes: Uint8Array,
  ) {
    this.summary = JSON.parse(viewer.open(bytes))
    this.spec = JSON.parse(viewer.page_spec())
    this.structure = JSON.parse(viewer.structure())
    this.outline = JSON.parse(viewer.outline())
    for (const b of this.structure) {
      if (b.t === 'p') this.paras.push(b)
      else for (const row of b.rows) for (const c of row) this.paras.push(...c.paras)
    }
    const n = viewer.page_count()
    for (let i = 0; i < n; i++) {
      const lines: Line[] = JSON.parse(viewer.page(i))
      this.pages.push(lines)
      for (const l of lines) {
        const s = this.paraPages.get(l.id)
        if (!s) this.paraPages.set(l.id, [i])
        else if (s[s.length - 1] !== i) s.push(i)
      }
    }
  }

  /** All lines of a paragraph, in order, with the page each is on. */
  linesOf(id: string): [Line, number][] {
    const out: [Line, number][] = []
    for (const p of this.paraPages.get(id) ?? []) {
      for (const l of this.pages[p] ?? []) if (l.id === id) out.push([l, p])
    }
    return out
  }

  /** Where paragraph `flat` starts: page and y in points. */
  where(flat: number): { page: number; y: number } | null {
    const c = this.viewer.locate(flat, 0)
    if (c.length < 5) return null
    return { page: c[0] as number, y: c[3] as number }
  }
}
