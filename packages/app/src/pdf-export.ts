// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Direct client-side vector PDF 1.4 exporter driven by Skriv's exact Rust
// paginator layout (`doc.pages`, `doc.sizes`, `doc.cells`, `doc.furniture`,
// `doc.notes`, `doc.images`, `doc.outline`). Produces deterministic one-click
// PDFs with exact Portrait/Landscape page sizes, cell shading/borders, leaders,
// images, and clickable PDF outline bookmarks — no `window.print()` quirks.

import type { Doc } from './core'
import type { Border, CellBox, Line, PageImage, Run } from './core-types'

const HEX = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i

function parseRgb(hex: string | null | undefined): [number, number, number] | null {
  if (!hex) return null
  const m = HEX.exec(hex.trim())
  if (!m?.[1] || !m[2] || !m[3]) return null
  return [
    Number.parseInt(m[1], 16) / 255,
    Number.parseInt(m[2], 16) / 255,
    Number.parseInt(m[3], 16) / 255,
  ]
}

const n2 = (v: number): string => {
  const r = Math.round(v * 100) / 100
  return Object.is(r, -0) ? '0' : String(r)
}

/** Map layout family + weight + slant to one of the 12 PDF standard Type1 font resource names. */
function fontKey(family: string, bold: boolean, italic: boolean): string {
  const lower = family.toLowerCase()
  const base =
    lower.includes('mono') || lower.includes('courier')
      ? 'M'
      : lower.includes('sans') || lower.includes('carlito') || lower.includes('arial')
        ? 'S'
        : 'R'
  const idx = (bold ? 1 : 0) + (italic ? 2 : 0)
  return `F${base}${idx}`
}

const PDF_FONTS: Record<string, string> = {
  FR0: 'Times-Roman',
  FR1: 'Times-Bold',
  FR2: 'Times-Italic',
  FR3: 'Times-BoldItalic',
  FS0: 'Helvetica',
  FS1: 'Helvetica-Bold',
  FS2: 'Helvetica-Oblique',
  FS3: 'Helvetica-BoldOblique',
  FM0: 'Courier',
  FM1: 'Courier-Bold',
  FM2: 'Courier-Oblique',
  FM3: 'Courier-BoldOblique',
}

/** Encode JS string to WinAnsi (CP1252) PDF literal string bytes. */
const CP1252_EXT: Record<number, number> = {
  8364: 0x80,
  8218: 0x82,
  402: 0x83,
  8222: 0x84,
  8230: 0x85,
  8224: 0x86,
  8225: 0x87,
  710: 0x88,
  8240: 0x89,
  352: 0x8a,
  8249: 0x8b,
  338: 0x8c,
  381: 0x8e,
  8216: 0x91,
  8217: 0x92,
  8220: 0x93,
  8221: 0x94,
  8226: 0x95,
  8211: 0x96,
  8212: 0x97,
  732: 0x98,
  8482: 0x99,
  353: 0x9a,
  8250: 0x9b,
  339: 0x9c,
  382: 0x9e,
  376: 0x9f,
}

function pdfString(text: string): string {
  let out = '('
  for (const ch of text) {
    const cp = ch.codePointAt(0) ?? 32
    let byte = cp <= 0xff ? cp : (CP1252_EXT[cp] ?? 0x3f)
    if (byte < 0x20) byte = 0x20
    if (byte === 0x28 || byte === 0x29 || byte === 0x5c) {
      out += `\\${String.fromCharCode(byte)}`
    } else if (byte >= 0x20 && byte <= 0x7e) {
      out += String.fromCharCode(byte)
    } else {
      out += `\\${byte.toString(8).padStart(3, '0')}`
    }
  }
  return `${out})`
}

function pdfUtf16Title(text: string): string {
  let hex = 'FEFF'
  for (let i = 0; i < text.length; i++) {
    hex += text.charCodeAt(i).toString(16).padStart(4, '0').toUpperCase()
  }
  return `<${hex}>`
}

