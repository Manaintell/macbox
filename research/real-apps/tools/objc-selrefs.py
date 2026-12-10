#!/usr/bin/env python3
"""objc-selrefs.py <thin x86_64 Mach-O> - print the Objective-C selectors a binary sends.

Reads __objc_selrefs (pointers into __objc_methname) and resolves each entry. Handles chained
fixups (DYLD_CHAINED_PTR_64 / _64_OFFSET: target in the low 36 bits) and plain pointers.
Selectors the binary also implements (local symbols "-[Class sel]" / "+[Class sel]", read with nm)
are dropped, so the output is "messages sent to code outside this binary".
"""
import re
import struct
import subprocess
import sys

path = sys.argv[1]
data = open(path, "rb").read()
magic, cputype, _, _, ncmds, _, _ = struct.unpack_from("<IiiIIII", data, 0)
assert magic == 0xFEEDFACF, "need a thin 64-bit Mach-O"
off, secs, base = 32, {}, None
for _ in range(ncmds):
    cmd, size = struct.unpack_from("<II", data, off)
    if cmd == 0x19:  # LC_SEGMENT_64
        segname = data[off + 8:off + 24].rstrip(b"\0").decode()
        vmaddr, vmsize, fileoff = struct.unpack_from("<QQQ", data, off + 24)
        if segname == "__TEXT":
            base = vmaddr
        nsects = struct.unpack_from("<I", data, off + 64)[0]
        for i in range(nsects):
            s = off + 72 + i * 80
            sect = data[s:s + 16].rstrip(b"\0").decode()
            addr, sz, foff = struct.unpack_from("<QQI", data, s + 32)
            secs[sect] = (addr, sz, foff)
    off += size
if "__objc_selrefs" not in secs:
    sys.exit(0)
maddr, msz, mfoff = secs["__objc_methname"]
saddr, ssz, sfoff = secs["__objc_selrefs"]
sent = set()
for i in range(0, ssz, 8):
    v = struct.unpack_from("<Q", data, sfoff + i)[0]
    t = v & 0xFFFFFFFFF
    if t < base:
        t += base
    if maddr <= t < maddr + msz:
        p = mfoff + (t - maddr)
        sent.add(data[p:data.index(b"\0", p)].decode())
nm = subprocess.run(["nm", path], capture_output=True, text=True).stdout
own = set(re.findall(r"[-+]\[\S+ ([^\]]+)\]", nm))
for s in sorted(sent - own):
    print(s)
