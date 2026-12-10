#!/usr/bin/env python3
# macbox-shell.py - macOS-style menu bar + dock for the macbox desktop (one GTK process, two windows).
#
#   macbox-shell.py [--wallpaper FILE]      (DISPLAY must be set; started by start-desktop.sh)
#
# Menu bar (top, 24 px): our own box mark (NOT an Apple logo), the focused application's name in
# bold, generic menus (File Edit View Window Help; the Simulator gets its own set), and on the right
# battery / Wi-Fi / search / controls glyphs and the clock. The bar's "vibrancy" is a pre-blurred
# copy of the wallpaper with a white tint, so it needs no compositor blur.
# Dock (bottom centre): pinned items + running applications with indicator dots + trash. Icons are
# drawn by mbdraw.py (own designs); a running Darling app shows its bundle's own icon if GdkPixbuf
# can read it, else a lettered placeholder. Clicking a running app's icon activates its window.
# Config (optional): ~/.config/macbox-desktop/dock.json  [{"name","icon","match","cmd"}, ...]
import json
import os
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.realpath(__file__))
sys.path.insert(0, os.path.join(HERE, '..', 'lib'))

import cairo  # noqa: E402
import gi  # noqa: E402

gi.require_version('Gtk', '3.0')
gi.require_version('Gdk', '3.0')
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk  # noqa: E402

import mbdraw as D  # noqa: E402
from mbx import OWN_CLASSES, XHelper, find_bundle_for, read_info_plist  # noqa: E402
from Xlib import X  # noqa: E402

BAR_H = 24
ICON = 50
PAD = 7          # shelf padding around icons
GAP = 8          # between icons
SHELF_R = 18
DOCK_BOTTOM = 5  # gap between shelf and screen bottom
LABEL_H = 34     # room above the shelf for the hover label
SIM = os.path.join(HERE, '..', 'simulator', 'simulator.py')

DEFAULT_DOCK = [
    {'name': 'Files', 'icon': 'files'},
    {'name': 'Terminal', 'icon': 'terminal', 'match': '(?i)term', 'cmd': 'x-terminal-emulator'},
    {'name': 'Notes', 'icon': 'notes', 'match': '(?i)notes'},
    {'name': 'Simulator', 'icon': 'simulator', 'match': '^macbox-simulator$', 'cmd': SIM},
    {'name': 'Settings', 'icon': 'settings'},
]
APP_MENUS = ['File', 'Edit', 'View', 'Window', 'Help']
SIM_MENUS = ['File', 'Edit', 'Device', 'I/O', 'Features', 'Debug', 'Window', 'Help']


def log(*a):
    print('macbox-shell:', *a, file=sys.stderr, flush=True)


