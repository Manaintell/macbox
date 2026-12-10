#!/bin/bash
# Launch the SwiftUI counter on Darling HEAD + Xvfb, click "Increment" 3 times with xdotool, screenshot each step,
# and check the log and the pixels of the "Count: N" line.
# usage: r-demo.sh <Counter.app> <out dir>
APP=$1; OUT=$2; mkdir -p $OUT; D=:98
# Darling runs the program as mldr, so match the path, not the process name
pkill -f 'Contents/MacOS/CounterApp'; sleep 1
# HEAD Darling's Mesa EGL path needs MIT-SHM (the June-deb workaround in run-gui-app.sh, -extension MIT-SHM, gives black windows here)
if ! DISPLAY=$D xdpyinfo >/dev/null 2>&1; then (setsid Xvfb $D -screen 0 1280x800x24 -nolisten tcp </dev/null >/tmp/xvfb98.log 2>&1 &); sleep 1; fi
export DISPLAY=$D
EXE=/Volumes/SystemRoot$(realpath $APP)/Contents/MacOS/CounterApp
t0=$(date +%s%N)
(setsid darling shell env DISPLAY=$D DARLING_APPKIT_BACKEND=x11 $EXE </dev/null >$OUT/app.log 2>&1 &)
wid=""; for i in $(seq 1 600); do wid=$(xdotool search --onlyvisible --class CounterApp 2>/dev/null | head -1); [ -n "$wid" ] && break; sleep 0.1; done
[ -n "$wid" ] || { echo "no window"; grep -av "Stub called" $OUT/app.log | tail; exit 2; }
echo "TIME_TO_WINDOW_MS=$(( ($(date +%s%N)-t0)/1000000 ))"
for i in $(seq 1 100); do grep -q 'body count=0' $OUT/app.log && break; sleep 0.1; done; sleep 2
echo "TIME_TO_FIRST_BODY_PLUS_2S_MS=$(( ($(date +%s%N)-t0)/1000000 ))"
eval "$(xdotool getwindowgeometry --shell $wid)"; echo "WINDOW ${WIDTH}x${HEIGHT}+${X}+${Y}"
# window content: the VStack is centred; its three 15-px lines are at centre-15, centre, centre+15
cx=$((X + WIDTH/2)); cy=$((Y + HEIGHT/2)); by=$((cy + 16))
crop="200x14+$((cx-100))+$((cy-6))"   # the "Count: N" line
import -window root $OUT/0-launched.png; convert $OUT/0-launched.png -crop $crop +repage /tmp/c0.png
for n in 1 2 3; do
  xdotool mousemove $cx $by click 1; sleep 1.5
  import -window root $OUT/$n-after-click-$n.png; convert $OUT/$n-after-click-$n.png -crop $crop +repage /tmp/c$n.png
  d=$(compare -metric AE /tmp/c$((n-1)).png /tmp/c$n.png null: 2>&1); echo "CLICK $n at ($cx,$by): count-line pixels changed vs previous: $d"
done
# negative control: a click on empty window area must not tap
xdotool mousemove $((X+20)) $((Y+20)) click 1; sleep 1.5; import -window root $OUT/4-click-outside.png
echo "--- app log (without Stub lines)"; grep -av 'Stub called' $OUT/app.log
echo "TAP_LINES=$(grep -ac 'counter: TAP' $OUT/app.log)"
ps -eo rss=,comm=,args= | awk '$2=="mldr" && /Contents\/MacOS\/CounterApp/{printf "APP_RSS_MB=%d\n",$1/1024}'
ps -eo rss=,comm= | awk '/darlingserver/{s+=$1} END{printf "DARLINGSERVER_RSS_MB=%d\n",s/1024}'
free -m | awk '/Mem:/{print "SANDBOX_USED_MB="$3}'
