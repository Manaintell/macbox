#!/usr/bin/env bash
# darling-fix-corecrypto.sh - make Security.framework loadable in the Darling
# v0.1.20260608 release debs (package version 0.1.20260609~noble).
#
# Problem (verified in E2B): Security.framework imports _ccdh_ccn_size, _ccdh_gp_n
# and _cczp_n "from libSystem", but the shipped /usr/lib/system/libcorecrypto.dylib
# does not export them, so dyld refuses to load Security (and anything that links it):
#   dlopen(/System/Library/Frameworks/Security.framework/Security, 2): Symbol not found: _ccdh_ccn_size
#     Referenced from: /System/Library/Frameworks/Security.framework/Security
#     Expected in: /usr/lib/libSystem.B.dylib
# A plain AppKit/Foundation program (demo/hello_appkit) does NOT need this fix: it shows its
# window with or without it (re-tested 2026-12-10 in a fresh sandbox). Programs that use
# Security (keychain, certificates, SecRandom...) do. After the fix, dlopen(Security) succeeds.
# Upstream darling-corecrypto implements all three as trivial getters
# (src/cczp.c: cczp_n, src/ccdh.c: ccdh_gp_n / ccdh_ccn_size), so the shipped
# binary is just out of sync with Security.
#
# Fix: install into the prefix's overlay upper layer (~/.darling) a small
# replacement /usr/lib/system/libcorecrypto.dylib that defines the 3 getters
# and re-exports the original (copied as libcorecrypt0.dylib with a patched
# LC_ID_DYLIB). Nothing under /usr/libexec/darling is modified; deleting the two
# files from ~/.darling/usr/lib/system undoes it. No Apple software is used:
# the shim is built from 3 lines of C with Ubuntu's clang-18 + ld64.lld.
#
# Side effect: on a prefix without the shim this runs `darling shutdown` (the overlay must be
# unmounted to add files), which stops every running Darling process, GUI apps included.
# Idempotent. Exits 0 if the fix is present or not needed.
set -euo pipefail

DARLING_ROOT=${DARLING_ROOT:-/usr/libexec/darling}
PREFIX=${DPREFIX:-$HOME/.darling}
ORIG=$DARLING_ROOT/usr/lib/system/libcorecrypto.dylib
DEST=$PREFIX/usr/lib/system
CLANG=$(command -v clang-18 || command -v clang)
NM=$(command -v llvm-nm-18 || command -v llvm-nm)
log() { echo "[fix-corecrypto] $*" >&2; }

# Start darling detached from our stdio. darlingserver inherits the caller's
# stdout/stderr; if those are pipes (E2B commands.run, `| tail`, $(...)), the
# caller never sees EOF and appears to hang forever.
darling_boot() { timeout 120 darling shell true </dev/null >/dev/null 2>&1; }
darling_stop() { timeout 60 darling shutdown </dev/null >/dev/null 2>&1 || true; }

if "$NM" -gUj "$ORIG" 2>/dev/null | grep -qx '_cczp_n'; then
  log "shipped libcorecrypto already exports _cczp_n; nothing to do"; exit 0
fi
if [ -f "$DEST/libcorecrypto.dylib" ] && "$NM" -gUj "$DEST/libcorecrypto.dylib" 2>/dev/null | grep -qx '_cczp_n'; then
  log "shim already installed in $DEST"; exit 0
fi

[ -d "$PREFIX" ] || { log "creating prefix $PREFIX"; darling_boot; }

work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
# 1) copy of the original with its install name changed to libcorecrypt0 (same length,
#    so the LC_ID_DYLIB slot is rewritten in place; handles the fat x86_64+i386 file).
python3 - "$ORIG" "$work/libcorecrypt0.dylib" /usr/lib/system/libcorecrypt0.dylib <<'PY'
import struct, sys
src, dst, new = sys.argv[1], sys.argv[2], sys.argv[3].encode()
b = bytearray(open(src, 'rb').read())
def patch(base):
    magic = struct.unpack_from('<I', b, base)[0]
    hdr = {0xfeedfacf: 32, 0xfeedface: 28}[magic]
    ncmds = struct.unpack_from('<I', b, base + 16)[0]; off = base + hdr
    for _ in range(ncmds):
        cmd, cs = struct.unpack_from('<II', b, off)
        if cmd == 0xd:  # LC_ID_DYLIB
            so = struct.unpack_from('<I', b, off + 8)[0]; s = off + so
            assert len(new) < cs - so
            b[s:off + cs] = new + b'\0' * (cs - so - len(new))
        off += cs
if struct.unpack_from('>I', b, 0)[0] == 0xcafebabe:
    for i in range(struct.unpack_from('>I', b, 4)[0]):
        patch(struct.unpack_from('>IIIII', b, 8 + 20 * i)[2])
else:
    patch(0)
open(dst, 'wb').write(b)
PY
# 2) the shim. Layout per darling-corecrypto include/corecrypto/cczp.h: struct cczp starts
#    with `cc_size n`, and a ccdh gp is a cczp (CCDH_CONST_GP_T_ZP(gp) == (cczp_const_t)gp).
cat > "$work/shim.c" <<'C'
typedef unsigned long size_t;
#define EXPORT __attribute__((visibility("default")))
EXPORT size_t cczp_n(const void *zp)        { return *(const size_t *)zp; }
EXPORT size_t ccdh_gp_n(const void *gp)     { return *(const size_t *)gp; }
EXPORT size_t ccdh_ccn_size(const void *gp) { return (*(const size_t *)gp) * sizeof(unsigned long); }
C
"$CLANG" --target=x86_64-apple-macos11 -fuse-ld=lld -nostdlib -isysroot "$DARLING_ROOT" \
  -dynamiclib -install_name /usr/lib/system/libcorecrypto.dylib \
  -Wl,-reexport_library,"$work/libcorecrypt0.dylib" -o "$work/libcorecrypto.dylib" "$work/shim.c"

# 3) install into the overlay upper layer while the prefix is not mounted.
darling_stop
mkdir -p "$DEST"
cp "$work/libcorecrypt0.dylib" "$work/libcorecrypto.dylib" "$DEST/"
darling_boot
log "installed shim into $DEST (x86_64 only; i386 processes cannot load it)"
