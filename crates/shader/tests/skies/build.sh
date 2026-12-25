#!/bin/sh
# Builds every version of skies.rs. Needs Rust with the wasm32 target.
set -e
cd "$(dirname "$0")"
b() { FLAGS="$2" sh ../../maths/build.sh skies.rs $1.wasm; }
b right "--cfg right"; b many "--cfg many"; b none "--cfg none"
for w in clock units nan negative mixed endless trap small aimless; do b $w "--cfg $w"; done
b unseen "--cfg blind"; b lamp "--cfg lamp"; b lamp-nan "--cfg lamp --cfg nan"
for w in plain blind; do sh ../../maths/build.sh $w.rs $w.wasm; done
