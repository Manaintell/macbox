#!/usr/bin/env bash
# build-app.sh - compile UIKit app sources (Objective-C, UIKit/Foundation API) into a Mach-O for
# Darling, with Ubuntu clang-18 + ld64.lld, against the headers and UIKit.framework that
# build-uikit.sh produced.
#
#   build-app.sh [--sim] [--bundle ID] [--resource PATH]... -o <out> <file.m>... [-- extra clang flags]
#
#   (default)  macOS-target (Mac Catalyst-style) executable linking
#              /System/iOSSupport/.../UIKit.framework directly.
#   --sim      a genuine x86_64 iOS-simulator binary: objects compiled with
#              --target=x86_64-apple-ios17.0-simulator, linked with -platform_version ios-simulator
#              against the .tbd stub SDK from tools/gen-sim-sdk.sh (flat iOS install names, e.g.
#              /System/Library/Frameworks/UIKit.framework/UIKit). LC_BUILD_VERSION platform = 7.
#              Darling's dyld refuses such a binary until tools/macbox-sim-retag.py rewrites it
#              (run-uikit-app.sh does that on a copy at launch).
#   --bundle ID  also wrap the executable as a flat iOS .app (<out>.app/{Info.plist,<name>}).
#   --resource PATH  copy a file (or a directory's contents) into the .app root, where
#              [NSBundle mainBundle] and +[UIImage imageNamed:] find it (needs --bundle).
#   --plist FILE  merge FILE's keys into the bundle's Info.plist (needs --bundle). FILE is a plist
#              (XML or binary) whose top-level dict holds the extra keys, e.g. an Xcode project's
#              Info.plist with UIApplicationSceneManifest; its keys win over the generated ones
#              except CFBundleExecutable and MacboxTestBuild.
#
# Test-build marker (unconditional, as in runtime/sdk/README.md "Test-build marker"): every link
# adds the Mach-O section __TEXT,__macbox_test holding exactly the 21 bytes "MacboxTestBuild=true\n",
# and every --bundle Info.plist has <key>MacboxTestBuild</key><true/>. These binaries link against
# Darling's dylibs; publish tooling must refuse them.
# Env: UIKIT_OUT (default ~/uikit-out); LDEXTRA (extra ld64.lld flags, e.g. -fixup_chains).
set -euo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)   # resolve /usr/local/bin symlinks
OUT=${UIKIT_OUT:-$HOME/uikit-out}
DL=${DARLING_ROOT:-/usr/libexec/darling}
CLANG=$(command -v clang-18 || command -v clang)
LD=$(command -v ld64.lld || ls /usr/lib/llvm-*/bin/ld64.lld 2>/dev/null | sort -V | tail -1)
SIM=0; BUNDLE=""; EXE=""; SRCS=(); EXTRA=(); RESOURCES=(); PLISTS=()
while [ $# -gt 0 ]; do
	case "$1" in
		--sim) SIM=1; shift ;;
		--bundle) BUNDLE=$2; shift 2 ;;
		--resource) RESOURCES+=("$2"); shift 2 ;;
		--plist) PLISTS+=("$2"); shift 2 ;;
		-o) EXE=$2; shift 2 ;;
		--) shift; EXTRA=("$@"); break ;;
		*) SRCS+=("$1"); shift ;;
	esac
