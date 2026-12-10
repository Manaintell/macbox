#!/usr/bin/env python3
"""Client for libmacbox_inspector.dylib (see INTEGRATION.md). Python 3 stdlib only.

  macbox_inspect.py -s /tmp/app.sock ping
  macbox_inspect.py -s /tmp/app.sock tree                       # full UiNode JSON
  macbox_inspect.py -s /tmp/app.sock outline                    # one line per node
  macbox_inspect.py -s /tmp/app.sock find --label "Add note"    # node JSON (with frame)
  macbox_inspect.py -s /tmp/app.sock center --label "Add note"  # "x y" for xdotool
  macbox_inspect.py -s /tmp/app.sock press --label "Add note" [--role Button]
  macbox_inspect.py -s /tmp/app.sock set-value --path 0/0/2 --text "hello" [--commit]
  macbox_inspect.py -s /tmp/app.sock focus --path 0/0/2
  macbox_inspect.py -s /tmp/app.sock wait --label "Notes: 3" --timeout 10
  macbox_inspect.py -t 47011 ping                               # loopback TCP instead of a unix socket

SPDX-License-Identifier: MIT OR Apache-2.0
"""
import argparse
import json
import socket
import sys
import time


class Inspector:
    def __init__(self, sock_path=None, tcp_port=None, timeout=10.0):
        self.sock_path, self.tcp_port, self.timeout = sock_path, tcp_port, timeout
        self._n = 0

    def request(self, cmd, **fields):
        """Send one request, return the decoded response dict. One connection per call."""
        self._n += 1
        req = {"id": self._n, "cmd": cmd}
        req.update({k: v for k, v in fields.items() if v is not None})
        if self.tcp_port:
            s = socket.create_connection(("127.0.0.1", int(self.tcp_port)), timeout=self.timeout)
        else:
            s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            s.settimeout(self.timeout)
            s.connect(self.sock_path)
        with s:
            s.sendall((json.dumps(req) + "\n").encode())
            buf = b""
            while not buf.endswith(b"\n"):
                chunk = s.recv(65536)
                if not chunk:
                    break
                buf += chunk
        return json.loads(buf)

    def tree(self):
        r = self.request("tree")
        if not r.get("ok"):
            raise RuntimeError(r.get("error"))
        return r["tree"]


def walk(node, depth=0):
    yield node, depth
    for c in node.get("children", []):
        yield from walk(c, depth + 1)


def find(tree, label=None, identifier=None, value=None, role=None):
    for n, _ in walk(tree):
        if role and n.get("role") != role:
            continue
        if label is not None and n.get("label") == label:
            return n
        if identifier is not None and n.get("identifier") == identifier:
            return n
        if value is not None and n.get("value") == value:
            return n
    return None


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("-s", "--socket", help="unix socket path (Linux side)")
    ap.add_argument("-t", "--tcp", type=int, help="loopback TCP port")
    ap.add_argument("--timeout", type=float, default=10.0)
    ap.add_argument("cmd", choices=["ping", "tree", "outline", "find", "center", "press", "set-value", "focus", "wait"])
    for f in ("label", "identifier", "value", "role", "path", "text"):
        ap.add_argument("--" + f)
    ap.add_argument("--commit", action="store_true", help="set-value: also send the control's action")
    a = ap.parse_args()
    if not (a.socket or a.tcp):
        ap.error("need --socket or --tcp")
    ins = Inspector(a.socket, a.tcp, a.timeout)
    sel = dict(label=a.label, identifier=a.identifier, value=a.value, role=a.role, path=a.path)

    if a.cmd in ("ping",):
        out = ins.request("ping")
    elif a.cmd == "tree":
        out = ins.request("tree")
    elif a.cmd == "outline":
        for n, d in walk(ins.tree()):
            f = n["frame"]
            print(f'{"  " * d}{n["role"]} {json.dumps(n.get("label"))} value={json.dumps(n.get("value"))} '
                  f'[{f["x"]:g},{f["y"]:g} {f["width"]:g}x{f["height"]:g}] path={n.get("path")}'
                  f'{"" if n.get("enabled", True) else " disabled"}{"" if n.get("visible", True) else " hidden"}')
        return 0
    elif a.cmd in ("find", "center"):
        n = find(ins.tree(), a.label, a.identifier, a.value, a.role)
        if not n:
            print("not found", file=sys.stderr)
            return 1
        if a.cmd == "center":
            f = n["frame"]
            print(round(f["x"] + f["width"] / 2), round(f["y"] + f["height"] / 2))
            return 0
        n = {k: v for k, v in n.items() if k != "children"}
        out = n
    elif a.cmd == "press":
        out = ins.request("press", **sel)
    elif a.cmd == "set-value":
        out = ins.request("set_value", text=a.text, commit=True if a.commit else None, **sel)
    elif a.cmd == "focus":
        out = ins.request("focus", **sel)
    elif a.cmd == "wait":
        deadline = time.time() + a.timeout
        while True:
            try:
                n = find(ins.tree(), a.label, a.identifier, a.value, a.role)
            except (OSError, RuntimeError, ValueError):
                n = None
            if n:
                print(json.dumps({k: v for k, v in n.items() if k != "children"}))
                return 0
            if time.time() > deadline:
                print("timeout", file=sys.stderr)
                return 1
            time.sleep(0.2)
    print(json.dumps(out, indent=2))
    return 0 if out.get("ok", True) else 1


if __name__ == "__main__":
    sys.exit(main())
