#!/bin/bash
# clean agent-loop comparison: field cleared (untimed) before every iteration so the app never spins
set -u
MB=~/bin/macbox; N=20; W=2; L=/tmp/macbox-darling-$(id -u)/apps/dev.macbox.demo.log; O=/tmp/loop.tsv; : >$O
$MB --backend darling boot >/dev/null; $MB --backend darling install /tmp/demo/MacboxDemo.app >/dev/null; $MB --backend darling launch dev.macbox.demo >/dev/null
until grep -q window-shown $L; do sleep 0.05; done; sleep 2
export DISPLAY=$(grep -o '"display": *"[^"]*"' /tmp/macbox-darling-$(id -u)/state.json | sed 's/.*"\(:[0-9]*\)"/\1/')
clear_field() { xdotool mousemove 280 507 click --delay 0 1 key ctrl+a BackSpace; sleep 0.3; }
appcpu() { local p a b; p=$(pgrep -f "^/Applications/MacboxDemo.app" | head -1); a=$(awk '{print $14+$15}' /proc/$p/stat); sleep 3; b=$(awk '{print $14+$15}' /proc/$p/stat); echo $(( (b-a) * 100 / 3 / $(getconf CLK_TCK) )); }
echo "appcpu_before $(appcpu)"
for ((i=0;i<W+N;i++)); do clear_field
  s=${EPOCHREALTIME/./}
  $MB --backend darling screenshot -o /tmp/a.png >/dev/null; $MB --backend darling tap 280 507 >/dev/null
  $MB --backend darling screenshot -o /tmp/b.png >/dev/null; $MB --backend darling type hello >/dev/null
  $MB --backend darling screenshot -o /tmp/c.png >/dev/null
  e=${EPOCHREALTIME/./}; ((i>=W)) && printf 'cli_loop\t%se-3\n' $((e-s)) >>$O
done
for ((i=0;i<W+N;i++)); do clear_field
  s=${EPOCHREALTIME/./}
  import -window root png:/tmp/a.png; xdotool mousemove 280 507 click --delay 0 1
  import -window root png:/tmp/b.png; xdotool type --delay 0 -- hello
  import -window root png:/tmp/c.png
  e=${EPOCHREALTIME/./}; ((i>=W)) && printf 'raw_tools_delay0_loop\t%se-3\n' $((e-s)) >>$O
done
for ((i=0;i<W+N;i++)); do clear_field
  s=${EPOCHREALTIME/./}
  xwd -root -silent >/tmp/a.xwd; xdotool mousemove 280 507 click --delay 0 1
  xwd -root -silent >/tmp/b.xwd; xdotool type --delay 0 -- hello
  xwd -root -silent >/tmp/c.xwd
  e=${EPOCHREALTIME/./}; ((i>=W)) && printf 'raw_xwd_nopng_delay0_loop\t%se-3\n' $((e-s)) >>$O
done
python3 - <<'PY'
import json, subprocess, time
mb = "/home/user/bin/macbox"
p = subprocess.Popen([mb, "--backend", "darling", "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, bufsize=0)
rid = 0
def call(method, params=None, notify=False):
    global rid
    m = {"jsonrpc": "2.0", "method": method}
    if params is not None: m["params"] = params
    if not notify: rid += 1; m["id"] = rid
    p.stdin.write((json.dumps(m) + "\n").encode())
    if notify: return
    while True:
        r = json.loads(p.stdout.readline())
        if r.get("id") == rid:
            assert not r.get("error") and not r.get("result", {}).get("isError"), r
            return r
call("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "perf", "version": "0"}})
call("notifications/initialized", notify=True)
t = lambda n, a: call("tools/call", {"name": n, "arguments": a})
out = open("/tmp/loop.tsv", "a")
for i in range(22):
    subprocess.run("xdotool mousemove 280 507 click --delay 0 1 key ctrl+a BackSpace; sleep 0.3", shell=True)
    s = time.monotonic()
    t("screenshot", {}); t("tap", {"x": 280, "y": 507}); t("screenshot", {}); t("type_text", {"text": "hello"}); t("screenshot", {})
    if i >= 2: out.write(f"mcp_loop\t{(time.monotonic() - s) * 1000}\n")
out.close(); p.stdin.close(); p.wait()
PY
echo "appcpu_after $(appcpu)"
xdotool mousemove 550 507 click --delay 0 1; sleep 0.5; grep button-click $L | tail -1
echo LOOP_DONE
