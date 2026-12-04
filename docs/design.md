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
| Afsnit, Sideopsætning, Tastaturgenveje, Personlig ordbog | `Dialog` (overlay radius, display-face title, scrim, footer with the default action last) |
| fields, selects, checkboxes | `field.tsx` (`Input`, `Select`, `Checkbox`: line-strong border, Fjord border on focus) |
| "Indhold" pane | `AppSidebar` (a strip on `surface`, selected row in Fjord tint) |
| find bar | a `surface` card with `Input`, `IconButton`, `Checkbox` and `Button` parts |
| typography pill | the inverted surface (`inverse-*`: toasts, tooltips) |
| status row, "Ikke vist" panel | footer strip; `Popover` |
| start screen, "Fortsæt", errors | empty-state card; accent and danger tints |

Icons keep their own paths but take Birk's drawing rules: a 24 grid, a 1.75
stroke, round caps and joins, outline only (one CSS rule sets the stroke width
over what the markup and `main.ts` spell out).

## Type

Instrument Sans (SIL OFL 1.1), the same two self-hosted subsets Birk serves
(`packages/app/src/fonts/`, licence in `docs/licences.md`). Dialog and start
screen titles use `--birk-font-display` (Familjen Grotesk) when the page
provides it and fall back to Instrument Sans otherwise: skriv does not ship
Familjen Grotesk. Keys (`kbd`) use `--birk-font-mono` with a system monospace
fallback. The document is still drawn in the fonts the engine lays out with.

## Focus

Focus is a 2 px solid Fjord outline, with a soft halo in `--sk-focus-ring`
(Birk's focus colour) where the control is not clipped. Birk's own ring is the
halo alone; skriv keeps the solid line because the keyboard test
(`a11y.spec.ts`) asks for an outline of at least 2 px, and a 28 % halo alone
is under 3:1 on white. Items in a menu take the ring inside their edge.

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

## Not built yet

- Styled tooltips: the toolbar's tooltips are the browser's `title`.
- Familjen Grotesk and IBM Plex Mono are not shipped.
