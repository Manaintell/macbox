#!/usr/bin/env bash
# samples-e2e.sh <shots-dir> - the six coverage samples (tests/coverage/samples/*.m, unmodified)
# built with the shims in tests/coverage/shims (a main and, for the fragments, an app delegate;
# 06 gets the scene manifest it expects in its Info.plist), launched on the 393x852 device screen
# and driven a little. Checks are on pixels (the samples do not log) plus the shims' own lines.
SHOTS=${1:-/tmp/uikit-shots}
export MACBOX_UIKIT_SCREEN=393x852
. "$(dirname "$0")/lib-e2e.sh"
S=$E2E_HERE/tests/coverage/samples; M=$E2E_HERE/tests/coverage/shims
A=$OUT/apps/samples; mkdir -p "$A"
kill_sample() { "$E2E_HERE/../gui/gui-ctl.sh" kill "$1" >/dev/null 2>&1; sleep 1; }
# helpers: y of the lowest row in column X (between Y1 and Y2) whose pixel satisfies PRED
lowest() { local pred=$1 name=$2 x=$3 y1=$4 y2=$5 y; for y in $(seq "$y2" -2 "$y1"); do $pred "$(px "$name" "$x" "$y")" && { echo "$y"; return 0; }; done; return 1; }
islight() { read -r r g b < <(rgb "$1"); [ "$r" -gt 225 ] && [ "$g" -gt 225 ] && [ "$b" -gt 225 ]; }
run_sample() { # NN name files... -- extra build args
	local nn=$1 name=$2; shift 2
	kill_sample "$name"
	if ! "$E2E_HERE/build-app.sh" --bundle "com.macbox.sample.$nn" -o "$A/$name" "$@" > "/tmp/sample-$nn.build" 2>&1; then
		check "$nn builds" false; cat "/tmp/sample-$nn.build" | head -20; return 1
	fi
	check "$nn: the unmodified sample compiles and links with its shim" 'true'
	e2e_launch "$A/$name.app" "/tmp/sample-$nn.log" || { check "$nn launches" false; return 1; }
	sleep 1
}

# --- 01: table + navigation to-do list ---------------------------------------------------------
run_sample 01 Sample01 "$S/01_todo_list.m" "$M/01_main.m" && {
	shot 180-sample01-todo
	check "01: rows Milk/Eggs drawn under the navigation bar, + in the bar" 'anyof isdark 180-sample01-todo 16 106 100 26 && anyof isdark 180-sample01-todo 16 150 100 26 && anyof isblue 180-sample01-todo 352 64 32 26'
	tap 196 120; sleep 0.6; shot 181-sample01-detail
	check "01: tapping Milk pushes a detail controller with a back button" '! anyof isdark 181-sample01-detail 16 106 100 26 && anyof isblue 181-sample01-detail 0 64 16 26'
	tap 30 76; sleep 0.6
	tap 369 76; sleep 0.6; shot 182-sample01-alert
	check "01: + presents the New item alert over a dimmed list" 'anyof isgray 182-sample01-alert 16 150 100 26'
	typetext "Bread"
	yb=$(lowest islight 182-sample01-alert 280 300 700)   # the alert box bottom, right of the button separator
	if [ -n "$yb" ]; then tap 280 $((yb - 20)); sleep 0.8; fi
	shot 183-sample01-added
	check "01: typing Bread and tapping Add adds a third row" 'anyof isdark 183-sample01-added 16 194 100 26'
	kill_sample Sample01
}

# --- 02: Auto Layout login form ---------------------------------------------------------------
run_sample 02 Sample02 "$S/02_login_form.m" "$M/02_main.m" && {
	shot 184-sample02-login
	check "02: stack centred: email field border around y 362..406" 'anyof isgray 184-sample02-login 20 360 353 50'
	tap 196 384; typetext "me@example.com"; keys Return; typetext "secret"
	shot 185-sample02-typed
	check "02: typed email shows in the field, Return moved to the password field (secure bullets)" 'anyof isdark 185-sample02-typed 26 372 180 26 && anyof isdark 185-sample02-typed 26 420 120 26'
	kill_sample Sample02
}

# --- 03: collection-view gallery + zooming detail -------------------------------------------------
P3=$(mktemp -d)
python3 - "$P3" <<'PY'
import os, struct, sys, zlib
def png(path, w, h, rgb):
    raw = b''.join(b'\x00' + bytes(rgb + (255,)) * w for _ in range(h))
    def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    open(path, 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))
for i, c in enumerate([(220, 40, 40), (40, 180, 60), (40, 80, 220), (240, 150, 20), (150, 60, 200)]):
    png(os.path.join(sys.argv[1], 'photo%d.png' % i), 400, 300, c)
PY
run_sample 03 Sample03 "$S/03_gallery.m" "$M/03_main.m" --resource "$P3" && {
	shot 186-sample03-gallery
	check "03: 100x100 photo cells (photo0 red at item 0, photo1 green at item 1)" 'isred "$(px 186-sample03-gallery 58 156)" && isgreen "$(px 186-sample03-gallery 196 156)"'
	tap 58 156; sleep 0.8; shot 187-sample03-zoom
	check "03: selecting a photo pushes the zooming detail (photo1, green)" 'isgreen "$(px 187-sample03-zoom 100 160)"'
	kill_sample Sample03
}
rm -rf "$P3"

# --- 04: tab bar settings ---------------------------------------------------------------------
run_sample 04 Sample04 "$S/04_settings.m" "$M/04_main.m" && {
	shot 188-sample04-tabs
	check "04: tab bar with Favorites (system star) selected in blue, Settings grey" 'anyof isblue 188-sample04-tabs 83 774 30 26 && ! anyof isblue 188-sample04-tabs 279 774 30 26'
	tap 294 789; sleep 0.6; shot 189-sample04-settings
	check "04: Settings tab: its gear icon turns blue; inset grouped rows on a grey background" 'anyof isblue 189-sample04-settings 279 774 30 26 && read -r r g b < <(rgb "$(px 189-sample04-settings 8 300)") && [ $r -lt 248 ] && [ $b -ge $r ]'
	kill_sample Sample04
}

# --- 05: gestures and animations ----------------------------------------------------------------
run_sample 05 Sample05 "$S/05_animation_gestures.m" "$M/05_main.m" && {
	shot 190-sample05-card
	check "05: the card (blue, 300x200 at 40,120) is presented full screen" 'grep -q "SHIM card presented" $LOG && isblue "$(px 190-sample05-card 190 220)"'
	drag 190 220 250 300 10; sleep 1.2; shot 191-sample05-panned
	check "05: after a pan the card springs back to the view's centre (blue at 196,426, not at 60,140)" 'isblue "$(px 191-sample05-panned 196 426)" && ! isblue "$(px 191-sample05-panned 60 140)"'
	drag 380 760 80 760 4; sleep 1
	check "05: a left swipe dismisses the card controller" 'grep -q "SHIM card dismissed" $LOG'
	kill_sample Sample05
}

# --- 06: scene-based template ---------------------------------------------------------------------
run_sample 06 Sample06 "$S/06_scene_app.m" --plist "$M/06-Info.plist" && {
	shot 192-sample06-scene
	check "06: the scene delegate's window shows Hello centred in a navigation controller (content 98..852, centre y 475)" 'anyof isdark 192-sample06-scene 160 460 75 30 && ! anyof isdark 192-sample06-scene 20 200 100 100'
	kill_sample Sample06
}
echo "samples e2e: $ok passed, $bad failed"
[ $bad = 0 ]
