#!/usr/bin/env bash
# run-e2e.sh - end-to-end check of runtime/fonts in a macbox-uikit (or macbox-darling + UIKit)
# sandbox. Needs sudo (installs into /usr/local and /etc/fonts). Writes everything to OUT.
#
#   runtime/fonts/tests/run-e2e.sh [OUT]          (default ~/fonts-e2e)
#
# A  stock      : no macbox font files installed, no shim (Darling as shipped)
# B  installed  : install-fonts.sh (map + substitutes + icons + shim) and the app run with
#                 DYLD_INSERT_LIBRARIES=libmacbox-fonts.dylib
# C  launcher   : no shim; register-app-fonts.sh sets FONTCONFIG_FILE for the bundle's fonts
# For each run: window screenshot, app log; then per-row pixel diffs (B vs A, C vs A) and the
# measurement JSON (measure_darling) for A and B. Prints RESULT lines.
set -uo pipefail
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
F=$(cd "$HERE/.." && pwd); R=$(cd "$F/.." && pwd)
OUT=${1:-$HOME/fonts-e2e}; W=$OUT/work; mkdir -p "$W" "$OUT/shots"
export DISPLAY=${DISPLAY:-:99}
GUI=${MACBOX_GUI_DIR:-/opt/macbox/runtime/gui}; [ -x "$GUI/run-gui-app.sh" ] || GUI=$R/gui
UIKIT=${MACBOX_UIKIT_DIR:-/opt/macbox/runtime/uikit}; [ -x "$UIKIT/build-app.sh" ] || UIKIT=$R/uikit
MACCC=$R/scripts/mac-cc
SHIM_DARLING=/Volumes/SystemRoot/usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib
log() { echo "== $*"; }

# ---------------------------------------------------------------- build
log "fetch test fonts"
"$F/install-fonts.sh" --with-test-fonts "$W/testfonts" --only test --cache "$W/cache" || exit 1
log "build shim, apps, measure tool"
"$F/shim/build-shim.sh" "$W/shim" || exit 1
"$MACCC" -O1 -I"$F/shim" -framework AppKit -framework CoreText -framework CoreGraphics -o "$W/fonts_appkit" "$F/tests/apps/fonts_appkit.m" || exit 1
"$MACCC" -O1 -I"$F/shim" -framework AppKit -o "$W/measure_darling" "$F/measure/measure_darling.m" || exit 1
"$MACCC" -O1 -I"$F/shim" -framework AppKit -o "$W/symbols_gallery" "$F/tests/apps/symbols_gallery.m" || exit 1
rm -rf "$W/FontsAppKit.app"; "$R/scripts/mac-bundle" "$W/fonts_appkit" dev.macbox.fontsappkit "$W/FontsAppKit.app" >/dev/null
A=$W/FontsAppKit.app/Contents
mkdir -p "$A/Resources/Fonts" "$A/Resources/Runtime"
cp "$W/testfonts/"{Lobster-Regular,Lato-Regular,Lato-Bold}.ttf "$A/Resources/Fonts/"
cp "$W/testfonts/"{RobotoSlab-Bold,fa-solid-900}.ttf "$A/Resources/Runtime/"
python3 -I - "$A/Info.plist" <<'PY'
import plistlib, sys
p = sys.argv[1]; d = plistlib.load(open(p, 'rb')); d['ATSApplicationFontsPath'] = 'Fonts'; plistlib.dump(d, open(p, 'wb'))
PY
"$UIKIT/build-app.sh" --bundle dev.macbox.fontsuikit -o "$W/FontsUIKit" "$F/tests/apps/fonts_uikit.m" >/dev/null || exit 1
U=$W/FontsUIKit.app
mkdir -p "$U/Runtime"; cp "$W/testfonts/"{Lobster-Regular,Lato-Bold}.ttf "$U/"; cp "$W/testfonts/RobotoSlab-Bold.ttf" "$U/Runtime/"
python3 -I - "$U/Info.plist" <<'PY'
import plistlib, sys
p = sys.argv[1]; d = plistlib.load(open(p, 'rb')); d['UIAppFonts'] = ['Lobster-Regular.ttf', 'Lato-Bold.ttf']; plistlib.dump(d, open(p, 'wb'))
PY

