#!/usr/bin/env python3
"""research/perf: drive one persistent `macbox --backend darling mcp` (JSON-RPC over stdio) and time
each tools/call from request write to response line read. Run inside the sandbox.

Usage: mcp_drive.py <macbox-bin> <runs> <warmup> <out.json>
"""
import json, subprocess, sys, time

mb, n, w, out = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
t0 = time.monotonic()
p = subprocess.Popen([mb, "--backend", "darling", "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=subprocess.DEVNULL, bufsize=0)
rid = 0


def call(method, params=None, notify=False):
    global rid
    msg = {"jsonrpc": "2.0", "method": method}
    if params is not None:
        msg["params"] = params
    if not notify:
        rid += 1
        msg["id"] = rid
    p.stdin.write((json.dumps(msg) + "\n").encode())
    p.stdin.flush()
    if notify:
        return None, 0
    while True:
        line = p.stdout.readline()
        if not line:
            raise RuntimeError("mcp server closed stdout")
        r = json.loads(line)
        if r.get("id") == rid:
            return r, len(line)


samples, sizes = {}, {}


def rec(k, v):
    samples.setdefault(k, []).append(v)


s = time.monotonic()
call("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                    "clientInfo": {"name": "perf", "version": "0"}})
call("notifications/initialized", notify=True)
rec("mcp_spawn_and_initialize", (time.monotonic() - s) * 1000)


def tool(name, args):
    s = time.monotonic()
    r, nbytes = call("tools/call", {"name": name, "arguments": args})
    dt = (time.monotonic() - s) * 1000
    if r.get("error") or r.get("result", {}).get("isError"):
        raise RuntimeError(f"{name} failed: {json.dumps(r)[:500]}")
    return dt, nbytes


ops = [
    ("mcp_status", "status", {}),
    ("mcp_screenshot", "screenshot", {}),
    ("mcp_tap_blank", "tap", {"x": 1100, "y": 100}),
    ("mcp_type_10", "type_text", {"text": "abcdefghij"}),
    ("mcp_logs", "logs", {"limit": 200}),
]
for key, name, args in ops:
    for i in range(w + n):
        dt, nb = tool(name, args)
        if i >= w:
            rec(key, dt)
            sizes.setdefault(key + "_response_bytes", []).append(nb)

# agent loop: screenshot -> tap(field) -> screenshot -> type -> screenshot
for i in range(w + n):
    s = time.monotonic()
    tool("screenshot", {})
    tool("tap", {"x": 280, "y": 507})
    tool("screenshot", {})
    tool("type_text", {"text": "hello"})
    tool("screenshot", {})
    if i >= w:
        rec("mcp_agent_loop_5step", (time.monotonic() - s) * 1000)

p.stdin.close()
p.wait(timeout=10)
json.dump({"samples_ms": samples, "sizes": sizes}, open(out, "w"), indent=1)
print("wrote", out)
