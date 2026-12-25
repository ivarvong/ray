#!/bin/sh
# Builds a shader file from Rust: sh maths/build.sh FROM.rs TO.wasm
# FLAGS adds more for rustc. Needs `rustup target add wasm32-unknown-unknown` once.
set -e
from=${1:-$(dirname "$0")/lib.rs}
to=${2:-$(dirname "$0")/maths.wasm}
rustc --edition 2021 --target wasm32-unknown-unknown --crate-type cdylib --crate-name shader \
  -C opt-level=3 -C panic=abort -C strip=symbols -C lto=fat -C codegen-units=1 \
  -C link-arg=-zstack-size=0 -C target-feature=-simd128 $FLAGS "$from" -o "$to"
