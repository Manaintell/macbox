#!/usr/bin/env bash
# text-e2e.sh <shots-dir> - UITextField / UITextView with X11 keyboard input (apps/uikit_text.m):
# focus by tap, typing with shift, BackSpace, Return (shouldReturn -> next field), Tab, secure
# entry, placeholder, delegate refusal, keyboard notifications, endEditing from a tap recognizer.
SHOTS=${1:-/tmp/uikit-shots}; . "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitText
KILL="/Volumes/SystemRoot$APP.app/UIKitTex[t]"
e2e_kill "$KILL"
e2e_build "$APP" "$E2E_HERE/apps/uikit_text.m" || exit 1
e2e_launch "$APP.app" /tmp/uikit_text.log || exit 1
shot 80-text-launched
check "placeholder \"Name\" drawn in grey in the empty name field" 'anyof isgray 80-text-launched 28 66 50 22'
check "rounded field background is white at (300,77)" 'iswhite "$(px 80-text-launched 300 77)"'

# focus name by tapping it
mark; tap 150 77
check "tap: shouldBegin then didBegin name, keyboard willShow (zero height)" 'has "DELEGATE shouldBegin name" && has "DELEGATE didBegin name" && has "KEYBOARD willShow end height 0"'
typetext "Hello World"
check "typed \"Hello World\" (shift via X11): EditingChanged per key" 'has "CHANGED name Hello World$" && [ "$(count "^CHANGED name")" = 11 ]'
check "UITextFieldTextDidChangeNotification posted" 'has "NOTIFY textDidChange name"'
keys BackSpace BackSpace BackSpace BackSpace BackSpace
check "BackSpace x5 -> \"Hello \"" 'has "CHANGED name Hello $"'
typetext "UIKit!"
shot 81-text-typed
check "-> \"Hello UIKit!\"" 'has "CHANGED name Hello UIKit!$"'
check "caret drawn in the tint colour inside the field while editing" 'anyof isblue 81-text-typed 25 62 200 30'
keys Left Left Left Left Left Left
typetext "dear "
check "Left x6 moves the caret: insertion -> \"Hello dear UIKit!\"" 'has "CHANGED name Hello dear UIKit!$"'
typetext "abcdefgh"
check "delegate shouldChangeCharacters refuses past 20 characters (abc fit at the caret, defgh refused)" 'has "DELEGATE refused" && has "CHANGED name Hello dear abcUIKit!$" && ! has "CHANGED name .\{21,\}$"'
# Return: shouldReturn moves focus to email
mark; keys Return
check "Return: shouldReturn name, didEnd name, didBegin email" 'has "DELEGATE shouldReturn name" && has "DELEGATE didEnd name" && has "DELEGATE didBegin email"'
check "focus change between fields does not hide the keyboard" '! has "KEYBOARD willHide"'
typetext "ann@example.com"
check "email typed: ann@example.com (@ and . via shift)" 'has "CHANGED email ann@example.com$"'
# Tab to password
mark; keys Tab
check "Tab moves focus to the password field" 'has "DELEGATE didBegin password"'
typetext "s3cret"
shot 82-text-secure
check "secure entry: no plain text logged as drawn; field holds 6 characters" 'has "CHANGED password s3cret$"'
check "secure entry draws bullets (dark pixels) in the password field" 'anyof isdark 82-text-secure 28 166 80 22'
mark; keys Return
check "Return in password: resign + submit (name has the 3 characters that fit inserted at the caret, email, 6-char password), keyboard willHide" 'has "SUBMIT name=Hello dear abcUIKit! email=ann@example.com pwlen=6" && has "DELEGATE didEnd password" && has "KEYBOARD willHide"'
# text view: tap, type two lines
mark; tap 150 280
check "tap on the text view begins editing" 'has "DELEGATE didBegin notes"'
typetext "First line"; keys Return; typetext "Second"
shot 83-text-view
check "UITextView: Return inserts a newline (textViewDidChange: \"First line|Second\")" 'has "CHANGED notes First line|Second$"'
# a tap on the background ends editing through the tap recognizer
mark; tap 200 600
check "tap on background: tap recognizer -> endEditing -> didEnd notes" 'has "TAP background" && has "DELEGATE didEnd notes"'
# clear button
mark; tap 150 77; sleep 0.3; tap 357 77
check "clear button (while editing) empties the name field" 'has "CHANGED name $"'
shot 84-text-cleared
echo "-- app log (last 20 lines):"; grep -v -E "Notify|EGL|Validation|shader|both" $LOG | tail -20
echo "text e2e: $ok passed, $bad failed"
e2e_kill "$KILL"
[ $bad = 0 ]
