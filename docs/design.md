# Design decisions for the app's chrome

The UI design board is the source of truth for the app's chrome: the "Editor —
page view" board (`project/Main.dc.html` in the design canvas). It defines:

- IBM Plex Sans chrome on `#ECEEF1`;
- a tonal tray toolbar on `#F7F8FA`;
- the outline pane ("Indhold");
- white pages and a status footer;
- the floating dark typography pill (`#1E2A36`);
- Danish UI text.

Decisions that a design checker or a reviewer might question are written down
here, with the reason, rather than silenced quietly.

## The chrome's type scale is flat on purpose (2026-11-19)

The chrome uses 14, 13, 12 and 11 px, copied from the design board. skriv is a
dense tool around a document, not a content page. The document carries the
real typographic hierarchy, and the chrome should stay quiet beside it. A
larger display size in the chrome would compete with the page.

The design checker (impeccable) flags this as `flat-type-hierarchy` on
`packages/app/index.html`. It is ignored for that rule and that file only, in
`.impeccable/config.json`, with this reason. Every other rule still applies to
that file. If the warning keeps appearing despite the ignore, the checker is
not reading its own ignore list: fix that in the checker's configuration, not
by changing the type scale.

Change the scale only if the design board changes.