# ---------------------------------------------------------------- runs
shot() {   # tag app title -> screenshot of the app window, app log
	local tag=$1 app=$2 title=$3 runner=$GUI/run-gui-app.sh targs=(--title "$3")
	case "$app" in *FontsUIKit*|*UIKitFontsBold*) runner=$UIKIT/run-uikit-app.sh; targs=() ;; esac   # UIKit window name varies: wait for any new window
	local o; o=$("$runner" "${targs[@]}" --timeout 90 --log "$OUT/$tag.log" "$app" 2>&1)
	local wid; wid=$(echo "$o" | sed -n 's/^WINDOW_ID=//p' | tail -1)
	if [ -z "$wid" ]; then echo "$o" | tail -5; echo "RESULT $tag window=none"; return 1; fi
	sleep 3
	import -window "$wid" "$OUT/shots/$tag.png"
	echo "$o" | grep -E 'WINDOW_GEOMETRY|TIME_TO_WINDOW' | sed "s/^/$tag /"
	"$GUI/gui-ctl.sh" kill '.*fonts_appki[t]' 2>/dev/null; "$GUI/gui-ctl.sh" kill '.*FontsUIKi[t]' 2>/dev/null; "$GUI/gui-ctl.sh" kill '.*UIKitFontsBol[d]' 2>/dev/null
	for _ in $(seq 1 30); do [ -z "$(xdotool search --onlyvisible --name . 2>/dev/null)" ] && break; sleep 0.2; done
	echo "$tag windows left after kill: $(xdotool search --onlyvisible --name . 2>/dev/null | wc -l)"
}
measure() { timeout 120 darling shell "/Volumes/SystemRoot$W/measure_darling" >"$OUT/$1.json" 2>"$OUT/$1.err"; echo "measure $1 rc=$?"; }

log "A: stock"
ls /etc/fonts/conf.d | grep -c macbox | sed 's/^/macbox confs present before install: /'
shot A-appkit "$W/FontsAppKit.app" 'macbox fonts appkit'
shot A-uikit "$U" -
measure darling-metrics-stock
for n in Helvetica HelveticaNeue ArialMT TimesNewRomanPSMT Times-Roman Georgia CourierNewPSMT Courier Menlo-Regular Monaco Avenir-Book AvenirNext-Regular PingFangSC-Regular HiraginoSans-W3 AppleColorEmoji LucidaGrande SFMono-Regular SFProRounded-Regular NewYork-Regular SFProDisplay-Regular 'San Francisco'; do
	echo "STOCKMATCH $n -> $(fc-match "$n" | cut -d: -f1)"   # fc-match parses names like Cocotron's FcNameParse
done

log "install"
sudo "$F/install-fonts.sh" --with-cjk --shim "$W/shim/libmacbox-fonts.dylib" --cache "$W/cache" || exit 1

