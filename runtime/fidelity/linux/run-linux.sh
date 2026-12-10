#!/usr/bin/env bash
# run-linux.sh - build the fidelity test apps with mac-cc and capture each window under Darling
# + Xvfb. Run inside an E2B "macbox-darling-6g" (stock) or "macbox-darling-themed" sandbox, from
# a copy of the repo (needs runtime/{scripts,sdk,gui,fidelity}, examples/darling-notes,
# runtime/tests/darwin-bins).
#
#   run-linux.sh OUT_DIR [app ...]          apps: notes appkit_window buttons text toggles fonts
#
# Env: FIDELITY_APPEARANCES="light dark" (default), DISPLAY (default :99).
# Output: OUT_DIR/<app>-<appearance>.png (X11 grab of the app's window, import -window) and
# .json (the same sidecar the macOS reference writes, from harness/fidelity_capture.m).
# Darling has no window manager here, so the X window is the whole NSWindow frame, menu/title
# strip included - the same extent as the reference's frame-view render.
set -euo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
REPO=$(cd "$HERE/../.." && pwd)
OUT=${1:?usage: run-linux.sh OUT_DIR [app ...]}; shift
mkdir -p "$OUT"
OUT=$(realpath "$OUT")
BUILD=${FIDELITY_BUILD_DIR:-/tmp/fidelity-linux-build}
mkdir -p "$BUILD"
export DISPLAY=${DISPLAY:-:99}
MACCC="$REPO/runtime/scripts/mac-cc"
declare -A SRC=(
  [notes]="$REPO/examples/darling-notes/NotesApp.m"
  [appkit_window]="$REPO/runtime/tests/darwin-bins/appkit_window.m"
  [buttons]="$HERE/apps/gallery_buttons.m"
  [text]="$HERE/apps/gallery_text.m"
  [toggles]="$HERE/apps/gallery_toggles.m"
  [fonts]="$HERE/apps/gallery_fonts.m"
  [table]="$HERE/apps/gallery_table.m"
  [tabs]="$HERE/apps/gallery_tabs.m"
  [scroll]="$HERE/apps/gallery_scroll.m"
  [alert]="$HERE/apps/gallery_alert.m"
  [editing]="$HERE/apps/gallery_editing.m"
  [heldout_prefs]="$HERE/apps/heldout_prefs.m"
  [heldout_list]="$HERE/apps/heldout_list.m"
)
APPS=("$@"); [ ${#APPS[@]} -gt 0 ] || APPS=(notes appkit_window buttons text toggles fonts table tabs scroll alert editing heldout_prefs heldout_list)
APPEARANCES=${FIDELITY_APPEARANCES:-"light dark"}

# Xvfb without MIT-SHM (Darling's Mesa path cannot attach to SysV shm; see runtime/gui/NOTES.md).
if ! xdpyinfo >/dev/null 2>&1; then
  setsid Xvfb "$DISPLAY" -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb.log 2>&1 &
  for _ in $(seq 1 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
fi
timeout 120 darling shell true </dev/null >/dev/null 2>&1

for name in "${APPS[@]}"; do
  src=${SRC[$name]}
  bin="$BUILD/$name"
  "$MACCC" -fobjc-arc -w -I"$HERE/apps" -framework AppKit -o "$bin" "$src" "$HERE/harness/fidelity_capture.m"
  for ap in $APPEARANCES; do
    base="$OUT/$name-$ap"
    rm -f "$base.png" "$base.json"
    log="$BUILD/$name-$ap.log"
    before=$(xdotool search --onlyvisible --name '' 2>/dev/null | sort -u || true)
    case $ap in dark) style=Dark;; *) style=Light;; esac
    pick=""; [ "$name" = alert ] && pick=any
    setsid darling shell /bin/sh -c 'export MESA_SHADER_CACHE_DISABLE=true; exec "$0" "$@"' \
      env FIDELITY_PICK="$pick" FIDELITY_OUT="/Volumes/SystemRoot$base" FIDELITY_DELAY=1.5 FIDELITY_APPEARANCE="$ap" \
          MACBOX_APPEARANCE="$ap" MACBOX_HOLD_SECONDS=60 \
          "/Volumes/SystemRoot$bin" -AppleInterfaceStyle "$style" </dev/null >"$log" 2>&1 &
    wid=""
    for _ in $(seq 1 300); do
      wid=$(comm -13 <(echo "$before") <(xdotool search --onlyvisible --name '' 2>/dev/null | sort -u) | head -1 || true)
      [ -n "$wid" ] && grep -q FIDELITY_CAPTURED "$log" 2>/dev/null && break
      sleep 0.1
    done
    if [ -n "$wid" ]; then
      sleep 0.3
      import -window "$wid" "$base.png"
      eval "$(xdotool getwindowgeometry --shell "$wid")"
      echo "ok   $name-$ap ${WIDTH}x${HEIGHT} json=$([ -f "$base.json" ] && echo yes || echo no)"
    else
      echo "FAIL $name-$ap"; tail -15 "$log"
    fi
    pkill -f "^(/Volumes/SystemRoot)?$bin" || true
    for _ in $(seq 1 30); do pgrep -f "$bin" >/dev/null || break; sleep 0.1; done
  done
done
