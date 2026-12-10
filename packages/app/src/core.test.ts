// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Security checks for image URL creation: SVG images must use an opaque-origin
// data URL (never a same-origin blob URL that could execute embedded script in
// the host origin), and active non-image MIME types are downgraded.

import { afterEach, describe, expect, it, vi } from 'vitest'
import { buildImageUrl } from './core'

describe('buildImageUrl', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('returns null for empty bytes', () => {
    expect(buildImageUrl(new Uint8Array(0), 'image/png')).toBeNull()
    expect(buildImageUrl(new Uint8Array(0), 'image/svg+xml')).toBeNull()
  })

  it('encodes image/svg+xml as an opaque-origin base64 data URL without createObjectURL', () => {
    const createSpy = vi.spyOn(URL, 'createObjectURL')
    const svg = new TextEncoder().encode(
      '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>',
    )
    const url = buildImageUrl(svg, 'image/svg+xml')
    expect(createSpy).not.toHaveBeenCalled()
    expect(url).toMatch(/^data:image\/svg\+xml;base64,[A-Za-z0-9+/=]+$/)
    const decoded = atob((url as string).slice('data:image/svg+xml;base64,'.length))
    expect(decoded).toContain('<svg')
  })

  it('uses blob URLs for allowlisted raster image types and downgrades non-image types', () => {
    const seen: string[] = []
    vi.spyOn(URL, 'createObjectURL').mockImplementation((blob) => {
      seen.push((blob as Blob).type)
      return `blob:mock/${seen.length}`
    })
    expect(buildImageUrl(new Uint8Array([137, 80, 78, 71]), 'image/png')).toBe('blob:mock/1')
    expect(buildImageUrl(new Uint8Array([60, 104, 116, 109, 108]), 'text/html')).toBe('blob:mock/2')
    expect(seen).toEqual(['image/png', 'application/octet-stream'])
  })
})
