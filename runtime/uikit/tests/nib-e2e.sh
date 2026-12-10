#!/usr/bin/env bash
# nib-e2e.sh <shots-dir> - generated NIBArchive nib + storyboard loaded by apps/uikit_nib.m.
set -uo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
SHOTS=${1:-/tmp/uikit-shots}; mkdir -p "$SHOTS"
OUT=${UIKIT_OUT:-$HOME/uikit-out}; export DISPLAY=${DISPLAY:-:99}
A=$OUT/apps/nib; mkdir -p "$A"; LOG=/tmp/uikit_nib.log
"$HERE/build-app.sh" --bundle org.macbox.uikitnib -o "$A/UIKitNib" "$HERE/apps/uikit_nib.m" >/dev/null || exit 1
python3 "$HERE/tests/make-test-nibs.py" "$A/UIKitNib.app"
python3 "$HERE/tools/nibarchive.py" stats "$A/UIKitNib.app/Hello.nib" "$A"/UIKitNib.app/Main.storyboardc/*.nib
ok=0; bad=0
check() { if eval "$2"; then echo "CHECK ok   $1"; ok=$((ok+1)); else echo "CHECK FAIL $1"; bad=$((bad+1)); fi; }
info=$(MACBOX_UIKIT_TRACE_NIB=1 "$HERE/run-uikit-app.sh" -w 60 -l $LOG "$A/UIKitNib.app"); echo "$info"
sleep 3
"$HERE/../gui/gui-ctl.sh" windows
"$HERE/../gui/gui-ctl.sh" screenshot "$SHOTS/40-nib-storyboard-launched.png" >/dev/null
check "Info.plist UIMainStoryboardFile built the main window" 'grep -q "window-from-storyboard=yes root=NibStoryVC" $LOG'
check "storyboard VC view loaded from its view nib, outlet connected" 'grep -q "NIB storyboard VC viewDidLoad: title=Storyboard VC titleLabel=Hello from Main.storyboard view=390x260 storyboard=yes" $LOG'
check "initWithNibName: outlets view/label/custom connected" 'grep -q "NIB Hello.nib viewDidLoad: label=Loaded from Hello.nib custom=NibCustomView viaCoder=1 awoke=1 subviews=3" $LOG'
check "custom class decoded with initWithCoder: and got awakeFromNib" 'grep -q "NibCustomView initWithCoder" $LOG && grep -q "awakeFromNib tag=42" $LOG'
# click the purple nib button (bg 0.5,0,0.7 -> rgb(127,0,178))
bb=$(convert "$SHOTS/40-nib-storyboard-launched.png" -fuzz 6% -fill black +opaque 'rgb(127,0,178)' -trim -format '%wx%h%X%Y' info:)
w=${bb%%x*}; r=${bb#*x}; h=${r%%+*}; r=${r#*+}; x=${r%%+*}; y=${r#*+}; echo "nib button bbox $bb"
xdotool mousemove $((x + w / 2)) $((y + h / 2)) click 1; sleep 1.5
"$HERE/../gui/gui-ctl.sh" screenshot "$SHOTS/41-nib-after-tap.png" >/dev/null
check "action connection from the nib fired (tapped: 1)" 'grep -q "NIB action tapped: 1 from UIButton" $LOG'
grep -E '^NIB|uikit-nib\] (class|outlet|nib)' $LOG | head -20
echo "nib e2e: $ok passed, $bad failed"
"$HERE/../gui/gui-ctl.sh" kill '.*UIKitNi[b]' 2>/dev/null
[ $bad = 0 ]
