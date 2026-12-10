#!/usr/bin/env bash
# anim-e2e.sh <shots-dir> - UIView animations on the 60 Hz CADisplayLink (apps/uikit_anim.m):
# model vs on-screen values, timing curves, completion order, delays, springs, additive
# interruption, Auto Layout inside an animation block, alpha/colour drawing, CADisplayLink,
# animated push/pop and present/dismiss, cross-dissolve. Samples are the app's own readings of the
# on-screen frame; screenshots are taken in the middle of animations.
SHOTS=${1:-/tmp/uikit-shots}
export MACBOX_UIKIT_SCREEN=393x852
. "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitAnim
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitAni[m]"
e2e_build "$APP" "$E2E_HERE/apps/uikit_anim.m" || exit 1
MACBOX_UIKIT_TRACE=anim,nav e2e_launch "$APP.app" /tmp/uikit_anim.log || exit 1
press() { xdotool mousemove $((OX + $1)) $((OY + $2)) click 1; }     # no wait
samples() { since | grep "^SAMPLE $1 " | sed -E 's/^SAMPLE [a-zA-Z]+ t=([0-9-]+) [a-z]+=([0-9.-]+).*/\1 \2/'; }
# value of the sample closest to time T (ms)
at() { samples "$1" | awk -v T="$2" 'BEGIN{b=1e9} {d=$1-T; if (d<0) d=-d; if (d<b) {b=d; v=$2}} END{print v}'; }
tms() { since | grep -m1 -- "$1" | sed -E 's/.* t=([0-9]+).*/\1/'; }
within() { [ -n "$1" ] && awk -v x="$1" -v lo="$2" -v hi="$3" 'BEGIN{exit !(x>=lo && x<=hi)}'; }
row0=118; row1=154   # button rows (content y)

# --- move: 2 s ease-in-out, model at once, 60 Hz --------------------------------------------------
mark; press 40 $row0; sleep 1.0; shot 160-anim-move-midway; sleep 1.4
check "model value at once: frame x 220 (center 260) while the screen still shows x 20" \
	'has "ANIM move model={{220, 100}, {80, 80}} shown={{20, 100}, {80, 80}} center={260, 140}"'
check "ease-in-out: x(500 ms) below linear (70), x(1000 ms) about halfway (110..130), x(1500 ms) above linear (170)" \
	'within "$(at move 500)" 25 65 && within "$(at move 1000)" 110 130 && within "$(at move 1500)" 175 215'
check "on-screen x never goes backwards and ends at 220; completion finished=1 after 2.0 s" \
	'[ "$(samples move | awk "BEGIN{p=-1;ok=1} {if (\$2<p-0.01) ok=0; p=\$2} END{print ok}")" = 1 ] && within "$(tms "ANIM move done finished=1")" 1950 2150 && has "ANIM move done finished=1 t=[0-9]* shown={{220, 100}"'
frames=$(since | grep -m1 "end #1 after" | sed -E 's/.*after ([0-9.]+) s, ([0-9]+) frames.*/\2/')
check "display link: the 2 s animation was drawn in >= 100 frames (>= 50 fps); measured $frames" '[ -n "$frames" ] && [ "$frames" -ge 100 ]'
check "pixels at 1.0 s: the red box is in the middle (x 120..200), not at the start or the end" \
	'isred "$(px 160-anim-move-midway 160 238)" && ! isred "$(px 160-anim-move-midway 40 238)" && ! isred "$(px 160-anim-move-midway 290 238)"'

# --- completion order -------------------------------------------------------------------------
mark; press 117 $row0; sleep 1.4
order=$(since | grep "^ANIM order" | sed -E 's/^ANIM order ([A-Z]).*/\1/' | tr -d "\n")
check "completions in end order: G (nothing animated, next turn), C 0.3, E (chained 0.2), B 0.6 and F (0.3 delay + 0.3), D 0.9: $order" \
	'[ "$order" = GCEBFD ] || [ "$order" = GCEFBD ]'
check "completion times: C ~300, E ~500, B ~600, F ~600, D ~900 ms (+-80)" \
	'within "$(tms "ANIM order C")" 290 380 && within "$(tms "ANIM order E")" 490 600 && within "$(tms "ANIM order B")" 590 680 && within "$(tms "ANIM order F")" 590 680 && within "$(tms "ANIM order D")" 890 980 && within "$(tms "ANIM order G")" 0 100'
check "delay: the delayed view stays at x 300 until 0.3 s, then moves" 'within "$(at orderF 200)" 299.9 300.1 && within "$(at orderF 500)" 200 290'

# --- spring -----------------------------------------------------------------------------------
mark; press 194 $row0; sleep 1.2
peak=$(samples spring | awk 'BEGIN{m=0} {if ($2>m) m=$2} END{print m}')
check "spring (damping 0.5): overshoots past 220 (peak $peak > 235), settles at 220, done at 0.8 s" \
	'within "$peak" 235 270 && has "ANIM spring done t=[0-9]* shown={{220, 200}" && within "$(tms "ANIM spring done")" 780 900'

# --- alpha and colour -------------------------------------------------------------------------
mark; press 271 $row0; sleep 1.0; shot 161-anim-fade-midway; sleep 1.4
check "alpha model at once (0.20) while the screen shows 1.00; linear: ~0.60 at 1.0 s; ends 0.20" \
	'has "ANIM fade model alpha=0.20 shownAlpha=1.00" && within "$(at fade 1000)" 0.53 0.67 && has "ANIM fade done t=[0-9]* alpha=0.20"'
