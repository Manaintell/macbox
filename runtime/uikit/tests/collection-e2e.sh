#!/usr/bin/env bash
# collection-e2e.sh <shots-dir> - UICollectionView with UICollectionViewFlowLayout and a
# compositional layout (apps/uikit_collection.m): layout geometry, cell reuse while scrolling,
# headers, single and multiple selection, drag-is-not-a-tap, batch updates and the consistency
# exception.
SHOTS=${1:-/tmp/uikit-shots}
export MACBOX_UIKIT_SCREEN=393x852
. "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitCollection
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitCollectio[n]"
e2e_build "$APP" "$E2E_HERE/apps/uikit_collection.m" || exit 1
e2e_launch "$APP.app" /tmp/uikit_collection.log || exit 1
shot 150-collection-flow
check "collection view fills the nav content area; content 393x2330 for 60 + 40 items" 'grep -q "^READY cv=0,98,393,754 content=393x2330 sections=2 items=60,40" $LOG'
check "flow layout: 4 per line, justified (x 10,107,..,303), line pitch 90, header 30 + inset 10" \
	'grep -q "^ATTR flow 0-0 10,40,80,80" $LOG && grep -q "^ATTR flow 0-1 107,40,80,80" $LOG && grep -q "^ATTR flow 0-3 303,40,80,80" $LOG && grep -q "^ATTR flow 0-4 10,130,80,80" $LOG'
check "flow layout: last item of section 0 and first of section 1, section headers" \
	'grep -q "^ATTR flow 0-59 303,1300,80,80" $LOG && grep -q "^ATTR flow 1-0 10,1430,80,80" $LOG && grep -q "^ATTR flow header0 0,0,393,30 header1 0,1390,393,30" $LOG'
check "only the visible cells exist: 32 created, 32 visible" 'grep -q "^CELL created=32 reused=0 visible=32" $LOG'
check "pixels: coloured cell 0-0 and the grey section header" '! iswhite "$(px 150-collection-flow 30 160)" && isgray "$(px 150-collection-flow 300 112)"'

mark
for i in 1 2 3; do drag 196 700 196 300 12; done
check "three 400-point drags scroll to 400, 800, 1200" 'has "SCROLL offset=400 " && has "SCROLL offset=800 " && has "SCROLL offset=1200 "'
last=$(since | grep "^SCROLL offset=1200" | tail -1)
created=$(echo "$last" | sed -E 's/.*created=([0-9]+).*/\1/'); reused=$(echo "$last" | sed -E 's/.*reused=([0-9]+).*/\1/')
subs=$(echo "$last" | sed -E 's/.*subviews=([0-9]+).*/\1/'); vis=$(echo "$last" | sed -E 's/.*visible=([0-9]+).*/\1/')
echo "after scrolling: created=$created reused=$reused visible=$vis subviews=$subs"
check "reuse: at least 30 dequeues reused a cell, at most 48 cells ever created, at most 60 subviews" '[ "$reused" -ge 30 ] && [ "$created" -le 48 ] && [ "$subs" -le 60 ]'
shot 151-collection-scrolled
check "pixels: section 1 header scrolled into view (y 288..318)" 'anyof isgray 151-collection-scrolled 300 290 60 26'
for i in 1 2 3; do drag 196 300 196 700 12; done
check "dragged back to the top" 'since | grep "^SCROLL" | tail -1 | grep -q "offset=0 "'

mark; tap 147 268
check "tap selects item 0-5" 'has "SELECT 0-5 selected=1"'
shot 152-collection-selected
check "pixels: selected cell shows its black selectedBackgroundView" 'isdark "$(px 152-collection-selected 112 236)" && ! isdark "$(px 152-collection-selected 210 236)"'
mark; tap 50 178
check "single selection: tapping 0-0 deselects 0-5 first" 'has "DESELECT 0-5" && has "SELECT 0-0 selected=1"'
mark; tap 31 76; tap 147 178
check "multiple selection: 0-1 joins 0-0" 'has "MULTI 1" && has "SELECT 0-1 selected=2"'
mark; tap 147 178
check "multiple selection: tapping 0-1 again deselects it" 'has "DESELECT 0-1"'
mark; drag 245 178 245 378 10; drag 245 378 245 178 10
check "a drag that starts on a cell scrolls and does not select" '! has "^SELECT" && has "SCROLL"'

mark; tap 369 76
check "performBatchUpdates insert: 61 items, completion runs with finished=1" 'has "ITEMS 61 40" && has "ITEMS batch completion finished=1"'
mark; tap 327 76
check "inconsistent update raises NSInternalInconsistencyException (Invalid update ... section 1)" 'has "EXC NSInternalInconsistencyException Invalid update: invalid number of items in section 1"'

mark; tap 90 76
check "compositional: hero item, two stacked items with insets, next group 8 below" \
	'has "ATTR comp 0-0 8,48,188,120" && has "ATTR comp 0-1 198,50,184,56" && has "ATTR comp 0-2 198,110,184,56" && has "ATTR comp 0-3 8,176,188,120"'
check "compositional: 40-point boundary header and cells on screen" 'since | grep -q -E "^ATTR comp header0 0,0,393,40 content=393x[0-9]+ visible=[1-9]"'
shot 153-collection-compositional
check "pixels: hero cell coloured at (100,200), gap between the two small cells white at (290,206)" \
	'! iswhite "$(px 153-collection-compositional 100 200)" && iswhite "$(px 153-collection-compositional 290 206)"'
echo "-- app log (last 20 lines):"; tail -20 $LOG
echo "collection e2e: $ok passed, $bad failed"
e2e_kill "/Volumes/SystemRoot$APP.app/UIKitCollectio[n]"
[ $bad = 0 ]
