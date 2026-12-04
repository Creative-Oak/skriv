#!/bin/sh
# Build crates/wasm to wasm32 (without Word documents: those are @skriv/docx), generate its JavaScript bindings in pkg/ and
# optimise the wasm with Binaryen's wasm-opt (-O3: -Oz is no smaller here).
# Needs: the Rust toolchain in rust-toolchain.toml with wasm32-unknown-unknown,
# wasm-bindgen-cli 0.2.130 (cargo install wasm-bindgen-cli --version 0.2.130)
# and `pnpm install` (Binaryen is the pinned npm package `binaryen`; its
# wasm-opt runs as wasm in Node: about 100 s). To use a native wasm-opt
# instead (about 10 s; the result differs by a few KB): WASM_OPT=wasm-opt
# sh build.sh. WASM_OPT=none skips the step (a bigger, named wasm: for
# twiggy, see docs/phase1/m8-size.md).
set -e
cd "$(dirname "$0")"
root=../..
cargo build -q --profile wasm --target wasm32-unknown-unknown -p skriv-wasm --no-default-features --manifest-path "$root/Cargo.toml"
wasm-bindgen --target web --out-dir pkg "$root/target/wasm32-unknown-unknown/wasm/skriv_wasm.wasm"
wasm_opt="${WASM_OPT:-node_modules/.bin/wasm-opt}"
if [ "$wasm_opt" != none ]; then
  "$wasm_opt" -O3 pkg/skriv_wasm_bg.wasm -o pkg/skriv_wasm_bg.opt.wasm
  mv pkg/skriv_wasm_bg.opt.wasm pkg/skriv_wasm_bg.wasm
fi
f=pkg/skriv_wasm_bg.wasm
echo "@skriv/core: $(wc -c <$f | tr -d ' ') bytes, $(gzip -9 -c $f | wc -c | tr -d ' ') gzipped"
