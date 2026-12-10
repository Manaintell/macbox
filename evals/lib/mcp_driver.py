#!/usr/bin/env python3
# Minimal MCP stdio client used by the evals inside the sandbox. It speaks to `macbox mcp`
# exactly as an agent harness does (newline-delimited JSON-RPC 2.0: initialize ->
# notifications/initialized -> tools/list / tools/call) and writes a full transcript.
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Usage: mcp_driver.py STEPS.json OUT.json SHOTS_DIR -- <server argv...>
#
# STEPS.json is a list of steps:
#   {"label": "...", "method": "tools/list"}
#   {"label": "...", "tool": "tap_element", "args": {...}}
#     optional: "save_image": "name.png"   save the first image content block
#               "sleep_after": seconds
#               "until_contains": "text"   repeat the call until its text output contains this
#               "until_timeout": seconds   (default 30)
#               "timeout": seconds         per-request read timeout (default 180)
#   {"label": "...", "raw_method": "tools/call", "params": {...}}   any JSON-RPC request
#   {"label": "...", "sleep": seconds}
# Inside "args", a value {"$from": "<step label>", "element": "<label>", "coord": "x"|"y"} is
# replaced by the centre of that element, read from the earlier step's text in the `observe`
# format `"<label>" @center_x,center_y wxh` (device points).
import base64
import re
import json
import os
import select
import subprocess
import sys
import time

steps_path, out_path, shots_dir = sys.argv[1], sys.argv[2], sys.argv[3]
argv = sys.argv[sys.argv.index("--") + 1:]
steps = json.load(open(steps_path))
shots_dir = os.path.abspath(shots_dir)  # callers use saved paths from another cwd
os.makedirs(shots_dir, exist_ok=True)

stderr_path = out_path + ".stderr.log"
proc = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                        stderr=open(stderr_path, "wb"), bufsize=0)
buf = b""
next_id = 0
transcript = {"argv": argv, "steps": [], "notifications": []}


def send(obj):
    proc.stdin.write((json.dumps(obj) + "\n").encode())
    proc.stdin.flush()


def read_response(want_id, timeout):
    """Read lines until the response with id == want_id. Returns (msg, error_string)."""
    global buf
    deadline = time.time() + timeout
    while True:
        while b"\n" in buf:
            line, buf = buf.split(b"\n", 1)
            line = line.strip()
            if not line:
                continue
            try:
                msg = json.loads(line)
            except ValueError:
                transcript["notifications"].append({"unparsed": line.decode(errors="replace")[:2000]})
                continue
            if msg.get("id") == want_id and ("result" in msg or "error" in msg):
                return msg, None
            transcript["notifications"].append(msg)
        left = deadline - time.time()
        if left <= 0:
            return None, "timeout after %ss" % timeout
        r, _, _ = select.select([proc.stdout], [], [], min(left, 1.0))
        if r:
            chunk = os.read(proc.stdout.fileno(), 1 << 20)
            if not chunk:
                return None, "server closed stdout (exit %s)" % proc.poll()
            buf += chunk


def request(method, params, timeout=180):
    global next_id
    next_id += 1
    rid = next_id
    t0 = time.time()
    try:
        send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
    except (BrokenPipeError, OSError) as e:
        return None, "write failed: %s" % e, 0
    msg, err = read_response(rid, timeout)
    return msg, err, int((time.time() - t0) * 1000)


def text_of(msg):
    if not msg or "result" not in msg:
        return ""
    return "\n".join(c.get("text", "") for c in msg["result"].get("content", []) if c.get("type") == "text")


def strip_images(msg, save_as):
    """Save the first image block (if asked) and replace image data with a short marker."""
    saved = None
    if msg and isinstance(msg.get("result"), dict):
        for c in msg["result"].get("content", []):
            if c.get("type") == "image":
                data = base64.b64decode(c.get("data", ""))
                if save_as and saved is None:
                    if save_as.endswith(".img"):  # extension from the MIME type
                        ext = {"image/png": ".png", "image/jpeg": ".jpg"}.get(c.get("mimeType"), ".bin")
                        save_as = save_as[:-4] + ext
                    saved = os.path.join(shots_dir, save_as)
                    open(saved, "wb").write(data)
                c["data"] = "<%d bytes base64-decoded>" % len(data)
    return saved


init, err, ms = request("initialize", {
    "protocolVersion": "2025-06-18",
    "capabilities": {},
    "clientInfo": {"name": "macbox-evals", "version": "1"},
}, timeout=60)
transcript["initialize"] = {"response": init, "error": err, "ms": ms}
if init is not None:
    send({"jsonrpc": "2.0", "method": "notifications/initialized"})

by_label = {}


def resolve(v):
    if isinstance(v, dict) and "$from" in v:
        txt = by_label.get(v["$from"], {}).get("text", "")
        num = r"(-?\d+(?:\.\d+)?)"
        m = re.search(re.escape('"%s"' % v["element"]) + r" @" + num + "," + num + " " + num + "x" + num, txt)
        if not m:
            raise KeyError("element %r not found in step %r" % (v["element"], v["$from"]))
        cx, cy = float(m.group(1)), float(m.group(2))  # observe prints the centre
        return cx if v.get("coord") == "x" else cy
    if isinstance(v, dict):
        return {k: resolve(x) for k, x in v.items()}
    if isinstance(v, list):
        return [resolve(x) for x in v]
    return v


for st in steps:
    rec = {"label": st.get("label")}
    if init is None:
        rec["error"] = "not initialized: %s" % err
        transcript["steps"].append(rec)
        continue
    if "sleep" in st:
        time.sleep(st["sleep"])
        rec["slept"] = st["sleep"]
        transcript["steps"].append(rec)
        continue
    if "method" in st:
        method, params = st["method"], st.get("params", {})
    elif "raw_method" in st:
        method, params = st["raw_method"], st.get("params", {})
    else:
        try:
            method, params = "tools/call", {"name": st["tool"], "arguments": resolve(st.get("args", {}))}
        except KeyError as e:
            rec["error"] = "argument template: %s" % e
            transcript["steps"].append(rec)
            by_label[rec["label"]] = rec
            continue
    rec["method"], rec["params"] = method, params
    tries = 0
    deadline = time.time() + st.get("until_timeout", 30)
    while True:
        tries += 1
        msg, err, ms = request(method, params, st.get("timeout", 180))
        want = st.get("until_contains")
        if not want or err or want in text_of(msg) or time.time() > deadline:
            break
        time.sleep(1.0)
    rec["tries"] = tries
    rec["ms"] = ms
    rec["error"] = err
    rec["saved_image"] = strip_images(msg, st.get("save_image"))
    rec["text"] = text_of(msg)
    rec["response"] = msg
    rec["is_error"] = bool(msg and isinstance(msg.get("result"), dict) and msg["result"].get("isError"))
    transcript["steps"].append(rec)
    by_label[rec["label"]] = rec
    if st.get("sleep_after"):
        time.sleep(st["sleep_after"])

try:
    proc.stdin.close()
except OSError:
    pass
try:
    transcript["exit_code"] = proc.wait(timeout=30)
except subprocess.TimeoutExpired:
    proc.kill()
    transcript["exit_code"] = "killed after 30 s"
json.dump(transcript, open(out_path, "w"), indent=1)
print("mcp_driver: %d steps, exit %s" % (len(transcript["steps"]), transcript["exit_code"]))
