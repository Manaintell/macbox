#!/usr/bin/env bash
# build-demo.sh - compile demo/hello_appkit.m into a Mach-O x86_64 executable on Linux.
# No Apple SDK: the source declares the AppKit/Foundation API it uses; linking resolves
# against Darling's own dylibs (re-exports found via -isysroot /usr/libexec/darling).
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
D=${DARLING_ROOT:-/usr/libexec/darling}
OUT=${1:-$HERE/demo/hello_appkit}
CLANG=$(command -v clang-18 || command -v clang)
"$CLANG" --target=x86_64-apple-macos11 -fuse-ld=lld -nostdlib -isysroot "$D" \
  -fno-objc-arc -Wno-objc-root-class \
  -F"$D/System/Library/Frameworks" -L"$D/usr/lib" \
  -framework AppKit -framework Foundation -framework CoreFoundation -lobjc -lSystem \
  -o "$OUT" "$HERE/demo/hello_appkit.m"
echo "$OUT"
