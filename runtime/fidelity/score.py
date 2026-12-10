#!/usr/bin/env python3
"""score.py - objective visual fidelity of macbox (Darling) renders against real-macOS renders.

    score.py REF_DIR TEST_DIR [--out OUT_DIR] [--json FILE] [--label NAME] [--anchors]

REF_DIR and TEST_DIR hold <app>-<appearance>.png plus the .json sidecar written by
harness/fidelity_capture.m (window frame size, content rect, control frames; top-left points).
Every <app>-<appearance> present in both is scored. Requires numpy and Pillow only.

Method (see README.md for the rationale):

1. Alignment by content rect. The window is split into the chrome strip above the content
   view (title bar on macOS; the in-window menu strip on stock Darling) and the content view.
   Content is compared at identical points (top-left of the content rect, same size: both
   sides use the same source and frames). The test chrome strip is resized to the reference
   strip size for the appearance comparisons; its height mismatch is scored separately as
   geometry. The aligned test image (reference-sized) is what the heatmaps show.

2. Metrics
   - SSIM (grayscale, 7x7 box window, standard constants), averaged over full and half
     resolution - structure/texture.
   - Every SSIM and colour average is taken over "ink" pixels only (pixels that differ from the
     window background in either image, dilated by 1 px), so flat background cannot inflate
     the score.
   - Ink IoU per widget: inside each control's frame (+6 pt margin) the "ink" is every pixel
     whose CIE76 colour distance from the window background is > 10. The IoU of the ink
     bounding boxes (reference vs test) measures drawn geometry - bezel size, text extent,
     knob position. Declared frames would be identical by construction, so they are not used
     for geometry.
   - Colour: mean CIE76 dE between aligned pixels, mapped to a similarity
     max(0, 1 - dE/40); and the window background colour dE.

3. Scores (all 0..100)
   (SSIM, IoU and colour are fractions 0..1; scores are x100.)
   widget  = mean over controls of 0.4*SSIM + 0.35*inkIoU + 0.25*colour
   chrome  = 0.4*SSIM + 0.3*height ratio + 0.3*colour            (title bar strip)
   window  = SSIM of the whole aligned window
   bg      = max(0, 1 - dE(background)/40)
   app     = 0.45*widget + 0.25*chrome + 0.15*window + 0.15*bg
   overall = mean of app scores.

Anchors (--anchors): reference vs itself scores 100; a window that is only the reference's
background colour (no chrome, no controls) gives the floor printed as "blank".
"""
import argparse
import json
import os
import sys

import numpy as np
from PIL import Image, ImageDraw

MARGIN = 6
INK_DE = 10.0
DE_SCALE = 40.0


# ---------------------------------------------------------------- colour + SSIM primitives
def srgb_to_lab(rgb):
    c = rgb.astype(np.float64) / 255.0
    c = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    m = np.array([[0.4124564, 0.3575761, 0.1804375],
                  [0.2126729, 0.7151522, 0.0721750],
                  [0.0193339, 0.1191920, 0.9503041]])
    xyz = c @ m.T / np.array([0.95047, 1.0, 1.08883])
    f = np.where(xyz > 0.008856, np.cbrt(xyz), 7.787 * xyz + 16.0 / 116.0)
    L = 116.0 * f[..., 1] - 16.0
    a = 500.0 * (f[..., 0] - f[..., 1])
    b = 200.0 * (f[..., 1] - f[..., 2])
    return np.stack([L, a, b], axis=-1)


def delta_e(lab1, lab2):
    return np.sqrt(((lab1 - lab2) ** 2).sum(axis=-1))


def box_filter(x, k=7):
    p = k // 2
    xp = np.pad(x, p, mode="edge")
    c = xp.cumsum(0).cumsum(1)
    c = np.pad(c, ((1, 0), (1, 0)))
    h, w = x.shape
    s = c[k:k + h, k:k + w] - c[0:h, k:k + w] - c[k:k + h, 0:w] + c[0:h, 0:w]
    return s / (k * k)


