# mbdraw.py - shared cairo drawing for the macbox desktop (menu bar, dock, Simulator).
#
# Everything here is drawn from scratch with cairo paths: dock icons, the menu-bar glyphs, the
# status-bar glyphs and the iPhone-style device frame. No Apple artwork, logos or SF fonts are used
# or imitated; the UI font is Inter (SIL OFL), falling back to whatever fontconfig picks.
import math
import os
import zlib

import cairo
import gi

gi.require_version('Pango', '1.0')
gi.require_version('PangoCairo', '1.0')
gi.require_version('GdkPixbuf', '2.0')
gi.require_version('Gdk', '3.0')
from gi.repository import Gdk, GdkPixbuf, Pango, PangoCairo  # noqa: E402

UI_FONT = os.environ.get('MACBOX_DESKTOP_FONT', 'Inter')


# ---------------------------------------------------------------- shapes
def rrect(cr, x, y, w, h, r):
    r = max(0.0, min(r, w / 2.0, h / 2.0))
    cr.new_sub_path()
    cr.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    cr.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    cr.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    cr.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
    cr.close_path()


def squircle(cr, x, y, s, k=0.225):
    """Continuous-curvature-ish app-icon shape (superellipse approximated with Beziers)."""
    r = s * k * 1.6
    c = r * 0.45  # control distance: flatter than a circle arc
    cr.new_sub_path()
    cr.move_to(x + r, y)
    cr.line_to(x + s - r, y)
    cr.curve_to(x + s - c, y, x + s, y + c, x + s, y + r)
    cr.line_to(x + s, y + s - r)
    cr.curve_to(x + s, y + s - c, x + s - c, y + s, x + s - r, y + s)
    cr.line_to(x + r, y + s)
    cr.curve_to(x + c, y + s, x, y + s - c, x, y + s - r)
    cr.line_to(x, y + r)
    cr.curve_to(x, y + c, x + c, y, x + r, y)
    cr.close_path()


def soft_shadow(cr, x, y, w, h, r, spread=18, alpha=0.30, dy=6):
    """Cheap blurred drop shadow: stacked translucent rounded rects."""
    n = spread
    for i in range(n, 0, -1):
        a = alpha * (1.0 - i / float(n + 1)) ** 2 / n * 3.2
        cr.set_source_rgba(0, 0, 0, a)
        rrect(cr, x - i, y - i + dy, w + 2 * i, h + 2 * i, r + i)
        cr.fill()


def hex_rgb(h):
    h = h.lstrip('#')
    return tuple(int(h[i:i + 2], 16) / 255.0 for i in (0, 2, 4))


def vgrad(y0, y1, top, bottom):
    g = cairo.LinearGradient(0, y0, 0, y1)
    g.add_color_stop_rgb(0, *hex_rgb(top))
    g.add_color_stop_rgb(1, *hex_rgb(bottom))
    return g


# ---------------------------------------------------------------- text
def font(size_px, weight='Regular', family=None):
    d = Pango.FontDescription.from_string('%s %s' % (family or UI_FONT, weight))
    d.set_absolute_size(size_px * Pango.SCALE)
    return d


def text(cr, s, x, y, size_px, weight='Regular', rgba=(0, 0, 0, 1), align='left', family=None,
         baseline=False):
    """Draw text; (x, y) is the top-left (or the baseline when baseline=True). Returns width."""
    lay = PangoCairo.create_layout(cr)
    lay.set_font_description(font(size_px, weight, family))
    lay.set_text(s, -1)
    w, h = lay.get_pixel_size()
    if align == 'center':
        x -= w / 2.0
    elif align == 'right':
        x -= w
    if baseline:
        y -= lay.get_baseline() / Pango.SCALE
    cr.set_source_rgba(*rgba)
    cr.move_to(x, y)
    PangoCairo.show_layout(cr, lay)
    return w


