#!/usr/bin/env bash
# research/perf: attribution (strace, /usr/bin/time, perf if usable), resources and mac-cc timings.
# Run INSIDE the sandbox after bench_cli.sh, with the demo app still running.
# Usage: profile.sh <macbox-bin> <repo-dir> <harness-dir> <outdir> <runs>
set -uo pipefail
MB="$1"; REPO="$2"; H="$3"; OUT="$4"; N="$5"
mkdir -p "$OUT"; TSV="$OUT/profile.tsv"; : >"$TSV"
rec() { printf '%s\t%s\n' "$1" "$2" >>"$TSV"; }
t() { local name="$1"; shift; local i s e
  for ((i = 0; i < 2 + N; i++)); do s=${EPOCHREALTIME/./}; "$@" >/dev/null 2>&1; e=${EPOCHREALTIME/./}
    ((i >= 2)) && rec "$name" "$(( e - s ))e-3"; done; }
export DISPLAY="$(cut -d= -f2 "$OUT/display.txt")"
XP="${XPERF:-$HOME/bin/xperf}"
echo "DISPLAY=$DISPLAY"

echo "== strace summaries (user-level; macbox is not setuid)"
strace -f -c -o "$OUT/strace_c_cli_screenshot.txt" "$MB" --backend darling screenshot -o /tmp/st.png >/dev/null 2>&1
strace -f -c -o "$OUT/strace_c_cli_tap.txt" "$MB" --backend darling tap 1100 100 >/dev/null 2>&1
strace -f -c -o "$OUT/strace_c_import.txt" import -window root png:/tmp/st2.png >/dev/null 2>&1
strace -f -tt -T -e trace=execve,clone,clone3,vfork,wait4,exit_group -o "$OUT/strace_tl_cli_screenshot.txt" "$MB" --backend darling screenshot -o /tmp/st.png >/dev/null 2>&1
strace -f -tt -T -e trace=execve,clone,clone3,vfork,wait4,exit_group -o "$OUT/strace_tl_cli_tap.txt" "$MB" --backend darling tap 1100 100 >/dev/null 2>&1
strace -f -tt -T -e trace=execve,clone,clone3,vfork,wait4,exit_group -o "$OUT/strace_tl_cli_type10.txt" "$MB" --backend darling type abcdefghij >/dev/null 2>&1
# darling is setuid root: trace as root, drop to the user for the traced program
sudo strace -f -c -u "$(id -un)" -o "$OUT/strace_c_darling_shell.txt" /usr/bin/darling shell /bin/sh -c true >/dev/null 2>&1
sudo strace -f -tt -T -u "$(id -un)" -e trace=execve,clone,clone3,vfork,wait4,exit_group,connect,sendmsg,recvmsg -o "$OUT/strace_tl_darling_shell.txt" /usr/bin/darling shell /bin/sh -c true >/dev/null 2>&1

echo "== /usr/bin/time -v"
for c in "import -window root png:/tmp/tv.png" "$MB --backend darling screenshot -o /tmp/tv2.png" "xdotool mousemove 1100 100 click 1" "darling shell /bin/sh -c true"; do
  echo "### $c" >>"$OUT/time_v.txt"; /usr/bin/time -v $c >/dev/null 2>>"$OUT/time_v.txt"
done

