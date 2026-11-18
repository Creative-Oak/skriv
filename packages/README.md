# TypeScript packages

| Package | What |
|---|---|
| `core/` (`@skriv/core`) | The Rust core (`crates/wasm`) built to wasm with `wasm-bindgen`: open an ODT, lay it out, read pages. `pnpm --filter @skriv/core build` (needs `wasm-bindgen-cli` 0.2.130). `pkg/` is generated, not committed |
| `app/` (`@skriv/app`) | skriv in the browser. Milestone 1: a read-only viewer. `pnpm --filter @skriv/app dev` (port 5190) |

The `@skriv/*` packages are how birk will embed skriv: as a git or file
dependency in birk's pnpm workspace. Tooling (pnpm 10, Node 22+, TypeScript
7, Biome 2.6, Vitest 5) matches birk's on purpose.
