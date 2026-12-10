#!/usr/bin/env bash
# End-to-end test of libmacbox_inspector.dylib on a Linux host with Darling, Xvfb, xdotool,
# ImageMagick `import`, clang-18 + lld-18 and python3 (the E2B `macbox-darling` template).
#
#   runtime/inspector/tests/e2e.sh [out-dir]          (default /tmp/inspector-evidence)
#
# What it checks (each step prints PASS/FAIL; exit status = number of failures):
#   1. builds the dylib, NotesApp.app and runtime/tests/darwin-bins/appkit_window with mac-cc
#   2. NotesApp + inspector (env exported inside Darling's shell): tree has the "Add note"
#      Button, and its frame equals the X11 window origin + the app's own layout numbers
#   3. clicks the TextField / "Add note" centres taken from the tree with xdotool; the app
#      logs "ADD <text>" and the tree then shows "Notes: 1"
#   4. press + set_value actions (no pixel input) add 3 more notes -> "Notes: 4"
#   5. error answers for an unknown label and an unknown command
#   6. appkit_window + inspector (env given on the Linux side of `darling shell`):
#      "Click me" Button and "Button clicked" label; press -> the app logs a second click;
#      an xdotool click on the tree's centre -> a third; Darling's bash skips the injection
#   7. negative control: a build that calls accept(fd, NULL, NULL) dies at the first connection
# SPDX-License-Identifier: MIT OR Apache-2.0
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
I="$(cd "$here/.." && pwd)"
R="$(cd "$I/../.." && pwd)"
OUT="${1:-/tmp/inspector-evidence}"
W="$(mktemp -d /tmp/mbi-e2e.XXXXXX)"
mkdir -p "$OUT"
INS="python3 $I/macbox_inspect.py"
fails=0
pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; fails=$((fails + 1)); }
check() { local what=$1; shift; if "$@"; then pass "$what"; else fail "$what"; fi; }
shot() { import -window root "$OUT/$1.png" && echo "screenshot $OUT/$1.png"; }
wait_log() { # wait_log <file> <fixed string> <min count> [seconds]
  local end=$(( $(date +%s) + ${4:-10} ))
  while [ "$(date +%s)" -lt "$end" ]; do
    [ "$(grep -cF -- "$2" "$1" 2>/dev/null || true)" -ge "$3" ] && return 0
    sleep 0.2
  done
  return 1
}
D() { echo "/Volumes/SystemRoot$(realpath -m "$1")"; }

# ---------------------------------------------------------------- 1. build
"$I/build.sh" "$W" >/dev/null || { echo "FAIL: dylib build"; exit 1; }
cc="$R/runtime/scripts/mac-cc"
(cd "$W" && "$cc" -fobjc-arc -framework AppKit -framework Foundation -o NotesApp "$I/tests/NotesApp.m" \
  && "$R/runtime/scripts/mac-bundle" NotesApp dev.macbox.notes NotesApp.app "macbox Notes" >/dev/null \
  && "$cc" -fobjc-arc -framework AppKit -o appkit_window "$R/runtime/tests/darwin-bins/appkit_window.m") \
  || { echo "FAIL: app build"; exit 1; }
file "$W/libmacbox_inspector.dylib" | sed "s|$W/||" | tee "$OUT/build.txt"
pass "build (dylib, NotesApp.app, appkit_window)"