def ssim_map(a, b):
    """a, b: float64 grayscale 0..255 of equal shape."""
    if min(a.shape) < 7:
        return np.ones_like(a)
    C1, C2 = (0.01 * 255) ** 2, (0.03 * 255) ** 2
    mu_a, mu_b = box_filter(a), box_filter(b)
    saa = box_filter(a * a) - mu_a ** 2
    sbb = box_filter(b * b) - mu_b ** 2
    sab = box_filter(a * b) - mu_a * mu_b
    return ((2 * mu_a * mu_b + C1) * (2 * sab + C2)) / ((mu_a ** 2 + mu_b ** 2 + C1) * (saa + sbb + C2))


def ssim_map2(a, b):
    """Mean of the SSIM maps at full and half resolution (the half-resolution term tolerates
    sub-pixel glyph/antialiasing differences, the way MS-SSIM's coarser scales do)."""
    m1 = ssim_map(a, b)
    h, w = (a.shape[0] // 2) * 2, (a.shape[1] // 2) * 2
    if h < 14 or w < 14:
        return m1
    da = a[:h, :w].reshape(h // 2, 2, w // 2, 2).mean(axis=(1, 3))
    db = b[:h, :w].reshape(h // 2, 2, w // 2, 2).mean(axis=(1, 3))
    m2 = np.repeat(np.repeat(ssim_map(da, db), 2, 0), 2, 1)
    out = m1.copy()
    out[:h, :w] = 0.5 * (m1[:h, :w] + m2)
    return out


def gray(rgb):
    return rgb.astype(np.float64) @ np.array([0.299, 0.587, 0.114])


# ---------------------------------------------------------------- loading + alignment
def load(dirpath, name):
    img = Image.open(os.path.join(dirpath, name + ".png")).convert("RGB")
    with open(os.path.join(dirpath, name + ".json")) as f:
        meta = json.load(f)
    return np.array(img), meta


def background_color(rgb, meta):
    """Mode of the content view's border pixels (the window background)."""
    c = meta["content"]
    x0, y0 = int(c["x"]), int(c["y"])
    x1, y1 = x0 + int(c["w"]) - 1, y0 + int(c["h"]) - 1
    y1 = min(y1, rgb.shape[0] - 1)
    x1 = min(x1, rgb.shape[1] - 1)
    border = np.concatenate([rgb[y1, x0:x1], rgb[y0 + 2:y1, x1], rgb[y0 + 2:y1, x0], rgb[y1 - 1, x0:x1]])
    vals, counts = np.unique(border.reshape(-1, 3), axis=0, return_counts=True)
    return vals[counts.argmax()]


def align(ref, rmeta, test, tmeta):
    """Return the test image re-laid-out on the reference canvas (chrome resized, content placed)."""
    H, W = ref.shape[:2]
    rc, tc = rmeta["content"], tmeta["content"]
    out = np.zeros_like(ref)
    out[:] = background_color(test, tmeta)
    # chrome strip
    rch, tch = int(round(rc["y"])), int(round(tc["y"]))
    if rch > 0:
        if tch > 0:
            strip = Image.fromarray(test[:tch, :]).resize((W, rch), Image.BILINEAR)
            out[:rch] = np.array(strip)[:, :W]
    # content
    cw = min(int(rc["w"]), int(tc["w"]), W, test.shape[1])
    chh = min(int(rc["h"]), int(tc["h"]), H - rch, test.shape[0] - tch)
    out[rch:rch + chh, :cw] = test[tch:tch + chh, :cw]
    return out


def dilate(m, r=1):
    o = m.copy()
    for dy in range(-r, r + 1):
        for dx in range(-r, r + 1):
            o |= np.roll(np.roll(m, dy, 0), dx, 1)
    return o


def bbox(m):
    ys, xs = np.nonzero(m)
    if len(xs) == 0:
        return None
    return xs.min(), ys.min(), xs.max() + 1, ys.max() + 1


def iou(a, b):
    if a is None and b is None:
        return 1.0
    if a is None or b is None:
        return 0.0
    ix = max(0, min(a[2], b[2]) - max(a[0], b[0]))
    iy = max(0, min(a[3], b[3]) - max(a[1], b[1]))
    inter = ix * iy
    ua = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - inter
    return inter / ua if ua > 0 else 0.0


def color_sim(de):
    return max(0.0, 1.0 - float(de) / DE_SCALE)


# ---------------------------------------------------------------- scoring
def score_pair(ref, rmeta, test, tmeta):
    H, W = ref.shape[:2]
    al = align(ref, rmeta, test, tmeta)
    rlab, alab = srgb_to_lab(ref), srgb_to_lab(al)
    smap = ssim_map2(gray(ref), gray(al))
    demap = delta_e(rlab, alab)

    rbg, tbg = background_color(ref, rmeta), background_color(test, tmeta)
    rbg_lab = srgb_to_lab(rbg[None, None, :])[0, 0]
    tbg_lab = srgb_to_lab(tbg[None, None, :])[0, 0]
    bg_de = float(delta_e(rbg_lab, tbg_lab))

    # ink masks: pixels that differ from each image's own window background
    rink = delta_e(rlab, rbg_lab[None, None, :]) > INK_DE
    tink = delta_e(alab, tbg_lab[None, None, :]) > INK_DE
    union = dilate(rink | tink)

    def masked(m, region):
        sel = union[region]
        return float(m[region][sel].mean()) if sel.any() else float(m[region].mean())

    # chrome (title bar strip)
    rch, tch = int(round(rmeta["content"]["y"])), int(round(tmeta["content"]["y"]))
    if rch > 0:
        reg = np.s_[:rch, :]
        ch_ssim = masked(smap, reg)
        ch_col = color_sim(masked(demap, reg))
        ch_geo = min(rch, tch) / max(rch, tch) if tch > 0 else 0.0
        chrome = 0.4 * ch_ssim + 0.3 * ch_geo + 0.3 * ch_col
    else:
        ch_ssim = ch_col = ch_geo = chrome = 1.0

    # widgets
    widgets = []
    ritems, titems = rmeta.get("items", []), tmeta.get("items", [])
    for i, it in enumerate(ritems):
        x0 = max(0, int(it["x"]) - MARGIN)
        y0 = max(rch, int(it["y"]) - MARGIN)
        x1 = min(W, int(it["x"] + it["w"]) + MARGIN)
        y1 = min(H, int(it["y"] + it["h"]) + MARGIN)
        if x1 - x0 < 4 or y1 - y0 < 4:
            continue
        reg = np.s_[y0:y1, x0:x1]
        ss = max(0.0, masked(smap, reg))
        rb = bbox(rink[reg])
        tb = bbox(tink[reg])
        geo = iou(rb, tb)
        col = color_sim(masked(demap, reg))
        widgets.append({
            "class": it["class"], "text": it.get("text", ""),
            "matched": i < len(titems) and titems[i]["class"] == it["class"],
            "ssim": round(ss, 4), "ink_iou": round(geo, 4), "color": round(col, 4),
            "score": round(100 * (0.4 * ss + 0.35 * geo + 0.25 * col), 2),
            "rect": [x0, y0, x1, y1],
        })
    widget = float(np.mean([w["score"] for w in widgets])) / 100 if widgets else 1.0
    window = max(0.0, masked(smap, np.s_[:, :]))
    bg = color_sim(bg_de)
    app = 0.45 * widget + 0.25 * chrome + 0.15 * window + 0.15 * bg
    res = {
        "score": round(100 * app, 2),
        "widget": round(100 * widget, 2),
        "chrome": round(100 * chrome, 2),
        "chrome_detail": {"ssim": round(ch_ssim, 4), "height_ratio": round(ch_geo, 4), "color": round(ch_col, 4),
                          "ref_h": rch, "test_h": tch},
        "window_ssim": round(100 * window, 2),
        "background": round(100 * bg, 2),
        "background_dE": round(bg_de, 2),
        "frame": {"ref": [W, H], "test": [test.shape[1], test.shape[0]]},
        "widgets": widgets,
    }
    return res, al, smap, demap


def heatmap(ref, al, smap, demap, widgets, path):
    """reference | aligned test | diff heatmap (red = low SSIM, overlaid with dE), widget boxes."""
    H, W = ref.shape[:2]
    d = np.clip(np.maximum(1 - smap, demap / DE_SCALE), 0, 1)
    hm = np.zeros((H, W, 3), dtype=np.uint8)
    hm[..., 0] = (255 * d).astype(np.uint8)
    hm[..., 1] = (255 * (1 - d) * 0.25 + 40 * (1 - d)).astype(np.uint8)
    hm[..., 2] = (90 * (1 - d)).astype(np.uint8)
    base = (gray(ref) * 0.25).astype(np.uint8)
    hm = np.clip(hm.astype(np.int32) + base[..., None], 0, 255).astype(np.uint8)
    canvas = Image.new("RGB", (W * 3 + 20, H + 18), (40, 40, 40))
    canvas.paste(Image.fromarray(ref), (0, 18))
    canvas.paste(Image.fromarray(al), (W + 10, 18))
    hmi = Image.fromarray(hm)
    dr = ImageDraw.Draw(hmi)
    for w in widgets:
        dr.rectangle(w["rect"], outline=(255, 255, 255))
    canvas.paste(hmi, (2 * W + 20, 18))
    dc = ImageDraw.Draw(canvas)
    for i, t in enumerate(["reference (macOS)", "test (aligned)", "diff: 1-SSIM / dE"]):
        dc.text((i * (W + 10) + 4, 3), t, fill=(230, 230, 230))
    canvas.save(path)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("ref")
    ap.add_argument("test")
    ap.add_argument("--out", help="directory for diff heatmaps")
    ap.add_argument("--json", help="write full results here")
    ap.add_argument("--label", default="test")
    ap.add_argument("--anchors", action="store_true", help="also score ref-vs-ref and blank-window anchors")
    ap.add_argument("--apps", help="comma-separated app names to score (default: all in both dirs)")
    ap.add_argument("--exclude", help="comma-separated app names to leave out")
    a = ap.parse_args()

    names = sorted(f[:-5] for f in os.listdir(a.ref) if f.endswith(".json")
                   and os.path.exists(os.path.join(a.test, f)) and os.path.exists(os.path.join(a.test, f[:-5] + ".png")))
    if a.apps:
        keep = set(a.apps.split(","))
        names = [n for n in names if n.rsplit("-", 1)[0] in keep]
    if a.exclude:
        drop = set(a.exclude.split(","))
        names = [n for n in names if n.rsplit("-", 1)[0] not in drop]
    if not names:
        sys.exit("no common <app>-<appearance> captures")
    if a.out:
        os.makedirs(a.out, exist_ok=True)
    results = {}
    print(f"{'app':24} {'score':>7} {'widget':>7} {'chrome':>7} {'w-ssim':>7} {'bg':>7}" + ("   self  blank" if a.anchors else ""))
    for n in names:
        ref, rmeta = load(a.ref, n)
        test, tmeta = load(a.test, n)
        res, al, smap, demap = score_pair(ref, rmeta, test, tmeta)
        line = f"{n:24} {res['score']:7.2f} {res['widget']:7.2f} {res['chrome']:7.2f} {res['window_ssim']:7.2f} {res['background']:7.2f}"
        if a.anchors:
            self_s = score_pair(ref, rmeta, ref, rmeta)[0]["score"]
            blank = np.zeros_like(ref)
            blank[:] = background_color(ref, rmeta)
            bmeta = dict(rmeta)
            blank_s = score_pair(ref, rmeta, blank, bmeta)[0]["score"]
            res["anchor_self"], res["anchor_blank"] = self_s, blank_s
            line += f" {self_s:6.1f} {blank_s:6.1f}"
        print(line)
        results[n] = res
        if a.out:
            heatmap(ref, al, smap, demap, res["widgets"], os.path.join(a.out, f"{n}-{a.label}-diff.png"))
    overall = float(np.mean([r["score"] for r in results.values()]))
    by_ap = {}
    for n, r in results.items():
        by_ap.setdefault(n.rsplit("-", 1)[1], []).append(r["score"])
    print(f"{'OVERALL':24} {overall:7.2f}   " + "  ".join(f"{k}={np.mean(v):.2f}" for k, v in sorted(by_ap.items())))
    if a.json:
        with open(a.json, "w") as f:
            json.dump({"label": a.label, "overall": round(overall, 2),
                       "by_appearance": {k: round(float(np.mean(v)), 2) for k, v in by_ap.items()},
                       "apps": results}, f, indent=1)


if __name__ == "__main__":
    main()
