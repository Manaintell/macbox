#!/bin/bash
# run_uikit_demo.sh <build-out-dir> <runtime/gui dir> <screenshot-dir>
# Runs, on Xvfb under Darling: the AppKit baseline, upstream's unmodified uikit_hello_window,
# and uikit_tap. For uikit_tap it screenshots, finds the blue button in the screenshot (not from
# frame arithmetic), clicks its centre with xdotool (XTEST), and screenshots again, twice.
# Uses runtime/gui/run-gui-app.sh (MIT-SHM off, corecrypto fix) and runtime/gui/gui-ctl.sh.
set -u
OUT=$1; G=$2; S=$3; mkdir -p "$S"; export DISPLAY=${DISPLAY:-:99}
shot() { "$G/gui-ctl.sh" screenshot "$S/$1"; convert "$S/$1" -format "  $1 mean=%[fx:mean]\n" info:; }
echo "== 1. AppKit baseline"
"$G/run-gui-app.sh" -w 60 -l /tmp/appkit_win.log "$OUT/appkit_win" | tail -3
sleep 3; shot 00-appkit-baseline.png; "$G/gui-ctl.sh" kill appkit_win >/dev/null 2>&1; sleep 2
echo "== 2. upstream tests/src/uikit_hello_window.m (unmodified; exits by itself after 2 s)"
"$G/run-gui-app.sh" -w 60 -l /tmp/uikit_hello_window.log "$OUT/uikit_hello_window" | tail -3
sleep 1; shot 01-uikit-hello-window.png; sleep 5
echo "-- uikit_hello_window log:"; cat /tmp/uikit_hello_window.log
echo "== 3. uikit_tap"
"$G/run-gui-app.sh" -w 60 -l /tmp/uikit_tap.log "$OUT/uikit_tap" | tail -3
sleep 3; shot 02-uikit-tap-launched.png
# Bounding box of the pure-blue button pixels: "WxH+X+Y"
bb=$(convert "$S/02-uikit-tap-launched.png" -fuzz 8% -fill black +opaque 'rgb(0,0,255)' -trim -format '%wx%h%X%Y' info:)
echo "blue button bbox in screenshot: $bb"
w=${bb%%x*}; r=${bb#*x}; h=${r%%+*}; r=${r#*+}; x=${r%%+*}; y=${r#*+}
cx=$(( x + w / 2 )); cy=$(( y + h / 2 )); echo "click at $cx,$cy"
"$G/gui-ctl.sh" click $cx $cy; sleep 2; shot 03-uikit-tap-after-1-click.png
"$G/gui-ctl.sh" click $cx $cy; sleep 2; shot 04-uikit-tap-after-2-clicks.png
echo "pixels changed launch->click1: $("$G/gui-ctl.sh" diff "$S/02-uikit-tap-launched.png" "$S/03-uikit-tap-after-1-click.png")"
echo "pixels changed click1->click2: $("$G/gui-ctl.sh" diff "$S/03-uikit-tap-after-1-click.png" "$S/04-uikit-tap-after-2-clicks.png")"
# a click outside the button must not count
"$G/gui-ctl.sh" click $(( x + w + 40 )) $(( y + h + 40 )); sleep 1
echo "-- uikit_tap log:"; cat /tmp/uikit_tap.log
echo "-- windows:"; "$G/gui-ctl.sh" windows
echo "-- stats:"; "$G/gui-ctl.sh" stats | head -12; free -m | sed -n 2p
grep -i -E 'unrecognized selector|exception|abort' /tmp/*.log | head
