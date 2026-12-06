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
//
// With "regulære udtryk" the query is a JavaScript regular expression (flags
// `u`, and `i` unless case matters), run on each paragraph's text on its own:
// `^` and `$` are the paragraph's ends, `.` never meets a line break because
// there are none, and a match is never across paragraphs. Work is bounded:
// patterns that repeat a repetition (`(a+)+`, the shape of catastrophic
// backtracking) are refused, empty matches are skipped, and a search that
// takes more than a budget of time stops where it is and says so.

export interface Query {
  text: string
  /** "Forskel på store og små bogstaver". */
  matchCase: boolean
  /** "Hele ord". */
  wholeWord: boolean
  /** "Regulære udtryk": `text` is a pattern. */
  regex?: boolean
}

/** A match: paragraph (flat index) and the character range in it. */
export interface Match {
  flat: number
  a: number
  b: number
  /** Regular expressions: the captured groups (0 is the whole match) and the named ones. */
  caps?: (string | undefined)[]
  named?: Record<string, string | undefined> | undefined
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

// ------------------------------------------------------------- regular expressions

const W = '\\p{L}\\p{N}\\p{M}_'

/** A pattern made into a regular expression, or why it can't be. */
export type Compiled =
  | { ok: true; re: RegExp; groups: number; names: string[] }
  | { ok: false; message: string }

/** The Danish explanation of what the engine says is wrong with a pattern. */
function explain(e: unknown): string {
  const raw = e instanceof Error ? e.message : String(e)
  const m = raw.toLowerCase()
  let why = ''
  if (/unterminated group|missing \)|unclosed/.test(m)) why = 'en parentes er ikke lukket'
  else if (/unmatched|unbalanced/.test(m) && /\)/.test(m))
    why = 'en lukkeparentes mangler sin åbning'
  else if (/nothing to repeat|lone quantifier|incomplete quantifier|invalid quantifier/.test(m))
    why = 'der er en gentagelse (*, + eller ?) uden noget foran'
  else if (/unterminated character class|missing \]/.test(m))
    why = 'en firkantet parentes [ er ikke lukket'
  else if (/range out of order/.test(m))
    why = 'et område i en firkantet parentes står i omvendt rækkefølge'
  else if (/numbers out of order/.test(m)) why = 'tallene i {…} står i omvendt rækkefølge'
  else if (/\\ at end/.test(m)) why = 'udtrykket ender med en enkelt \\'
  else if (/escape/.test(m)) why = 'en \\-kode kendes ikke'
  else if (/group name|named reference|named group/.test(m)) why = 'et gruppenavn er ugyldigt'
  else if (/property/.test(m)) why = 'en \\p{…}-egenskab kendes ikke'
  else if (/invalid group/.test(m)) why = 'en gruppe med (? er ugyldig'
  return why ? `Ugyldigt regulært udtryk: ${why}.` : 'Ugyldigt regulært udtryk.'
}

const UNBOUNDED = /^(?:[*+]|\{\d+,\})/

/** One open group while `repeatsRepetition` reads a pattern. */
interface Frame {
  /** The group holds something that repeats without limit. */
  inner: boolean
  /** How each of its alternatives begins (see `startKey`), in order. */
  starts: string[]
  /** The next thing read is the start of an alternative. */
  atStart: boolean
}

/** What `repeatsRepetition` counts as a plain character: anything but these (and an escape of a class). */
const SPECIAL = '.[](){}*+?|^$\\'
const CLASS_ESCAPES = 'dDwWsSpPbBnrtfv0123456789kuxc'

/** How an alternative begins: a letter or escaped punctuation by itself, anything wider (`.`, a class, a group, nothing) as `*`. */
function startKey(src: string, i: number): string {
  const c = src[i] as string | undefined
  if (c === undefined) return '*'
  if (c === '\\') {
    const n = src[i + 1] as string | undefined
    return n === undefined || CLASS_ESCAPES.includes(n) ? '*' : `\\${n}`
  }
  if (SPECIAL.includes(c)) return '*'
  return c.toLowerCase()
}

/**
 * Whether the pattern can take exponential time on the wrong text (and a
 * regular expression can't be interrupted): it repeats something that
 * itself repeats without limit (`(a+)+`, `(.*)*`, `(\w+\s?)+`), or repeats a
 * choice whose alternatives can begin alike (`(a|aa)+`, `(\d|\w)*`,
 * `(a|)+`). A conservative check, not a proof: it also refuses harmless ones
 * such as `(\d+,)+` and `(?:Mr|Mrs)+`; `(a|b)+` is fine.
 */
