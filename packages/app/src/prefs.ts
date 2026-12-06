// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// What the person chose (view options, recent commands and characters, the
// date format, the spelling switch, the personal dictionary) is kept in the
// browser's localStorage. The standalone app owns the page and uses
// `skriv.<name>`. An embedded editor is a guest on the host's page: its keys
// are `skriv.embed.<name>`, so it neither reads nor overwrites what the host
// (or the standalone app on the same origin) keeps under the plain names.
// Two embedded editors on one page would share those keys; a host that wants
// them apart gives each a `prefsNamespace`: `skriv.embed.<id>.<name>`.

let prefix = 'skriv.'

/** What a host's id may keep: letters, digits, `_` and `-`; the rest becomes `_`. Nothing left: no namespace. */
function cleanNamespace(id: string | undefined): string {
  return (id ?? '').replace(/[^A-Za-z0-9_-]/g, '_').slice(0, 64)
}

/** Called once by `createEditor`, before anything reads a preference. */
export function usePrefs(embedded: boolean, namespace?: string): void {
  const id = embedded ? cleanNamespace(namespace) : ''
  prefix = embedded ? (id ? `skriv.embed.${id}.` : 'skriv.embed.') : 'skriv.'
}

/** The storage key of the preference `name`. */
export const prefKey = (name: string): string => prefix + name

/** A choice kept in the browser (private mode and blocked storage just forget it). */
export function pref(name: string): string | null {
  try {
    return localStorage.getItem(prefKey(name))
  } catch {
    return null
  }
}

export function setPref(name: string, value: string): void {
  try {
    localStorage.setItem(prefKey(name), value)
  } catch {
    // The choice holds for this session only.
  }
}
