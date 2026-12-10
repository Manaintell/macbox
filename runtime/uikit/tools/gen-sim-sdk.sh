#!/usr/bin/env bash
# gen-sim-sdk.sh <out-dir> - a link-only "iPhoneSimulator SDK" of .tbd stubs, generated from
# Darling's own binaries, so ld64.lld can link a real -platform_version ios-simulator executable.
#
# ld64.lld refuses to link an ios-simulator target against Darling's dylibs, which are tagged
# macOS ("has platform macOS, which is different from target platform iOS Simulator"). Apple's
# simulator SDK solves this with text stubs (.tbd) tagged x86_64-ios-simulator. This script writes
# the same kind of stubs (TAPI tbd v4) listing the exports of:
#   UIKit        $UIKIT_OUT/UIKit.framework (ours)          as /System/Library/Frameworks/UIKit.framework/UIKit
#   Foundation, CoreFoundation, CoreGraphics (Darling)      as /System/Library/Frameworks/X.framework/X
#   libobjc      /usr/lib/libobjc.A.dylib
#   libSystem    /usr/lib/libSystem.B.dylib (+ everything it re-exports from /usr/lib/system)
# The install names are the flat iOS ones a real simulator build records. Nothing from Apple is
# used: every stub is derived with llvm-nm from Darling binaries in /usr/libexec/darling.
set -euo pipefail
SDK=${1:?usage: gen-sim-sdk.sh <out-dir>}
OUT=${UIKIT_OUT:-$HOME/uikit-out}
DL=${DARLING_ROOT:-/usr/libexec/darling}
NM=$(command -v llvm-nm-18 || command -v llvm-nm)
TARGET=x86_64-ios-simulator
mkdir -p "$SDK"

exports() { # files... -> exported (defined, external) symbol names of the x86_64 slices
	for f in "$@"; do "$NM" -gUj --arch=x86_64 "$f" 2>/dev/null || "$NM" -gUj "$f"; done | grep -v '^$' | sort -u
}

tbd() { # out install-name files...
	local out=$1 name=$2; shift 2
	mkdir -p "$(dirname "$out")"
	exports "$@" | python3 -c '
import sys
target, name = sys.argv[1], sys.argv[2]
syms, classes, ivars, eh = [], [], [], []
for s in sys.stdin.read().split():
    if s.startswith("_OBJC_CLASS_$_"): classes.append(s[len("_OBJC_CLASS_$_"):])
    elif s.startswith("_OBJC_METACLASS_$_"): pass
    elif s.startswith("_OBJC_IVAR_$_"): ivars.append(s[len("_OBJC_IVAR_$_"):])
    elif s.startswith("_OBJC_EHTYPE_$_"): eh.append(s[len("_OBJC_EHTYPE_$_"):])
    else: syms.append(s)
q = lambda xs: "[ " + ", ".join("\x27%s\x27" % x for x in xs) + " ]"
print("--- !tapi-tbd")
print("tbd-version:     4")
print("targets:         [ %s ]" % target)
print("install-name:    \x27%s\x27" % name)
print("current-version: 1")
print("exports:")
print("  - targets:         [ %s ]" % target)
if syms: print("    symbols:         " + q(syms))
if classes: print("    objc-classes:    " + q(classes))
if ivars: print("    objc-ivars:      " + q(ivars))
if eh: print("    objc-eh-types:   " + q(eh))
print("...")
' "$TARGET" "$name" > "$out"
	echo "$out: $(grep -o "'" "$out" | wc -l | awk '{print $1/2}') names"
}

FW=/System/Library/Frameworks
tbd "$SDK$FW/UIKit.framework/UIKit.tbd" "$FW/UIKit.framework/UIKit" "$OUT/UIKit.framework/Versions/A/UIKit"
for f in Foundation CoreFoundation CoreGraphics; do
	bin=$(ls "$DL$FW/$f.framework/Versions/"*/"$f" | head -1)
	tbd "$SDK$FW/$f.framework/$f.tbd" "$FW/$f.framework/$f" "$bin"
done
tbd "$SDK/usr/lib/libobjc.tbd" /usr/lib/libobjc.A.dylib "$DL/usr/lib/libobjc.A.dylib"
tbd "$SDK/usr/lib/libSystem.tbd" /usr/lib/libSystem.B.dylib "$DL/usr/lib/libSystem.B.dylib" "$DL"/usr/lib/system/*.dylib
