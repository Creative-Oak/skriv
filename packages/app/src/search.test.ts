// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The matching behind "Søg og erstat": regular expressions (groups,
// Danish letters, whole words, invalid and dangerous patterns) and the
// replacement templates, with no DOM.

// biome-ignore-all lint/suspicious/noTemplateCurlyInString: replacement syntax

import { describe, expect, it } from 'vitest'
import {
  compile,
  expand,
  find,
  MAX_REGEX_PARA,
  repeatsRepetition,
  search,
  template,
} from './search'

const q = (
  text: string,
  o: { matchCase?: boolean; wholeWord?: boolean; regex?: boolean } = {},
) => ({
  text,
  matchCase: o.matchCase ?? false,
  wholeWord: o.wholeWord ?? false,
  regex: o.regex ?? true,
})

/** The matched text of every match, in order. */
function hits(texts: string[], query: ReturnType<typeof q>): string[] {
  return search(texts, query).map((m) => [...(texts[m.flat] as string)].slice(m.a, m.b).join(''))
}

/** Replace every match of `pattern` in `text` with `to` the way "Erstat alle" does. */
function replaceAll(text: string, pattern: string, to: string, o = {}): string {
  const query = q(pattern, o)
  const found = find([text], query)
  expect(found.error).toBeUndefined()
  const c = found.compiled
  if (!c) throw new Error('no pattern')
  const t = template(to, c.groups, c.names)
  if (!t.ok) throw new Error(t.message)
  const chars = [...text]
  let out = ''
  let at = 0
  for (const m of found.matches) {
    out += chars.slice(at, m.a).join('') + expand(t, m)
    at = m.b
  }
  return out + chars.slice(at).join('')
}

describe('regular expressions', () => {
  it('find matches, one paragraph at a time', () => {
    const texts = ['Sag 2024/117 og sag 2025/3', 'Intet her', '12/4']
    expect(hits(texts, q('\\d+/\\d+'))).toEqual(['2024/117', '2025/3', '12/4'])
    expect(search(texts, q('\\d+/\\d+')).map((m) => m.flat)).toEqual([0, 0, 2])
  })

  it('never match across paragraphs, and ^ and $ are the paragraph ends', () => {
    const texts = ['abc', 'def']
    expect(hits(texts, q('c\\s*d'))).toEqual([])
    expect(hits(texts, q('^.'))).toEqual(['a', 'd'])
    expect(hits(texts, q('.$'))).toEqual(['c', 'f'])
  })

  it('fold Danish letters unless case matters', () => {
    const texts = ['Ærø og æbler, ØL og øl, Åben og åben']
    expect(hits(texts, q('[æøå]\\p{L}+'))).toEqual(['Ærø', 'æbler', 'ØL', 'øl', 'Åben', 'åben'])
    expect(hits(texts, q('[æøå]\\p{L}+', { matchCase: true }))).toEqual(['æbler', 'øl', 'åben'])
    expect(hits(texts, q('ærø'))).toEqual(['Ærø'])
    expect(hits(texts, q('ærø', { matchCase: true }))).toEqual([])
  })

  it('report offsets in characters, also after astral characters and decomposed letters', () => {
    const t = '😀 å-by'
    const [m] = search([t], q('by'))
    expect(m).toMatchObject({ a: 5, b: 7 })
    // "å" as a + ring is one character to the editor: found whole, never cut.
    expect(hits([t], q('å'))).toEqual(['å'])
    expect(hits([t], q('a(?!̊)'))).toEqual([])
  })

  it('whole word combines with the pattern, with Danish letters as letters', () => {
    const texts = ['by byen bys by. søn ø Ærø, ærøsk']
    expect(hits(texts, q('by', { wholeWord: true }))).toEqual(['by', 'by'])
    expect(hits(texts, q('b\\w*', { wholeWord: true }))).toEqual(['by', 'byen', 'bys', 'by'])
    expect(hits(texts, q('ø', { wholeWord: true }))).toEqual(['ø'])
    expect(hits(texts, q('ærø', { wholeWord: true }))).toEqual(['Ærø'])
    // Alternatives are tried again until one fits the word: "ab|abc" finds "abc".
    expect(hits(['abc ab abd'], q('ab|abc', { wholeWord: true }))).toEqual(['abc', 'ab'])
    // A match that starts or ends with a non-word character has no edge to check there.
    expect(hits(['a, b,c'], q(',', { wholeWord: true }))).toEqual([',', ','])
    // Case insensitive and whole word at once.
    expect(hits(['Hund hunde HUND'], q('hund', { wholeWord: true }))).toEqual(['Hund', 'HUND'])
  })

  it('give each match its groups, numbered and named', () => {
    const [m] = search(['Sag 2024/117'], q('(?<år>\\d{4})/(\\d+)'))
    expect(m?.caps).toEqual(['2024/117', '2024', '117'])
    expect(m?.named).toEqual({ år: '2024' })
    // The whole-word wrapper adds no group of its own.
    const [w] = search(['Sag 2024/117'], q('(\\d{4})/(\\d+)', { wholeWord: true }))
    expect(w?.caps).toEqual(['2024/117', '2024', '117'])
  })

  it('skip empty matches', () => {
    expect(hits(['abc'], q('x*'))).toEqual([])
    expect(hits(['abc'], q('b*'))).toEqual(['b'])
    expect(hits(['abc'], q('^'))).toEqual([])
  })

  it('leave hidden paragraphs out', () => {
    expect(search(['a1', 'a2', 'a3'], q('a\\d'), (i) => i === 1).map((m) => m.flat)).toEqual([0, 2])
  })
})

