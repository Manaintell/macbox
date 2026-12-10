#!/usr/bin/env bash
# install.sh - make Darling's libc++ provide std::filesystem, using the shim from build-mac.sh.
#
#   install.sh env <shim libc++.1.dylib> <dir>
#       Per-process route. Creates <dir> holding the shim as libc++.1.dylib and a copy of Darling's
#       libc++.1.dylib renamed to libc++.D.dylib (the shim re-exports /usr/lib/libc++.D.dylib, which dyld looks up by leaf name in DYLD_LIBRARY_PATH first). Run apps with
#         DYLD_LIBRARY_PATH=/Volumes/SystemRoot<dir> darling shell <app>
#       dyld then loads the shim for every /usr/lib/libc++.1.dylib dependency (it matches leaf names).
#   install.sh prefix <shim libc++.1.dylib>
#       Whole-prefix route. Puts the shim at usr/lib/libc++.1.dylib and Darling's original at
#       usr/lib/libc++.D.dylib in the prefix's overlay upper layer ($DPREFIX or ~/.darling), without
#       touching /usr/libexec/darling. Runs `darling shutdown` first (the overlay must be unmounted).
#   install.sh uninstall
#       Removes the prefix install.
# The copy of libc++ is Darling's own LLVM build (Apache-2.0 WITH LLVM-exception), not an Apple file.
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail
ROOT=${DARLING_ROOT:-/usr/libexec/darling}
PREFIX=${DPREFIX:-$HOME/.darling}
ORIG=$ROOT/usr/lib/libc++.1.dylib
# copy_renamed <dst>: Darling's libc++ with its LC_ID_DYLIB renamed in place (same length) from
# /usr/lib/libc++.1.dylib to /usr/lib/libc++.D.dylib. dyld will not load a second image whose install
# name equals an already loaded one (the shim), so the re-exported original needs its own name.
copy_renamed() {
  python3 - "$ORIG" "$1" <<'PY'
import struct, sys
src, dst = sys.argv[1], sys.argv[2]
old, new = b"/usr/lib/libc++.1.dylib", b"/usr/lib/libc++.D.dylib"
b = bytearray(open(src, "rb").read())
def patch(base):
    magic = struct.unpack_from("<I", b, base)[0]
    hdr = 28 if magic == 0xFEEDFACE else 32
    ncmds = struct.unpack_from("<I", b, base + 16)[0]
    off = base + hdr
    for _ in range(ncmds):
        cmd, size = struct.unpack_from("<II", b, off)
        if cmd == 0xD:  # LC_ID_DYLIB
            p = off + struct.unpack_from("<I", b, off + 8)[0]
            assert b[p:p + len(old)] == old, b[p:p + len(old)]
            b[p:p + len(new)] = new
            return
        off += size
    raise SystemExit("no LC_ID_DYLIB")
if struct.unpack_from(">I", b, 0)[0] == 0xCAFEBABE:  # fat: patch every slice
    for i in range(struct.unpack_from(">I", b, 4)[0]):
        patch(struct.unpack_from(">IIIII", b, 8 + 20 * i)[2])
else:
    patch(0)
open(dst, "wb").write(b)
PY
  chmod 755 "$1"
}
stop() { timeout 60 darling shutdown </dev/null >/dev/null 2>&1 || true; }
boot() { timeout 120 darling shell true </dev/null >/dev/null 2>&1; }

case "${1:-}" in
env)
  SHIM=${2:?shim}; DIR=${3:?dir}
  mkdir -p "$DIR"
  install -m 755 "$SHIM" "$DIR/libc++.1.dylib"
  copy_renamed "$DIR/libc++.D.dylib"
  echo "DYLD_LIBRARY_PATH=/Volumes/SystemRoot$(cd "$DIR" && pwd)"
  ;;
prefix)
  SHIM=${2:?shim}
  [ -d "$PREFIX" ] || boot
  stop
  mkdir -p "$PREFIX/usr/lib"
  copy_renamed "$PREFIX/usr/lib/libc++.D.dylib"
  install -m 755 "$SHIM" "$PREFIX/usr/lib/libc++.1.dylib"
  boot
  timeout 60 darling shell /bin/sh -c 'sw_vers -productVersion' </dev/null >/dev/null || { echo "Darling no longer starts; run: $0 uninstall" >&2; exit 1; }
  echo "installed the std::filesystem shim into $PREFIX/usr/lib"
  ;;
uninstall)
  stop
  rm -f "$PREFIX/usr/lib/libc++.1.dylib" "$PREFIX/usr/lib/libc++.D.dylib"
  boot
  echo "uninstalled"
  ;;
*) sed -n '2,20p' "$0" >&2; exit 2 ;;
esac
