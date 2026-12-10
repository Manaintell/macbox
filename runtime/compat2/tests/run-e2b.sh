#!/usr/bin/env bash
# run-e2b.sh - build libMacboxCompat2.dylib and run every compat2 test, before (without compat2) and
# after (with it), on a Linux host with Darling (E2B template macbox-darling-6g).
#
# Usage: runtime/compat2/tests/run-e2b.sh MACBINS [RESULTS]
#   MACBINS  output of tests/mac-build.sh copied from the Mac (Apple-SDK builds of corpus apps
#            02/04/14/16, Fix 2/Fix 3 of research/real-apps, the libc++ shim, cxxfs_test, expected/).
#   RESULTS  default ~/compat2-results; summary.tsv (test, before, after) plus logs and screenshots.
# Side effects: installs research/real-apps Fix 2 (ObjC constant literals) into the Darling prefix if it
# is not there yet (Apple-SDK ObjC binaries need it); starts Xvfb :99 and two local HTTP servers.
# SPDX-License-Identifier: MIT OR Apache-2.0
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
C2=$(cd "$HERE/.." && pwd)
REPO=$(cd "$C2/../.." && pwd)
MACBINS=$(cd "${1:?MACBINS}" && pwd)
RES=${2:-$HOME/compat2-results}
OUT=$RES/build
D=/Volumes/SystemRoot
GUI=$REPO/runtime/gui
export DISPLAY=:99
mkdir -p "$RES" "$OUT/bin"
SUM=$RES/summary.tsv
printf 'test\tbefore\tafter\n' >"$SUM"
row() { printf '%s\t%s\t%s\n' "$1" "$2" "$3" | tee -a "$SUM"; }

# --- setup -----------------------------------------------------------------------------------
"$GUI/setup-sandbox.sh" >/dev/null 2>&1 || echo "warning: setup-sandbox.sh failed"
LIB=$OUT/libMacboxCompat2.dylib
"$C2/build.sh" "$OUT" >/dev/null || { echo "compat2 build failed"; exit 1; }
CC=$REPO/runtime/scripts/mac-cc
"$CC" -fobjc-arc -framework Foundation -I"$C2/include" -o "$OUT/bin/urlsession_test" "$HERE/urlsession_test.m" 2>/dev/null
"$CC" -fobjc-arc -framework Foundation -I"$C2/include" -o "$OUT/bin/foundation_fixes_test" "$HERE/foundation_fixes_test.m" 2>/dev/null
"$CC" -fobjc-arc -framework Foundation -I"$C2/include" -o "$OUT/bin/urlcomponents_test" "$HERE/urlcomponents_test.m" 2>/dev/null
"$CC" -fobjc-arc -framework AppKit -framework Foundation -I"$C2/include" -o "$OUT/bin/appkit_test" "$HERE/appkit_test.m" 2>/dev/null
pgrep -f "[c]ompat2/tests/httpserver.py" >/dev/null || { setsid python3 "$HERE/httpserver.py" 8766 </dev/null >/dev/null 2>&1 & }
REALSRV=$REPO/research/real-apps/e2b/httpserver.py
[ -f "$REALSRV" ] && { pgrep -f "[r]eal-apps/e2b/httpserver.py" >/dev/null || { setsid python3 "$REALSRV" 8765 </dev/null >/dev/null 2>&1 & }; }
FD=$HOME/.darling/System/Library/Frameworks/Foundation.framework/Versions/C
if [ ! -f "$FD/Foundatio0" ] && [ -d "$MACBINS/literals" ]; then
  bash "$REPO/research/real-apps/fixes/objc-literals/install-objc-literals.sh" "$MACBINS/literals" >/dev/null 2>&1 || echo "warning: Fix 2 install failed"
fi
CXXENV=$OUT/libcxxfs
bash "$C2/libcxxfs/install.sh" env "$MACBINS/libcxxfs/libc++.1.dylib" "$CXXENV" >/dev/null
FIX3=$MACBINS/compat/libMacboxCompat.dylib
sleep 1