interface EmbeddedImg {
  name: string
  jpeg: Uint8Array
  w: number
  h: number
}

async function toJpegBytes(
  url: string,
): Promise<{ jpeg: Uint8Array; w: number; h: number } | null> {
  try {
    const img = new Image()
    img.crossOrigin = 'anonymous'
    await new Promise<void>((res, rej) => {
      img.onload = () => res()
      img.onerror = () => rej(new Error('img load failed'))
      img.src = url
    })
    const w = Math.max(1, img.naturalWidth || 1)
    const h = Math.max(1, img.naturalHeight || 1)
    const scale = Math.min(2, 1800 / Math.max(w, h))
    const cw = Math.max(1, Math.round(w * scale))
    const ch = Math.max(1, Math.round(h * scale))
    const canvas = document.createElement('canvas')
    canvas.width = cw
    canvas.height = ch
    const ctx = canvas.getContext('2d')
    if (!ctx) return null
    ctx.fillStyle = '#ffffff'
    ctx.fillRect(0, 0, cw, ch)
    ctx.drawImage(img, 0, 0, cw, ch)
    const blob = await new Promise<Blob | null>((r) => canvas.toBlob(r, 'image/jpeg', 0.92))
    if (!blob) return null
    return { jpeg: new Uint8Array(await blob.arrayBuffer()), w: cw, h: ch }
  } catch {
    return null
  }
}

function drawBorder(
  ops: string[],
  b: Border | null,
  x1: number,
  y1: number,
  x2: number,
  y2: number,
): void {
  if (!b || b.width <= 0) return
  const rgb = parseRgb(b.color) ?? [0, 0, 0]
  ops.push(
    `q ${n2(rgb[0])} ${n2(rgb[1])} ${n2(rgb[2])} RG ${n2(Math.max(b.width, 0.4))} w`,
    b.style === 'dotted'
      ? `[${n2(b.width)} ${n2(b.width * 1.5)}] 0 d`
      : b.style === 'dashed'
        ? `[${n2(b.width * 3)} ${n2(b.width * 2)}] 0 d`
        : '[] 0 d',
    `${n2(x1)} ${n2(y1)} m ${n2(x2)} ${n2(y2)} l S Q`,
  )
}

function drawCells(ops: string[], cells: CellBox[], pageH: number): void {
  for (const c of cells) {
    const bg = parseRgb(c.background)
    if (bg) {
      ops.push(
        `q ${n2(bg[0])} ${n2(bg[1])} ${n2(bg[2])} rg ${n2(c.x)} ${n2(pageH - c.y - c.h)} ${n2(c.w)} ${n2(c.h)} re f Q`,
      )
    }
  }
  for (const c of cells) {
    const topY = pageH - c.y
    const botY = pageH - (c.y + c.h)
    drawBorder(ops, c.top, c.x, topY, c.x + c.w, topY)
    drawBorder(ops, c.bottom, c.x, botY, c.x + c.w, botY)
    drawBorder(ops, c.left, c.x, topY, c.x, botY)
    drawBorder(ops, c.right, c.x + c.w, topY, c.x + c.w, botY)
  }
}

