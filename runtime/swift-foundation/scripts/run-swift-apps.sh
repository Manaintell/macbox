#!/bin/bash
# run-swift-apps.sh - run the six Swift corpus apps (research/real-apps 06,07,09,10,13,15) on Darling HEAD.
# Same verdicts as research/real-apps/e2b/run-corpus.sh. CLI: PASS = "RESULT PASS" and exit 0, PARTIAL = "RESULT
# FAIL n", FAIL = no RESULT line. GUI: PASS = window, non-uniform screenshot and every expected MACBOX_EVENT after
# the scripted input; LAUNCHES = window but an event missing; FAIL = no window.
# HEAD-specific GUI setup (runtime/swiftui-app/README.md): Xvfb WITH MIT-SHM, DARLING_APPKIT_BACKEND=x11, and the
# app process shows as mldr, so it is found by its path.
# usage: run-swift-apps.sh <phase> [app regex]     CORPUS (default ~/corpus) holds <app>/<app> or <app>/<Name>.app
set -uo pipefail
PHASE=${1:?phase}; ONLY=${2:-.}
CORPUS=${CORPUS:-$HOME/corpus}; OUT=$HOME/results/$PHASE; mkdir -p "$OUT"; SUM=$OUT/summary.tsv; : >"$SUM"
D=/Volumes/SystemRoot; XD=:98
HTTP=${HTTP:-$HOME/realapps/e2b/httpserver.py}   # app 15 talks to research/real-apps/e2b/httpserver.py on :8765
[ -f "$HTTP" ] && { pgrep -f httpserver.py >/dev/null || { setsid python3 "$HTTP" 8765 </dev/null >/tmp/httpserver.log 2>&1 & sleep 0.5; }; }

run_limited() { # run_limited <secs> <darling path> [args]   (darling shell is setuid root: kill by path)
  local secs=$1 path=$2; shift 2
  darling shell "$path" "$@" </dev/null & local pid=$!
  local end=$(( $(date +%s) + secs ))
  while ps -p $pid >/dev/null 2>&1 && [ "$(date +%s)" -lt "$end" ]; do sleep 0.5; done
  if ps -p $pid >/dev/null 2>&1; then
    echo "[killed after ${secs}s]"; pkill -9 -f "mldr.*$path" 2>/dev/null; pkill -9 -f -- "$path" 2>/dev/null; sleep 1
    ps -p $pid >/dev/null 2>&1 && sudo -n kill -9 $pid 2>/dev/null; wait $pid 2>/dev/null; return 124
  fi
  wait $pid
}
cli() {
  local app=$1 log=$OUT/$1.log rc v d
  run_limited 120 "$D$CORPUS/$app/$app" >"$log" 2>&1; rc=$?; echo "[exit $rc]" >>"$log"
  if grep -q '^RESULT PASS' "$log" && [ $rc = 0 ]; then v=PASS; d="$(grep -c '^CHECK.* ok' "$log") checks ok"
  elif grep -q '^RESULT FAIL' "$log"; then v=PARTIAL; d="$(grep -c '^CHECK.* ok' "$log") ok; FAIL: $(grep '^CHECK.*FAIL' "$log" | awk '{print $2}' | tr '\n' ' ')"
  else v=FAIL; d=$(grep -a -m3 -iE 'dyld|not found|Library not loaded|error|abort|fault|Illegal|Fatal|unrecognized' "$log" | tr '\n\t' '  ' | cut -c1-400)
       [ -z "$d" ] && d="exit $rc: $(tail -c 300 "$log" | tr '\n\t' '  ')"; fi
  printf '%s\tCLI\t%s\t%s\n' "$app" "$v" "$d" | tee -a "$SUM"
}
xstart() { DISPLAY=$XD xdpyinfo >/dev/null 2>&1 || { (setsid Xvfb $XD -screen 0 1280x800x24 -nolisten tcp </dev/null >/tmp/xvfb98.log 2>&1 &); sleep 1; }; }
shot() { DISPLAY=$XD import -window root "$OUT/$1.png"; identify -format '%k' "$OUT/$1.png" 2>/dev/null; }
click_in() { eval "$(DISPLAY=$XD xdotool getwindowgeometry --shell "$1")"; DISPLAY=$XD xdotool mousemove $((X + $2)) $((Y + $3)) click 1; sleep 0.6; }
act_07() { click_in "$1" 150 33; DISPLAY=$XD xdotool type --delay 30 "Darling"; sleep 0.4; click_in "$1" 372 33; }
act_09() { click_in "$1" 60 40; }
gui() { # gui <app> <window name regex> <expected events, |-separated> <act fn>
  local app=$1 title=$2 expect=$3 act=$4 log=$OUT/$1.log bundle exe wid colors missing="" v d
  bundle=$(ls -d "$CORPUS/$app"/*.app | head -1); exe=$bundle/Contents/MacOS/$(ls "$bundle/Contents/MacOS" | head -1)
  xstart
  (setsid darling shell env DISPLAY=$XD DARLING_APPKIT_BACKEND=x11 "$D$exe" </dev/null >"$log" 2>&1 &)
  wid=""; for i in $(seq 1 600); do wid=$(DISPLAY=$XD xdotool search --onlyvisible --name "$title" 2>/dev/null | head -1); [ -n "$wid" ] && break; sleep 0.1; done
  if [ -z "$wid" ]; then
    d=$(grep -av 'Stub called' "$log" | grep -a -m3 -iE 'dyld|not found|Library not loaded|exception|abort|fault|Illegal|error|Fatal' | tr '\n\t' '  ' | cut -c1-400)
    printf '%s\tGUI\tFAIL\tno window: %s\n' "$app" "${d:-$(grep -av 'Stub called' "$log" | tail -c 300 | tr '\n\t' '  ')}" | tee -a "$SUM"
    pkill -9 -f -- "$exe" 2>/dev/null; return
  fi
  sleep 2; colors=$(shot "$app-1"); DISPLAY=$XD xdotool getwindowgeometry "$wid" >"$OUT/$app.geom.txt"
  $act "$wid"; sleep 1.5; shot "$app-2" >/dev/null
  IFS='|' read -ra evs <<<"$expect"; for e in "${evs[@]}"; do grep -aqE "MACBOX_EVENT $e" "$log" || missing="$missing [$e]"; done
  local px; px=$(compare -metric AE "$OUT/$app-1.png" "$OUT/$app-2.png" null: 2>&1)
  if [ "${colors:-1}" -le 1 ]; then v=LAUNCHES; d="window mapped but screenshot is one colour"
  elif [ -n "$missing" ]; then v=LAUNCHES; d="colors=$colors diff=$px missing:$missing"
  else v=PASS; d="colors=$colors diff=$px events: $(grep -ac MACBOX_EVENT "$log")"; fi
  printf '%s\tGUI\t%s\t%s\n' "$app" "$v" "$d" | tee -a "$SUM"
  pkill -9 -f -- "$exe" 2>/dev/null; sleep 1
}
for app in 06-swiftpm-cli 10-swift-combine-timer 13-swift-coredata-cli 15-swift-urlsession-cli; do [[ $app =~ $ONLY ]] && cli $app; done
[[ 07-swift-appkit-gui =~ $ONLY ]] && gui 07-swift-appkit-gui 'RealApps Swift AppKit' 'window-shown|greet count=1 name="Darling"' act_07
[[ 09-swiftui-observable-nav =~ $ONLY ]] && gui 09-swiftui-observable-nav 'RealApps SwiftUI Nav|Notes' 'window-shown' act_09
echo "--- $SUM"; cat "$SUM"
