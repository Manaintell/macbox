#!/usr/bin/env bash
# touch-e2e.sh <shots-dir> - drive apps/uikit_touch.m with xdotool (XTEST) and check the UIKit
# touch semantics from the app's own log. Prints CHECK lines and a summary; exit 1 on any failure.
set -uo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
SHOTS=${1:-/tmp/uikit-shots}; mkdir -p "$SHOTS"
OUT=${UIKIT_OUT:-$HOME/uikit-out}
export DISPLAY=${DISPLAY:-:99}
LOG=/tmp/uikit_touch.log
"$HERE/build-app.sh" -o "$OUT/apps/uikit_touch" "$HERE/apps/uikit_touch.m" >/dev/null || exit 1
"$HERE/../gui/gui-ctl.sh" kill '.*uikit_touc[h]' 2>/dev/null; sleep 0.5
info=$("$HERE/run-uikit-app.sh" -w 60 -l $LOG "$OUT/apps/uikit_touch") || { echo "$info"; cat $LOG; exit 1; }
echo "$info"
geo=$(echo "$info" | sed -n 's/^WINDOW_GEOMETRY=//p'); WX=$(echo "$geo" | sed -E 's/.*\+([0-9-]+)\+([0-9-]+)$/\1/'); WY=$(echo "$geo" | sed -E 's/.*\+([0-9-]+)\+([0-9-]+)$/\2/')
sleep 2
ok=0; bad=0
check() { if eval "$2"; then echo "CHECK ok   $1"; ok=$((ok+1)); else echo "CHECK FAIL $1"; bad=$((bad+1)); fi; }
n() { grep -c -- "$1" $LOG || true; }
drag() { # x1 y1 x2 y2 steps
	local x1=$1 y1=$2 x2=$3 y2=$4 s=$5 i
	xdotool mousemove "$x1" "$y1" mousedown 1; sleep 0.15
	for i in $(seq 1 "$s"); do xdotool mousemove $(( x1 + (x2 - x1) * i / s )) $(( y1 + (y2 - y1) * i / s )); sleep 0.04; done
	sleep 0.15; xdotool mouseup 1; sleep 0.5
}
"$HERE/../gui/gui-ctl.sh" screenshot "$SHOTS/10-touch-launched.png" >/dev/null

# 0. calibrate: tap the pad centre; the content origin is the screen point minus the window point
xdotool mousemove $((WX + 195)) $((WY + 160)) click 1; sleep 0.8
read -r bx by < <(grep -m1 '^PAD began' $LOG | awk '{print $6, $7}')
OX=$(( WX + 195 - bx )); OY=$(( WY + 160 - by ))
echo "window $geo; content origin on screen = $OX,$OY (title bar $((OY - WY)) px)"
check "tap on pad: exactly one began and one ended" '[ "$(n "^PAD began")" = 1 ] && [ "$(n "^PAD ended")" = 1 ]'
check "content origin is the window origin plus a title bar (0..40 px)" '[ $OX = $WX ] && [ $((OY - WY)) -ge 0 ] && [ $((OY - WY)) -le 40 ]'
: > /tmp/mark; m0=$(wc -l < $LOG)

# 1. drag across the pad (pad frame 20,50 350x170): began, >=10 moved, ended at the release point
drag $((OX + 40)) $((OY + 70)) $((OX + 340)) $((OY + 190)) 12
seg=$(tail -n +$((m0 + 1)) $LOG)
check "pad drag: 1 began" '[ "$(echo "$seg" | grep -c "^PAD began")" = 1 ]'
check "pad drag: >=10 moved" '[ "$(echo "$seg" | grep -c "^PAD moved")" -ge 10 ]'
check "pad drag: 1 ended" '[ "$(echo "$seg" | grep -c "^PAD ended")" = 1 ]'
check "pad drag: began at pad (20,20)" 'echo "$seg" | grep -q "^PAD began 20 20 "'
check "pad drag: ended at pad (320,140) = release point" 'echo "$seg" | grep -q "^PAD ended 320 140 "'
check "pad drag: phases in order began < moved < ended" '[ "$(echo "$seg" | grep -E "^PAD (began|moved|ended)" | awk "{print \$2}" | uniq | tr "\n" " ")" = "began moved ended " ]'
"$HERE/../gui/gui-ctl.sh" screenshot "$SHOTS/11-touch-pad-drag.png" >/dev/null
m0=$(wc -l < $LOG)

