# Milestone 4 (part): spell checking while typing

**Status: works (2026-11-18).** Danish and English are checked together, as
[ADR 0009](../adr/0009-proofing.md) proposes: every word is checked against
`da_DK` and `en_US`, and is right if either knows it. No language is
switched automatically. Language detection stays out of the browser bundle.

## What works

| | How |
|---|---|
| **Checker in wasm** | `crates/proofing-wasm`, published as `@skriv/proofing` (`packages/proofing`, built by `build.sh`): `new Proofer()`, `load("da" \| "en", aff, dic)` from bytes, `check(word)`, `suggest(word, n)` and `misspelled(paragraph)`, which returns `[start, end, …]` in characters (what the editor's positions are). The word rules are the `proofing` crate's: numbers, words with digits, ALL-CAPS abbreviations, single letters and addresses are skipped; a full stop after a word is tried for abbreviations ("f.eks."); the three unparseable `da_DK.dic` lines (`"A/S"`, `"c/o"`, `"I/S"`) are escaped in memory when loading. |
| **Worker** | `packages/app/src/proofing/worker.ts` loads the wasm and the four dictionary files from `public/dicts/` (copied by `scripts/assets.mjs` with the READMEs) and answers `check` and `suggest`. The page's side is `client.ts`; results are cached by paragraph text in the page, so only a paragraph that changed is checked again. The main thread never waits for the worker. |
| **Wavy lines** | A wavy red line under each misspelled word, drawn in the overlay below the caret, from the engine's `selection_rects` (no layout reads while typing). Paragraphs on screen (and half a screen either way) are checked first, the rest of the document in idle time, 40 paragraphs at a time. After an edit the paragraph is checked again after 300 ms of quiet; paragraphs whose lines moved are redrawn at once from the cache. The word the caret is in is left alone for 1.2 s after an edit, so a word is not flagged half-typed. |
| **Suggestions** | Right-click on a flagged word, the context-menu key, Shift+F10, Alt+F7 (LibreOffice's spelling shortcut) or Ctrl+. opens a menu under the word (role="menu", arrow keys, Home and End, Escape returns to the document): up to five suggestions, the nearest first across both dictionaries (see "Suggestion order" below), "Ignorer" (this session) and "Tilføj til ordbog" (kept in this browser's `localStorage`, key `skriv.dictionary`, in try/catch). The word is selected while the menu is open. With the caret not in a flagged word, the keyboard shortcuts go to the next one in the paragraph, or say "Ingen stavefejl ved markøren." |
| **One undo step** | Choosing a suggestion calls the new `Editor::replace` (`replace` in `@skriv/core`): a delete and an insert in one undo group. Undo puts the misspelled word back. The typing before stays a step of its own. |
| **Switch** | The status row's "Stavekontrol: dansk og engelsk" button (`aria-pressed`) turns it off ("Stavekontrol: fra", the line through the text) and on; the choice is remembered in `localStorage` (`skriv.proofing`). While the dictionaries load it says "Stavekontrol: henter ordbøger…"; if they can't be fetched, "ikke tilgængelig", and the editor works as before. |

## Numbers (Chromium, Playwright, development server on localhost)

| | |
|---|---|
| `@skriv/proofing` wasm | 470,211 bytes raw, **124,227 bytes gzipped** (`wasm` profile: opt-level 3, LTO; no lingua or whatlang) |
| Dictionaries served | `da_DK.dic` 3,894,244 raw / 895,500 gz; `da_DK.aff` 82,864 / 16,593; `en_US.dic` 551,762 / 190,895; `en_US.aff` 3,205 / 1,087; the two READMEs 16.5 KB. **About 1.1 MB gzipped** for the four files |
| Time to load in the worker | 110–130 ms from the worker's start to ready: 19–35 ms fetching the dictionaries and the wasm, 76–111 ms parsing them (the `da_DK` compound rules are most of it). The 100-page letter's first pixels do not wait for it |
| The 100-page letter (101 pages, 1,601 paragraphs, 793 different texts) | all of it checked in **225–258 ms** in the worker (one run of the bulk loop, in 40-paragraph chunks). The only long task on the main thread in the whole run was the page's own start-up (244 ms, before the worker finished loading); the checking added none. The letter has no misspellings, so no lines are drawn on it |
| Suggestions | median about 130 ms, 95–300 ms for the words tried (kommunne, recieve, Københaven, sagsbehandlingstidd, xyzzyqwerty); 29 letters of compound (byggesagsbehandlingsgebyrerne) took 2.0 s, which is Spike 6's slow case |
| Browser suite | 120 of 120 (the 96 from before, and 8 spell-checking tests in each of Chromium with EditContext, Chromium with the textarea, and WebKit) |

## How suggestions are kept bounded

spellbook's suggester has no time limit (and wasm has no clock for one), so:
words over 18 letters skip the slow n-gram search, words over 40 letters get
no suggestions, the menu opens at once and shows "Finder forslag…" while the
worker thinks, and a suggestion that takes over 4 s is given up ("Ingen
forslag") and the worker is replaced, so checking is never stuck behind it.
Replacing the worker costs one more dictionary load (about 0.13 s).

## Suggestion order (2026-12-04)

Each dictionary gives its own suggestions, best first; the two lists are
merged by how far each word is from the typo, as typing goes
(`spell::rank`, `spell::distance`): an edit costs 1, two letters swapped
0.6, a letter doubled or undoubled 0.5, and an edit of the first letter 0.5
more. Ties keep each dictionary's order, then Danish first. Plain edit
distance was not enough: Danish compounding offers words one letter away
("redieve", "tuntill", "begning") that tie with the real fix. Now the right
word is first for recieve, untill, begining, adress, teh, sagsbehandlng and
kommunne (`proofing-wasm`'s test with the real dictionaries); before,
`receive` was fourth of five.

## Not done

- **Misspellings the dictionaries accept** (ADR 0009's consequences): Danish
  compounding accepts "tidspunk", and a word the other language knows
  ("born") is never flagged.
- **Per-document or per-paragraph language** (strict mode), the document's
  `fo:language`, and a per-document ignore list: the whole app proofs one
  mixed language, and "Ignorer" lasts until the page is reloaded.
- **Managing the personal dictionary** (listing or removing words): it is a
  list in `localStorage`; a word can only be removed there.
- **British English.** `en_GB` is LGPL; it ships only after the data-licence
  decision (ADR 0009, `docs/licences.md`).
- **Locked paragraphs** are skipped by the idle pass (they can't be edited
  yet); fields and footnotes get no special handling.
- **Screen readers.** The lines are `aria-hidden` and nothing announces a
  misspelling; the browser's own spell checking is off in the editor's
  textarea. Not tested with assistive technology.
- **Firefox** is not in the browser suite (as before).
- **Touch**: no long-press menu; the keyboard shortcuts and the context menu
  are what there is.

## Files

`crates/proofing-wasm/`, `packages/proofing/`, `packages/app/src/proofing/`
(`index.ts` the controller, `client.ts`, `worker.ts`, `menu.ts`,
`protocol.ts`), `packages/app/e2e/proofing.spec.ts`; `Editor::replace` in
`crates/editor` with its test; licences in `docs/licences.md`.