class Shell:
    def __init__(self, wallpaper):
        import re
        self.re = re
        self.x = XHelper()
        scr = Gdk.Screen.get_default()
        self.W, self.H = scr.get_width(), scr.get_height()
        self.wall = self.wall_sharp = None
        if wallpaper and os.path.exists(wallpaper):
            try:
                self.wall_sharp = D.cover_pixbuf(wallpaper, self.W, self.H)
                self.wall = D.blurred(self.wall_sharp)
            except Exception as e:  # never fail the shell over the wallpaper
                log('wallpaper:', e)
        self.active_app = 'macbox'
        self.active_wid = None
        self.last_real_wid = None
        self.icon_cache = {}
        self.dock_items = []
        self.hover = -1
        self.pressed = -1
        self.load_dock_config()
        self.build_bar()
        self.build_dock()
        self.x.root.change_attributes(event_mask=X.PropertyChangeMask)
        self.x.d.flush()
        GLib.io_add_watch(self.x.d.fileno(), GLib.PRIORITY_DEFAULT, GLib.IO_IN, self.on_x)
        GLib.timeout_add(1000, self.tick)
        self.refresh()

    # ------------------------------------------------------------------ config
    def load_dock_config(self):
        p = os.path.expanduser('~/.config/macbox-desktop/dock.json')
        self.pinned = DEFAULT_DOCK
        if os.path.exists(p):
            try:
                with open(p) as f:
                    self.pinned = json.load(f)
            except Exception as e:
                log('dock.json:', e)

    # ------------------------------------------------------------------ menu bar
    def build_bar(self):
        w = self.bar = Gtk.Window(title='macbox-menubar')
        w.set_wmclass('macbox-shell', 'macbox-shell')
        w.set_type_hint(Gdk.WindowTypeHint.DOCK)
        w.set_decorated(False)
        w.set_accept_focus(False)
        w.set_skip_taskbar_hint(True)
        w.set_skip_pager_hint(True)
        w.stick()
        w.set_keep_above(True)
        w.set_default_size(self.W, BAR_H)
        w.move(0, 0)
        da = Gtk.DrawingArea()
        da.set_size_request(self.W, BAR_H)
        da.connect('draw', self.draw_bar)
        da.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
        da.connect('button-press-event', self.bar_click)
        w.add(da)
        self.bar_da = da
        self.bar_hits = []
        w.show_all()
        xid = w.get_window().get_xid()
        self.x.set_strut(xid, top=BAR_H, top_x=(0, self.W - 1))

    def menus(self):
        return SIM_MENUS if self.active_app == 'Simulator' else APP_MENUS

    def draw_bar(self, da, cr):
        if self.wall is not None:
            D.paint_pixbuf(cr, self.wall, 0, 0)
            cr.set_source_rgba(1, 1, 1, 0.42)
        else:
            cr.set_source_rgba(0.93, 0.93, 0.95, 1)
        cr.rectangle(0, 0, self.W, BAR_H)
        cr.fill()
        ink = (0, 0, 0, 0.88)
        self.bar_hits = []
        x = 16
        D.glyph_logo(cr, x, 4.5, 15, ink)
        self.bar_hits.append(('logo', x - 6, x + 21))
        x += 15 + 18
        w = D.text(cr, self.active_app, x, 4, 13.5, 'Bold', ink)
        self.bar_hits.append(('app', x - 9, x + w + 9))
        x += w + 20
        for m in self.menus():
            w = D.text(cr, m, x, 4, 13.5, 'Regular', ink)
            self.bar_hits.append(('menu:' + m, x - 9, x + w + 9))
            x += w + 20
        # right side, right to left
        rx = self.W - 14
        clock = time.strftime('%a %b %-d  %-I:%M %p')
        w = D.text(cr, clock, rx, 4, 13.5, 'Medium', ink, 'right')
        rx -= w + 18
        D.glyph_toggles(cr, rx - 8, 12, 15, ink)
        rx -= 16 + 16
        D.glyph_search(cr, rx - 7, 12, 15, ink)
        rx -= 15 + 18
        D.glyph_wifi(cr, rx - 8, 18.5, 11, ink)
        rx -= 17 + 18
        D.glyph_battery(cr, rx - 25, 7, 25, 11.5, 1.0, ink)

    def bar_click(self, da, ev):
        for name, x0, x1 in self.bar_hits:
            if x0 <= ev.x <= x1:
                self.open_menu(name, x0, ev)
                return True
        return False

    def open_menu(self, name, x0, ev):
        m = Gtk.Menu()
        target = self.last_real_wid
        app = self.active_app

        def item(label, cb=None, sep=False):
            if sep:
                m.append(Gtk.SeparatorMenuItem())
                return
            it = Gtk.MenuItem(label=label)
            if cb:
                it.connect('activate', lambda *_: cb())
            else:
                it.set_sensitive(False)
            m.append(it)

        if name == 'logo':
            item('About This Desktop (macbox)')
            item('', sep=True)
            item('Simulator', lambda: self.launch(SIM))
        elif name == 'app':
            item('About %s' % app)
            item('', sep=True)
            item('Hide %s' % app, (lambda: self.x.minimize(target)) if target else None)
            item('Quit %s' % app, (lambda: self.x.close(target)) if target else None)
        elif name == 'menu:Window':
            item('Minimize', (lambda: self.x.minimize(target)) if target else None)
            item('Zoom', (lambda: self.x.toggle_max(target)) if target else None)
            item('', sep=True)
            for wid in self.app_windows():
                t = self.x.title(wid) or self.x.app_name(wid)
                item(t, (lambda w=wid: self.x.activate(w)))
        elif name == 'menu:Device' and app == 'Simulator':
            item('Home', lambda: self.sim_ctl('home'))
            item('Screenshot', lambda: self.sim_ctl('screenshot'))
        else:
            item('(no items)')
        m.show_all()
        rect = Gdk.Rectangle()
        rect.x, rect.y, rect.width, rect.height = int(x0), 0, 1, BAR_H
        m.popup_at_rect(self.bar.get_window(), rect, Gdk.Gravity.SOUTH_WEST, Gdk.Gravity.NORTH_WEST, ev)

    def sim_ctl(self, cmd):
        subprocess.Popen([sys.executable, SIM, '--ctl', cmd], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    # ------------------------------------------------------------------ dock
    def build_dock(self):
        w = self.dock = Gtk.Window(title='macbox-dock')
        w.set_wmclass('macbox-shell', 'macbox-shell')
        w.set_type_hint(Gdk.WindowTypeHint.DOCK)
        w.set_decorated(False)
        w.set_accept_focus(False)
        w.set_skip_taskbar_hint(True)
        w.set_skip_pager_hint(True)
        w.stick()
        w.set_keep_above(True)
        vis = w.get_screen().get_rgba_visual()
        if vis is not None:
            w.set_visual(vis)
        w.set_app_paintable(True)
        da = Gtk.DrawingArea()
        da.connect('draw', self.draw_dock)
        da.add_events(Gdk.EventMask.BUTTON_PRESS_MASK | Gdk.EventMask.BUTTON_RELEASE_MASK |
                      Gdk.EventMask.POINTER_MOTION_MASK | Gdk.EventMask.LEAVE_NOTIFY_MASK)
        da.connect('button-press-event', self.dock_press)
        da.connect('button-release-event', self.dock_release)
        da.connect('motion-notify-event', self.dock_motion)
        da.connect('leave-notify-event', lambda *_: self.set_hover(-1))
        w.add(da)
        self.dock_da = da
        self.dock_w = 0
        w.show_all()

    def shelf_geom(self):
        n = len(self.dock_items)
        seps = sum(1 for it in self.dock_items if it.get('sep_before'))
        sw = PAD * 2 + n * ICON + (n - 1) * GAP + seps * (GAP + 1)
        sh = ICON + PAD * 2 + 4
        return sw, sh

    def layout_dock(self):
        sw, sh = self.shelf_geom()
        ww, wh = sw + 24, sh + LABEL_H + DOCK_BOTTOM
        if (ww, wh) != (self.dock_w, getattr(self, 'dock_h', 0)):
            self.dock_w, self.dock_h = ww, wh
            self.dock.set_size_request(ww, wh)
            self.dock.resize(ww, wh)
            dx, dy = (self.W - ww) // 2, self.H - wh
            self.dock.move(dx, dy)
            self.dock_origin = (dx, dy)
            gw = self.dock.get_window()
            if gw is not None:
                r = cairo.RectangleInt(12, LABEL_H, sw, sh)
                gw.input_shape_combine_region(cairo.Region(r), 0, 0)
                self.x.set_strut(gw.get_xid(), bottom=sh + DOCK_BOTTOM,
                                 bottom_x=(dx + 12, dx + 12 + sw))
        self.dock_da.queue_draw()

    def item_x(self, i):
        x = 12 + PAD
        for j, it in enumerate(self.dock_items[:i + 1]):
            if it.get('sep_before'):
                x += GAP + 1
            if j < i:
                x += ICON + GAP
        return x

    def draw_dock(self, da, cr):
        cr.set_operator(cairo.OPERATOR_SOURCE)
        cr.set_source_rgba(0, 0, 0, 0)
        cr.paint()
        cr.set_operator(cairo.OPERATOR_OVER)
        if not self.dock.get_screen().is_composited() and self.wall_sharp is not None:
            # no compositor: "transparent" pixels would show black, so paint what is behind us
            ox, oy = getattr(self, 'dock_origin', (0, 0))
            D.paint_pixbuf(cr, self.wall_sharp, -ox, -oy)
        sw, sh = self.shelf_geom()
        sx, sy = 12, LABEL_H
        D.soft_shadow(cr, sx, sy, sw, sh, SHELF_R, spread=10, alpha=0.18, dy=3)
        cr.save()
        D.rrect(cr, sx, sy, sw, sh, SHELF_R)
        cr.clip()
        cr.set_operator(cairo.OPERATOR_SOURCE)
        if self.wall is not None:
            ox, oy = getattr(self, 'dock_origin', (0, 0))
            D.paint_pixbuf(cr, self.wall, -ox, -oy)   # the wallpaper exactly behind the shelf
            cr.set_operator(cairo.OPERATOR_OVER)
            cr.set_source_rgba(1, 1, 1, 0.30)
        else:
            cr.set_source_rgba(0.92, 0.92, 0.94, 0.85)
        cr.paint()
        cr.restore()
        cr.set_operator(cairo.OPERATOR_OVER)
        D.rrect(cr, sx + 0.5, sy + 0.5, sw - 1, sh - 1, SHELF_R)
        cr.set_source_rgba(1, 1, 1, 0.45)
        cr.set_line_width(1)
        cr.stroke()
        D.rrect(cr, sx - 0.5, sy - 0.5, sw + 1, sh + 1, SHELF_R + 0.5)
        cr.set_source_rgba(0, 0, 0, 0.12)
        cr.stroke()
        for i, it in enumerate(self.dock_items):
            x = self.item_x(i)
            y = sy + PAD
            if it.get('sep_before'):
                cr.set_source_rgba(0, 0, 0, 0.18)
                cr.rectangle(x - GAP / 2.0 - 1, sy + 10, 1, sh - 20)
                cr.fill()
            cr.save()
            self.draw_item_icon(cr, it, x, y)
            if i == self.pressed:
                D.squircle(cr, x, y, ICON)
                cr.set_source_rgba(0, 0, 0, 0.25)
                cr.fill()
            cr.restore()
            if it.get('running'):
                cr.arc(x + ICON / 2.0, sy + sh - 4.5, 2.2, 0, 6.2832)
                cr.set_source_rgba(0, 0, 0, 0.75)
                cr.fill()
        if 0 <= self.hover < len(self.dock_items):
            it = self.dock_items[self.hover]
            cx = self.item_x(self.hover) + ICON / 2.0
            tw, th = D.text_size(cr, it['name'], 13, 'Medium')
            bw, bh = tw + 22, 24
            bx = max(2, min(self.dock_w - bw - 2, cx - bw / 2.0))
            D.rrect(cr, bx, LABEL_H - bh - 6, bw, bh, 7)
            cr.set_source_rgba(0.96, 0.96, 0.97, 0.96)
            cr.fill_preserve()
            cr.set_source_rgba(0, 0, 0, 0.15)
            cr.set_line_width(1)
            cr.stroke()
            D.text(cr, it['name'], bx + bw / 2.0, LABEL_H - bh - 6 + (bh - th) / 2.0, 13, 'Medium',
                   (0, 0, 0, 0.85), 'center')

    def draw_item_icon(self, cr, it, x, y):
        icon = it.get('icon')
        if icon in D.ICONS:
            D.ICONS[icon](cr, x, y, ICON)
            return
        pb = it.get('pixbuf')
        if pb is not None:
            D.icon_pixbuf(cr, x, y, ICON, pb)
        else:
            D.icon_letter(cr, x, y, ICON, it['name'])

    def hit(self, ev):
        if ev.y < LABEL_H:
            return -1
        for i in range(len(self.dock_items)):
            x = self.item_x(i)
            if x - GAP / 2.0 <= ev.x <= x + ICON + GAP / 2.0:
                return i
        return -1

    def set_hover(self, i):
        if i != self.hover:
            self.hover = i
            self.dock_da.queue_draw()

    def dock_motion(self, da, ev):
        self.set_hover(self.hit(ev))

    def dock_press(self, da, ev):
        self.pressed = self.hit(ev)
        self.dock_da.queue_draw()
        return True

    def dock_release(self, da, ev):
        i, self.pressed = self.pressed, -1
        self.dock_da.queue_draw()
        if i < 0 or i != self.hit(ev):
            return True
        it = self.dock_items[i]
        if it.get('wids'):
            self.x.activate(it['wids'][0])
        elif it.get('cmd'):
            self.launch(it['cmd'])
        return True

    def launch(self, cmd):
        argv = [sys.executable, cmd] if cmd.endswith('.py') else cmd.split()
        try:
            subprocess.Popen(argv, start_new_session=True, stdin=subprocess.DEVNULL,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except OSError as e:
            log('launch failed:', cmd, e)

    # ------------------------------------------------------------------ state
    def app_windows(self):
        out = []
        for wid in self.x.clients():
            inst, cls = self.x.wm_class(wid)
            if cls in OWN_CLASSES and inst != 'macbox-simulator':
                continue
            t = self.x.window_type(wid)
            if any(a in t for a in ('_NET_WM_WINDOW_TYPE_DOCK', '_NET_WM_WINDOW_TYPE_DESKTOP')):
                continue
            out.append(wid)
        return out

    # ------------------------------------------------------------------ one title bar per window
    # macbox's AppKit theme (runtime/fidelity, MacboxTheme.backend) draws a macOS title bar with
    # traffic lights inside Darling windows, and xfwm4 adds its own frame on top: two title bars.
    # For a client without _NET_WM_PID (Darling's X11 backend sets none; GTK/Qt/Xlib toolkits do)
    # whose top row shows the theme's three traffic lights, ask the WM for no decorations
    # (_MOTIF_WM_HINTS), so only the app's own bar shows. The window stays managed (focus,
    # stacking, picom's shadow and corners). MACBOX_DESKTOP_APP_CHROME=wm keeps both bars.
    def check_chrome(self):
        if os.environ.get('MACBOX_DESKTOP_APP_CHROME', 'app') == 'wm':
            return
        done = self.__dict__.setdefault('_chrome', {})
        for wid in self.app_windows():
            tries = done.get(wid, 0)
            if tries < 0 or tries >= 20:
                continue
            done[wid] = tries + 1
            try:
                w = self.x.win(wid)
                if self.x.prop(w, '_NET_WM_PID') is not None:
                    done[wid] = -1
                    continue
                if self.theme_bar(w):
                    a = self.x.atom('_MOTIF_WM_HINTS')
                    w.change_property(a, a, 32, [2, 0, 0, 0, 0])
                    self.x.d.flush()
                    done[wid] = -1
                    log('app draws its own title bar; dropped the WM frame of', hex(wid))
            except Exception as e:  # the window may be gone or not drawn yet
                log('chrome check', hex(wid), e)

    @staticmethod
    def theme_bar(w):
        """Does the window's title row show MacboxTheme's lights (centres x=16/39/62, y=16)?
        Active: a red first light. Inactive: three equal grey discs on a different background."""
        img = w.get_image(0, 16, 80, 1, X.ZPixmap, 0xffffffff)
        px = lambda x: tuple(img.data[4 * x:4 * x + 3])  # noqa: E731 (B, G, R)
        b, g, r = px(16)
        if r > 200 and g < 140 and b < 140:
            return True
        bg = px(4)
        return px(16) == px(39) == px(62) and px(16) != bg and px(76) == bg and px(27) == bg

    def app_icon(self, wid, inst):
        if inst in self.icon_cache:
            return self.icon_cache[inst]
        pb = None
        b = find_bundle_for(inst, self.x.pid(wid))
        if b:
            info = read_info_plist(b)
            names = [info.get('CFBundleIconFile')] if info.get('CFBundleIconFile') else []
            for n in names:
                for cand in (n, n + '.icns', n + '.png'):
                    for d in (os.path.join(b, 'Contents', 'Resources'), b):
                        p = os.path.join(d, cand)
                        if os.path.isfile(p):
                            try:
                                pb = GdkPixbuf.Pixbuf.new_from_file_at_size(p, 128, 128)
                            except Exception:
                                pb = None
                        if pb:
                            break
                    if pb:
                        break
        self.icon_cache[inst] = pb
        return pb

    def refresh(self):
        act = self.x.active()
        name = 'macbox'
        if act:
            inst, cls = self.x.wm_class(act)
            if inst == 'macbox-simulator':
                name = 'Simulator'
                self.last_real_wid = act
            elif cls not in OWN_CLASSES:
                name = self.x.app_name(act)
                self.last_real_wid = act
        if name != self.active_app:
            self.active_app = name
            self.bar_da.queue_draw()
        items = [dict(p, wids=[], running=False) for p in self.pinned]
        extra = []
        for wid in self.app_windows():
            inst, cls = self.x.wm_class(wid)
            label = 'Simulator' if inst == 'macbox-simulator' else self.x.app_name(wid)
            keys = '%s %s %s' % (inst or '', cls or '', label)
            for it in items:
                m = it.get('match')
                if m and (self.re.search(m, inst or '') or self.re.search(m, label)):
                    it['wids'].append(wid)
                    it['running'] = True
                    break
            else:
                for e in extra:
                    if e['key'] == keys:
                        e['wids'].append(wid)
                        break
                else:
                    extra.append({'name': label, 'key': keys, 'wids': [wid], 'running': True,
                                  'pixbuf': self.app_icon(wid, inst)})
        if extra:
            extra[0]['sep_before'] = True
        trash = {'name': 'Trash', 'icon': 'trash', 'sep_before': True, 'wids': []}
        self.dock_items = items + extra + [trash]
        self.layout_dock()

    def on_x(self, *_):
        changed = False
        try:
            while self.x.d.pending_events():
                ev = self.x.d.next_event()
                if ev.type == X.PropertyNotify and ev.atom in (
                        self.x.atom('_NET_ACTIVE_WINDOW'), self.x.atom('_NET_CLIENT_LIST')):
                    changed = True
        except Exception as e:
            log('x event:', e)
        if changed:
            GLib.idle_add(self._refresh_once)
        return True

    def _refresh_once(self):
        try:
            self.refresh()
        except Exception as e:
            log('refresh:', e)
        return False

    def tick(self):
        self.on_x()
        self.check_chrome()
        now = time.strftime('%M')
        if now != getattr(self, '_minute', None):
            self._minute = now
            self.bar_da.queue_draw()
        return True


def main():
    wall = None
    a = sys.argv[1:]
    if '--wallpaper' in a:
        wall = a[a.index('--wallpaper') + 1]
    Shell(wall)
    Gtk.main()


if __name__ == '__main__':
    main()
