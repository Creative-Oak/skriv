# Working on skriv

## Embed contract (Frank& / `birk`)

- `packages/embed/src/contract.ts` is the source of truth copied into `birk/apps/web/src/docs/skriv.d.ts` — keep it backwards-compatible and coordinate bumps via `SKRIV_REF` in `birk/docker/web.Dockerfile`.
- Multiple editors may mount on one page: keep per-editor state on `Scope` (listeners, timers, `prefPrefix`) and per-document `Geometry` (never module-level singletons), and guard async continuations and DOM callbacks against `destroyed` / `scope.isDisposed` / `core.guard.dead`.
- Prefer deterministic events/observers (`compositionend`, `visibilitychange`, `ResizeObserver`, `scope.frame()`, `AbortController`) over `setTimeout` polling or arbitrary cleanup delays.
- Shared UI primitives: use `bindModal`/`trapTab` (`packages/app/src/dialog.ts`, single header `.dialog-x` close button), `menuKeys()` (`packages/app/src/menus.ts`), and `shortcuts.ts` (`matches(e, id)`).

## Verification

- Run `pnpm check:invariants` before wrapping up (enforces MPL-2.0 headers, Vite worker literal, banned spike deps, `crates/wasm` default features, CSS specificity/embed IDs, SVG data-URLs, modal primitive usage, and tooltip observer scoping).
- Rust: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- TS & embed: `pnpm lint && pnpm typecheck && pnpm test && pnpm --filter @skriv/embed build` (set `SKRIV_PRECOMPRESS=1` for `.br`/`.gz` on `@skriv/app build`).
