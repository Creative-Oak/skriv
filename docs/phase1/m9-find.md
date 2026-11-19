# Milestone 9: find and replace ("Søg og erstat")

**Status: works (2026-11-19).** Search is in the page, replacing is in the core.
Tested in Chromium (EditContext), Chromium with the textarea, and WebKit.

## What it does

| | |
|---|---|
| **Find bar** | Ctrl/Cmd+F opens a compact bar docked above the pages (not a modal; the scroller gives it room). Field "Søg", the count ("3 af 12", "Ingen resultater", or "12 resultater" when the selection is not on a match), previous and next, and two checkboxes: "Forskel på store og små bogstaver" and "Hele ord". A short selection in one paragraph becomes the search text when the bar opens. |
| **Moving** | Enter / Shift+Enter in the field, F3 / Shift+F3 and Ctrl/Cmd+G / Ctrl/Cmd+Shift+G anywhere (with the bar closed they open it and go on from the last search). Next from the last match wraps to the first. The current match is **selected in the document** and scrolled into view (the editor's own `select`, which reveals the caret); the field keeps focus. |
| **Close** | Esc, or the close button. Focus goes back to the document and the selection stays on the current match, so typing replaces it as it would any selection. The highlights go. |
| **Highlights** | Every match on or near the screen is a tinted box in a `.finds` layer of the overlay (the paper layer, `aria-hidden`, under the caret, the selection and the spelling lines); the current one is orange with a ring, the others yellow. Drawn from the engine's `selection_rects` (no layout reads), only for paragraphs on pages within a screen of the viewport, again on scroll (60 ms) and zoom. In forced-colours mode they become outlines. |
| **Replace** | Ctrl+H (Ctrl, or Cmd where the OS lets the page have it) or the chevron in the bar opens the row "Erstat med" with "Erstat" and "Erstat alle". "Erstat" replaces the current match and goes on to the next (the first press, with nothing selected yet, only finds). Enter in the replace field is "Erstat". An empty replacement deletes the matches. |
| **Replace all** | One call to the core (`Editor::replace_all`, `replace_all` in wasm, `Doc.replaceAll` in the app): back to front, **one undo step** ("Fortrudt: Erstatning"), one `Editor::sync` (the incremental derivation, no full rebuild), one layout. Announced and shown in the status row: "12 erstatninger", "1 erstatning", plus ", 2 sprunget over (kan ikke redigeres)" when some were in paragraphs the editor can't change. |
| **Formatting** | A replacement takes the character formatting of the first character it replaces: the new text is put in after that character (formatting in the CRDT grows at the end of a run) and the old text taken away; a link, which doesn't grow, is put back on explicitly. A replaced bold word stays bold. |

## What is searched

Body text and **table cells** (every paragraph in the layout input, in order).
Not searched, because they aren't editable in place or aren't in the paragraph
list: headers and footers, footnotes and endnotes (their text lives with the
note, not in the body paragraphs), text boxes and other frames. Paragraphs with
hidden text have no place on a page and are left out. Paragraphs the core holds
as opaque (a section inside a table, say) **are** found and highlighted, but
"Erstat" says it can't edit them and "Erstat alle" skips them and says how many.
A match is never across paragraphs, and the matches of one paragraph don't
overlap ("aa" in "aaa" is one).

## How matching works (`packages/app/src/search.ts`)

The core hands over every paragraph's text in one call (`Session.texts()`,
joined with NUL) and the page searches it; nothing about the document is kept
between searches, so the results are simply made again after each edit.

- **Unicode.** Query and text are put in NFC (a decomposed "a" + ring finds "å"),
  and case is folded with the browser's `toLowerCase` (æ/Æ, ø/Ø, å/Å, and
  the rest). When folding or NFC changes the text's length (or there are
  characters outside the BMP), a map from folded units back to the original
  characters is built cluster by cluster, so a match is always reported as a
  range of the original characters and never ends inside a combining
  sequence. Offsets are in characters (code points), as the editor's positions are.
- **Hele ord.** The character before and after a match is not a letter, digit,
  mark or "_" (`\p{L}\p{N}\p{M}_`): "ø" is no whole word in "søn", "by" is none
  in "byen", and "ærø" is one in "Ærø." The edge is only checked where the match
  itself ends in a word character.
