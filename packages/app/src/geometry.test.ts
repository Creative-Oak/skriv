// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Per-editor Geometry isolation: two mounted editors with different page sizes
// and zoom levels must never overwrite each other's scale or cumulative tops.

import { describe, expect, it } from 'vitest'
import { GAP, Geometry, PX_100 } from './geometry'

describe('Geometry multi-instance isolation', () => {
  it('keeps scale, page sizes, and tops isolated per editor instance', () => {
    const a = new Geometry()
    const b = new Geometry()

    a.setPages([
      [595, 842],
      [842, 595], // landscape page 2
    ])
    a.setScale(PX_100)

    b.setPages([[400, 500]])
    b.setScale(PX_100 * 1.5)

    // Editor B's mutations must not affect Editor A.
    expect(a.px).toBe(PX_100)
    expect(b.px).toBe(PX_100 * 1.5)
    expect(a.pageTop(0)).toBe(0)
    expect(a.pageTop(1)).toBeCloseTo(842 * PX_100 + GAP, 5)
    expect(a.docWidth()).toBeCloseTo(842 * PX_100, 5)
    expect(b.docWidth()).toBeCloseTo(400 * PX_100 * 1.5, 5)
    expect(a.pageAt(a.pageTop(1) + 10)).toBe(1)
    expect(b.pageAt(1000)).toBe(0)
  })

  it('computes visiblePageRange accurately across mixed portrait and landscape pages', () => {
    const g = new Geometry()
    g.setPages([
      [595, 842],
      [842, 595],
      [595, 842],
    ])
    g.setScale(1) // 1 px per pt for easy mental math
    const scroller = { scrollTop: 900, clientHeight: 400 } as HTMLElement
    const docEl = { offsetTop: 0 } as HTMLElement
    // Viewport [900, 1300], margin 0 -> overlaps page 1 ([866, 1461]) only.
    expect(g.visiblePageRange(scroller, docEl, 3, 0)).toEqual({ first: 1, last: 1 })
    // With 0.5 viewport margin ([700, 1500]) -> overlaps pages 0, 1, 2.
    expect(g.visiblePageRange(scroller, docEl, 3, 0.5)).toEqual({ first: 0, last: 2 })
  })
})
