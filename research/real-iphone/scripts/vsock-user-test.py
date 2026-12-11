#!/usr/bin/env python3
"""vsock-user-test.py UDS_PATH [PORT]

Talk to a guest vsock port through a Firecracker-style hybrid vsock unix socket (as served by
rust-vmm's vhost-device-vsock, or QEMU's virtio-vsock-uds-pci): send "CONNECT <port>\\n", expect
"OK <n>\\n", then send a vphoned-style GET /v1/health and print the reply. This is the same
handshake macbox-vphone's UdsConnector uses (crates/macbox-vphone/src/vphoned.rs).
"""
import socket, sys, time
path, port = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 1339
t0 = time.monotonic()
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); s.settimeout(30); s.connect(path)
s.sendall(f"CONNECT {port}\n".encode())
ack = b""
while not ack.endswith(b"\n"):
    c = s.recv(1)
    if not c: break
    ack += c
print("ack:", ack.decode().strip())
s.sendall(b"GET /v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
body = b""
while True:
    d = s.recv(65536)
    if not d: break
    body += d
print(body.decode(errors="replace"))
print(f"round trip {1000 * (time.monotonic() - t0):.1f} ms")