describe('invalid and dangerous patterns', () => {
  it.each([
    ['(a', 'parenthesis'],
    ['a)', 'closing parenthesis'],
    ['*a', 'quantifier'],
    ['[a', 'square bracket'],
    ['a\\', '\\'],
    ['[z-a]', 'reverse order'],
    ['a{3,1}', 'reverse order'],
  ])('%s is explained in English', (pattern, word) => {
    const found = find(['abc'], q(pattern))
    expect(found.matches).toEqual([])
    expect(found.error).toMatch(/^Invalid regular expression/)
    // Engines word their errors differently: the explanation is there where the message is known.
    expect(found.error).toContain(word)
  })

  it('an unknown message still gets a generic English one', () => {
    const c = compile(q('\\p{Nonsense}'))
    expect(c.ok).toBe(false)
    expect(c.ok ? '' : c.message).toMatch(/^Invalid regular expression/)
  })

  it('a pattern that is only valid inside the whole-word wrapper is still refused', () => {
    expect(compile(q('a)(b', { wholeWord: true })).ok).toBe(false)
  })

  it('refuses a repetition of a repetition and does not hang on the classic', () => {
    for (const p of [
      '(a+)+$',
      '(a*)*b',
      '(\\w+\\s?)+$',
      '((a|b)+)*',
      '(a{2,})+',
      '(a{1,50}){1,50}',
      '.*.*.*.*.*!',
    ]) {
      expect(repeatsRepetition(p), p).toBe(true)
    }
    for (const p of [
      '(a|b)+',
      'a+b+',
      '(?:ab)?c+',
      '\\(a+\\)+',
      '[(a+)+]',
      '(a{2,3})+',
      '(\\d{4})/(\\d+)',
    ])
      expect(repeatsRepetition(p), p).toBe(false)
    const t0 = performance.now()
    const found = find([`${'a'.repeat(60)}!`], q('(a+)+$'))
    expect(performance.now() - t0).toBeLessThan(200)
    expect(found.error).toMatch(/repeats a repetition/)
  })

  it('refuses a repeated choice whose alternatives can begin alike', () => {
    for (const p of ['(a|aa)+$', '(?:a|ab)*c', '(\\d|\\w)+', '(a|)+', '(x|.)*', '(?<n>a|A)+']) {
      expect(repeatsRepetition(p), p).toBe(true)
    }
    for (const p of ['(a|b)+', '(?:foo|bar)*', '(a|b|c)?', '(ab|cd){2,3}', '(a|aa)']) {
      expect(repeatsRepetition(p), p).toBe(false)
    }
    const t0 = performance.now()
    const found = find([`${'a'.repeat(40)}b`], q('(a|aa)+$'))
    expect(performance.now() - t0).toBeLessThan(200)
    expect(found.error).toMatch(/repeats a repetition/)
  })

  it('checks the budget after every paragraph, and leaves a huge paragraph out', () => {
    const texts = Array.from({ length: 10 }, () => 'lorem ipsum '.repeat(10))
    expect(find(texts, q('lorem \\w+'), undefined, -1).aborted).toBe(true)
    const huge = find(['x'.repeat(MAX_REGEX_PARA + 1), 'lorem ipsum'], q('lorem'))
    expect(huge.aborted).toBe(true)
    expect(huge.matches).toHaveLength(1)
  })

  it('stops a long search at its budget and says so', () => {
    const texts = Array.from({ length: 5000 }, () => 'lorem ipsum dolor sit amet '.repeat(40))
    const found = find(texts, q('(?:lorem|ipsum|dolor) \\w+'), undefined, 0)
    expect(found.aborted).toBe(true)
    expect(found.matches.length).toBeGreaterThan(0)
    expect(found.matches.length).toBeLessThan(5000 * 80)
  })
})

