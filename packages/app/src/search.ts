// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Finding text in paragraphs: what "Søg" does, without any DOM. Matching is
// Unicode-aware: text and query are put in NFC (so a decomposed "å" finds
// "å"), case is folded with the browser's own lower-casing (æ/Æ, ø/Ø, å/Å),
// and "hele ord" means the characters around a match are not letters,
// digits, marks or "_" (so "ø" in "søn" is no whole word, and "by" in
// "byen" is not either). Matches never cross a paragraph. Offsets are in
// characters (code points), which is what the editor's positions are, not
// in UTF-16 units.

export interface Query {
  text: string
  /** "Forskel på store og små bogstaver". */
  matchCase: boolean
  /** "Hele ord". */
  wholeWord: boolean
}

/** A match: paragraph (flat index) and the character range in it. */
export interface Match {
  flat: number
  a: number
  b: number
}

const WORD = /[\p{L}\p{N}\p{M}_]/u
/** Anything that may make a UTF-16 index differ from a character index, or change when folded. */
const PLAIN = /^[ -~]*$/

/** NFC, and lower case unless the search tells case apart. */
export function fold(s: string, matchCase: boolean): string {
  const n = s.normalize('NFC')
  return matchCase ? n : n.toLowerCase()
}

/** Whether the code point just before UTF-16 index `i` of `s` is a word character. */
function wordBefore(s: string, i: number): boolean {
  if (i <= 0) return false
  const c = s.charCodeAt(i - 1)
  if (c >= 0xdc00 && c <= 0xdfff && i >= 2) return WORD.test(s.slice(i - 2, i))
  return WORD.test(s[i - 1] as string)
}

/** Whether the code point at UTF-16 index `i` of `s` is a word character. */
function wordAt(s: string, i: number): boolean {
  if (i >= s.length) return false
  const cp = s.codePointAt(i) as number
  return WORD.test(String.fromCodePoint(cp))
}

/**
 * A paragraph's text prepared for matching: folded, and (when folding
 * changed the length, or there are astral characters) with a map from each
 * folded UTF-16 unit to the character range it came from.
 */
interface Prepared {
  s: string
  /** Character index where the cluster of folded unit `i` starts, or null: same as `i`. */
  starts: Uint32Array | null
  ends: Uint32Array | null
}

const MARK = /\p{M}/u

function prepare(text: string, matchCase: boolean): Prepared {
  if (PLAIN.test(text))
    return { s: matchCase ? text : text.toLowerCase(), starts: null, ends: null }
  const f = fold(text, matchCase)
  // Same length, no astral characters, nothing recomposed: indexes agree.
  if (f.length === text.length && f === (matchCase ? text : text.toLowerCase())) {
    let astral = false
    for (let i = 0; i < f.length; i++) {
      const c = f.charCodeAt(i)
      if (c >= 0xd800 && c <= 0xdfff) {
        astral = true
        break
      }
    }
    if (!astral) return { s: f, starts: null, ends: null }
  }
  // The slow way: cluster by cluster (a character and the marks after it).
  const out: string[] = []
  const starts: number[] = []
  const ends: number[] = []
  const cps = [...text]
  let ch = 0
  let i = 0
  while (i < cps.length) {
    let j = i + 1
    while (j < cps.length && MARK.test(cps[j] as string)) j++
    const piece = fold(cps.slice(i, j).join(''), matchCase)
    out.push(piece)
    for (let u = 0; u < piece.length; u++) {
      starts.push(ch)
      ends.push(ch + (j - i))
    }
    ch += j - i
    i = j
  }
  return { s: out.join(''), starts: Uint32Array.from(starts), ends: Uint32Array.from(ends) }
}

/** The matches of folded query `q` in one paragraph. */
function inPara(flat: number, text: string, q: string, query: Query, out: Match[]): void {
  if (text.length === 0) return
  const p = prepare(text, query.matchCase)
  const { s, starts, ends } = p
  let from = 0
  for (;;) {
    const i = s.indexOf(q, from)
    if (i < 0) return
    const j = i + q.length
    from = j
    if (starts && ends) {
      // A match must start and end between clusters.
      if (i > 0 && starts[i] === starts[i - 1]) {
        from = i + 1
        continue
      }
      if (j < s.length && starts[j] === starts[j - 1]) {
        from = i + 1
        continue
      }
    }
    if (query.wholeWord) {
      const first = wordAt(s, i)
      const last = wordBefore(s, j)
      if ((first && wordBefore(s, i)) || (last && wordAt(s, j))) {
        from = i + 1
        continue
      }
    }
    out.push({ flat, a: starts ? (starts[i] as number) : i, b: ends ? (ends[j - 1] as number) : j })
  }
}

/**
 * Every match of `query` in `texts` (paragraph by paragraph, in order);
 * `skip(flat)` leaves paragraphs out (hidden text, which has no place on a
 * page). Matches of one paragraph don't overlap.
 */
export function search(texts: string[], query: Query, skip?: (flat: number) => boolean): Match[] {
  const out: Match[] = []
  const q = fold(query.text, query.matchCase)
  if (q.length === 0 || /[\n\0]/.test(q)) return out
  for (let flat = 0; flat < texts.length; flat++) {
    if (skip?.(flat)) continue
    inPara(flat, texts[flat] as string, q, query, out)
  }
  return out
}
