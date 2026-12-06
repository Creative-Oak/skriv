# Milestone 7: accessibility pass

**Status: automated checks done, manual screen-reader test not done (2026-11-18).**
skriv is for people including Danish public-sector staff, so the app has to meet
WCAG 2.1 AA (the public-sector web accessibility law). This pass covers
everything a script can check. What a screen reader actually says when
somebody edits in the owned view is still **the open risk from Spike 2**
([02-results.md](../spikes/02-results.md)): it can't be automated, and the
script for doing it by hand is at the end of this page.

## What is checked automatically

`packages/app/e2e/a11y.spec.ts`, in Chromium (EditContext), Chromium with
`?input=textarea`, and WebKit:

| Check | How |
|---|---|
| **axe, WCAG 2.1 A and AA** (`@axe-core/playwright` 4.10.2, tags `wcag2a wcag2aa wcag21a wcag21aa`, no rule switched off) | On the start screen, the recent-documents list, the open municipal letter, the Filer, Formatér, Tabel and style menus, the spelling-suggestions menu, the "Ikke vist" panel, the shortcuts dialog, and the letter at 200 % zoom, in the light and the dark theme (2026-12-04). **Zero violations.** Colour contrast is among the rules axe runs. |
| **Keyboard** | F6 / Shift+F6 / Ctrl+F6 cycle the four regions (and skip the outline when it is hidden); Tab goes header, tray, outline (in the text Tab types a tab: F6 leaves it, as does Shift+Tab); the shortcuts dialog opens from the command palette (Ctrl+., also Ctrl+/ or Ctrl+Shift+P) and from the Filer menu, keeps Tab inside it and closes on Escape with focus back in the document; a menu gives focus back to its button on Escape; the outline links take the caret to their heading; a focus ring (2 px) shows on a focused button. |
| **Announcements** | There is one polite live region (`#announce`) plus the existing error `role="alert"`; "Fed til", "Fed fra", "Overskrift 2", "Punktliste", "Fortrudt: …", "Gentaget: …", "Gemt", "Gemt i browseren", "Side N af M" and "Stavefejl" appear in it; typing a paragraph of text announces nothing beyond the autosave. |
| **What the document exposes** | The accessibility tree (`ariaSnapshot`): headings with the document's levels, lists as lists with their numbers in the item text, tables as tables with rows and cells, images with their alt text (a picture in the text without one is `img` named "Billede uden alternativ tekst", see [m10-pictures.md](m10-pictures.md)), the paper / caret / selection / squiggles hidden; on the EditContext path the editing host is a multi-line `textbox` named "Dokumenttekst" and the DOM selection follows the caret (`mirror()`); on the textarea path the textarea named "Dokumenttekst ved markøren" holds the caret's paragraph and the document beside it is a `document` named "Dokumentets tekst". |
| **Zoom** | At 640 × 450 (200 % of a 1280 × 900 window) the tray wraps to a second row, nothing overflows horizontally, the pill and the status row stay inside the window. |

Not tested in WebKit: Tab and focus-ring tests, because Safari leaves buttons
out of the Tab order unless "Press Tab to highlight each item" is on (or you
hold Option); Playwright's WebKit does the same. F6 reaches the regions there
all the same (it focuses them directly). See the manual test.

## What the accessibility tree looks like

The municipal letter, Chromium, EditContext path (abridged):

```
- banner: heading "danish-municipal-letter" [level=1], button "Åbn…", button "Gem"
- toolbar "Redigering og visning": button "Filer", "Fortryd", "Gentag", zoom…, "Indhold" [pressed], "Formatér", "Tabel"
- navigation "Indhold": list: listitem: link "Afgørelse om byggetilladelse", …
- main "Dokument":
  - textbox "Dokumenttekst":
    - table: row: cell: paragraph "Anne Østergaard …", cell: paragraph "Dato: …"
    - heading "Afgørelse om byggetilladelse" [level=1]
    - paragraph …
    - heading "Klagevejledning" [level=2]
    - list: listitem "1. Du kan klage til Planklagenævnet.", listitem "2. Klagefristen er 4 uger.", …
    - paragraph "Med venlig hilsen"
- toolbar "Typografi og tekst": button "Typografi: Brødtekst", "Fed", "Kursiv", "Understreget", "Punktliste", "Nummereret liste"
- region "Statuslinje": "Side 1 af 1", "311 ord", status, button "Ikke vist: …", button "Stavekontrol: …"
```

