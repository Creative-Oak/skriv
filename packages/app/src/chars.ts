// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The characters of Indsæt › Specialtegn…: each with a Danish and an English
// name (both searched, the Danish one is announced), grouped. A small table
// of the sets people look for, not the whole of Unicode. The invisible ones
// (no-break space, narrow no-break space) are shown with a symbol in the grid.

export interface Char {
  /** The character (one code point, or a short sequence). */
  c: string
  /** Danish name, read out by screen readers. */
  da: string
  /** English name. */
  en: string
  group: string
}

type Row = [c: string, da: string, en: string]

const SETS: [group: string, rows: Row[]][] = [
  [
    'Citationstegn og tankestreger',
    [
      ['„', 'nedre dobbelt citationstegn', 'double low quotation mark'],
      ['“', 'dobbelt citationstegn åbnende', 'left double quotation mark'],
      ['”', 'dobbelt citationstegn lukkende', 'right double quotation mark'],
      ['‚', 'nedre enkelt citationstegn', 'single low quotation mark'],
      ['‘', 'enkelt citationstegn åbnende', 'left single quotation mark'],
      ['’', 'apostrof, enkelt citationstegn lukkende', 'right single quotation mark, apostrophe'],
      ['«', 'venstre anførselstegn', 'left guillemet, left-pointing double angle quotation mark'],
      ['»', 'højre anførselstegn', 'right guillemet, right-pointing double angle quotation mark'],
      ['‹', 'enkelt venstre anførselstegn', 'single left-pointing angle quotation mark'],
      ['›', 'enkelt højre anførselstegn', 'single right-pointing angle quotation mark'],
      ['–', 'tankestreg (en-streg)', 'en dash'],
      ['—', 'lang tankestreg (em-streg)', 'em dash'],
      ['−', 'minustegn', 'minus sign'],
      ['‐', 'bindestreg', 'hyphen'],
      ['‑', 'bindestreg uden linjeskift', 'non-breaking hyphen'],
      ['…', 'udeladelsespunktum, tre prikker', 'horizontal ellipsis'],
      ['•', 'punkttegn', 'bullet'],
      ['·', 'midterprik', 'middle dot'],
    ],
  ],
  [
    'Mellemrum',
    [
      [' ', 'hårdt mellemrum', 'no-break space, nbsp'],
      [' ', 'smalt hårdt mellemrum', 'narrow no-break space'],
      [' ', 'en-mellemrum', 'en space'],
      [' ', 'em-mellemrum', 'em space'],
      [' ', 'tyndt mellemrum', 'thin space'],
      ['​', 'mellemrum uden bredde', 'zero width space'],
    ],
  ],
  [
    'Tegn og symboler',
    [
      ['§', 'paragraftegn', 'section sign'],
      ['©', 'ophavsret', 'copyright sign'],
      ['®', 'registreret varemærke', 'registered sign'],
      ['™', 'varemærke', 'trade mark sign'],
      ['℠', 'servicemærke', 'service mark'],
      ['¶', 'afsnitstegn', 'pilcrow sign, paragraph'],
      ['†', 'dolk', 'dagger'],
      ['‡', 'dobbelt dolk', 'double dagger'],
      ['°', 'gradtegn', 'degree sign'],
      ['′', 'minut, fod', 'prime'],
      ['″', 'sekund, tomme', 'double prime'],
      ['№', 'nummertegn', 'numero sign'],
      ['‰', 'promille', 'per mille sign'],
      ['%', 'procent', 'percent sign'],
      ['@', 'snabel-a', 'at sign'],
      ['&', 'og-tegn', 'ampersand'],
      ['#', 'havelåge', 'number sign, hash'],
      ['✓', 'flueben', 'check mark'],
      ['✗', 'kryds', 'ballot x'],
      ['★', 'udfyldt stjerne', 'black star'],
      ['☆', 'stjerne', 'white star'],
      ['♥', 'hjerte', 'black heart suit'],
      ['♪', 'node', 'eighth note'],
    ],
  ],
  [
    'Valuta',
    [
      ['€', 'euro', 'euro sign'],
      ['£', 'pund', 'pound sign'],
      ['¥', 'yen', 'yen sign'],
      ['$', 'dollar', 'dollar sign'],
      ['¢', 'cent', 'cent sign'],
      ['¤', 'valutategn', 'currency sign'],
      ['₣', 'fransk franc', 'french franc sign'],
      ['₹', 'indisk rupee', 'indian rupee sign'],
      ['₽', 'rubel', 'ruble sign'],
      ['₿', 'bitcoin', 'bitcoin sign'],
    ],
  ],
  [
    'Matematik',
    [
      ['±', 'plus-minus', 'plus-minus sign'],
      ['×', 'gangetegn', 'multiplication sign'],
      ['÷', 'divisionstegn', 'division sign'],
      ['≠', 'ikke lig med', 'not equal to'],
      ['≈', 'tilnærmelsesvis lig med', 'almost equal to'],
      ['≡', 'identisk med', 'identical to'],
      ['≤', 'mindre end eller lig med', 'less-than or equal to'],
      ['≥', 'større end eller lig med', 'greater-than or equal to'],
      ['≪', 'meget mindre end', 'much less-than'],
      ['≫', 'meget større end', 'much greater-than'],
      ['∞', 'uendelig', 'infinity'],
      ['√', 'kvadratrod', 'square root'],
      ['∑', 'sum', 'n-ary summation'],
      ['∏', 'produkt', 'n-ary product'],
      ['∫', 'integral', 'integral'],
      ['∂', 'partiel afledt', 'partial differential'],
      ['∆', 'forøgelse, delta', 'increment'],
      ['∇', 'nabla', 'nabla'],
      ['∈', 'element af', 'element of'],
      ['∉', 'ikke element af', 'not an element of'],
      ['⊂', 'delmængde af', 'subset of'],
      ['∩', 'fællesmængde', 'intersection'],
      ['∪', 'foreningsmængde', 'union'],
      ['∅', 'tom mængde', 'empty set'],
      ['∀', 'for alle', 'for all'],
      ['∃', 'der findes', 'there exists'],
      ['¬', 'negation, ikke', 'not sign'],
      ['∧', 'logisk og', 'logical and'],
      ['∨', 'logisk eller', 'logical or'],
      ['∝', 'proportional med', 'proportional to'],
      ['∠', 'vinkel', 'angle'],
      ['⊥', 'vinkelret på', 'perpendicular'],
      ['∥', 'parallel med', 'parallel to'],
      ['²', 'hævet 2, kvadrat', 'superscript two, squared'],
      ['³', 'hævet 3, kubik', 'superscript three, cubed'],
      ['¹', 'hævet 1', 'superscript one'],
      ['⁴', 'hævet 4', 'superscript four'],
      ['₀', 'sænket 0', 'subscript zero'],
      ['₁', 'sænket 1', 'subscript one'],
      ['₂', 'sænket 2', 'subscript two'],
    ],
  ],
  [
    'Brøker',
    [
      ['½', 'en halv', 'vulgar fraction one half'],
      ['⅓', 'en tredjedel', 'vulgar fraction one third'],
      ['⅔', 'to tredjedele', 'vulgar fraction two thirds'],
      ['¼', 'en fjerdedel', 'vulgar fraction one quarter'],
      ['¾', 'tre fjerdedele', 'vulgar fraction three quarters'],
      ['⅕', 'en femtedel', 'vulgar fraction one fifth'],
      ['⅖', 'to femtedele', 'vulgar fraction two fifths'],
      ['⅛', 'en ottendedel', 'vulgar fraction one eighth'],
      ['⅜', 'tre ottendedele', 'vulgar fraction three eighths'],
      ['⅝', 'fem ottendedele', 'vulgar fraction five eighths'],
      ['⅞', 'syv ottendedele', 'vulgar fraction seven eighths'],
      ['⁄', 'brøkstreg', 'fraction slash'],
    ],
  ],
  [
    'Pile',
    [
      ['←', 'pil mod venstre', 'leftwards arrow'],
      ['→', 'pil mod højre', 'rightwards arrow'],
      ['↑', 'pil opad', 'upwards arrow'],
      ['↓', 'pil nedad', 'downwards arrow'],
      ['↔', 'pil venstre og højre', 'left right arrow'],
      ['↕', 'pil op og ned', 'up down arrow'],
      ['⇐', 'dobbelt pil mod venstre', 'leftwards double arrow'],
      ['⇒', 'dobbelt pil mod højre, medfører', 'rightwards double arrow, implies'],
      ['⇔', 'dobbelt pil begge veje, hvis og kun hvis', 'left right double arrow, if and only if'],
      ['↩', 'pil mod venstre med hage', 'leftwards arrow with hook'],
      ['↵', 'pil ned og til venstre, retur', 'downwards arrow with corner leftwards, return'],
      ['↗', 'pil op mod højre', 'north east arrow'],
      ['↘', 'pil ned mod højre', 'south east arrow'],
      ['▶', 'sort trekant mod højre', 'black right-pointing triangle'],
      ['◀', 'sort trekant mod venstre', 'black left-pointing triangle'],
    ],
  ],
  [
    'Græske bogstaver',
    [
      ['α', 'alfa', 'greek small letter alpha'],
      ['β', 'beta', 'greek small letter beta'],
      ['γ', 'gamma', 'greek small letter gamma'],
      ['δ', 'delta', 'greek small letter delta'],
      ['ε', 'epsilon', 'greek small letter epsilon'],
      ['ζ', 'zeta', 'greek small letter zeta'],
      ['η', 'eta', 'greek small letter eta'],
      ['θ', 'theta', 'greek small letter theta'],
      ['ι', 'iota', 'greek small letter iota'],
      ['κ', 'kappa', 'greek small letter kappa'],
      ['λ', 'lambda', 'greek small letter lambda'],
      ['μ', 'my, mikro', 'greek small letter mu, micro'],
      ['ν', 'ny', 'greek small letter nu'],
      ['ξ', 'ksi', 'greek small letter xi'],
      ['ο', 'omikron', 'greek small letter omicron'],
      ['π', 'pi', 'greek small letter pi'],
      ['ρ', 'rho', 'greek small letter rho'],
      ['σ', 'sigma', 'greek small letter sigma'],
      ['τ', 'tau', 'greek small letter tau'],
      ['υ', 'ypsilon', 'greek small letter upsilon'],
      ['φ', 'fi', 'greek small letter phi'],
      ['χ', 'khi', 'greek small letter chi'],
      ['ψ', 'psi', 'greek small letter psi'],
      ['ω', 'omega', 'greek small letter omega'],
      ['Γ', 'stort gamma', 'greek capital letter gamma'],
      ['Δ', 'stort delta', 'greek capital letter delta'],
      ['Θ', 'stort theta', 'greek capital letter theta'],
      ['Λ', 'stort lambda', 'greek capital letter lambda'],
      ['Ξ', 'stort ksi', 'greek capital letter xi'],
      ['Π', 'stort pi', 'greek capital letter pi'],
      ['Σ', 'stort sigma', 'greek capital letter sigma'],
      ['Φ', 'stort fi', 'greek capital letter phi'],
      ['Ψ', 'stort psi', 'greek capital letter psi'],
      ['Ω', 'stort omega, ohm', 'greek capital letter omega, ohm'],
    ],
  ],
  [
    'Nordiske og accentuerede bogstaver',
    [
      ['æ', 'lille æ', 'latin small letter ae'],
      ['Æ', 'stort Æ', 'latin capital letter ae'],
      ['ø', 'lille ø', 'latin small letter o with stroke'],
      ['Ø', 'stort Ø', 'latin capital letter o with stroke'],
      ['å', 'lille å', 'latin small letter a with ring above'],
      ['Å', 'stort Å', 'latin capital letter a with ring above'],
      ['ä', 'a med tryk', 'latin small letter a with diaeresis'],
      ['Ä', 'stort A med tryk', 'latin capital letter a with diaeresis'],
      ['ö', 'o med tryk', 'latin small letter o with diaeresis'],
      ['Ö', 'stort O med tryk', 'latin capital letter o with diaeresis'],
      ['ü', 'u med tryk', 'latin small letter u with diaeresis'],
      ['Ü', 'stort U med tryk', 'latin capital letter u with diaeresis'],
      ['ë', 'e med tryk', 'latin small letter e with diaeresis'],
      ['ï', 'i med tryk', 'latin small letter i with diaeresis'],
      ['é', 'e med accent aigu', 'latin small letter e with acute'],
      ['É', 'stort E med accent aigu', 'latin capital letter e with acute'],
      ['è', 'e med accent grave', 'latin small letter e with grave'],
      ['ê', 'e med cirkumfleks', 'latin small letter e with circumflex'],
      ['à', 'a med accent grave', 'latin small letter a with grave'],
      ['á', 'a med accent aigu', 'latin small letter a with acute'],
      ['â', 'a med cirkumfleks', 'latin small letter a with circumflex'],
      ['ã', 'a med tilde', 'latin small letter a with tilde'],
      ['í', 'i med accent aigu', 'latin small letter i with acute'],
      ['ó', 'o med accent aigu', 'latin small letter o with acute'],
      ['ô', 'o med cirkumfleks', 'latin small letter o with circumflex'],
      ['õ', 'o med tilde', 'latin small letter o with tilde'],
      ['ú', 'u med accent aigu', 'latin small letter u with acute'],
      ['ñ', 'n med tilde', 'latin small letter n with tilde'],
      ['ç', 'c med cedille', 'latin small letter c with cedilla'],
      ['ß', 'dobbelt s, eszet', 'latin small letter sharp s'],
      ['ð', 'eth', 'latin small letter eth'],
      ['Ð', 'stort Eth', 'latin capital letter eth'],
      ['þ', 'thorn', 'latin small letter thorn'],
      ['Þ', 'stort Thorn', 'latin capital letter thorn'],
      ['œ', 'oe-ligatur', 'latin small ligature oe'],
      ['Œ', 'stort OE-ligatur', 'latin capital ligature oe'],
      ['ł', 'l med streg', 'latin small letter l with stroke'],
      ['š', 's med håček', 'latin small letter s with caron'],
      ['č', 'c med håček', 'latin small letter c with caron'],
      ['ž', 'z med håček', 'latin small letter z with caron'],
    ],
  ],
  [
    'Tegnsætning og andet',
    [
      ['¡', 'omvendt udråbstegn', 'inverted exclamation mark'],
      ['¿', 'omvendt spørgsmålstegn', 'inverted question mark'],
      ['‖', 'dobbelt lodret streg', 'double vertical line'],
      ['ª', 'feminin ordensindikator', 'feminine ordinal indicator'],
      ['º', 'maskulin ordensindikator', 'masculine ordinal indicator'],
      ['­', 'blød bindestreg', 'soft hyphen'],
      ['␣', 'synligt mellemrum', 'open box, visible space'],
    ],
  ],
]

