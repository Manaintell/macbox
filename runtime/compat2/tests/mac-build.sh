#!/usr/bin/env bash
# mac-build.sh - the Mac (Command Line Tools) half of the compat2 tests. Builds, into OUT_DIR:
#   corpus/02-cpp-cli/02-cpp-cli, corpus/14-objc-urlsession-cli/14-objc-urlsession-cli,
#   corpus/04-objc-appkit-gui/RealAppsObjC.app, corpus/16-objc-document-gui/RealAppsDocs.app
#       research/real-apps apps 02/04/14/16 with Apple's SDK, the same flags as research/real-apps/build.sh
#       (x86_64, macOS 13). Written here so that research/real-apps/data is not touched.
#   literals/, compat/    research/real-apps Fix 2 and Fix 3 (their own build scripts)
#   libcxxfs/libc++.1.dylib   the std::filesystem shim (libcxxfs/build-mac.sh)
#   cxxfs_test            tests/cxxfs_test.cpp built like an app
#   expected/*.macos.txt  native macOS output of the four CLI tests (urlsession_test needs
#                         tests/httpserver.py on 127.0.0.1:8766 and network for https://example.com;
#                         run outside restrictive sandboxes: NSURLSession downloads need the user temp dir)
# Nothing from the SDK is copied; only binaries compiled from macbox sources are produced.
# Usage: runtime/compat2/tests/mac-build.sh OUT_DIR
# SPDX-License-Identifier: MIT OR Apache-2.0
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
C2=$(cd "$HERE/.." && pwd)
REAL=$(cd "$C2/../../research/real-apps" && pwd)
OUT=${1:?OUT_DIR}
mkdir -p "$OUT/corpus" "$OUT/expected"
export CLANG_MODULE_CACHE_PATH=${CLANG_MODULE_CACHE_PATH:-${TMPDIR:-/tmp}/compat2-modcache}
SDK=$(xcrun --show-sdk-path)
F=(-target x86_64-apple-macos13 -isysroot "$SDK" -O1 -g0)

bundle() { # bundle <app dir> <exe> <id> <name> [extra plist]
  local app=$1 exe=$2 id=$3 name=$4 extra=${5:-}
  rm -rf "$app"; mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"; cp "$exe" "$app/Contents/MacOS/$name"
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
$extra
</dict>
</plist>
EOF
  printf 'APPL????' >"$app/Contents/PkgInfo"
}

T=$OUT/tmp; mkdir -p "$T"
mkdir -p "$OUT/corpus/02-cpp-cli" "$OUT/corpus/14-objc-urlsession-cli" "$OUT/corpus/04-objc-appkit-gui" "$OUT/corpus/16-objc-document-gui"
xcrun clang++ "${F[@]}" -std=c++17 -Wall -o "$OUT/corpus/02-cpp-cli/02-cpp-cli" "$REAL/apps/02-cpp-cli/main.cpp"
xcrun clang "${F[@]}" -fobjc-arc -framework Foundation -o "$OUT/corpus/14-objc-urlsession-cli/14-objc-urlsession-cli" "$REAL/apps/14-objc-urlsession-cli/main.m" 2>/dev/null
xcrun clang "${F[@]}" -fobjc-arc -framework Cocoa -o "$T/04" "$REAL/apps/04-objc-appkit-gui/main.m"
xcrun clang "${F[@]}" -fobjc-arc -framework Cocoa -o "$T/16" "$REAL/apps/16-objc-document-gui/main.m"
bundle "$OUT/corpus/04-objc-appkit-gui/RealAppsObjC.app" "$T/04" dev.macbox.realapps.04-objc-appkit-gui RealAppsObjC
bundle "$OUT/corpus/16-objc-document-gui/RealAppsDocs.app" "$T/16" dev.macbox.realapps.16-objc-document-gui RealAppsDocs '  <key>CFBundleDocumentTypes</key>
  <array><dict>
    <key>CFBundleTypeName</key><string>Plain Text</string>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>LSItemContentTypes</key><array><string>public.plain-text</string></array>
    <key>CFBundleTypeExtensions</key><array><string>txt</string></array>
    <key>NSDocumentClass</key><string>TextDocument</string>
  </dict></array>'
bash "$REAL/fixes/objc-literals/build.sh" "$OUT/literals" >/dev/null
bash "$REAL/fixes/appkit-compat/build.sh" "$OUT/compat" >/dev/null
bash "$C2/libcxxfs/build-mac.sh" "$OUT/libcxxfs" >/dev/null
xcrun clang++ "${F[@]}" -std=c++17 -Wall -o "$OUT/cxxfs_test" "$HERE/cxxfs_test.cpp"

# expected output: the same test sources on this Mac's real frameworks
xcrun clang -fobjc-arc -framework Foundation -o "$T/foundation_fixes_test" "$HERE/foundation_fixes_test.m"
"$T/foundation_fixes_test" >"$OUT/expected/foundation_fixes_test.macos.txt"
TMPDIR=/tmp "$OUT/cxxfs_test" >"$OUT/expected/cxxfs_test.macos.txt"
xcrun clang -fobjc-arc -framework Foundation -o "$T/urlcomponents_test" "$HERE/urlcomponents_test.m"
"$T/urlcomponents_test" >"$OUT/expected/urlcomponents_test.macos.txt"
xcrun clang -fobjc-arc -framework Foundation -o "$T/urlsession_test" "$HERE/urlsession_test.m"
python3 "$HERE/httpserver.py" 8766 & SRV=$!
sleep 1
"$T/urlsession_test" 8766 --https 2>/dev/null >"$OUT/expected/urlsession_test.macos.txt" || true
kill $SRV 2>/dev/null || true
rm -rf "$T"
echo "built into $OUT; compare $OUT/expected with $HERE/expected"
