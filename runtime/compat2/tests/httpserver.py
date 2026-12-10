#!/usr/bin/env python3
"""Local HTTP/1.1 test server for runtime/compat2/tests/urlsession_test.m (standard library only).
Binds 127.0.0.1. Usage: httpserver.py [port] (default 8766).

GET  /api/items            200 JSON {"items":[...3]}
POST|PUT /api/echo         200 JSON {"method","received","contentType"}
GET  /status/<code>        <code> with a small JSON body
GET  /redirect/<n>         302 to /redirect/<n-1>; /redirect/0 is 200 "done"
POST /see-other            303 to /api/items
GET  /slow?ms=<n>          waits n ms, then 200 "slow"
GET  /blob?n=<bytes>       n bytes (i % 251), application/octet-stream
GET  /headers              200 JSON of selected request headers
GET  /cookie/set           200 with Set-Cookie: compat2=yes
GET  /cookie/get           200 JSON {"cookie": <Cookie header>}
GET  /gzip                 gzip-encoded JSON
GET  /chunked              chunked transfer encoding, 3 chunks
GET  /attachment           Content-Disposition: attachment; filename="report.txt"
SPDX-License-Identifier: MIT OR Apache-2.0
"""
import gzip
import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def _send(self, code, body, ctype="application/json", extra=None):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def _json(self, code, obj, extra=None):
        self._send(code, json.dumps(obj, sort_keys=True).encode(), "application/json; charset=utf-8", extra)

    def do_HEAD(self):
        self.do_GET()

    def do_GET(self):
        u = urlparse(self.path)
        q = parse_qs(u.query)
        p = u.path
        if p == "/api/items":
            self._json(200, {"items": [{"id": i + 1, "name": n} for i, n in enumerate(["alpha", "beta", "gamma"])]})
        elif p.startswith("/status/"):
            code = int(p.split("/")[2])
            self._json(code, {"status": code})
        elif p.startswith("/redirect/"):
            n = int(p.split("/")[2])
            if n <= 0:
                self._send(200, b"done", "text/plain")
            else:
                self._send(302, b"moved", "text/plain", {"Location": "/redirect/%d" % (n - 1)})
        elif p == "/slow":
            time.sleep(int(q.get("ms", ["1000"])[0]) / 1000.0)
            self._send(200, b"slow", "text/plain")
        elif p == "/blob":
            n = int(q.get("n", ["65536"])[0])
            self._send(200, bytes(i % 251 for i in range(n)), "application/octet-stream")
        elif p == "/headers":
            want = ["X-Compat2", "X-Request", "Accept", "Content-Type"]
            self._json(200, {k: self.headers.get(k) for k in want if self.headers.get(k) is not None}
                       | {"hasUserAgent": self.headers.get("User-Agent") is not None})
        elif p == "/cookie/set":
            self._json(200, {"set": True}, {"Set-Cookie": "compat2=yes; Path=/"})
        elif p == "/cookie/get":
            self._json(200, {"cookie": self.headers.get("Cookie")})
        elif p == "/gzip":
            body = gzip.compress(json.dumps({"compressed": True, "pad": "x" * 200}).encode())
            self._send(200, body, "application/json", {"Content-Encoding": "gzip"})
        elif p == "/chunked":
            self.send_response(200)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            for part in (b"one,", b"two,", b"three"):
                self.wfile.write(b"%x\r\n%s\r\n" % (len(part), part))
                self.wfile.flush()
                time.sleep(0.05)
            self.wfile.write(b"0\r\n\r\n")
        elif p == "/attachment":
            self._send(200, b"report body", "text/plain", {"Content-Disposition": 'attachment; filename="report.txt"'})
        else:
            self._json(404, {"error": "not found"})

    def _body(self):
        n = int(self.headers.get("Content-Length", "0"))
        return self.rfile.read(n) if n else b""

    def do_POST(self):
        raw = self._body()
        p = urlparse(self.path).path
        if p == "/see-other":
            self._send(303, b"see other", "text/plain", {"Location": "/api/items"})
            return
        if p != "/api/echo":
            self._json(404, {"error": "not found"})
            return
        try:
            received = json.loads(raw or b"null")
        except ValueError:
            received = raw.decode("utf-8", "replace")
        self._json(200, {"method": self.command, "received": received, "contentType": self.headers.get("Content-Type")})

    do_PUT = do_POST

    def log_message(self, fmt, *args):
        pass


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8766
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
