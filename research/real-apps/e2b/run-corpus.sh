#!/usr/bin/env bash
# run-corpus.sh - run the real-apps corpus under Darling inside an E2B macbox-darling sandbox.
#
# Usage: run-corpus.sh <phase> [app-regex]
#   CORPUS  dir with <app>/<app> (CLIs) or <app>/<Name>.app (GUIs)   default ~/corpus
#   GUI     dir with runtime/gui scripts (run-gui-app.sh, gui-ctl.sh)  default ~/gui
#   COMPAT  optional: Linux path of libMacboxCompat.dylib, injected with DYLD_INSERT_LIBRARIES
# Writes ~/results/<phase>/<app>.log, <app>-<n>.png and summary.tsv (app, kind, verdict, detail).
#
# Verdicts. CLI: PASS = "RESULT PASS" and exit 0; PARTIAL = ran to "RESULT FAIL n"; FAIL = no
# RESULT line (load error, crash, hang). GUI: PASS = window mapped, screenshot not one colour, and
# every expected MACBOX_EVENT seen after the scripted input; LAUNCHES = window shown but an
# expected event is missing; FAIL = no window.
set -uo pipefail
PHASE=${1:?phase}; ONLY=${2:-.}
CORPUS=${CORPUS:-$HOME/corpus}; GUI=${GUI:-$HOME/gui}; HERE=$(cd "$(dirname "$0")" && pwd)
OUT=$HOME/results/$PHASE; mkdir -p "$OUT"
SUM=$OUT/summary.tsv; : >"$SUM"
export DISPLAY=:99
D=/Volumes/SystemRoot
# COMPAT=<linux path of libMacboxCompat.dylib> loads research/real-apps/fixes/appkit-compat into
# every app (Darling's dyld honours DYLD_INSERT_LIBRARIES; the variable passes through darling shell).
[ -n "${COMPAT:-}" ] && export DYLD_INSERT_LIBRARIES=$D$COMPAT

cli() { # cli <app> [args...]
  local app=$1; shift
  local log=$OUT/$app.log rc
  run_limited 120 "$D$CORPUS/$app/$app" "$@" >"$log" 2>&1; rc=$?
  echo "[exit $rc]" >>"$log"
  if grep -q '^RESULT PASS' "$log" && [ $rc = 0 ]; then v=PASS; d=$(grep -c '^CHECK.* ok' "$log")" checks ok"
  elif grep -q '^RESULT FAIL' "$log"; then v=PARTIAL; d=$(grep '^CHECK.*FAIL' "$log" | awk '{print $2}' | tr '\n' ' ')
  else v=FAIL; d=$(grep -m2 -iE 'dyld|not found|Library not loaded|error|abort|fault|Illegal' "$log" | tr '\n\t' '  ' | cut -c1-300)
       [ -z "$d" ] && d="exit $rc: $(tail -c 200 "$log" | tr '\n\t' '  ')"
  fi
  printf '%s\tCLI\t%s\t%s\n' "$app" "$v" "$d" | tee -a "$SUM"
}

# run_limited <seconds> <darling path> [args...]: `darling shell` is setuid root, so coreutils
# `timeout` cannot signal it and a hung app would block forever. Kill the app's own process
# (user-owned, its command line contains the Darling path) and then the launcher via sudo.
run_limited() {
  local secs=$1 path=$2; shift 2
  darling shell "$path" "$@" </dev/null & local pid=$!
  local end=$(( $(date +%s) + secs ))
  while ps -p $pid >/dev/null 2>&1 && [ "$(date +%s)" -lt "$end" ]; do sleep 0.5; done
  if ps -p $pid >/dev/null 2>&1; then
    echo "[killed after ${secs}s]"
    pkill -9 -f "^/bin/bash --login -c .$path" 2>/dev/null; sleep 1
    ps -p $pid >/dev/null 2>&1 && sudo -n kill -9 $pid 2>/dev/null
    wait $pid 2>/dev/null; return 124
  fi
  wait $pid
}

shot() { "$GUI/gui-ctl.sh" screenshot "$OUT/$1-$2.png" >/dev/null 2>&1; identify -format '%k' "$OUT/$1-$2.png" 2>/dev/null; }
win_click() { "$GUI/gui-ctl.sh" click-in "$1" "$2" "$3"; sleep 0.6; }

