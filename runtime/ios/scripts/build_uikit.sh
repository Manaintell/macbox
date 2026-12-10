#!/bin/bash
# build_uikit.sh <darling-tag-checkout> <uikit-src-dir> <out-dir> [app.m ...]
#
# Builds Darling's UIKit (src/frameworks/UIKit: the 21 .m files of its CMakeLists.txt) plus
# runtime/ios/uikit-ext/*.m and the compat shim into UIKit.framework, then each app.m into a
# Mach-O x86_64 executable. Ubuntu clang-18 + ld64.lld only. Headers: Darling's own open SDK
# tree from <darling-tag-checkout> (scripts/setup_sdk.sh); libraries: the installed Darling
# dylibs under /usr/libexec/darling. No Apple SDK, Xcode or CLT is involved.
set -u
DT=$1; U=$2; OUT=$3; shift 3
HERE=$(cd "$(dirname "$0")/.." && pwd)
SDK=$DT/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk
DL=/usr/libexec/darling
LD=$(command -v ld64.lld || echo /usr/lib/llvm-18/bin/ld64.lld)
PLATFORM=${PLATFORM:-macos 11.0 11.0}   # e.g. PLATFORM="ios-simulator 14.0 14.0" for the loader experiment
mkdir -p "$OUT/obj"
# -DDARLING is needed by the headers themselves (libDER/DERItem.h guards a duplicate typedef on it).
# Mirrors darling src/CMakeLists.txt defines + SDK usr/include + framework-include.
RES=$(clang -print-resource-dir)/include
CF="-target x86_64-apple-macos11.0 -nostdinc -isystem $RES -I$SDK/usr/include -I$DT/framework-include -I$DT/framework-private-include \
 -DDARLING -D__APPLE__ -D__DYNAMIC__ -D__MACH__ -D_DARWIN_C_SOURCE -DDARWIN -DTARGET_OS_MAC=1 \
 -fobjc-arc -fblocks -O1 -w -fno-stack-check -fno-stack-protector"
# -syslibroot makes ld64.lld resolve libSystem/AppKit re-exports (/usr/lib/system/*) inside the Darling tree.
LDF="-arch x86_64 -platform_version $PLATFORM -syslibroot $DL -F/System/Library/Frameworks -L/usr/lib"
s=$(date +%s%N); fail=0; n=0
for f in "$U"/src/*.m "$HERE"/uikit-ext/*.m "$HERE"/compat/*.m; do
	o=$OUT/obj/$(basename "$f" .m).o; n=$((n+1))
	clang $CF -include "$HERE/compat/compat_darling_20260608.h" -I"$U/include" -I"$U/src" -c "$f" -o "$o" 2> "${o%.o}.err" \
		|| { fail=1; echo "COMPILE FAIL $f"; grep -m5 error: "${o%.o}.err"; }
done
echo "uikit compile: $n files, $(( ($(date +%s%N) - s) / 1000000 )) ms, fail=$fail"
FW=$OUT/fw/UIKit.framework; mkdir -p "$FW/Versions/A"
s=$(date +%s%N)
$LD -dylib $LDF -install_name /System/iOSSupport/System/Library/Frameworks/UIKit.framework/Versions/A/UIKit \
	-current_version 1.0 -compatibility_version 1.0 \
	-o "$FW/Versions/A/UIKit" "$OUT"/obj/*.o -framework Foundation -framework AppKit -framework CoreFoundation \
	-framework CoreGraphics -framework ImageIO -lobjc -lSystem 2>&1 | head -30
echo "uikit link: $(( ($(date +%s%N) - s) / 1000000 )) ms"
ln -sfn A "$FW/Versions/Current"; ln -sfn Versions/Current/UIKit "$FW/UIKit"
file "$FW/Versions/A/UIKit"; ls -la "$FW/Versions/A/UIKit"
for m in "$@"; do
	a=$(basename "$m" .m)
	clang $CF -I"$U/include" -c "$m" -o "$OUT/obj_$a.o" 2>&1 | head -20
	uik=""; grep -q 'UIKit/UIKit.h' "$m" && uik="$FW/Versions/A/UIKit"
	$LD -execute $LDF -o "$OUT/$a" "$OUT/obj_$a.o" $uik -framework AppKit -framework Foundation \
		-framework CoreFoundation -framework CoreGraphics -lobjc -lSystem 2>&1 | head -20
	file "$OUT/$a"
done
