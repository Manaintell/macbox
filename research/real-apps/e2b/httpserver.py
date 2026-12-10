#!/usr/bin/env python3
"""Local HTTP server for the URLSession apps (14, 15). Python standard library only.
GET /api/items -> 3 JSON items; POST /api/echo -> echoes the JSON body; GET /blob -> 65536 bytes;
anything else -> 404. Usage: httpserver.py [port] (default 8765, binds 127.0.0.1)."""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def _send(self, code, body, ctype):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/api/items":
            items = [{"id": i + 1, "name": n} for i, n in enumerate(["alpha", "beta", "gamma"])]
            self._send(200, json.dumps({"items": items}).encode(), "application/json; charset=utf-8")
        elif path == "/blob":
            self._send(200, bytes(i % 251 for i in range(65536)), "application/octet-stream")
        else:
            self._send(404, b'{"error":"not found"}', "application/json")

    def do_POST(self):
        n = int(self.headers.get("Content-Length", "0"))
        raw = self.rfile.read(n) if n else b""
        try:
            received = json.loads(raw or b"null")
        except ValueError:
            received = raw.decode("utf-8", "replace")
        if self.path.split("?")[0] == "/api/echo":
            self._send(200, json.dumps({"method": "POST", "received": received}).encode(), "application/json")
        else:
            self._send(404, b'{"error":"not found"}', "application/json")

    def log_message(self, fmt, *args):
        sys.stderr.write("httpserver: " + (fmt % args) + "\n")


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8765
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
