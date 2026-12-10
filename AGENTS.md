# Skriv AGENTS Guide

Concise, actionable, agent-oriented reference for development and maintenance in the Skriv repository.

---

## 1. Repository Map & Contracts

### Rust Workspace (`crates/`)
- **`crates/model`**: Semantic document model (ODF-shaped, stable IDs, preservation slots).
- **`crates/odf`**: ODT reader/writer (projection with preservation).
- **`crates/docx`**: Native DOCX reader/writer.
- **`crates/crdt`**: CRDT backend (Loro-only).
- **`crates/layout`**: Layout engine contract, model-to-layout input, paginator on Parley.
- **`crates/editor`**: Editing core (document in Loro, edits, undo, derived layout, ODT out).
- **`crates/proofing`**: Language per paragraph and spell checking (spellbook + grammar, da_DK, en_US).
- **`crates/wasm`**: Core bindings for the browser, published as `@skriv/core`.
- **`crates/docx-wasm`**: DOCX WASM wrapper.
- **`crates/proofing-wasm`**: Spell checker bindings for the browser, published as `@skriv/proofing`.
- **`crates/fidelity`**: Round-trip fidelity harness with LibreOffice as oracle (CLI: `skriv-fidelity`).

*Note:* Phase-0 spike code (`prototypes/`, `crates/filemode`, Automerge, lingua/whatlang) was removed and lives in git history.

### TypeScript Workspace (`packages/`)
- **`packages/core`**: `@skriv/core` (`crates/wasm` built with wasm-bindgen).
- **`packages/docx`**: `@skriv/docx` (`crates/docx-wasm` built with wasm-bindgen).
- **`packages/proofing`**: `@skriv/proofing` (`crates/proofing-wasm` built with wasm-bindgen).
- **`packages/app`**: `@skriv/app` (Skriv browser application).
- **`packages/embed`**: `@skriv/embed` (Embeddable Skriv editor component).

### Key Architectural Contracts
- **Embed Contract**: `packages/embed/src/contract.ts` is the single source of truth copied into `birk/apps/web/src/docs/skriv.d.ts` — maintain strict backwards-compatibility.
- **Vite Plugin Invariant**: Keep the exact literal `new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' })` in `packages/app/src/proofing/client.ts` (matched by `packages/embed/vite.config.ts`).

---

## 2. Anti-Bloat, Performance & Stability Conventions

### Shared UI Primitives
- **Modals**: Use `bindModal` + `trapTab` from `packages/app/src/dialog.ts` for all modal `<dialog>` elements (features one header `.dialog-x` close button; no duplicate footer "Luk" buttons).
- **Menus**: Use `menuKeys()` from `packages/app/src/menus.ts` for all popup and context menus.

### Shortcuts & Commands
- **Shortcuts**: Declare shortcuts in `packages/app/src/shortcuts.ts` and dispatch via `matches(e, id)`.
- **Commands**: Register commands via factories in `packages/app/src/command-set.ts`.

### Multi-Instance Isolation & Lifecycle Guarding
- **No Singletons**: Never store per-editor state in module-level singletons. Use `Scope` for listeners, timers, rAF, and `prefPrefix`, and per-document `Geometry` for layout coordinates.
- **Destroyed Guards**: Guard every async continuation and DOM callback against `destroyed` / `scope.isDisposed` / `core.guard.dead`.

### No Timer-Based Sync Gates or Polling Hacks
- Use deterministic events (`compositionend`, `visibilitychange`, `ResizeObserver`, `scope.frame()`, `AbortController`) instead of `setTimeout` polling or arbitrary cleanup delays.

### Performance Rules
- **DOM**: Never attach a `MutationObserver` over `#doc` text runs.
- **Layout**: Avoid forced layout reflows inside keystroke `draw()` paths.
- **WASM**: Memoize per-revision WASM queries (`doc.rev`).
- **Rust Core**: Keep single-paragraph `Editor` typing $O(1)$ with respect to document size (utilize dirty flags; avoid full-doc `all_paras()` scans).
- **Serialization & Hashing**: Prefer borrowed `#[derive(Serialize)]` DTOs over `serde_json::Value` in `crates/wasm`, and structural hashing over `fmt::Debug` in `crates/layout`.

### CSS & Biome
- **Linting**: Zero Biome warnings (`noDescendingSpecificity`, `noImportantStyles`).
- **Specificity**: Do not wrap button/input rules in `:where()` because `reset.css` uses `.skriv-root :is(...)` at specificity `(0,1,1)`.

### Security
- **Images**: Render SVG images via opaque-origin `data:image/svg+xml;base64,...` (never same-origin `blob:` URLs).
- **Sanitization**: Sanitize SVG input on ingest (`crates/editor/src/pictures.rs`).
- **Clipboard**: Validate untrusted `data-skriv` clipboard payloads in both TypeScript and Rust.

### Licensing
- Every new source file must include the 3-line MPL-2.0 header (verified by `cargo deny check licenses`).

---

## 3. Verification Gates & Commands

### Rust
- Format check: `cargo fmt --all --check`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- Tests: `cargo test --workspace`

### WASM
- Build: `pnpm --filter @skriv/{core,docx,proofing} build` (auto-detects native `wasm-opt` on `PATH` before npm Binaryen).

### TypeScript & E2E
- Lint: `pnpm lint`
- Typecheck: `pnpm typecheck`
- Unit tests: `pnpm test` (Vitest)
- Dead code / dep check: `fallow --quiet`
- App build: `pnpm --filter @skriv/app build` (set `SKRIV_PRECOMPRESS=1` for `.br`/`.gz`)
- Embed build: `pnpm --filter @skriv/embed build`
- Embed E2E: `pnpm --filter @skriv/embed e2e`
- App E2E: `pnpm --filter @skriv/app e2e`
