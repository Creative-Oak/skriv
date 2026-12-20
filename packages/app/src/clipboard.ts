// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The clipboard carries structure and formatting: `text/plain`, `text/html`,
// and skriv's own validated JSON blocks (`application/x-skriv` and `data-skriv`).
// External HTML is parsed once into an inert DOMParser document and mapped to
// sanitized blocks (dropping scripts, media, active tags, and unsafe URLs).

import type { ClipPicture } from './core-types'

/** A stretch of text with one set of character formatting. */
export interface Run {
  text: string
  b?: boolean
  i?: boolean
  u?: boolean
  /** Struck through. */
  s?: boolean
  /** Points. */
  size?: number
  /** `#rrggbb`. */
  color?: string
  /** Background (highlight) colour, `#rrggbb`. */
  bg?: string
  /** The font's name. */
  font?: string
  /** Other direct character properties, as the document keys them (skriv to skriv). */
  marks?: Record<string, string>
  /** The address the text links to: http, https, mailto or `#bookmark` (the core checks it again). */
  link?: string
  /** A picture's anchor (the chip): its frame and bytes (skriv to skriv). */
  pic?: ClipPicture
  /** A reference (its field, as the core keeps it): `text` is what it showed. */
  xref?: string
}

/** A paragraph (with style, heading level and list), or a table of cells of blocks. */
export interface Block {
  runs?: Run[]
  style?: string
  heading?: number
  list?: { ordered: boolean; level: number }
  table?: Block[][][]
}

// ------------------------------------------------------------------ out

const esc = (s: string): string =>
  s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
