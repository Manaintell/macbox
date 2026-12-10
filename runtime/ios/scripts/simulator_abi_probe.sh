#!/bin/bash
# simulator_abi_probe.sh <darling-tag-checkout> <uikit-src-dir> <out-dir> <runtime/gui dir>
# Question: will Darling's dyld load a Mach-O whose load commands look like an iOS-simulator
# x86_64 app (what `xtool dev build --triple x86_64-apple-ios-simulator` would emit)?
#  - LC_BUILD_VERSION platform IOSSIMULATOR (7) instead of MACOS (1)
#  - UIKit referenced at the iOS SDK install name /System/Library/Frameworks/UIKit.framework/UIKit
# We emulate that with our own binaries (no Apple SDK): a re-export stub dylib carrying the iOS
# install name, and the uikit_tap app linked with -platform_version ios-simulator.
set -u
DT=$1; U=$2; OUT=$3; G=$4; HERE=$(cd "$(dirname "$0")/.." && pwd)
DL=/usr/libexec/darling; LD=$(command -v ld64.lld || echo /usr/lib/llvm-18/bin/ld64.lld)
SDK=$DT/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk
RES=$(clang -print-resource-dir)/include
mkdir -p "$OUT/sim"
# 1) stub UIKit with the iOS-SDK install name, re-exporting the iOSSupport UIKit
echo 'int macbox_uikit_ios_path_stub;' > "$OUT/sim/stub.c"
clang -target x86_64-apple-macos11.0 -c "$OUT/sim/stub.c" -o "$OUT/sim/stub.o"
mkdir -p "$OUT/sim/UIKit.framework"
$LD -dylib -arch x86_64 -platform_version macos 11.0 11.0 -syslibroot $DL \
  -install_name /System/Library/Frameworks/UIKit.framework/UIKit \
  -reexport_library "$OUT/fw/UIKit.framework/Versions/A/UIKit" -o "$OUT/sim/UIKit.framework/UIKit" "$OUT/sim/stub.o" -lSystem 2>&1 | head
# 2) the app: objects compiled for the simulator triple first; fall back to macOS objects
CF="-nostdinc -isystem $RES -I$SDK/usr/include -I$DT/framework-include -I$DT/framework-private-include -I$U/include \
 -DDARLING -D__APPLE__ -D__DYNAMIC__ -D__MACH__ -D_DARWIN_C_SOURCE -DDARWIN -fobjc-arc -fblocks -O1 -w"
# (a) do Darling's headers compile for the simulator triple at all? (object not used further,
#     because ld64.lld also refuses to mix an iOS-Simulator object into a macOS link)
echo "-- compile uikit_tap.m with -target x86_64-apple-ios14.0-simulator"
clang -target x86_64-apple-ios14.0-simulator $CF -c "$HERE/apps/uikit_tap.m" -o "$OUT/sim/tap_simtarget.o" 2> "$OUT/sim/cc.err" \
  && echo "   ok" || grep -m3 error: "$OUT/sim/cc.err"
clang -target x86_64-apple-macos11.0 $CF -c "$HERE/apps/uikit_tap.m" -o "$OUT/sim/tap.o"
# second sysroot so ld64.lld can resolve the stub's re-export by its install name
mkdir -p "$OUT/sim/root/System/iOSSupport/System/Library/Frameworks"
cp -a "$OUT/fw/UIKit.framework" "$OUT/sim/root/System/iOSSupport/System/Library/Frameworks/"
# ld64.lld refuses to link a -platform_version ios-simulator executable against Darling's
# macOS-platform dylibs ("has platform macOS, which is different from target platform iOS
# Simulator"); a real simulator build links against the iPhoneSimulator SDK's .tbd stubs instead.
# So: link as macOS against the iOS-install-name stub, then rewrite LC_BUILD_VERSION.platform
# 1 (MACOS) -> 7 (IOSSIMULATOR), minos 14.0, which is what the loader would see.
echo "-- link (macOS platform) against the iOS-install-name UIKit stub"
$LD -execute -arch x86_64 -platform_version macos 11.0 11.0 -syslibroot $DL -syslibroot "$OUT/sim/root" -F/System/Library/Frameworks -L/usr/lib \
  -o "$OUT/sim/uikit_tap_sim" "$OUT/sim/tap.o" "$OUT/sim/UIKit.framework/UIKit" -framework Foundation -framework CoreFoundation \
  -lobjc -lSystem 2>&1 | head
