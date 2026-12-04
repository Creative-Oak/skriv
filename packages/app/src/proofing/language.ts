// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The language of text, as the person sees it: the choices in the
// Formatér menu's "Sprog" group and the name in the status bar.

import type { LangChoice, LangValue } from '../core'

/** The four choices, in menu order. */
export const LANGUAGE_CHOICES: [choice: LangChoice, name: string][] = [
  ['da', 'Dansk'],
  ['en', 'Engelsk'],
  ['zxx', 'Ingen korrektur'],
  ['auto', 'Automatisk'],
]

/** Which choice is ticked for what is at the caret or selection. */
export function ticked(v: LangValue, choice: LangChoice): boolean {
  if (choice === 'auto') return !v.direct
  return v.direct && !v.mixed && v.lang === (choice === 'zxx' ? 'zxx' : choice)
}

/** The language at the caret, for the status bar: "Dansk", "Engelsk", "Ingen korrektur", "Automatisk". */
export function languageLabel(v: LangValue): string {
  if (v.mixed) return 'Flere sprog'
  switch (v.lang) {
    case null:
      return 'Automatisk'
    case 'da':
      return 'Dansk'
    case 'en':
      return 'Engelsk'
    case 'zxx':
      return 'Ingen korrektur'
    default:
      // A language the file names that has no dictionary here: not proofed.
      return `Andet sprog (${v.lang}), ingen korrektur`
  }
}
