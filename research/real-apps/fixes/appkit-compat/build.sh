#!/usr/bin/env bash
# build.sh - build libMacboxCompat.dylib (x86_64) on a Mac with the Command Line Tools.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); OUT=${1:-${TMPDIR:-/tmp}/realapps/compat}; mkdir -p "$OUT"
xcrun clang -target x86_64-apple-macos11 -isysroot "$(xcrun --show-sdk-path)" -fobjc-arc \
  -fno-constant-nsarray-literals -fno-constant-nsdictionary-literals -fno-constant-nsnumber-literals \
  -dynamiclib -framework Foundation -install_name /usr/lib/libMacboxCompat.dylib \
  -o "$OUT/libMacboxCompat.dylib" "$HERE/MacboxCompat.m"
echo "built $OUT/libMacboxCompat.dylib"
