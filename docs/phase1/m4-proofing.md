# Milestone 4 (part): spell and grammar checking while typing

**Status: works (2026-11-18); language marks, grammar and a personal
dictionary added 2026-12-04 (see "Language, grammar and the personal
dictionary" below).** Danish and English are checked together, as
[ADR 0009](../adr/0009-proofing.md) proposes: every word is checked against
`da_DK` and `en_US`, and is right if either knows it, in text with no
language set. Language detection stays out of the browser bundle.

## What works

| | How |
|---|---|
| **Checker in wasm** | `crates/proofing-wasm`, published as `@skriv/proofing` (`packages/proofing`, built by `build.sh`): `new Proofer()`, `load("da" \| "en", aff, dic)` from bytes, `check(word)`, `suggest(word, n)` and `misspelled(paragraph)`, which returns `[start, end, …]` in characters (what the editor's positions are). The word rules are the `proofing` crate's: numbers, words with digits, ALL-CAPS abbreviations, single letters and addresses are skipped; a full stop after a word is tried for abbreviations ("f.eks."); the three unparseable `da_DK.dic` lines (`"A/S"`, `"c/o"`, `"I/S"`) are escaped in memory when loading. |
| **Worker** | `packages/app/src/proofing/worker.ts` loads the wasm and the four dictionary files from `public/dicts/` (copied by `scripts/assets.mjs` with the READMEs) and answers `check` and `suggest`. The page's side is `client.ts`; results are cached by paragraph text in the page, so only a paragraph that changed is checked again. The main thread never waits for the worker. |
| **Wavy lines** | A wavy red line under each misspelled word, drawn in the overlay below the caret, from the engine's `selection_rects` (no layout reads while typing). Paragraphs on screen (and half a screen either way) are checked first, the rest of the document in idle time, 40 paragraphs at a time. After an edit the paragraph is checked again after 300 ms of quiet; paragraphs whose lines moved are redrawn at once from the cache. The word the caret is in is left alone for 1.2 s after an edit, so a word is not flagged half-typed. |
| **Suggestions** | Right-click on a flagged word, the context-menu key, Shift+F10, Alt+F7 (LibreOffice's spelling shortcut) or Ctrl+. opens a menu under the word (role="menu", arrow keys, Home and End, Escape returns to the document): up to five suggestions, the nearest first across both dictionaries (see "Suggestion order" below), "Ignorer" (this session) and "Tilføj til ordbog" (kept in this browser's `localStorage`, key `skriv.dictionary`, in try/catch). The word is selected while the menu is open. With the caret not in a flagged word, the keyboard shortcuts go to the next one in the paragraph, or say "Ingen stave- eller grammatikfejl ved markøren." |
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
- **A per-document ignore list**: "Ignorer" lasts until the page is reloaded.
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

## Language, grammar and the personal dictionary (2026-12-04)

**Language is a character property.** ODF's `fo:language` and `fo:country`
are two marks like any other (`crates/editor/src/lang.rs`; CRDT keys
`Δstyle:text-properties|fo:language` and `…|fo:country`, and the same two
on a paragraph). A character's language is the first of: its own mark, its
character style's, its paragraph's own property, its paragraph style's (and
that style's parents'). `set_language` marks a selection, or with a caret
the whole paragraph, in one undo step; "Automatisk" takes the direct
language off. Written as LibreOffice writes it (`da`/`DK`, `en`/`US`,
`zxx`/`none`).

- **What the checker does with it.** Unmarked text: as before, both
  dictionaries. Danish: only `da_DK`. English: only `en_US`. `zxx`
  ("Ingen korrektur") and any other language (German, say: there is no
  dictionary) are not checked. Suggestions come from the marked language's
  dictionary only.
- **The document's default style does not count.** LibreOffice writes its
  interface language there whatever the text is, so a Danish letter from an
  English LibreOffice says `en-US` and would be red from end to end. Text
  with no language from a paragraph, character style or direct mark is
  unmarked and mixed (ADR 0009 stays the default). A named paragraph style
  that says `da-DK` or `en-US` does count. Only the Western attributes are
  read (not `style:language-asian` or `-complex`).
- **UI.** Formatér › Sprog: Dansk, Engelsk, Ingen korrektur, Automatisk
  (ticked for the caret or selection). The status bar shows the language at
  the caret (those four, or "Flere sprog" over a mix, or "Andet sprog (de),
  ingen korrektur"). The announcement says "Sprog: dansk".
- **LibreOffice.** A file written by `Editor::set_language` was converted
  with `soffice --headless --convert-to docx`: the paragraph came out
  `w:lang en-US`, the five characters `en-US`, the third paragraph `zxx`,
  and the rest of that file `da-DK`. Converted to `.odt` by LibreOffice and
  read back by `examples/lang.rs`: the same three. (`cargo run -p
  skriv-editor --example lang -- write in.odt out.odt`.)

**Grammar** (`crates/proofing/src/grammar.rs`, run in the same worker): our
own rules over a paragraph's words, no parser, no model, no dependency. Each
issue has a character range, a rule id, a Danish message and replacements
for the range. Underlined with a blue dashed line (`.gsquig`), where
spelling is a red wavy one, so the two differ in pattern as well as colour;
the same right-click, Alt+F7 or Ctrl+. menu shows the message, the
replacements and "Ignorer" (this session; by rule and text). No "Tilføj til
ordbog". The editor's language marks route the rules; in unmarked text only
the language-neutral rules run everywhere, and a language's own rules only
in a sentence whose function words are clearly that language's (a list of
about 35 words each, `grammar::guess`; not a detector).

| rule | catches | language |
|---|---|---|
| `repeated-word` | "det det" (not "ja ja", "had had", all caps, numbers) | any |
| `double-space` | two spaces in a row (not indentation or trailing) | any |
| `space-before-punct` | "ja , nej", "sandt ?" (not "...", ".odt", ":)", "12 : 30") | any |
| `sentence-capital` | "Han kom. han gik" (not after an abbreviation, a number, a word without vowels, ALL CAPS, or before "iPhone") | any |
| `en-lowercase-i` | "i went", "i'm" (not "(i)", "i, j", Danish "i") | English |
| `en-a-an` | "a event", "an dog" (not "a university", "an hour", "an MBA", capitalised words) | English |
| `da-at-infinitive` | "at går" for "at gå"; present forms that are also nouns ("bruger") and "er", "har" are left out | Danish |
| `da-pronoun-infinitive` | "jeg gå" for "jeg går", only where the pronoun opens a sentence or a clause (after "og", "at", "når", …), never after a verb ("Hvad skal jeg gøre") | Danish |

**False positives, measured.** Text believed correct, so every issue is a
false positive until looked at (`cargo run -p skriv-proofing
--no-default-features --example grammar_fp -- da|en|mixed FILE…`):

| text | characters | issues |
|---|---|---|
| `crates/proofing/corpus/handwritten`, Danish paragraphs (committed) | 23,000 | 0 (marked and unmarked) |
| the same, English paragraphs | 8,900 | 0 |
| text of the 13 generated fidelity `.odt` files, Danish | 18,900 | 2, both my text extraction (a page-number field and a deletion removed, leaving "Se side ." and a double space) |
| Danish Wikipedia, 11 articles of the spike's manifest (fetched, not committed) | 147,700 | 3: two `sentence-capital` that are lower-case sentence starts in the article ("årrække. et argument"), one `space-before-punct` in a grammar notation ("huset ; stamform") |
| English Wikipedia, 12 articles | 242,400 | marked English: 4, all inside the articles' Old Danish and Danish quotations (a lower-case "oc", "i" three times); unmarked: 1 (the same "oc") |

So about 3 in 190,000 Danish characters and none of the Danish-specific
rules ever fired on correct text. Found and fixed by this measuring: the
guess counted "i", "is", "to" and "by" as English, so Danish sentences ran
the English "i" rule; abbreviations ("kvm.", "pga.", "flg.", "tidl.",
"hhv.", "f. eks.", "fork.", "sing.") made `sentence-capital` fire, now a list
plus "no vowel means abbreviation"; "PDF/A and" read as the article "A".
No rule was dropped. The numbers say little about the Danish verb rules'
precision: they never had an occasion to misfire. As a recall check
`tests/grammar.rs` puts errors into the committed corpus ("at skrive" to
"at skriver", a lower-case sentence start): 12 of 12 found. Known gaps: a
verb-first clause after "at" ("Han mente, at ser man på tallene, …") would be
flagged; the verb list is about 65 verbs; "de" and "det" are never treated as
subjects.

**Personal dictionary.** `packages/app/src/proofing/personal.ts` defines
`PersonalDictionary` (`list`, `get`, `add`, `remove`, all promises), so a host
(Birk) can keep a person's words with the person; `LocalDictionary` is the
default, in `localStorage` under `skriv.dictionary`, the key the first
"Tilføj til ordbog" already used. `new Proofing({ …, dictionary })` takes a
host's. The checker (not the page) holds the words (`Proofer.set_personal`),
so a change reaches every paragraph: the page sends the list to the worker
(again after a restart), drops its cache and checks again. Formatér › Sprog ›
"Personlig ordbog…" opens a dialog (`dictionary.ts`): the words, a field and
"Tilføj", "Fjern" on each, "Luk". "Tilføj til ordbog" in the menu keeps the
word's case as typed; matching ignores case.

**Size.** `@skriv/proofing` wasm, built the same way before and after:
485,289 → 540,332 bytes raw (+55,043), 129,500 → 149,173 gzipped (+19,673).

**Tests.** Rust: a test per grammar rule (positives, negatives, both
languages), language routing, the corpus and seeded errors
(`crates/proofing`), `proofing-wasm`'s runs, personal words and JSON,
`editor`'s `tests/lang.rs` (styles with da-DK and en-US, selection, caret,
undo, save and reopen). Browser (`e2e/language.spec.ts`): set a paragraph's
language and see the status bar, the lines and undo; a selection; the
language through "Fortsæt"; a grammar fix, "Ignorer" and the keyboard; the
Danish "at" rule; the dictionary dialog, a word surviving a reload, removal,
and axe on the menu and dialog.

## Files

`crates/proofing-wasm/`, `packages/proofing/`, `packages/app/src/proofing/`
(`index.ts` the controller, `client.ts`, `worker.ts`, `menu.ts`,
`protocol.ts`, `personal.ts`, `dictionary.ts`, `language.ts`,
`proofing.css`), `packages/app/e2e/proofing.spec.ts` and `language.spec.ts`;
`Editor::replace` in `crates/editor` with its test, and `lang.rs` there;
`crates/proofing/src/grammar.rs` and `lang.rs`; licences in
`docs/licences.md` (no new dependency).
