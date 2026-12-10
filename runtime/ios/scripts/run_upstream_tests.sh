#!/bin/bash
# run_upstream_tests.sh <darling-tag-checkout> <darling-head-checkout> <out-dir>
# Builds every tests/src/uikit_*.m of Darling HEAD against the UIKit built by build_uikit.sh
# (installed with install_uikit.sh) and runs each under Darling with a 30 s bound.
# A test counts as PASS when it exits 0 and prints no line starting with FAIL.
set -u
DT=$1; DH=$2; OUT=$3; HERE=$(cd "$(dirname "$0")" && pwd)
export DISPLAY=${DISPLAY:-:99}
bash "$HERE/build_uikit.sh" "$DT" "$DH/src/frameworks/UIKit" "$OUT" "$DH"/tests/src/uikit_*.m 2>&1 | grep -v ': Mach-O 64-bit x86_64 executable' | tail -5
pass=0; fail=0
for t in "$DH"/tests/src/uikit_*.m; do
	n=$(basename "$t" .m)
	[ -x "$OUT/$n" ] || { echo "BUILD-FAIL $n"; fail=$((fail+1)); continue; }
	timeout 30 darling shell "/Volumes/SystemRoot$OUT/$n" </dev/null >"/tmp/ut_$n.log" 2>&1; rc=$?
	if [ $rc = 0 ] && ! grep -q '^FAIL' "/tmp/ut_$n.log"; then pass=$((pass+1)); r=PASS; else fail=$((fail+1)); r="FAIL(rc=$rc)"; fi
	printf '%-36s %s  %s\n' "$n" "$r" "$(grep -E '^(PASS|FAIL|OK)' "/tmp/ut_$n.log" | tail -1 | cut -c1-90)"
done
echo "upstream uikit tests: $pass passed, $fail failed"
