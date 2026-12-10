#!/usr/bin/env bash
# install-objc-literals.sh - make ObjC binaries that use constant literals load under Darling.
#
# Installs macbox's NSConstantArray/NSConstantDictionary (into CoreFoundation) and
# NSConstant{Integer,Double,Float}Number (into Foundation) without modifying /usr/libexec/darling:
# in the prefix's overlay upper layer ($DPREFIX or ~/.darling) it places
#   .../CoreFoundation.framework/Versions/A/CoreFoundatio0   copy of Darling's CoreFoundation, LC_ID_DYLIB
#   .../Foundation.framework/Versions/C/Foundatio0           and Foundation renamed in place (same length)
#   .../CoreFoundation, .../Foundation                       macbox shims: the new classes + LC_REEXPORT_DYLIB
#                                                            of the renamed originals
# Every image that links CoreFoundation/Foundation by install name loads the shim and reaches the
# original symbols through the re-export. The shims are x86_64-only (i386 processes would break).
# Side effect: runs `darling shutdown` (the overlay must be unmounted to add files).
# Usage: install-objc-literals.sh <dir with CoreFoundation and Foundation shims> | uninstall
set -euo pipefail
PREFIX=${DPREFIX:-$HOME/.darling}
ROOT=${DARLING_ROOT:-/usr/libexec/darling}
CF=System/Library/Frameworks/CoreFoundation.framework/Versions/A
FD=System/Library/Frameworks/Foundation.framework/Versions/C
stop() { timeout 60 darling shutdown </dev/null >/dev/null 2>&1 || true; }
boot() { timeout 120 darling shell true </dev/null >/dev/null 2>&1; }

rename_id() { # rename_id <src> <dst> <old install name> <new install name, same length>
  python3 - "$@" <<'PY'
import struct, sys
src, dst, old, new = sys.argv[1], sys.argv[2], sys.argv[3].encode(), sys.argv[4].encode()
assert len(old) == len(new)
b = bytearray(open(src, "rb").read())
def patch(base):
    magic = struct.unpack_from("<I", b, base)[0]
    assert magic in (0xFEEDFACE, 0xFEEDFACF), hex(magic)
    hdr = 28 if magic == 0xFEEDFACE else 32
    ncmds = struct.unpack_from("<I", b, base + 16)[0]
    off = base + hdr
    for _ in range(ncmds):
        cmd, size = struct.unpack_from("<II", b, off)
        if cmd == 0xD:  # LC_ID_DYLIB
            name_off = struct.unpack_from("<I", b, off + 8)[0]
            p = off + name_off
            assert b[p:p + len(old)] == old, b[p:p + len(old)]
            b[p:p + len(new)] = new
            return
        off += size
    raise SystemExit("no LC_ID_DYLIB")
if struct.unpack_from(">I", b, 0)[0] == 0xCAFEBABE:  # fat
    n = struct.unpack_from(">I", b, 4)[0]
    for i in range(n):
        patch(struct.unpack_from(">IIIII", b, 8 + 20 * i)[2])
else:
    patch(0)
open(dst, "wb").write(b)
PY
}

if [ "${1:-}" = uninstall ]; then
  stop
  rm -f "$PREFIX/$CF/CoreFoundation" "$PREFIX/$CF/CoreFoundatio0" "$PREFIX/$FD/Foundation" "$PREFIX/$FD/Foundatio0"
  boot; echo "uninstalled"; exit 0
fi
SHIMS=${1:?dir with the CoreFoundation and Foundation shims}
[ -d "$PREFIX" ] || boot
stop
mkdir -p "$PREFIX/$CF" "$PREFIX/$FD"
rename_id "$ROOT/$CF/CoreFoundation" "$PREFIX/$CF/CoreFoundatio0" "/$CF/CoreFoundation" "/$CF/CoreFoundatio0"
rename_id "$ROOT/$FD/Foundation" "$PREFIX/$FD/Foundatio0" "/$FD/Foundation" "/$FD/Foundatio0"
install -m 755 "$SHIMS/CoreFoundation" "$PREFIX/$CF/CoreFoundation"
install -m 755 "$SHIMS/Foundation" "$PREFIX/$FD/Foundation"
boot
timeout 60 darling shell /bin/sh -c 'sw_vers -productVersion' </dev/null || { echo "Darling no longer starts; run: $0 uninstall" >&2; exit 1; }
echo "installed ObjC constant-literal classes into $PREFIX/$CF and $PREFIX/$FD"