function drawRun(ops: string[], line: Line, r: Run, pageH: number): void {
  const x = r[0]
  const w = r[1]
  const text = r[2]
  const family = r[4]
  const size = r[5]
  const bold = r[6]
  const italic = r[7]
  const underline = r[9]
  const colorHex = r[10]
  const strike = r[11]
  const bgHex = r[12]
  const raise = r[13]
  const leader = r[14]
  const baselineY = pageH - (line.b - raise)

  const bg = parseRgb(bgHex)
  if (bg && w > 0) {
    ops.push(
      `q ${n2(bg[0])} ${n2(bg[1])} ${n2(bg[2])} rg ${n2(x)} ${n2(baselineY - size * 0.22)} ${n2(w)} ${n2(size * 1.12)} re f Q`,
    )
  }

  const fg = parseRgb(colorHex) ?? [0, 0, 0]
  if (leader && w > 0) {
    const ly = baselineY + 0.5
    const dash = leader === '.' ? '[1 2.4] 0 d' : leader === '-' ? '[3 2.5] 0 d' : '[] 0 d'
    ops.push(
      `q ${n2(fg[0])} ${n2(fg[1])} ${n2(fg[2])} RG 0.6 w ${dash} ${n2(x)} ${n2(ly)} m ${n2(x + w)} ${n2(ly)} l S Q`,
    )
    return
  }

  if (text && text !== '\uFFFC') {
    const fk = fontKey(family, bold, italic)
    ops.push(
      `BT /${fk} ${n2(size)} Tf ${n2(fg[0])} ${n2(fg[1])} ${n2(fg[2])} rg 1 0 0 1 ${n2(x)} ${n2(baselineY)} Tm ${pdfString(text)} Tj ET`,
    )
  }

  if (underline && w > 0) {
    const uy = baselineY - size * 0.14
    ops.push(
      `q ${n2(fg[0])} ${n2(fg[1])} ${n2(fg[2])} RG ${n2(Math.max(0.5, size * 0.06))} w ${n2(x)} ${n2(uy)} m ${n2(x + w)} ${n2(uy)} l S Q`,
    )
  }
  if (strike && w > 0) {
    const sy = baselineY + size * 0.3
    ops.push(
      `q ${n2(fg[0])} ${n2(fg[1])} ${n2(fg[2])} RG ${n2(Math.max(0.5, size * 0.06))} w ${n2(x)} ${n2(sy)} m ${n2(x + w)} ${n2(sy)} l S Q`,
    )
  }
}

function drawLines(ops: string[], lines: Line[], pageH: number): void {
  for (const l of lines) {
    for (const r of l.runs) drawRun(ops, l, r, pageH)
  }
}

function drawImages(
  ops: string[],
  imgs: PageImage[],
  pageH: number,
  imgMap: Map<string, EmbeddedImg>,
  frontOnly: boolean,
): void {
  for (const im of imgs) {
    if (Boolean(im.f) !== frontOnly) continue
    const emb = imgMap.get(im.href)
    if (!emb) continue
    const y = pageH - im.y - im.h
    if (im.st === 'shadow' || im.st === 'elevated' || im.st === 'card') {
      const off = im.st === 'elevated' ? 4.5 : 2.5
      ops.push(
        `q ${im.st === 'elevated' ? '0.82 0.84 0.87' : '0.88 0.89 0.91'} rg ${n2(im.x + off)} ${n2(y - off)} ${n2(im.w)} ${n2(im.h)} re f Q`,
      )
    }
    ops.push(`q ${n2(im.w)} 0 0 ${n2(im.h)} ${n2(im.x)} ${n2(y)} cm /${emb.name} Do Q`)
    if (im.st === 'frame') {
      ops.push(`q 0.75 w 0.80 0.82 0.86 RG ${n2(im.x)} ${n2(y)} ${n2(im.w)} ${n2(im.h)} re S Q`)
    }
  }
}

