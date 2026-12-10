#!/usr/bin/env bash
# todo-e2e.sh <shots-dir> - the "Todos" sample app (apps/sample_todo) driven end to end with
# xdotool: list -> add (modal form, typing, segmented control, Save enabling) -> detail (switch,
# double-tap gesture) -> back -> swipe actions -> delete with an alert -> editing-mode delete ->
# cancelled add. Assertions on the app's model dump ("LIST ...") and on pixels.
SHOTS=${1:-/tmp/uikit-shots}; . "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/Todos
KILL="/Volumes/SystemRoot$APP.app/Todo[s]"
e2e_kill "$KILL"
RES=$(mktemp -d); python3 "$E2E_HERE/apps/sample_todo/make-assets.py" "$RES" >/dev/null
"$E2E_HERE/build-app.sh" --bundle com.macbox.sample.todos --resource "$RES" -o "$APP" "$E2E_HERE/apps/sample_todo/TodoApp.m" >/dev/null || exit 1
check "test-build marker: __TEXT,__macbox_test holds exactly \"MacboxTestBuild=true\\n\" (21 bytes); Info.plist MacboxTestBuild=true" \
	'llvm-objdump-18 --macho --section=__TEXT,__macbox_test --full-contents "$APP.app/Todos" | grep -q "4d 61 63 62 6f 78 54 65 73 74 42 75 69 6c 64 3d" && llvm-size-18 -m "$APP.app/Todos" | grep -q "Section __macbox_test: 21$" && grep -q "<key>MacboxTestBuild</key><true/>" "$APP.app/Info.plist"'
e2e_launch "$APP.app" /tmp/todo.log || exit 1
P() { grep "^POS $1 " $LOG | tail -1 | awk '{print $3, $4}'; }  # x y of a control (window points)
row() { echo $((44 + 30 + 60 * $1)); }                            # centre y of table row i
last() { grep "^LIST" $LOG | tail -1; }
shot 130-todo-list
check "launch: the list shows 3 todos" 'last | grep -q "^LIST 3: \[ \] Buy milk (Medium) | \[ \] Call mom (High) | \[ \] Book dentist (Low)"'
check "list: priority dot images from the bundle (red dot on row 1 at x 16..28)" 'anyof isred 130-todo-list 14 $(( $(row 1) - 8 )) 16 16'
check "list: Subtitle cells (title + notes), disclosure chevrons" 'anyof isdark 130-todo-list 40 $(( $(row 0) - 20 )) 80 16 && anyof isgray 130-todo-list 360 $(( $(row 0) - 10 )) 18 20'

# --- add a todo through the modal form -------------------------------------------------------
mark; tap 365 22
check "+ presents the add form modally (title field focused)" 'has "^SCREEN add"'
shot 131-todo-add
check "the presented sheet dims the list behind it (top strip darker than white)" '! iswhite "$(px 131-todo-add 195 20)"'
check "Save starts disabled: grey, not blue, in the sheet's bar (x 330..375, y 48..68)" 'anyof isgray 131-todo-add 330 48 45 20 && ! anyof isblue 131-todo-add 330 48 45 20'
typetext "Water plants"
check "typing a title enables Save" 'has "^SAVE enabled"'
keys Return
typetext "Twice a week"
read -r hx hy < <(P addHigh); tap $hx $hy
read -r dx dy < <(P addDone); tap $dx $dy
shot 132-todo-form-filled
check "form: notes typed into the second field after Return" 'anyof isdark 132-todo-form-filled 30 $(( $(P addNotes | cut -d" " -f2) - 10 )) 120 20'
# Save: the sheet's bar is at y 36..80; Save is the right bar button
mark; tap 352 58
check "Save: the new todo is inserted at the top, High priority, done" 'has "ACTION save \"Water plants\"" && last | grep -q "^LIST 4: \[x\] Water plants (High) | \[ \] Buy milk"'
check "Save: the sheet is dismissed (dismiss completion ran)" 'has "^DISMISSED add"'
shot 133-todo-added
check "list after save: the new row shows a blue checkmark" 'anyof isblue 133-todo-added 345 $(( $(row 0) - 12 )) 35 24'

