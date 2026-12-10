#!/usr/bin/env bash
# install-swift-runtime.sh - install the Swift runtime overlay tarball into a Darling prefix.
#
# Darling's release debs ship /usr/lib/swift/libswift*.dylib as Git-LFS pointer files (~130 bytes),
# so dyld fails every Swift binary with "libswiftCore.dylib: file too short". This copies real
# dylibs into the prefix's overlay upper layer ($DPREFIX or ~/.darling), which shadows the
# pointers. Nothing under /usr/libexec/darling is modified; `uninstall` removes the files again.
#
# Side effect (same as runtime/gui/darling-fix-corecrypto.sh): the overlay must be unmounted to
# add files, so this runs `darling shutdown`, which stops every running Darling process.
# Usage: install-swift-runtime.sh <swift-runtime-darling-*.tgz> | uninstall
set -euo pipefail
PREFIX=${DPREFIX:-$HOME/.darling}
DEST=$PREFIX/usr/lib/swift
stop() { timeout 60 darling shutdown </dev/null >/dev/null 2>&1 || true; }
boot() { timeout 120 darling shell true </dev/null >/dev/null 2>&1; }

if [ "${1:-}" = uninstall ]; then
  stop
  [ -f "$DEST/SHA256SUMS" ] && ( cd "$PREFIX" && awk '{print $2}' usr/lib/swift/SHA256SUMS | xargs rm -f )
  rm -f "$DEST/SHA256SUMS" "$DEST/README.macbox"
  boot; echo "uninstalled from $DEST"; exit 0
fi
TGZ=${1:?tarball from fetch-swift-runtime.sh}
[ -d "$PREFIX" ] || boot
stop
mkdir -p "$DEST"
tar xzf "$TGZ" -C "$PREFIX"
( cd "$PREFIX" && sha256sum -c --quiet usr/lib/swift/SHA256SUMS )
boot
# verify through Darling's own view of the filesystem
sz=$(timeout 60 darling shell /bin/sh -c 'wc -c </usr/lib/swift/libswiftCore.dylib' </dev/null 2>/dev/null | tr -d ' \r')
[ "${sz:-0}" -gt 1000000 ] || { echo "libswiftCore.dylib inside Darling is ${sz:-?} bytes; install failed" >&2; exit 1; }
echo "installed $(ls "$DEST"/*.dylib | wc -l) dylibs into $DEST; libswiftCore.dylib in Darling: $sz bytes"
