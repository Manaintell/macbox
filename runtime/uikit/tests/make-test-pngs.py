#!/usr/bin/env python3
"""make-test-pngs.py <dir> - writes the PNGs the UIKit image tests bundle (stdlib only):
  photo.png     120x80, left half red, right half blue (opaque)
  icon@2x.png   64x64 (32x32 points at scale 2): green, with an 8 px transparent border
  avatar.png    40x40, a dark grey disc on transparent
"""
import os, struct, sys, zlib

def png(path, w, h, px):
    raw = b''.join(b'\x00' + b''.join(bytes(px(x, y)) for x in range(w)) for y in range(h))
    def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    with open(path, 'wb') as f:
        f.write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)) +
                chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))

d = sys.argv[1] if len(sys.argv) > 1 else '.'
os.makedirs(d, exist_ok=True)
png(os.path.join(d, 'photo.png'), 120, 80, lambda x, y: (220, 30, 30, 255) if x < 60 else (30, 60, 220, 255))
png(os.path.join(d, 'icon@2x.png'), 64, 64, lambda x, y: (40, 180, 60, 255) if 8 <= x < 56 and 8 <= y < 56 else (0, 0, 0, 0))
png(os.path.join(d, 'avatar.png'), 40, 40, lambda x, y: (70, 70, 80, 255) if (x - 19.5) ** 2 + (y - 19.5) ** 2 <= 361 else (0, 0, 0, 0))
print('wrote photo.png icon@2x.png avatar.png to', d)
