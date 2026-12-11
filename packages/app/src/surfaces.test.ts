// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// UTF-16 diffing shared by EditContextSurface and TextareaSurface, including
// surrogate-pair boundary safety for emoji and astral Unicode characters.

import { describe, expect, it } from 'vitest'
import { diffUtf16, toChars, toUnits } from './surfaces'

function applyDiff(old: string, next: string): string {
  const { pre, suf } = diffUtf16(old, next)
  return old.slice(0, pre) + next.slice(pre, next.length - suf) + old.slice(old.length - suf)
}

describe('diffUtf16', () => {
  it('keeps edits on the intended side of repeated characters', () => {
    expect(diffUtf16('aa', 'a', 0)).toEqual({ pre: 0, suf: 1 })
    expect(diffUtf16('a', 'aa', 0)).toEqual({ pre: 0, suf: 1 })
    expect(diffUtf16('😀😀', '😀', 0)).toEqual({ pre: 0, suf: 2 })
  })

  it('maps every caret offset in mixed BMP and astral text', () => {
    const text = 'a😀æ👩‍💻é'
    for (let offset = 0; offset <= text.length; offset++) {
      expect(toChars(text, offset)).toBe([...text.slice(0, offset)].length)
      expect(toUnits(text, offset)).toBe([...text].slice(0, offset).join('').length)
    }
  })

  it('handles plain insertions, deletions, replacements, and identical strings', () => {
    for (const [a, b] of [
      ['', ''],
      ['hej', 'hej'],
      ['', 'hej'],
      ['hej', ''],
      ['hej verden', 'hej skønne verden'],
      ['hej skønne verden', 'hej verden'],
      ['abc', 'axc'],
    ] as const) {
      expect(applyDiff(a, b), `${a} -> ${b}`).toBe(b)
    }
  })

  it('never splits a UTF-16 surrogate pair on prefix or suffix boundaries', () => {
    // 😀 (\uD83D\uDE00) and 😁 (\uD83D\uDE01) share the same high surrogate \uD83D!
    const { pre, suf } = diffUtf16('😀', '😁')
    expect(pre).toBe(0)
    expect(suf).toBe(0)
    expect(applyDiff('😀', '😁')).toBe('😁')

    // Shared low surrogate on the suffix side (\uD83D\uDC00 vs \uD83E\uDC00).
    const s1 = 'x\uD83D\uDC00y'
    const s2 = 'x\uD83E\uDC00y'
    const d = diffUtf16(s1, s2)
    expect(d.pre).toBe(1)
    expect(d.suf).toBe(1)
    expect(applyDiff(s1, s2)).toBe(s2)

    // Inserting before and after astral characters.
    expect(applyDiff('a😀b', 'a😀😀b')).toBe('a😀😀b')
    expect(applyDiff('a😀😀b', 'a😀b')).toBe('a😀b')
  })
})
