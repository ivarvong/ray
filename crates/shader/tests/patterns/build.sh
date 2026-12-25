#!/bin/sh
# Builds every version of patterns.rs. Needs Rust with the wasm32 target.
set -e
cd "$(dirname "$0")"
for w in right clock nan over mixed trap endless number; do FLAGS="--cfg $w" sh ../../maths/build.sh patterns.rs $w.wasm; done
