// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Messages between the app and the proofing worker.

/** A grammar issue: characters `a` to `b` of the paragraph, the rule, a Danish message, replacements for the range. */
export interface GrammarIssue {
  a: number
  b: number
  rule: string
  msg: string
  sug: string[]
}

export type ToWorker =
  | { t: 'init'; base: string; wasm?: string }
  /**
   * Check paragraphs: each item is a request number, the paragraph's text and
   * its language runs (`[start, end, code, …]` in characters: 1 Danish, 2
   * English, 3 not proofed; text no run covers is proofed as a mix).
   */
  | { t: 'check'; id: number; items: [number, string, number[]][] }
  /** `mode`: the language at the word (0 none set, 1 Danish, 2 English, 3 not proofed). */
  | { t: 'suggest'; id: number; word: string; n: number; mode: number }
  /** The personal dictionary: replaces the earlier list. */
  | { t: 'words'; words: string[] }

export type FromWorker =
  /** The dictionaries are loaded: milliseconds in all, and fetching them / the wasm / parsing. */
  | { t: 'ready'; ms: number; fetchMs: number; parseMs: number }
  | { t: 'failed'; error: string }
  /**
   * For each item: its request number, the misspelled `[start, end, …]` in characters, and the grammar issues.
   * `crashed`: the checker threw (a wasm trap leaves it unusable) while checking one item: that item has an
   * empty result so it is not asked again, the items after it are left out, and the worker should be replaced.
   */
  | {
      t: 'checked'
      id: number
      results: [number, Uint32Array, GrammarIssue[]][]
      ms: number
      crashed?: string
    }
  /** `crashed`: as for `checked`. */
  | { t: 'suggested'; id: number; words: string[]; ms: number; crashed?: string }
