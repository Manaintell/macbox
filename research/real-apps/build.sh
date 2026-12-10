#!/usr/bin/env bash
# build.sh - build the real-apps corpus on a Mac with Apple's Command Line Tools only
# (macOS SDK, clang, swiftc, SwiftPM; no xcodebuild, no ibtool, no momc).
# Every binary is x86_64, deployment target macOS 13. GUI apps are wrapped in .app bundles.
#
# Usage: research/real-apps/build.sh [OUT_DIR]       (default: $TMPDIR/realapps/out)
# Writes, next to this script:
#   data/build-matrix.tsv          app, kind, ok, seconds, size, command
#   data/otool/<app>.txt           otool -L of the main executable
#   data/imports/<app>.tsv         dyld_info -imports as "<library>\t<symbol>\t<weak 0|1>" lines
#   data/selectors/<app>.txt       Objective-C selectors sent and not implemented by the app
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
APPS=$HERE/apps
OUT=${1:-${TMPDIR:-/tmp}/realapps/out}
mkdir -p "$OUT" "$HERE/data/otool" "$HERE/data/imports"
export CLANG_MODULE_CACHE_PATH=${CLANG_MODULE_CACHE_PATH:-${TMPDIR:-/tmp}/realapps/modcache}
mkdir -p "$CLANG_MODULE_CACHE_PATH"
SDK=$(xcrun --show-sdk-path)
TGT=x86_64-apple-macos13
CFLAGS=(-target "$TGT" -isysroot "$SDK" -O1 -g0)
MATRIX=$HERE/data/build-matrix.tsv
# ONLY=<regex> builds a subset and appends to the matrix (e.g. ONLY=06 for the SwiftPM step,
# which has to run outside a restrictive Seatbelt sandbox; see below).
want() { [[ "$1" =~ ${ONLY:-.} ]]; }
[ -n "${ONLY:-}" ] || printf 'app\tkind\tbuild\tseconds\tbytes\tcommand\n' >"$MATRIX"

now() { python3 -c 'import time; print(time.time())'; }

bundle() { # bundle <app-dir> <exe> <bundle-id> <name> [extra-plist-xml]
  local app=$1 exe=$2 id=$3 name=$4 extra=${5:-}
  rm -rf "$app"; mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  mv "$exe" "$app/Contents/MacOS/$name"
  cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>$name</string>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleName</key><string>$name</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSHighResolutionCapable</key><true/>
$extra
</dict>
</plist>
EOF
  printf 'APPL????' >"$app/Contents/PkgInfo"
}

record() { # record <app> <kind> <rc> <t0> <exe-path> <command>
  local app=$1 kind=$2 rc=$3 t0=$4 exe=$5 cmd=$6 secs bytes=0
  secs=$(python3 -c "import time; print(f'{time.time()-$t0:.1f}')")
  if [ "$rc" = 0 ] && [ -f "$exe" ]; then
    bytes=$(stat -f %z "$exe")
    otool -L "$exe" | tail -n +2 | sed 's/^[[:space:]]*//' >"$HERE/data/otool/$app.txt"
    # dyld_info prints "      0x0003  <symbol> [weak-import] (from <lib>)"; keep lib, symbol, weak flag
    xcrun dyld_info -imports "$exe" 2>/dev/null | awk '/\(from /{w=($0 ~ /\[weak-import\]/)?1:0;
        lib=$0; sub(/.*\(from /,"",lib); sub(/\).*/,"",lib); print lib "\t" $2 "\t" w}' | sort -u >"$HERE/data/imports/$app.tsv"
    # Objective-C selectors the binary sends to code outside itself (message sends are not
    # symbol imports, so dyld cannot catch a missing method; see e2b/check-selectors.py)
    mkdir -p "$HERE/data/selectors"
    python3 "$HERE/tools/objc-selrefs.py" "$exe" >"$HERE/data/selectors/$app.txt"
  fi
  printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$app" "$kind" "$([ "$rc" = 0 ] && echo ok || echo FAIL)" "$secs" "$bytes" "$cmd" >>"$MATRIX"
  echo "== $app: rc=$rc ${secs}s ${bytes}B"
}

