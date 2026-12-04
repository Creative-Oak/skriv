// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The matcher behind the palette and the `%` menu: letters in order, Danish
// letters the way people type them, several names at once.

import { describe, expect, it } from 'vitest'
import { fold, fuzzy, score } from './fuzzy'

describe('fold', () => {
  it('keeps æøå in the plain form and spells them in the others', () => {
    expect(fold('Brødtekst')).toBe('brødtekst')
    expect(fold('Brødtekst', 'ascii')).toBe('brodtekst')
    expect(fold('Brødtekst', 'digraph')).toBe('broedtekst')
    expect(fold('Måned æble', 'digraph')).toBe('maaned aeble')
    expect(fold('Café', 'ascii')).toBe('cafe')
  })
})

describe('fuzzy', () => {
  it('finds letters in order, and nothing else', () => {
    expect(fuzzy('sk', 'Skriftstørrelse')).not.toBeNull()
    expect(fuzzy('skst', 'Skriftstørrelse')).not.toBeNull()
    expect(fuzzy('stsk', 'Skriftstørrelse')).toBeNull()
    expect(fuzzy('xyz', 'Skriftstørrelse')).toBeNull()
  })

  it('is not case sensitive', () => {
    expect(fuzzy('FED', 'fed')).toBe(fuzzy('fed', 'FED'))
    expect(fuzzy('FED', 'fed')).not.toBeNull()
  })

  it('takes æ, ø and å as typed, and as an ASCII fallback', () => {
    expect(fuzzy('brød', 'Brødtekst')).not.toBeNull()
    expect(fuzzy('brod', 'Brødtekst')).not.toBeNull()
    expect(fuzzy('broed', 'Brødtekst')).not.toBeNull()
    expect(fuzzy('størrelse', 'Skriftstørrelse')).not.toBeNull()
    expect(fuzzy('stoerrelse', 'Skriftstørrelse')).not.toBeNull()
    expect(fuzzy('hævet', 'Hævet skrift')).not.toBeNull()
    expect(fuzzy('haevet', 'Hævet skrift')).not.toBeNull()
    expect(fuzzy('sænket', 'Sænket skrift')).not.toBeNull()
    expect(fuzzy('aeble', 'æble')).not.toBeNull()
    expect(fuzzy('aa', 'å')).not.toBeNull()
    expect(fuzzy('å', 'aa')).not.toBeNull()
    expect(fuzzy('ø', 'ø')).not.toBeNull()
  })

  it('ranks an exact name over a prefix over a word start over scattered letters', () => {
    const exact = fuzzy('fed', 'Fed') as number
    const prefix = fuzzy('fed', 'Fedtstof') as number
    const word = fuzzy('fed', 'Meget fed skrift') as number
    const scattered = fuzzy('fed', 'Forøg indrykning') as number
    expect(exact).toBeGreaterThan(prefix)
    expect(prefix).toBeGreaterThan(word)
    expect(word).toBeGreaterThan(scattered)
  })
})

describe('score', () => {
  const fields = [
    { text: 'Skriftstørrelse', weight: 1 },
    { text: 'Font size', weight: 1 },
    { text: 'punkt', weight: 0.85 },
  ]

  it('matches the Danish label, the English label and a synonym', () => {
    expect(score('størrelse', fields)).not.toBeNull()
    expect(score('font', fields)).not.toBeNull()
    expect(score('punkt', fields)).not.toBeNull()
    expect(score('farve', fields)).toBeNull()
  })

  it('needs every word of the query to match', () => {
    expect(score('font size', fields)).not.toBeNull()
    expect(score('font colour', fields)).toBeNull()
    expect(score('størrelse punkt', fields)).not.toBeNull()
  })

  it('matches everything with no query', () => {
    expect(score('', fields)).toBe(0)
    expect(score('   ', fields)).toBe(0)
  })

  it('counts a synonym for less than a label', () => {
    const label = score('punkt', [{ text: 'punkt', weight: 1 }]) as number
    const synonym = score('punkt', [{ text: 'punkt', weight: 0.85 }]) as number
    expect(label).toBeGreaterThan(synonym)
  })
})
