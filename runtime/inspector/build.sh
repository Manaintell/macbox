#!/usr/bin/env bash
# Build libmacbox_inspector.dylib on Linux with mac-cc (clang-18 + ld64.lld, clean-room SDK,
# linked against Darling's Foundation). Output: <out-dir>/libmacbox_inspector.dylib
# Usage: runtime/inspector/build.sh [out-dir]       (default: runtime/inspector/build)
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="${1:-$here/build}"
mkdir -p "$out"
"$here/../scripts/mac-cc" -O2 -fobjc-arc -Wall -Wno-unused-parameter \
  -dynamiclib -Wl,-install_name,/usr/local/lib/libmacbox_inspector.dylib \
  -framework Foundation \
  -o "$out/libmacbox_inspector.dylib" "$here/src/macbox_inspector.m"
echo "$out/libmacbox_inspector.dylib"
