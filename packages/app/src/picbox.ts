// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// How a picture is put on a page, shared by the view and the print drawing so
// they match: the box the core placed (`x, y, w, h`), the picture's own size
// inside it when it is turned (`pw`, `ph`, `r` degrees clockwise) and what is
// cut off its edges (`cl`: top, right, bottom, left, fractions of the picture).
//
// A cropped picture is drawn whole, scaled up so the part that stays fills
// the frame, and clipped to the frame (`clip-path`); it is turned about the
// frame's centre. One element either way: the alternative text stays on it.

import type { PageImage } from './core'
import { font, runLook, runPos } from './geometry'

/**
 * The inline style that puts `im` at `(x0, y0)` plus its place (CSS pixels,
 * `px` per point): `y0` is the top of its page in the view, 0 on a print page.
 */
export function imageStyle(im: PageImage, px: number, x0 = 0, y0 = 0): string {
  const turned = !!im.r && im.pw !== undefined && im.ph !== undefined
  // The visible frame's own size and the centre of the box it is in.
  const w = turned ? (im.pw as number) : im.w
  const h = turned ? (im.ph as number) : im.h
  const cx = x0 + (im.x + im.w / 2) * px
  const cy = y0 + (im.y + im.h / 2) * px
  const cl = im.cl
  let iw = w
  let ih = h
  let ox = 0
  let oy = 0
  let clip = ''
  if (cl) {
    iw = w / (1 - cl[1] - cl[3])
    ih = h / (1 - cl[0] - cl[2])
    ox = cl[3] * iw
    oy = cl[0] * ih
    const q = (v: number) => `${(v * px).toFixed(2)}px`
    clip = `;clip-path:inset(${q(cl[0] * ih)} ${q(cl[1] * iw)} ${q(cl[2] * ih)} ${q(cl[3] * iw)})`
  }
  const left = cx - (w * px) / 2 - ox * px
  const top = cy - (h * px) / 2 - oy * px
  let s = `left:${left.toFixed(2)}px;top:${top.toFixed(2)}px;width:${(iw * px).toFixed(2)}px;height:${(ih * px).toFixed(2)}px${clip}`
  if (turned) {
    s += `;transform-origin:${((ox + w / 2) * px).toFixed(2)}px ${((oy + h / 2) * px).toFixed(2)}px;transform:rotate(${im.r}deg)`
  }
  return s
}

const HEX = /^#[0-9a-fA-F]{6}$/
const NS = 'http://www.w3.org/2000/svg'

/** `#rrggbb` only: a colour from a file is never put in a style as it is. */
const colour = (c: string | null | undefined): string | null => (c && HEX.test(c) ? c : null)

/**
 * A text box or a shape (`im.bx`): one element at the box the core placed,
 * holding the drawing (SVG: fill and outline, or a light dashed box for what
 * is not drawn) and the lines of its text, placed by the core like any
 * other text. The text is real text in this element, so Find reaches it and a
 * screen reader reads it where the box is in the paragraph. `px` is the CSS
 * pixels per point (the geometry's scale must be the same).
 */
export function boxEl(
  im: PageImage,
  px: number,
  x0 = 0,
  y0 = 0,
  src: string | null = null,
): HTMLElement | null {
  const b = im.bx
  if (!b) return null
  const el = document.createElement('span')
  el.className = `shape-box shape-${b.k}`
  el.style.cssText = `left:${(x0 + im.x * px).toFixed(2)}px;top:${(y0 + im.y * px).toFixed(2)}px;width:${(im.w * px).toFixed(2)}px;height:${(im.h * px).toFixed(2)}px`
  if (im.f) el.classList.add('front')
  const w = im.w * px
  const h = im.h * px
  const svg = document.createElementNS(NS, 'svg')
  svg.setAttribute('width', `${w}`)
  svg.setAttribute('height', `${h}`)
  svg.setAttribute('aria-hidden', 'true')
  svg.setAttribute('style', 'position:absolute;left:0;top:0;overflow:visible')
  const fill = colour(b.f)
  const stroke = colour(b.s)
  const sw = Math.max(b.w * px, stroke ? 0.5 : 0)
  const set = (e: Element, v: Record<string, string>) => {
    for (const k in v) e.setAttribute(k, v[k] as string)
    return e
  }
  const look = {
    fill: fill ?? 'none',
    stroke: stroke ?? 'none',
    'stroke-width': `${sw}`,
  }
  const g = sw / 2
  switch (b.k) {
    case 'ellipse':
      svg.append(
        set(document.createElementNS(NS, 'ellipse'), {
          cx: `${w / 2}`,
          cy: `${h / 2}`,
          rx: `${Math.max(w / 2 - g, 0)}`,
          ry: `${Math.max(h / 2 - g, 0)}`,
          ...look,
        }),
      )
      break
    case 'line':
    case 'line-up':
      svg.append(
        set(document.createElementNS(NS, 'line'), {
          x1: '0',
          y1: b.k === 'line' ? '0' : `${h}`,
          x2: `${w}`,
          y2: b.k === 'line' ? `${h}` : '0',
          fill: 'none',
          stroke: stroke ?? '#000000',
          'stroke-width': `${sw || px}`,
        }),
      )
      break
    case 'ph':
      svg.append(
        set(document.createElementNS(NS, 'rect'), {
          x: '0.5',
          y: '0.5',
          width: `${Math.max(w - 1, 0)}`,
          height: `${Math.max(h - 1, 0)}`,
          fill: 'none',
          stroke: '#9aa0a6',
          'stroke-width': '1',
          'stroke-dasharray': '4 3',
        }),
      )
      break
    default:
      svg.append(
        set(document.createElementNS(NS, 'rect'), {
          x: `${g}`,
          y: `${g}`,
          width: `${Math.max(w - sw, 0)}`,
          height: `${Math.max(h - sw, 0)}`,
          rx: b.k === 'round' ? `${Math.min(w, h) / 6}` : '0',
          ...look,
        }),
      )
  }
  el.append(svg)
  // A captioned picture: the picture is the top of the frame (the foot when the caption is above).
  if (b.pic && src) {
    const img = document.createElement('img')
    img.src = src
    img.alt = im.alt || ''
    img.draggable = false
    const ph = Math.min(b.pic.h, im.h)
    const top = b.pic.above ? im.h - ph : 0
    img.style.cssText = `position:absolute;left:0;top:${(top * px).toFixed(2)}px;width:${w.toFixed(2)}px;height:${(ph * px).toFixed(2)}px`
    el.append(img)
  }
  for (const l of im.in ?? []) {
    for (const r of l.runs) {
      const t = document.createElement('span')
      t.className = 'br'
      t.textContent = r[2]
      const { x, y } = runPos(l, r)
      const ws = r[8] ? `;word-spacing:${r[8] * px}px` : ''
      t.style.cssText = `left:${x}px;top:${y}px;font:${font(r)}${ws}${runLook(r)}`
      el.append(t)
    }
  }
  return el
}
