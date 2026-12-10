#!/usr/bin/env bash
# build-mac.sh - build the libc++ std::filesystem shim (x86_64) on a Mac with the Command Line Tools.
#
# Output: OUT_DIR/libc++.1.dylib, a dylib whose install name is /usr/lib/libc++.1.dylib. It contains
# fs.cpp and re-exports /usr/lib/libc++.D.dylib, which install.sh points at Darling's original
# libc++.1.dylib. Apps that import std::__1::__fs::filesystem symbols from /usr/lib/libc++.1.dylib
# then find them in the shim and everything else in Darling's library.
#
# Why on a Mac: fs.cpp must be compiled against the same libc++ headers (class layouts, mangled
# names) as the apps it serves, i.e. the SDK's. Only the compiled shim goes to Darling; no SDK file
# is copied. mac-cc (Linux) has no C++ headers. See INTEGRATION.md for the Linux route.
#
# Usage: runtime/compat2/libcxxfs/build-mac.sh [OUT_DIR]   (default: ${TMPDIR:-/tmp}/macbox-libcxxfs)
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${1:-${TMPDIR:-/tmp}/macbox-libcxxfs}
mkdir -p "$OUT"
SDK=$(xcrun --show-sdk-path)
# Link against the SDK's libc++ under a temporary install name (ld refuses to link a dylib with its own
# install name), then: set the real install name, point the libc++ load command at
# /usr/lib/libc++.D.dylib and turn it into LC_REEXPORT_DYLIB. The re-exported library is Darling's
# libc++ under a different leaf name, so DYLD_LIBRARY_PATH (which matches leaf names) does not resolve
# it back to the shim. An absolute path serves both install routes: the prefix route puts the file
# there, and with DYLD_LIBRARY_PATH dyld finds the leaf name in the shim's directory first.
# (@loader_path does not work: Darling's dyld expands it from the requested path /usr/lib/..., not
# from the directory DYLD_LIBRARY_PATH found the shim in.)
xcrun clang++ -std=c++17 -target x86_64-apple-macos13 -isysroot "$SDK" -O2 -Wall -fvisibility-inlines-hidden \
  -dynamiclib -o "$OUT/libc++.1.dylib" "$HERE/fs.cpp" \
  -install_name /usr/lib/libc++.S.dylib -compatibility_version 1.0.0 -current_version 1700.0.0 \
  -Wl,-headerpad_max_install_names
xcrun install_name_tool -id /usr/lib/libc++.1.dylib "$OUT/libc++.1.dylib" 2>/dev/null
xcrun install_name_tool -change /usr/lib/libc++.1.dylib /usr/lib/libc++.D.dylib "$OUT/libc++.1.dylib" 2>/dev/null
python3 - "$OUT/libc++.1.dylib" <<'PY'
import struct, sys
p = sys.argv[1]
b = bytearray(open(p, "rb").read())
magic, cpu, sub, ftype, ncmds, size, flags = struct.unpack_from("<IiiIIII", b, 0)
assert magic == 0xFEEDFACF, hex(magic)
off, done = 32, False
for _ in range(ncmds):
    cmd, csize = struct.unpack_from("<II", b, off)
    if cmd == 0xC:  # LC_LOAD_DYLIB
        name_off = struct.unpack_from("<I", b, off + 8)[0]
        name = bytes(b[off + name_off:off + csize]).split(b"\0")[0]
        if name == b"/usr/lib/libc++.D.dylib":
            struct.pack_into("<I", b, off, 0x8000001F)  # LC_REEXPORT_DYLIB
            done = True
    off += csize
assert done, "libc++ load command not found"
struct.pack_into("<I", b, 24, flags & ~0x100000)  # clear MH_NO_REEXPORTED_DYLIBS
open(p, "wb").write(b)
PY
xcrun codesign -f -s - "$OUT/libc++.1.dylib" 2>/dev/null || true
xcrun otool -L "$OUT/libc++.1.dylib"
echo "built $OUT/libc++.1.dylib"