def text_size(cr, s, size_px, weight='Regular', family=None):
    lay = PangoCairo.create_layout(cr)
    lay.set_font_description(font(size_px, weight, family))
    lay.set_text(s, -1)
    return lay.get_pixel_size()


# ---------------------------------------------------------------- wallpaper
def cover_pixbuf(path, W, H):
    """Scale + center-crop an image to exactly WxH (like CSS background-size: cover)."""
    pb = GdkPixbuf.Pixbuf.new_from_file(path)
    sw, sh = pb.get_width(), pb.get_height()
    s = max(W / float(sw), H / float(sh))
    nw, nh = int(math.ceil(sw * s)), int(math.ceil(sh * s))
    pb = pb.scale_simple(nw, nh, GdkPixbuf.InterpType.HYPER)
    return pb.new_subpixbuf((nw - W) // 2, (nh - H) // 2, W, H).copy()


def blurred(pb, factor=14):
    """Cheap frosted-glass blur: shrink then enlarge twice (no extra dependency)."""
    W, H = pb.get_width(), pb.get_height()
    small = pb.scale_simple(max(1, W // factor), max(1, H // factor), GdkPixbuf.InterpType.BILINEAR)
    mid = small.scale_simple(max(1, W // 3), max(1, H // 3), GdkPixbuf.InterpType.BILINEAR)
    return mid.scale_simple(W, H, GdkPixbuf.InterpType.BILINEAR)


def paint_pixbuf(cr, pb, x, y):
    Gdk.cairo_set_source_pixbuf(cr, pb, x, y)
    cr.paint()


# ---------------------------------------------------------------- glyphs (menu bar / status bar)
def glyph_logo(cr, x, y, s, rgba):
    """macbox mark: an isometric box outline (our own design)."""
    cr.save()
    cr.set_source_rgba(*rgba)
    cr.set_line_width(max(1.2, s * 0.1))
    cr.set_line_join(cairo.LINE_JOIN_ROUND)
    cx, t = x + s / 2.0, y + s * 0.06
    w, h = s * 0.44, s * 0.25
    top = [(cx, t), (cx + w, t + h), (cx, t + 2 * h), (cx - w, t + h)]
    cr.move_to(*top[0])
    for p in top[1:]:
        cr.line_to(*p)
    cr.close_path()
    cr.move_to(cx - w, t + h); cr.line_to(cx - w, y + s * 0.70); cr.line_to(cx, y + s * 0.95)
    cr.line_to(cx + w, y + s * 0.70); cr.line_to(cx + w, t + h)
    cr.move_to(cx, t + 2 * h); cr.line_to(cx, y + s * 0.95)
    cr.stroke()
    cr.restore()


def glyph_wifi(cr, cx, by, s, rgba):
    cr.save()
    cr.set_source_rgba(*rgba)
    cr.set_line_cap(cairo.LINE_CAP_ROUND)
    for i, r in enumerate((s * 0.92, s * 0.62, s * 0.32)):
        cr.set_line_width(s * 0.16)
        cr.arc(cx, by, r, math.radians(225), math.radians(315))
        cr.stroke()
    cr.arc(cx, by - s * 0.02, s * 0.1, 0, 2 * math.pi)
    cr.fill()
    cr.restore()


def glyph_battery(cr, x, y, w, h, level, rgba, fill_rgba=None):
    cr.save()
    cr.set_source_rgba(rgba[0], rgba[1], rgba[2], rgba[3] * 0.45)
    cr.set_line_width(1.1)
    rrect(cr, x + 0.5, y + 0.5, w - 3, h - 1, h * 0.28)
    cr.stroke()
    rrect(cr, x + w - 2, y + h * 0.33, 2, h * 0.34, 0.8)
    cr.fill()
    cr.set_source_rgba(*(fill_rgba or rgba))
    rrect(cr, x + 2, y + 2, (w - 7) * level, h - 4, h * 0.18)
    cr.fill()
    cr.restore()


def glyph_signal(cr, x, by, s, rgba):
    cr.save()
    cr.set_source_rgba(*rgba)
    bw = s * 0.2
    for i in range(4):
        hh = s * (0.35 + 0.22 * i)
        rrect(cr, x + i * (bw + s * 0.08), by - hh, bw, hh, bw * 0.35)
        cr.fill()
    cr.restore()


def glyph_search(cr, cx, cy, s, rgba):
    cr.save()
    cr.set_source_rgba(*rgba)
    cr.set_line_width(s * 0.14)
    cr.set_line_cap(cairo.LINE_CAP_ROUND)
    cr.arc(cx - s * 0.08, cy - s * 0.08, s * 0.3, 0, 2 * math.pi)
    cr.stroke()
    cr.move_to(cx + s * 0.14, cy + s * 0.14); cr.line_to(cx + s * 0.4, cy + s * 0.4)
    cr.stroke()
    cr.restore()


def glyph_toggles(cr, cx, cy, s, rgba):
    """Two stacked switch pills (a generic 'controls' glyph)."""
    cr.save()
    cr.set_source_rgba(*rgba)
    cr.set_line_width(s * 0.1)
    for i, on in ((0, True), (1, False)):
        yy = cy - s * 0.22 + i * s * 0.44
        rrect(cr, cx - s * 0.45, yy - s * 0.16, s * 0.9, s * 0.32, s * 0.16)
        cr.stroke()
        kx = cx + (s * 0.27 if on else -s * 0.27)
        cr.arc(kx, yy, s * 0.1, 0, 2 * math.pi)
        cr.fill()
    cr.restore()


def glyph_home(cr, cx, cy, s, rgba):
    cr.save()
    cr.set_source_rgba(*rgba)
    cr.set_line_width(s * 0.11)
    cr.set_line_join(cairo.LINE_JOIN_ROUND)
    cr.move_to(cx - s * 0.42, cy - s * 0.02); cr.line_to(cx, cy - s * 0.42); cr.line_to(cx + s * 0.42, cy - s * 0.02)
    cr.stroke()
    rrect(cr, cx - s * 0.3, cy - s * 0.12, s * 0.6, s * 0.52, s * 0.06)
    cr.stroke()
    cr.restore()


def glyph_camera(cr, cx, cy, s, rgba):
    cr.save()
    cr.set_source_rgba(*rgba)
    cr.set_line_width(s * 0.1)
    rrect(cr, cx - s * 0.45, cy - s * 0.28, s * 0.9, s * 0.62, s * 0.1)
    cr.stroke()
    cr.arc(cx, cy + s * 0.03, s * 0.16, 0, 2 * math.pi)
    cr.stroke()
    rrect(cr, cx - s * 0.16, cy - s * 0.4, s * 0.32, s * 0.12, s * 0.04)
    cr.fill()
    cr.restore()


# ---------------------------------------------------------------- app icons (own designs)
def _base(cr, x, y, s, top, bottom):
    squircle(cr, x, y, s)
    cr.set_source(vgrad(y, y + s, top, bottom))
    cr.fill_preserve()
    hl = cairo.LinearGradient(0, y, 0, y + s * 0.5)
    hl.add_color_stop_rgba(0, 1, 1, 1, 0.18)
    hl.add_color_stop_rgba(1, 1, 1, 1, 0.0)
    cr.set_source(hl)
    cr.fill_preserve()
    cr.set_source_rgba(0, 0, 0, 0.12)
    cr.set_line_width(max(0.6, s / 96.0))
    cr.stroke()


def icon_files(cr, x, y, s):
    _base(cr, x, y, s, '#F4F6FA', '#DCE1EA')
    cr.save()
    fx, fy, fw, fh = x + s * 0.18, y + s * 0.28, s * 0.64, s * 0.46
    rrect(cr, fx, fy - s * 0.06, fw * 0.42, s * 0.12, s * 0.04)
    cr.set_source(vgrad(fy, fy + fh, '#6FB6FF', '#2F86F0'))
    cr.fill()
    rrect(cr, fx, fy, fw, fh, s * 0.05)
    cr.fill()
    rrect(cr, fx, fy + s * 0.07, fw, fh - s * 0.07, s * 0.05)
    cr.set_source(vgrad(fy, fy + fh, '#8BC6FF', '#4A9BF7'))
    cr.fill()
    cr.restore()


def icon_terminal(cr, x, y, s):
    _base(cr, x, y, s, '#3A3F4B', '#1E2128')
    cr.save()
    rrect(cr, x + s * 0.14, y + s * 0.16, s * 0.72, s * 0.11, s * 0.04)
    cr.set_source_rgba(1, 1, 1, 0.10)
    cr.fill()
    for i, c in enumerate(('#FF6B6B', '#FFD166', '#4ADE80')):
        cr.arc(x + s * (0.21 + 0.07 * i), y + s * 0.215, s * 0.022, 0, 2 * math.pi)
        cr.set_source_rgb(*hex_rgb(c))
        cr.fill()
    cr.set_source_rgb(*hex_rgb('#4ADE80'))
    cr.set_line_width(s * 0.055)
    cr.set_line_cap(cairo.LINE_CAP_ROUND)
    cr.set_line_join(cairo.LINE_JOIN_ROUND)
    cr.move_to(x + s * 0.24, y + s * 0.42); cr.line_to(x + s * 0.36, y + s * 0.52); cr.line_to(x + s * 0.24, y + s * 0.62)
    cr.stroke()
    cr.set_source_rgba(1, 1, 1, 0.85)
    cr.move_to(x + s * 0.44, y + s * 0.64); cr.line_to(x + s * 0.62, y + s * 0.64)
    cr.stroke()
    cr.restore()


def icon_notes(cr, x, y, s):
    _base(cr, x, y, s, '#FFE27A', '#FFB938')
    cr.save()
    rrect(cr, x + s * 0.22, y + s * 0.18, s * 0.56, s * 0.66, s * 0.05)
    cr.set_source_rgba(1, 1, 1, 0.95)
    cr.fill()
    cr.set_source_rgba(0.55, 0.45, 0.2, 0.55)
    cr.set_line_width(s * 0.025)
    for i in range(5):
        yy = y + s * (0.32 + 0.1 * i)
        cr.move_to(x + s * 0.29, yy); cr.line_to(x + s * (0.71 if i < 4 else 0.55), yy)
        cr.stroke()
    cr.restore()


def icon_simulator(cr, x, y, s):
    _base(cr, x, y, s, '#5B9BFF', '#2A5BD7')
    cr.save()
    pw, ph = s * 0.36, s * 0.64
    px, py = x + (s - pw) / 2, y + (s - ph) / 2
    rrect(cr, px, py, pw, ph, s * 0.07)
    cr.set_source_rgba(1, 1, 1, 0.95)
    cr.fill()
    rrect(cr, px + s * 0.025, py + s * 0.025, pw - s * 0.05, ph - s * 0.05, s * 0.05)
    cr.set_source(vgrad(py, py + ph, '#1B2A4A', '#0E1830'))
    cr.fill()
    rrect(cr, px + pw / 2 - s * 0.05, py + s * 0.045, s * 0.1, s * 0.03, s * 0.015)
    cr.set_source_rgba(0, 0, 0, 1)
    cr.fill()
    # a 2x3 grid of tiny "apps" on the tiny screen
    cols = ('#FF8A65', '#4FC3F7', '#81C784', '#FFD54F', '#BA68C8', '#F06292')
    for i in range(6):
        gx = px + s * 0.055 + (i % 2) * s * 0.13
        gy = py + s * 0.13 + (i // 2) * s * 0.13
        rrect(cr, gx, gy, s * 0.09, s * 0.09, s * 0.025)
        cr.set_source_rgb(*hex_rgb(cols[i]))
        cr.fill()
    cr.restore()


def icon_settings(cr, x, y, s):
    _base(cr, x, y, s, '#A7ADB7', '#6B717C')
    cr.save()
    cx, cy = x + s / 2, y + s / 2
    cr.set_source_rgba(1, 1, 1, 0.95)
    teeth = 10
    ro, ri = s * 0.3, s * 0.24
    for i in range(teeth * 2):
        a0 = i * math.pi / teeth
        r = ro if i % 2 == 0 else ri
        cr.arc(cx, cy, r, a0, a0 + math.pi / teeth)
    cr.close_path()
    cr.fill()
    cr.arc(cx, cy, s * 0.1, 0, 2 * math.pi)
    cr.set_source(vgrad(y, y + s, '#A7ADB7', '#6B717C'))
    cr.fill()
    cr.restore()


def icon_trash(cr, x, y, s):
    cr.save()
    bx, bw = x + s * 0.2, s * 0.6
    top, bot = y + s * 0.2, y + s * 0.9
    cr.move_to(bx, top); cr.line_to(bx + bw, top)
    cr.line_to(bx + bw - s * 0.05, bot); cr.line_to(bx + s * 0.05, bot); cr.close_path()
    g = cairo.LinearGradient(bx, 0, bx + bw, 0)
    g.add_color_stop_rgba(0, 0.86, 0.88, 0.92, 0.95)
    g.add_color_stop_rgba(0.5, 0.98, 0.98, 1.0, 0.95)
    g.add_color_stop_rgba(1, 0.80, 0.82, 0.87, 0.95)
    cr.set_source(g)
    cr.fill_preserve()
    cr.set_source_rgba(0.35, 0.38, 0.45, 0.6)
    cr.set_line_width(max(0.8, s * 0.015))
    cr.stroke()
    for i in range(1, 5):
        xx = bx + bw * i / 5.0
        cr.move_to(xx, top + s * 0.06); cr.line_to(xx + (i - 2.5) * s * -0.006, bot - s * 0.04)
    cr.set_source_rgba(0.45, 0.48, 0.55, 0.35)
    cr.stroke()
    rrect(cr, bx - s * 0.03, top - s * 0.05, bw + s * 0.06, s * 0.06, s * 0.03)
    cr.set_source(vgrad(top - s * 0.05, top, '#EEF0F4', '#C9CDD6'))
    cr.fill()
    cr.restore()


def _hue_pair(name):
    h = zlib.crc32(name.encode()) % 360
    import colorsys
    a = colorsys.hls_to_rgb(h / 360.0, 0.62, 0.75)
    b = colorsys.hls_to_rgb(((h + 25) % 360) / 360.0, 0.45, 0.80)
    return a, b


def icon_letter(cr, x, y, s, name):
    """Placeholder app icon: hashed-hue gradient + the name's first letter."""
    a, b = _hue_pair(name or '?')
    squircle(cr, x, y, s)
    g = cairo.LinearGradient(0, y, 0, y + s)
    g.add_color_stop_rgb(0, *a)
    g.add_color_stop_rgb(1, *b)
    cr.set_source(g)
    cr.fill()
    letter = (name or '?').strip()[:1].upper() or '?'
    tw, th = text_size(cr, letter, s * 0.5, 'Bold')
    text(cr, letter, x + s / 2, y + (s - th) / 2, s * 0.5, 'Bold', (1, 1, 1, 1), 'center')


def icon_pixbuf(cr, x, y, s, pb):
    """An app's own icon image, clipped to the icon shape."""
    cr.save()
    squircle(cr, x, y, s)
    cr.clip()
    sc = s / float(max(pb.get_width(), pb.get_height()))
    cr.translate(x, y)
    cr.scale(sc, sc)
    Gdk.cairo_set_source_pixbuf(cr, pb, 0, 0)
    cr.get_source().set_filter(cairo.FILTER_BEST)
    cr.paint()
    cr.restore()


ICONS = {
    'files': icon_files, 'terminal': icon_terminal, 'notes': icon_notes,
    'simulator': icon_simulator, 'settings': icon_settings, 'trash': icon_trash,
}
