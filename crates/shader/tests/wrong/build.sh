#!/bin/sh
# Builds every version of wrong.rs. Needs Rust with the wasm32 target.
set -e
cd "$(dirname "$0")"
for w in none bright tinge cosine oneway nan negative endless panic trap mixed density slip hole; do FLAGS="--cfg $w" sh ../../maths/build.sh wrong.rs $w.wasm; done
