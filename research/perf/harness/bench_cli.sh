#!/usr/bin/env bash
# research/perf: CLI- and tool-level latency ladder for the darling backend, run INSIDE the sandbox.
# Timing uses bash's $EPOCHREALTIME (no fork per sample). Output: "<name>\t<ms>" lines in $OUT/cli.tsv.
# Usage: bench_cli.sh <macbox-bin> <App.app> <runs> <warmup> <outdir>
set -uo pipefail
MB="$1"; APP="$2"; N="$3"; W="$4"; OUT="$5"
mkdir -p "$OUT"; TSV="$OUT/cli.tsv"; : >"$TSV"
BID=dev.macbox.demo; EXE=hello_appkit
FIELD="280 507"; BTN="550 507"; BLANK="1100 100"
STATE="${MACBOX_DARLING_STATE:-/tmp/macbox-darling-$(id -u)}"
APPLOG="$STATE/apps/$BID.log"

now() { local t=${EPOCHREALTIME/./}; echo "$t"; }      # microseconds
rec() { printf '%s\t%s\n' "$1" "$2" >>"$TSV"; }
# t <name> <cmd...>: W warmups then N timed runs of a command (stdout/stderr discarded)
t() {
  local name="$1"; shift; local i s e
  for ((i = 0; i < W + N; i++)); do
    s=${EPOCHREALTIME/./}; "$@" >/dev/null 2>&1; local rc=$?; e=${EPOCHREALTIME/./}
    if ((rc != 0)); then echo "FAIL($rc) $name: $*" >>"$OUT/errors.txt"; fi
    ((i >= W)) && rec "$name" "$(( (e - s) ))e-3"
  done
}
clicks() { local n; n=$(grep -c button-click "$APPLOG" 2>/dev/null); echo "${n:-0}"; }
shown() { local n; n=$(grep -c window-shown "$APPLOG" 2>/dev/null); echo "${n:-0}"; }

echo "== floors"
t floor_bin_true /bin/true
t floor_sh_c_true /bin/sh -c true
t macbox_version "$MB" --version

echo "== boot tiers"
"$MB" --backend darling shutdown >/dev/null 2>&1
# tier: container up, Xvfb down (what `macbox bench` boot measures)
for ((i = 0; i < W + N; i++)); do
  s=$(now); "$MB" --backend darling boot >/dev/null 2>&1; e=$(now); ((i >= W)) && rec boot_container_up "$(( e - s ))e-3"
  s=$(now); "$MB" --backend darling shutdown >/dev/null 2>&1; e=$(now); ((i >= W)) && rec shutdown "$(( e - s ))e-3"
done
# tier: container stopped (darling shutdown) -> macbox boot (real launcher via shim)
for ((i = 0; i < 1 + (N < 10 ? N : 10); i++)); do
  /usr/bin/darling shutdown </dev/null >/dev/null 2>&1; sleep 1
  s=$(now); "$MB" --backend darling boot >/dev/null 2>&1; e=$(now); ((i >= 1)) && rec boot_container_stopped "$(( e - s ))e-3"
  "$MB" --backend darling shutdown >/dev/null 2>&1
done
# tier: first-ever prefix (prefix removed), 3 runs
cp -a ~/.darling /tmp/darling-prefix-backup 2>/dev/null
for ((i = 0; i < 3; i++)); do
  /usr/bin/darling shutdown </dev/null >/dev/null 2>&1; sleep 1; rm -rf ~/.darling
  s=$(now); PATH=/usr/bin:/bin "$MB" --backend darling boot >/dev/null 2>&1; e=$(now); rec boot_first_ever_prefix "$(( e - s ))e-3"
  "$MB" --backend darling shutdown >/dev/null 2>&1
done
/usr/bin/darling shutdown </dev/null >/dev/null 2>&1; sleep 1; rm -rf ~/.darling; cp -a /tmp/darling-prefix-backup ~/.darling
"$MB" --backend darling boot >/dev/null 2>&1
t boot_already_booted "$MB" --backend darling boot
t status "$MB" --backend darling status

echo "== darling shell round trips"
t darling_shell_sh_true_shim darling shell /bin/sh -c true
t darling_shell_sh_true_direct /usr/bin/darling shell /bin/sh -c true
t darling_shell_usr_bin_true /usr/bin/darling shell /usr/bin/true

echo "== install"
t install "$MB" --backend darling install "$APP"

echo "== launch / terminate"
for ((i = 0; i < W + N; i++)); do
  b=0   # macbox truncates the per-app log at every launch
  s=$(now); "$MB" --backend darling launch $BID >/dev/null 2>&1; e=$(now)
  ((i >= W)) && rec launch_return "$(( e - s ))e-3"
  until (( $(shown) > b )) || (( $(now) - s > 60000000 )); do sleep 0.01; done
  e2=$(now); ((i >= W)) && rec launch_to_window_shown_log "$(( e2 - s ))e-3"
  sleep 0.3
  s=$(now); "$MB" --backend darling terminate $BID >/dev/null 2>&1; e=$(now)
  ((i >= W)) && rec terminate "$(( e - s ))e-3"
