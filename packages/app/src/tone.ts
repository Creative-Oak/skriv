// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Which of Birk's avatar tones a person has: Birk's own hash of the name
// (`toneIndex` in `@birk/ui`, `display.tsx`), so a caret is the colour of the
// person's avatar. The same name is the same tone everywhere.

/**
 * How many tones Birk's Avatar picks from: `--birk-avatar-1-*` to `-7-*`.
 * The eighth tone is the muted grey for people outside the organisation, and
 * is not picked by name.
 */
export const TONES = 7

/** 0 to `TONES - 1` (tone 1 to 7 in Birk): the hash of the lower-cased name, as Birk's. */
export function toneOf(name: string): number {
  let hash = 0
  for (const char of name.toLowerCase()) hash = (hash * 31 + char.charCodeAt(0)) | 0
  return Math.abs(hash) % TONES
}
