#!/usr/bin/env bash
# End-to-end test of the asset-catalog strategy under Darling (run inside a
# macbox-uikit E2B sandbox; see runtime/assets/README.md "Test results").
#
#   runtime/assets/tests/e2e.sh <out-dir>
#
# 1. builds car-extract (cargo) and the shim (runtime/scripts/mac-cc);
# 2. writes test catalogs with car-extract's own writer (no actool exists on Linux);
# 3. builds an AppKit and a UIKit test app whose only assets are in Assets.car;
# 4. runs each app in four modes and screenshots it:
#      0-car        Assets.car only (what Darling does today)
#      1-loose      + `car-extract extract` loose files (install-time conversion)
#      2-shim       + loose files + DYLD_INSERT_LIBRARIES=libmacbox_assets.dylib
#      3-shim-dark  as 2-shim with MACBOX_APPEARANCE=dark
#    and prints the PROBE lines (lookups, colours) of every run.
set -uo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)            # repository root (runtime/assets/tests -> .)
OUT=${1:-$HOME/assets-e2e}
GUI=${MACBOX_GUI_DIR:-/opt/macbox/runtime/gui}
UIKIT=${MACBOX_UIKIT_DIR:-/opt/macbox/runtime/uikit}
DL=/usr/libexec/darling
export DISPLAY=${DISPLAY:-:99}
mkdir -p "$OUT"/shots "$OUT"/logs
W=$OUT/work; rm -rf "$W"; mkdir -p "$W"
say() { printf '\n=== %s\n' "$*"; }

say "darling: CoreUI / AppKit / UIKit asset-catalog entry points"
for f in "$DL/System/Library/PrivateFrameworks/CoreUI.framework/Versions/A/CoreUI"; do
  ls -la "$f" 2>&1 | sed 's/^/  /'
