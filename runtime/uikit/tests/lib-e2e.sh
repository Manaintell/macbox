#!/usr/bin/env bash
# lib-e2e.sh - shared helpers for the UIKit e2e tests (sourced). Apps run under
# run-uikit-app.sh with MACBOX_UIKIT_SCREEN=390x750 (and zero safe-area insets) unless the test
# sets another size first, so window content is WxH points and the content origin on the X screen
# is the window origin plus the title bar (window height - H).
#   e2e_launch <app-binary-or-.app> <log>   start the app, set OX/OY (content origin on screen)
#   tap X Y            click at content point (X,Y)
#   drag X1 Y1 X2 Y2 [steps]   press, stepped moves, release
#   hold X Y SECONDS   press and hold
#   typetext "text"    type through XTEST (xdotool), keys KEY...
#   shot NAME          screenshot to $SHOTS/NAME.png
#   px NAME X Y        hex colour (RRGGBB) of content point (X,Y) in screenshot NAME
#   since              log lines added since the last mark (mark: `mark`)
#   check "desc" 'shell condition'
set -uo pipefail
E2E_HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
SHOTS=${SHOTS:-/tmp/uikit-shots}; mkdir -p "$SHOTS"
OUT=${UIKIT_OUT:-$HOME/uikit-out}
export DISPLAY=${DISPLAY:-:99}
export MACBOX_UIKIT_SCREEN=${MACBOX_UIKIT_SCREEN:-390x750}
# The first-round suites were written for a 390x750 screen with no status bar: pin zero insets
# there. New suites set MACBOX_UIKIT_SCREEN=393x852 (the default device) before sourcing this.
[ "$MACBOX_UIKIT_SCREEN" = 390x750 ] && export MACBOX_UIKIT_SAFE_AREA=${MACBOX_UIKIT_SAFE_AREA:-0,0,0,0}
CH=${MACBOX_UIKIT_SCREEN#*x}
ok=0; bad=0; LOG=/dev/null; MARK=0
check() { if eval "$2"; then echo "CHECK ok   $1"; ok=$((ok+1)); else echo "CHECK FAIL $1"; bad=$((bad+1)); fi; }
mark() { MARK=$(wc -l < "$LOG"); }
since() { tail -n +$((MARK + 1)) "$LOG"; }
has() { since | grep -q -- "$1"; }
count() { since | grep -c -- "$1" || true; }
e2e_launch() {
	local app=$1; LOG=$2
	local info; info=$("$E2E_HERE/run-uikit-app.sh" -w 60 -l "$LOG" "$app") || { echo "$info"; cat "$LOG"; return 1; }
	echo "$info" | grep -E 'WINDOW_GEOMETRY|TIME_TO_WINDOW'
	local geo; geo=$(echo "$info" | sed -n 's/^WINDOW_GEOMETRY=//p')
	local H; H=$(echo "$geo" | sed -E 's/^[0-9]+x([0-9]+)\+.*/\1/')
	WX=$(echo "$geo" | sed -E 's/.*\+([0-9-]+)\+([0-9-]+)$/\1/'); WY=$(echo "$geo" | sed -E 's/.*\+([0-9-]+)\+([0-9-]+)$/\2/')
	OX=$WX; OY=$(( WY + H - CH ))
	echo "content origin $OX,$OY (title bar $((H - CH)) px)"
	sleep 1.5; MARK=0
}
tap() { xdotool mousemove $((OX + $1)) $((OY + $2)) click 1; sleep ${TAP_WAIT:-0.6}; }
drag() {
	local x1=$1 y1=$2 x2=$3 y2=$4 s=${5:-10} i
	xdotool mousemove $((OX + x1)) $((OY + y1)) mousedown 1; sleep 0.12
	for i in $(seq 1 "$s"); do xdotool mousemove $((OX + x1 + (x2 - x1) * i / s)) $((OY + y1 + (y2 - y1) * i / s)); sleep 0.03; done
	sleep 0.12; xdotool mouseup 1; sleep 0.6
}
hold() { xdotool mousemove $((OX + $1)) $((OY + $2)) mousedown 1; sleep "$3"; xdotool mouseup 1; sleep 0.6; }
typetext() { xdotool type --delay 60 -- "$1"; sleep 0.5; }
keys() { xdotool key --delay 80 "$@"; sleep 0.5; }
shot() { "$E2E_HERE/../gui/gui-ctl.sh" screenshot "$SHOTS/$1.png" >/dev/null; }
px() { convert "$SHOTS/$1.png" -format "%[hex:u.p{$((OX + $2)),$((OY + $3))}]" info: 2>/dev/null | cut -c1-6; }
# colour distance helpers: isred/isblue/isgreen/iswhite/isdark on an RRGGBB string
rgb() { local h=$1; echo $((16#${h:0:2})) $((16#${h:2:2})) $((16#${h:4:2})); }
isred() { read -r r g b < <(rgb "$1"); [ "$r" -gt 180 ] && [ "$g" -lt 110 ] && [ "$b" -lt 110 ]; }
isblue() { read -r r g b < <(rgb "$1"); [ "$b" -gt 180 ] && [ "$r" -lt 90 ]; }
isgreen() { read -r r g b < <(rgb "$1"); [ "$g" -gt 150 ] && [ "$r" -lt 120 ] && [ "$b" -lt 140 ]; }
iswhite() { read -r r g b < <(rgb "$1"); [ "$r" -gt 235 ] && [ "$g" -gt 235 ] && [ "$b" -gt 235 ]; }
isgray() { read -r r g b < <(rgb "$1"); [ "$r" -gt 150 ] && [ "$r" -lt 235 ] && [ $((r - g)) -lt 20 ] && [ $((g - r)) -lt 20 ] && [ $((b - r)) -lt 25 ]; }
isdark() { read -r r g b < <(rgb "$1"); [ $((r + g + b)) -lt 200 ]; }
# anyof PRED NAME X Y W H: some pixel of the content rectangle satisfies PRED (isblue, isred, ...)
anyof() {
	local pred=$1 name=$2 x=$3 y=$4 w=$5 h=$6 c
	for c in $(convert "$SHOTS/$name.png" -crop "${w}x${h}+$((OX + x))+$((OY + y))" +repage -depth 8 txt:- 2>/dev/null | sed -n 's/.*#\([0-9A-Fa-f]\{6\}\).*/\1/p' | sort -u); do
		$pred "$c" && return 0
	done
	return 1
}
e2e_kill() { "$E2E_HERE/../gui/gui-ctl.sh" kill "$1" 2>/dev/null; sleep 1; }
e2e_build() { # out src... [-- resources]
	local out=$1; shift
	"$E2E_HERE/build-app.sh" --bundle "com.macbox.test.$(basename "$out")" -o "$out" "$@" >/dev/null
}
