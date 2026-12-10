#!/usr/bin/env bash
# run-gui-app.sh - launch a macOS GUI program under Darling on a headless X server
# and print the X11 window id of its first window.
#
# Usage:
#   run-gui-app.sh [options] <path-to-Mach-O | path-to-.app> [app args...]
# Options:
#   -d, --display :N     X display to use/start (default: $DISPLAY or :99)
#   -s, --screen WxHxD   Xvfb screen if we start it (default 1280x800x24)
#   -t, --title REGEX    wait for a visible window whose name matches REGEX
#                        (default: any new visible top-level window)
#   -w, --timeout SEC    how long to wait for the window (default 60)
#   -l, --log FILE       app stdout/stderr (default /tmp/macbox-gui-<name>.log)
#       --no-fix         skip darling-fix-corecrypto.sh
#
# The path is a Linux path; it is mapped to /Volumes/SystemRoot/<abs path>, which
# is where Darling exposes the Linux root. Paths starting with /Volumes/ or
# /System/, /Applications/, /usr/ (Darling-side paths) are passed through when
# they do not exist on Linux.
#
# Output (stdout, machine-readable, one per line):
#   DISPLAY=:99
#   APP_LOG=/tmp/...
#   TIME_TO_WINDOW_MS=644
#   WINDOW_NAME=macbox AppKit demo
#   WINDOW_GEOMETRY=560x322+80+398
#   WINDOW_ID=0x200004            <- always the last line on success
# Exit status: 0 window found; 1 usage/env error; 2 app exited or timed out.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)

DISP=${DISPLAY:-:99}; SCREEN=1280x800x24; TITLE=""; WAIT=60; LOG=""; FIX=1
while [ $# -gt 0 ]; do
  case "$1" in
    -d|--display) DISP=$2; shift 2;;
    -s|--screen) SCREEN=$2; shift 2;;
    -t|--title) TITLE=$2; shift 2;;
    -w|--timeout) WAIT=$2; shift 2;;
    -l|--log) LOG=$2; shift 2;;
    --no-fix) FIX=0; shift;;
    -h|--help) sed -n '2,30p' "$0"; exit 0;;
    --) shift; break;;
    -*) echo "unknown option $1" >&2; exit 1;;
    *) break;;
  esac
