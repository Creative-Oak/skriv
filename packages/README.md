# TypeScript packages

| Package | What |
|---|---|
| `core/` (`@skriv/core`) | The Rust core (`crates/wasm`) built to wasm with `wasm-bindgen`: open, edit and save an ODT (Word documents come in through `@skriv/docx`: `Session.begin_with_origin`), read pages. `pnpm --filter @skriv/core build` (needs `wasm-bindgen-cli` 0.2.130; the `wasm` cargo profile). `pkg/` is generated, not committed |
| `docx/` (`@skriv/docx`) | Word documents in the browser (`crates/docx-wasm`): DOCX to ODT and back, bytes in and out. A wasm of its own, which the app loads when a DOCX is opened or written, so that the core does not carry it. `pnpm --filter @skriv/docx build` |
| `app/` (`@skriv/app`) | skriv in the browser: open, edit the text, save. `pnpm --filter @skriv/app dev` (port 5190). The editor is `createEditor` (`src/editor.ts`), which mounts into any element; `main.ts` is the standalone shell around it (start screen, recent documents, files on disk, the browser's copy). The chrome's markup is `src/markup.html` |
| `embed/` (`@skriv/embed`) | The editor as one ES module for a host page to mount into an element: `dist/skriv.js` plus the wasm, worker, fonts, dictionaries and CSS it loads from `assetBase`. The contract (Birk's `skriv.d.ts` and the extensions) is in `embed/README.md`. `pnpm --filter @skriv/embed build`, `e2e`, `sizes` |

The `@skriv/*` packages are how birk will embed skriv: as a git or file
dependency in birk's pnpm workspace. Tooling (pnpm 10, Node 22+, TypeScript
7, Biome 2.6, Vitest 5) matches birk's on purpose.

End-to-end tests for the app (`app/e2e/`, Playwright) drive the real app in
Chromium (EditContext), Chromium with `?input=textarea` and WebKit (both the
hidden-textarea input path). They need the built core (`pnpm --filter
@skriv/core build`) and the fonts. One-time setup:
`pnpm --filter @skriv/app exec playwright install chromium webkit`; then
`pnpm --filter @skriv/app e2e` (add `--project=chromium` for one browser,
`--ui` to watch). The tests start their own Vite on port 5191.

The embed's end-to-end tests (`embed/e2e/`) drive the built `dist/` in a host
page that has a CSS reset and design tokens of its own
(`embed/demo/host.html`), in Chromium: `pnpm --filter @skriv/embed e2e` (after
building core, proofing and the embed).