echo "== perf"
PERF=$(ls /usr/lib/linux-tools/*/perf 2>/dev/null | head -1)
if [[ -n "$PERF" ]]; then
  sudo sysctl -w kernel.perf_event_paranoid=-1 >/dev/null 2>&1
  "$PERF" stat -e task-clock,context-switches,page-faults -- import -window root png:/tmp/p.png >"$OUT/perf_stat_import.txt" 2>&1
  "$PERF" stat -e task-clock,context-switches,page-faults -- "$MB" --backend darling screenshot -o /tmp/p2.png >"$OUT/perf_stat_cli_screenshot.txt" 2>&1
  "$PERF" record -F 4999 -g -o /tmp/perf.data -- sh -c "for i in 1 2 3 4 5 6 7 8 9 10; do import -window root png:/tmp/p.png; done" >/dev/null 2>&1 \
    && "$PERF" report -i /tmp/perf.data --stdio --no-children --sort dso -g none 2>/dev/null | grep -v "^#" | grep -v "^$" | head -25 >"$OUT/perf_report_import_dso.txt" \
    && "$PERF" report -i /tmp/perf.data --stdio --no-children --sort dso,sym -g none 2>/dev/null | grep -v "^#" | grep -v "^$" | head -40 >"$OUT/perf_report_import_sym.txt"
else
  echo "perf not available" >"$OUT/perf_stat_import.txt"
fi

echo "== resources"
python3 "$H/resources.py" 30 idle_app_running "$OUT/res_idle.json"
( for i in $(seq 1 200); do
    "$MB" --backend darling screenshot -o /tmp/r1.png; "$MB" --backend darling tap 280 507; "$MB" --backend darling type hello
  done >/dev/null 2>&1 ) &
lp=$!
sleep 2; sudo python3 "$H/resources.py" 20 active_cli_loop "$OUT/res_active.json"
kill $lp 2>/dev/null; wait $lp 2>/dev/null
sudo python3 "$H/resources.py" 5 idle_app_running_root "$OUT/res_idle_root.json"

echo "== xperf prototypes (persistent X connection, no per-call process)"
"$XP" capture "$N" "$OUT/xperf_capture.json"
APPLOG="/tmp/macbox-darling-$(id -u)/apps/dev.macbox.demo.log"
"$XP" tap "$N" 550 507 "$APPLOG" "$OUT/xperf_tap.json"
"$MB" --backend darling tap 280 507 >/dev/null 2>&1
"$XP" type "$N" abcdefghij "$OUT/xperf_type.json"
# validate XTest typing reached the app: clear by pressing button after typing a sentinel
"$XP" type 1 zzxq "$OUT/xperf_type_sentinel.json"
"$MB" --backend darling tap 550 507 >/dev/null 2>&1; sleep 0.5
grep button-click "$APPLOG" | tail -1 >"$OUT/xperf_type_last_click.txt"

echo "== mac-cc build timings"
CC="$REPO/runtime/scripts/mac-cc"; DB="$REPO/runtime/tests/darwin-bins"; B=/tmp/ccb; mkdir -p $B
t maccc_print_config "$CC" --print-config
t maccc_hello_c_full "$CC" -O2 -o $B/hello "$DB/hello.c"
t maccc_hello_c_compile_only "$CC" -O2 -c -o $B/hello.o "$DB/hello.c"
t maccc_hello_link_only "$CC" -o $B/hello2 $B/hello.o
t maccc_objc_foundation_full "$CC" -O2 -fobjc-arc -framework Foundation -o $B/objcf "$DB/objc_foundation.m"
t maccc_appkit_window_full "$CC" -O2 -fobjc-arc -framework AppKit -framework Foundation -o $B/akw "$DB/appkit_window.m"
t maccc_appkit_window_compile_only "$CC" -O2 -fobjc-arc -c -o $B/akw.o "$DB/appkit_window.m"
t maccc_demo_hello_appkit_full "$CC" -fno-objc-arc -Wno-objc-root-class -framework AppKit -framework Foundation -framework CoreFoundation -o $B/demo "$REPO/runtime/gui/demo/hello_appkit.m"
t mac_bundle "$REPO/runtime/scripts/mac-bundle" $B/demo dev.macbox.x $B/X.app
t clang_version clang-18 --version
# raw clang compile of the same file (wrapper overhead = full - raw)
t raw_clang_hello_compile clang-18 --target=x86_64-apple-macos11.0 -O2 -c -o $B/raw.o "$DB/hello.c" -nostdlibinc -isystem "$REPO/runtime/sdk/include"
# ccache: only -c compiles are cacheable
if sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq ccache >/dev/null 2>&1; then
  printf '#!/bin/sh\nexec ccache clang-18 "$@"\n' >/tmp/ccache-clang; chmod +x /tmp/ccache-clang
  export CCACHE_DIR=/tmp/ccache; ccache -C >/dev/null 2>&1
  s=${EPOCHREALTIME/./}; MACBOX_CLANG=/tmp/ccache-clang "$CC" -O2 -fobjc-arc -c -o $B/akw_cc.o "$DB/appkit_window.m" >/dev/null 2>&1; e=${EPOCHREALTIME/./}
  rec ccache_appkit_compile_miss "$(( e - s ))e-3"
  t ccache_appkit_compile_hit env MACBOX_CLANG=/tmp/ccache-clang "$CC" -O2 -fobjc-arc -c -o $B/akw_cc.o "$DB/appkit_window.m"
  t ccache_hello_full_hit_attempt env MACBOX_CLANG=/tmp/ccache-clang "$CC" -O2 -o $B/hello_cc "$DB/hello.c"
  ccache -s >"$OUT/ccache_stats.txt" 2>&1
fi
# whole darwin-bins suite (compile + run under Darling): first vs repeated
for i in 1 2 3; do
  s=${EPOCHREALTIME/./}; env -u DISPLAY BUILD_DIR=/tmp/dbins$i bash "$DB/run_tests.sh" >"$OUT/darwin_bins_run$i.log" 2>&1; e=${EPOCHREALTIME/./}
  rec darwin_bins_suite "$(( e - s ))e-3"
done
echo done
