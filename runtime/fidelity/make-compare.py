#!/usr/bin/env python3
"""make-compare.py - side-by-side images: reference (macOS) | stock Darling | round-1 theme (if
linux-round1/ exists) | current theme (linux-after/).

    make-compare.py [FIDELITY_DIR]     writes FIDELITY_DIR/compare/<app>-<appearance>.png

Each panel is the full captured window at 1x, top-aligned on a neutral canvas with its label and
the app's fidelity score (from score.py) for before/after.
"""
import os
import sys

from PIL import Image, ImageDraw

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import score  # noqa: E402

D = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(os.path.abspath(__file__)))
REF, BEFORE, R1, AFTER = (os.path.join(D, x) for x in ("reference", "linux-before", "linux-round1", "linux-after"))
OUT = os.path.join(D, "compare")
os.makedirs(OUT, exist_ok=True)
names = sorted(f[:-4] for f in os.listdir(REF) if f.endswith(".png"))
for n in names:
    panels = []
    for label, d in (("macOS 26 (reference)", REF), ("Darling stock", BEFORE), ("macbox theme round 1", R1), ("macbox theme round 2", AFTER)):
        p = os.path.join(d, n + ".png")
        if not os.path.exists(p):
            continue
        txt = label
        if d != REF:
            ref, rmeta = score.load(REF, n)
            test, tmeta = score.load(d, n)
            txt += "  fidelity %.1f" % score.score_pair(ref, rmeta, test, tmeta)[0]["score"]
        panels.append((txt, Image.open(p).convert("RGB")))
    W = sum(im.width for _, im in panels) + 20 * (len(panels) + 1)
    H = max(im.height for _, im in panels) + 44
    c = Image.new("RGB", (W, H), (128, 128, 128))
    dr = ImageDraw.Draw(c)
    x = 20
    for txt, im in panels:
        dr.text((x, 12), txt, fill=(255, 255, 255))
        c.paste(im, (x, 34))
        x += im.width + 20
    c.save(os.path.join(OUT, n + ".png"))
    print("wrote", os.path.join("compare", n + ".png"))
