#!/usr/bin/env python3
"""macbox-sim-retag.py - TEST-BUILD-ONLY transform: make x86_64 iOS-simulator Mach-O binaries
loadable by Darling's dyld by retagging them as Mac Catalyst.

    macbox-sim-retag.py [--check] [--dry-run] <file-or-.app-dir>...

Why: an iOS-simulator build carries LC_BUILD_VERSION platform 7 (IOSSIMULATOR). Darling's dyld
(Apple dyld) refuses it outside a simulator runtime: "dyld: attempt to run simulator program
outside simulator (DYLD_ROOT_PATH not set)", and with DYLD_ROOT_PATH set it wants every dependency
built for iOS-sim. Mac Catalyst (platform 6, MACCATALYST) is the platform under which a macOS
process may load iOS-API frameworks from /System/iOSSupport plus ordinary macOS dylibs - exactly
the shape of Darling's UIKit. The two ABIs are the same for x86_64 (same calling convention,
same Objective-C runtime ABI); what differs is the platform tag and the SDK the code was linked
against.

What it does, per Mach-O (thin, or each slice of a fat file), only for CPU_TYPE_X86_64:
  * LC_BUILD_VERSION with platform 7 -> platform 6; minos/sdk are kept (iOS versions are what
    Catalyst binaries carry).
  * LC_VERSION_MIN_IPHONEOS (old simulator binaries; the simulator was identified by arch) ->
    LC_VERSION_MIN_MACOSX 10.15 (same 16-byte layout; there is no in-place Catalyst encoding).
  Other slices (arm64 device/simulator) and every other byte are left alone. Already-retagged
  files are reported and not touched (idempotent). Files are modified in place: run it on a copy
  (run-uikit-app.sh copies the bundle first).

Consequences, deliberately accepted for test builds only:
  * Any code signature (LC_CODE_SIGNATURE) no longer matches. xtool/SwiftPM simulator builds are
    ad-hoc signed or unsigned and Darling does not enforce signatures; never ship the output.
  * The binary still references iOS install names (/System/Library/Frameworks/UIKit.framework/
    UIKit); install-uikit.sh provides a re-export stub at that path.

Exit status: 0 ok (or --check: all x86_64 slices loadable), 1 usage/IO error, 2 --check found
platform-7 slices.
"""
import os
import struct
import sys

FAT_MAGIC, FAT_MAGIC_64 = 0xCAFEBABE, 0xCAFEBABF
MH_MAGIC_64 = 0xFEEDFACF
CPU_TYPE_X86_64 = 0x01000007
LC_BUILD_VERSION = 0x32
LC_VERSION_MIN_MACOSX = 0x24
LC_VERSION_MIN_IPHONEOS = 0x25
LC_CODE_SIGNATURE = 0x1D
PLATFORMS = {1: 'macos', 2: 'ios', 3: 'tvos', 4: 'watchos', 5: 'bridgeos', 6: 'maccatalyst',
             7: 'iossimulator', 8: 'tvossimulator', 9: 'watchossimulator', 10: 'driverkit'}


def slices(b):
    magic = struct.unpack_from('>I', b, 0)[0]
    if magic in (FAT_MAGIC, FAT_MAGIC_64):
        n = struct.unpack_from('>I', b, 4)[0]
        for i in range(n):
            if magic == FAT_MAGIC:
                cpu, _sub, off, _size, _align = struct.unpack_from('>iiIII', b, 8 + 20 * i)
            else:
                cpu, _sub, off, _size, _align, _r = struct.unpack_from('>iiQQII', b, 8 + 32 * i)
            yield cpu & 0xFFFFFFFF, off
    elif struct.unpack_from('<I', b, 0)[0] == MH_MAGIC_64:
        yield struct.unpack_from('<I', b, 4)[0], 0


def is_macho(path):
    try:
        with open(path, 'rb') as f:
            h = f.read(4)
    except OSError:
        return False
    if len(h) < 4:
        return False
    return struct.unpack('>I', h)[0] in (FAT_MAGIC, FAT_MAGIC_64) or struct.unpack('<I', h)[0] in (MH_MAGIC_64, 0xFEEDFACE)


def process(path, write, report):
    b = bytearray(open(path, 'rb').read())
    changed, sim = 0, 0
    for cpu, base in slices(b):
        if cpu != CPU_TYPE_X86_64:
            continue
        if struct.unpack_from('<I', b, base)[0] != MH_MAGIC_64:
            continue
        ncmds = struct.unpack_from('<I', b, base + 16)[0]
        off = base + 32
        signed = False
        for _ in range(ncmds):
            cmd, size = struct.unpack_from('<II', b, off)
            if cmd == LC_BUILD_VERSION:
                plat = struct.unpack_from('<I', b, off + 8)[0]
                if plat == 7:
                    sim += 1
                    report(f'{path}: x86_64 LC_BUILD_VERSION platform 7 (iossimulator) -> 6 (maccatalyst)')
                    struct.pack_into('<I', b, off + 8, 6)
                    changed += 1
                else:
                    report(f'{path}: x86_64 LC_BUILD_VERSION platform {plat} ({PLATFORMS.get(plat, "?")}), unchanged')
            elif cmd == LC_VERSION_MIN_IPHONEOS:
                sim += 1
                report(f'{path}: x86_64 LC_VERSION_MIN_IPHONEOS -> LC_VERSION_MIN_MACOSX 10.15')
                struct.pack_into('<III', b, off, LC_VERSION_MIN_MACOSX, size, 10 << 16 | 15 << 8)
                changed += 1
            elif cmd == LC_CODE_SIGNATURE:
                signed = True
            off += size
        if signed and changed:
            report(f'{path}: note: has LC_CODE_SIGNATURE; the signature is now invalid (test builds only)')
    if changed and write:
        tmp = path + '.retag-tmp'
        with open(tmp, 'wb') as f:
            f.write(b)
        os.chmod(tmp, os.stat(path).st_mode)
        os.replace(tmp, path)
    return changed, sim


def main(argv):
    check = '--check' in argv
    dry = '--dry-run' in argv or check
    paths = [a for a in argv if not a.startswith('--')]
    if not paths:
        print(__doc__, file=sys.stderr)
        return 1
    files = []
    for p in paths:
        if os.path.isdir(p):
            for root, _dirs, names in os.walk(p):
                for n in sorted(names):
                    fp = os.path.join(root, n)
                    if not os.path.islink(fp) and is_macho(fp):
                        files.append(fp)
        elif is_macho(p):
            files.append(p)
        else:
            print(f'{p}: not a Mach-O file', file=sys.stderr)
            return 1
    total_changed = total_sim = 0
    for f in files:
        c, s = process(f, not dry, print)
        total_changed += c
        total_sim += s
    verb = 'would retag' if dry else 'retagged'
    print(f'{len(files)} Mach-O file(s), {verb} {total_changed} load command(s)')
    if check and total_sim:
        return 2
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