log "B: installed + shim"
export DYLD_INSERT_LIBRARIES=$SHIM_DARLING MACBOX_FONTS_TRACE=1
shot B-appkit "$W/FontsAppKit.app" 'macbox fonts appkit'
shot B-uikit "$U" -
measure darling-metrics-after
o=$("$GUI/run-gui-app.sh" --title 'macbox symbols gallery' --timeout 90 --log "$OUT/G-gallery.log" "$W/symbols_gallery" "$F/symbols/common-names.txt" 2>&1)
wid=$(echo "$o" | sed -n 's/^WINDOW_ID=//p' | tail -1); sleep 4
[ -n "$wid" ] && import -window "$wid" "$OUT/shots/G-gallery.png"; "$GUI/gui-ctl.sh" kill '.*symbols_galler[y]' 2>/dev/null; sleep 1
echo "RESULT gallery window=${wid:-none} placeholders=$(grep -c 'macbox-symbols\] no open icon' "$OUT/G-gallery.log")"
log "D: bundle installed in the prefix's /Applications (shim copies fonts to /tmp/macbox-fonts-<uid>)"
PREFIX=${DPREFIX:-$HOME/.darling}; rm -rf "$PREFIX/Applications/FontsAppKit.app"; mkdir -p "$PREFIX/Applications"
cp -a "$W/FontsAppKit.app" "$PREFIX/Applications/"
shot D-appkit-prefix /Applications/FontsAppKit.app/Contents/MacOS/fonts_appkit 'macbox fonts appkit'
grep -E '^ROW (0|2|4) ' "$OUT/D-appkit-prefix.log" | sed 's/^/D /'
log "uikit bold system font under map + shim (runtime/uikit apps/uikit_fonts.m)"
if [ -f "$UIKIT/apps/uikit_fonts.m" ]; then
	"$UIKIT/build-app.sh" --bundle dev.macbox.uikitfonts -o "$W/UIKitFontsBold" "$UIKIT/apps/uikit_fonts.m" >/dev/null &&
	MACBOX_UIKIT_TRACE_FONTS=1 shot E-uikit-bold "$W/UIKitFontsBold.app" -
	grep -hE 'bold system font|^FONT ' "$OUT/E-uikit-bold.log" | sed 's/^/E /'
fi
unset DYLD_INSERT_LIBRARIES MACBOX_FONTS_TRACE

log "C: launcher only (FONTCONFIG_FILE), no shim"
eval "$("$F/register-app-fonts.sh" "$W/FontsAppKit.app")"
shot C-appkit "$W/FontsAppKit.app" 'macbox fonts appkit'
eval "$("$F/register-app-fonts.sh" "$U")"
shot C-uikit "$U" -
unset FONTCONFIG_FILE
log "C2: launcher only, bundle in the prefix"
eval "$("$F/register-app-fonts.sh" "$PREFIX/Applications/FontsAppKit.app")"
shot C2-appkit-prefix /Applications/FontsAppKit.app/Contents/MacOS/fonts_appkit 'macbox fonts appkit'
unset FONTCONFIG_FILE

# ---------------------------------------------------------------- row diffs
log "row diffs"
rowdiff() {   # name a b content_height rowY rowH -> differing pixels in that row band
	local ih; ih=$(identify -format %h "$2")
	local top=$(( ih - $4 + $5 )) w; w=$(identify -format %w "$2")
	convert "$2" -crop "${w}x$6+0+$top" +repage "$W/ra.png"; convert "$3" -crop "${w}x$6+0+$top" +repage "$W/rb.png"
	compare -metric AE "$W/ra.png" "$W/rb.png" null: 2>&1 | cut -d' ' -f1
}
for pair in "B-appkit A-appkit 700" "C-appkit A-appkit 700" "D-appkit-prefix A-appkit 700" "C2-appkit-prefix A-appkit 700" "B-uikit A-uikit 420" "C-uikit A-uikit 420"; do
	set -- $pair
	[ -f "$OUT/shots/$1.png" ] && [ -f "$OUT/shots/$2.png" ] || continue
	logf=$OUT/${1}.log; [ -f "$logf" ] || continue
	grep -E '^(UI)?ROW ' "$logf" | while read -r tag i y h rest; do
		yy=${y#y=}; req=$(echo "$rest" | sed -n 's/.*req=\([^ ]*\).*/\1/p'); [ -z "$req" ] && req=$(echo "$h" | sed -n 's/req=//p')
		case "$h" in h=*) hh=${h#h=} ;; *) hh=40 ;; esac
		echo "RESULT diff $1-vs-$2 row=$i req=$req pixels=$(rowdiff x "$OUT/shots/$1.png" "$OUT/shots/$2.png" "$3" "$yy" "$hh")"
	done
done
grep -hE '^(ROW|UIROW|REG|UIREG|FAMILIES|UIFAMILIES|SYMBOL|UISYMBOL|CACHE|UNREG|REREG) ' "$OUT"/*.log | sed 's/^/LOG /'
grep -h 'macbox-symbols\|\[macbox-fonts\] register' "$OUT"/B-*.log | sort | uniq -c | head -20
fc-match 'San Francisco:bold'
echo "DONE $OUT"