# ---------------------------------------------------------------- X + Darling
export DISPLAY="${DISPLAY:-:99}"
if ! xdpyinfo >/dev/null 2>&1; then
  setsid Xvfb "$DISPLAY" -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb-e2e.log 2>&1 &
  for _ in $(seq 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
fi
timeout 120 darling shell true </dev/null >/dev/null 2>&1

# ---------------------------------------------------------------- 2. NotesApp tree
NLOG="$OUT/notes-app.log"; NSOCK="$W/notes.sock"
"$I/tests/launch-injected.sh" "$W/NotesApp.app" "$W/libmacbox_inspector.dylib" "$NSOCK" "$NLOG" >"$OUT/notes-ping.json" \
  || { fail "NotesApp inspector did not come up"; exit 1; }
check "ping answers from NotesApp" grep -q '"process": "NotesApp"' "$OUT/notes-ping.json"
for _ in $(seq 100); do xdotool search --onlyvisible --name 'macbox Notes' >/dev/null 2>&1 && break; sleep 0.2; done
sleep 1   # the listener is up before the window is mapped and drawn
shot notes-1-launched
$INS -s "$NSOCK" tree >"$OUT/notes-tree-0.json"
$INS -s "$NSOCK" outline >"$OUT/notes-outline-0.txt"
wid=$(xdotool search --onlyvisible --name 'macbox Notes' | head -1)
eval "$(xdotool getwindowgeometry --shell "$wid")"
echo "xdotool window geometry: ${WIDTH}x${HEIGHT}+${X}+${Y}" | tee "$OUT/notes-xwindow.txt"
# NotesApp.m: content 560x420, "Add note" at (372,308) 80x32 in bottom-left content coords.
# Window frame = content + title bar, so top-left y of the button = Y + (HEIGHT - 308 - 32).
check "tree: Add note Button frame == X window origin + app layout" python3 - "$OUT/notes-tree-0.json" "$X" "$Y" "$WIDTH" "$HEIGHT" <<'EOF'
import json, sys
t = json.load(open(sys.argv[1]))["tree"]; X, Y, Wd, H = map(int, sys.argv[2:6])
def walk(n):
    yield n
    for c in n.get("children", []): yield from walk(c)
nodes = list(walk(t))
win = next(n for n in nodes if n["role"] == "Window")
b = next(n for n in nodes if n["role"] == "Button" and n.get("label") == "Add note")
want_win = {"x": X, "y": Y, "width": Wd, "height": H}
want_btn = {"x": X + 372, "y": Y + (H - 308 - 32), "width": 80, "height": 32}
print("window", win["frame"], "xdotool", want_win)
print("Add note", b["frame"], "expected", want_btn, "enabled", b["enabled"], "visible", b["visible"])
assert t["role"] == "Application" and t["frame"]["width"] > 0 and t["frame"]["height"] > 0, "root frame should be the screen"
assert win["frame"] == want_win, "window frame mismatch"
assert b["frame"] == want_btn, "button frame mismatch"
assert b["enabled"] and b["visible"]
assert any(n["role"] == "TextField" for n in nodes)
assert any(n["role"] == "StaticText" and n.get("label") == "Notes: 0" for n in nodes)
EOF

# ---------------------------------------------------------------- 3. pixel clicks at tree centres
read -r fx fy < <($INS -s "$NSOCK" center --role TextField --value "")
read -r bx by < <($INS -s "$NSOCK" center --label "Add note")
echo "TextField centre $fx,$fy  Add note centre $bx,$by" | tee "$OUT/notes-pixel-targets.txt"
xdotool mousemove "$fx" "$fy" click 1; sleep 0.5
xdotool type --delay 40 "typed via xdotool"; sleep 0.3
xdotool mousemove "$bx" "$by" click 1
check "xdotool click at tree centre of Add note -> app logs ADD" wait_log "$NLOG" "ADD typed via xdotool" 1 10
check "tree shows Notes: 1 after the pixel click" $INS -s "$NSOCK" wait --label "Notes: 1" --timeout 10
shot notes-2-after-pixel-click

# ---------------------------------------------------------------- 4. press / set_value actions
fpath=$(python3 -c 'import json,sys
def walk(n):
    yield n
    for c in n.get("children", []): yield from walk(c)
print(next(n["path"] for n in walk(json.load(open(sys.argv[1]))["tree"]) if n["role"] == "TextField"))' "$OUT/notes-tree-0.json")
: >"$OUT/notes-actions.jsonl"
for i in 1 2 3; do
  $INS -s "$NSOCK" set-value --path "$fpath" --text "inspector note $i" | python3 -c 'import json,sys; print(json.dumps(json.load(sys.stdin)))' >>"$OUT/notes-actions.jsonl"
  $INS -s "$NSOCK" press --label "Add note" --role Button | python3 -c 'import json,sys; print(json.dumps(json.load(sys.stdin)))' >>"$OUT/notes-actions.jsonl"
done
check "press x3: app logs ADD inspector note 1..3" wait_log "$NLOG" "ADD inspector note" 3 10
check "tree shows Notes: 4 (1 pixel + 3 press)" $INS -s "$NSOCK" wait --label "Notes: 4" --timeout 10
$INS -s "$NSOCK" tree >"$OUT/notes-tree-final.json"
$INS -s "$NSOCK" outline >"$OUT/notes-outline-final.txt"
check "final list text contains all four notes" python3 - "$OUT/notes-tree-final.json" <<'EOF'
import json, sys
t = json.load(open(sys.argv[1]))["tree"]
def walk(n):
    yield n
    for c in n.get("children", []): yield from walk(c)
vals = [n.get("value") or "" for n in walk(t)]
lst = next(v for v in vals if v.startswith("1. "))
print(repr(lst))
assert lst.split("\n") == ["1. typed via xdotool", "2. inspector note 1", "3. inspector note 2", "4. inspector note 3"]
EOF
shot notes-3-after-press-actions
grep -E '^(ADD|CLEAR)' "$NLOG" | tee "$OUT/notes-app-events.txt"

# ---------------------------------------------------------------- 5. errors
{ $INS -s "$NSOCK" press --label "No such button"; $INS -s "$NSOCK" press --path 0/0/0; } >"$OUT/notes-errors.json" 2>&1
python3 - "$NSOCK" >>"$OUT/notes-errors.json" <<'EOF'
import socket, sys
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1])
s.sendall(b'{"id":"x","cmd":"bogus"}\nnot json\n'); s.settimeout(5)
buf = b""
while buf.count(b"\n") < 2: buf += s.recv(4096)
print(buf.decode(), end="")
EOF
check "errors: unknown label, non-control press, unknown cmd, bad JSON" \
  bash -c "grep -q 'no element with label' '$OUT/notes-errors.json' && grep -q 'is not an NSControl' '$OUT/notes-errors.json' && grep -q 'unknown cmd' '$OUT/notes-errors.json' && grep -q 'bad JSON' '$OUT/notes-errors.json'"

