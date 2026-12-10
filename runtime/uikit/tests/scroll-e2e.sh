#!/usr/bin/env bash
# scroll-e2e.sh <shots-dir> - UISearchBar, paging and zooming UIScrollView, UIPickerView,
# UIDatePicker, UIRefreshControl and adjustedContentInset on the full 393x852 screen
# (apps/uikit_scroll.m).
SHOTS=${1:-/tmp/uikit-shots}
export MACBOX_UIKIT_SCREEN=393x852
. "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitScroll
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitScrol[l]"
e2e_build "$APP" "$E2E_HERE/apps/uikit_scroll.m" || exit 1
MACBOX_UIKIT_TRACE=picker e2e_launch "$APP.app" /tmp/uikit_scroll.log || exit 1
wheel() { local x=$1 y=$2 n=$3 b=${4:-5}; xdotool mousemove $((OX + x)) $((OY + y)); for _ in $(seq 1 "$n"); do xdotool click $b; sleep 0.12; done; sleep 0.6; }
shot 170-scroll-launched
check "full-screen root view: safe area 54,0,34,0; search bar under the status bar" 'grep -q "^READY screen=0,0,393,852 safe=54,0,34,0 search=0,54,393,56" $LOG'

# --- search bar -------------------------------------------------------------------------------
mark; tap 196 82
check "tap in the search field begins editing" 'has "SEARCH begin"'
typetext "kiwi"; keys Return
check "typing sends textDidChange per character; Return is the search button" \
	'has "SEARCH text \"k\"" && has "SEARCH text \"kiwi\"" && has "SEARCH button text=kiwi"'
shot 171-scroll-search
check "pixels: Cancel button drawn at the right while editing (blue text at x 330..385)" 'anyof isblue 171-scroll-search 330 70 55 24'
mark; tap 362 82
check "Cancel calls searchBarCancelButtonClicked" 'has "SEARCH cancel"'

# --- paging -----------------------------------------------------------------------------------
mark; drag 330 180 130 180 5
check "a fast swipe pages to page 1 (offset 393, animated snap)" 'has "PAGE 1 offset=393"'
mark; drag 330 180 130 180 5
check "and to page 2 (offset 786)" 'has "PAGE 2 offset=786"'
shot 172-scroll-page3
check "pixels: page 3 (blue) fills the pager" 'isblue "$(px 172-scroll-page3 200 180)"'
mark; drag 150 180 210 180 20
check "a slow 60-point drag snaps back to page 2" 'has "PAGE 2 offset=786"'

# --- zoom ---------------------------------------------------------------------------------------
mark; tap 70 488; sleep 0.4
check "setZoomScale:2 animated: image frame 393x200 -> 786x400, bounds kept at 393x200, content 786x400" \
	'has "ZOOM end scale=2.00 image=0,0,786,400 bounds=0,0,393,200 content=786x400"'
check "scrollViewDidZoom ran for the animation frames (> 5)" 'n=$(since | grep -m1 "ZOOM end" | sed -E "s/.*didZoom=([0-9]+).*/\1/"); [ "$n" -gt 5 ]'
shot 173-scroll-zoom2
mark; tap 190 488
check "zoomToRect 98x50 at the origin: scale 4 (clamped to the maximum), offset 0,0" 'has "ZOOM end scale=4.00 image=0,0,1572,800 bounds=0,0,393,200 content=1572x800 offset=0,0"'
shot 174-scroll-zoom4
check "pixels: at 4x one 20-point checker square is 80 points: (10,270) and (70,330) same colour, (90,270) differs" \
	'a=$(px 174-scroll-zoom4 10 270); b=$(px 174-scroll-zoom4 70 330); c=$(px 174-scroll-zoom4 90 270); [ "$a" = "$b" ] && [ "$a" != "$c" ]'
mark; xdotool mousemove $((OX + 100)) $((OY + 360)) keydown ctrl click 5 keyup ctrl; sleep 0.6
check "control + wheel zooms out about the pointer (4 -> 3.2)" 'has "ZOOM end scale=3.20"'

# --- pickers ------------------------------------------------------------------------------------
mark; tap 196 794
check "pickers page: picker rows 0/0, date picker 2026-03-15" 'has "PICK initial 0 0 date=2026-03-15"'
mark; drag 100 168 100 104 8
check "dragging the fruit column up two rows selects Cherry" 'has "PICK 2 component 0 (Cherry)"'
mark; tap 290 200
check "tapping the row below the band in the number column selects 1" 'has "PICK 1 component 1 (1)"'
mark; wheel 100 168 1
check "a wheel notch over the fruit column moves one row (Date)" 'has "PICK 3 component 0 (Date)"'
shot 175-scroll-pickers
check "pixels: the grey selection band behind the selected rows (x 30, y 168) is darker than the rows above it" \
	'read -r r1 g1 b1 < <(rgb "$(px 175-scroll-pickers 30 168)"); read -r r2 g2 b2 < <(rgb "$(px 175-scroll-pickers 30 110)"); [ $r1 -lt $r2 ] && [ $r1 -lt 248 ]'
mark; drag 208 408 208 376 8
check "date picker: day column up one row -> 2026-03-16 (UIControlEventValueChanged)" 'has "DATE 2026-03-16"'
mark; drag 78 408 78 376 8
check "month column up one row -> April (2026-04-16)" 'has "DATE 2026-04-16"'
mark; wheel 208 408 15
check "day 31 in April clamps to the 30th" 'since | grep "^DATE" | tail -1 | grep -q "DATE 2026-04-30"'
mark; tap 70 548; wheel 240 408 2
check "time mode: 12:00, two notches on the minute column -> 12:02" 'has "DATE mode time 12:00" && since | grep "^DATE" | tail -1 | grep -q "DATE 12:02"'
shot 176-scroll-time

# --- refresh control and adjusted insets ----------------------------------------------------------
mark; tap 314 794
check "full-screen table: adjustedContentInset 54,0,34,0, content offset -54, row 0 right under the status bar" \
	'has "TABLE adjusted=54,0,34,0 offset=-54 row0=0,54,393,44"'
mark; drag 196 300 196 620 16
check "pulling 320 points (rubber band: 160) and releasing starts the refresh" 'has "REFRESH begin refreshing=1"'
sleep 0.2; shot 177-scroll-refreshing
check "pixels: the spinner band above the first row (grey spokes around x 196, y 84)" 'anyof isgray 177-scroll-refreshing 180 70 32 30'
sleep 1.3
check "endRefreshing after 1 s: 31 rows, not refreshing" 'has "REFRESH end rows=31 refreshing=0"'
mark; tap 70 748; sleep 0.5
check "setContentOffset:animated: ends with scrollViewDidEndScrollingAnimation at 500" 'has "TABLE animated offset=500"'
shot 178-scroll-jumped
echo "-- app log (last 25 lines):"; tail -25 $LOG
echo "scroll e2e: $ok passed, $bad failed"
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitScrol[l]"
[ $bad = 0 ]
