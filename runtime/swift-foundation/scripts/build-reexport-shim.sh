#!/bin/bash
# build-reexport-shim.sh - give a framework's install name a Swift overlay's exports (x86_64, no code).
#
# Binaries built with a current Apple SDK bind some Swift overlay symbols to the framework itself, for example
# $sSo22NSManagedObjectContextC8CoreDataE5fetch... to CoreData.framework, while Darling ships them in
# /usr/lib/swift/libswift<Name>.dylib. dyld then stops with "Symbol not found". The shim takes the framework's
# install name and LC_REEXPORT_DYLIBs (1) Darling's framework, renamed in place to a same-length install name,
# and (2) the overlay dylib. Same technique as research/real-apps/fixes/objc-literals. Linked with ld64.lld
# against the Darling install tree; no Apple SDK file is used.
# (Darling HEAD's Foundation already re-exports libswiftFoundation.dylib, so Foundation needs no shim on HEAD.)
#
# Runs on Linux with clang-18 and ld64.lld-18 (E2B macbox-swift63 or macbox-darling-6g).
# usage: build-reexport-shim.sh <darling root> <framework install name> <renamed install name> <overlay install name> <out file>
# e.g.   build-reexport-shim.sh /usr/libexec/darling /System/Library/Frameworks/CoreData.framework/Versions/A/CoreData \
#          /System/Library/Frameworks/CoreData.framework/Versions/A/CoreDat0 /usr/lib/swift/libswiftCoreData.dylib out/CoreData
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$1 FW=$2 REN=$3 OVL=$4 OUT=$5
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
test -s "$ROOT$FW" || { echo "missing $ROOT$FW" >&2; exit 1; }
test -s "$ROOT$OVL" || { echo "missing $ROOT$OVL" >&2; exit 1; }
# link-time copy of the renamed original; the installer makes the runtime copy the same way
python3 "$HERE/rename-install-name.py" "$ROOT$FW" "$TMP/$(basename "$REN")" "$FW" "$REN"
# keep the original's versions: clients check compatibility_version at load
VERS=$(llvm-objdump-18 --macho --arch=x86_64 --dylibs-used --dylib-id "$ROOT$FW" | grep -m1 -F "$FW (" |
  sed -E 's/.*compatibility version ([0-9.]+), current version ([0-9.]+).*/\2 \1/')
CUR=${VERS% *}; COMPAT=${VERS#* }
echo "$FW: current_version=$CUR compatibility_version=$COMPAT"
printf '\t.section __TEXT,__text\n\t.globl _macbox_reexport_shim\n_macbox_reexport_shim:\n\tret\n' >"$TMP/shim.s"
clang-18 -target x86_64-apple-macos11 -c "$TMP/shim.s" -o "$TMP/shim.o"
mkdir -p "$(dirname "$OUT")"
ld64.lld-18 -dylib -arch x86_64 -platform_version macos 11.0 26.0 \
  -install_name "$FW" -current_version "$CUR" -compatibility_version "$COMPAT" -o "$OUT" "$TMP/shim.o" \
  -reexport_library "$TMP/$(basename "$REN")" -reexport_library "$ROOT$OVL" -syslibroot "$ROOT" -lSystem
llvm-objdump-18 --macho --dylib-id --dylibs-used "$OUT"
sha256sum "$OUT"
