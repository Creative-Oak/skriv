// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The matcher behind the command palette and the `%` menu: fuzzy (the letters
// of the query in order, not necessarily next to each other), over several
// names at once (Danish and English labels, synonyms), with Danish letters
// handled the way people type them: "o" and "oe" both find "ø", "aa" finds
// "å", "ae" finds "æ". No DOM.

/** The three ways a text is folded for comparison (see `fold`). */
const MODES = ['plain', 'ascii', 'digraph'] as const
type Mode = (typeof MODES)[number]

/**
 * The lower-case form of `s` for comparing. `plain` keeps æøå (a query that
 * has them finds exactly them); `ascii` drops them to a, o, a (so "brodtekst"
 * finds "brødtekst"); `digraph` spells them out as ae, oe, aa (so "maaned"
 * finds "måned"). Accents of other letters go in the last two.
 */
export function fold(s: string, mode: Mode = 'plain'): string {
  const low = s.toLowerCase()
  if (mode === 'plain') return low
  const spelled =
    mode === 'ascii'
      ? low.replace(/æ/g, 'ae').replace(/ø/g, 'o').replace(/å/g, 'a')
      : low.replace(/æ/g, 'ae').replace(/ø/g, 'oe').replace(/å/g, 'aa')
  return spelled.normalize('NFD').replace(/[̀-ͯ]/g, '')
}

const isWordStart = (t: string, i: number): boolean =>
  i === 0 || /[^\p{L}\p{N}]/u.test(t[i - 1] ?? '')

/**
 * Score of the letters of `q` found in order in `t` (both already folded the
 * same way), or null if they are not all there. Higher is better: a prefix
 * beats a word start beats letters scattered; runs of neighbours and short
 * texts score more. An exact match is best.
 */
function subsequence(q: string, t: string): number | null {
  if (!q) return 0
  if (t === q) return 1000
  if (t.startsWith(q)) return 800 - Math.min(t.length - q.length, 100)
  const whole = t.indexOf(q)
  if (whole >= 0) return (isWordStart(t, whole) ? 600 : 400) - whole - (t.length - q.length) / 4
  let score = 0
  let at = -1
  let run = 0
  for (const ch of q) {
    const i = t.indexOf(ch, at + 1)
    if (i < 0) return null
    run = i === at + 1 ? run + 1 : 0
    score += 10 + run * 8 + (isWordStart(t, i) ? 14 : 0) - Math.min(i - at - 1, 10)
    at = i
  }
  return score - t.length / 8
}

/** How well `query` (one word) matches `text`, by the best of the three foldings; null: not at all. */
export function fuzzy(query: string, text: string): number | null {
  let best: number | null = null
  for (const m of MODES) {
    const s = subsequence(fold(query, m), fold(text, m))
    if (s !== null && (best === null || s > best)) best = s
  }
  return best
}

/** A name a thing can be found by, with how much a match on it counts. */
export interface Field {
  text: string
  /** 1 for a label, less for a synonym. */
  weight: number
}

/**
 * How well a query matches a thing with these names, or null. The query is
 * split at spaces and every word has to match some name ("farve rød"); the
 * score is the sum of each word's best.
 */
export function score(query: string, fields: readonly Field[]): number | null {
  const words = query.trim().split(/\s+/).filter(Boolean)
  if (words.length === 0) return 0
  let total = 0
  for (const w of words) {
    let best: number | null = null
    for (const f of fields) {
      const s = fuzzy(w, f.text)
      if (s !== null && (best === null || s * f.weight > best)) best = s * f.weight
    }
    if (best === null) return null
    total += best
  }
  return total
}
