#!/usr/bin/env bash
# perf-e2e.sh - regression test for the long-text idle CPU spin (apps/perf_longtext.m) under
# Darling + Xvfb.
#
#   perf-e2e.sh [before|after|all] [chars...]      default: all 0 100 500 4000
#
# before = MACBOX_APPKIT_FIXES=off MACBOX_THEME=off; after = overlay enabled.
# The text is typed with xdotool (PERF_TYPE_DELAY_MS, default 12 ms/char as in macbox type).
# catch_up_after_last_key_s = how long the app needed after the last keystroke was sent to
# have all characters (keystroke backlog); typing_cpu_s = app CPU while typing.
# Gate: see the end of this file (per-key CPU must not grow with the length).
# Prints one "PERF chars=<n> cpu_pct=<x> PASS|FAIL" line per run (the app's own getrusage over a
# 5 s idle window after the text is in the focused field) and, for the 4000-character runs, the
# in-process sampling profile (PERF_PROFILE=1). Also cross-checks the CPU from Linux
# (/proc/<pid>/stat of the app's process) over the same kind of window.
set -uo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
REPO=$(cd "$HERE/../.." && pwd)
WHICH=${1:-all}; shift || true
CHARS=("$@"); [ ${#CHARS[@]} -gt 0 ] || CHARS=(0 100 500 4000)
BUILD=${FIDELITY_BUILD_DIR:-/tmp/fidelity-linux-build}
mkdir -p "$BUILD"
export DISPLAY=${DISPLAY:-:99}
if ! xdpyinfo >/dev/null 2>&1; then
  setsid Xvfb "$DISPLAY" -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb.log 2>&1 &
  for _ in $(seq 1 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
fi
timeout 120 darling shell true </dev/null >/dev/null 2>&1
BIN="$BUILD/perf_longtext"
"$REPO/runtime/scripts/mac-cc" -fobjc-arc -w -I"$HERE/apps" -framework AppKit -o "$BIN" "$HERE/apps/perf_longtext.m" || exit 1
HZ=$(getconf CLK_TCK)

run() { # name chars envs...
  local name=$1 n=$2; shift 2
  local log="$BUILD/perf-$name-$n.log" prof=""
  [ "$n" -ge "${PERF_PROFILE_MIN:-4000}" ] && prof=PERF_TRACE=1
  setsid darling shell /bin/sh -c 'export MESA_SHADER_CACHE_DISABLE=true; exec "$0" "$@"' \
    env PERF_CHARS="$n" PERF_EXTERNAL=1 $prof "$@" "/Volumes/SystemRoot$BIN" </dev/null >"$log" 2>&1 &
  # type the text as real key events into the focused field
  local pid="" t0 t1
  for _ in $(seq 1 200); do grep -q '^ready-for-typing' "$log" 2>/dev/null && break; sleep 0.1; done
  # focus: no window manager, so click into the field (keyboard focus follows the click)
  local wid
  wid=$(xdotool search --onlyvisible --name '^Long text$' 2>/dev/null | head -1)
  if [ -n "$wid" ]; then
    eval "$(xdotool getwindowgeometry --shell "$wid")"
    xdotool mousemove --window "$wid" 210 $((HEIGHT - 80 + 40)) click 1
    sleep 0.3
  fi
  if [ "$n" -gt 0 ]; then
    head -c "$n" < <(yes abcdefghij | tr -d '\n') > "$BUILD/perf-text.txt"
    xdotool type --delay "${PERF_TYPE_DELAY_MS:-12}" --file "$BUILD/perf-text.txt"
  fi
  local typed_end; typed_end=$(date +%s.%N)
  for _ in $(seq 1 3000); do grep -q '^filled' "$log" 2>/dev/null && break; sleep 0.1; done
  [ -n "$wid" ] && import -window "$wid" "$BUILD/perf-$name-$n.png" 2>/dev/null   # focused field with text
  # Linux-side cross-check over the app's 5 s window: busiest process + whole-system busy %
  sleep 2.2
  local top
  top=$(top -b -d 4.5 -n 2 -w 200 | awk '/^top -/{n++} n==2' | sed -n '1p;3p;7,10p')
  t0=0; t1=0
  for _ in $(seq 1 100); do grep -q '^PERF' "$log" 2>/dev/null && break; sleep 0.1; done
  local filled_at; filled_at=$(sed -n 's/^filled.* at=\([0-9.]*\).*/\1/p' "$log")
  echo "$name: $(grep '^PERF' "$log" || echo 'PERF (no result)')  $(grep -o 'typing_cpu_s=[0-9.]*' "$log") cpu_per_key_ms=$(sed -n 's/.*typing_cpu_s=\([0-9.]*\).*/\1/p' "$log" | awk -v n="$n" '{if (n > 0) printf "%.1f", 1000 * $1 / n}')  catch_up_after_last_key_s=$(awk -v a="$typed_end" -v b="${filled_at:-0}" 'BEGIN{printf "%.2f", b-a}')"
  echo "$top" | sed 's/^/    top| /'
  [ -n "$prof" ] && sed -n '/^TRACE/,/^PERF/p' "$log" | head -26
  PERKEY[$name:$n]=$(sed -n 's/.*typing_cpu_s=\([0-9.]*\).*/\1/p' "$log" | awk -v n="$n" '{if (n > 0) printf "%.2f", 1000 * $1 / n}')
  pkill -f "^(/Volumes/SystemRoot)?$BIN" || true; sleep 0.5
}

declare -A PERKEY
for n in "${CHARS[@]}"; do
  case "$WHICH" in
    before) run before "$n" MACBOX_APPKIT_FIXES=off MACBOX_THEME=off ;;
    after) run after "$n" MACBOX_APPKIT_FIXES=on ;;
    *) run before "$n" MACBOX_APPKIT_FIXES=off MACBOX_THEME=off
       run after "$n" MACBOX_APPKIT_FIXES=on ;;
  esac
done

# Regression gate: the CPU cost of one keystroke must not grow with the text length. Compare the
# largest and the smallest non-zero length: ratio <= 1.5 passes. (Idle CPU after the app has caught
# up is ~0 in every build, so it cannot tell the builds apart.)
mapfile -t NS < <(printf '%s\n' "${CHARS[@]}" | awk '$1 > 0' | sort -n)
if [ ${#NS[@]} -ge 2 ]; then
  lo=${NS[0]}; hi=${NS[${#NS[@]}-1]}
  for name in before after; do
    a=${PERKEY[$name:$lo]:-}; b=${PERKEY[$name:$hi]:-}
    [ -n "$a" ] && [ -n "$b" ] || continue
    awk -v a="$a" -v b="$b" -v nm="$name" -v lo="$lo" -v hi="$hi" 'BEGIN{r=b/a; printf "%s %s: cpu_per_key %s ms at %s chars -> %s ms at %s chars (x%.2f, limit x1.5)\n", (r<=1.5?"PASS":"FAIL"), nm, a, lo, b, hi, r}'
  done
fi
