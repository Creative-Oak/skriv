# Milestone 12: the command palette and inline `%` commands

**Status: works (2026-12-04), see "Not verified" below.** One registry holds
every action; the menus, the toolbar, the palette (Ctrl/Cmd+/) and the `%` menu
in the text all draw from it and call it.

## What a person sees

| | |
|---|---|
| **The palette** | Ctrl/Cmd+. (Ctrl+. is not kept by Chrome, Edge, Firefox or Safari, from knowledge and not checked in each; the key is matched on `key === '.'` or the Period key's place unless that key types a letter or digit, as on Dvorak), on every layout; Ctrl/Cmd+/ (where "/" is typed without Shift: US, UK) and Ctrl/Cmd+Shift+P (matched on the P key's place; Firefox and Edge keep it for a private window) do the same where the browser passes them on; or the toolbar button "Kommandoer" (its tooltip and "Flere kommandoer…" show Ctrl+.; the keys dialog lists all three). On a Danish keyboard "/" is Shift+7 and Ctrl/Cmd+Shift+7 is the numbered list, so Ctrl+/ does not open the palette there. Ctrl+. used to open the spelling suggestions; those keep Alt+F7, Shift+F10 and the menu key. A card near the top, a search field, results in groups (Filer, Redigér, Vis, Formatér, Tabel, Indsæt), the commands used last under "Seneste" when the field is empty. Fuzzy over the Danish and English names and the synonyms ("bold" finds Fed, "brodtekst" finds Brødtekst, "maaned" finds måned). The shortcut is on the right, muted. A command that cannot run now is grey with the reason under it ("Dokumentet er skrivebeskyttet", "Markøren står ikke i en tabel"); Enter on it says why and does nothing. Escape closes it and the caret is back in the text. Ctrl+K is not taken: it is the link. |
| **Commands with a parameter** | Enter on the command asks for the value in the same field: a list (sizes, colours, fonts, languages, styles) or a typed one (Skriftstørrelse takes "14" too; Zoom a percentage; Indsæt tabel "3x4"). Backspace in the empty field goes one step back. Everything is done from the keyboard. |
| **The menus** | Only the everyday commands: Filer (Åbn, Gem, Gem som Word-dokument, Udskriv…, Tastaturgenveje), Formatér (Fed, Kursiv, Understreget, Gennemstreget; Justering; Afsnit…; Sideopsætning…), Tabel (as before), Indsæt (Billede, Link, Tabel, Fodnote, Sideskift, Indholdsfortegnelse, Dato og klokkeslæt…, Specialtegn…). Each ends in "Flere kommandoer… Ctrl+.", which opens the palette in that menu's group. |
| **`%` in the text** | `%` directly after a space (or at the start of a paragraph) and then a letter opens a small menu at the caret that filters as you type: `%dato`, `%h1`, `%fig{figur}`. Enter or Tab runs the highlighted command: the typed `%word` is taken out and the command runs, one undo step together. A space, punctuation or Escape closes it and leaves the text as typed, so "25 % af" and "50%" never trigger. `%%` types a `%`. Arguments are in braces, the syntax of the clipboard token `%fig{...}` (m11-frames). Not while composing (IME), not in a read-only document. |

## How it is built

- `commands.ts`: the registry (no DOM). A `CommandDef` has `id`, `da`, `en`,
  `synonyms`, `group`, an optional `percent` keyword, an optional `shortcut`
  (an id in `shortcuts.ts`, the one place keys are named), `param` (none, a
  `choice` list with an optional typed `custom` value, or `text`), `edits`,
  `needsDoc`, `enabled(ctx)` (true or the reason), `hidden(ctx)`, `label(ctx)`
  (a name that changes: "Tilbage til teksten"), `check` (a toggle: the menus
  tick it, the toolbar presses it) and `run(ctx, arg)`, which returns the
  core's `Outcome`, or null when nothing was edited. `edits` makes the command
  off in a read-only document and `needsDoc` off with no document, so a command
  only states its own conditions.
- `command-set.ts`: the commands of skriv, and `MENUS`, which names what each
  menu shows (`'save'`, a group with a heading, `{ command, label }`).
