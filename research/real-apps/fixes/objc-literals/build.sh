#!/usr/bin/env bash
# build.sh - build the CoreFoundation and Foundation shims (x86_64) on a Mac with the CLT.
# The .tbd files are macbox-written link-time stand-ins for the renamed Darling originals.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); OUT=${1:-${TMPDIR:-/tmp}/realapps/literals}; mkdir -p "$OUT"
SDK=$(xcrun --show-sdk-path)
CC=(xcrun clang -target x86_64-apple-macos11 -isysroot "$SDK" -fno-objc-arc -dynamiclib -nostdlib -lobjc -lSystem)
"${CC[@]}" -DREALAPPS_CF -o "$OUT/CoreFoundation" "$HERE/ConstantLiterals.m" \
  -Wl,-reexport_library,"$HERE/CoreFoundatio0.tbd" \
  -install_name /System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation \
  -current_version 1153.18 -compatibility_version 150
"${CC[@]}" -DREALAPPS_FOUNDATION -framework CoreFoundation -o "$OUT/Foundation" "$HERE/ConstantLiterals.m" \
  -Wl,-reexport_library,"$HERE/Foundatio0.tbd" \
  -install_name /System/Library/Frameworks/Foundation.framework/Versions/C/Foundation \
  -current_version 1349 -compatibility_version 300
echo "built $OUT/CoreFoundation $OUT/Foundation"