done
NM=$(command -v llvm-nm-18 || command -v llvm-nm || echo nm)
for fw in AppKit:"$DL/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit" UIKit:"$HOME/uikit-out/UIKit.framework/Versions/A/UIKit"; do
  n=${fw%%:*}; p=${fw#*:}
  [ -e "$p" ] || { echo "  $n: $p missing"; continue; }
  echo "  $n selectors: $($NM -U "$p" 2>/dev/null | grep -oE '[-+]\[(NSImage|NSColor|UIImage|UIColor) (imageNamed|colorNamed)[^]]*\]' | sort -u | tr '\n' ' ')"
done

say "build car-extract"
if ! command -v cargo >/dev/null; then
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal >/dev/null 2>&1
  . "$HOME/.cargo/env"
fi
( cd "$ROOT/runtime/assets/car-extract" && cargo build --release 2>&1 | tail -2 )
CE=$ROOT/runtime/assets/car-extract/target/release/car-extract
"$CE" 2>&1 | head -1

say "build shim with runtime/scripts/mac-cc"
SHIM=$W/libmacbox_assets.dylib
"$ROOT/runtime/scripts/mac-cc" -dynamiclib -fno-objc-arc -framework Foundation -install_name @rpath/libmacbox_assets.dylib \
  -o "$SHIM" "$ROOT/runtime/assets/shim/macbox_assets_shim.m" && ls -la "$SHIM"

say "test catalogs (car-extract writer)"
"$CE" fixtures "$W/fx"
"$CE" build "$W/fx/spec-macos.json" "$W/mac.car"
"$CE" build "$W/fx/spec-ios.json" "$W/ios.car"
"$CE" info "$W/ios.car" | grep -c '"AssetType"' | sed 's/^/  renditions in ios.car: /'

say "build test apps"
BUILD=$UIKIT/build-app.sh
"$BUILD" --bundle dev.macbox.assets.appkit -o "$W/AppKitAssets" "$HERE/apps/appkit_assets.m" | tail -1
"$BUILD" --bundle dev.macbox.assets.uikit -o "$W/UIKitAssets" "$HERE/apps/uikit_assets.m" | tail -1
[ -x "$W/AppKitAssets" ] && [ -x "$W/UIKitAssets.app/UIKitAssets" ] || { echo "e2e: test app build failed" >&2; exit 1; }
# AppKit app as a regular macOS bundle: Contents/{MacOS,Resources}
mk_mac_app() { # <exe> <app>
  rm -rf "$2"; mkdir -p "$2/Contents/MacOS" "$2/Contents/Resources"
  cp "$1" "$2/Contents/MacOS/AppKitAssets"
  cat > "$2/Contents/Info.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>AppKitAssets</string><key>CFBundleIdentifier</key><string>dev.macbox.assets.appkit</string>
<key>CFBundlePackageType</key><string>APPL</string><key>NSPrincipalClass</key><string>NSApplication</string></dict></plist>
PL
}

if ! xdpyinfo >/dev/null 2>&1; then
  setsid Xvfb "$DISPLAY" -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb.log 2>&1 &
  for _ in $(seq 1 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
fi
timeout 120 darling shell true </dev/null >/dev/null 2>&1
"$GUI/darling-fix-corecrypto.sh" </dev/null >/dev/null 2>&1 || true

# run <label> <exe-in-bundle> <env...>: launch under Darling, wait for a window, screenshot, kill.
run() {
  local label=$1 exe=$2; shift 2
  local log=$OUT/logs/$label.log envs="export MESA_SHADER_CACHE_DISABLE=true;"
  for e in "$@"; do envs="$envs export $e;"; done
  local before; before=$(xdotool search --onlyvisible --name '' 2>/dev/null | sort -u)
  setsid darling shell /bin/sh -c "$envs exec \"\$0\"" "/Volumes/SystemRoot$exe" </dev/null >"$log" 2>&1 &
  local wid="" t
  for t in $(seq 1 120); do
    wid=$(comm -13 <(echo "$before") <(xdotool search --onlyvisible --name '' 2>/dev/null | sort -u) | head -1)
    [ -n "$wid" ] && break; sleep 0.5
  done
  sleep 4
  if [ -n "$wid" ]; then "$GUI/gui-ctl.sh" screenshot "$OUT/shots/$label.png" "$wid" >/dev/null 2>&1 || import -window "$wid" "$OUT/shots/$label.png"; fi
  echo "--- $label (window ${wid:-NONE})"
  grep -E '^PROBE|macbox-assets:|Exception|unrecognized' "$log" | head -40
  pkill -f "$(basename "$exe")" 2>/dev/null; sleep 1
}

for kind in appkit uikit; do
  if [ $kind = appkit ]; then
    APP=$W/AppKitAssets.mac.app; mk_mac_app "$W/AppKitAssets" "$APP"; RES=$APP/Contents/Resources; EXE=$APP/Contents/MacOS/AppKitAssets; CAR=$W/mac.car; IDIOM=mac
  else
    APP=$W/UIKitAssets.app; RES=$APP; EXE=$APP/UIKitAssets; CAR=$W/ios.car; IDIOM=phone
  fi
  cp "$CAR" "$RES/Assets.car"
  say "$kind 0-car: Assets.car only"
  run "$kind-0-car" "$EXE"
  say "$kind install-time conversion: car-extract extract"
  "$CE" extract "$RES/Assets.car" "$RES" --primary-idiom $IDIOM
  ls "$RES" "$RES/macbox-assets" | sed 's/^/  /'
  run "$kind-1-loose" "$EXE"
  run "$kind-2-shim" "$EXE" "DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot$SHIM" MACBOX_ASSETS_DEBUG=1
  run "$kind-3-shim-dark" "$EXE" "DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot$SHIM" MACBOX_ASSETS_DEBUG=1 MACBOX_APPEARANCE=dark
done
say "done: $OUT"
ls -la "$OUT/shots"
