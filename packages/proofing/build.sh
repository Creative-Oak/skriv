#!/bin/sh
# Build crates/proofing-wasm to wasm32 and generate its JavaScript bindings in pkg/,
# then optimise the wasm with Binaryen's wasm-opt (-O3, as for @skriv/core).
# Needs: the Rust toolchain in rust-toolchain.toml with wasm32-unknown-unknown,
# and wasm-bindgen-cli 0.2.130 (cargo install wasm-bindgen-cli --version 0.2.130).
# wasm-opt is optional: WASM_OPT=<path> names one, otherwise a native wasm-opt
# on the PATH or the one @skriv/core installs (packages/core/node_modules/.bin/wasm-opt,
# after `pnpm install`) is used. With none of them, or WASM_OPT=none, the step
# is skipped and the wasm is the bigger one wasm-bindgen wrote.
set -e
cd "$(dirname "$0")"
root=../..
cargo build -q --profile wasm --target wasm32-unknown-unknown -p skriv-proofing-wasm --manifest-path "$root/Cargo.toml"
wasm-bindgen --target web --out-dir pkg "$root/target/wasm32-unknown-unknown/wasm/skriv_proofing_wasm.wasm"
wasm_opt="${WASM_OPT:-}"
if [ -z "$wasm_opt" ]; then
  old_ifs=$IFS
  IFS=:
  for d in $PATH; do
    case $d in *node_modules*|"") continue ;; esac
    if [ -x "$d/wasm-opt" ] && [ ! -d "$d/wasm-opt" ]; then
      ver=$("$d/wasm-opt" --version 2>/dev/null | sed -n 's/.*version \([0-9][0-9]*\).*/\1/p')
      if [ "${ver:-0}" -ge 118 ]; then
        wasm_opt="$d/wasm-opt"
        break
      fi
    fi
  done
  IFS=$old_ifs
fi
if [ -z "$wasm_opt" ]; then
  if [ -x ../core/node_modules/.bin/wasm-opt ]; then
    wasm_opt=../core/node_modules/.bin/wasm-opt
  else
    wasm_opt=none
  fi
fi
if [ "$wasm_opt" = none ]; then
  echo "@skriv/proofing: no wasm-opt found, skipping the optimisation step"
else
  "$wasm_opt" -O3 pkg/skriv_proofing_wasm_bg.wasm -o pkg/skriv_proofing_wasm_bg.opt.wasm
  mv pkg/skriv_proofing_wasm_bg.opt.wasm pkg/skriv_proofing_wasm_bg.wasm
fi
echo "@skriv/proofing: $(gzip -9 -c pkg/skriv_proofing_wasm_bg.wasm | wc -c | tr -d ' ') bytes gzipped"
