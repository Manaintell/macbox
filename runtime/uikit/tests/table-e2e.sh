#!/usr/bin/env bash
# table-e2e.sh <shots-dir> - UITableView (apps/uikit_table.m): sections and default cell styles,
# selection, scrolling with cell reuse, insert, swipe-to-delete, editing-mode delete, and the
# UIKit consistency check on updates.
SHOTS=${1:-/tmp/uikit-shots}; . "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitTable
KILL="/Volumes/SystemRoot$APP.app/UIKitTabl[e]"
e2e_kill "$KILL"
e2e_build "$APP" "$E2E_HERE/apps/uikit_table.m" || exit 1
e2e_launch "$APP.app" /tmp/uikit_table.log || exit 1
# layout: bar 0..44; table from 44; plain header "Fruits" 28 pt; rows 60 pt (subtitle cells, measured)
shot 70-table-launched
check "launch: 20 fruits and 15 vegetables" 'grep -q "^ROWS 20 15" $LOG'
check "only the visible rows got cells (<= 14 created)" '[ "$(grep -c "^CELLS created" $LOG)" -le 14 ] && [ "$(grep -c "^CELLS created" $LOG)" -ge 8 ]'
check "plain section header: title \"Fruits\" drawn dark in the header band (y 44..72)" 'anyof isdark 70-table-launched 16 48 50 20'
check "disclosure chevron drawn at the right of row 1 (x 360..378)" 'anyof isgray 70-table-launched 360 80 18 30'
check "separator line under row 0 (rows are 60 pt: measured subtitle cells)" 'anyof isgray 70-table-launched 100 126 40 10'

# select row 1 (Banana): row 0 at 72..132, row 1 at 132..192
mark; tap 150 160
check "tap row 1: didSelect Banana" 'has "^SELECT 0 1 Banana"'

# scroll: drag up 400 pt, then the visible range moves and cells are reused
mark; drag 200 600 200 200 12
check "drag up: scrolled (VISIBLE first row is no longer Apple)" 'has "^VISIBLE" && ! since | grep "^VISIBLE" | tail -1 | grep -q "^VISIBLE Apple"'
mark; drag 200 650 200 150 12; drag 200 650 200 150 12; drag 200 650 200 150 12
shot 71-table-scrolled
check "scrolled to the vegetables section" 'since | grep "^VISIBLE" | tail -1 | grep -q "Veg"'
check "reuse: after scrolling through 35 rows, >= 15 dequeues were reused and <= 30 cells exist (2 identifiers)" 'r=$(grep "^REUSE" $LOG | tail -1); [ "$(echo $r | awk "{print \$5}")" -ge 15 ] && [ "$(echo $r | awk "{print \$3}")" -le 30 ]'
# select a vegetable: checkmark via reloadRows
mark; tap 150 400
check "tap a vegetable: didSelect in section 1" 'has "^SELECT 1 "'
shot 72-table-checkmark
check "checkmark drawn in blue on the selected vegetable (right edge)" 'anyof isblue 72-table-checkmark 350 380 30 40'

# back to the top: "+" inserts New 1 and scrolls to it
mark; tap 365 22
check "insert: New 1 inserted, 21 fruits" 'has "INSERT New 1" && has "ROWS 21 15"'
shot 73-table-inserted
# swipe left on row 0 (New 1) reveals Delete; tap it
mark; drag 300 100 120 102 10
shot 74-table-swipe
check "swipe left: red Delete button revealed on the row's right" 'anyof isred 74-table-swipe 330 80 50 40'
tap 350 100
check "Delete tapped: commitEditingStyle deleted New 1, 20 fruits" 'has "DELETE New 1" && has "ROWS 20 15"'
# editing mode: tap Edit, red minus control, tap it, tap Delete
mark; tap 30 22
shot 75-table-editing
check "Edit: setEditing YES and red delete controls drawn at x 8..32" 'has "EDITING 1" && anyof isred 75-table-editing 8 60 25 30'
tap 22 100; sleep 0.3
shot 76-table-confirm
check "delete control reveals Delete confirmation" 'anyof isred 76-table-confirm 330 80 50 40'
mark; tap 350 100
check "editing-mode delete removed Apple, 19 fruits" 'has "DELETE Apple" && has "ROWS 19 15"'
mark; tap 30 22
check "Done: setEditing NO" 'has "EDITING 0"'
shot 77-table-done
echo "-- app log (last 20 lines):"; tail -20 $LOG
e2e_kill "$KILL"

# consistency check: an insert the data source does not reflect raises NSInternalInconsistencyException
TABLE_INVALID=1 timeout 20 darling shell "/Volumes/SystemRoot$APP.app/UIKitTable" > /tmp/uikit_table_invalid.log 2>&1 &
sleep 8
check "invalid update raises NSInternalInconsistencyException (Invalid update ...)" 'grep -q "^INVALID NSInternalInconsistencyException: Invalid update: invalid number of rows in section 0" /tmp/uikit_table_invalid.log'
grep "^INVALID" /tmp/uikit_table_invalid.log
e2e_kill "$KILL"
echo "table e2e: $ok passed, $bad failed"
[ $bad = 0 ]
