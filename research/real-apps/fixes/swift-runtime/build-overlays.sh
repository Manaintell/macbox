#!/usr/bin/env bash
# build-overlays.sh - build macbox's clean-room Swift overlay stubs for Darling (x86_64).
#
# Runs on a Mac with the Command Line Tools (swiftc + macOS SDK). The sources in overlays/ are
# macbox's own code, written from the public Swift API; no Apple overlay source, .swiftinterface
# or binary is copied. The SDK is used only the way any app build uses it (headers, .tbd stubs).
#
# Output (default $TMPDIR/realapps/overlays): one x86_64 dylib per Swift overlay that Darling's
# release ships as a Git-LFS pointer and the swift.org runtime does not contain:
#   libswiftDarwin       stdout/stderr/stdin/errno + the __swift_FORCE_LOAD_$_* markers
#   libswiftObjectiveC   ObjCBool, Selector, NSZone, autoreleasepool, NSObject: Hashable
#   libswiftDispatch     DispatchTime/QoS/WorkItemFlags + common DispatchQueue methods
#   everything else      empty stub with the right install name, so a strong or weak load
#                        succeeds and a missing symbol is reported by name
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${1:-${TMPDIR:-/tmp}/realapps/overlays}
MC=${CLANG_MODULE_CACHE_PATH:-${TMPDIR:-/tmp}/realapps/modcache}
mkdir -p "$OUT" "$MC"
SDK=$(xcrun --show-sdk-path)
TGT=x86_64-apple-macos13
OBJ=$(mktemp -d "${TMPDIR:-/tmp}/overlays.XXXXXX")
trap 'rm -rf "$OBJ"' EXIT

swift_overlay() { # swift_overlay <Module> <extra link args...>
  local m=$1; shift
  xcrun swiftc -target "$TGT" -sdk "$SDK" -module-cache-path "$MC" -parse-as-library -O \
    -module-name "$m" -emit-library -enable-library-evolution \
    -Xfrontend -disable-implicit-concurrency-module-import \
    -Xfrontend -disable-implicit-string-processing-module-import \
    -Xfrontend -disable-all-autolinking \
    -L"$OUT" -lswiftCore -lobjc -Xcc -fmodule-map-file="$HERE/overlays/shims/module.modulemap" "$@" \
    -Xlinker -install_name -Xlinker "/usr/lib/swift/libswift$m.dylib" \
    -Xlinker -current_version -Xlinker 1.0.0 -Xlinker -compatibility_version -Xlinker 1.0.0 \
    -o "$OUT/libswift$m.dylib" "$HERE/overlays/$m.swift" 2>&1 | grep -v 'rpath\|CompatibilityPacks\|not using any symbols' || true
  test -f "$OUT/libswift$m.dylib"
  echo "built libswift$m.dylib ($(nm -gU "$OUT/libswift$m.dylib" | grep -c .) exports)"
}

xcrun clang -target "$TGT" -isysroot "$SDK" -c -o "$OBJ/force_load.o" "$HERE/overlays/force_load.c"
swift_overlay Darwin "$OBJ/force_load.o"
swift_overlay ObjectiveC -lswiftDarwin
swift_overlay Dispatch -lswiftDarwin -lswiftObjectiveC

# Empty stubs for the remaining names in Darling's /usr/lib/swift (those are Git-LFS pointers).
echo 'static int realapps_empty_overlay __attribute__((used));' >"$OBJ/empty.c"
for m in AVFoundation Accelerate AppKit CloudKit Compression Contacts CoreAudio CoreData \
         CoreFoundation CoreGraphics CoreImage CoreLocation CoreMedia CryptoTokenKit Foundation \
         GLKit GameplayKit IOKit Intents MapKit Metal MetalKit ModelIO NaturalLanguage Network \
         OpenCL Photos QuartzCore SafariServices SceneKit SpriteKit SwiftLang Vision XCTest XPC \
         os simd OSLog UniformTypeIdentifiers Spatial; do
  xcrun clang -target "$TGT" -isysroot "$SDK" -dynamiclib -o "$OUT/libswift$m.dylib" "$OBJ/empty.c" \
    -install_name "/usr/lib/swift/libswift$m.dylib" -current_version 1.0.0 -compatibility_version 1.0.0
done
echo "empty stubs: $(ls "$OUT" | wc -l | tr -d ' ') dylibs in $OUT"
