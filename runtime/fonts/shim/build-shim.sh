#!/usr/bin/env bash
# build-shim.sh - build libmacbox-fonts.dylib with runtime/scripts/mac-cc (clean-room SDK, ld64.lld,
# links against Darling's own frameworks). Run where Darling is installed (/usr/libexec/darling).
#   build-shim.sh [out-dir]          (default: <this dir>/build)
set -euo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
MACCC=${MACBOX_MACCC:-$HERE/../../scripts/mac-cc}
OUT=${1:-$HERE/build}
mkdir -p "$OUT"
"$MACCC" -dynamiclib -O2 -Wall -Wno-unused-function -I"$HERE" \
	-Wl,-install_name,/usr/local/lib/libmacbox-fonts.dylib \
	-framework Foundation -framework CoreText -framework CoreGraphics \
	-o "$OUT/libmacbox-fonts.dylib" "$HERE/MacboxFonts.m"
echo "$OUT/libmacbox-fonts.dylib"
