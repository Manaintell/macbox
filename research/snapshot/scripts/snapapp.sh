#!/usr/bin/env bash
# snapapp.sh - in-sandbox helper for the snapshot experiments (E2B macbox-darling-6g).
#   snapapp.sh launch            start Xvfb :99 (no MIT-SHM) + Darling + NotesApp, print timings
#   snapapp.sh probe TOKEN       click the text field, type TOKEN, click "Add note", wait for
#                                "ADD TOKEN" in the app log; screenshot to /tmp/probe-TOKEN.png
#   snapapp.sh relaunch          kill the app and start it again (Darling + Xvfb stay up)
#   snapapp.sh stats             memory + per-process RSS
# Env: MB (dir holding runtime/gui and NotesApp.app; default $HOME/mb)
set -uo pipefail
MB=${MB:-$HOME/mb}
export DISPLAY=:99
LOG=/tmp/notes.log
now() { date +%s%N; }
ms() { echo $(( ($2 - $1) / 1000000 )); }
case "${1:-}" in
  launch)
    t0=$(now)
    setsid Xvfb :99 -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb99.log 2>&1 &
    for _ in $(seq 1 100); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.05; done
    t1=$(now); echo "XVFB_MS=$(ms $t0 $t1)"
    timeout 120 darling shell true </dev/null >/dev/null 2>&1 || { echo "darling boot failed"; exit 1; }
    t2=$(now); echo "DARLING_BOOT_MS=$(ms $t1 $t2)"
    out=$(bash "$MB/runtime/gui/run-gui-app.sh" --no-fix -d :99 -t 'macbox Notes' -l $LOG "$MB/NotesApp.app")
    rc=$?; t3=$(now)
    echo "$out" | grep -E 'TIME_TO_WINDOW_MS|WINDOW_ID'
    echo "APP_LAUNCH_MS=$(ms $t2 $t3) rc=$rc"
    echo "LAUNCH_TOTAL_MS=$(ms $t0 $t3)" ;;
  probe)
    tok=$2
    wid=$(xdotool search --onlyvisible --name 'macbox Notes' | head -1)
    [ -n "$wid" ] || { echo "PROBE_FAIL no window"; exit 2; }
    eval "$(xdotool getwindowgeometry --shell "$wid")"
    t0=$(now)
    xdotool mousemove $((X+190)) $((Y+118)) click 1; sleep 0.3
    xdotool type --delay 30 "$tok"; sleep 0.2
    xdotool mousemove $((X+412)) $((Y+118)) click 1
    for _ in $(seq 1 200); do grep -q "^ADD $tok\$" $LOG && break; sleep 0.05; done
    t1=$(now)
    if grep -q "^ADD $tok\$" $LOG; then echo "PROBE_OK token=$tok input_to_ADD_MS=$(ms $t0 $t1)"; else echo "PROBE_FAIL token=$tok"; fi
    echo "ADD_LINES_IN_LOG=$(grep -c '^ADD ' $LOG) :: $(grep '^ADD ' $LOG | tr '\n' '|')"
    sleep 0.5; import -window root /tmp/probe-$tok.png 2>/dev/null; echo "SHOT=/tmp/probe-$tok.png" ;;
  relaunch)
    # warm path: Xvfb + darlingserver already up; stop the app and start it again
    pkill -f 'NotesApp.app/Contents/MacOS/NotesApp' || true
    for _ in $(seq 100); do xdotool search --onlyvisible --name 'macbox Notes' >/dev/null 2>&1 || break; sleep 0.05; done
    xdotool search --onlyvisible --name 'macbox Notes' >/dev/null 2>&1 && { echo "RELAUNCH_FAIL old window still up"; exit 2; }
    : > $LOG
    t0=$(now)
    out=$(bash "$MB/runtime/gui/run-gui-app.sh" --no-fix -d :99 -t 'macbox Notes' -l $LOG "$MB/NotesApp.app")
    rc=$?; t1=$(now)
    echo "$out" | grep -E 'TIME_TO_WINDOW_MS'
    echo "RELAUNCH_MS=$(ms $t0 $t1) rc=$rc" ;;
  stats)
    free -m | sed -n 2p | awk '{print "MEM_USED_MB="$3" MEM_TOTAL_MB="$2}'
    ps -eo rss,comm --sort=-rss | head -8 | awk 'NR>1{s+=$1} {print} END{print "TOP7_RSS_MB="int(s/1024)}' ;;
  *) sed -n 2,9p "$0"; exit 1 ;;
esac