describe('replacement templates', () => {
  it('put groups in: $1, ${1}, ${name}, $0 and $$', () => {
    expect(replaceAll('Sag 2024/117', '(\\d+)/(\\d+)', '$2-$1')).toBe('Sag 117-2024')
    expect(replaceAll('Sag 2024/117', '(?<år>\\d+)/(?<nr>\\d+)', '${nr}/${år}')).toBe(
      'Sag 117/2024',
    )
    expect(replaceAll('ab', '(a)', '${1}1')).toBe('a1b')
    expect(replaceAll('a-b', '-', '$0$0')).toBe('a--b')
    expect(replaceAll('pris 5', '\\d', '$$$0')).toBe('pris $5')
    expect(replaceAll('ab', 'a', '$$1')).toBe('$1b')
  })

  it('give each match a text of its own', () => {
    expect(replaceAll('Hr. Hansen, Fru. Jensen', '(Hr|Fru)\\. (\\p{L}+)', '$2 ($1)')).toBe(
      'Hansen (Hr), Jensen (Fru)',
    )
  })

  it('leave other dollar signs and unmatched optional groups alone', () => {
    expect(replaceAll('abc', 'b', 'kr $ x $')).toBe('akr $ x $c')
    expect(replaceAll('ac', '(b)?c', '[$1]')).toBe('a[]')
    expect(replaceAll('abc', 'b', '$0x')).toBe('abxc')
  })

  it('a group the pattern lacks is an error, in English', () => {
    const c = compile(q('(a)(?<n>b)'))
    if (!c.ok) throw new Error('compile')
    const bad = (s: string) => {
      const t = template(s, c.groups, c.names)
      return t.ok ? '' : t.message
    }
    expect(bad('$3')).toMatch(/group 3, but the expression has only 2 groups/)
    expect(bad('${x}')).toMatch(/group "x"/)
    expect(bad('${5}')).toMatch(/group 5/)
    expect(bad('${n')).toMatch(/closing \}/)
    expect(bad('$1 ${n} $$ $0')).toBe('')
    const none = compile(q('a'))
    if (!none.ok) throw new Error('compile')
    const t = template('$1', none.groups, none.names)
    expect(t.ok ? '' : t.message).toMatch(/no groups/)
    // $12 with two groups is group 1 followed by "2".
    expect(replaceAll('ab', '(a)(b)', '$12')).toBe('a2')
  })
})

describe('plain search is unchanged', () => {
  it('finds literally, with the options', () => {
    const texts = ['Ærø æbler', 'a.c abc']
    expect(search(texts, { text: 'ærø', matchCase: false, wholeWord: false }).length).toBe(1)
    expect(search(texts, { text: 'a.c', matchCase: false, wholeWord: false }).length).toBe(1)
    expect(search(texts, { text: 'ærø', matchCase: true, wholeWord: false }).length).toBe(0)
  })
})
