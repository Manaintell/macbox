#!/usr/bin/env bash
# build.sh - build libMacboxCompat2.dylib (x86_64) with runtime/scripts/mac-cc on the Linux host
# where Darling is installed. No Apple SDK or Apple file is used.
#
# Usage: runtime/compat2/build.sh [OUT_DIR]      (default: ${TMPDIR:-/tmp}/macbox-compat2)
# Output: OUT_DIR/libMacboxCompat2.dylib
#
# Load it into any app with
#   DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot<OUT_DIR>/libMacboxCompat2.dylib darling shell <app>
# or link it (-L<OUT_DIR> -lMacboxCompat2). It links Foundation and CFNetwork only; the AppKit
# parts install themselves when AppKit is loaded. See INTEGRATION.md.
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${1:-${TMPDIR:-/tmp}/macbox-compat2}
MACCC=${MACCC:-$HERE/../scripts/mac-cc}
mkdir -p "$OUT/obj"
# MACBOX_NO_COMPAT: a dylib must not embed runtime/sdk's compat archives (see runtime/sdk/README.md)
export MACBOX_NO_COMPAT=1
CFLAGS=(-fobjc-arc -O2 -Wall -Wno-unused-function -Wno-objc-designated-initializers -Wno-deprecated-declarations
        -I"$HERE/include" -I"$HERE/src" ${MACBOX_COMPAT2_CFLAGS:-})
objs=()
for src in "$HERE"/src/*.m; do
  o="$OUT/obj/$(basename "${src%.m}").o"
  "$MACCC" "${CFLAGS[@]}" -c -o "$o" "$src"
  objs+=("$o")
done
"$MACCC" -dynamiclib -fobjc-arc -o "$OUT/libMacboxCompat2.dylib" "${objs[@]}" \
  -framework Foundation -framework CFNetwork \
  -install_name /usr/local/lib/libMacboxCompat2.dylib -Wl,-current_version,1.0 -Wl,-compatibility_version,1.0
echo "built $OUT/libMacboxCompat2.dylib"
