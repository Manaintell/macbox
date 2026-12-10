#!/usr/bin/env bash
# fetch-swift-runtime.sh - build the Swift runtime overlay tarball for Darling (run in E2B/Linux).
#
# Source of the runtime: the swift.org macOS toolchain package, the same source Darling's own
# darling-swift uses ("unmodified usr/lib/swift/macosx contents of swift-<v>-RELEASE-osx.pkg").
# Those dylibs are the Swift project's open-source runtime (Apache-2.0 with the Runtime Library
# Exception, https://swift.org/LICENSE.txt), downloaded from download.swift.org inside the
# sandbox. Nothing comes from a Mac's /usr/lib/swift or from the macOS SDK.
# The package is checked against a pinned SHA-256; a mismatch aborts.
#
# The toolchain has no Darwin SDK overlays (Darwin, ObjectiveC, Dispatch, Foundation, ...).
# For those, pass the directory built by build-overlays.sh (macbox's own clean-room stubs).
#
# Usage: fetch-swift-runtime.sh <overlay-stubs-dir> [out.tgz]
# Needs: curl, bsdtar (libarchive-tools), llvm-lipo-18, sha256sum. Disk: ~3.5 GB while it runs.
set -euo pipefail
STUBS=${1:?dir with clean-room overlay stubs (build-overlays.sh output)}
V=${SWIFT_VERSION:-6.3.3}
SHA=${SWIFT_PKG_SHA256:-ee82e57774d6650f94aa06302435d6f44a055b9411698db8ecb85d9a3bcc91d0}
OUT=${2:-$PWD/swift-runtime-darling-$V.tgz}
URL=https://download.swift.org/swift-$V-release/xcode/swift-$V-RELEASE/swift-$V-RELEASE-osx.pkg
WORK=${WORK:-$HOME/swiftpkg}
RUNTIME="libswiftCore libswift_Concurrency libswift_StringProcessing libswift_RegexParser
 libswiftRegexBuilder libswiftObservation libswiftSynchronization libswiftSwiftOnoneSupport
 libswiftDistributed libswift_Differentiation libswift_Builtin_float libswift_Volatile libswiftRuntime"
mkdir -p "$WORK"; cd "$WORK"
PKG=swift-$V-RELEASE-osx.pkg
[ -f "$PKG" ] || curl -sSfLo "$PKG" "$URL"
echo "$SHA  $PKG" | sha256sum -c -
rm -rf xar x stage; mkdir -p xar x stage/usr/lib/swift
( cd xar && bsdtar xf "../$PKG" )
# bsdtar names the xar entries oddly ("Payload<pkgname>"); find the gzip'd cpio payload by type
PAY=$(find xar -type f -size +100M | head -1)
( cd x && bsdtar xf "../$PAY" --include 'usr/lib/swift/macosx/*.dylib' )
for l in $RUNTIME; do
  f=x/usr/lib/swift/macosx/$l.dylib
  [ -f "$f" ] || { echo "missing $l in $PKG" >&2; exit 1; }
  llvm-lipo-18 -thin x86_64 "$f" -output "stage/usr/lib/swift/$l.dylib"
done
for f in "$STUBS"/libswift*.dylib; do
  b=$(basename "$f")
  [ -e "stage/usr/lib/swift/$b" ] || cp "$f" stage/usr/lib/swift/
done
cat >stage/usr/lib/swift/README.macbox <<NOTE
Swift runtime overlay for Darling, made by macbox research/real-apps/fixes/swift-runtime.
- Swift runtime libraries ($RUNTIME):
  unmodified x86_64 slices of usr/lib/swift/macosx from $URL
  (SHA-256 $SHA). License: Apache-2.0 with Runtime Library Exception, https://swift.org/LICENSE.txt
- All other libswift*.dylib: macbox clean-room overlay stubs (MIT OR Apache-2.0), built by
  build-overlays.sh from overlays/*.swift. Most are empty; Darwin, ObjectiveC and Dispatch
  implement a small subset of the public overlay API.
NOTE
( cd stage && sha256sum usr/lib/swift/*.dylib >usr/lib/swift/SHA256SUMS )
tar czf "$OUT" -C stage usr
echo "wrote $OUT ($(du -h "$OUT" | cut -f1)); $(ls stage/usr/lib/swift/*.dylib | wc -l) dylibs"
rm -rf xar x
