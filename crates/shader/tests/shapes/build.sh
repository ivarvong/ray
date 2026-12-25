#!/bin/sh
# Builds every version of shapes.rs. Needs Rust with the wasm32 target.
set -e
cd "$(dirname "$0")"
for w in ball block wide vague nothing steep jump nan trap hazy endless; do FLAGS="--cfg $w" sh ../../maths/build.sh shapes.rs $w.wasm; done