done
[ $# -ge 1 ] || { sed -n '2,30p' "$0" >&2; exit 1; }
APP=$1; shift
err() { echo "run-gui-app: $*" >&2; }
# `darling shell` is setuid root, so kill -0 gets EPERM; and an exited child stays a
# zombie until we exit, so /proc/<pid> alone is not enough.
alive() { local s; s=$(ps -o stat= -p "$1" 2>/dev/null) && [ "${s#Z}" = "$s" ]; }

for t in Xvfb xdotool xwininfo xdpyinfo darling; do
  command -v $t >/dev/null || { err "missing $t (run $HERE/setup-sandbox.sh)"; exit 1; }
done

# --- resolve the executable -------------------------------------------------
if [ -d "$APP" ] && [ -d "$APP/Contents/MacOS" ]; then
  exe=$(grep -A1 '<key>CFBundleExecutable</key>' "$APP/Contents/Info.plist" 2>/dev/null \
        | sed -n 's:.*<string>\(.*\)</string>.*:\1:p' | head -1)
  [ -n "$exe" ] || exe=$(ls "$APP/Contents/MacOS" | head -1)
  APP="$APP/Contents/MacOS/$exe"
fi
if [ -e "$APP" ]; then
  DPATH="/Volumes/SystemRoot$(realpath "$APP")"
else
  DPATH="$APP"   # assume a path inside the Darling prefix
fi
NAME=$(basename "$DPATH")
LOG=${LOG:-/tmp/macbox-gui-$NAME.log}

# --- X server ---------------------------------------------------------------
export DISPLAY=$DISP
if ! xdpyinfo >/dev/null 2>&1; then
  # MIT-SHM must be off: Mesa's software EGL path inside Darling cannot attach to
  # the X server's SysV shm ("MESA: error: Failed to attach to x11 shm") and the
  # windows stay black. Without MIT-SHM it falls back to XPutImage.
  setsid Xvfb "$DISP" -screen 0 "$SCREEN" -nolisten tcp -extension MIT-SHM \
    </dev/null >"/tmp/xvfb${DISP#:}.log" 2>&1 &
  for _ in $(seq 1 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
  xdpyinfo >/dev/null 2>&1 || { err "Xvfb on $DISP did not start"; exit 1; }
elif xdpyinfo 2>/dev/null | grep -q 'MIT-SHM'; then
  err "warning: X server $DISP has MIT-SHM; Darling windows may render black (restart Xvfb with -extension MIT-SHM)"
fi
echo "DISPLAY=$DISP"

# --- Darling ----------------------------------------------------------------
# Boot detached from our stdio (darlingserver would inherit and hold our pipes).
timeout 120 darling shell true </dev/null >/dev/null 2>&1 || { err "darling failed to start"; exit 1; }
if [ "$FIX" = 1 ]; then "$HERE/darling-fix-corecrypto.sh" </dev/null >/dev/null 2>&1 || err "warning: corecrypto fix failed"; fi

# --- launch -----------------------------------------------------------------
# Under a window manager (runtime/desktop's xfwm4) the root's children are WM frames and helper
# windows; the app windows are the WM's clients (_NET_CLIENT_LIST), listed here as decimal ids.
wm_running() { xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 'window id'; }
visible_windows() {
  if wm_running; then
    xprop -root _NET_CLIENT_LIST 2>/dev/null | grep -o '0x[0-9a-f]*' | while read -r w; do
      xwininfo -id "$w" 2>/dev/null | grep -q 'Map State: IsViewable' && printf '%d\n' "$w"
    done | sort -u
  else
    xdotool search --onlyvisible --name '' 2>/dev/null | sort -u
  fi
}
title_window() {   # first visible client (WM) / window whose name matches $TITLE
  local w
  for w in $(visible_windows); do
    xdotool getwindowname "$w" 2>/dev/null | grep -Eq -- "$TITLE" && { echo "$w"; return; }
  done
}
before=$(visible_windows || true)
t0=$(date +%s%N)
setsid darling shell /bin/sh -c 'export MESA_SHADER_CACHE_DISABLE=true; exec "$0" "$@"' "$DPATH" "$@" \
  </dev/null >"$LOG" 2>&1 &
launcher=$!
echo "APP_LOG=$LOG"

wid=""
deadline=$(( $(date +%s) + WAIT ))
while [ "$(date +%s)" -lt "$deadline" ]; do
  if [ -n "$TITLE" ]; then
    wid=$(title_window || true)
  else
    wid=$(comm -13 <(echo "$before") <(visible_windows) | head -1 || true)
  fi
  [ -n "$wid" ] && break
  alive "$launcher" || { err "app exited before showing a window; log:"; tail -20 "$LOG" >&2; exit 2; }
  sleep 0.1
done
[ -n "$wid" ] || { err "no window within ${WAIT}s; log:"; tail -20 "$LOG" >&2; exit 2; }
t1=$(date +%s%N)

# Absolute position from xwininfo: `xdotool getwindowgeometry` is off by the title-bar height for
# a client reparented into a WM frame (runtime/desktop/INTEGRATION.md 3d).
info=$(xwininfo -id "$wid")
X=$(awk '/Absolute upper-left X/ {print $NF}' <<<"$info"); Y=$(awk '/Absolute upper-left Y/ {print $NF}' <<<"$info")
WIDTH=$(awk '/^ *Width:/ {print $NF}' <<<"$info"); HEIGHT=$(awk '/^ *Height:/ {print $NF}' <<<"$info")
echo "TIME_TO_WINDOW_MS=$(( (t1 - t0) / 1000000 ))"
echo "WINDOW_NAME=$(xdotool getwindowname "$wid" 2>/dev/null || true)"
echo "WINDOW_GEOMETRY=${WIDTH}x${HEIGHT}+${X}+${Y}"
printf 'WINDOW_ID=0x%x\n' "$wid"
