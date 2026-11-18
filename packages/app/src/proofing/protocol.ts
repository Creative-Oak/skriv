// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Messages between the app and the proofing worker.

export type ToWorker =
  | { t: 'init'; base: string }
  /** Check paragraphs: each item is a request number and the paragraph's text. */
  | { t: 'check'; id: number; items: [number, string][] }
  | { t: 'suggest'; id: number; word: string; n: number }

export type FromWorker =
  /** The dictionaries are loaded: milliseconds in all, and fetching them / the wasm / parsing. */
  | { t: 'ready'; ms: number; fetchMs: number; parseMs: number }
  | { t: 'failed'; error: string }
  /** For each item: its request number and `[start, end, …]` in characters. */
  | { t: 'checked'; id: number; results: [number, Uint32Array][]; ms: number }
  | { t: 'suggested'; id: number; words: string[]; ms: number }
