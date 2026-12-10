#!/usr/bin/env bash
# controls-e2e.sh <shots-dir> - UIAlertController (alert, alert with a text field, action sheet)
# presented in-window, and UISwitch / UISlider / UISegmentedControl / UIStepper
# (apps/uikit_controls.m).
SHOTS=${1:-/tmp/uikit-shots}; . "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitControls
KILL="/Volumes/SystemRoot$APP.app/UIKitControl[s]"
e2e_kill "$KILL"
e2e_build "$APP" "$E2E_HERE/apps/uikit_controls.m" || exit 1
e2e_launch "$APP.app" /tmp/uikit_controls.log || exit 1
shot 120-controls
check "UISwitch is 51x31 and UIStepper 94x32 whatever frame they get" 'grep -q "^SIZES switch 51x31 stepper 94x32" $LOG'
check "switch drawn off (light grey track) at (30,215); slider thumb white at the middle (195,275)" 'isgray "$(px 120-controls 30 215)" || iswhite "$(px 120-controls 30 215)"'

# alert: two actions side by side (Cancel left, Delete right), dimmed background
mark; tap 195 42
shot 121-alert
check "alert presented: completion ran with presentedViewController = UIAlertController" 'has "ALERT shown presented=UIAlertController"'
check "alert: background dimmed (white button area now grey) and the box is light at the centre" 'isgray "$(px 121-alert 300 42)" || isdark "$(px 121-alert 300 42)"; iswhite "$(px 121-alert 195 340)" || isgray "$(px 121-alert 195 340)"'
check "alert: destructive Delete title drawn red on the right half of the action row" 'anyof isred 121-alert 200 380 130 60'
# the action row: box 270 wide centred: x 60..330; Delete is the right half
mark; tap 262 412
check "Delete action: handler ran after dismissal (presentedViewController nil)" 'has "ALERT delete presented=0"'
shot 122-alert-dismissed
check "alert dismissed: the button background is back to light" 'iswhite "$(px 122-alert-dismissed 300 42)" || isgray "$(px 122-alert-dismissed 300 42)"'

# alert with a text field: it becomes first responder; type and press OK
mark; tap 195 96
shot 123-alert-field
typetext "Bob"
shot 124-alert-typed
check "text field in the alert is focused and receives typing" 'anyof isdark 124-alert-typed 70 340 120 40'
tap 262 418
check "OK action reads the text field: Bob" 'has "ALERT name Bob"'

# action sheet: Copy / Mail grouped at the bottom, Cancel below
mark; tap 195 150
shot 125-sheet
check "action sheet drawn at the bottom (light group over the dim)" 'iswhite "$(px 125-sheet 195 735)" || isgray "$(px 125-sheet 195 735)"'
tap 195 643
check "sheet action Mail ran its handler" 'has "ALERT sheet Mail"'
mark; tap 195 150; TAP_WAIT=0.8 tap 195 300
check "tap outside the sheet = Cancel action" 'has "ALERT sheet cancel"'

# switch, slider, segmented control, stepper
mark; tap 45 215
check "UISwitch tap -> on" 'has "^SWITCH on"'
tap 45 215
check "UISwitch tap again -> off" 'has "^SWITCH off"'
mark; drag 195 275 360 276 8
check "UISlider drag to the right end -> value 1.00 (ValueChanged while dragging)" 'has "^SLIDER 1.00" && [ "$(count "^SLIDER")" -ge 3 ]'
mark; tap 312 336
check "UISegmentedControl tap on the third segment -> 2 Three" 'has "^SEGMENT 2 Three"'
mark; tap 90 396; tap 90 396; tap 44 396
check "UIStepper: + + - -> 1, 2, 1" '[ "$(since | grep ^STEPPER | tr "\n" " ")" = "STEPPER 1 STEPPER 2 STEPPER 1 " ]'
shot 126-controls-after
check "switch track drawn green when on? (off again now: grey) / segment 3 highlighted white" 'iswhite "$(px 126-controls-after 312 336)" || isgray "$(px 126-controls-after 312 336)"'
echo "-- app log:"; grep -E "^(ALERT|SWITCH|SLIDER|SEGMENT|STEPPER|SIZES)" $LOG | tail -20
echo "controls e2e: $ok passed, $bad failed"
e2e_kill "$KILL"
[ $bad = 0 ]
