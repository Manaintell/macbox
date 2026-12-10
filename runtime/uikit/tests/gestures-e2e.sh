#!/usr/bin/env bash
# gestures-e2e.sh <shots-dir> - UITap/LongPress/Pan/Swipe gesture recognizers on the touch
# pipeline (apps/uikit_gestures.m), including requireGestureRecognizerToFail:,
# cancelsTouchesInView and the "controls win over an ancestor's tap" rule.
SHOTS=${1:-/tmp/uikit-shots}; . "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitGestures
KILL="/Volumes/SystemRoot$APP.app/UIKitGesture[s]"
e2e_kill "$KILL"
e2e_build "$APP" "$E2E_HERE/apps/uikit_gestures.m" || exit 1
e2e_launch "$APP.app" /tmp/uikit_gestures.log || exit 1
shot 100-gestures-launched

# single tap waits for the double tap to fail (0.35 s), then fires; location in the view
mark; TAP_WAIT=1.0 tap 100 80
check "single tap: recognized after the double tap failed, at (80,60) in the box" 'has "^TAP single at 80 60" && ! has "^TAP double"'
check "single tap: the view itself still saw the touch begin" 'has "TOUCHES tap began"'
# double tap: two quick clicks
mark; xdotool mousemove $((OX + 100)) $((OY + 80)) click --repeat 2 --delay 120 1; sleep 1.0
check "double tap: recognized once, and the single tap did not fire" '[ "$(count "^TAP double")" = 1 ] && ! has "^TAP single"'
# long press 0.9 s
mark; hold 285 80 0.9
check "long press: began while held (no movement), ended on release" 'has "^LONG began" && has "^LONG ended" && [ "$(since | grep -n "^LONG began" | cut -d: -f1)" -lt "$(since | grep -n "^LONG ended" | cut -d: -f1)" ]'
mark; TAP_WAIT=0.8 tap 285 80
check "a short tap on the long-press box is not a long press" '! has "^LONG began"'
# pan the square from (70,210) by (+200,+100)
mark; drag 70 210 270 310 12
shot 101-gestures-panned
check "pan: began after 10 pt with a non-zero translation, ended with the square centre moved by (+200,+100)" 'has "^PAN began" && has "^PAN ended center 270 310"'
check "pan: the green square is drawn at its new place (270,310) and gone from (70,210)" 'isgreen "$(px 101-gestures-panned 270 310)" && ! isgreen "$(px 101-gestures-panned 70 210)"'
# swipes
mark; drag 300 440 100 445 8
check "swipe left recognized" 'has "^SWIPE left" && ! has "^SWIPE right"'
check "cancelsTouchesInView: once the swipe is recognized the view gets touchesCancelled, not touchesEnded" 'has "TOUCHES swipe began" && has "TOUCHES swipe cancelled" && ! has "TOUCHES swipe ended"'
mark; drag 100 440 300 437 8
check "swipe right recognized" 'has "^SWIPE right"'
mark; drag 200 400 210 490 8
check "a vertical drag is not a horizontal swipe" '! has "^SWIPE"'
# a button inside a view with a tap recognizer gets the tap; elsewhere the recognizer does
mark; tap 100 565
check "tap on the UIButton: button action, container tap recognizer does not fire" 'has "^BUTTON tapped" && ! has "^TAP container"'
mark; TAP_WAIT=0.8 tap 300 580
check "tap beside the button: container tap recognizer fires" 'has "^TAP container"'
shot 102-gestures-done
echo "-- app log:"; grep -E "^(TAP|LONG|PAN|SWIPE|BUTTON|TOUCHES)" $LOG | tail -30
echo "gestures e2e: $ok passed, $bad failed"
e2e_kill "$KILL"
[ $bad = 0 ]