check "pixels at 1.0 s: red->blue at alpha 0.6 over white is a light purple (r, b > 130, g < r and b)" \
	'read -r r g b < <(rgb "$(px 161-anim-fade-midway 260 238)"); [ $r -gt 130 ] && [ $b -gt 130 ] && [ $g -lt $r ] && [ $g -lt $b ] && [ $r -lt 240 ]'

# --- additive interruption ------------------------------------------------------------------------
mark; press 348 $row0; sleep 1.3
check "a second animation of the same frame starts from what is on screen (x ~104)" 'within "$(since | grep -m1 "second starts at shown" | sed -E "s/.*x=([0-9.]+).*/\1/")" 90 120'
check "both completions run with finished=1, the shorter one first; ends at x 100" \
	'a=$(tms "ANIM intr second done finished=1"); b=$(tms "ANIM intr first done finished=1"); within "$a" 650 800 && within "$b" 950 1100 && has "first done finished=1 t=[0-9]* shown={{100, 200}"'

# --- Auto Layout in an animation block --------------------------------------------------------------
mark; press 40 $row1; sleep 0.9
check "constraint constant + layoutIfNeeded in the block: model height 140 at once, screen 40 -> 140" \
	'has "ANIM layout model={{20, 300}, {60, 140}} shown={{20, 300}, {60, 40}}" && within "$(at layout 250)" 60 130 && has "ANIM layout done t=[0-9]* model={{20, 300}, {60, 140}} shown={{20, 300}, {60, 140}}"'

# --- CADisplayLink ----------------------------------------------------------------------------------
mark; press 117 $row1; sleep 1.5
line=$(since | grep -m1 "^ANIM link"); echo "$line"
check "CADisplayLink: 55..62 callbacks in 1 s, mean interval 16.7 ms (+-1.5)" \
	'n=$(echo "$line" | sed -E "s/.*frames=([0-9]+).*/\1/"); m=$(echo "$line" | sed -E "s/.*mean_ms=([0-9.]+).*/\1/"); within "$n" 55 62 && within "$m" 15.2 18.2'

# --- animated push and pop --------------------------------------------------------------------------
mark; press 194 $row1; sleep 0.18; shot 162-anim-push-midway; sleep 0.8
seg=$(since | grep -E "^(LIFE|ANIM push)" | tr "\n" "|")
check "push: will* at once, did* after the slide (callback order unchanged)" \
	'[ "$seg" = "LIFE Anim viewWillDisappear|LIFE Pushed viewWillAppear animated=1|ANIM push called t=$(tms "ANIM push called")|LIFE Anim viewDidDisappear|LIFE Pushed viewDidAppear|" ]'
check "push slide: the new view comes in from the right (x > 250 early, 0 by 0.45 s)" \
	'within "$(samples push | head -1 | cut -d" " -f2)" 250 393 && within "$(at push 450)" 0 0.5'
check "pixels mid-push: new (green) view on the right, old content (yellow label) shifted left into x 30" \
	'read -r r g b < <(rgb "$(px 162-anim-push-midway 360 400)"); [ $g -gt 240 ] && [ $r -lt 240 ] && read -r r g b < <(rgb "$(px 162-anim-push-midway 30 400)") && [ $r -gt 200 ] && [ $b -lt 100 ]'
mark; tap 30 76; sleep 0.4
check "pop slide: Pushed willDisappear, Anim willAppear, Pushed didDisappear, Anim didAppear" \
	'[ "$(since | grep ^LIFE | tr "\n" "|")" = "LIFE Pushed viewWillDisappear|LIFE Anim viewWillAppear animated=1|LIFE Pushed viewDidDisappear|LIFE Anim viewDidAppear|" ]'

# --- animated present and dismiss -------------------------------------------------------------------
mark; press 271 $row1; sleep 0.2; shot 163-anim-present-midway; sleep 0.8
check "present: sheet slides up (y > 500 early, 64 at the end), completion after the slide (0.40..0.55 s)" \
	'within "$(samples modal | head -1 | cut -d" " -f2)" 500 852 && within "$(at modal 500)" 63.5 64.5 && within "$(tms "ANIM modal presented")" 400 560'
check "pixels mid-present: presenter dimmed (grey, not white) above the sliding sheet" 'isgray "$(px 163-anim-present-midway 196 30)"'
mark; tap 362 86; sleep 0.8
check "dismiss: Modal disappears after the slide down, completion at 0.35..0.5 s" 'has "LIFE Modal viewDidDisappear" && within "$(tms "ANIM modal dismissed")" 330 520'

# --- cross dissolve ---------------------------------------------------------------------------------
mark; press 348 $row1; sleep 0.8
check "transitionWithView cross dissolve: the label fades in (alpha ~0.5 at 0.2 s), text After, alpha 1 at the end" \
	'within "$(at cross 200)" 0.3 0.7 && has "ANIM cross done t=[0-9]* text=After alpha=1.00"'
shot 164-anim-after
echo "-- app log (ANIM lines):"; grep "^ANIM\|end #" $LOG | tail -40
echo "anim e2e: $ok passed, $bad failed"
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitAni[m]"
[ $bad = 0 ]
