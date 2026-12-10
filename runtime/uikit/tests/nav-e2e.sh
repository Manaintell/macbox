#!/usr/bin/env bash
# nav-e2e.sh <shots-dir> - UINavigationController and the UIViewController lifecycle
# (apps/uikit_nav.m): push/pop through the button, the bar's back button and a bar button item;
# checks UIKit's callback order from the app's own log and the bar's pixels.
SHOTS=${1:-/tmp/uikit-shots}; . "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitNav
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitNa[v]"
e2e_build "$APP" "$E2E_HERE/apps/uikit_nav.m" || exit 1
e2e_launch "$APP.app" /tmp/uikit_nav.log || exit 1
shot 60-nav-root
check "launch: Inbox viewDidLoad, viewWillAppear, viewDidAppear in order" \
	'[ "$(grep -E "^LIFE Inbox" $LOG | head -3 | awk "{print \$3}" | tr "\n" " ")" = "viewDidLoad viewWillAppear viewDidAppear " ]'
check "launch: window is the 390x750 phone screen" 'grep -q "^READY window 390x750" $LOG'
check "nav bar: grey hairline under the bar (y 42..45) over a white view at (120,300)" 'anyof isgray 60-nav-root 100 42 40 4 && iswhite "$(px 60-nav-root 120 300)"'
check "nav bar: right + item drawn in blue (x 352..380, y 10..34)" 'anyof isblue 60-nav-root 352 10 28 24'
check "root view below the bar: Open detail button is blue at (195,44+135)" 'isblue "$(px 60-nav-root 195 179)"'

# bar button item "+" (right): counts
mark; tap 365 22; tap 365 22
check "right bar button (+) target/action fired twice" '[ "$(count "^ACTION add")" = 2 ] && has "ACTION add 2"'
# editButtonItem toggles setEditing:animated: and its title Edit <-> Done
mark; tap 30 22
check "editButtonItem: setEditing YES, title Done" 'has "ACTION editing 1 button Done"'
tap 30 22
check "editButtonItem: second tap setEditing NO, title Edit" 'has "ACTION editing 0 button Edit"'

# push Detail
mark; tap 195 179
seg=$(since | grep -E "^(LIFE|NAV)")
check "push: Detail viewDidLoad, then Inbox willDisappear, Detail willAppear, Inbox didDisappear, Detail didAppear" \
	'[ "$(echo "$seg" | grep ^LIFE | tr "\n" "|")" = "LIFE Detail viewDidLoad|LIFE Inbox viewWillDisappear|LIFE Detail viewWillAppear|LIFE Inbox viewDidDisappear|LIFE Detail viewDidAppear|" ]'
check "push: delegate willShow before didShow" 'echo "$seg" | grep -q "NAV willShow Detail" && echo "$seg" | grep -A9 "NAV willShow Detail" | grep -q "NAV didShow Detail"'
check "push: stack Inbox > Detail" 'has "STACK Inbox > Detail"'
shot 61-nav-detail
check "detail: green background below the bar at (20,600)" 'read -r r g b < <(rgb "$(px 61-nav-detail 20 600)"); [ $g -gt 240 ] && [ $r -lt 240 ]'
check "detail: back chevron drawn in the tint colour (x 0..14, y 10..34)" 'anyof isblue 61-nav-detail 0 10 14 24'

# deeper, then back button
mark; tap 195 174
check "push Level 3: stack Inbox > Detail > Level 3" 'has "STACK Inbox > Detail > Level 3"'
shot 62-nav-level3
mark; tap 30 22
seg=$(since | grep -E "^LIFE")
check "back button pops: Level3 willDisappear, Detail willAppear, Level3 didDisappear, Detail didAppear" \
	'[ "$(echo "$seg" | tr "\n" "|")" = "LIFE Level3 viewWillDisappear|LIFE Detail viewWillAppear|LIFE Level3 viewDidDisappear|LIFE Detail viewDidAppear|" ]'
# Done (right bar button) pops to root
mark; tap 360 22
seg=$(since | grep -E "^(LIFE|ACTION|STACK)")
check "Done bar button: popToRoot -> Detail disappears, Inbox appears, stack depth 1" \
	'echo "$seg" | grep -q "ACTION done" && echo "$seg" | grep -q "LIFE Detail viewDidDisappear" && echo "$seg" | grep -q "LIFE Inbox viewDidAppear" && echo "$seg" | grep -q "STACK depth 1"'
shot 63-nav-back-at-root
check "back at root: Open detail button visible again" 'isblue "$(px 63-nav-back-at-root 195 179)"'
check "back at root: status label still shows 2 adds (state kept)" 'grep -q "ACTION add 2" $LOG'
echo "-- app log (last 25 lines):"; tail -25 $LOG
echo "nav e2e: $ok passed, $bad failed"
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitNa[v]"
[ $bad = 0 ]
