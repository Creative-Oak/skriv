# Design decisions for the app's chrome

The source of truth for skriv's chrome is Birk's design, "Daylight": the
tokens in `packages/tokens/src/tokens.css` and the components in
`packages/ui/src` (`@birk/ui`) of the Birk repository, with
`docs/design-daylight.md` there for what is built and what is not. skriv runs
inside Birk and has to look like the rest of it. This replaces the earlier
"Editor — page view" design board (IBM Plex Sans on `#ECEEF1`, a tonal tray, a
dark `#1E2A36` pill), which is no longer the reference.

Daylight in one paragraph: birch-bark neutrals (every grey carries a trace of
yellow), ink as the primary action, one blue (Fjord) for links, focus and
selection and nothing else, radii 8 (control), 10 (card), 14 (overlay), two
shadows (raised, overlay), Instrument Sans for the interface. Module hues say
which app you are in and never fill a button or a background: skriv uses
`documents` for the small tile beside the title and nowhere else.

Decisions that a design checker or a reviewer might question are written down
here, with the reason, rather than silenced quietly.

## One theming layer: `--sk-*` (2026-12-04)

`packages/app/src/style.css` defines skriv's own custom properties, and the
chrome uses nothing else (no hard-coded colour outside the page and the
document's own colours). Each is Birk's token when the page defines it and
Daylight's value otherwise:

    --sk-surface: var(--birk-surface, var(--sk-d-surface));

- Embedded in a Birk page, skriv follows Birk's live tokens, light and dark
  switches included.
- Standalone, `--sk-d-*` hold the Daylight values, copied from `tokens.css`.
  Keep them in step when a Birk token changes (the file says so at the top).
- Themes, as in `tokens.css`: light by default; dark under
  `prefers-color-scheme: dark` unless `data-theme="light"`; explicitly with
  `data-theme="dark"` or `"light"` on `<html>` or on skriv's root (`.app`).
  A JS-made dialog (the personal dictionary) is appended to `<body>`, so a
  theme set on an element below `<body>` does not reach it: set the theme on
  `<html>`, or append the dialog to the root.
- Shape, type, motion and the control height (`--sk-control`, 32, or 28 under
  Birk's compact density) map to `--birk-radius-*`, `--birk-font-*`,
  `--birk-duration-*` and `--birk-control-height` the same way.

## The page is paper in both themes

The document's page stays white with black text, light or dark: it stands for
print, and the file's own colours are what is drawn. Only the chrome changes.
The things drawn on the page (selection, caret, picture frame, find matches,
spelling and grammar lines) have fixed colours (`--sk-page-*`, Fjord's light
value for the blue ones), so they read on white in the dark theme too.

## Co-editing: people's colours (2026-12-04)

A remote caret, its name flag and its selection are in the person's Birk
avatar tone (`--birk-avatar-N-*`), chosen from the name with Birk's own hash
(`tone.ts`, as `toneIndex` in `@birk/ui`: seven tones, the eighth is the muted
grey). They are drawn on the white page, so the values are fixed (the light
theme's `--birk-avatar-N-fg` and `-bg`, as `--collab-N` and `--collab-N-text`
in `collab.css`) and not the live tokens, which are pale in the dark theme.
The sync service's colour index is a room's own numbering (twelve, lowest
free) and says nothing of the name, so it is not what picks the tone. The
version panel and the status row's co-editing state use `.keys`, `.keys-note`,
the buttons and `--sk-*` like the other dialogs and the status row.

## What is matched to what

| skriv | Birk |
|---|---|
| title bar on paper, document tile | `editor-header.tsx`: `bg-paper`, `HueTile` (documents tint and ink) |
| Åbn… / Gem, Annullér / OK, find buttons | `Button` secondary and primary (ink fill, `ink-inverse` text), 32 px, radius 8 |
| toolbar band, text menus, icon buttons, pressed toggle | the Sheets editor's toolbar; `IconButton` (pressed: `accent-tint` / `accent-ink`) |
| Filer, Formatér, Tabel, Indsæt, style menu, spelling menu | `Menu`, `MenuItem`, `MenuLabel`, `ContextMenu`, `MenuSeparator` (card radius, hairline, overlay shadow, sunken hover) |
| Afsnit, Sideopsætning, Tastaturgenveje, Personlig ordbog | `Dialog` (overlay radius, display-face title, the 32 px X `IconButton` in the header, scrim, footer with the default action last) |
| fields, selects, checkboxes | `field.tsx` (`Input`, `Select`, `Checkbox`: line-strong border, Fjord border on focus) |
| "Indhold" outline | Google Docs' document outline, not `AppSidebar`: bare text on the canvas, see below |
| find bar | a `surface` card with `Input`, `IconButton`, `Checkbox` and `Button` parts, floating (overlay shadow), see "Floating chrome" |
| typography pill | the inverted surface (`inverse-*`: toasts, tooltips) |
| status row, "Ikke vist" panel | footer strip; `Popover` |
| start screen, "Fortsæt", errors | empty-state card; accent and danger tints |

Icons keep their own paths but take Birk's drawing rules: a 24 grid, a 1.75
stroke, round caps and joins, outline only (one CSS rule sets the stroke width
over what the markup and `main.ts` spell out).

## Type

Birk's whole font set, self-hosted (SIL OFL 1.1, `packages/app/src/fonts/`,
licences in `docs/licences.md`, the OFL texts in `fonts/OFL.txt`), the same families `apps/web/app/layout.tsx`
loads, Latin and Latin Extended only (Danish æøå and the rest of Western and
Central Europe):

| Token | Family | Files | Used for |
|---|---|---|---|
| `--sk-font` | Instrument Sans, variable 400 to 700, upright and italic | 4 | the interface |
| `--sk-font-display` | Familjen Grotesk, variable 400 to 700 | 2 | dialog titles, the start screen's title, the title bar |
| `--sk-font-serif` | Source Serif 4, variable 200 to 900, upright and italic | 4 | nothing in the chrome yet; the token is there so a serif surface matches Birk |
| `--sk-font-mono` | IBM Plex Mono 400 and 500 | 4 | keys (`kbd`), the shortcut slot |

Each is a `@font-face` in `style.css` with `font-display: swap` and a
`unicode-range` per file, so a face downloads only when text on the page uses
it: an ASCII-only screen never fetches a `latin-ext` file, and the serif and
the italic cost nothing until something asks for them. The files are vendored
from the `@fontsource` and `@fontsource-variable` npm packages (not
dependencies, so no install step and no version drift in the build); variable
fonts keep the weights in one file per subset.

The families are named in the `--sk-d-font-*` defaults, and `--sk-font-*` is
`var(--birk-font-*, var(--sk-d-font-*))`: embedded in Birk the page's own
tokens (and the fonts Next.js serves) win, standalone the shipped files do. The
document is still drawn in the fonts the engine lays out with.

## Focus

Focus is a 2 px solid Fjord outline, with a soft halo in `--sk-focus-ring`
(Birk's focus colour) where the control is not clipped. Birk's own ring is the
halo alone; skriv keeps the solid line because the keyboard test
(`a11y.spec.ts`) asks for an outline of at least 2 px, and a 28 % halo alone
is under 3:1 on white. Items in a menu take the ring inside their edge.

## Dialog close buttons

Birk's `Dialog` has an X in the header and no "Luk" button; skriv's dialogs
follow it. The button is 32 px, radius 8, `ink-2` on transparent and `sunken`
on hover, with lucide `x` at 16 px and the shared 1.75 stroke, pulled into the
corner (`-4px -8px 0 0`) so the glyph lines up with the content edge. It has
`aria-label="Luk"` and a "Luk (Esc)" tooltip. Escape still closes every
dialog (the browser's `cancel`). Afsnit and Sideopsætning have the X as well
as Annullér and OK, as Birk's Dialog has the X beside its footer actions; the
X cancels, like Annullér.

## The outline ("Indhold") (2026-12-04)

Redone like Google Docs' outline, because a sidebar that takes 240 px from the
page makes the page jump every time it is toggled.

- No background, border or card: heading text sits on the grey canvas, with a
  hairline rail at the left. It is out of the layout (absolute, inside
  `.viewport`, which wraps the scroller), at the top left of the editor
  viewport below the toolbar, so it stays put while the document scrolls and
  opening or closing it never moves or resizes the page. "Tilpas bredden"
  does not count it.
- Indentation follows the heading level (14 px a level, to level 6).
- The current heading (the last one above the reading line) is `ink`,
  medium weight, with a 2 px Fjord marker on the rail; the others are `ink-2`
  and turn `ink` on hover. No filled tint.
- Narrow windows and big zooms: when the page leaves less than the outline's
  width plus 24 px free at its left (measured in `placeOutline()` on layout,
  zoom, scroll and toggle), the outline would sit on the page's text. It then
  gets a card (surface, hairline, overlay shadow) and floats over the page's
  left edge. The page is never shifted: the user closes it with "Indhold" when
  it is in the way. Below 760 px it is not shown at all, as before.

## The chrome's type scale is flat on purpose (2026-11-19, reviewed 2026-12-04)

The chrome uses Birk's interface sizes: 14 (body), 13 (control), 12 (meta),
11 (keys), with the dialog title at 20 and the start screen's at 24. skriv is
a dense tool around a document, not a content page. The document carries the
real typographic hierarchy, and the chrome should stay quiet beside it. A
larger display size in the toolbar or menus would compete with the page.

The design checker (impeccable) flags this as `flat-type-hierarchy` on
`packages/app/index.html`. It is ignored for that rule and that file only, in
`.impeccable/config.json`, with this reason. Every other rule still applies to
that file. If the warning keeps appearing despite the ignore, the checker is
not reading its own ignore list: fix that in the checker's configuration, not
by changing the type scale.

Change the scale only if Birk's interface scale changes.

## Tooltips and shortcut labels

The icon buttons of the toolbar, the typography pill and the find bar have a
styled tooltip (`tooltip.ts`) in place of the browser's `title`: the inverse
surface of the pill (`--sk-inverse-surface`, a hairline `--sk-inverse-line`,
the overlay shadow), the name, and the shortcut in `--sk-font-mono`. It shows
after 500 ms of hovering with a mouse or pen, or at once when a key moves the
focus to the button (`:focus-visible`); Escape, a press, a scroll or the pointer
leaving take it away, and Escape keeps it away until the focus has left. It sits
under the button (over it where the window ends) and never takes the pointer, so
it cannot cover what it names. It is `aria-hidden`: the button keeps its
`aria-label` as its name and gets its shortcut as `aria-keyshortcuts`, so
nothing is read twice. A button asks for one in the markup with `data-tip`
and `data-tip-key` (a shortcut of `shortcuts.ts`) or `data-tip-keys`
(`"shift+enter shift+f3"`); never with `title`.

One formatter writes every shortcut (`formatKeys` in `shortcuts.ts`): menus, the
palette, tooltips and the "Tastaturgenveje" dialog (`data-shortcut` and
`data-keys` cells, filled at start). A Mac gets symbols without plus ("⌘B",
"⌘⇧8", "⌘⌥1"), other systems "Ctrl+B", "Ctrl+Shift+8", "Ctrl+Alt+1". Do not
write a shortcut by hand in the markup or in a label.

## Floating chrome: the pill, the find bar (2026-12-06)

Nothing that floats over the page may move it, and nothing may hide the
work.

- **Typography pill.** The scroller has 96 px of bottom padding (the pill is
  44 px high and 18 px up), so the last line can be scrolled above it. The
  caret is kept clear of it as well: `Editing.reveal` asks the host
  (`obscured`) for the pill's top and scrolls when the caret line would sit
  under it, with the same extra quarter of the view it always added. The pill
  is the only element that takes the pointer: it has no wrapper, so a click
  beside it reaches the page.
- **Find bar.** A card (surface, hairline, overlay shadow) at the top right of
  the editor viewport, absolute like the outline, so opening, closing or
  showing the replace row never moves the page. The current match is scrolled
  out from under it by the same `reveal` (only where the bar and the match
  share columns: text left of the bar is clear). Next to the outline it is
  narrowed to the room left (`:has(.outline:not([hidden]))`); below 760 px,
  where the outline is gone, it takes the width. Known limit: at the very top
  of the document there is nothing to scroll, so with the replace row open the
  first lines can lie under the bar; closing the row or the bar shows them.

## One story about saving (2026-12-06)

The title bar's "Gemt" / "Ikke gemt" is about the file (`state` has the
tooltip "Ikke gemt i filen. Dine ændringer gemmes i browseren ..."). The
status row's note is about the browser's copy and no longer says "gemt": it
reads "Kopi i browseren" (and "Ingen kopi i browseren" when that fails), with
the tooltip "Ændringerne er gemt i browseren, ikke i filen". Merging them in
one indicator with a popover was the other option; it would hide the one
fact a person needs when the title bar says "Ikke gemt" (that nothing is
lost), behind a click. A calm second line, with a word that is not the title
bar's, says it without contradicting. See docs/phase1/m5-local-first.md.

## "Skrivebeskyttet" is a switch (2026-12-06)

The toolbar's `#mode` was a pill that looked like a button and did nothing.
The app already had a read-only state (`applyReadOnly`, set by an embed's
`readOnly` and by the sync service), so it is now a toggle button
(`aria-pressed`, the stable name "Skrivebeskyttet", the pressed style of the
other toggles) that sets the person's own `viewOnly`. The effective state is
`locked || viewOnly`: a lock from the host or the sync is not the person's to
lift, so then the button is `aria-disabled` (not `disabled`, which would show
no tip: the tip says "Skrivebeskyttet af værten" and `data-tip-locked` lets
it show) and shows pressed. The switch follows through: the find bar's
replace toggle and row go with it and come back when it is lifted
(`Find.syncReadOnly`), edits made before a quick on and off are autosaved to
an embed's host once it is off again, and half-typed picture text or size is
saved by the person's switch (a host's lock may discard it). The name does not
change with the state (a toggle whose label flips reads as two things); the
status row's "Skrivebeskyttet" and the tooltip ("Skift til redigering" /
"Skift til skrivebeskyttet visning") say the rest.

