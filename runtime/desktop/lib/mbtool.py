#!/usr/bin/env python3
# mbtool.py - small helpers for setup-desktop.sh / start-desktop.sh.
#   mbtool.py wallpaper SRC W H OUT.png      cover-scale + crop SRC to exactly WxH
#   mbtool.py recolor-titlebar DIR RRGGBB     near-white pixels of xfwm4 PNGs -> colour (alpha kept)
#   mbtool.py wait [--wm] [--cm] [--names a,b] [--timeout S]   wait for the desktop pieces on $DISPLAY
#   mbtool.py cm-owner                        print the _NET_WM_CM_S0 owner (0 = no compositor)
import os
import sys
import time


def wallpaper(src, w, h, out):
    sys.path.insert(0, os.path.dirname(os.path.realpath(__file__)))
    import mbdraw
    pb = mbdraw.cover_pixbuf(src, int(w), int(h))
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    pb.savev(out, 'png', [], [])


def recolor(d, hexcol):
    import gi
    gi.require_version('GdkPixbuf', '2.0')
    from gi.repository import GdkPixbuf
    r, g, b = (int(hexcol[i:i + 2], 16) for i in (0, 2, 4))
    n = 0
    for f in sorted(os.listdir(d)):
        # title bar pieces and the button backgrounds share the title colour
        if not f.endswith('.png') or not f.startswith(('title-', 'top-', 'close-', 'hide-', 'maximize-',
                                                          'menu-', 'shade-', 'stick-')):
            continue
        p = os.path.join(d, f)
        pb = GdkPixbuf.Pixbuf.new_from_file(p)
        if not pb.get_has_alpha():
            pb = pb.add_alpha(False, 0, 0, 0)
        W, H, rs, nc = pb.get_width(), pb.get_height(), pb.get_rowstride(), pb.get_n_channels()
        px = bytearray(pb.get_pixels())
        for y in range(H):
            for x in range(W):
                i = y * rs + x * nc
                if px[i] >= 0xF4 and px[i + 1] >= 0xF4 and px[i + 2] >= 0xF4:
                    px[i], px[i + 1], px[i + 2] = r, g, b
        out = GdkPixbuf.Pixbuf.new_from_data(bytes(px), GdkPixbuf.Colorspace.RGB, True, 8, W, H, rs)
        out.savev(p, 'png', [], [])
        n += 1
    print('recoloured %d xfwm4 images to #%s' % (n, hexcol))


def cm_owner(d):
    o = d.get_selection_owner(d.intern_atom('_NET_WM_CM_S%d' % d.get_default_screen()))
    return o if isinstance(o, int) else o.id      # python-xlib returns 0 (an int) for None


def wait(args):
    from Xlib import X, Xatom, display
    want_wm = '--wm' in args
    want_cm = '--cm' in args
    names = []
    if '--names' in args:
        names = [n for n in args[args.index('--names') + 1].split(',') if n]
    timeout = float(args[args.index('--timeout') + 1]) if '--timeout' in args else 10
    end = time.time() + timeout
    d = None
    while time.time() < end:
        try:
            d = d or display.Display()
        except Exception:
            time.sleep(0.05)
            continue
        root = d.screen().root
        ok_wm = ok_cm = True
        if want_wm:
            p = root.get_full_property(d.intern_atom('_NET_SUPPORTING_WM_CHECK'), Xatom.WINDOW)
            ok_wm = bool(p and p.value[0])
        if want_cm:
            ok_cm = cm_owner(d) != X.NONE
        missing = []
        if names:
            seen = set()

            def walk(w):
                for c in w.query_tree().children:
                    try:
                        n = c.get_wm_name()
                        if n:
                            seen.add(n if isinstance(n, str) else n.decode('latin-1'))
                    except Exception:
                        pass
                    try:
                        walk(c)
                    except Exception:
                        pass
            walk(root)
            missing = [n for n in names if n not in seen]
        if ok_wm and ok_cm and not missing:
            return 0
        time.sleep(0.05)
    print('mbtool wait: timeout (wm=%s cm=%s missing=%s)' % (want_wm and ok_wm, want_cm and ok_cm, missing),
          file=sys.stderr)
    return 1


def main():
    a = sys.argv[1:]
    if not a:
        print(__doc__ or open(__file__).read().split('\nimport')[0])
        return 2
    if a[0] == 'wallpaper':
        wallpaper(*a[1:5])
    elif a[0] == 'recolor-titlebar':
        recolor(a[1], a[2].lstrip('#'))
    elif a[0] == 'wait':
        return wait(a[1:])
    elif a[0] == 'cm-owner':
        from Xlib import display
        print(hex(cm_owner(display.Display())))
    else:
        return 2
    return 0


if __name__ == '__main__':
    sys.exit(main())
