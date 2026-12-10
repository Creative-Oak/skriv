// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Where the person's choices are kept: `skriv.<name>` in the standalone app
// (so what people have chosen survives), `skriv.embed.<name>` in an embed.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { pref, prefKey, prefsPrefix, setPref, usePrefs } from './prefs'

describe('prefs', () => {
  let store: Record<string, string>
  beforeEach(() => {
    store = {}
    vi.stubGlobal('localStorage', {
      getItem: (k: string) => store[k] ?? null,
      setItem: (k: string, v: string) => {
        store[k] = v
      },
    })
  })
  afterEach(() => {
    usePrefs(false)
    vi.unstubAllGlobals()
  })

  it('keeps the standalone keys as they were', () => {
    usePrefs(false)
    expect(prefKey('anchors')).toBe('skriv.anchors')
    setPref('outline', '1')
    expect(store).toEqual({ 'skriv.outline': '1' })
    expect(pref('outline')).toBe('1')
  })

  it("namespaces an embed by the host's id, cleaned", () => {
    usePrefs(true, 'left')
    setPref('outline', '1')
    usePrefs(true, 'right')
    expect(pref('outline')).toBeNull()
    setPref('outline', '0')
    usePrefs(true, 'a b/c.d')
    expect(prefKey('x')).toBe('skriv.embed.a_b_c_d.x')
    expect(store).toEqual({ 'skriv.embed.left.outline': '1', 'skriv.embed.right.outline': '0' })
  })

  it('an empty namespace, or one in the standalone app, changes nothing', () => {
    usePrefs(true, '')
    expect(prefKey('x')).toBe('skriv.embed.x')
    usePrefs(false, 'left')
    expect(prefKey('x')).toBe('skriv.x')
  })

  it("keeps an embed's choices apart from the host page's", () => {
    store['skriv.outline'] = '1'
    usePrefs(true)
    expect(pref('outline')).toBeNull()
    setPref('outline', '0')
    expect(store).toEqual({ 'skriv.outline': '1', 'skriv.embed.outline': '0' })
  })

  it('keeps two mounted editors with different Scope prefixes isolated', () => {
    const scopeA = { prefPrefix: prefsPrefix(true, 'docA') }
    const scopeB = { prefPrefix: prefsPrefix(true, 'docB') }
    setPref('outline', '1', scopeA)
    setPref('outline', '0', scopeB)
    expect(pref('outline', scopeA)).toBe('1')
    expect(pref('outline', scopeB)).toBe('0')
    expect(prefKey('anchors', scopeA)).toBe('skriv.embed.docA.anchors')
    expect(prefKey('anchors', scopeB)).toBe('skriv.embed.docB.anchors')
  })

  it('forgets quietly where storage is refused', () => {
    vi.stubGlobal('localStorage', {
      getItem: () => {
        throw new Error('blocked')
      },
      setItem: () => {
        throw new Error('blocked')
      },
    })
    expect(pref('anchors')).toBeNull()
    expect(() => setPref('anchors', '1')).not.toThrow()
  })
})
