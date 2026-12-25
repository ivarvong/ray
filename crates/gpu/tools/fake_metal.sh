#!/bin/sh
# Runs gpu with a pretend Metal, on Linux x86-64, as root in a throwaway machine:
# it puts a library where macOS keeps the real one, and takes it away after.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
[ "$(uname)" = Linux ] || { echo "this is for Linux; a Mac has the real thing"; exit 1; }
[ -e /System ] && { echo "/System exists already; not touching it"; exit 1; }
lib=/usr/lib/libobjc.A.dylib
trap 'rm -f "$lib"; rm -r /System' EXIT
mkdir -p /System/Library/Frameworks/Metal.framework
clang++ -O1 -shared -fPIC -include unistd.h -Wno-return-type-c-linkage "$here/tools/fake_metal.cpp" -o "$lib"
cp "$lib" /System/Library/Frameworks/Metal.framework/Metal
FAKE_METAL_HEADER="$here/src/metal_stdlib.h" cargo run --release -p gpu -- "$@"