export function repeatsRepetition(src: string): boolean {
  const stack: Frame[] = []
  let inClass = false
  const top = () => stack[stack.length - 1]
  /** An alternative starts at `i` in the group on top, if one is waiting for it. */
  const begin = (i: number) => {
    const f = top()
    if (f?.atStart) {
      f.starts.push(startKey(src, i))
      f.atStart = false
    }
  }
  for (let i = 0; i < src.length; i++) {
    const c = src[i] as string
    if (inClass) {
      if (c === '\\') i++
      else if (c === ']') inClass = false
      continue
    }
    if (c !== ')' && c !== '|') begin(i)
    if (c === '\\') {
      i++
      continue
    }
    if (c === '[') inClass = true
    else if (c === '(') {
      stack.push({ inner: false, starts: [], atStart: true })
      // `(?:`, `(?=`, `(?<name>` and the like: the group's own first character comes after.
      const m = /^\?(?:<[=!]|[:=!]|<[^>]*>)/.exec(src.slice(i + 1))
      if (m) i += m[0].length
    } else if (c === '|') {
      const f = top()
      if (f) {
        if (f.atStart) f.starts.push('*')
        f.atStart = true
      }
    } else if (c === ')') {
      const f = stack.pop()
      const inner = f?.inner ?? false
      if (f) {
        if (f.atStart) f.starts.push('*')
        const unbounded = UNBOUNDED.test(src.slice(i + 1))
        if (unbounded && f.starts.length > 1) {
          // A repeated choice: its alternatives must tell themselves apart by their first character.
          if (f.starts.includes('*') || new Set(f.starts).size < f.starts.length) return true
        }
        if (unbounded) {
          if (inner) return true
          // The group is itself repeated: its parent now holds a repetition.
          const parent = top()
          if (parent) parent.inner = true
        } else if (inner) {
          const parent = top()
          if (parent) parent.inner = true
        }
      }
    } else if ((c === '*' || c === '+') && stack.length) (top() as Frame).inner = true
    else if (c === '{' && stack.length && /^\{\d+,\}/.test(src.slice(i)))
      (top() as Frame).inner = true
  }
  return false
}

/** `query.text` as a global, Unicode regular expression (whole words made part of it). */
export function compile(query: Query): Compiled {
  const flags = query.matchCase ? 'gu' : 'giu'
  let probe: RegExp
  try {
    probe = new RegExp(query.text, flags)
  } catch (e) {
    return { ok: false, message: explain(e) }
  }
  if (repeatsRepetition(query.text))
    return {
      ok: false,
      message:
        'Udtrykket gentager en gentagelse, som (+)+, og kan tage uforholdsmæssig lang tid. Skriv det om.',
    }
  // Groups, named and numbered: what the empty alternative leaves unmatched.
  const empty = new RegExp(`(?:${query.text})|`, flags.replace('g', '')).exec('')
  const groups = (empty?.length ?? 1) - 1
  const names = Object.keys(empty?.groups ?? {})
  if (!query.wholeWord) return { ok: true, re: probe, groups, names }
  // Whole word: no word character next to the match, where the match itself
  // starts (ends) with one. The wrapper has no capturing group of its own.
  const before = `(?:(?<![${W}])|(?=[^${W}]))`
  const after = `(?:(?![${W}])|(?<=[^${W}]))`
  try {
    return {
      ok: true,
      re: new RegExp(`${before}(?:${query.text})${after}`, flags),
      groups,
      names,
    }
  } catch (e) {
    return { ok: false, message: explain(e) }
  }
}

/** A replacement text parsed: pieces of text and references to groups. */
export type Template =
  | { ok: true; parts: (string | { group: number | string })[] }
  | { ok: false; message: string }

/**
 * Parse a replacement for a pattern with `groups` groups and the named
 * ones `names`: `$1`, `${1}`, `${navn}`, `$0` (the whole match) and `$$`
 * (a dollar sign). Any other `$` stays as it is. A reference to a group the
 * pattern doesn't have is an error (so a typo is not silently nothing).
 */
export function template(text: string, groups: number, names: string[]): Template {
  const parts: (string | { group: number | string })[] = []
  let lit = ''
  const flush = () => {
    if (lit) parts.push(lit)
    lit = ''
  }
  for (let i = 0; i < text.length; i++) {
    const c = text[i] as string
    if (c !== '$') {
      lit += c
      continue
    }
    const rest = text.slice(i + 1)
    const braces = /^\{([^}]*)\}/.exec(rest)
    const digits = /^\d{1,2}/.exec(rest)
    if (rest[0] === '$') {
      lit += '$'
      i++
    } else if (braces) {
      const ref = braces[1] as string
      if (/^\d+$/.test(ref)) {
        if (Number(ref) > groups) return { ok: false, message: groupError(Number(ref), groups) }
        flush()
        parts.push({ group: Number(ref) })
      } else if (names.includes(ref)) {
        flush()
        parts.push({ group: ref })
      } else {
        return {
          ok: false,
          message: `Erstatningen henviser til gruppen «${ref}», som udtrykket ikke har.`,
        }
      }
      i += braces[0].length
    } else if (rest[0] === '{') {
      return { ok: false, message: 'Erstatningen har et $ og en { uden en afsluttende }.' }
    } else if (digits) {
      let d = digits[0]
      // "$12" with fewer than 12 groups is group 1 and a "2".
      if (d.length === 2 && Number(d) > groups) d = d.slice(0, 1)
      if (Number(d) > groups) return { ok: false, message: groupError(Number(d), groups) }
      flush()
      parts.push({ group: Number(d) })
      i += d.length
    } else lit += '$'
  }
  flush()
  return { ok: true, parts }
}

