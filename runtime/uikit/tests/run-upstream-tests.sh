#!/usr/bin/env bash
# run-upstream-tests.sh - build and run Darling's 19 tests/src/uikit_*.m (pinned HEAD, unmodified
# sources) against the installed UIKit, on Xvfb, each with a 30 s bound.
# PASS = exit status 0 and no output line starting with FAIL (same criterion as runtime/ios).
#   run-upstream-tests.sh [--no-focus]     (UIKIT_WORK, UIKIT_OUT as in build-uikit.sh)
# Build flags: build-app.sh plus `-include UIKit/MacboxCompat.h`, which declares the public
# CGAffineTransformEqualToTransform that the June CoreGraphics headers lack.
set -uo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
WORK=${UIKIT_WORK:-$HOME/uikit-work}; OUT=${UIKIT_OUT:-$HOME/uikit-out}
T=$OUT/upstream-tests; mkdir -p "$T"
export DISPLAY=${DISPLAY:-:99}
xdpyinfo >/dev/null 2>&1 || { setsid Xvfb "$DISPLAY" -screen 0 ${MACBOX_XVFB_SCREEN:-1280x1024}x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb.log 2>&1 & sleep 1; }
"$HERE/tools/focus-new-windows.sh" stop
[ "${1:-}" = --no-focus ] || "$HERE/tools/focus-new-windows.sh" start
pass=0; fail=0; names=()
for t in "$WORK"/darling-uikit/tests/src/uikit_*.m; do
	n=$(basename "$t" .m)
	if ! "$HERE/build-app.sh" -o "$T/$n" "$t" -- -include UIKit/MacboxCompat.h >"$T/$n.build.log" 2>&1; then
		printf '%-32s BUILD-FAIL  %s\n' "$n" "$(grep -m1 -E 'error' "$T/$n.build.log" | cut -c1-100)"; fail=$((fail+1)); continue
	fi
	timeout 30 darling shell "/Volumes/SystemRoot$T/$n" </dev/null >"$T/$n.log" 2>&1; rc=$?
	if [ $rc = 0 ] && ! grep -q '^FAIL' "$T/$n.log"; then pass=$((pass+1)); r=PASS; else fail=$((fail+1)); r="FAIL(rc=$rc)"; fi
	printf '%-32s %-11s %s\n' "$n" "$r" "$(grep -E '^(PASS|FAIL|OK)' "$T/$n.log" | tail -1 | cut -c1-80)"
done
echo "upstream uikit tests: $pass passed, $fail failed"
