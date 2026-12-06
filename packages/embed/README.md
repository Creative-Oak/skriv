# @skriv/embed

skriv as an ES module that a host page mounts into one of its own elements.
`pnpm --filter @skriv/embed build` writes `dist/` (it first builds what is missing: the core, Word and proofing wasm, the layout fonts and the dictionaries, see `scripts/deps.mjs`):

| File | What |
|---|---|
| `skriv.js` | the entry (ES module); `skriv.css` is the stylesheet it adds to `<head>` |
| `skriv_wasm_bg.wasm` | the core (open, edit, lay out and save ODT) |
| `proofing-worker.js`, `skriv_proofing_wasm_bg.wasm` | the spell checker, in a worker |
| `skriv_docx_wasm_bg.wasm`, `chunks/skriv_docx_wasm-*.js` | Word documents (DOCX to ODT and back), fetched only when a DOCX is opened or written |
| `chunks/collab-*.js` | loaded only when `collab` is given |
| `fonts/`, `dicts/` | Liberation fonts for layout and printing, the UI font, the dictionaries |

Every file is found from `options.assetBase` at run time (the worker too: from
another origin it is started through a same-origin `blob:` that imports it), so
the directory can be served from anywhere. `pnpm --filter @skriv/embed sizes`
prints what it weighs.

```ts
const { mount } = await import(/* @vite-ignore */ '/skriv/skriv.js')
const skriv = await mount(element, {
  file: { name, bytes, format: 'odt' },
  readOnly: false,
  locale: 'da',
  theme: 'light',
  assetBase: '/skriv/',
  save: async (bytes, format) => { /* upload; reject to show "Ikke gemt" */ },
})
```

The contract is `src/contract.ts`, Birk's `apps/web/src/docs/skriv.d.ts` plus
the extensions below. The element needs a height; skriv fills it.

## What mount does

- `file` is the document (`odt` or `docx`). A file that cannot be opened makes
  `mount` reject, and leaves the element as it was.
- Saving calls `save(bytes, format)` with the format of the file that was
  opened: on Ctrl/Cmd+S, about 3 s after the last edit when nothing else is
  happening, and on `handle.save()` (which resolves after `save` did, and does
  nothing when nothing changed). A rejection shows "Ikke gemt" and is retried
  after 10 s.
- `onStateChange({ dirty, saving, error })` is called when it changes (not at
  mount: a freshly opened file is clean).
- The Filer menu has no "Åbn…" and no save-to-disk. It keeps "Udskriv…" and
  "Hent som Word-dokument" (a download of a copy); "Hent som ODT" and "Gem som
  PDF…" are in the command palette.
- The command palette (Ctrl/Cmd+/ in the editor, or the toolbar button) and the
  inline `%` commands (`%dato`, `%h1`, `%fig{...}`) are part of the editor: the
  palette and the `%` menu are inside the mount root with scoped ids, their
  listeners go on `destroy()`, and in a read-only document the editing commands
  are off with the reason. See `docs/phase1/m12-commands.md`.
- `readOnly: true` allows moving the caret, selecting, copying, searching and
  printing, and nothing that changes the document: no typing, paste, cut, drop,
  formatting or document dialogs (their menu items are disabled), and "Skrivebeskyttet" is
  shown in the status bar.
- `theme` is `data-theme` on skriv's root. skriv does not look at the system's
  setting; the host does. Chrome colours are `--sk-*`, which fall back to the
  host's `--birk-*` tokens.
- `destroy()` takes everything away: the workers are terminated, the document
  is freed, every listener on `window` and `document` is removed, the element
  is emptied. Mount again afterwards if you like (two editors at once also work).
- Nothing of skriv's reaches the host: its CSS is scoped to its root at build
  time (no rules on `html`, `body`, `*`), ids are prefixed, and a CSS reset on
  the host (Tailwind's preflight) does not change how it looks
  (`reset.css`). The print container is a `<body>` child while printing only.

## Extensions

All optional.

- **`docId?: string`**. Unsaved edits are kept in IndexedDB under it and come
  back after a crash or a closed tab, if the file is still the one they were
  made from (compared by hash). Without it there is no recovery.
- **`prefsNamespace?: string`**. The person's remembered choices (view options,
  recent commands and characters, the date format) are kept in `localStorage`
  as `skriv.embed.<name>`, so two editors on one page share them. Give each its
  own `prefsNamespace` and they are kept as `skriv.embed.<prefsNamespace>.<name>`
  instead. Letters, digits, `_` and `-` (at most 64); any other character
  becomes `_`. Unset, the keys are as before.
- **`handle.setTheme('light' | 'dark')`**. Follow the host's theme while open.
- **`collab?: { connect(): Promise<{ url, readOnly }>, user: { id, name, color } }`**.
  Replaces the contract's `{ url, ticket, user }`: `connect` is called for every
  connection and reconnection, so a single-use ticket can be fetched each time.
  The collab code is a separate chunk, loaded and started with the editor's
  context when this is given (`app/src/collab-api.ts`).
  While connected the status bar shows the state ("Forbundet", "Forbinder igen…", offline), remote carets are drawn,
  and Filer gets "Versionshistorik…" if the service has versions. A `readOnly` connection can follow but not edit,
  whatever the host's own `readOnly` says; the host's own `readOnly: true` is never lifted by it.
- **`save`'s third argument `info?: { session?: string; version?: string }`**. `session` is the sync
  session's id, present only while this editor is really sharing in the room (connected, first sync
  done, compatible, allowed to write; not when refused as incompatible, disconnected before the first
  sync, or read-only), so every participant's saves make one version and a client that could not share
  never makes the host think the room was saved. `version` comes with it: the Loro version vector of
  the saved document, base64-encoded, so a host can tell exactly what a save covered.
- **`dictionary?: { list(), add(w), remove(w) }`**. Where the person's own
  spelling words live (default: `localStorage`).

## Tests

`pnpm --filter @skriv/embed e2e` runs `e2e/` against the built `dist/` in the
host test page `demo/host.html` (not shipped: a Tailwind-preflight-like reset,
`--birk-*` tokens, and ids and classes that skriv also uses). Build first
(`pnpm --filter @skriv/embed build` does it all).
`node scripts/serve.mjs` serves the page by hand.