# 2. tap the button (95,240 200x60)
xdotool mousemove $((OX + 195)) $((OY + 270)) click 1; sleep 0.8
seg=$(tail -n +$((m0 + 1)) $LOG)
check "button tap: TouchDown, TouchUpInside, PrimaryActionTriggered" 'echo "$seg" | grep -q "Drag me UIControlEventTouchDown$" && echo "$seg" | grep -q "Drag me UIControlEventTouchUpInside" && echo "$seg" | grep -q "Drag me UIControlEventPrimaryActionTriggered"'
m0=$(wc -l < $LOG)

# 3. drag off the button and release outside: DragExit + DragOutside + TouchUpOutside, no UpInside
drag $((OX + 195)) $((OY + 270)) $((OX + 195)) $((OY + 420)) 8
seg=$(tail -n +$((m0 + 1)) $LOG)
check "button drag-out: DragInside then DragExit then DragOutside" 'echo "$seg" | grep -q DragInside && echo "$seg" | grep -q DragExit && echo "$seg" | grep -q DragOutside'
check "button drag-out: TouchUpOutside and no TouchUpInside" 'echo "$seg" | grep -q TouchUpOutside && ! echo "$seg" | grep -q TouchUpInside'
m0=$(wc -l < $LOG)

# 3b. release OUTSIDE the window (x = window right edge + 200): the tracking loop must still get
#     the mouse-up (X11 implicit pointer grab) -> TouchUpOutside, and the app must stay responsive
drag $((OX + 195)) $((OY + 270)) $((OX + 390 + 200)) $((OY + 270)) 8
xdotool mousemove $((OX + 195)) $((OY + 270)) click 1; sleep 0.8
seg=$(tail -n +$((m0 + 1)) $LOG)
check "release outside the window: TouchUpOutside, then a new tap gives TouchUpInside" 'echo "$seg" | grep -q TouchUpOutside && echo "$seg" | grep -q TouchUpInside'
m0=$(wc -l < $LOG)

# 4. a plain UIView with no touch methods forwards to its view controller
xdotool mousemove $((OX + 195)) $((OY + 340)) click 1; sleep 0.8
seg=$(tail -n +$((m0 + 1)) $LOG)
check "responder chain: plain UIView -> UIViewController touchesBegan/Ended" 'echo "$seg" | grep -q "^VC touchesBegan from UIView" && echo "$seg" | grep -q "^VC touchesEnded"'
m0=$(wc -l < $LOG)

# 5. drag that starts on the button inside the scroll view (row 1, button at 220..340 x 55..95 in
#    content) is taken over by the scroll view after 10 pt (canCancelContentTouches)
drag $((OX + 20 + 280)) $((OY + 380 + 75)) $((OX + 20 + 280)) $((OY + 380 + 75 - 100)) 10
seg=$(tail -n +$((m0 + 1)) $LOG)
check "scroll-cancel: Row button TouchDown then TouchCancel, no TouchUpInside" 'echo "$seg" | grep -q "Row button UIControlEventTouchDown" && echo "$seg" | grep -q "Row button UIControlEventTouchCancel" && ! echo "$seg" | grep -q "Row button UIControlEventTouchUpInside"'
check "scroll-cancel: scroll view dragged to offset 100" 'echo "$seg" | grep -q "^SCROLL endDragging offset 0 100"'
m0=$(wc -l < $LOG)

# 6. swipe up 200 pt on a row label (labels do not take touches; the row view forwards to the scroll view)
drag $((OX + 100)) $((OY + 660)) $((OX + 100)) $((OY + 460)) 10
seg=$(tail -n +$((m0 + 1)) $LOG)
check "scroll drag: willBeginDragging and offset 100 -> 300" 'echo "$seg" | grep -q "^SCROLL willBeginDragging" && echo "$seg" | grep -q "^SCROLL endDragging offset 0 300"'
"$HERE/../gui/gui-ctl.sh" screenshot "$SHOTS/12-touch-scrolled.png" >/dev/null
m0=$(wc -l < $LOG)

# 7. mouse wheel: 3 notches down = +120 pt
xdotool mousemove $((OX + 100)) $((OY + 500)); for i in 1 2 3; do xdotool click 5; sleep 0.2; done; sleep 0.5
"$HERE/../gui/gui-ctl.sh" screenshot "$SHOTS/13-touch-wheel.png" >/dev/null
check "wheel: screenshot changed after 3 notches" '[ "$("$HERE/../gui/gui-ctl.sh" diff "$SHOTS/12-touch-scrolled.png" "$SHOTS/13-touch-wheel.png")" -gt 1000 ]'

echo "-- app log (last 40 lines):"; tail -40 $LOG
echo "touch e2e: $ok passed, $bad failed"
"$HERE/../gui/gui-ctl.sh" kill '.*uikit_touc[h]' 2>/dev/null; sleep 1
[ $bad = 0 ]
