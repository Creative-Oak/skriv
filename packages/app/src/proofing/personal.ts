// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The personal dictionary: words the spell checker should accept. Behind a
// small interface so a host (Birk) can keep a person's words with their
// account; the default keeps them in this browser's localStorage.

import { type PrefScope, prefKey } from '../prefs'

export interface PersonalDictionary {
  /** Every word, in the order to show them. */
  list(): Promise<string[]>
  /** Whether the word is in the dictionary (case does not matter). */
  get(word: string): Promise<boolean>
  /** Add a word; a word already there (in any case) is left as it is. */
  add(word: string): Promise<void>
  /** Remove a word (in any case). */
  remove(word: string): Promise<void>
}

/** A word as it is kept: trimmed, one word, no longer than a long compound. */
export function cleanWord(word: string): string | null {
  const w = word.trim()
  return w.length > 0 && w.length <= 64 && !/[\s\p{C}]/u.test(w) ? w : null
}

function sorted(words: Iterable<string>): string[] {
  return [...words].sort((a, b) => a.localeCompare(b, 'da'))
}

/**
 * The words in this browser's `localStorage` (`skriv.dictionary`, `skriv.embed.dictionary` when embedded; a JSON
 * list; what the first version of "Tilføj til ordbog" wrote still reads).
 * A browser that refuses storage keeps them for the session only.
 */
export class LocalDictionary implements PersonalDictionary {
  private words: string[]

  constructor(private readonly key = prefKey('dictionary')) {
    this.words = this.read()
  }

  static forScope(scope: PrefScope): LocalDictionary {
    return new LocalDictionary(prefKey('dictionary', scope))
  }

  private read(): string[] {
    try {
      const v: unknown = JSON.parse(localStorage.getItem(this.key) ?? '[]')
      const list = Array.isArray(v) ? v.filter((w): w is string => typeof w === 'string') : []
      return sorted(new Set(list.map(cleanWord).filter((w): w is string => w !== null)))
    } catch {
      return []
    }
  }

  private write(): void {
    try {
      localStorage.setItem(this.key, JSON.stringify(this.words))
    } catch {
      // Private mode or a full disk: the words last until the page is closed.
    }
  }

  async list(): Promise<string[]> {
    return [...this.words]
  }

  async get(word: string): Promise<boolean> {
    const w = word.toLowerCase()
    return this.words.some((x) => x.toLowerCase() === w)
  }

  async add(word: string): Promise<void> {
    const w = cleanWord(word)
    if (!w || (await this.get(w))) return
    this.words = sorted([...this.words, w])
    this.write()
  }

  async remove(word: string): Promise<void> {
    const w = word.toLowerCase()
    this.words = this.words.filter((x) => x.toLowerCase() !== w)
    this.write()
  }
}

/**
 * A host's own storage as a `PersonalDictionary` (the embed's `dictionary`
 * option: `list`, `add` and `remove`; `get` is `list` with the case ignored).
 */
export function fromHost(host: {
  list(): Promise<string[]>
  add(word: string): Promise<void>
  remove(word: string): Promise<void>
}): PersonalDictionary {
  const read = async (): Promise<string[]> => {
    try {
      return await host.list()
    } catch {
      return []
    }
  }
  const self: PersonalDictionary = {
    list: async () => sorted(new Set((await read()).map(cleanWord).filter((w) => w !== null))),
    get: async (word) => {
      const w = word.toLowerCase()
      return (await read()).some((x) => x.toLowerCase() === w)
    },
    add: async (word) => {
      const w = cleanWord(word)
      if (w && !(await self.get(w))) await host.add(w)
    },
    remove: async (word) => {
      const w = word.toLowerCase()
      for (const x of await read()) if (x.toLowerCase() === w) await host.remove(x)
    },
  }
  return self
}
