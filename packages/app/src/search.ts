// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Finding text in paragraphs: what "Søg" does, without any DOM. Matching is
// Unicode-aware, NFC-normalized, and bounded against ReDoS (nested unbounded
// or large bounded quantifiers, overlapping repeated choices, and chained
// wildcard quantifiers).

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
const PLAIN = /^[ -~]*$/

/** NFC, and lower case unless the search tells case apart. */
function fold(s: string, matchCase: boolean): string {
  const n = s.normalize('NFC')
  return matchCase ? n : n.toLowerCase()
}

function wordBefore(s: string, i: number): boolean {
  if (i <= 0) return false
  const c = s.charCodeAt(i - 1)
  if (c >= 0xdc00 && c <= 0xdfff && i >= 2) return WORD.test(s.slice(i - 2, i))
  return WORD.test(s[i - 1] as string)
}

function wordAt(s: string, i: number): boolean {
  if (i >= s.length) return false
  const cp = s.codePointAt(i) as number
  return WORD.test(String.fromCodePoint(cp))
}

interface Prepared {
  s: string
  starts: Uint32Array | null
  ends: Uint32Array | null
}

const MARK = /\p{M}/u

function prepare(text: string, matchCase: boolean): Prepared {
  if (PLAIN.test(text))
    return { s: matchCase ? text : text.toLowerCase(), starts: null, ends: null }
  const f = fold(text, matchCase)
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

export type Compiled =
  | { ok: true; re: RegExp; groups: number; names: string[] }
  | { ok: false; message: string }

function explain(e: unknown): string {
  const raw = e instanceof Error ? e.message : String(e)
  const m = raw.toLowerCase()
  let why = ''
  if (/unterminated group|missing \)|unclosed/.test(m)) why = 'a parenthesis is not closed'
  else if (/unmatched|unbalanced/.test(m) && /\)/.test(m))
    why = 'a closing parenthesis is missing its opening one'
  else if (/nothing to repeat|lone quantifier|incomplete quantifier|invalid quantifier/.test(m))
    why = 'there is a quantifier (*, +, or ?) with nothing before it'
  else if (/unterminated character class|missing \]/.test(m))
    why = 'a square bracket [ is not closed'
  else if (/range out of order/.test(m)) why = 'a range in a character class is in reverse order'
  else if (/numbers out of order/.test(m)) why = 'the numbers in {…} are in reverse order'
  else if (/\\ at end/.test(m)) why = 'the expression ends with a single \\'
  else if (/escape/.test(m)) why = 'a \\ escape sequence is not recognized'
  else if (/group name|named reference|named group/.test(m)) why = 'a group name is invalid'
  else if (/property/.test(m)) why = 'a \\p{…} property is not recognized'
  else if (/invalid group/.test(m)) why = 'a group starting with (? is invalid'
  return why ? `Invalid regular expression: ${why}.` : 'Invalid regular expression.'
}

interface Frame {
  /** The group holds a variable-length repetition (unbounded or large bounded range). */
  inner: boolean
  starts: string[]
  atStart: boolean
}

const SPECIAL = '.[](){}*+?|^$\\'
const CLASS_ESCAPES = 'dDwWsSpPbBnrtfv0123456789kuxc'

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
 * Inspect a quantifier starting at `s[0]`: returns whether it is unbounded or
 * a large variable range (e.g. `{1,50}`) capable of exponential blowup when nested.
 */
function heavyQuantifier(s: string): boolean {
  if (s[0] === '*' || s[0] === '+') return true
  const m = /^\{(\d+),(\d*)\}/.exec(s)
  if (!m) return false
  if (m[2] === '') return true
  const lo = Number(m[1])
  const hi = Number(m[2])
  return hi - lo >= 8 || hi >= 12
}

function closeGroup(stack: Frame[], after: string): boolean {
  const f = stack.pop()
  if (!f) return false
  if (f.atStart) f.starts.push('*')
  const repeated = heavyQuantifier(after)
  if (repeated && f.starts.length > 1) {
    if (f.starts.includes('*') || new Set(f.starts).size < f.starts.length) return true
  }
  if (repeated) {
    if (f.inner) return true
    const parent = stack[stack.length - 1]
    if (parent) parent.inner = true
  } else if (f.inner) {
    const parent = stack[stack.length - 1]
    if (parent) parent.inner = true
  }
  return false
}

/**
 * Conservative ReDoS guard: refuses nested unbounded or large bounded
 * quantifiers (`(a+)+`, `(a{1,50}){1,50}`), repeated overlapping choices
 * (`(a|aa)+`, `(\d|\w)*`), and polynomial chains of wildcard quantifiers (`.*.*.*.*`).
 */