done
"$MB" --backend darling launch $BID >/dev/null 2>&1
until (( $(shown) > 0 )); do sleep 0.05; done; sleep 1.5
export DISPLAY="$(grep -o '"display": *"[^"]*"' "$STATE/state.json" | sed 's/.*"\(:[0-9]*\)"/\1/')"
echo "DISPLAY=$DISPLAY" >"$OUT/display.txt"

echo "== screenshot ladder"
t im_import_version import -version
t im_convert_version convert -version
t xwd_root_raw sh -c 'xwd -root -silent >/dev/null'
xwd -root -silent >/tmp/frame.xwd
import -window root rgb:/tmp/frame.rgb
t convert_xwd_to_png sh -c 'convert xwd:/tmp/frame.xwd png:- >/dev/null'
t convert_rgb_to_png sh -c 'convert -size 1280x800 -depth 8 rgb:/tmp/frame.rgb png:- >/dev/null'
t import_root_rgb sh -c 'import -window root rgb:- >/dev/null'
t import_root_png sh -c 'import -window root png:- >/dev/null'
t import_root_png_q1 sh -c 'import -window root -quality 1 png:- >/dev/null'
t import_root_ppm sh -c 'import -window root ppm:- >/dev/null'
t import_root_png_thread1 sh -c 'MAGICK_THREAD_LIMIT=1 import -window root png:- >/dev/null'
t import_root_png_omp_passive sh -c 'OMP_WAIT_POLICY=passive import -window root png:- >/dev/null'
t convert_xwd_to_png_thread1 sh -c 'MAGICK_THREAD_LIMIT=1 convert xwd:/tmp/frame.xwd png:- >/dev/null'
t xwd_pipe_convert_png_thread1 sh -c 'xwd -root -silent | MAGICK_THREAD_LIMIT=1 convert xwd:- png:- >/dev/null'
t cli_screenshot "$MB" --backend darling screenshot -o /tmp/s.png
ls -l /tmp/s.png | awk '{print "screenshot_bytes\t" $5}' >>"$TSV"

echo "== input"
t xdotool_version xdotool version
t xdotool_click_blank xdotool mousemove $BLANK click 1
t xdotool_mousemove_only xdotool mousemove $BLANK
t xdotool_click_only xdotool click 1
t xdotool_click_delay0 xdotool click --delay 0 1
t xdotool_mousemove_click_delay0 xdotool mousemove $BLANK click --delay 0 1
t xdotool_mousedown_up xdotool mousemove $BLANK mousedown 1 mouseup 1
t cli_tap_blank "$MB" --backend darling tap $BLANK
# tap the button: CLI return, and time to the app's click line (10 ms poll)
for ((i = 0; i < W + N; i++)); do
  c=$(clicks)
  s=$(now); "$MB" --backend darling tap $BTN >/dev/null 2>&1; e=$(now)
  until (( $(clicks) > c )) || (( $(now) - s > 10000000 )); do sleep 0.005; done
  e2=$(now)
  if ((i >= W)); then rec cli_tap_button "$(( e - s ))e-3"; rec cli_tap_to_app_event "$(( e2 - s ))e-3"; fi
  sleep 0.1
done
t cli_swipe_0.1s "$MB" --backend darling swipe 900 100 1000 150 --duration 0.1
t cli_swipe_default_0.3s "$MB" --backend darling swipe 900 100 1000 150
t cli_button_escape "$MB" --backend darling button escape
"$MB" --backend darling tap $FIELD >/dev/null 2>&1
t cli_type_1 "$MB" --backend darling type a
t cli_type_10 "$MB" --backend darling type abcdefghij
t cli_type_50 "$MB" --backend darling type abcdefghijabcdefghijabcdefghijabcdefghijabcdefghij
t cli_type_100 "$MB" --backend darling type abcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghij
t xdotool_type_10_delay12 xdotool type --delay 12 -- abcdefghij
t xdotool_type_10_delay0 xdotool type --delay 0 -- abcdefghij
t xdotool_type_50_delay0 xdotool type --delay 0 -- abcdefghijabcdefghijabcdefghijabcdefghijabcdefghij
t cli_logs "$MB" --backend darling logs --limit 200
t cli_logs_process "$MB" --backend darling logs --process $EXE --limit 50

echo "== agent loop via CLI (5 commands)"
for ((i = 0; i < W + N; i++)); do
  s=$(now)
  "$MB" --backend darling screenshot -o /tmp/l1.png >/dev/null 2>&1
  "$MB" --backend darling tap $FIELD >/dev/null 2>&1
  "$MB" --backend darling screenshot -o /tmp/l2.png >/dev/null 2>&1
  "$MB" --backend darling type hello >/dev/null 2>&1
  "$MB" --backend darling screenshot -o /tmp/l3.png >/dev/null 2>&1
  e=$(now); ((i >= W)) && rec cli_agent_loop_5step "$(( e - s ))e-3"
done
# validation: typed text reaches the app
"$MB" --backend darling tap $BTN >/dev/null 2>&1; sleep 0.5
grep button-click "$APPLOG" | tail -1 >"$OUT/last_click.txt"
grep -c button-click "$APPLOG" >"$OUT/click_count.txt"
echo done