python3 - "$OUT/sim/uikit_tap_sim" <<'PYX'
import struct, sys
b = bytearray(open(sys.argv[1], 'rb').read())
assert struct.unpack_from('<I', b, 0)[0] == 0xfeedfacf
ncmds = struct.unpack_from('<I', b, 16)[0]; off = 32; n = 0
for _ in range(ncmds):
    cmd, cs = struct.unpack_from('<II', b, off)
    if cmd == 0x32:  # LC_BUILD_VERSION: platform, minos (xxxx.yy.zz), sdk
        struct.pack_into('<III', b, off + 8, 7, 14 << 16, 14 << 16); n += 1
    off += cs
open(sys.argv[1], 'wb').write(b); print('patched LC_BUILD_VERSION ->', n)
PYX
llvm-otool-18 -l "$OUT/sim/uikit_tap_sim" | grep -A4 LC_BUILD_VERSION | head -5
llvm-otool-18 -L "$OUT/sim/uikit_tap_sim"
# 3) install the stub at /System/Library/Frameworks/UIKit.framework in the prefix overlay
timeout 60 darling shutdown </dev/null >/dev/null 2>&1 || true
mkdir -p "$HOME/.darling/System/Library/Frameworks"; rm -rf "$HOME/.darling/System/Library/Frameworks/UIKit.framework"
cp -a "$OUT/sim/UIKit.framework" "$HOME/.darling/System/Library/Frameworks/"
timeout 120 darling shell true </dev/null >/dev/null 2>&1
# 4) run it
export DISPLAY=${DISPLAY:-:99}
"$G/run-gui-app.sh" -w 60 -l /tmp/uikit_tap_sim.log "$OUT/sim/uikit_tap_sim" | tail -3
sleep 3; "$G/gui-ctl.sh" screenshot /tmp/sim-launched.png
"$G/gui-ctl.sh" windows
echo "-- log:"; cat /tmp/uikit_tap_sim.log | grep -v -E 'Fontconfig|convertFont'
# 5) same binary with DYLD_ROOT_PATH=/ (Apple's dyld then wants $DYLD_ROOT_PATH/usr/lib/dyld_sim)
echo "-- with DYLD_ROOT_PATH=/"
timeout 20 darling shell /bin/sh -c "DYLD_ROOT_PATH=/ exec /Volumes/SystemRoot$OUT/sim/uikit_tap_sim" </dev/null >/tmp/sim_root.log 2>&1
echo "rc=$?"; grep -v -E 'Fontconfig|convertFont' /tmp/sim_root.log | head -5
# 6) retag the platform to MACCATALYST (6): the loader-side workaround a runtime could apply
python3 - "$OUT/sim/uikit_tap_sim" "$OUT/sim/uikit_tap_catalyst" <<'PYX'
import struct, sys
b = bytearray(open(sys.argv[1], 'rb').read()); ncmds = struct.unpack_from('<I', b, 16)[0]; off = 32
for _ in range(ncmds):
    cmd, cs = struct.unpack_from('<II', b, off)
    if cmd == 0x32: struct.pack_into('<I', b, off + 8, 6)
    off += cs
open(sys.argv[2], 'wb').write(b); print('retagged platform 7 -> 6 (MACCATALYST)')
PYX
chmod +x "$OUT/sim/uikit_tap_catalyst"
pkill -f uikit_tap_sim 2>/dev/null
"$G/run-gui-app.sh" -w 60 -l /tmp/uikit_tap_catalyst.log "$OUT/sim/uikit_tap_catalyst" | tail -3
sleep 3; "$G/gui-ctl.sh" screenshot /tmp/catalyst-launched.png
echo "-- catalyst log:"; grep -v -E 'Fontconfig|convertFont' /tmp/uikit_tap_catalyst.log | tail -6