Chromium keeps the headings, lists and tables inside a `role="textbox"`
contenteditable (the ARIA spec says a textbox's children are presentational;
Chromium does not prune them, and nothing here depends on other engines
doing so, since Firefox and Safari use the textarea path). On the textarea
path (Safari, Firefox, `?input=textarea`) the tree is the same with
`document "Dokumentets tekst"` for the reading copy and a
`textbox "Dokumenttekst ved markøren"` holding the caret's paragraph.

## What was fixed

axe found **nothing** to fix in the start screen or the menus as the app stood:
the design tokens, labels and roles were already clean. The work was in what
axe cannot see:

- **Document**: list items are wrapped in `role="list"` / `role="listitem"`
  (`flow.ts`, `reconcile()`; the wrapper has no box, so geometry is
  untouched; headings with numbering labels stay headings); bullet labels are
  hidden from assistive technology (the item role already says it), number and
  letter labels are read before the text; the editing host got
  `role="textbox"`, `aria-multiline`, a name; in the textarea path the reading
  copy is a named `document`.
- **One live region** (`#announce` in the status row; `src/a11y.ts`). Before,
  both `#st-note` and the saved-state `#state` were `role="status"`, so
  "Ikke gemt" was announced after edits, and notes were announced where they
  sat. Now neither is live; `note()` (refusals, the PDF hint, proofing) says its
  text through `announce()` too. The region is emptied first so the same
  message twice is read twice, and is emptied again after 10 s.
- **Announcements** (`editing.ts`, `main.ts`): formatting from shortcuts and
  buttons, headings and styles, lists, alignment, undo and redo, saving, the
  autosave (at most once every 20 s; a failure always), the page under the
  caret (only when it changes), "Stavefejl" when the caret enters a flagged
  word (not within 1.5 s of an edit, at most once every 1.5 s). Ordinary
  typing says nothing.
- **Undo names.** The core's undo steps have no names, so `Editing` keeps its
  own list of names (typing and deleting run together within the core's 1 s
  burst window). If the two ever disagree the announcement is still true in
  kind ("Fortrudt: fed") but may name the neighbouring step; when the list is
  empty (a restored document) it says "Fortrudt: ændring".
- **Ctrl+Alt+1 to 6** set a heading level (by key code, as Alt changes the
  character on a Mac), so "Overskrift 2" can be done from the keyboard.
- **Regions and F6** (`a11y.ts`): `data-region` on the header and tray and
  the pill (toolbar), the outline, the document and the status row; F6 /
  Ctrl+F6 forward, Shift+F6 back; open menus are closed on the way. The
  status row is a named `region` ("Statuslinje") that can take focus when it has
  no button. A skip link "Gå til dokumentet" is the first Tab stop.
- **Shortcuts dialog** "Tastaturgenveje" (Filer menu, or the palette's
  Ctrl/Cmd+., also Ctrl/Cmd+/ or Ctrl/Cmd+Shift+P): a modal `<dialog>`, Tab kept inside,
  Escape closes, focus returns to the document (or to where it was).
- **Focus** is visible everywhere: a global `:focus-visible` ring, 2 px in
  the accent colour (`#1f4f7a`, 7.4 to 8.5:1 on the light surfaces), white on
  the dark pill (10:1), and an inset ring in the menus, which used to mark the
  focused item only by a tint (1.2:1 against the menu).