- **Not done:** no wildcards or regular expressions, no "search backwards from
  the caret as the field changes" other than from where the search began, no
  ligature/diacritic-insensitive search ("a" finds "å" in some programs;
  here it doesn't), and the final sigma is folded without its context.

## Keeping up with edits

An edit in the document (including undo) clears the highlights at once (the
lines moved) and searches again 150 ms later, without moving the selection;
the count then reads "12 resultater" unless the selection is on a match.
Typing in the field searches after 90 ms and goes to the first match from where
the search began (the caret when the bar opened, then the last match visited),
so the match doesn't jump while you add letters. A whole new search of the
100-page letter is cheap enough that it isn't patched per paragraph.

## Numbers (Chromium, Playwright, development server on localhost, idle machine)

| | |
|---|---|
| **Search** on the 100-page letter (1,601 paragraphs, "ansøgning": 600 matches), texts fetched from the core and searched | **median 1.0–3.5 ms, worst 2–5 ms** over 20 runs (target: under 20 ms) |
| **Replace 500** of them in one call (core call and the view reading back 97 changed pages) | first, cold: **core 80–98 ms, whole edit 103–127 ms**; the next two (other texts): core 67–84 ms, **whole edit 84–106 ms** (target: under 100 ms). The first runs after a page load are slower while the engine's code warms up and new text is shaped; the bar's "Erstat alle" of all 600 with a replacement that was already shaped took 71–77 ms (core about 50 ms, view about 20–25 ms). The suite's check only guards against a regression (under 160 ms), as it runs workers side by side. |
| Same in the core natively (debug-optimised, 1,200 replacements) | derive 24 ms, layout 37 ms, edits 12 ms |

What made it fast enough: one `replace_ranges` call per paragraph (the Loro
flow backend finds the paragraph once, not once per edit, and does the edit
with one `splice` and one delete), and `resync` no longer converts every
paragraph in the changed run again, only the ones whose content changed (a
paragraph that comes out the same keeps its derived layout input and its
places). What is left is mostly layout of the changed paragraphs and
reading the changed pages back.

## Accessibility

- The bar is `<search aria-label="Søg og erstat">` (a landmark) with
  `data-region="find"`: **F6** goes toolbar, outline, find bar (when open),
  document, status row. Both fields have labels ("Søg", "Erstat med"), the
  options are real checkboxes with visible labels, buttons have names
  ("Forrige", "Næste", "Luk søgning", "Erstat", "Erstat alle", the chevron
  "Vis erstat" / "Skjul erstat" with `aria-expanded`).
- The count is said politely through the one live region (`announce`): after a
  search, and with each step ("3 af 12"); replace all says "12 erstatninger".
  The visible count is not itself live, so nothing is read twice. Edit-driven
  recounts are silent.
- Esc closes the bar and puts focus back in the document.
- axe (WCAG 2.1 A and AA): zero violations on the bar with matches, with the
  replace row, and with no results (`a11y.spec.ts`). The shortcuts dialog
  (Ctrl+/) has a "Søg og erstat" group.
- The highlights are `aria-hidden` in the overlay; a screen reader hears the
  count and the selection moving. **Not tested with a screen reader.**

## Shortcuts

| | |
|---|---|
| Ctrl/Cmd+F | Open the bar (a selection becomes the search text) |
| Ctrl/Cmd+H | Open the bar with the replace row |
| Enter, F3, Ctrl/Cmd+G | Next |
| Shift+Enter, Shift+F3, Ctrl/Cmd+Shift+G | Previous |
| Enter in "Erstat med" | Replace the current match, go to the next |
| Esc | Close; the match stays selected in the document |

## Tests

- `cargo test -p skriv-editor`: `replace_all_is_one_undo_step_and_saves` (one
  undo step and redo, no full derivation, `check_derived` equal to a fresh
  derivation, save and reopen with every untouched element byte-identical,
  empty replacement, overlapping and cross-paragraph ranges skipped),
  `replace_all_keeps_the_first_characters_formatting`,
  `replace_all_keeps_a_link`, `replace_all_works_in_table_cells`, and a
  hidden paragraph skipped and kept byte-identical (added to the hidden-text
  test). The random structural edits against a fresh derivation exercise the
  reuse in `resync`.
- `packages/app/e2e/find.spec.ts` (all three projects): Ctrl+F finds and
  counts; next, previous, F3, Ctrl+G wrap; highlights in the overlay and the
  current one stronger; scrolled into view; case and whole-word options;
  Danish case folding, "ø" not a whole word in "qsøn", a decomposed å found
  by a composed one; typing in the document updates the count; Escape returns
  focus with the match selected; a selection becomes the search text; replace
  one (and on to the next); a replaced bold word stays bold; replace all as
  one undo step and its announcement; an empty replacement; the 100-page
  letter's timings. `a11y.spec.ts`: axe, the landmark, F6, names, the
  announcement, the shortcuts dialog.

## Not done

- Notes, headers and footers, text boxes (see above); regular expressions;
  "search in selection"; remembering the options between sessions; a
  "replace" that keeps the case pattern of the match ("Hund" → "Kat" stays
  "Kat").
- Replacing the text of fields (a page number, a date) or an inline object a
  match happens to cover replaces the object with plain text.
- A match across a tracked change or a comment anchor is replaced as
  text; their markers stay where the CRDT puts them.
- One replacement text for all matches only; no per-match preview.
- Cmd+H on a Mac is the system's "hide"; the browser never sees it, so use
  the chevron in the bar or Ctrl+H there.
- No screen-reader testing of the bar.

## Files

`crates/editor` (`Editor::replace_all`, `Replaced`, the reuse in `resync`),
`crates/crdt` (`CrdtDoc::replace_ranges`, the Loro flow override,
`Para::link_at`), `crates/wasm` (`texts`, `replace_all`),
`packages/app/src/search.ts` (matching), `find.ts` (the bar, highlights,
navigation, replacing), `core.ts` (`allTexts`, `replaceAll`), `editing.ts`
(`replaceAll`), `a11y.ts` (the F6 region), `index.html` and `style.css` (the
bar, the shortcuts), `e2e/find.spec.ts`, `e2e/a11y.spec.ts`.
