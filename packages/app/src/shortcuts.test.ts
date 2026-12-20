// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// How a shortcut is written: symbols on a Mac, names elsewhere. No DOM.

import { describe, expect, it } from 'vitest'
import {
  ariaKeys,
  ariaLabel,
  formatKeys,
  keysOfShortcut,
  label,
  matches,
  parseKeys,
} from './shortcuts'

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
    expect(formatKeys({ mod: true, shift: true, key: '8' }, false)).toBe('Ctrl+Shift+8')
    expect(formatKeys({ mod: true, alt: true, key: '1' }, false)).toBe('Ctrl+Alt+1')
    expect(formatKeys({ key: 'enter' }, false)).toBe('Enter')
    expect(formatKeys({ mod: true, key: '/' }, false)).toBe('Ctrl+/')
    expect(formatKeys(parseKeys('mod+shift+z'), false)).toBe('Ctrl+Shift+Z')
    expect(formatKeys(parseKeys('shift+f3'), false)).toBe('Shift+F3')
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

describe('the palette and the numbered list across layouts', () => {
  const key = (init: Partial<KeyboardEvent>) =>
    ({ altKey: false, metaKey: false, ctrlKey: false, shiftKey: false, ...init }) as KeyboardEvent
  it('reads Ctrl+Shift+7 as the numbers on a Danish keyboard, where Shift+7 types "/"', () => {
    const da = key({ key: '/', code: 'Digit7', ctrlKey: true, shiftKey: true })
    expect(matches(da, 'numbers')).toBe(true)
    expect(matches(da, 'palette')).toBe(false)
    const mac = key({ key: '/', code: 'Digit7', metaKey: true, shiftKey: true })
    expect(matches(mac, 'numbers')).toBe(true)
    expect(matches(mac, 'palette')).toBe(false)
  })
  it('reads Ctrl+Shift+7 as the numbers on a US keyboard too', () => {
    const us = key({ key: '&', code: 'Digit7', ctrlKey: true, shiftKey: true })
    expect(matches(us, 'numbers')).toBe(true)
    expect(matches(us, 'palette')).toBe(false)
  })
  it('reads Ctrl+/ without Shift as the palette', () => {
    const us = key({ key: '/', code: 'Slash', ctrlKey: true })
    expect(matches(us, 'palette')).toBe(true)
    expect(matches(us, 'numbers')).toBe(false)
    expect(
      matches(key({ key: '?', code: 'Slash', ctrlKey: true, shiftKey: true }), 'palette'),
    ).toBe(false)
  })
  it('reads Ctrl/Cmd+Shift+P as the palette on every layout', () => {
    for (const init of [
      { key: 'P', code: 'KeyP', ctrlKey: true, shiftKey: true },
      { key: 'p', code: 'KeyP', metaKey: true, shiftKey: true },
      // A layout where the P key types something else.
      { key: 'ж', code: 'KeyP', ctrlKey: true, shiftKey: true },
    ])
      expect(matches(key(init), 'palette')).toBe(true)
    expect(matches(key({ key: 'p', code: 'KeyP', ctrlKey: true }), 'palette')).toBe(false)
  })
  it('reads Ctrl/Cmd+K as the palette and Ctrl/Cmd+Shift+K as link', () => {
    expect(matches(key({ key: 'k', code: 'KeyK', metaKey: true }), 'palette')).toBe(true)
    expect(matches(key({ key: 'k', code: 'KeyK', ctrlKey: true }), 'palette')).toBe(true)
    expect(matches(key({ key: 'K', code: 'KeyK', metaKey: true, shiftKey: true }), 'palette')).toBe(
      false,
    )
    expect(matches(key({ key: 'K', code: 'KeyK', metaKey: true, shiftKey: true }), 'link')).toBe(
      true,
    )
  })
  it('reads Ctrl/Cmd+. as the palette on every layout, but not with Shift or Alt', () => {
    for (const init of [
      { key: '.', code: 'Period', ctrlKey: true },
      { key: '.', code: 'Period', metaKey: true },
      // A layout that puts "." on another key.
      { key: '.', code: 'Slash', ctrlKey: true },
    ])
      expect(matches(key(init), 'palette')).toBe(true)
    expect(
      matches(key({ key: ':', code: 'Period', ctrlKey: true, shiftKey: true }), 'palette'),
    ).toBe(false)
    expect(matches(key({ key: '.', code: 'Period', ctrlKey: true, altKey: true }), 'palette')).toBe(
      false,
    )
    expect(matches(key({ key: '.', code: 'Period' }), 'palette')).toBe(false)
    // Dvorak: the Period key types "e", and Ctrl+E is the centred paragraph.
    const dvorak = key({ key: 'e', code: 'Period', ctrlKey: true })
    expect(matches(dvorak, 'palette')).toBe(false)
    expect(matches(dvorak, 'alignCenter')).toBe(true)
  })
  it('shows Ctrl+K (the Mac symbol) as the palette label, and lists all fallbacks for aria', () => {
    expect(label('palette')).toBe(formatKeys({ mod: true, key: 'k' }))
    expect(label('palette')).toMatch(/^(Ctrl\+|⌘)K$/)
    expect(ariaLabel('palette')).toBe(
      [
        ariaKeys({ mod: true, key: 'k' }),
        ariaKeys({ mod: true, key: '.' }),
        ariaKeys({ mod: true, key: '/' }),
        ariaKeys({ mod: true, shift: true, key: 'p' }),
      ].join(' '),
    )
  })
})