# ---------------------------------------------------------------- 6. appkit_window, env from the Linux side
ALOG="$OUT/appkit-window.log"; ASOCK="$W/appkit.sock"; rm -f "$ASOCK"
(MACBOX_HOLD_SECONDS=45 MACBOX_INSPECTOR_VERBOSE=1 MACBOX_INSPECTOR_SOCKET="$(D "$ASOCK")" DYLD_INSERT_LIBRARIES="$(D "$W/libmacbox_inspector.dylib")" \
  setsid darling shell "$(D "$W/appkit_window")" </dev/null >"$ALOG" 2>&1 &)
for _ in $(seq 150); do $INS -s "$ASOCK" --timeout 2 ping >"$OUT/appkit-ping.json" 2>/dev/null && break; sleep 0.2; done
check "ping answers from appkit_window (env set on the Linux side)" grep -q '"process": "appkit_window"' "$OUT/appkit-ping.json"
$INS -s "$ASOCK" wait --label "Button clicked" --timeout 10 >/dev/null
$INS -s "$ASOCK" tree >"$OUT/appkit-tree.json"
$INS -s "$ASOCK" outline | tee "$OUT/appkit-outline.txt"
check "appkit tree: Click me Button + Button clicked label" \
  bash -c "grep -q 'Button \"Click me\"' '$OUT/appkit-outline.txt' && grep -q 'StaticText \"Button clicked\"' '$OUT/appkit-outline.txt'"
$INS -s "$ASOCK" press --label "Click me" >"$OUT/appkit-press.json"
check "press Click me -> app logs a 2nd click" wait_log "$ALOG" "button clicked" 2 10
read -r cx cy < <($INS -s "$ASOCK" center --label "Click me")
xdotool mousemove "$cx" "$cy" click 1
check "xdotool click at tree centre of Click me -> app logs a 3rd click" wait_log "$ALOG" "button clicked" 3 10
shot appkit-window
grep -E 'not the target|listening on|button clicked|window shown' "$ALOG" | tee "$OUT/appkit-events.txt"
check "gating: Darling's bash/path_helper got the dylib but passed it on; only the app listens" \
  bash -c "grep -q 'not the target (/bin/bash)' '$ALOG' && [ \$(grep -c 'listening on' '$ALOG') = 1 ]"

# ---------------------------------------------------------------- timing
timeout 60 python3 - "$NSOCK" <<'EOF' | tee "$OUT/timing.txt"
import json, socket, sys, time
ms = []
for _ in range(20):
    t = time.time(); s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect(sys.argv[1])
    s.sendall(b'{"id":1,"cmd":"tree"}\n'); buf = b""
    while not buf.endswith(b"\n"): buf += s.recv(65536)
    s.close(); ms.append((time.time() - t) * 1000)
r = json.loads(buf)
ms.sort()
print(f"tree round trip over the unix socket, 20 runs: min {ms[0]:.1f} ms, median {ms[10]:.1f} ms, max {ms[-1]:.1f} ms; nodes {r['count']}; in-app main-thread time {r['ms']} ms")
EOF

# ---------------------------------------------------------------- 7. negative control: accept(fd, NULL, NULL)
NEG="$W/neg"; mkdir -p "$NEG"; cp -r "$W/NotesApp.app" "$NEG/NotesApp.app"   # own path, so pgrep sees only this copy
"$cc" -DMBI_TEST_NULL_ACCEPT -O2 -fobjc-arc -dynamiclib -framework Foundation -o "$NEG/libmacbox_inspector.dylib" "$I/src/macbox_inspector.m"
INSPECTOR_WAIT=8 "$I/tests/launch-injected.sh" "$NEG/NotesApp.app" "$NEG/libmacbox_inspector.dylib" "$NEG/n.sock" "$OUT/negative-null-accept.log" \
  >/dev/null 2>&1 && negup=1 || negup=0
sleep 1
{ echo "--- processes still matching the negative-control bundle:"; pgrep -fa "$NEG/NotesApp.app" || echo "(none)"; } >>"$OUT/negative-null-accept.log"
# A live process keeps its listening socket (connect succeeds even if nothing answers); a dead
# one leaves only the socket file, so connect() is refused.
check "negative control: with accept(fd,NULL,NULL) the app dies at the first connection" \
  bash -c "[ $negup = 0 ] && grep -q 'listening on' '$OUT/negative-null-accept.log' && python3 -c 'import socket,sys
s=socket.socket(socket.AF_UNIX)
try: s.connect(sys.argv[1])
except ConnectionRefusedError: sys.exit(0)
sys.exit(1)' '$NEG/n.sock'"

echo "evidence in $OUT; failures: $fails"
exit "$fails"