- **Contrast**: `--num` (outline numbers) was `#6a7380`, 4.1:1 on the grey
  ground and 3.8:1 on the hover tint; now `#545e6b` (4.6 to 6.2:1 on every
  chrome surface). All chrome text pairs were computed from the tokens: body
  text 6.2 to 17:1, the muted text 5.0 to 7.2:1, the warning ink 5.4 to 7.8:1,
  the pill's white and light-grey text and icons 5.5 to 10.5:1 on its dark
  grey. The orange "dot" next to "Ikke gemt" and "Ikke vist" (3.2 to 4.2:1)
  is a redundant marker next to text, not the only carrier of the state, so
  the 3:1 rule for graphical objects is met only where it applies and the
  state does not depend on it. Disabled controls are exempt.
- **Motion**: the only animation is the caret blink, off under
  `prefers-reduced-motion`; there are no transitions and no smooth scrolling.
- **Zoom**: the status row no longer shrinks when it wraps to a second row
  (it was cut off at 200 %).

## Decisions and known limits (not silenced, written down)

- **No `aria-level` on list items.** `ParaInfo.indent` is a length in points
  (38.7 for a first level), not a level, and nesting is not marked up; a
  nested list is read as a flat list whose numbers show the level ("1.1").
  Real nesting needs the engine to give the level.
- **The pill and the tray are two `role="toolbar"`s**, and the header's buttons
  are outside both. They are one F6 region ("toolbar"); Tab order is DOM order.
  Arrow-key navigation inside a toolbar (a roving tabindex) is not done: each
  button is a Tab stop. It is allowed (WCAG does not ask for roving focus)
  but a toolbar of 12 stops is more Tab presses than needed; F6 shortens the
  trip.
- **The app title is an `<h1>`** next to the document's own `h1` headings:
  two h1s on the page. Acceptable, but a screen reader's heading list starts
  with the file name.
