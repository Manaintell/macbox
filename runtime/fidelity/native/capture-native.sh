#!/usr/bin/env bash
# capture-native.sh - build the fidelity test apps with the real macOS SDK and render reference
# PNGs of their windows offscreen (no screen-recording permission needed).
#
#   capture-native.sh [OUT_DIR]        (default: runtime/fidelity/reference)
#
# Needs a Mac with the Command Line Tools (clang + MacOSX.sdk) and a logged-in GUI session
# (the apps open real windows for ~2 s each). Every app is rendered in the light and the dark
# appearance. Output per app/appearance: <app>-<light|dark>.png and .json (see
# harness/fidelity_capture.m). The window is rendered at 1x into an sRGB bitmap, so it compares
# pixel-for-pixel with an Xvfb grab.
#
# Only images of these test apps as drawn by the OS end up in the repo - no Apple binaries,
# fonts or image assets are copied.
set -euo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
REPO=$(cd "$HERE/../.." && pwd)
OUT=${1:-$HERE/reference}
BUILD=${FIDELITY_BUILD_DIR:-${TMPDIR:-/tmp}/fidelity-native-build}
mkdir -p "$OUT" "$BUILD"

# name=source  (sources are shared verbatim with the Linux build in linux/run-linux.sh)
APPS=(
  "notes=$REPO/examples/darling-notes/NotesApp.m"
  "appkit_window=$REPO/runtime/tests/darwin-bins/appkit_window.m"
  "buttons=$HERE/apps/gallery_buttons.m"
  "text=$HERE/apps/gallery_text.m"
  "toggles=$HERE/apps/gallery_toggles.m"
  "fonts=$HERE/apps/gallery_fonts.m"
)
APPEARANCES=${FIDELITY_APPEARANCES:-"light dark"}

for entry in "${APPS[@]}"; do
  name=${entry%%=*}; src=${entry#*=}
  bin="$BUILD/$name"
  clang -fobjc-arc -O0 -w -DFIDELITY_NATIVE_RENDER -I"$HERE/apps" -framework AppKit \
    -o "$bin" "$src" "$HERE/harness/fidelity_capture.m"
  for ap in $APPEARANCES; do
    base="$OUT/$name-$ap"
    rm -f "$base.png" "$base.json"
    # appkit_window quits by itself after MACBOX_HOLD_SECONDS; keep it alive past the capture.
    FIDELITY_OUT="$base" FIDELITY_EXIT=1 FIDELITY_APPEARANCE="$ap" MACBOX_HOLD_SECONDS=30 \
      perl -e 'alarm shift; exec @ARGV' 30 "$bin" >"$BUILD/$name-$ap.log" 2>&1 || true
    if [[ -f "$base.png" ]]; then
      echo "ok   $name-$ap $(sips -g pixelWidth -g pixelHeight "$base.png" 2>/dev/null | awk '/pixel/{printf "%s ", $2}')"
    else
      echo "FAIL $name-$ap (see $BUILD/$name-$ap.log)"; tail -5 "$BUILD/$name-$ap.log"
    fi
  done
done
# Host settings that affect the reference (recorded next to the PNGs).
{
  echo "macos=$(sw_vers -productVersion) build=$(sw_vers -buildVersion)"
  echo "AppleAccentColor=$(defaults read -g AppleAccentColor 2>/dev/null || echo default-blue)"
  echo "AppleHighlightColor=$(defaults read -g AppleHighlightColor 2>/dev/null || echo default)"
  echo "AppleInterfaceStyle(host)=$(defaults read -g AppleInterfaceStyle 2>/dev/null || echo Light)"
  echo "increaseContrast=$(defaults read com.apple.universalaccess increaseContrast 2>/dev/null || echo 0)"
  echo "reduceTransparency=$(defaults read com.apple.universalaccess reduceTransparency 2>/dev/null || echo 0)"
} >"$OUT/HOST.txt"
cat "$OUT/HOST.txt"