const escAttr = (s: string): string => esc(s).replace(/"/g, '&quot;')

const FAMILY = 'Δstyle:text-properties|fo:font-family'

/** An address that may leave or enter the document: http, https, mailto or a bookmark. */
function safeHref(href: string | null | undefined): string | undefined {
  const h = (href ?? '').trim()
  // White space and control characters can hide a scheme (`java\tscript:`).
  if (
    !h ||
    h.length > 2000 ||
    [...h].some((c) => /\s/.test(c) || c.charCodeAt(0) < 32 || (c >= '\u007f' && c <= '\u009f'))
  )
    return undefined
  return /^(https?:\/\/[^/]|mailto:[^?]|#.)/i.test(h) ? h : undefined
}

const tokenLabel = (label: string): string => label.replace(/[{}\n\r]/g, ' ').trim()

/** The token the plain-text flavour has in place of a picture's chip. */
export const figToken = (label: string): string => `%fig{${tokenLabel(label)}}`

const isBoxClip = (p: ClipPicture): boolean => !!p.src || !!p.texts?.length

const picToken = (p: ClipPicture): string =>
  isBoxClip(p) ? `%tekstboks{${tokenLabel(p.label)}}` : figToken(p.label)

const refToken = (label: string): string => `%ref{${tokenLabel(label)}}`

const IMAGE_MIMES = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp', 'image/svg+xml'])

function runHtml(r: Run): string {
  if (r.pic && isBoxClip(r.pic))
    return `<span>${esc((r.pic.texts ?? []).join(' ') || r.pic.label)}</span>`
  if (r.pic) {
    const mime = IMAGE_MIMES.has(r.pic.mime) ? r.pic.mime : 'image/png'
    if (!/^[A-Za-z0-9+/=]*$/.test(r.pic.bytes)) return ''
    return `<img src="data:${mime};base64,${r.pic.bytes}" alt="${escAttr(r.pic.label)}">`
  }
  let h = esc(r.text)
  if (r.text.includes('\t')) h = `<span style="white-space:pre">${h}</span>`
  const css: string[] = []
  if (r.color && /^#[0-9a-fA-F]{3,8}$/.test(r.color)) css.push(`color:${r.color}`)
  if (r.bg && /^#[0-9a-fA-F]{3,8}$/.test(r.bg)) css.push(`background-color:${r.bg}`)
  if (typeof r.size === 'number' && Number.isFinite(r.size) && r.size > 0)
    css.push(`font-size:${r.size}pt`)
  const family = r.font ? `'${r.font}'` : r.marks?.[FAMILY]
  if (family && /^[\w ,'"-]{1,80}$/.test(family))
    css.push(`font-family:${family.replace(/"/g, "'")}`)
  if (css.length) h = `<span style="${css.join(';')}">${h}</span>`
  const href = safeHref(r.link)
  if (href) h = `<a href="${escAttr(href)}">${h}</a>`
  if (r.s) h = `<s>${h}</s>`
  if (r.u) h = `<u>${h}</u>`
  if (r.i) h = `<i>${h}</i>`
  if (r.b) h = `<b>${h}</b>`
  return h
}

const runsHtml = (b: Block): string => (b.runs ?? []).map(runHtml).join('')

const isPlainPara = (b: Block): boolean => !b.heading && !b.list && !b.table

/** The blocks as HTML, with skriv's blocks in `data-skriv` on the outermost element. */
export function blocksToHtml(blocks: Block[], serialized?: string): string {
  const data = escAttr(serialized ?? JSON.stringify(blocks))
  const first = blocks[0]
  if (blocks.length === 1 && first && isPlainPara(first))
    return `<meta charset="utf-8"><span data-skriv="${data}">${runsHtml(first)}</span>`
  return `<meta charset="utf-8"><div data-skriv="${data}">${bodyHtml(blocks)}</div>`
}

function bodyHtml(blocks: Block[]): string {
  const out: string[] = []
  const open: string[] = []
  const closeTo = (depth: number) => {
    while (open.length > depth) out.push(`</li></${open.pop()}>`)
  }
  for (const b of blocks) {
    if (b.list && !b.table) {
      const tag = b.list.ordered ? 'ol' : 'ul'
      const depth = Math.min(b.list.level, open.length) + 1
      closeTo(depth)
      if (open.length === depth) {
        if (open[depth - 1] === tag) out.push('</li>')
        else closeTo(depth - 1)
      }
      while (open.length < depth) {
        out.push(`<${tag}>`)
        open.push(tag)
        if (open.length < depth) out.push('<li>')
      }
      out.push(`<li>${runsHtml(b)}`)
      continue
    }
    closeTo(0)
    if (b.table) out.push(tableHtml(b.table))
    else if (b.heading && b.heading >= 1 && b.heading <= 6)
      out.push(`<h${b.heading}>${runsHtml(b)}</h${b.heading}>`)
    else out.push(`<p>${runsHtml(b)}</p>`)
  }
  closeTo(0)
  return out.join('')
}

function tableHtml(rows: Block[][][]): string {
  const cell = (blocks: Block[]) => {
    const [only] = blocks
    return blocks.length === 1 && only && isPlainPara(only) ? runsHtml(only) : bodyHtml(blocks)
  }
  const tr = rows.map((r) => `<tr>${r.map((c) => `<td>${cell(c)}</td>`).join('')}</tr>`)
  return `<table border="1" cellspacing="0" cellpadding="4" style="border-collapse:collapse"><tbody>${tr.join('')}</tbody></table>`
}

/** The blocks as text: paragraphs apart by line breaks, a table's rows too (cells by tabs). */
export function blocksToText(blocks: Block[]): string {
  const lines: string[] = []
  for (const b of blocks) {
    if (b.table)
      for (const row of b.table) lines.push(row.map((c) => c.map(blockText).join(' ')).join('\t'))
    else lines.push(blockText(b))
  }
  return lines.join('\n')
}

const blockText = (b: Block): string =>
  (b.runs ?? []).map((r) => (r.pic ? picToken(r.pic) : r.xref ? refToken(r.text) : r.text)).join('')

/** Whether `blocks` contain any embedded picture or text-box clip. */
export function hasClipPicture(blocks: Block[]): boolean {
  for (const b of blocks) {
    for (const r of b.runs ?? []) if (r.pic) return true
    for (const row of b.table ?? []) for (const cell of row) if (hasClipPicture(cell)) return true
  }
  return false
}

// ------------------------------------------------------------------- in

const isRecord = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v)

const isOptStr = (v: unknown): boolean => v === undefined || typeof v === 'string'
const isOptBool = (v: unknown): boolean => v === undefined || typeof v === 'boolean'

function isValidPic(v: unknown): boolean {
  if (!isRecord(v)) return false
  if (
    typeof v.frame !== 'string' ||
    typeof v.bytes !== 'string' ||
    typeof v.label !== 'string' ||
    typeof v.mime !== 'string'
  )
    return false
  if (
    v.texts !== undefined &&
    (!Array.isArray(v.texts) || !v.texts.every((t) => typeof t === 'string'))
  )
    return false
  return isOptStr(v.src)
}

function isValidRun(v: unknown): v is Run {
  if (!isRecord(v) || typeof v.text !== 'string') return false
  if (!isOptBool(v.b) || !isOptBool(v.i) || !isOptBool(v.u) || !isOptBool(v.s)) return false
  if (v.size !== undefined && (typeof v.size !== 'number' || !Number.isFinite(v.size))) return false
  if (
    !isOptStr(v.color) ||
    !isOptStr(v.bg) ||
    !isOptStr(v.font) ||
    !isOptStr(v.link) ||
    !isOptStr(v.xref)
  )
    return false
  if (v.marks !== undefined) {
    if (!isRecord(v.marks)) return false
    for (const val of Object.values(v.marks)) if (typeof val !== 'string') return false
  }
  if (v.pic !== undefined && !isValidPic(v.pic)) return false
  return true
}

function isValidBlock(v: unknown, depth = 0): v is Block {
  if (depth > 8 || !isRecord(v)) return false
  if (v.runs !== undefined && (!Array.isArray(v.runs) || !v.runs.every(isValidRun))) return false
  if (!isOptStr(v.style)) return false
  if (v.heading !== undefined && (typeof v.heading !== 'number' || !Number.isFinite(v.heading)))
    return false
  if (v.list !== undefined) {
    if (
      !isRecord(v.list) ||
      typeof v.list.ordered !== 'boolean' ||
      typeof v.list.level !== 'number' ||
      !Number.isFinite(v.list.level)
    )
      return false
  }
  if (v.table !== undefined) {
    if (
      !Array.isArray(v.table) ||
      !v.table.every(
        (row) =>
          Array.isArray(row) &&
          row.every(
            (cell) => Array.isArray(cell) && cell.every((blk) => isValidBlock(blk, depth + 1)),
          ),
      )
    )
      return false
  }
  return true
}

/** Validate untrusted `application/x-skriv` or `data-skriv` JSON before it touches paste logic. */
export function parseBlocks(json: string): Block[] | null {
  try {
    const v: unknown = JSON.parse(json)
    if (Array.isArray(v) && v.length > 0 && v.every((b) => isValidBlock(b))) return v
  } catch {
    // Not valid skriv blocks.
  }
  return null
}

/** Skriv's own blocks from a clipboard, if valid; else parsed HTML blocks (single DOMParser pass). */
export function blocksFromClipboard(dt: DataTransfer): Block[] | null {
  const own = dt.getData('application/x-skriv')
  if (own) {
    const b = parseBlocks(own)
    if (b) return b
  }
  const html = dt.getData('text/html')
  if (!html) return null
  const doc = new DOMParser().parseFromString(html, 'text/html')
  const tagged = doc.querySelector('[data-skriv]')?.getAttribute('data-skriv')
  if (tagged) {
    const b = parseBlocks(tagged)
    if (b) return b
  }
  const blocks = new Importer().run(doc.body, { b: false, i: false, u: false, s: false })
  return blocks.length > 0 ? blocks : null
}

/** Whether pasting the blocks adds nothing to the text: one paragraph, no formatting. */
export function isPlainText(blocks: Block[]): boolean {
  const [b] = blocks
  return (
    blocks.length === 1 &&
    !!b &&
    !b.style &&
    isPlainPara(b) &&
    (b.runs ?? []).every(
      (r) =>
        !r.xref &&
        !r.b &&
        !r.i &&
        !r.u &&
        !r.s &&
        !r.size &&
        !r.color &&
        !r.bg &&
        !r.font &&
        !r.marks &&
        !r.pic &&
        !r.link,
    )
  )
}

const DROP = new Set([
  'SCRIPT',
  'STYLE',
  'HEAD',
  'META',
  'LINK',
  'TITLE',
  'NOSCRIPT',
  'IFRAME',
  'OBJECT',
  'EMBED',
  'IMG',
  'SVG',
  'CANVAS',
  'VIDEO',
  'AUDIO',
  'TEMPLATE',
  'BUTTON',
  'INPUT',
  'SELECT',
  'TEXTAREA',
  'O:P',
  'XML',
  'MAP',
  'AREA',
  'PICTURE',
  'SOURCE',
  'HR',
  'NAV',
])

const BLOCK = new Set([
  'P',
  'DIV',
  'H1',
  'H2',
  'H3',
  'H4',
  'H5',
  'H6',
  'LI',
  'BLOCKQUOTE',
  'PRE',
  'SECTION',
  'ARTICLE',
  'HEADER',
  'FOOTER',
  'MAIN',
  'ASIDE',
  'ADDRESS',
  'DL',
  'DT',
  'DD',
  'FIGURE',
  'FIGCAPTION',
  'CENTER',
  'FORM',
  'FIELDSET',
  'LEGEND',
  'CAPTION',
  'DETAILS',
  'SUMMARY',
  'BODY',
  'HTML',
])

interface Fmt {
  b: boolean
  i: boolean
  u: boolean
  s: boolean
  sup?: boolean | undefined
  sub?: boolean | undefined
  size?: number | undefined
  font?: string | undefined
  color?: string | undefined
  bg?: string | undefined
  link?: string | undefined
}

const NAMED_COLORS: Record<string, [number, number, number]> = {
  red: [180, 35, 24],
  crimson: [185, 28, 28],
  maroon: [128, 0, 0],
  blue: [31, 79, 122],
  navy: [20, 45, 95],
  indigo: [67, 56, 202],
  green: [27, 94, 58],
  teal: [15, 118, 110],
  purple: [107, 33, 168],
  orange: [180, 83, 9],
  brown: [124, 45, 18],
  gray: [90, 98, 112],
  grey: [90, 98, 112],
  yellow: [255, 241, 118],
}

function parseFontSizePt(raw: string | undefined): number | undefined {
  if (!raw) return undefined
  const m = /^([\d.]+)\s*(pt|px)$/i.exec(raw.trim())
  if (!m) return undefined
  const v = Number(m[1])
  if (!Number.isFinite(v) || v <= 0) return undefined
  const pt = m[2]?.toLowerCase() === 'px' ? v * 0.75 : v
  return pt >= 7 && pt <= 72 ? Math.round(pt * 2) / 2 : undefined
}

function mapFontFamily(raw: string | undefined): string | undefined {
  if (!raw) return undefined
  const n = raw.toLowerCase()
  if (/(mono|courier|consolas|menlo|fira code|jetbrains|source code)/.test(n))
    return 'Liberation Mono'
  if (/(carlito|calibri)/.test(n)) return 'Carlito'
  if (/(caladea|cambria)/.test(n)) return 'Caladea'
  if (/(sans|arial|helvetica|verdana|segoe|inter|roboto|aptos)/.test(n)) return 'Liberation Sans'
  if (/(serif|times|georgia|garamond)/.test(n)) return 'Liberation Serif'
  return undefined
}

interface Ctx {
  heading?: number
  list?: { ordered: boolean; level: number }
  pre: boolean
  lists: boolean[]
}

const MAX_DEPTH = 120
const MAX_NODES = 300_000
const MARK = '#fff176'

function colour(value: string | null | undefined): string | undefined {
  if (!value) return undefined
  const v = value.trim().toLowerCase()
  let rgb: [number, number, number] | null = null
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/.exec(v)
  if (hex?.[1]) {
    const h = hex[1].length === 3 ? [...hex[1]].map((c) => c + c).join('') : hex[1]
    rgb = [0, 2, 4].map((i) => Number.parseInt(h.slice(i, i + 2), 16)) as [number, number, number]
  } else if (v in NAMED_COLORS) {
    rgb = NAMED_COLORS[v] ?? null
  } else {
    const m = /^rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)/.exec(v)
    if (m) rgb = [Number(m[1]), Number(m[2]), Number(m[3])]
  }
  if (!rgb || rgb.some((c) => c > 255)) return undefined
  const [r, g, b] = rgb
  if (r < 0x20 && g < 0x20 && b < 0x20) return undefined
  if (r > 0xe0 && g > 0xe0 && b > 0xe0) return undefined
  return `#${rgb.map((c) => c.toString(16).padStart(2, '0')).join('')}`
}

function backgroundColour(value: string | null | undefined): string | undefined {
  if (!value) return undefined
  const a = /^rgba\([^)]*,\s*([\d.]+)\s*\)$/.exec(value.trim().toLowerCase())
  if (a && Number(a[1]) < 0.9) return undefined
  return colour(value)
}

function applyTagFormat(el: Element, out: Fmt): void {
  switch (el.tagName) {
    case 'B':
    case 'STRONG':
      out.b = true
      break
    case 'I':
    case 'EM':
    case 'CITE':
    case 'DFN':
    case 'VAR':
      out.i = true
      break
    case 'U':
    case 'INS':
      out.u = true
      break
    case 'S':
    case 'STRIKE':
    case 'DEL':
      out.s = true
      break
    case 'MARK':
      out.bg = MARK
      break
    case 'SUP':
      out.sup = true
      out.sub = false
      break
    case 'SUB':
      out.sub = true
      out.sup = false
      break
    case 'CODE':
    case 'KBD':
    case 'SAMP':
    case 'PRE':
      out.font = 'Liberation Mono'
      break
    case 'FONT':
      out.color = colour(el.getAttribute('color')) ?? out.color
      out.font = mapFontFamily(el.getAttribute('face') ?? undefined) ?? out.font
      break
    case 'A':
      if (el.hasAttribute('href')) out.link = safeHref(el.getAttribute('href'))
      break
  }
}

function applyStyleFormat(s: CSSStyleDeclaration | undefined, out: Fmt): void {
  if (!s) return
  const w = s.fontWeight
  if (w) {
    const n = Number(w)
    if (w === 'bold' || w === 'bolder' || n >= 600) out.b = true
    else if (w === 'normal' || w === 'lighter' || n < 600) out.b = false
  }
  if (s.fontStyle === 'italic' || s.fontStyle === 'oblique') out.i = true
  else if (s.fontStyle === 'normal') out.i = false
  const deco = `${s.textDecorationLine} ${s.textDecoration}`
  const noDeco = s.textDecorationLine === 'none' || s.textDecoration === 'none'
  if (deco.includes('underline')) out.u = true
  else if (noDeco) out.u = false
  if (deco.includes('line-through')) out.s = true
  else if (noDeco) out.s = false
  out.color = colour(s.color) ?? out.color
  out.bg = backgroundColour(s.backgroundColor) ?? out.bg
  out.size = parseFontSizePt(s.fontSize) ?? out.size
  out.font = mapFontFamily(s.fontFamily) ?? out.font
}

function formatOf(el: Element, fmt: Fmt): Fmt {
  const out = { ...fmt }
  applyTagFormat(el, out)
  applyStyleFormat((el as HTMLElement).style, out)
  return out
}

function hidden(el: Element): boolean {
  if (el.hasAttribute('hidden')) return true
  const s = (el as HTMLElement).style
  if (s && (s.display === 'none' || /mso-hide:\s*all/i.test(el.getAttribute('style') ?? '')))
    return true
  return el.tagName === 'SPAN' && /mso-list:\s*ignore/i.test(el.getAttribute('style') ?? '')
}

function wordList(el: Element): { ordered: boolean; level: number } | undefined {
  const m = /mso-list:\s*([^;"']*)/i.exec(el.getAttribute('style') ?? '')
  if (!m || /^\s*(ignore|none)\b/i.test(m[1] ?? '')) return undefined
  const level = Number(/level(\d+)/i.exec(m[1] ?? '')?.[1] ?? 1)
  let marker = ''
  for (const s of el.querySelectorAll('span')) {
    if (/mso-list:\s*ignore/i.test(s.getAttribute('style') ?? '')) {
      marker = (s.textContent ?? '').replace(/[\s\u00a0]/g, '')
      break
    }
  }
  return { ordered: /^[\p{L}\p{N}]+[.)]$/u.test(marker), level: Math.max(0, level - 1) }
}

function normalizeText(text: string, prev: Run | undefined, raw: boolean): string {
  let t = raw ? text : text.replace(/[ \t\r\n\f]+/g, ' ')
  const before = prev ? prev.text : ''
  if (!raw && (before === '' || before.endsWith(' ')) && t.startsWith(' ')) t = t.slice(1)
  return t.replace(/\u00a0/g, ' ')
}

function sameFormat(prev: Run, fmt: Fmt): boolean {
  return (
    prev.b === (fmt.b || undefined) &&
    prev.i === (fmt.i || undefined) &&
    prev.u === (fmt.u || undefined) &&
    prev.s === (fmt.s || undefined) &&
    prev.size === fmt.size &&
    prev.font === fmt.font &&
    prev.color === fmt.color &&
    prev.bg === fmt.bg &&
    prev.link === fmt.link &&
    prev.marks?.['Δstyle:text-properties|style:text-position'] ===
      (fmt.sup ? 'super 58%' : fmt.sub ? 'sub 58%' : undefined)
  )
}

function makeRun(text: string, fmt: Fmt, heading: number | undefined): Run {
  const run: Run = { text }
  if (fmt.b) run.b = true
  if (fmt.i) run.i = true
  if (fmt.u) run.u = true
  if (fmt.s) run.s = true
  if (fmt.size && !heading) run.size = fmt.size
  if (fmt.font) run.font = fmt.font
  if (fmt.bg) run.bg = fmt.bg
  if (fmt.link) run.link = fmt.link
  if (fmt.color && !heading) run.color = fmt.color
  if (fmt.sup || fmt.sub) {
    run.marks = {
      'Δstyle:text-properties|style:text-position': fmt.sup ? 'super 58%' : 'sub 58%',
    }
  }
  return run
}

function childBlockCtx(tag: string, el: Element, ctx: Ctx): Ctx {
  const next: Ctx = { ...ctx }
  if (/^H[1-6]$/.test(tag)) next.heading = Number(tag[1])
  if (tag === 'PRE') next.pre = true
  if (tag === 'UL' || tag === 'OL') {
    next.lists = [...ctx.lists, tag === 'OL']
    delete next.list
  } else if (tag === 'LI') {
    const ordered = ctx.lists[ctx.lists.length - 1] ?? false
    next.list = { ordered, level: Math.max(0, ctx.lists.length - 1) }
  } else if (tag === 'P') {
    const w = wordList(el)
    if (w) next.list = w
  }
  return next
}

class Importer {
  blocks: Block[] = []
  private cur: Block | null = null
  private nodes = 0

  run(root: Node, fmt: Fmt): Block[] {
    this.walk(root, fmt, { pre: false, lists: [] }, 0)
    this.flush()
    return tidy(this.blocks)
  }

  private flush(): void {
    const b = this.cur
    if (!b) return
    this.cur = null
    const runs = b.runs ?? []
    const last = runs[runs.length - 1]
    if (last) last.text = last.text.replace(/ +$/, '')
    if (runs.every((r) => r.text.trim() === '')) b.runs = []
    this.blocks.push(b)
  }

  private blank(ctx: Ctx): void {
    this.flush()
    this.blocks.push({ runs: [], ...props(ctx) })
  }

  private append(text: string, fmt: Fmt, ctx: Ctx, tabs = false, raw = false): void {
    if (tabs && !raw && text.includes('\t')) {
      text.split('\t').forEach((piece, i) => {
        if (i > 0) this.append('\t', fmt, ctx, false, true)
        if (piece) this.append(piece, fmt, ctx, false)
      })
      return
    }
    if (!this.cur) {
      if (/^[ \t\r\n\f]*$/.test(text)) return
      this.cur = { runs: [], ...props(ctx) }
    }
    const runs = this.cur.runs ?? []
    this.cur.runs = runs
    const prev = runs[runs.length - 1]
    const t = normalizeText(text, prev, raw)
    if (!t) return
    if (prev && sameFormat(prev, fmt)) {
      prev.text += t
      return
    }
    runs.push(makeRun(t, fmt, ctx.heading))
  }

  private walkText(node: Node, fmt: Fmt, ctx: Ctx): void {
    const data = node.nodeValue ?? ''
    if (!ctx.pre) {
      this.append(data, fmt, ctx, keepsWhite(node))
      return
    }
    const lines = data.replace(/\r\n?/g, '\n').split('\n')
    lines.forEach((line, i) => {
      if (i > 0) {
        if (this.cur) this.flush()
        else this.blank(ctx)
      }
      if (line) this.append(line.replace(/ /g, '\u00a0'), fmt, ctx, true)
    })
  }

  private walkElement(el: Element, nodeType: number, fmt: Fmt, ctx: Ctx, depth: number): void {
    const tag = el.tagName ?? ''
    if (DROP.has(tag) || (nodeType === 1 && hidden(el))) return
    if (tag === 'BR') {
      if (this.cur) this.flush()
      else this.blank(ctx)
      return
    }
    if (tag === 'TABLE') {
      this.flush()
      this.blocks.push(...table(el))
      return
    }
    const f = nodeType === 1 ? formatOf(el, fmt) : fmt
    if (!BLOCK.has(tag) && tag !== 'UL' && tag !== 'OL' && tag !== 'TR') {
      for (const c of el.childNodes) this.walk(c, f, ctx, depth + 1)
      return
    }
    this.flush()
    const next = childBlockCtx(tag, el, ctx)
    const before = this.blocks.length
    for (const c of el.childNodes) this.walk(c, f, next, depth + 1)
    this.flush()
    if (
      this.blocks.length === before &&
      (tag === 'P' || /^H[1-6]$/.test(tag)) &&
      /\u00a0/.test(el.textContent ?? '')
    )
      this.blank(next)
  }

  private walk(node: Node, fmt: Fmt, ctx: Ctx, depth: number): void {
    if (depth > MAX_DEPTH || ++this.nodes > MAX_NODES) return
    if (node.nodeType === 3) {
      this.walkText(node, fmt, ctx)
      return
    }
    if (node.nodeType !== 1 && node.nodeType !== 9 && node.nodeType !== 11) return
    this.walkElement(node as Element, node.nodeType, fmt, ctx, depth)
  }
}

function keepsWhite(node: Node): boolean {
  let el = node.parentElement
  for (let i = 0; el && i < 8; i++, el = el.parentElement) {
    const ws = el.style?.whiteSpace
    if (ws) return ws.startsWith('pre') || ws === 'break-spaces'
  }
  return false
}

function props(ctx: Ctx): Pick<Block, 'heading' | 'list'> {
  const p: Pick<Block, 'heading' | 'list'> = {}
  if (ctx.heading) p.heading = ctx.heading
  if (ctx.list) p.list = { ...ctx.list }
  return p
}

function table(el: Element): Block[] {
  const rows: Block[][][] = []
  for (const tr of el.querySelectorAll(
    ':scope > tr, :scope > thead > tr, :scope > tbody > tr, :scope > tfoot > tr',
  )) {
    const cells: Block[][] = []
    for (const td of tr.children) {
      if (td.tagName !== 'TD' && td.tagName !== 'TH') continue
      const fmt: Fmt = { b: td.tagName === 'TH', i: false, u: false, s: false }
      const blocks = new Importer().run(td, formatOf(td, fmt))
      cells.push(flattenTables(blocks))
    }
    if (cells.length > 0) rows.push(cells)
  }
  if (rows.length === 0) return []
  const only = rows.length === 1 && rows[0]?.length === 1 ? rows[0][0] : undefined
  return only ? only : [{ table: rows }]
}

function flattenTables(blocks: Block[]): Block[] {
  const out: Block[] = []
  for (const b of blocks) {
    if (!b.table) {
      out.push(b)
      continue
    }
    for (const row of b.table) {
      const runs: Run[] = []
      for (const cell of row)
        for (const p of cell) {
          if (runs.length > 0) runs.push({ text: ' ' })
          runs.push(...(p.runs ?? []))
        }
      out.push({ runs })
    }
  }
  return out
}

function tidy(blocks: Block[]): Block[] {
  const empty = (b: Block) =>
    !b.table && !b.list && !b.heading && (b.runs ?? []).every((r) => r.text === '')
  let a = 0
  let z = blocks.length
  while (a < z && blocks[a] && empty(blocks[a] as Block)) a++
  while (z > a && blocks[z - 1] && empty(blocks[z - 1] as Block)) z--
  return blocks.slice(a, z)
}

/**
 * HTML (from any source: LibreOffice, Word, Google Docs, a web page) as
 * blocks. Parsed in an inert document; nothing in it runs or loads.
 */
export function htmlToBlocks(html: string): Block[] {
  const doc = new DOMParser().parseFromString(html, 'text/html')
  return new Importer().run(doc.body, { b: false, i: false, u: false, s: false })
}

// ------------------------------------------------------------- tokens

/** The pictures of the last copy made here, by the plain text it put out (same copy: bytes known). */
let lastCopy: { text: string; pics: Map<string, ClipPicture> } | null = null

/** Drop any remembered picture bytes (called on editor destroy). */
export function clearLastCopy(): void {
  lastCopy = null
}

/** Remember the pictures of a copy, so its plain text can bring them back. */
export function rememberCopy(blocks: Block[], text: string): void {
  const pics = new Map<string, ClipPicture>()
  const walk = (bs: Block[]) => {
    for (const b of bs) {
      for (const r of b.runs ?? []) if (r.pic) pics.set(picToken(r.pic), r.pic)
      for (const row of b.table ?? []) for (const cell of row) walk(cell)
    }
  }
  walk(blocks)
  lastCopy = pics.size > 0 ? { text, pics } : null
}

/**
 * Plain text with `%fig{label}` tokens as blocks with the pictures they stand
 * for, if the bytes are known: from the same copy (`rememberCopy`), else
 * from the document (`find`). A token nothing knows stays text. Null when no
 * token was resolved. Nothing is fetched.
 */
export function figBlocks(
  text: string,
  find: (label: string, box: boolean) => ClipPicture | null,
): Block[] | null {
  if (!text.includes('%fig{') && !text.includes('%tekstboks{')) return null
  const same = lastCopy && lastCopy.text === text ? lastCopy.pics : null
  let any = false
  const blocks = text.split('\n').map((line): Block => {
    const runs: Run[] = []
    let at = 0
    for (const m of line.matchAll(/%(fig|tekstboks)\{([^{}\n]*)\}/g)) {
      const pic = same?.get(m[0]) ?? find(m[2] ?? '', m[1] === 'tekstboks')
      if (!pic) continue
      any = true
      if (m.index > at) runs.push({ text: line.slice(at, m.index) })
      runs.push({ text: '', pic })
      at = m.index + m[0].length
    }
    if (at < line.length) runs.push({ text: line.slice(at) })
    return { runs }
  })
  return any ? blocks : null
}
