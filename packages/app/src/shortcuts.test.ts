// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// How a shortcut is written: symbols on a Mac, names elsewhere. No DOM.

import { describe, expect, it } from 'vitest'
import { ariaKeys, formatKeys, keysOfShortcut, matches, parseKeys } from './shortcuts'

describe('formatKeys', () => {
  it('writes symbols joined without plus on a Mac', () => {
    expect(formatKeys({ mod: true, key: 'b' }, true)).toBe('⌘B')
    // Apple's order: Control, Option, Shift, Command.
    expect(formatKeys({ mod: true, shift: true, key: '8' }, true)).toBe('⇧⌘8')
    expect(formatKeys({ mod: true, alt: true, key: '1' }, true)).toBe('⌥⌘1')
    expect(formatKeys({ mod: true, alt: true, shift: true, key: 'z' }, true)).toBe('⌥⇧⌘Z')
    expect(formatKeys({ shift: true, key: 'f3' }, true)).toBe('⇧F3')
  })

  it('writes names joined with plus elsewhere', () => {
    expect(formatKeys({ mod: true, key: 'b' }, false)).toBe('Ctrl+B')
    expect(formatKeys({ mod: true, shift: true, key: '8' }, false)).toBe('Ctrl+Skift+8')
    expect(formatKeys({ mod: true, alt: true, key: '1' }, false)).toBe('Ctrl+Alt+1')
    expect(formatKeys({ key: 'enter' }, false)).toBe('Enter')
    expect(formatKeys({ mod: true, key: '/' }, false)).toBe('Ctrl+/')
    expect(formatKeys(parseKeys('mod+shift+z'), false)).toBe('Ctrl+Skift+Z')
    expect(formatKeys(parseKeys('shift+f3'), false)).toBe('Skift+F3')
  })

  it('can show a modifier alone', () => {
    expect(formatKeys(parseKeys('mod'), true)).toBe('⌘')
    expect(formatKeys(parseKeys('mod'), false)).toBe('Ctrl')
    expect(formatKeys(parseKeys('shift'), false)).toBe('Skift')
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

  it('uses the spec name Escape for esc', () => {
    expect(ariaKeys(parseKeys('esc'), false)).toBe('Escape')
    expect(ariaKeys(parseKeys('mod+esc'), true)).toBe('Meta+Escape')
  })
})

describe('keysOfShortcut', () => {
  it('turns a shortcut of the table into keys', () => {
    expect(keysOfShortcut('bullets')).toEqual({ mod: true, shift: true, key: '8' })
    expect(keysOfShortcut('pageBreak')).toEqual({ mod: true, key: 'Enter' })
    expect(keysOfShortcut('heading1')).toEqual({ mod: true, alt: true, key: '1' })
  })
})

describe('the Danish keyboard', () => {
  // Shift+7 types `/` there: the palette's key, taken before the numbers shortcut.
  const key = (init: Partial<KeyboardEvent>) =>
    ({ altKey: false, metaKey: false, ctrlKey: false, shiftKey: false, ...init }) as KeyboardEvent
  it('reads Ctrl+Shift+7 as the palette, and the numbers shortcut only by the digit', () => {
    const da = key({ key: '/', code: 'Digit7', ctrlKey: true, shiftKey: true })
    expect(matches(da, 'palette')).toBe(true)
    const us = key({ key: '&', code: 'Digit7', ctrlKey: true, shiftKey: true })
    expect(matches(us, 'numbers')).toBe(true)
    expect(matches(us, 'palette')).toBe(false)
  })
})
