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
  "table=$HERE/apps/gallery_table.m"
  "tabs=$HERE/apps/gallery_tabs.m"
  "scroll=$HERE/apps/gallery_scroll.m"
  "alert=$HERE/apps/gallery_alert.m"
  "editing=$HERE/apps/gallery_editing.m"
  "heldout_prefs=$HERE/apps/heldout_prefs.m"
  "heldout_list=$HERE/apps/heldout_list.m"
)
# FIDELITY_APPS="a b" limits the run to those names.
APPEARANCES=${FIDELITY_APPEARANCES:-"light dark"}

for entry in "${APPS[@]}"; do
  name=${entry%%=*}; src=${entry#*=}
  if [[ -n "${FIDELITY_APPS:-}" && " $FIDELITY_APPS " != *" $name "* ]]; then continue; fi
  pick=""; [[ $name == alert ]] && pick=any
  render=cache; [[ $name == table || $name == scroll || $name == heldout_list ]] && render=hybrid
  bin="$BUILD/$name"
  clang -fobjc-arc -O0 -w -DFIDELITY_NATIVE_RENDER -I"$HERE/apps" -framework AppKit \
    -o "$bin" "$src" "$HERE/harness/fidelity_capture.m"
  for ap in $APPEARANCES; do
    base="$OUT/$name-$ap"
    # appkit_window quits by itself after MACBOX_HOLD_SECONDS; keep it alive past the capture.
    # Retry until the window rendered as key (activation of a CLI-launched app can lose a race).
    for try in 1 2 3 4; do
    rm -f "$base.png" "$base.json"
    FIDELITY_RENDER=$render FIDELITY_PICK=$pick FIDELITY_OUT="$base" FIDELITY_EXIT=1 FIDELITY_APPEARANCE="$ap" MACBOX_HOLD_SECONDS=30 \
      perl -e 'alarm shift; exec @ARGV' 30 "$bin" >"$BUILD/$name-$ap.log" 2>&1 || true
    grep -q '"key":1' "$base.json" 2>/dev/null && break
    [[ $name == alert ]] && break   # the alert panel is never the key *titled* window
    done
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
