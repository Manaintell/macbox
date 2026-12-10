#!/usr/bin/env bash
# Build libmacbox_assets.dylib with the clean-room toolchain (runtime/scripts/mac-cc).
#   runtime/assets/shim/build.sh [out.dylib]
set -euo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
OUT=${1:-$HERE/libmacbox_assets.dylib}
"$HERE/../../scripts/mac-cc" -dynamiclib -fno-objc-arc -O2 -framework Foundation \
  -install_name @rpath/libmacbox_assets.dylib -o "$OUT" "$HERE/macbox_assets_shim.m"
echo "$OUT"
