#!/usr/bin/env python3
"""rename-install-name.py <src> <dst> <old install name> <new install name, same length>

Copies a Mach-O dylib (thin or fat) and rewrites its LC_ID_DYLIB in place. The new name must have the
same length as the old one, so no load command moves (same technique as
research/real-apps/fixes/objc-literals/install-objc-literals.sh)."""
import struct
import sys

src, dst, old, new = sys.argv[1], sys.argv[2], sys.argv[3].encode(), sys.argv[4].encode()
assert len(old) == len(new), "install names must have the same length"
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
            p = off + struct.unpack_from("<I", b, off + 8)[0]
            assert b[p:p + len(old)] == old, b[p:p + len(old)]
            b[p:p + len(new)] = new
            return
        off += size
    raise SystemExit("no LC_ID_DYLIB in " + src)


if struct.unpack_from(">I", b, 0)[0] == 0xCAFEBABE:
    for i in range(struct.unpack_from(">I", b, 4)[0]):
        patch(struct.unpack_from(">IIIII", b, 8 + 20 * i)[2])
else:
    patch(0)
open(dst, "wb").write(b)