/** Every character with its group, in the table's order. */
export const CHARS: Char[] = SETS.flatMap(([group, rows]) =>
  rows.map(([c, da, en]) => ({ c, da, en, group })),
)

/** What the grid shows for characters that have no visible glyph. */
const SHOWN: Record<string, string> = {
  ' ': '␣',
  ' ': '␣',
  ' ': '␣',
  ' ': '␣',
  ' ': '␣',
  '​': '·',
  '­': '-',
  '‑': '‐',
}

export function glyph(c: string): string {
  return SHOWN[c] ?? c
}

/** The lower-case form without accents, so "o" finds "ø" and "ae" finds "æ". */
function fold(s: string): string {
  return s
    .toLowerCase()
    .replace(/æ/g, 'ae')
    .replace(/ø/g, 'o')
    .replace(/å/g, 'a')
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
}

/** "U+00A7" for a character. */
export function codePoint(c: string): string {
  const n = c.codePointAt(0) ?? 0
  return `U+${n.toString(16).toUpperCase().padStart(4, '0')}`
}

/**
 * The characters that match `query`: every word has to be found in a name
 * (Danish or English), in the group's name, or be the character itself or
 * its code point ("u+00a7", "00a7"). No query matches everything.
 */
export function search(query: string, chars: Char[] = CHARS): Char[] {
  const words = fold(query).split(/\s+/).filter(Boolean)
  if (!words.length) return chars
  return chars.filter((ch) => {
    const hay = `${fold(ch.da)} ${fold(ch.en)} ${fold(ch.group)} ${codePoint(ch.c).toLowerCase()}`
    return words.every((w) => hay.includes(w) || ch.c === w || ch.c === query.trim())
  })
}

import { type PrefScope, prefKey } from './prefs'

const KEY = 'recentChars'
const MAX_RECENT = 16

export function recents(store: Storage | null = safeStorage(), scope?: PrefScope): Char[] {
  try {
    const raw: unknown = JSON.parse(store?.getItem(prefKey(KEY, scope)) ?? '[]')
    if (!Array.isArray(raw)) return []
    const out: Char[] = []
    for (const c of raw) {
      const found = typeof c === 'string' ? CHARS.find((x) => x.c === c) : undefined
      if (found && !out.includes(found)) out.push(found)
    }
    return out.slice(0, MAX_RECENT)
  } catch {
    return []
  }
}

/** Remember `c` as the most recent. */
export function remember(
  c: string,
  store: Storage | null = safeStorage(),
  scope?: PrefScope,
): void {
  if (!store) return
  const next = [
    c,
    ...recents(store, scope)
      .map((x) => x.c)
      .filter((x) => x !== c),
  ].slice(0, MAX_RECENT)
  try {
    store.setItem(prefKey(KEY, scope), JSON.stringify(next))
  } catch {
    // Storage full or blocked: recents are a convenience.
  }
}

function safeStorage(): Storage | null {
  try {
    return localStorage
  } catch {
    return null
  }
}
