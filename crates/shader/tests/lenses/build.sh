#!/bin/sh
# Builds every version of lenses.rs. Needs Rust with the wasm32 target.
set -e
cd "$(dirname "$0")"
sh ../../maths/build.sh lenses.rs right.wasm
for w in clock twice nan negative heavy dark bright rare trap endless far; do FLAGS="--cfg $w" sh ../../maths/build.sh lenses.rs $w.wasm; done
