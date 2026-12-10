#!/usr/bin/env bash
# chrome-e2e.sh - exercise the themed title bar with real X input (xdotool) under Darling + Xvfb.
# Needs the theme installed (build-appkit-theme.sh install, prefix restarted).
#
#   chrome-e2e.sh            prints one "PASS|FAIL <check> <detail>" line per check
#
# Checks (window-relative points; the title bar is the top 32 pt):
#   drag       drag the title bar by (+60,+40): the window frame moves by (+60,+40)
#   menu       right-click the title bar: a new (menu) window is mapped
#   keyequiv   Cmd+Q (X11 Mod4 = Command in Cocotron) on appkit_window: the app logs "will terminate"
#   close      click the red light (16,16) on the buttons gallery: its window is no longer visible
#   minimize   click the yellow light (39,16) on a fresh buttons gallery: window no longer visible
#   disabled   click the green light (62,16) on the buttons gallery (not resizable, light is grey):
#              nothing happens, the window stays visible with the same size
set -uo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
REPO=$(cd "$HERE/../.." && pwd)
BUILD=${FIDELITY_BUILD_DIR:-/tmp/fidelity-linux-build}
mkdir -p "$BUILD"
export DISPLAY=${DISPLAY:-:99}
if ! xdpyinfo >/dev/null 2>&1; then
  setsid Xvfb "$DISPLAY" -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb.log 2>&1 &
  for _ in $(seq 1 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
fi
timeout 120 darling shell true </dev/null >/dev/null 2>&1
CC="$REPO/runtime/scripts/mac-cc"
"$CC" -fobjc-arc -w -I"$HERE/apps" -framework AppKit -o "$BUILD/appkit_window" "$REPO/runtime/tests/darwin-bins/appkit_window.m" || exit 1
"$CC" -fobjc-arc -w -I"$HERE/apps" -framework AppKit -o "$BUILD/buttons" "$HERE/apps/gallery_buttons.m" || exit 1

result() { echo "$1 $2 $3"; }
launch() { # bin title log
  setsid darling shell /bin/sh -c 'export MESA_SHADER_CACHE_DISABLE=true; exec "$0" "$@"' \
    env MACBOX_HOLD_SECONDS=120 "/Volumes/SystemRoot$1" </dev/null >"$3" 2>&1 &
  WID=""
  for _ in $(seq 1 200); do
    WID=$(xdotool search --onlyvisible --name "^$2\$" 2>/dev/null | head -1)
    [ -n "$WID" ] && break; sleep 0.1
  done
  sleep 1
}
geom() { xdotool getwindowgeometry --shell "$1" 2>/dev/null | tr '\n' ' '; }
visible() { xdotool search --onlyvisible --name "^$1\$" 2>/dev/null | head -1; }
nwin() { xdotool search --onlyvisible --name '' 2>/dev/null | wc -l; }
stop() { pkill -f "^(/Volumes/SystemRoot)?$1" || true; sleep 0.5; }

# --- appkit_window: drag, menu, key equivalent
LOG="$BUILD/chrome-appkit_window.log"
launch "$BUILD/appkit_window" "macbox AppKit test" "$LOG"
if [ -z "$WID" ]; then result FAIL launch "no window"; else
  eval "$(xdotool getwindowgeometry --shell "$WID")"; x0=$X; y0=$Y
  xdotool mousemove --window "$WID" 200 150 click 1; sleep 0.5      # focus the window first
  xdotool mousemove --window "$WID" 250 16 mousedown 1; sleep 0.2
  for i in 1 2 3 4 5 6; do xdotool mousemove_relative -- 10 7; sleep 0.05; done
  xdotool mouseup 1; sleep 0.8
  eval "$(xdotool getwindowgeometry --shell "$WID")"
  dx=$((X - x0)); dy=$((Y - y0))
  [ "$dx" -ge 50 ] && [ "$dy" -ge 30 ] && result PASS drag "moved by ($dx,$dy)" || result FAIL drag "moved by ($dx,$dy)"

  n0=$(nwin)
  xdotool mousemove --window "$WID" 250 16 click 3; sleep 1
  n1=$(nwin)
  import -window root "$BUILD/chrome-menu-open.png" 2>/dev/null   # the themed pop-up menu
  [ "$n1" -gt "$n0" ] && result PASS menu "visible windows $n0 -> $n1" || result FAIL menu "visible windows $n0 -> $n1"
  xdotool key Escape; sleep 0.3
  [ "$(nwin)" -gt "$n0" ] && { xdotool mousemove --window "$WID" 300 200 click 1; sleep 0.5; }

  xdotool mousemove --window "$WID" 200 150 click 1; sleep 0.3
  xdotool key super+q; sleep 2
  grep -q "will terminate" "$LOG" && result PASS keyequiv "Cmd+Q -> applicationWillTerminate" || result FAIL keyequiv "$(grep -c . "$LOG") log lines, no will terminate"
fi
stop "$BUILD/appkit_window"

# --- window corners (X SHAPE, on by default): grab the screen around a window
LOG="$BUILD/chrome-corners.log"
launch "$BUILD/buttons" "Buttons" "$LOG"
if [ -n "$WID" ]; then
  eval "$(xdotool getwindowgeometry --shell "$WID")"
  import -window root -crop "$((WIDTH + 40))x$((HEIGHT + 40))+$((X - 20))+$((Y - 20))" "$BUILD/chrome-corners.png" 2>/dev/null
  result INFO corners "screen grab $BUILD/chrome-corners.png"
fi
stop "$BUILD/buttons"

# --- buttons gallery: close, minimize, disabled zoom light
for check in close minimize disabled; do
  LOG="$BUILD/chrome-buttons-$check.log"
  launch "$BUILD/buttons" "Buttons" "$LOG"
  [ -n "$WID" ] || { result FAIL "$check" "no window"; stop "$BUILD/buttons"; continue; }
  g0=$(geom "$WID")
  case $check in close) px=16;; minimize) px=39;; disabled) px=62;; esac
  xdotool mousemove --window "$WID" "$px" 16 click 1; sleep 1.2
  v=$(visible Buttons)
  case $check in
    close|minimize) [ -z "$v" ] && result PASS "$check" "window no longer visible" || result FAIL "$check" "window still visible";;
    disabled) [ -n "$v" ] && [ "$(geom "$WID")" = "$g0" ] && result PASS disabled "grey zoom light ignored" || result FAIL disabled "window changed";;
  esac
  stop "$BUILD/buttons"
done