done
[ -n "$EXE" ] && [ ${#SRCS[@]} -gt 0 ] || { sed -n '2,28p' "$0"; exit 1; }
[ -f "$OUT/UIKit.framework/Versions/A/UIKit" ] || { echo "build-app: run build-uikit.sh first" >&2; exit 1; }
RES=$("$CLANG" -print-resource-dir)/include
COMMON="-nostdinc -isystem $RES -I$OUT/include -I$OUT/sdk/usr/include -I$OUT/sdk/framework-include \
 -I$OUT/sdk/framework-private-include -DDARLING -D__APPLE__ -D__DYNAMIC__ -D__MACH__ -D_DARWIN_C_SOURCE \
 -D_POSIX_C_SOURCE -DDARWIN -DPLATFORM_MacOSX -fobjc-arc -fblocks -O1 -Wno-everything"
mkdir -p "$(dirname "$EXE")"
MARKER=$(mktemp --suffix=.macbox_test)
printf 'MacboxTestBuild=true\n' > "$MARKER"   # exactly 21 bytes
objs=()
for m in "${SRCS[@]}"; do
	o=$(mktemp --suffix=.o)
	if [ $SIM = 1 ]; then
		# The SDK headers are macOS headers; TARGET_OS_* comes from clang's target, so keep
		# TARGET_OS_MAC=1 only (as an iOS-simulator build would) and let availability be lax.
		"$CLANG" --target=x86_64-apple-ios17.0-simulator $COMMON -DTARGET_OS_MAC=1 "${EXTRA[@]}" -c "$m" -o "$o"
	else
		"$CLANG" -target x86_64-apple-macos11.0 $COMMON -DTARGET_OS_MAC=1 "${EXTRA[@]}" -c "$m" -o "$o"
	fi
	objs+=("$o")
done
if [ $SIM = 1 ]; then
	SIMSDK=$OUT/sim-sdk
	# (re)generate the stubs when missing or older than the UIKit they describe: a rebuilt UIKit
	# with new classes would otherwise fail to link against stale stubs
	STUB=$(find "$SIMSDK" -path '*UIKit.framework/UIKit.tbd' 2>/dev/null | head -1 || true)
	if [ -z "$STUB" ] || [ "$OUT/UIKit.framework/Versions/A/UIKit" -nt "$STUB" ]; then
		"$HERE/tools/gen-sim-sdk.sh" "$SIMSDK" >&2
	fi
	"$LD" -execute -arch x86_64 -platform_version ios-simulator 17.0 17.0 -syslibroot "$SIMSDK" \
		-F/System/Library/Frameworks -L/usr/lib ${LDEXTRA:-} -sectcreate __TEXT __macbox_test "$MARKER" -o "$EXE" "${objs[@]}" \
		-framework UIKit -framework Foundation -framework CoreFoundation -framework CoreGraphics -lobjc -lSystem
else
	"$LD" -execute -arch x86_64 -platform_version macos 11.0 11.0 -syslibroot "$DL" \
		-F/System/Library/Frameworks -L/usr/lib ${LDEXTRA:-} -sectcreate __TEXT __macbox_test "$MARKER" -o "$EXE" "${objs[@]}" "$OUT/UIKit.framework/Versions/A/UIKit" \
		-framework AppKit -framework Foundation -framework CoreFoundation -framework CoreGraphics -lobjc -lSystem
fi
rm -f "${objs[@]}" "$MARKER"
if [ -n "$BUNDLE" ]; then
	name=$(basename "$EXE"); app=$EXE.app
	rm -rf "$app"; mkdir -p "$app"; cp "$EXE" "$app/$name"
	cat > "$app/Info.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>$name</string>
<key>CFBundleIdentifier</key><string>$BUNDLE</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleSupportedPlatforms</key><array><string>$([ $SIM = 1 ] && echo iPhoneSimulator || echo MacOSX)</string></array>
<key>UIDeviceFamily</key><array><integer>1</integer></array>
<key>MacboxTestBuild</key><true/>
</dict></plist>
PL
	for p in "${PLISTS[@]}"; do
		python3 - "$app/Info.plist" "$p" <<'PY'
import plistlib, sys
info = plistlib.load(open(sys.argv[1], 'rb'))
extra = plistlib.load(open(sys.argv[2], 'rb'))
keep = {k: info[k] for k in ('CFBundleExecutable', 'MacboxTestBuild')}
info.update(extra); info.update(keep)
import re
data = plistlib.dumps(info)
# keep the marker's one-line text form, which tools grep for
data = re.sub(rb'<key>MacboxTestBuild</key>\s*<true/>', b'<key>MacboxTestBuild</key><true/>', data)
open(sys.argv[1], 'wb').write(data)
PY
	done
	for r in "${RESOURCES[@]}"; do
		if [ -d "$r" ]; then cp -a "$r"/. "$app/"; else cp -a "$r" "$app/"; fi
	done
	echo "$app"
fi
echo "$EXE"