gui() { # gui <app> <title-regex> <expected-event-regexes|...> ; actions come from act_<app>
  local app=$1 title=$2 expect=$3
  local log=$OUT/$1.log bundle wid colors v d
  bundle=$(ls -d "$CORPUS/$app"/*.app 2>/dev/null | head -1)
  local res
  res=$("$GUI/run-gui-app.sh" --no-fix -t "$title" -w 60 -l "$log" "$bundle" 2>>"$OUT/$app.launcher.err")
  echo "$res" >"$OUT/$app.launch.txt"
  wid=$(echo "$res" | sed -n 's/^WINDOW_ID=//p')
  if [ -z "$wid" ]; then
    d=$(grep -m2 -iE 'dyld|not found|Library not loaded|exception|abort|fault|Illegal|error' "$log" 2>/dev/null | tr '\n\t' '  ' | cut -c1-300)
    printf '%s\tGUI\tFAIL\tno window: %s\n' "$app" "${d:-$(tail -c 200 "$log" | tr '\n\t' '  ')}" | tee -a "$SUM"
    return
  fi
  sleep 1.5
  colors=$(shot "$app" 1)
  "act_${app//-/_}" "$wid" >>"$OUT/$app.actions.txt" 2>&1
  sleep 1
  shot "$app" 2 >/dev/null
  "$GUI/gui-ctl.sh" windows >"$OUT/$app.windows.txt" 2>&1
  local missing=""
  IFS='|' read -ra evs <<<"$expect"
  for e in "${evs[@]}"; do grep -qE "MACBOX_EVENT $e" "$log" || missing="$missing [$e]"; done
  local px; px=$("$GUI/gui-ctl.sh" diff "$OUT/$app-1.png" "$OUT/$app-2.png" 2>/dev/null | tail -1)
  if [ "${colors:-1}" -le 1 ]; then v=LAUNCHES; d="window mapped but screenshot is one colour"
  elif [ -n "$missing" ]; then v=LAUNCHES; d="colors=$colors diff=$px missing:$missing"
  else v=PASS; d="colors=$colors diff=$px events: $(grep -c MACBOX_EVENT "$log")"; fi
  printf '%s\tGUI\t%s\t%s\n' "$app" "$v" "$d" | tee -a "$SUM"
  local exe; exe=$(ls "$bundle/Contents/MacOS/" | head -1)
  "$GUI/gui-ctl.sh" kill "$bundle/Contents/MacOS/$exe" >/dev/null 2>&1; sleep 1
}

# --- scripted input per GUI app (window-relative coordinates; Cocotron draws a ~22 px title bar)
act_04_objc_appkit_gui() { local w=$1
  win_click "$w" 200 70; "$GUI/gui-ctl.sh" type "Coffee"; sleep 0.4
  win_click "$w" 435 70            # Add
  win_click "$w" 100 132           # first table row
}
act_07_swift_appkit_gui() { local w=$1
  win_click "$w" 150 53; "$GUI/gui-ctl.sh" type "Darling"; sleep 0.4
  win_click "$w" 372 53            # Greet
}
act_08_swiftui_counter() { local w=$1; win_click "$w" 60 90; win_click "$w" 60 90; }
act_09_swiftui_observable_nav() { local w=$1; win_click "$w" 60 60; }
act_11_objc_coregraphics_gui() { local w=$1; win_click "$w" 300 172; win_click "$w" 420 250; }
act_16_objc_document_gui() { local w=$1
  win_click "$w" 180 120; "$GUI/gui-ctl.sh" type "hello doc"; sleep 0.4
  win_click "$w" 75 297            # Save to tmp
}

pgrep -f "httpserver.py" >/dev/null || { setsid python3 "$HERE/httpserver.py" 8765 </dev/null >/tmp/httpserver.log 2>&1 & sleep 0.5; }

for app in 01-c-cli 02-cpp-cli 03-objc-foundation-cli 03-objc-foundation-cli-nolit 05-swift-hello 06-swiftpm-cli 10-swift-combine-timer 12-objc-plist-persist 12-objc-plist-persist-nolit 13-swift-coredata-cli 14-objc-urlsession-cli 14-objc-urlsession-cli-nolit 15-swift-urlsession-cli; do
  [[ $app =~ $ONLY ]] || continue
  cli "$app"
  if [[ $app == 12-objc-plist-persist* ]]; then # second process reads back what the first wrote
    mv "$OUT/$app.log" "$OUT/$app.write.log"; cli "$app" verify
    sed -i '$ s/\tCLI\t/\tCLI(verify run)\t/' "$SUM"
  fi
done
[[ 04-objc-appkit-gui =~ $ONLY ]] && gui 04-objc-appkit-gui 'RealApps ObjC AppKit' 'window-shown|add count=4|select row=0'
[[ 07-swift-appkit-gui =~ $ONLY ]] && gui 07-swift-appkit-gui 'RealApps Swift AppKit' 'window-shown|greet count=1 name="Darling"'
[[ 08-swiftui-counter =~ $ONLY ]] && gui 08-swiftui-counter 'RealApps SwiftUI|Counter' 'window-shown|increment count=1'
[[ 09-swiftui-observable-nav =~ $ONLY ]] && gui 09-swiftui-observable-nav 'RealApps SwiftUI Nav|Notes' 'window-shown'
[[ 11-objc-coregraphics-gui =~ $ONLY ]] && gui 11-objc-coregraphics-gui 'RealApps CoreGraphics' 'window-shown|draw n=1|click .* dots=1'
[[ 16-objc-document-gui =~ $ONLY ]] && gui 16-objc-document-gui 'Untitled' 'window-shown|document-window n=1|edit doc=|saved ok=1'
echo "--- $SUM"; cat "$SUM"
