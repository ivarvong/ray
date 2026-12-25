#!/bin/sh
# Everything there is to learn on a Mac, in one go: builds, checks each
# operation and five scenes bit for bit, compares brightness, times it, and
# renders the gimbal. Takes a few minutes. Nothing is downloaded or installed.
# Leaves out/gpu/report.txt and out/gpu/gimbal.png.
set -e
cd "$(dirname "$0")/../.."
command -v cargo >/dev/null || { echo "This needs Rust (cargo), which is not on this Mac's path."; exit 1; }
{ sw_vers; sysctl -n machdep.cpu.brand_string; } 2>/dev/null || true
exec cargo run --release --offline -p gpu -- all --on metal "$@"