function groupError(n: number, groups: number): string {
  return `Erstatningen henviser til gruppe ${n}, men udtrykket har ${
    groups === 0 ? 'ingen grupper' : groups === 1 ? 'kun én gruppe' : `kun ${groups} grupper`
  }.`
}

/** The replacement for one match: the template with its groups filled in. */
export function expand(t: Template & { ok: true }, m: Match): string {
  let out = ''
  for (const p of t.parts) {
    if (typeof p === 'string') out += p
    else out += (typeof p.group === 'number' ? m.caps?.[p.group] : m.named?.[p.group]) ?? ''
  }
  return out
}

/** The length of the character at UTF-16 index `i` of `s` (1 or 2 units). */
const stepAt = (s: string, i: number) => ((s.codePointAt(i) ?? 0) > 0xffff ? 2 : 1)

/** The matches of the compiled pattern in one paragraph. */
function regexInPara(flat: number, text: string, re: RegExp, out: Match[]): void {
  if (text.length === 0) return
  // The text as the engine sees it: NFC, case left to the `i` flag.
  const { s, starts, ends } = prepare(text, true)
  re.lastIndex = 0
  for (let m = re.exec(s); m; m = re.exec(s)) {
    const i = m.index
    const j = i + m[0].length
    if (j === i) {
      // An empty match is no match; go on a character.
      re.lastIndex = i + stepAt(s, i)
      continue
    }
    if (starts && ends) {
      // A match must start and end between clusters.
      if ((i > 0 && starts[i] === starts[i - 1]) || (j < s.length && starts[j] === starts[j - 1])) {
        re.lastIndex = i + stepAt(s, i)
        continue
      }
    }
    out.push({
      flat,
      a: starts ? (starts[i] as number) : i,
      b: ends ? (ends[j - 1] as number) : j,
      caps: [...m],
      named: m.groups ? { ...m.groups } : undefined,
    })
  }
}

/** What a search found, and what stopped it from finding everything. */
export interface Found {
  matches: Match[]
  /** A regular expression that can't be used (why, in Danish). */
  error?: string
  /** The compiled pattern, for replacing with groups. */
  compiled?: Compiled & { ok: true }
  /** The search ran out of time (regular expressions only) and stopped. */
  aborted?: boolean
}

/** How long a regular-expression search may take before it stops. */
export const BUDGET_MS = 1500

/** A paragraph longer than this (in UTF-16 units) is not searched with a regular expression: a pattern can be quadratic in it. */
export const MAX_REGEX_PARA = 20_000

/**
 * Every match of `query` in `texts` (paragraph by paragraph, in order);
 * `skip(flat)` leaves paragraphs out (hidden text, which has no place on a
 * page). Matches of one paragraph don't overlap.
 */
export function find(
  texts: string[],
  query: Query,
  skip?: (flat: number) => boolean,
  budgetMs = BUDGET_MS,
): Found {
  const out: Match[] = []
  if (query.text.length === 0) return { matches: out }
  if (query.regex) {
    const c = compile(query)
    if (!c.ok) return { matches: out, error: c.message }
    const t0 = performance.now()
    let aborted = false
    for (let flat = 0; flat < texts.length; flat++) {
      if (skip?.(flat)) continue
      const text = texts[flat] as string
      // A paragraph too long for a pattern that may be quadratic is left out, and said so.
      if (text.length > MAX_REGEX_PARA) {
        aborted = true
        continue
      }
      regexInPara(flat, text, c.re, out)
      // Checked after every paragraph (a clock read is cheap next to a match): one paragraph is not interrupted.
      if (performance.now() - t0 > budgetMs) return { matches: out, compiled: c, aborted: true }
    }
    return aborted ? { matches: out, compiled: c, aborted } : { matches: out, compiled: c }
  }
  const q = fold(query.text, query.matchCase)
  if (q.length === 0 || /[\n\0]/.test(q)) return { matches: out }
  for (let flat = 0; flat < texts.length; flat++) {
    if (skip?.(flat)) continue
    inPara(flat, texts[flat] as string, q, query, out)
  }
  return { matches: out }
}

/** As [`find`], the matches only (a pattern that can't be used finds nothing). */
export function search(texts: string[], query: Query, skip?: (flat: number) => boolean): Match[] {
  return find(texts, query, skip).matches
}