export function repeatsRepetition(src: string): boolean {
  const stack: Frame[] = []
  let inClass = false
  let wildChain = 0
  let totalWilds = 0
  const top = () => stack[stack.length - 1]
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
      wildChain = 0
      i++
      continue
    }
    if (c === '[') {
      wildChain = 0
      inClass = true
      continue
    }
    if (c === '(') {
      wildChain = 0
      stack.push({ inner: false, starts: [], atStart: true })
      const m = /^\?(?:<[=!]|[:=!]|<[^>]*>)/.exec(src.slice(i + 1))
      if (m) i += m[0].length
      continue
    }
    if (c === '|') {
      wildChain = 0
      const f = top()
      if (f) {
        if (f.atStart) f.starts.push('*')
        f.atStart = true
      }
      continue
    }
    if (c === ')') {
      wildChain = 0
      if (closeGroup(stack, src.slice(i + 1))) return true
      continue
    }
    if (c === '.' && heavyQuantifier(src.slice(i + 1))) {
      wildChain++
      totalWilds++
      if (wildChain >= 2 || totalWilds >= 4) return true
    } else if (c !== '*' && c !== '+' && c !== '?' && c !== '{') {
      wildChain = 0
    }
    if ((c === '*' || c === '+') && stack.length) (top() as Frame).inner = true
    else if (c === '{' && stack.length && heavyQuantifier(src.slice(i)))
      (top() as Frame).inner = true
  }
  return false
}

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
        'The expression repeats a repetition, like (+)+, and could take an excessively long time. Please rewrite it.',
    }
  const empty = new RegExp(`(?:${query.text})|`, flags.replace('g', '')).exec('')
  const groups = (empty?.length ?? 1) - 1
  const names = Object.keys(empty?.groups ?? {})
  if (!query.wholeWord) return { ok: true, re: probe, groups, names }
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

export type Template =
  | { ok: true; parts: (string | { group: number | string })[] }
  | { ok: false; message: string }

type DollarResult =
  | { ok: true; step: number; lit?: string; group?: number | string }
  | { ok: false; message: string }

function parseDollarRef(rest: string, groups: number, names: string[]): DollarResult {
  if (rest[0] === '$') return { ok: true, step: 1, lit: '$' }
  const braces = /^\{([^}]*)\}/.exec(rest)
  if (braces) {
    const ref = braces[1] as string
    if (/^\d+$/.test(ref)) {
      const n = Number(ref)
      if (n > groups) return { ok: false, message: groupError(n, groups) }
      return { ok: true, step: braces[0].length, group: n }
    }
    if (names.includes(ref)) return { ok: true, step: braces[0].length, group: ref }
    return {
      ok: false,
      message: `The replacement references group "${ref}", which the expression does not have.`,
    }
  }
  if (rest[0] === '{')
    return { ok: false, message: 'The replacement has a $ and { without a closing }.' }
  const digits = /^\d{1,2}/.exec(rest)
  if (digits) {
    let d = digits[0]
    if (d.length === 2 && Number(d) > groups) d = d.slice(0, 1)
    const n = Number(d)
    if (n > groups) return { ok: false, message: groupError(n, groups) }
    return { ok: true, step: d.length, group: n }
  }
  return { ok: true, step: 0, lit: '$' }
}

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
    const r = parseDollarRef(text.slice(i + 1), groups, names)
    if (!r.ok) return r
    if (r.lit !== undefined) lit += r.lit
    else if (r.group !== undefined) {
      flush()
      parts.push({ group: r.group })
    }
    i += r.step
  }
  flush()
  return { ok: true, parts }
}

function groupError(n: number, groups: number): string {
  return `The replacement references group ${n}, but the expression has ${
    groups === 0 ? 'no groups' : groups === 1 ? 'only 1 group' : `only ${groups} groups`
  }.`
}

export function expand(t: Template & { ok: true }, m: Match): string {
  let out = ''
  for (const p of t.parts) {
    if (typeof p === 'string') out += p
    else out += (typeof p.group === 'number' ? m.caps?.[p.group] : m.named?.[p.group]) ?? ''
  }
  return out
}

const stepAt = (s: string, i: number) => ((s.codePointAt(i) ?? 0) > 0xffff ? 2 : 1)

function regexInPara(flat: number, text: string, re: RegExp, out: Match[]): void {
  if (text.length === 0) return
  const { s, starts, ends } = prepare(text, true)
  re.lastIndex = 0
  for (let m = re.exec(s); m; m = re.exec(s)) {
    const i = m.index
    const j = i + m[0].length
    if (j === i) {
      re.lastIndex = i + stepAt(s, i)
      continue
    }
    if (starts && ends) {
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

export interface Found {
  matches: Match[]
  error?: string
  compiled?: Compiled & { ok: true }
  aborted?: boolean
}

const BUDGET_MS = 1500
export const MAX_REGEX_PARA = 20_000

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
      if (text.length > MAX_REGEX_PARA) {
        aborted = true
        continue
      }
      regexInPara(flat, text, c.re, out)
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

export function search(texts: string[], query: Query, skip?: (flat: number) => boolean): Match[] {
  return find(texts, query, skip).matches
}
