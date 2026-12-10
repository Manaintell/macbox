#!/usr/bin/env bash
# behavior-e2e.sh - regression test for the two AppKit input fixes (theme/MacboxTheme.m,
# "behaviour fixes") with apps/behavior_notes.m under Darling + Xvfb.
#
#   behavior-e2e.sh [before|partial|after|all]       (default all)
#
# partial = MACBOX_APPKIT_FIXES=editing-only (fix 1 without the click-count fix)
# before = MACBOX_APPKIT_FIXES=off MACBOX_THEME=off (stock Cocotron behaviour)
# after  = overlay installed and enabled (build-appkit-theme.sh install)
# Each variant runs
#   selftest  BEHAVIOR_SELFTEST=1: synthetic NSEvents, 3 x (click field, type, click Add)
#   xdotool   real X input through XTEST: the same 3 cycles, ~0.3 s apart (fast clicking)
# and prints the app's CLICK/ADD/RESULT lines plus any NSAttributedString range exception.
# After the 3 cycles the xdotool run double-clicks the Add button (100 ms apart) as a positive
# control: the counter must report 1 then 2 there.
# Pass criteria (what macOS does - see README): 3 notes added in both modes, no click on a
# different control gets clickCount > 1, the double click counts 1, 2, no range exception.
set -uo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
REPO=$(cd "$HERE/../.." && pwd)
WHICH=${1:-all}
BUILD=${FIDELITY_BUILD_DIR:-/tmp/fidelity-linux-build}
mkdir -p "$BUILD"
export DISPLAY=${DISPLAY:-:99}
if ! xdpyinfo >/dev/null 2>&1; then
  setsid Xvfb "$DISPLAY" -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb.log 2>&1 &
  for _ in $(seq 1 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
fi
timeout 120 darling shell true </dev/null >/dev/null 2>&1
BIN="$BUILD/behavior_notes"
"$REPO/runtime/scripts/mac-cc" -fobjc-arc -w -I"$HERE/apps" -framework AppKit -o "$BIN" "$HERE/apps/behavior_notes.m" || exit 1

launch() { # log env...
  local log=$1; shift
  setsid darling shell /bin/sh -c 'export MESA_SHADER_CACHE_DISABLE=true; exec "$0" "$@"' \
    env "$@" "/Volumes/SystemRoot$BIN" </dev/null >"$log" 2>&1 &
}
stop() { pkill -f "^(/Volumes/SystemRoot)?$BIN" || true; sleep 0.5; }
summary() { # label log
  local adds clicks exc
  adds=$(grep -c '^ADD n' "$2")
  clicks=$(grep '^CLICK' "$2" | tr '\n' ' ')
  exc=$(grep -c 'beyond NSAttributedString bounds\|NSRangeException' "$2")
  echo "$1: notes_added=$adds/3 range_exceptions=$exc"
  echo "    clicks: ${clicks:-none}"
  grep '^RESULT' "$2" | sed 's/^/    /'
}

run_variant() { # name envs...
  local name=$1; shift
  # 1. self-driven (synthetic events)
  local log="$BUILD/behavior-$name-selftest.log"
  launch "$log" BEHAVIOR_SELFTEST=1 "$@"
  for _ in $(seq 1 100); do grep -q '^RESULT' "$log" 2>/dev/null && break; sleep 0.1; done
  stop; summary "$name selftest" "$log"
  # 2. real X input
  log="$BUILD/behavior-$name-xdotool.log"
  local before wid=""
  before=$(xdotool search --onlyvisible --name '' 2>/dev/null | sort -u || true)
  launch "$log" "$@"
  for _ in $(seq 1 200); do
    wid=$(comm -13 <(echo "$before") <(xdotool search --onlyvisible --name '' 2>/dev/null | sort -u) | head -1 || true)
    [ -n "$wid" ] && break; sleep 0.1
  done
  [ -n "$wid" ] || { echo "$name xdotool: no window"; tail -5 "$log"; stop; return; }
  sleep 1
  eval "$(xdotool getwindowgeometry --shell "$wid")"
  local strip=$((HEIGHT - 120)) y
  y=$((strip + 48))
  for i in 1 2 3; do
    xdotool mousemove --window "$wid" 160 "$y" click 1; sleep 0.3
    xdotool type --delay 40 "n$i"; sleep 0.2
    xdotool mousemove --window "$wid" 355 "$y" click 1; sleep 0.3
  done
  sleep 1
  # positive control for the click counter: a real double click on the same spot must count 1, 2
  xdotool mousemove --window "$wid" 355 "$y" click --repeat 2 --delay 100 1; sleep 0.8
  stop; summary "$name xdotool" "$log"
  echo "    double-click control (last two button clicks): $(grep '^CLICK button' "$log" | tail -2 | sed 's/CLICK button //' | tr '\n' ' ')"
}

case "$WHICH" in
  before) run_variant before MACBOX_APPKIT_FIXES=off MACBOX_THEME=off ;;
  after) run_variant after MACBOX_APPKIT_FIXES=on ;;
  partial) run_variant editing-only MACBOX_APPKIT_FIXES=editing-only MACBOX_THEME=off ;;
  *) run_variant before MACBOX_APPKIT_FIXES=off MACBOX_THEME=off
     run_variant editing-only MACBOX_APPKIT_FIXES=editing-only MACBOX_THEME=off
     run_variant after MACBOX_APPKIT_FIXES=on ;;
esac