/** Generate a deterministic vector PDF 1.4 binary from the current Skriv document. */
export async function generatePdf(doc: Doc, title: string): Promise<Uint8Array> {
  const pageCount = Math.max(1, doc.pages.length)

  // Collect and embed unique images referenced on any page.
  const imgMap = new Map<string, EmbeddedImg>()
  let imgSeq = 0
  for (let p = 0; p < pageCount; p++) {
    const list = [
      ...(doc.images[p] ?? []),
      ...(doc.furniture[p]?.images ?? []),
      ...(doc.notes[p]?.images ?? []),
    ]
    for (const im of list) {
      if (!im.href || imgMap.has(im.href)) continue
      const url = doc.imageUrl(im.href)
      if (!url) continue
      const data = await toJpegBytes(url)
      if (data) imgMap.set(im.href, { name: `Im${++imgSeq}`, ...data })
    }
  }

  // Object allocation table: index 1..N (objNum = index).
  const objects: (string | Uint8Array)[] = ['']
  const alloc = (body: string | Uint8Array = ''): number => {
    objects.push(body)
    return objects.length - 1
  }

  const catalogObj = alloc()
  const pagesObj = alloc()
  const infoObj = alloc(
    `<< /Title ${pdfUtf16Title(title || 'Document')} /Producer (Skriv PDF Exporter) >>`,
  )

  // Register standard fonts with WinAnsiEncoding.
  const fontObjIds = new Map<string, number>()
  for (const [k, baseName] of Object.entries(PDF_FONTS)) {
    fontObjIds.set(
      k,
      alloc(`<< /Type /Font /Subtype /Type1 /BaseFont /${baseName} /Encoding /WinAnsiEncoding >>`),
    )
  }

  // Register embedded JPEG XObjects.
  const enc = new TextEncoder()
  const imgObjIds = new Map<string, number>()
  for (const emb of imgMap.values()) {
    const header = enc.encode(
      `<< /Type /XObject /Subtype /Image /Width ${emb.w} /Height ${emb.h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${emb.jpeg.length} >>\nstream\n`,
    )
    const footer = enc.encode('\nendstream')
    const full = new Uint8Array(header.length + emb.jpeg.length + footer.length)
    full.set(header, 0)
    full.set(emb.jpeg, header.length)
    full.set(footer, header.length + emb.jpeg.length)
    imgObjIds.set(emb.name, alloc(full))
  }

  const fontDict = [...fontObjIds.entries()].map(([k, id]) => `/${k} ${id} 0 R`).join(' ')
  const xobjDict = [...imgObjIds.entries()].map(([k, id]) => `/${k} ${id} 0 R`).join(' ')
  const resDict = `<< /Font << ${fontDict} >>${xobjDict ? ` /XObject << ${xobjDict} >>` : ''} >>`

  const pageObjIds: number[] = []
  for (let p = 0; p < pageCount; p++) {
    const [pw, ph] = doc.sizes[p] ?? [doc.spec.width, doc.spec.height]
    const ops: string[] = []
    const cells = doc.cells[p] ?? []
    const imgs = doc.images[p] ?? []
    const furn = doc.furniture[p]
    const notes = doc.notes[p]

    // 1. Background images & table cells
    drawImages(ops, imgs, ph, imgMap, false)
    if (furn) drawImages(ops, furn.images, ph, imgMap, false)
    drawCells(ops, cells, ph)
    if (furn) drawCells(ops, furn.cells, ph)

    // 2. Body, header/footer, and footnote text
    drawLines(ops, doc.pages[p] ?? [], ph)
    if (furn) drawLines(ops, furn.lines, ph)
    if (notes) {
      if (notes.rule) {
        const r = notes.rule
        const ry = ph - r.y
        ops.push(
          `q 0 0 0 RG ${n2(Math.max(0.5, r.h))} w ${n2(r.x)} ${n2(ry)} m ${n2(r.x + r.w)} ${n2(ry)} l S Q`,
        )
      }
      drawCells(ops, notes.cells, ph)
      drawLines(ops, notes.lines, ph)
    }

    // 3. Foreground ("In front of text") images
    drawImages(ops, imgs, ph, imgMap, true)

    const streamStr = ops.join('\n')
    const streamBytes = enc.encode(streamStr)
    const contentObj = alloc(`<< /Length ${streamBytes.length} >>\nstream\n${streamStr}\nendstream`)
    const pageObj = alloc(
      `<< /Type /Page /Parent ${pagesObj} 0 R /MediaBox [0 0 ${n2(pw)} ${n2(ph)}] /Resources ${resDict} /Contents ${contentObj} 0 R >>`,
    )
    pageObjIds.push(pageObj)
  }

  objects[pagesObj] =
    `<< /Type /Pages /Kids [${pageObjIds.map((id) => `${id} 0 R`).join(' ')}] /Count ${pageObjIds.length} >>`

  // Build PDF Outline Bookmarks from `doc.outline`!
  let outlinesRef = ''
  if (doc.outline.length > 0) {
    const outlineRoot = alloc()
    const itemIds: number[] = []
    const itemEntries: { id: number; title: string; pageObj: number; y: number }[] = []
    for (const h of doc.outline) {
      const pg = Math.max(0, Math.min(pageObjIds.length - 1, h.page ?? 0))
      const pageObj = pageObjIds[pg]
      if (pageObj === undefined) continue
      const [, ph] = doc.sizes[pg] ?? [doc.spec.width, doc.spec.height]
      const id = alloc()
      itemIds.push(id)
      itemEntries.push({ id, title: h.text, pageObj, y: Math.max(0, ph - 40) })
    }
    for (let i = 0; i < itemEntries.length; i++) {
      const it = itemEntries[i]
      if (!it) continue
      const prev = i > 0 ? ` /Prev ${itemIds[i - 1]} 0 R` : ''
      const next = i + 1 < itemEntries.length ? ` /Next ${itemIds[i + 1]} 0 R` : ''
      objects[it.id] =
        `<< /Title ${pdfUtf16Title(it.title)} /Parent ${outlineRoot} 0 R${prev}${next} /Dest [${it.pageObj} 0 R /XYZ 0 ${n2(it.y)} null] >>`
    }
    objects[outlineRoot] =
      `<< /Type /Outlines /First ${itemIds[0]} 0 R /Last ${itemIds[itemIds.length - 1]} 0 R /Count ${itemIds.length} >>`
    outlinesRef = ` /Outlines ${outlineRoot} 0 R /PageMode /UseOutlines`
  }

  objects[catalogObj] = `<< /Type /Catalog /Pages ${pagesObj} 0 R${outlinesRef} >>`

  // Serialize full PDF binary with byte-accurate xref table.
  const header = enc.encode('%PDF-1.4\n%\xE2\xE3\xCF\xD3\n')
  const chunks: Uint8Array[] = [header]
  const offsets: number[] = [0]
  let pos = header.length

  for (let i = 1; i < objects.length; i++) {
    offsets.push(pos)
    const head = enc.encode(`${i} 0 obj\n`)
    const body =
      typeof objects[i] === 'string' ? enc.encode(objects[i] as string) : (objects[i] as Uint8Array)
    const tail = enc.encode('\nendobj\n')
    chunks.push(head, body, tail)
    pos += head.length + body.length + tail.length
  }

  const xrefPos = pos
  let xref = `xref\n0 ${objects.length}\n0000000000 65535 f \n`
  for (let i = 1; i < offsets.length; i++) {
    xref += `${String(offsets[i]).padStart(10, '0')} 00000 n \n`
  }
  xref += `trailer\n<< /Size ${objects.length} /Root ${catalogObj} 0 R /Info ${infoObj} 0 R >>\nstartxref\n${xrefPos}\n%%EOF\n`
  chunks.push(enc.encode(xref))

  const total = chunks.reduce((s, c) => s + c.length, 0)
  const out = new Uint8Array(total)
  let offset = 0
  for (const c of chunks) {
    out.set(c, offset)
    offset += c.length
  }
  return out
}

/** Trigger an immediate one-click `.pdf` download of the current Skriv document. */
export async function downloadPdf(doc: Doc, title: string): Promise<void> {
  const bytes = await generatePdf(doc, title)
  const blob = new Blob([bytes.buffer as ArrayBuffer], { type: 'application/pdf' })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  const safe = (title || 'document').replace(/[\\/:*?"<>|]/g, '').trim() || 'document'
  a.href = url
  a.download = safe.endsWith('.pdf') ? safe : `${safe}.pdf`
  a.click()
  setTimeout(() => URL.revokeObjectURL(url), 5000)
}
