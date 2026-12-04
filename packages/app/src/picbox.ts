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
