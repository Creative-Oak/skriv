# TypeScript packages

| Package | What |
|---|---|
| `core/` (`@skriv/core`) | The Rust core (`crates/wasm`) built to wasm with `wasm-bindgen`: open, edit and save an ODT, read pages. `pnpm --filter @skriv/core build` (needs `wasm-bindgen-cli` 0.2.130; the `wasm` cargo profile). `pkg/` is generated, not committed |
| `app/` (`@skriv/app`) | skriv in the browser: open, edit the text, save. `pnpm --filter @skriv/app dev` (port 5190) |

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
