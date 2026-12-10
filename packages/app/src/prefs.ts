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

/** An object holding a per-editor localStorage key prefix (normally `Scope`). */
export interface PrefScope {
  prefPrefix: string
}

let defaultPrefix = 'skriv.'

/** What a host's id may keep: letters, digits, `_` and `-`; the rest becomes `_`. Nothing left: no namespace. */
function cleanNamespace(id: string | undefined): string {
  return (id ?? '').replace(/[^A-Za-z0-9_-]/g, '_').slice(0, 64)
}

/** Compute the localStorage prefix for an editor instance without mutating module state. */
export function prefsPrefix(embedded: boolean, namespace?: string): string {
  const id = embedded ? cleanNamespace(namespace) : ''
  return embedded ? (id ? `skriv.embed.${id}.` : 'skriv.embed.') : 'skriv.'
}

/** Called by `createEditor` (passing `scope`) or standalone tests (updating default prefix). */
export function usePrefs(embedded: boolean, namespace?: string, scope?: PrefScope): void {
  const next = prefsPrefix(embedded, namespace)
  if (scope) scope.prefPrefix = next
  else defaultPrefix = next
}

/** The storage key of the preference `name`. */
export const prefKey = (name: string, scope?: PrefScope): string =>
  (scope ? scope.prefPrefix : defaultPrefix) + name

/** A choice kept in the browser (private mode and blocked storage just forget it). */
export function pref(name: string, scope?: PrefScope): string | null {
  try {
    return localStorage.getItem(prefKey(name, scope))
  } catch {
    return null
  }
}

export function setPref(name: string, value: string, scope?: PrefScope): void {
  try {
    localStorage.setItem(prefKey(name, scope), value)
  } catch {
    // The choice holds for this session only.
  }
}