cc_app() { # cc_app <app> <kind> <driver> <sources...> -- <flags...>
  local app=$1 kind=$2 drv=$3; shift 3
  local srcs=() flags=()
  while [ $# -gt 0 ] && [ "$1" != -- ]; do srcs+=("$APPS/$app/$1"); shift; done
  [ $# -gt 0 ] && shift
  flags=("$@")
  local exe="$OUT/$app/$app" t0; t0=$(now)
  mkdir -p "$OUT/$app"
  local cmd="xcrun $drv -target $TGT -isysroot \$SDK -O1 ${flags[*]} -o $app ${srcs[*]##*/}"
  xcrun "$drv" "${CFLAGS[@]}" "${flags[@]}" -o "$exe" "${srcs[@]}"
  record "$app" "$kind" $? "$t0" "$exe" "$cmd"
}

swift_app() { # swift_app <app> <kind> <sources...> -- <flags...>
  local app=$1 kind=$2; shift 2
  local srcs=() flags=()
  while [ $# -gt 0 ] && [ "$1" != -- ]; do srcs+=("$APPS/$app/$1"); shift; done
  [ $# -gt 0 ] && shift
  flags=("$@")
  local exe="$OUT/$app/$app" t0; t0=$(now)
  mkdir -p "$OUT/$app"
  local cmd="xcrun swiftc -target $TGT -sdk ${SDK##*/} -O ${flags[*]} -o $app ${srcs[*]##*/}"
  xcrun swiftc -target "$TGT" -sdk "$SDK" -O -module-cache-path "$CLANG_MODULE_CACHE_PATH" "${flags[@]}" -o "$exe" "${srcs[@]}"
  record "$app" "$kind" $? "$t0" "$exe" "$cmd"
}

finish_bundle() { # finish_bundle <app> <BundleName> [extra plist]
  local app=$1 name=$2 extra=${3:-}
  [ -f "$OUT/$app/$app" ] || return 0
  bundle "$OUT/$app/$name.app" "$OUT/$app/$app" "dev.macbox.realapps.$app" "$name" "$extra"
  echo "   bundled $OUT/$app/$name.app"
}

want 01-c-cli && cc_app 01-c-cli "C CLI (files, pthreads)" clang main.c -- -Wall
want 02-cpp-cli && cc_app 02-cpp-cli "C++17 CLI (std::thread, filesystem, regex)" clang++ main.cpp -- -std=c++17 -Wall
want 03-objc-foundation-cli && cc_app 03-objc-foundation-cli "ObjC Foundation CLI (JSON, GCD, blocks)" clang main.m -- -fobjc-arc -framework Foundation
want 04-objc-appkit-gui && cc_app 04-objc-appkit-gui "ObjC AppKit GUI (table, menu)" clang main.m -- -fobjc-arc -framework Cocoa
want 04-objc-appkit-gui && finish_bundle 04-objc-appkit-gui RealAppsObjC
want 05-swift-hello && swift_app 05-swift-hello "Swift CLI, stdlib only" main.swift
# SwiftPM: build in a scratch copy so .build stays out of the repo. Note: SwiftPM 6.4's build
# service writes files atomically through the per-user temporary-items directory, so inside a
# restrictive sandbox (e.g. an agent's Seatbelt profile) this step fails with EPERM; it was run
# unsandboxed, touching only this source tree and the output directory.
if want 06-swiftpm-cli; then
t0=$(now); rm -rf "$OUT/06-swiftpm-cli"; mkdir -p "$OUT/06-swiftpm-cli"; cp -R "$APPS/06-swiftpm-cli/" "$OUT/06-swiftpm-cli/src"
( cd "$OUT/06-swiftpm-cli/src" && xcrun swift build -c release --triple x86_64-apple-macosx13 \
    --disable-sandbox --disable-keychain --scratch-path "$OUT/06-swiftpm-cli/.build" 2>&1 | tail -3 )
rc=${PIPESTATUS[0]}
spm_exe="$OUT/06-swiftpm-cli/.build/out/Products/Release/SwiftPMCli"   # swift-build layout
[ -f "$spm_exe" ] || spm_exe="$OUT/06-swiftpm-cli/.build/x86_64-apple-macosx/release/SwiftPMCli"
[ -f "$spm_exe" ] && { cp "$spm_exe" "$OUT/06-swiftpm-cli/06-swiftpm-cli"; rc=0; } || rc=1
record 06-swiftpm-cli "SwiftPM CLI (Codable, async/await)" $rc "$t0" "$OUT/06-swiftpm-cli/06-swiftpm-cli" \
  "swift build -c release --triple x86_64-apple-macosx13 --disable-sandbox --disable-keychain"
fi
want 07-swift-appkit-gui && swift_app 07-swift-appkit-gui "Swift AppKit GUI (NSViewController, Auto Layout)" main.swift
want 07-swift-appkit-gui && finish_bundle 07-swift-appkit-gui RealAppsSwiftAppKit
# The macOS 27 SDK declares SwiftUI's @State as a macro whose plugin (SwiftUIMacros) ships only
# with Xcode, not with the Command Line Tools, so this app is built against the 26.5 SDK.
SDK26=$(dirname "$SDK")/MacOSX26.5.sdk
SDK_SAVE=$SDK; SDK=$SDK26
want 08-swiftui-counter && swift_app 08-swiftui-counter "SwiftUI (WindowGroup, @State, List, TextField)" CounterApp.swift -- -parse-as-library
SDK=$SDK_SAVE
want 08-swiftui-counter && finish_bundle 08-swiftui-counter RealAppsSwiftUICounter
want 09-swiftui-observable-nav && swift_app 09-swiftui-observable-nav "SwiftUI (@Observable, ObservableObject, NavigationStack)" ObservableNavApp.swift -- -parse-as-library
want 09-swiftui-observable-nav && finish_bundle 09-swiftui-observable-nav RealAppsSwiftUINav
want 10-swift-combine-timer && swift_app 10-swift-combine-timer "Swift CLI (Combine, Timer, RunLoop)" main.swift
want 11-objc-coregraphics-gui && cc_app 11-objc-coregraphics-gui "ObjC AppKit + CoreGraphics custom drawing" clang main.m -- -fobjc-arc -framework Cocoa
want 11-objc-coregraphics-gui && finish_bundle 11-objc-coregraphics-gui RealAppsCG
want 12-objc-plist-persist && cc_app 12-objc-plist-persist "ObjC CLI (NSUserDefaults, plist, NSKeyedArchiver)" clang main.m -- -fobjc-arc -framework Foundation
want 13-swift-coredata-cli && swift_app 13-swift-coredata-cli "Swift CLI (Core Data, SQLite store)" main.swift
want 14-objc-urlsession-cli && cc_app 14-objc-urlsession-cli "ObjC CLI (NSURLSession to local HTTP)" clang main.m -- -fobjc-arc -framework Foundation
want 15-swift-urlsession-cli && swift_app 15-swift-urlsession-cli "Swift CLI (URLSession async/await)" Main.swift -- -parse-as-library
want 16-objc-document-gui && cc_app 16-objc-document-gui "ObjC AppKit document-based, multi-window" clang main.m -- -fobjc-arc -framework Cocoa
want 16-objc-document-gui && finish_bundle 16-objc-document-gui RealAppsDocs '  <key>CFBundleDocumentTypes</key>
  <array><dict>
    <key>CFBundleTypeName</key><string>Plain Text</string>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>LSItemContentTypes</key><array><string>public.plain-text</string></array>
    <key>CFBundleTypeExtensions</key><array><string>txt</string></array>
    <key>NSDocumentClass</key><string>TextDocument</string>
  </dict></array>'

# Variants of the Objective-C CLIs built with clang's constant-literal emission turned off.
# Since macOS 11 deployment targets, clang compiles @[...], @{...} and @(n) into static
# NSConstantArray / NSConstantDictionary / NSConstant*Number objects, classes that Darling's
# Foundation/CoreFoundation do not have (dyld: Symbol not found: _OBJC_CLASS_$_NSConstantArray).
NOLIT=(-fno-constant-nsarray-literals -fno-constant-nsdictionary-literals -fno-constant-nsnumber-literals)
for a in 03-objc-foundation-cli 12-objc-plist-persist 14-objc-urlsession-cli; do
  want "$a-nolit" || continue
  mkdir -p "$OUT/$a-nolit"
  t0=$(now); xcrun clang "${CFLAGS[@]}" -fobjc-arc "${NOLIT[@]}" -framework Foundation -o "$OUT/$a-nolit/$a-nolit" "$APPS/$a/main.m" 2>/dev/null
  record "$a-nolit" "variant of $a: constant literals off" $? "$t0" "$OUT/$a-nolit/$a-nolit" "same as $a plus ${NOLIT[*]}"
done

# arm64-only and universal builds of 01-c-cli: what Apple-silicon-only builds look like to Darling
for v in arm64 universal; do
  want "01-c-cli-$v" || continue
  mkdir -p "$OUT/01-c-cli-$v"; t0=$(now)
  if [ $v = arm64 ]; then archs=(-target arm64-apple-macos13); else archs=(-arch x86_64 -arch arm64 -mmacosx-version-min=13); fi
  xcrun clang "${archs[@]}" -isysroot "$SDK" -O1 -o "$OUT/01-c-cli-$v/01-c-cli-$v" "$APPS/01-c-cli/main.c"
  rc=$?; secs=$(python3 -c "import time; print(f'{time.time()-$t0:.1f}')")
  printf '%s\t%s\t%s\t%s\t%s\t%s\n' "01-c-cli-$v" "variant of 01-c-cli: $v" "$([ $rc = 0 ] && echo ok || echo FAIL)" "$secs" \
    "$(stat -f %z "$OUT/01-c-cli-$v/01-c-cli-$v")" "clang ${archs[*]} main.c" >>"$MATRIX"
done

# keep the header and the newest row per app
[ -n "${ONLY:-}" ] && python3 -c 'import sys; L=open(sys.argv[1]).read().splitlines(); d={}
for l in L[1:]: d[l.split("\t")[0]]=l
open(sys.argv[1],"w").write("\n".join([L[0]]+[d[k] for k in sorted(d)])+"\n")' "$MATRIX"
echo; column -t -s $'\t' "$MATRIX" | cut -c1-160
