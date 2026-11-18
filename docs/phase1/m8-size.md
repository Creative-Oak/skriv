# Milestone 8: the size of the core

**Status: done (2026-11-18).** `@skriv/core` (`packages/core/pkg/skriv_wasm_bg.wasm`)
went from 7.65 MB to 4.96 MB raw, from 2.54 MB to 1.98 MB gzipped and from
1.73 MB to 1.44 MB brotli. On a throttled phone connection the municipal
letter's first page comes up 14% sooner on a host that serves gzip, 12%
sooner on one that serves brotli, and 33% sooner if the host moves from gzip
to the precompressed brotli the build now writes. Typing and Enter are no
slower (within the noise of the measurement). This page has the breakdown, each step, the
before-and-after numbers and what is left.

Sizes below are of the wasm file, with `gzip -9` and `brotli -q 11`.

## What was big

`twiggy` on the build as it was (the Rust output with names kept, 8.30 MB;
`wasm-bindgen`'s output has the same names). To reproduce: `WASM_OPT=none sh
packages/core/build.sh`, then `twiggy top -n 40 packages/core/pkg/skriv_wasm_bg.wasm`
and `twiggy dominators`. Bytes are the code and data of each crate's own
functions, including the generics it instantiated; generics from `core`, `alloc`
and `hashbrown` that no one crate owns are listed separately. (twiggy can't read
the file after `wasm-opt`: it no longer has the names.)

| What | Bytes | Share |
|---|---|---|
| **Loro** (`loro_internal` 1.70 MB, `generic_btree` 0.27, `loro_delta` 0.09, `loro_kv_store` 0.08, `loro_common` 0.06, `serde_columnar` 0.04) | 2.25 MB | 27% |
| **Function names** (a custom section; `wasm-opt` drops it) | 1.03 MB | 12% |
| **Text shaping and fonts** (`harfrust` 0.42, `read_fonts` 0.39, `parley` + `parley_engine` 0.12, `fontique` 0.04) | 1.07 MB | 13% |
| **Generic code from `core`, `alloc`, `hashbrown`, `std`** (monomorphised for everything above and below; no crate owns it) | 1.39 MB | 17% |
| **`.rodata`** (ICU line-break, property and normaliser tables, hyphenation patterns, panic strings) | 0.58 MB | 7% |
| **ODT in and out** (`zip` 0.26, `zopfli` 0.09, `zlib_rs` 0.07, `skriv_odf` 0.09, `skriv_model` 0.08) | 0.59 MB | 7% |
| **`serde_json`** (the JSON the view reads) | 0.18 MB | 2% |
| **skriv's own** (`skriv_crdt` 0.20, `skriv_editor` 0.15, `skriv_layout` 0.13, `skriv_wasm` 0.04) | 0.52 MB | 6% |
| The bindgen descriptor section and glue (`wasm-bindgen` removes most of it) | 0.4 MB | 5% |

`twiggy dominators`: `Editor::relayout` retains 0.65 MB, nearly all of it
`Paginator::para_box` (Parley shaping and line breaking, 0.57 MB), which is
the code the typing path lives in. The single biggest function was
`zip::GenericZipWriter::switch_to` at 173 KB: the writers for every deflate
backend, inlined.

**Checked and not a problem:**

- `cargo tree -e features -p skriv-wasm --target wasm32-unknown-unknown`: Parley
  and Parley Engine already have `default-features = false` (no system fonts,
  no `complex-scripts`); `icu_segmenter` comes without its `auto` and `lstm`
  features, so the CJK, Thai, Lao, Khmer and Burmese dictionary and neural
  data (12 MB of source in `icu_segmenter_data`) are not in the wasm: the
  `.rodata` above is the line, word and grapheme tables and the property
  data. `hypher` is built with only `danish` and `english`. `serde_json`'s
  `float_roundtrip` comes from Loro (needed there). There is no `regex` and
  no `unicode-*` crate in the browser build.
- Loro's default features are `counter` only (`jsonpath`, which pulls `pest`,
  is off).
- `harfrust`'s `icu` feature is off.

**Found and fixed:** `zip`'s `deflate` feature is `zlib-rs` *and* `zopfli`.
Zopfli only runs at compression levels above 9, which skriv never asks for,
but it was linked in (0.09 MB, plus the dispatch around it).

## What was done, step by step

Each row adds to the one above. Sizes are after `wasm-opt -O3` except the
first row (the old build, as `wasm-bindgen` wrote it). Measured with a native
Binaryen 133; the shipped build uses the pinned npm Binaryen 132 and comes out
within 0.3% (last row).

| Step | Raw | Gzip | Brotli |
|---|---|---|---|
| 0. The build as it was | 7,653,004 | 2,537,177 | 1,733,637 |
| 1. `wasm-opt -O3` (drops the 1.1 MB names section; -Oz: no smaller) | 6,098,765 | 2,358,581 | 1,658,196 |
| 2. `zip` without `zopfli` (feature `deflate-flate2-zlib-rs`) | 5,831,894 | 2,255,932 | 1,612,690 |
| 3. Loro without `counter` (`default-features = false` in `skriv-crdt` and `skriv-editor`) | 5,817,851 | 2,249,985 | 1,610,364 |
| 4. `opt-level = "s"` for Loro, `skriv-crdt` and `serde_json` | 5,105,085 | 2,023,583 | 1,471,891 |
| 5. `opt-level = "s"` for the font stack (`harfrust`, `read-fonts`, `skrifa`, `fontique`) | 4,953,795 | 1,980,440 | 1,440,814 |
| **Shipped** (`packages/core/build.sh`, npm Binaryen) | **4,959,041** | **1,983,225** | **1,442,925** |

The big ones are `opt-level` for Loro (-0.23 MB gzipped), `wasm-opt` (-0.18),
and `zopfli` (-0.10). The other `wasm` profile settings were already there:
`lto`, `codegen-units = 1`, `panic = "abort"`. Debug info and names go with
`wasm-opt`.

**Tried and not taken** (all with `wasm-opt -O3`; Spike 3's "Loro alone is
0.78 MB gzipped" is what step 4 is working on):

| Variant | Gzip | Brotli | Why not |
|---|---|---|---|
| `opt-level = "z"` for Loro and `serde_json` instead of `"s"` | 1,853,461 | 1,371,000 | Typing 17% slower, opening 30% slower |
| `"s"` also for `skriv-editor`, `skriv-odf`, `skriv-model`, `skriv-wasm`, `quick-xml`, `zip` | 1,979,535 (without step 5) | | Enter 34% slower, save 19% (they run on every structural edit) |
| `"s"` also for the Parley crates and ICU | 1,983,093 | 1,439,106 | No smaller, and slower |
| `"s"` for everything | 1,915,306 | 1,394,801 | -65 KB for the layout engine at half speed; not measured further |
| `wasm-opt -Oz`, `-Os`, `--converge` instead of `-O3` | 1,974,022 to 1,978,344 | | Within 0.3%; `-O3` doesn't trade speed |

## Binaryen

`wasm-opt` (Binaryen, Apache-2.0) comes from the npm package `binaryen`,
pinned to 132.0.0 as a devDependency of `@skriv/core`, so a clean checkout
and CI get the same version from `pnpm install` (`taiki-e/install-action`
has no Binaryen). It runs as wasm in Node: about 35 s on this machine, in a core build
of about a minute. For a quicker loop: `WASM_OPT=wasm-opt sh
packages/core/build.sh` uses a native one on the PATH (`brew install
binaryen`; about 10 s, same size within 0.3%), and `WASM_OPT=none` skips it.
Don't pass `--all-features`: Binaryen 133 then writes an import kind that
Chromium refuses; the default (read the module's target-features section) is
right.

## Performance: editing is not slower

`packages/app/scripts/perf.mjs`, Chromium (Playwright 1.56), Apple M4, the dev
server, the 100-page `letter-100.odt`. Time is measured around the core's own
calls (`doc.insert`, `doc.split`, `session.save`; the Event Timing API has
8 ms resolution, which is useless for a 0.2 ms operation). Typing is the mean
of 200 single characters into a long paragraph in the middle of the document;
Enter is the mean of 20 splits; each figure is the median over 9 fresh page
loads. Two runs of each, alternating, because the run-to-run noise on this
machine is ±10%.

| | Before (run 1, run 2) | After (run 1, run 2) | Change of the means |
|---|---|---|---|
| Open the 100-page letter (parse, lay out, read 101 pages) | 127, 140 ms | 140, 140 ms | +5% |
| Typing, per character | 0.180, 0.201 ms | 0.190, 0.192 ms | +0.5% |
| Enter, per split | 2.29, 2.54 ms | 2.33, 2.36 ms | -3% |
| Save (`session.save`) | 13.6, 15.6 ms | 15.5, 15.3 ms | +5% |

Typing and Enter are inside the noise. The `"z"` and "editor, model and ODF
in `s`" variants above were what failed this test, so they are not used.

## Loading faster

`packages/app/scripts/load.mjs`: a cold load (cache off, a fresh browser
context each time) of `?doc=samples/danish-municipal-letter.odt` in Chromium,
throttled with `Network.emulateNetworkConditions` to DevTools' "Fast 3G" (1.6
Mbit/s down, 750 kbit/s up, 150 ms round trip), until the first line of the
letter is drawn. Median of 3 (the three never differ by more than 0.2 s). A
small static server stands in for the host: `gzip` and `br` give it the
encoding a CDN would use, taking the `.gz` or `.br` file beside each file
when there is one.

| Build, host | Time to first page | Bytes before it |
|---|---|---|
| Before, gzip | 21.7 s | 4.42 MB |
| Before, brotli (compressed on the fly) | 16.6 s | 3.28 MB |
| After, gzip (the precompressed `.gz`) | 18.6 s | 3.86 MB |
| **After, brotli (the precompressed `.br`)** | **14.6 s** | **2.98 MB** |

On a link this slow the time is the bytes: the smaller wasm is 3.1 s of the
gain on gzip (2.7 s is the bytes, about 0.4 s is starting the fetches earlier
and in parallel), and brotli is another 4.0 s. What the first page costs
now, brotli: the wasm 1.44 MB, **the eight fonts 1.38 MB**, the rest 0.16 MB.

What changed in the app:

- **Fonts download beside the wasm**, not after it: `start()` in
  `packages/app/src/core.ts` used to `await init()` and only then fetch the
  eight fonts.
- **`<link rel="preload" as="fetch" crossorigin>`** for the wasm and the eight
  fonts, injected into `index.html` by a small plugin in `vite.config.ts`
  (the wasm's file name has a hash), so they start before the script has
  been fetched. `crossorigin` is what makes `fetch()` find the preloaded
  response instead of asking again; `load.mjs` reports any file fetched twice
  and there is none.
- **`WebAssembly.instantiateStreaming`** was already used: wasm-bindgen's
  `init()` does it when the server sends `application/wasm` (Vite does).
- **Precompression**: `pnpm build` writes `.br` (quality 11) and `.gz` beside
  every wasm, script, stylesheet, HTML, font, JSON and dictionary file over 1 KB,
  using Node's own `zlib`, no new package. **The host has to serve them**:
  nginx `brotli_static on; gzip_static on;`, Caddy `file_server { precompressed br gzip }`;
  Netlify, Cloudflare and Vercel compress on their own. A host that serves only
  the plain files (GitHub Pages, for one, gzips them but doesn't do brotli)
  gets the "gzip" rows. Unserved `.br` and `.gz` files cost nothing.

## Checks

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D
warnings`, `cargo test --workspace`, `pnpm typecheck`, `pnpm build`, `pnpm exec
biome check packages/app packages/core` and the end-to-end suite pass; see
the commit.

## What is left

- **The fonts are now as big as the core** (1.38 MB brotli, eight faces), and
  a first page needs the ones the document uses, not all eight. Loading
  only those (or Regular and Bold first) needs the engine to take fonts after
  it has started (`add_font` already does) and to lay out again when one
  arrives. The layout depends on the exact bytes, so no re-encoding.
- **Loro is still the biggest part** (Spike 3 measured it alone at 0.78 MB
  gzipped, with `opt-level = 3`). `opt-level = "z"` would take
  another 0.13 MB, but costs typing 17%. Splitting the module (the viewer
  first, 0.84 MB as it was, and the editor after the first paint) is the
  other route; it is a change in how the core is built, not a setting.
- **`opt-level = "s"` for the layout engine and the editor** saves another
  65 KB gzipped and was not measured further because the editor crates slow
  Enter by a third; making Enter re-derive only the paragraphs involved (see
  milestone 2) would let them go to `"s"`.
- **The dictionaries** (da_DK 0.74 MB brotli, en_US 0.17 MB) load in a
  worker after the first page; they are served precompressed now, but are
  not preloaded.
- `serde_json` and the JSON across the boundary are 0.18 MB; a binary
  encoding for page data would remove it and the parse time too.
