#!/usr/bin/env bash
# sim-e2e.sh <shots-dir> - build apps/uikit_tap.m as a genuine x86_64 iOS-simulator app
# (clang --target=x86_64-apple-ios17.0-simulator, ld64.lld -platform_version ios-simulator against
# the generated .tbd SDK), show Darling's dyld refusing it, then run it through run-uikit-app.sh
# (retagged copy) and tap its button.
set -uo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
SHOTS=${1:-/tmp/uikit-shots}; mkdir -p "$SHOTS"
OUT=${UIKIT_OUT:-$HOME/uikit-out}; export DISPLAY=${DISPLAY:-:99}
OTOOL=$(command -v llvm-otool-18 || command -v llvm-otool)
A=$OUT/apps/sim; mkdir -p "$A"
ok=0; bad=0
check() { if eval "$2"; then echo "CHECK ok   $1"; ok=$((ok+1)); else echo "CHECK FAIL $1"; bad=$((bad+1)); fi; }
rm -rf "$OUT/sim-sdk"
"$HERE/build-app.sh" --sim --bundle org.macbox.uikittap -o "$A/UIKitTap" "$HERE/apps/uikit_tap.m" || exit 1
APP=$A/UIKitTap.app
echo "-- load commands of $APP/UIKitTap"
"$OTOOL" -l "$APP/UIKitTap" | grep -A5 LC_BUILD_VERSION | head -6
"$OTOOL" -L "$APP/UIKitTap"
"$OTOOL" -l "$APP/UIKitTap" | grep -E 'LC_DYLD_CHAINED_FIXUPS|LC_DYLD_INFO' | sort | uniq -c
check "binary is LC_BUILD_VERSION platform 7 (iOS simulator)" '"$OTOOL" -l "$APP/UIKitTap" | grep -A3 LC_BUILD_VERSION | grep -q "platform 7"'
check "binary links the flat iOS install name of UIKit" '"$OTOOL" -L "$APP/UIKitTap" | grep -q "/System/Library/Frameworks/UIKit.framework/UIKit "'
echo "-- 1. unmodified simulator binary under Darling"
timeout 30 darling shell "/Volumes/SystemRoot$APP/UIKitTap" </dev/null >/tmp/sim-raw.log 2>&1; echo "rc=$?"; grep -v 'Validation\|shader' /tmp/sim-raw.log | head -3
check "Darling's dyld refuses the platform-7 binary" 'grep -q "simulator" /tmp/sim-raw.log'
echo "-- 2. through run-uikit-app.sh (retagged copy)"
"$HERE/../gui/gui-ctl.sh" kill '.*UIKitTa[p]' 2>/dev/null; sleep 0.5
info=$("$HERE/run-uikit-app.sh" -w 60 -l /tmp/sim-run.log "$APP"); echo "$info"
copy=$(echo "$info" | sed -n 's/^RETAGGED_COPY=//p')
check "a retagged copy was made, the original is unchanged" '[ -n "$copy" ] && python3 "$HERE/tools/macbox-sim-retag.py" --check "$APP" >/dev/null; [ $? = 2 ]'
check "the copy is platform 6 (Mac Catalyst)" '"$OTOOL" -l "$copy/UIKitTap" | grep -A3 LC_BUILD_VERSION | grep -q "platform 6"'
check "retagging is idempotent" 'python3 "$HERE/tools/macbox-sim-retag.py" "$copy" | grep -q "retagged 0 load"'
sleep 2; "$HERE/../gui/gui-ctl.sh" screenshot "$SHOTS/20-sim-app-launched.png" >/dev/null
bb=$(convert "$SHOTS/20-sim-app-launched.png" -fuzz 8% -fill black +opaque 'rgb(0,0,255)' -trim -format '%wx%h%X%Y' info:)
w=${bb%%x*}; r=${bb#*x}; h=${r%%+*}; r=${r#*+}; x=${r%%+*}; y=${r#*+}
xdotool mousemove $((x + w / 2)) $((y + h / 2)) click 1; sleep 1.5
"$HERE/../gui/gui-ctl.sh" screenshot "$SHOTS/21-sim-app-after-tap.png" >/dev/null
check "tap reached the simulator-built app (TAP 1)" 'grep -q "TAP 1 received" /tmp/sim-run.log'
grep -v 'Validation\|shader\|Fontconfig\|convertFont' /tmp/sim-run.log | tail -5
"$HERE/../gui/gui-ctl.sh" kill '.*UIKitTa[p]'; sleep 1

echo "-- 3. same app linked with chained fixups (LC_DYLD_CHAINED_FIXUPS, what Xcode emits for iOS 13.4+)"
LDEXTRA=-fixup_chains "$HERE/build-app.sh" --sim --bundle org.macbox.uikittap -o "$A/UIKitTapChained" "$HERE/apps/uikit_tap.m" >/dev/null
"$OTOOL" -l "$A/UIKitTapChained.app/UIKitTapChained" | grep -E 'LC_DYLD_CHAINED_FIXUPS|LC_DYLD_INFO' | sort | uniq -c
if info=$("$HERE/run-uikit-app.sh" -w 30 -l /tmp/sim-chained.log "$A/UIKitTapChained.app" 2>&1); then echo "chained: window $(echo "$info" | grep WINDOW_GEOMETRY)"; CH=1; else echo "chained: no window"; tail -5 /tmp/sim-chained.log; CH=0; fi
echo "RESULT chained-fixups simulator binary runs: $CH"
"$HERE/../gui/gui-ctl.sh" kill '.*UIKitTapChaine[d]'; sleep 1

echo "-- 4. without the /System/Library/Frameworks/UIKit.framework/UIKit stub"
"$HERE/install-uikit.sh" --no-ios-path >/dev/null
if info=$("$HERE/run-uikit-app.sh" -w 30 -l /tmp/sim-nostub.log "$APP" 2>&1); then echo "no stub: window"; NS=1; else echo "no stub: no window"; grep -v 'Validation\|shader' /tmp/sim-nostub.log | head -4; NS=0; fi
echo "RESULT runs without iOS-path stub: $NS"
"$HERE/../gui/gui-ctl.sh" kill '.*UIKitTa[p]'; sleep 1
"$HERE/install-uikit.sh" >/dev/null
"$HERE/../gui/gui-ctl.sh" kill '.*UIKitTa[p]' 2>/dev/null; sleep 1
echo "sim e2e: $ok passed, $bad failed"
[ $bad = 0 ]