# run <log> <seconds> <darling path> [args]: environment comes from the caller
run() { local log=$1 t=$2; shift 2; timeout "$t" darling shell "$@" </dev/null >"$log" 2>&1; echo $?; }
# lines that differ from the expected output, counted in both directions (missing lines count too)
diffcount() { diff "$1" "$2" | grep -c '^[<>]' ; }
nlines() { wc -l <"$1" | tr -d ' '; }

# --- CLI tests -------------------------------------------------------------------------------
EXP=$HERE/expected
rc=$(run "$RES/urlsession.before.log" 120 "$D$OUT/bin/urlsession_test" 8766 --https)
b="exit $rc, $(grep -c ' ok$' "$RES/urlsession.before.log") ok"
rc=$(DYLD_INSERT_LIBRARIES=$D$LIB run "$RES/urlsession.after.log" 120 "$D$OUT/bin/urlsession_test" 8766 --https)
row urlsession_test "$b" "exit $rc, $(grep -c ' ok$' "$RES/urlsession.after.log") ok, $(grep '^RESULT' "$RES/urlsession.after.log"), diff lines vs macOS: $(diffcount "$EXP/urlsession_test.macos.txt" "$RES/urlsession.after.log")"

for t in foundation_fixes_test urlcomponents_test; do
  rb=$(run "$RES/$t.before.log" 60 "$D$OUT/bin/$t")
  ra=$(DYLD_INSERT_LIBRARIES=$D$LIB run "$RES/$t.after.log" 60 "$D$OUT/bin/$t")
  n=$(nlines "$EXP/$t.macos.txt")
  row "$t" "exit $rb, $(diffcount "$EXP/$t.macos.txt" "$RES/$t.before.log") diff lines vs macOS's $n" \
           "exit $ra, $(diffcount "$EXP/$t.macos.txt" "$RES/$t.after.log") diff lines vs macOS's $n"
done

rc=$(run "$RES/cxxfs.before.log" 60 "$D$MACBINS/cxxfs_test")
b="exit $rc: $(grep -m1 -o 'Symbol not found: [^ ]*' "$RES/cxxfs.before.log")"
rc=$(DYLD_LIBRARY_PATH=$D$CXXENV run "$RES/cxxfs.after.log" 60 "$D$MACBINS/cxxfs_test")
row "cxxfs_test (Apple SDK)" "$b" "exit $rc, diff lines vs macOS: $(diffcount "$EXP/cxxfs_test.macos.txt" "$RES/cxxfs.after.log")"

cv() { grep -q '^RESULT PASS' "$1" && echo "PASS $(grep -c '^CHECK.* ok' "$1")" || echo "FAIL: $(grep -m1 -E 'RESULT|Symbol not found|reason:' "$1" | cut -c1-160)"; }
C=$MACBINS/corpus
run "$RES/02.before.log" 60 "$D$C/02-cpp-cli/02-cpp-cli" >/dev/null
DYLD_LIBRARY_PATH=$D$CXXENV run "$RES/02.after.log" 60 "$D$C/02-cpp-cli/02-cpp-cli" >/dev/null
row "corpus 02-cpp-cli (Apple SDK)" "$(cv "$RES/02.before.log")" "$(cv "$RES/02.after.log")"
DYLD_INSERT_LIBRARIES=$D$FIX3 run "$RES/14.before.log" 60 "$D$C/14-objc-urlsession-cli/14-objc-urlsession-cli" >/dev/null
DYLD_INSERT_LIBRARIES=$D$FIX3:$D$LIB run "$RES/14.after.log" 60 "$D$C/14-objc-urlsession-cli/14-objc-urlsession-cli" >/dev/null
row "corpus 14-objc-urlsession-cli (Apple SDK, Fix 3 in both)" "$(cv "$RES/14.before.log")" "$(cv "$RES/14.after.log")"

