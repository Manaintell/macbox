#!/bin/bash
# follow-up: click/type validity vs press-release gap, idle app spin attribution
set -u
MB=~/bin/macbox; L=/tmp/macbox-darling-$(id -u)/apps/dev.macbox.demo.log
cnt() { local n; n=$(grep -c button-click $L 2>/dev/null); echo ${n:-0}; }
$MB --backend darling boot >/dev/null; $MB --backend darling install /tmp/demo/MacboxDemo.app >/dev/null; $MB --backend darling launch dev.macbox.demo >/dev/null
until grep -q window-shown $L; do sleep 0.05; done; sleep 2
export DISPLAY=$(grep -o '"display": *"[^"]*"' /tmp/macbox-darling-$(id -u)/state.json | sed 's/.*"\(:[0-9]*\)"/\1/')
echo "DISPLAY=$DISPLAY"
try() { # try <label> <cmd...> : 10 attempts, count registered clicks, median latency to event
  local label=$1; shift; local ok=0 lat=()
  for i in $(seq 1 10); do
    c=$(cnt); s=${EPOCHREALTIME/./}; "$@" >/dev/null 2>&1
    until (( $(cnt) > c )) || (( ${EPOCHREALTIME/./} - s > 2000000 )); do sleep 0.002; done
    e=${EPOCHREALTIME/./}; if (( $(cnt) > c )); then ok=$((ok+1)); lat+=($(( (e-s)/1000 ))); fi; sleep 0.15
  done
  echo "CLICK $label registered=$ok/10 latencies_ms=${lat[*]}"
}
try default_click xdotool mousemove 550 507 click 1
try click_delay0 xdotool mousemove 550 507 click --delay 0 1
try down_up_0ms xdotool mousemove 550 507 mousedown 1 mouseup 1
for g in 1 5 10 20 40; do try down_up_${g}ms sh -c "xdotool mousemove 550 507 mousedown 1 sleep 0.$(printf %03d $g) mouseup 1"; done
try xdotool_sleep_after_click sh -c "xdotool mousemove 550 507 click --delay 0 1 sleep 0.02"
# typing validity: delay 0 vs 12
for d in 0 1 5 12; do
  xdotool mousemove 280 507 click 1; sleep 0.2; xdotool key ctrl+a BackSpace; sleep 0.1
  s=${EPOCHREALTIME/./}; xdotool type --delay $d -- "q${d}wertyuiopasdfghjkl"; e=${EPOCHREALTIME/./}; sleep 0.3
  xdotool mousemove 550 507 click 1; sleep 0.5
  echo "TYPE delay=$d took_ms=$(( (e-s)/1000 )) app_text: $(grep button-click $L | tail -1)"
done
# xperf (XTest, zero gap) for reference
~/bin/xperf tap 5 550 507 $L /tmp/xt.json >/dev/null; echo "XPERF_TAP $(cat /tmp/xt.json | tr -d '\n ' | grep -o 'missed_events[^]]*')"
# idle app spin attribution
APP=$(pgrep -f "^/Applications/MacboxDemo.app" | head -1); echo "app pid $APP"
grep -E "State|Threads|voluntary" /proc/$APP/status
for t in /proc/$APP/task/*; do echo "thread $(basename $t) $(cut -d' ' -f14,15 $t/stat) $(cat $t/comm)"; done | head -10
sleep 3; for t in /proc/$APP/task/*; do echo "thread+3s $(basename $t) $(cut -d' ' -f14,15 $t/stat)"; done | head -10
sudo timeout 5 strace -f -c -p $APP -o /tmp/app_strace.txt 2>/dev/null; head -20 /tmp/app_strace.txt
sudo timeout 2 strace -f -tt -p $APP 2>&1 | head -30
P=$(ls /usr/lib/linux-tools/*/perf | head -1)
if [ -n "$P" ]; then sudo sysctl -qw kernel.perf_event_paranoid=-1; sudo $P record -F 999 -g -p $APP -o /tmp/app.data -- sleep 5 >/dev/null 2>&1; sudo $P report -i /tmp/app.data --stdio --no-children --sort dso,sym -g none 2>/dev/null | grep -v "^#" | grep -v "^$" | head -25; fi
# does the spin cost the agent? screenshot+tap with app running vs SIGSTOP'ed app
for st in running stopped; do
  [ $st = stopped ] && sudo kill -STOP $APP
  a=(); for i in $(seq 1 20); do s=${EPOCHREALTIME/./}; import -window root png:- >/dev/null; e=${EPOCHREALTIME/./}; a+=($(( (e-s)/100 ))); done
  echo "IMPORT_PNG app=$st x0.1ms: ${a[*]}"
  [ $st = stopped ] && sudo kill -CONT $APP
done
# app CPU vs text length in the focused field (caret blink redraw hypothesis)
appcpu() { local a b; a=$(awk '{print $14+$15}' /proc/$APP/stat); sleep 5; b=$(awk '{print $14+$15}' /proc/$APP/stat); echo $(( (b-a) * 100 / 5 / $(getconf CLK_TCK) )); }
xdotool mousemove 280 507 click 1; sleep 0.3; xdotool key ctrl+a BackSpace; sleep 0.5
echo "APPCPU focused_empty_pct=$(appcpu)"
xdotool mousemove 1100 100 click 1; sleep 0.5; echo "APPCPU unfocused_pct=$(appcpu)"
xdotool mousemove 280 507 click 1; sleep 0.3
for n in 100 500 1000 2000 4000; do
  cur=$(( n - ${prev:-0} )); xdotool type --delay 1 -- "$(printf 'a%.0s' $(seq 1 $cur))"; prev=$n; sleep 1
  echo "APPCPU focused_text_${n}_pct=$(appcpu)"
done
s=${EPOCHREALTIME/./}; import -window root png:- >/dev/null; e=${EPOCHREALTIME/./}; echo "import_with_4000_chars_ms=$(( (e-s)/1000 ))"
s=${EPOCHREALTIME/./}; ~/bin/macbox --backend darling tap 1100 100 >/dev/null; e=${EPOCHREALTIME/./}; echo "cli_tap_with_4000_chars_ms=$(( (e-s)/1000 ))"
echo FOLLOWUP_DONE