- **The spelling squiggles are not in the accessibility tree** (the overlay is
  `aria-hidden`). A screen-reader user is told "Stavefejl" and opens the
  suggestions with Alt+F7 (or Shift+F10, the menu key; Ctrl+. is the command palette's key).
- **Page furniture** (headers, footers, page numbers) lives in the paper
  layer, which is `aria-hidden`: not read.
- **Locked paragraphs** (parts the editor can't change yet) are read as
  ordinary text; nothing says they are read-only.
- **The textarea path reads the paragraph at the caret**, replaced on every
  caret move between paragraphs. Whether VoiceOver and NVDA read the new
  paragraph when it is replaced under the caret is exactly what the manual
  test has to find out.

## Manual screen-reader test (the open risk)

Do this on a real machine, once per row, with the municipal letter
(`?doc=samples/danish-municipal-letter.odt`; open it from the start screen's
samples) and the lists sample. Write down for each step what was heard; a
step that says nothing, says the wrong thing, or says it twice is a finding.

| Screen reader | Browser | Input path |
|---|---|---|
| VoiceOver (macOS) | Safari | hidden textarea |
| VoiceOver (macOS) | Chrome | EditContext |
| NVDA (Windows) | Chrome | EditContext |
| NVDA (Windows) | Firefox | hidden textarea |
| NVDA (Windows) | Edge | EditContext (same engine as Chrome; a quick pass) |

Extra for the textarea path on Chrome: open the letter with `?input=textarea`
too.

Setup: VoiceOver on (Cmd+F5); in Safari open Settings, Advanced, tick
"Press Tab to highlight each item on a webpage" (or use Option+Tab). NVDA
default settings; browse mode on for the first part.

1. **Start screen.** Tab from the address bar. *Hear*: "Gå til dokumentet,
   link"; then "Åbn…" and the other buttons by name; "Åbn et dokument",
   heading level 2. Open the letter with Enter on its link under "Eller prøv et
   eksempel". *Expect*: focus lands in the document; "Dokumenttekst, redigeringsfelt,
   flere linjer" (VoiceOver: "text area" / NVDA: "edit, multi line"), then the
   first paragraph's text (in the textarea path the textbox name is
   "Dokumenttekst ved markøren" and the text read is the paragraph).
2. **Landmarks.** VoiceOver rotor (VO+U) or NVDA's landmark key (D). *Hear*:
   banner, toolbar "Redigering og visning", navigation "Indhold", main
   "Dokument", toolbar "Typografi og tekst", region "Statuslinje".
3. **Headings.** In browse mode press H (NVDA) / use the rotor, headings.
   *Hear*: "Afgørelse om byggetilladelse, heading level 1", "Klagevejledning,
   heading level 2". The file name in the top bar is a level 1 too.
4. **Lists and tables.** Press L (NVDA) / the rotor, lists. *Hear*: "list with 3
   items" and "1. Du kan klage til Planklagenævnet." Press T for tables: a table
   with two columns, cells read with their text. Images (lists/figures sample):
   the alt text, "Kort over matriklen".
5. **Reading while editing.** Click into the Klagevejledning section (or move
   there with the outline: Tab to "Indhold", Enter on a heading). Use the
   Up and Down arrows. *Hear*: each line read as the caret reaches it; on the
   textarea path, the whole paragraph's line as the textarea's value changes.
   Left and Right arrows: a character at a time; Ctrl+Left/Right (Option+Left/Right
   on a Mac): a word at a time. *Check*: the character heard is the one the
   visible caret is before; nothing is read twice; at a paragraph boundary the
   next paragraph's first line is read.
6. **Typing.** Type a few words. *Hear*: each character echoed (if the screen
   reader's typing echo is on), and **nothing else** (no "Gemt", no "Ikke
   gemt", no page numbers). Type a misspelled word ("kommunne") and a
   space; then move the caret back into the word with the Left arrow. *Hear*:
   "Stavefejl". Press Ctrl+. : the menu opens, "Stavekontrol, menu", then the
   suggestions ("kommune", "kommunen", …); Enter chooses one; focus returns to
   the text and the corrected word is read.
7. **Formatting.** Ctrl+B (Cmd+B). *Hear*: "Fed til" (not before the
   character you type, but after the key). Ctrl+B again: "Fed fra". Ctrl+Alt+2
   on a paragraph: "Overskrift 2". The Punktliste button (reach it by Tab, or F6
   to "toolbar" and Tab): "Punktliste" and the toggle button "Punktliste, pressed".
   Ctrl+Z: "Fortrudt: …" (a name; typing is "skrivning"). Ctrl+Y: "Gentaget: …".
8. **Saving.** Ctrl+S. *Hear*: "Gemt" (with the file-save dialog in Chrome the
   browser says its own words) or "Gemt som download". After a few seconds of
   editing and a pause: "Gemt i browseren", no more often than every 20 s.
9. **Pages.** In a document of more than one page (landscape sample) press
   Ctrl+End. *Hear*: "Side 3 af 3". Ctrl+Home: "Side 1 af 3". Moving line by
   line across a page break: the page is announced once at the break.
10. **Regions.** F6 (Ctrl+F6 where the browser keeps F6 for the address bar)
    moves, in order: status row, toolbar, outline, document, and Shift+F6 goes
    back. *Hear*: each region named as focus lands in it.
11. **Menus.** Activate Filer with Enter. *Hear*: "Filer, menu button,
    expanded", then "Åbn…, menu item" and so on; arrows move, Escape closes and
    "Filer" is focused again. "Tastaturgenveje" opens the dialog: "Tastaturgenveje,
    dialog"; Tab stays inside it; Escape returns to the document.
12. **Table.** Ctrl+Home to the address table of the letter, Tab in it. *Hear*:
    the next cell's text, with the row and column if the screen reader announces
    them (VoiceOver and NVDA do in focus mode only if the table is in the
    reading order; note which).

What would make the owned view unacceptable, per Spike 2: a screen reader that
cannot read the caret's line in the EditContext path (silence on arrow keys),
that reads every paragraph of the page when the caret moves, or that reads
text in a different order from the one on screen. In either case the fallback
is already in the app (`?input=textarea`), and then only the reading copy's
role needs another look.

## What is left

- The manual test above, on the five rows. This is the decision input for
  keeping the owned view (view B) beyond "provisional".
- Nested list levels as `aria-level` once the engine reports a level.
- Arrow-key navigation inside the toolbars (a roving tabindex), if the manual
  test says the Tab stops are too many.
- Footnotes and other later content (the footnote work is on another branch)
  need their own pass: a note reference as a link, the note text as a region.