# --- GUI tests -------------------------------------------------------------------------------
G=$GUI/gui-ctl.sh
launch() { # launch <title> <log> <app path>; prints the window id
  "$GUI/run-gui-app.sh" --no-fix -t "$1" -w 60 -l "$2" "$3" 2>/dev/null | sed -n 's/^WINDOW_ID=//p'
}
gui_appkit() { # gui_appkit <phase>
  local log=$RES/appkit.$1.log w
  w=$(launch 'compat2 AppKit test' "$log" "$OUT/bin/appkit_test")
  sleep 4
  [ -n "$w" ] && { "$G" click-in "$w" 100 87; sleep 1.5; "$G" screenshot "$RES/appkit.$1.png" "$w" >/dev/null 2>&1; }
  "$G" kill "$OUT/bin/appkit_test"; sleep 1
  echo "$(grep -m1 '^RESULT' "$log" || grep -m1 -o 'exception: .*' "$log" | cut -c1-120)$(grep -q 'select row=1 value=Banana' "$log" && echo ', click selects row 1')"
}
b=$(DYLD_INSERT_LIBRARIES= gui_appkit before)
a=$(DYLD_INSERT_LIBRARIES=$D$LIB gui_appkit after)
row "appkit_test (view-based table, NSTableCellView, NSDocument)" "$b" "$a"

gui_04() { # gui_04 <phase>: the research/real-apps driver's input, plus one more click (see INTEGRATION.md)
  local log=$RES/04.$1.log w
  w=$(launch 'RealApps ObjC AppKit' "$log" "$C/04-objc-appkit-gui/RealAppsObjC.app")
  if [ -n "$w" ]; then
    sleep 2
    "$G" click-in "$w" 200 70; sleep 0.6; "$G" type Coffee; sleep 0.4; "$G" click-in "$w" 435 70; sleep 0.8
    "$G" click-in "$w" 100 132; sleep 1; "$G" click-in "$w" 100 132; sleep 1.5
    "$G" screenshot "$RES/04.$1.png" "$w" >/dev/null 2>&1
  fi
  # dark (text) pixels in the table rows below the selected first row: 0 when rows are empty
  local px; px=$(convert "$RES/04.$1.png" -crop 400x60+22+140 -colorspace Gray -threshold 50% -format '%[fx:round(w*h*(1-mean))]' info: 2>/dev/null)
  "$G" kill "$C/04-objc-appkit-gui/RealAppsObjC.app/Contents/MacOS/RealAppsObjC"; sleep 1
  echo "events: $(grep -o 'MACBOX_EVENT [a-z-]*' "$log" | awk '{print $2}' | sort | uniq -c | awk '{printf "%s%s ", $2, ($1>1?"x"$1:"")}')| $(grep -o 'select row=0 value=\"Milk\"' "$log" | head -1) | row text pixels: ${px:-?} | 'does not respond' logs: $(grep -c 'does not respond' "$log")"
}
b=$(DYLD_INSERT_LIBRARIES=$D$FIX3 gui_04 before)
a=$(DYLD_INSERT_LIBRARIES=$D$FIX3:$D$LIB gui_04 after)
row "corpus 04-objc-appkit-gui (Apple SDK, Fix 3 in both)" "$b" "$a"

gui_16() {
  local log=$RES/16.$1.log w
  launch 'Inspector' "$log" "$C/16-objc-document-gui/RealAppsDocs.app" >/dev/null
  sleep 2
  w=$("$G" windows | awk '$2 ~ /^360x322\+80\+/ {print $1; exit}')
  if [ -n "$w" ]; then
    "$G" click-in "$w" 180 120; sleep 0.5; "$G" type "hello doc"; sleep 0.5; "$G" click-in "$w" 75 297; sleep 2
  fi
  "$G" kill "$C/16-objc-document-gui/RealAppsDocs.app/Contents/MacOS/RealAppsDocs"; sleep 2
  echo "windows=$(grep -o 'window-shown documents=[0-9]* windows=[0-9]*' "$log" | head -1) edits=$(grep -c 'MACBOX_EVENT edit' "$log") $(grep -o 'saved ok=[01] .*bytes=[0-9]*' "$log" | head -1 || echo 'no saved event')"
}
b=$(DYLD_INSERT_LIBRARIES=$D$FIX3 gui_16 before)
a=$(DYLD_INSERT_LIBRARIES=$D$FIX3:$D$LIB gui_16 after)
row "corpus 16-objc-document-gui (Apple SDK, Fix 3 in both)" "$b" "$a"
echo "--- $SUM"