- To add a command (another module's), in one line, anywhere that is loaded
  before the editor is built:

  ```ts
  register({ id: 'crop', da: 'Beskær', en: 'Crop', group: 'insert', edits: true,
             run: (ctx) => edit(ctx, (ed) => ed.crop()) })
  ```

  It is then in the palette; put its id in `MENUS` to have it in a menu, give
  it `percent: 'beskær'` to have it after `%`. `register` returns the way to
  take it out again.
- `fuzzy.ts`: the matcher. A word matches if its letters are in the name in
  order; a prefix beats a word start beats scattered letters. æøå are compared
  three ways (as they are; o/a for ø/å; oe/aa for ø/å), so both "bro" and
  "broed" find "brød".
- `palette.ts`, `percent.ts`, `menus.ts`: the three views of the registry. The
  palette is a modal `<dialog>` with a combobox over a listbox
  (`aria-activedescendant`, the count said through a live region that exists
  only while it is open). The `%` menu puts the combobox role on the text field
  while it is open. `menus.ts` draws the menu buttons, with shortcut text that
  is `aria-hidden` and `aria-keyshortcuts` instead.
- One undo step for a `%` command: the core makes a group for the typed text and
  one for the command, so the editor keeps a count with each entry of its own
  history (`Editing.compound`) and undo and redo repeat it. Nothing in the core
  changed.
- The embed: the ids are scoped (`[id$="palette-q"]`), the palette and the `%`
  menu are inside the mount root, the Ctrl+/ listener is on the root and goes on
  destroy, and read-only is the registry's `edits` rule.

## Every command, and where it is

M = a menu, T = the toolbar, P = the palette (all of them are), % = the keyword.

| Group | Commands |
|---|---|
| Filer | Åbn… (M, not in the embed), Gem (M, ⌘S), Gem som Word-dokument (M), Gem som ODT, Versionshistorik… (M, with a sync service), Udskriv… (M, ⌘P), Gem som PDF…, Tastaturgenveje (M) |
| Redigér | Fortryd (T, ⌘Z), Gentag (T, ⌘Y), Markér alt, Søg… (⌘F), Søg og erstat… (⌘H) |
| Vis | Zoom ind, Zoom ud, Tilpas til bredden (T), Zoom…, Vis eller skjul indhold (T), Vis eller skjul ankre (T), Stavekontrol til eller fra (T) |
| Formatér | Fed (M, T, ⌘B), Kursiv (M, T, ⌘I), Understreget (M, T, ⌘U), Gennemstreget (M, T), Hævet skrift, Sænket skrift, Skrifttype, Skriftstørrelse, Farve, Baggrund, Justering venstre, centreret, højre, lige margener (M), Typografi (T, the style pill), Overskrift 1 til 3 (% h1 h2 h3, ⌘⌥1 to 3), Overskrift 4 til 6, Brødtekst (% brødtekst), Punktliste (T), Nummereret liste (T), Linjeafstand, Forøg og Formindsk indrykning, Tilføj afstand før og efter afsnit, Afsnit… (M), Sideopsætning… (M), Sprog, Personlig ordbog… |
| Tabel | Indsæt tabel (% tabel; also under Indsæt, as "Tabel"), Indsæt række over og under, Slet række, Indsæt kolonne til venstre og højre, Slet kolonne (M) |
| Indsæt | Billede… (M, % fig), Tekstboks (M, % tekstboks), Link… (M, % link, ⌘K), Fodnote (M, % fodnote), Slutnote, Gå til noten (a note: "Tilbage til teksten"), Sideskift (M, % sideskift, ⌘Enter), Sidetal, Antal sider, Indholdsfortegnelse (M, % toc), Opdater indholdsfortegnelse, Dato og klokkeslæt… (M), Indsæt dato (% dato), Indsæt klokkeslæt (% tid), Specialtegn… (M, % tegn), Alternativ tekst…, Billedstørrelse…, Billedplacering (also the picture bar), Beskær, Nulstil beskæring, Rotér 90° til venstre, Rotér 90° til højre, Rotation… (also the picture bar's menu; off with no picture selected, Beskær off while the picture is turned, Nulstil beskæring off until it is cropped), Billedtekst… (M, % billedtekst, picture menu), Henvisning… (M, % ref), Find brudte henvisninger (lists them) |

The picture bar's own menu and the toolbar buttons call the same editor
functions. The text box insert (Tekstboks, `%tekstboks`) is one `register` call
(`insert-textbox`, in the Indsæt entry of `MENUS`): without an argument it puts
a new box at the caret; with `%tekstboks{name}` it puts back a box of this
document (see m11-frames.md, "Text boxes you put in yourself").

## Moved out of the menus (palette only)

Filer: Gem som ODT, Gem som PDF…. Formatér: the font list, the size grid,
colours and highlight, raised and lowered, language and the personal
dictionary, line spacing, indents and space before and after, the styles
list (the style pill keeps it). Indsæt: Slutnote, Gå til noten, Sidetal, Antal
sider, Opdater indholdsfortegnelse, Alternativ tekst…, Billedstørrelse….

## Tests

- `fuzzy.test.ts`, `commands.test.ts`, `percent.test.ts` (vitest): the matcher
  (æøå, English synonyms), the registry (every menu entry exists, moved
  commands keep their group, read-only, selection and table conditions, the
  `%` keywords), the token before the caret (`tokenAt`), `%%`, the candidates.
- `packages/app/e2e/palette.spec.ts`: opening (Ctrl+., Ctrl+/, Ctrl+Shift+P, the
  button), a command without a parameter, font size 14 by keyboard, a disabled
  command with its reason, each menu's "Flere kommandoer…" and its moved
  items, `%dato`, `%h1`, "25 % af", `%%`, Escape, the arrow keys and
  `aria-activedescendant`, one undo step, `%ref`, axe in light and dark.
  `collab.spec.ts`: read-only in the palette. `fixtures.ts` has
  `app.command(query, arg?)` and `app.paletteHit(query)`.
- `packages/embed/e2e/embed.spec.ts`: the palette and `%` inside the root,
  read-only, the Filer list, destroy.

## Not verified

- A screen reader (VoiceOver, NVDA) with the palette and the `%` menu: axe
  passes and the roles follow the combobox pattern, but it has not been heard.
- IME composition (Japanese, Chinese) next to a `%`: the menu stays out while
  composing; not tried with a real IME.
- The existing key handlers (editing.ts, find.ts) still match their keys
  themselves; `shortcuts.ts` is the one place the keys are named and shown, and
  the palette and menus read it, but the handlers are not yet driven from it.
