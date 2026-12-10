#!/usr/bin/env python3
"""make-assets.py <dir> - the Todos sample's bundle images (stdlib only): priority dots
dot-high@2x.png (red), dot-medium@2x.png (orange), dot-low@2x.png (grey), 24x24 px = 12x12 pt."""
import os, struct, sys, zlib

def png(path, w, h, px):
    raw = b''.join(b'\x00' + b''.join(bytes(px(x, y)) for x in range(w)) for y in range(h))
    def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    with open(path, 'wb') as f:
        f.write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)) +
                chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))

d = sys.argv[1] if len(sys.argv) > 1 else '.'
os.makedirs(d, exist_ok=True)
for name, rgb in (('high', (255, 59, 48)), ('medium', (255, 149, 0)), ('low', (142, 142, 147))):
    png(os.path.join(d, 'dot-%s@2x.png' % name), 24, 24,
        lambda x, y, c=rgb: c + (255,) if (x - 11.5) ** 2 + (y - 11.5) ** 2 <= 121 else (0, 0, 0, 0))
print('wrote dot-{high,medium,low}@2x.png to', d)