# --- detail screen: un-complete with the switch, re-complete with a double tap -----------------
mark; tap 150 $(row 0)
check "tapping the row pushes the detail screen" 'has "ACTION open \"Water plants\"" && has "^SCREEN detail \"Water plants\" done=1"'
shot 134-todo-detail
read -r sx sy < <(P detailDone); tap $sx $sy
check "Completed switch off -> model updated" 'has "ACTION completed 0" && last | grep -q "\[ \] Water plants"'
read -r tx ty < <(P detailTitle)
xdotool mousemove $((OX + tx)) $((OY + ty)) click --repeat 2 --delay 120 1; sleep 0.8
check "double tap on the title (UITapGestureRecognizer, 2 taps) completes it again" 'has "ACTION double-tap completed 1" && last | grep -q "\[x\] Water plants"'
mark; tap 30 22
check "back button returns to the list" 'has "^SCREEN list"'

# --- swipe actions on "Buy milk" (row 1): Done, then Delete -------------------------------------
mark; drag 300 $(row 1) 100 $(( $(row 1) + 2 )) 10
shot 135-todo-swipe
check "swipe left reveals the trailing actions (green Done and red Delete)" 'anyof isgreen 135-todo-swipe 230 $(( $(row 1) - 10 )) 80 20 && anyof isred 135-todo-swipe 300 $(( $(row 1) - 10 )) 85 20'
tap 270 $(row 1)
check "Done action toggles Buy milk to done" 'has "swipe-toggled \"Buy milk\" done=1" && last | grep -q "\[x\] Buy milk"'
mark; drag 300 $(row 1) 100 $(( $(row 1) + 2 )) 10; tap 350 $(row 1)
check "Delete action removes Buy milk" 'has "swipe-deleted \"Buy milk\"" && last | grep -q "^LIST 3: \[x\] Water plants (High) | \[ \] Call mom (High) | \[ \] Book dentist (Low)"'

# --- delete from the detail screen with a confirmation alert -----------------------------------
mark; tap 150 $(row 1)
check "open Call mom" 'has "^SCREEN detail \"Call mom\""'
read -r ex ey < <(P detailDelete); tap $ex $ey
check "Delete Todo shows the confirmation alert" 'has "^SCREEN alert"'
shot 136-todo-alert
tap 262 $(( 375 + 40 ))
check "confirming deletes the todo and pops back to the list" 'has "ACTION deleted \"Call mom\"" && has "^SCREEN list" && last | grep -q "^LIST 2: \[x\] Water plants (High) | \[ \] Book dentist (Low)"'

# --- editing mode delete ------------------------------------------------------------------------
mark; tap 30 22; tap 22 $(row 1); tap 350 $(row 1)
check "Edit -> delete control -> Delete removes Book dentist" 'has "ACTION editing 1" && has "ACTION deleted \"Book dentist\"" && last | grep -q "^LIST 1: \[x\] Water plants (High)$"'
tap 30 22
# --- cancelled add leaves the list alone --------------------------------------------------------
mark; tap 365 22; typetext "Nothing"; tap 38 58
check "Cancel in the add form dismisses without saving" 'has "ACTION cancel" && ! has "ACTION save" && last | grep -q "^LIST 1:"'
shot 137-todo-final
echo "-- app log:"; grep -E "^(LIST|ACTION|SCREEN|SAVE|DISMISSED)" $LOG | tail -40
e2e_kill "$KILL"

# --- the same source as a genuine iOS-simulator binary (platform 7), retagged at launch ---------
SIM=$OUT/apps/TodosSim
"$E2E_HERE/build-app.sh" --sim --bundle com.macbox.sample.todos --resource "$RES" -o "$SIM" "$E2E_HERE/apps/sample_todo/TodoApp.m" >/dev/null 2>/tmp/todo-sim-build.log
check "--sim build links against the regenerated simulator stubs; LC_BUILD_VERSION platform 7; marker section 21 bytes" \
	'[ -x "$SIM.app/TodosSim" ] && ! python3 "$E2E_HERE/tools/macbox-sim-retag.py" --check "$SIM.app" >/dev/null && llvm-size-18 -m "$SIM.app/TodosSim" | grep -q "Section __macbox_test: 21$"'
SIMKILL="/Volumes/SystemRoot/tmp/macbox-uikit-run/TodosSim.app/TodosSi[m]"
e2e_kill "$SIMKILL"
e2e_launch "$SIM.app" /tmp/todo-sim.log || { tail -5 /tmp/todo-sim-build.log; }
check "simulator build runs: the list shows 3 todos" 'grep -q "^LIST 3: \[ \] Buy milk" $LOG'
mark; tap 150 $(row 0)
check "simulator build: tapping a row pushes the detail screen" 'has "^SCREEN detail \"Buy milk\""'
shot 138-todo-sim-detail
e2e_kill "$SIMKILL"
echo "todo e2e: $ok passed, $bad failed"
[ $bad = 0 ]
