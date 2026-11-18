#!/bin/sh
# Build crates/proofing-wasm to wasm32 and generate its JavaScript bindings in pkg/.
# Needs: the Rust toolchain in rust-toolchain.toml with wasm32-unknown-unknown,
# and wasm-bindgen-cli 0.2.130 (cargo install wasm-bindgen-cli --version 0.2.130).
set -e
cd "$(dirname "$0")"
root=../..
cargo build -q --profile wasm --target wasm32-unknown-unknown -p skriv-proofing-wasm --manifest-path "$root/Cargo.toml"
wasm-bindgen --target web --out-dir pkg "$root/target/wasm32-unknown-unknown/wasm/skriv_proofing_wasm.wasm"
echo "@skriv/proofing: $(gzip -9 -c pkg/skriv_proofing_wasm_bg.wasm | wc -c | tr -d ' ') bytes gzipped"
