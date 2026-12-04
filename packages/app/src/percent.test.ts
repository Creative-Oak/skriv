// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The `%` token before the caret, the literal `%`, and which commands a typed
// word stands for. No DOM.

import { describe, expect, it } from 'vitest'
import './command-set'
import { type Actions, type Ctx, registry } from './commands'
import { candidates, tokenAt, waitingPercent } from './percent'

const ctx = (over: Partial<Ctx> = {}): Ctx => ({
  ed: null,
  doc: null,
  readOnly: false,
  embed: false,
  versions: false,
  app: {} as Actions,
  say: () => undefined,
  ...over,
})

const ids = (name: string, braces = false) =>
  candidates(registry, ctx(), name, braces).map((c) => c.id)

describe('tokenAt', () => {
  it('finds %word at the end', () => {
    expect(tokenAt('Se %dato')).toEqual({ start: 3, name: 'dato', args: null, closed: false })
    expect(tokenAt('%h1')).toMatchObject({ start: 0, name: 'h1' })
  })

  it('needs a letter directly after the %', () => {
    expect(tokenAt('Rabat 25 %')).toBeNull()
    expect(tokenAt('25 % af')).toBeNull()
    expect(tokenAt('%')).toBeNull()
    expect(tokenAt('% dato')).toBeNull()
  })

  it('needs the % to start a word', () => {
    expect(tokenAt('50%dato')).toBeNull()
    expect(tokenAt('abc%dato')).toBeNull()
    expect(tokenAt('%%dato')).toBeNull()
  })

  it('stops at a space or punctuation after the word', () => {
    expect(tokenAt('%dato ')).toBeNull()
    expect(tokenAt('%dato,')).toBeNull()
  })

  it('takes Danish letters', () => {
    expect(tokenAt('%brødtekst')?.name).toBe('brødtekst')
  })

  it('reads braces as the argument, open or closed', () => {
    expect(tokenAt('%fig{kort')).toMatchObject({ name: 'fig', args: 'kort', closed: false })
    expect(tokenAt('%fig{kort}')).toMatchObject({ name: 'fig', args: 'kort', closed: true })
    expect(tokenAt('%fig{}')).toMatchObject({ args: '', closed: true })
  })

  it('counts the start in characters, not UTF-16 units', () => {
    expect(tokenAt('😀 %dato')?.start).toBe(2)
  })
})

describe('waitingPercent', () => {
  it('is true after a % that starts a word', () => {
    expect(waitingPercent('Se %')).toBe(true)
    expect(waitingPercent('%')).toBe(true)
  })

  it('is false after a number or a letter, or a second %', () => {
    expect(waitingPercent('25%')).toBe(false)
    expect(waitingPercent('a%')).toBe(false)
    expect(waitingPercent('%%')).toBe(false)
    expect(waitingPercent('Se ')).toBe(false)
  })
})

describe('candidates', () => {
  it('puts the keyword that starts with the word first', () => {
    expect(ids('da')[0]).toBe('date')
    expect(ids('h')).toEqual(expect.arrayContaining(['heading-1', 'heading-2', 'heading-3']))
    expect(ids('h1')[0]).toBe('heading-1')
  })

  it('finds by the English name too', () => {
    expect(ids('footnote')).toContain('footnote')
    expect(ids('date')).toContain('date')
  })

  it('finds Danish keywords with and without æøå', () => {
    expect(ids('brodtekst')).toContain('body-text')
    expect(ids('brød')).toContain('body-text')
  })

  it('offers only commands with a % keyword', () => {
    const all = candidates(registry, ctx(), '', false).map((c) => c.id)
    expect(all.length).toBeGreaterThanOrEqual(14)
    for (const c of candidates(registry, ctx(), '', false)) expect(c.percent).toBeTruthy()
    expect(all).not.toContain('bold')
  })

  it('with braces, only the command with that keyword that takes an argument', () => {
    expect(ids('fig', true)).toEqual(['picture'])
    expect(ids('dato', true)).toEqual(['date'])
    expect(ids('toc', true)).toEqual([])
    expect(ids('nonsense', true)).toEqual([])
  })

  it('gives nothing for a word nothing matches', () => {
    expect(ids('zzzqqq')).toEqual([])
  })
})
