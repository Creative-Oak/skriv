// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The language of text, as the person sees it: the choices in the
// Formatér menu's "Sprog" group and the name in the status bar.

import type { LangChoice, LangValue } from '../core'

/** The four choices, in menu order. */
export const LANGUAGE_CHOICES: [choice: LangChoice, name: string][] = [
  ['da', 'Danish'],
  ['en', 'English'],
  ['zxx', 'No proofing'],
  ['auto', 'Automatic'],
]

/** Which choice is ticked for what is at the caret or selection. */
export function ticked(v: LangValue, choice: LangChoice): boolean {
  if (choice === 'auto') return !v.direct
  return v.direct && !v.mixed && v.lang === (choice === 'zxx' ? 'zxx' : choice)
}

/** The language at the caret, for the status bar: "Danish", "English", "No proofing", "Automatic". */
export function languageLabel(v: LangValue): string {
  if (v.mixed) return 'Multiple languages'
  switch (v.lang) {
    case null:
      return 'Automatic'
    case 'da':
      return 'Danish'
    case 'en':
      return 'English'
    case 'zxx':
      return 'No proofing'
    default:
      // A language the file names that has no dictionary here: not proofed.
      return `Other language (${v.lang}), no proofing`
  }
}