## Defaults and the start screen (2026-12-06)

- **Nothing open, nothing to press.** Until a document opens (`data-start` on
  the root, standalone only) the tray shows Filer and the palette button and
  nothing else: undo, zoom, Indhold, Vis ankre, Formatér, Tabel, Indsæt, the
  mode switch and the pill all need a document, and a row of dead controls
  reads as broken. Hidden by CSS, not removed, so the ids and the commands
  stay as they are; axe and the tests see them hidden.
- **"Vis ankre"** is off by default and the button is there only while the
  document has anchors to show (the chips the view draws: pictures and
  text boxes that float). A document read from a file only has them once a
  picture or box has been given a float in skriv (the layout makes a chip for
  a float rule, not for a file's own wrapped picture), so most documents do
  not show the button. The choice is kept in the browser (`skriv.anchors`).
- **"Indhold"** keeps the person's choice (`skriv.outline`). Until they have
  made one it opens for a document with at least two headings, and only where
  the page leaves room (`placeOutline` says it would not be `over` the page);
  otherwise it is shut, and the button is still there. A choice is not
  overridden by the window's width.
- **"Nyt dokument"** is the start screen's primary (ink) action; "Åbn fil…" is
  the secondary one (`chip`). It opens `public/blank.odt`: no core call makes
  an empty document, and a bundled file is the whole of it (A4, 2.5 cm margins,
  Liberation Sans 11 pt, Danish, one empty "Brødtekst" paragraph; made with
  zipfile, checked by opening it in the core and in LibreOffice). It is
  `Nyt dokument.odt`, unnamed until saved, so Gem downloads it (or asks where,
  where the browser can). It is in Filer (first) and the palette. No shortcut:
  Ctrl/Cmd+N is the browser's own (a new window) and a page cannot take it.
  Hidden in an embed, whose document comes from the host.
- **The card stays in the window.** It is a column with the samples' list as
  the part that gives (it scrolls inside the card, a few rows always kept);
  the page itself never scrolls on the start screen. Sample names are
  capitalised ("Danish municipal letter").

## The style menu (2026-12-06)

Order: the body style (Brødtekst, or the document's own body style), Overskrift
1, 2 and 3, always; then, under "Flere typografier" (a `group` with that label),
the document's other styles. A document without Overskrift 3 still offers it:
choosing a standard style the file lacks (`Heading_20_1` to `6`, `Text_20_body`)
makes it in the core (`stdstyles.rs`, as LibreOffice's template has it, put in
the store like the caption style so everyone has it), so the menu, the palette,
Ctrl+Alt+1 to 3 and `%h3` all work in every document. Left out because they are
the document's machinery: Sidehoved, Sidefod, Sidehoved og sidefod, Indeks,
Fodnote, Slutnote, the abstract Overskrift, the contents styles, Tabelindhold
and Rammeindhold (the paragraph's own style is always shown, so a checked item
is never missing). Each row is drawn after its style, in the interface font:
headings 18 / 16 / 14.5 px bold, Titel and Undertitel a little larger, Citater
italic, Billedtekst small; only weight, size and italics, never colour, and
bounded so the menu stays 280 px wide.

## Narrow windows (2026-12-06)

The chrome is one row per band at any width, down to 320 px. Nothing wraps and
nothing scrolls sideways. All of it is measured on the editor's root, not the
window (`data-phone`, set in `editor.ts` at 600 px or less; the toolbar with a
`ResizeObserver` on the row), because the editor runs in any column of Birk.

- **Toolbar.** `nowrap`. Each control says in `data-ov` how long it stays; when
  the row is too wide the lowest numbers go first, into "Mere" (⋯, at the right
  end): the mode switch (1), Vis ankre (2), the zoom group (3), Indhold (4),
  Tabel (5), Indsæt (6), Formatér (7). Filer, undo, redo and the palette button
  never go. `overflow.ts` measures from the full row each time (so what fits
  does not depend on the way there) and again when a control appears or goes
  (Vis ankre, the start screen) and when the fonts arrive. A control that moved
  is `display: none` (`data-overflowed`): out of the row, the tab order and the
  accessibility tree. Its item in "Mere" is built when the menu opens, from the
  control that is still there: the same name, `menuitemcheckbox` with
  `aria-checked` for a toggle (Indhold, Vis ankre, Skrivebeskyttet), a plain
  `menuitem` for zoom (the zoom is shown as its hint, "47 %"), and choosing it
  clicks the real control, so there is one behaviour, not two. Tabel, Indsæt and
  Formatér cannot open their own menu from a control with no place on screen,
  so their items (with a ›) open the palette in that menu's group, as each
  menu's "Flere kommandoer…" does. "Mere" is a menu as the others: arrows, Home,
  End, Escape (back to its button), Tab; opening one menu closes the others.
  While it is open its items follow their controls (checked, disabled, name);
  a control that moves into it takes the focus with it (to "Mere"), and an open
  menu of that control closes.
- **Title bar.** The title gives way (ellipsis); Gem stays on the row. At a
  phone's width Åbn… is an icon (its name stays, for a screen reader and as a
  tip) and the save state is its dot or tick, the words kept for assistive
  technology.
- **Status row.** One line. Page and word count stay; the notes and the browser
  copy give way with an ellipsis. On a phone the language, the spelling switch
  and the format name are left out (the spelling switch is in the palette).
- **Phone (600 px or less).** The typography pill docks to the bottom edge, full
  width, with the top corners rounded, directly over the status row; the scroller's
  bottom padding is the pill's real height plus 16 px (`--sk-pill-clear`,
  observed), and `Editing.reveal` already asks for the pill's top, so the caret
  stays clear of it. The page is "Tilpas bredden", with no lower limit: an A4 page
  is about 47 % at 390 px, 38 % at 320, as Google Docs' mobile web does; text
  is read by zooming in ("Mere" has Zoom ind and Tilpas til bredden), and the
  browser's pinch zoom is not blocked. The page asks for `viewport-fit=cover`;
  the standalone app keeps clear of a notch and the home bar with
  `env(safe-area-inset-*)` on the app and the status row. The outline is not
  shown below 760 px, as before.
- **Dialogs and menus** were found to fit at 390 px (the Afsnit, Sideopsætning,
  Tastaturgenveje and palette dialogs, the find bar, the `%` menu, the style
  menu, Filer): `e2e/narrow.spec.ts` keeps them inside the window.
