// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// How a shortcut is written: symbols on a Mac, names elsewhere. No DOM.

import { describe, expect, it } from 'vitest'
import { ariaKeys, formatKeys, keysOfShortcut, parseKeys } from './shortcuts'

describe('formatKeys', () => {
  it('writes symbols joined without plus on a Mac', () => {
    expect(formatKeys({ mod: true, key: 'b' }, true)).toBe('⌘B')
    expect(formatKeys({ mod: true, shift: true, key: '8' }, true)).toBe('⌘⇧8')
    expect(formatKeys({ mod: true, alt: true, key: '1' }, true)).toBe('⌘⌥1')
    expect(formatKeys({ shift: true, key: 'f3' }, true)).toBe('⇧F3')
  })

  it('writes names joined with plus elsewhere', () => {
    expect(formatKeys({ mod: true, key: 'b' }, false)).toBe('Ctrl+B')
    expect(formatKeys({ mod: true, shift: true, key: '8' }, false)).toBe('Ctrl+Shift+8')
    expect(formatKeys({ mod: true, alt: true, key: '1' }, false)).toBe('Ctrl+Alt+1')
    expect(formatKeys({ key: 'enter' }, false)).toBe('Enter')
    expect(formatKeys({ mod: true, key: '/' }, false)).toBe('Ctrl+/')
  })

  it('can show a modifier alone', () => {
    expect(formatKeys(parseKeys('mod'), true)).toBe('⌘')
    expect(formatKeys(parseKeys('mod'), false)).toBe('Ctrl')
    expect(formatKeys(parseKeys('shift'), false)).toBe('Shift')
  })
})

describe('parseKeys', () => {
  it('reads modifiers and the key', () => {
    expect(parseKeys('mod+shift+g')).toEqual({ mod: true, shift: true, key: 'g' })
    expect(parseKeys('esc')).toEqual({ key: 'esc' })
    expect(parseKeys('mod+/')).toEqual({ mod: true, key: '/' })
  })
})

describe('ariaKeys', () => {
  it('names Meta on a Mac and Control elsewhere', () => {
    expect(ariaKeys({ mod: true, shift: true, key: '8' }, true)).toBe('Meta+Shift+8')
    expect(ariaKeys({ mod: true, key: 'b' }, false)).toBe('Control+B')
  })
})

describe('keysOfShortcut', () => {
  it('turns a shortcut of the table into keys', () => {
    expect(keysOfShortcut('bullets')).toEqual({ mod: true, shift: true, key: '8' })
    expect(keysOfShortcut('pageBreak')).toEqual({ mod: true, key: 'Enter' })
    expect(keysOfShortcut('heading1')).toEqual({ mod: true, alt: true, key: '1' })
  })
})
