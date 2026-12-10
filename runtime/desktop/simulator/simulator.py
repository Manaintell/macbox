#!/usr/bin/env python3
# simulator.py - the macbox "Simulator": an iPhone-style device window that hosts iOS (UIKit) apps
# running under Darling, on the sandbox's own X display.
#
#   simulator.py [--app App.app] [--embed WINDOW_ID] [--x X --y Y]      start (one per DISPLAY)
#   simulator.py --ctl status|home|quit|launch <App.app>|embed <wid>|screenshot [out.png]
#   simulator.py --render-frame out.png     draw the device frame alone (for docs), no X needed
#
# Window: "Simulator — iPhone (macbox)", WM_CLASS macbox-simulator/Simulator, undecorated ARGB
# with its own compact toolbar (traffic lights, device name, Home and Screenshot buttons) above an
# iPhone-STYLE device frame of our own design (rounded body, island pill, side buttons; not Apple
# artwork). The screen is 393x852 points at 1:1. An app's X window is REPARENTED into this window
# below the status bar (y = 54) so clicks and keys go straight to the app; the status bar, the home
# indicator and any area the app does not paint are drawn here in the app's own edge colours.
# Home screen: a grid of the installed iOS bundles (flat .app with Info.plist) found in
# $MACBOX_IOS_APPS (colon-separated dirs; default ~/Applications/iOS:~/Apps:~:/opt/macbox/ios-apps),
# each with its own bundle icon when GdkPixbuf can read it, else a lettered placeholder. Tapping
# one runs it with runtime/uikit's run script ($MACBOX_UIKIT_RUN, else macbox-run-uikit-app).
import glob
import json
import os
import socket
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.realpath(__file__))
sys.path.insert(0, os.path.join(HERE, '..', 'lib'))

import cairo  # noqa: E402

SCREEN_W, SCREEN_H = 393, 852           # iPhone-class logical points, drawn 1:1
BEZEL = 14
DEV_W, DEV_H = SCREEN_W + 2 * BEZEL, SCREEN_H + 2 * BEZEL
DEV_R, SCR_R = 68, 55
M = 18                                   # side margin (shadow + side buttons)
TOP, TB_H, GAP, BOT = 4, 40, 8, 16
WIN_W, WIN_H = DEV_W + 2 * M, TOP + TB_H + GAP + DEV_H + BOT
DX, DY = M, TOP + TB_H + GAP            # device origin in the window
SX, SY = DX + BEZEL, DY + BEZEL         # screen origin in the window
SB_H, HB_H = 54, 34                      # status bar, home-indicator band
APP_Y = SB_H                             # where the app's content starts inside the screen
APP_MAX_H = SCREEN_H - SB_H - SCR_R      # ends where the rounded bottom corners begin
TITLE = 'Simulator — iPhone (macbox)'
DEVICE = 'iPhone (macbox)'
SUBTITLE = 'iPhone-style · %d×%d' % (SCREEN_W, SCREEN_H)


def log(*a):
    print('simulator:', *a, file=sys.stderr, flush=True)


def sock_path():
    d = os.environ.get('DISPLAY', ':0').replace(':', '').replace('/', '_') or '0'
    return '/tmp/macbox-simulator-%s.sock' % d


# ------------------------------------------------------------------------- control client
def ctl(args):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        s.connect(sock_path())
    except OSError:
        print('simulator: not running on DISPLAY=%s' % os.environ.get('DISPLAY'), file=sys.stderr)
        return 1
    s.sendall((' '.join(args) + '\n').encode())
    s.settimeout(90)
    buf = b''
    while not buf.endswith(b'\n'):
        c = s.recv(65536)
        if not c:
            break
        buf += c
    out = buf.decode().strip()
    print(out)
    try:
        return 0 if json.loads(out).get('ok') else 1
    except ValueError:
        return 1


# ------------------------------------------------------------------------- drawing (no X)
def draw_frame(cr, D, active=True):
    """Toolbar + device body + side buttons (everything but the screen contents)."""
    # shadows
    D.soft_shadow(cr, M, TOP, DEV_W, TB_H, 11, spread=8, alpha=0.20, dy=2)
    D.soft_shadow(cr, DX, DY, DEV_W, DEV_H, DEV_R, spread=14, alpha=0.40, dy=6)
    # toolbar
    D.rrect(cr, M, TOP, DEV_W, TB_H, 11)
    cr.set_source(D.vgrad(TOP, TOP + TB_H, '#F6F6F6', '#E9E9E9'))
    cr.fill_preserve()
    cr.set_source_rgba(0, 0, 0, 0.16)
    cr.set_line_width(1)
    cr.stroke()
    cy = TOP + TB_H / 2.0
    lights = ('#FF5F57', '#FEBC2E', '#28C840') if active else ('#CDCDCD',) * 3
    for i, c in enumerate(lights):
        cr.arc(M + 18 + i * 20, cy, 6, 0, 6.2832)
        cr.set_source_rgb(*D.hex_rgb(c))
        cr.fill_preserve()
        cr.set_source_rgba(0, 0, 0, 0.12)
        cr.set_line_width(0.8)
        cr.stroke()
    D.text(cr, DEVICE, M + 84, TOP + 5, 13, 'Bold', (0, 0, 0, 0.85))
    D.text(cr, SUBTITLE, M + 84, TOP + 21, 10.5, 'Regular', (0, 0, 0, 0.5))
    D.glyph_home(cr, M + DEV_W - 62, cy + 1, 17, (0, 0, 0, 0.62))
    D.glyph_camera(cr, M + DEV_W - 26, cy + 1, 17, (0, 0, 0, 0.62))
    # side buttons (behind the body)
    btn = D.vgrad(0, 1, '#6A6C72', '#3E4045')
    for (x, y, h) in ((DX - 3, DY + 128, 30), (DX - 3, DY + 186, 58), (DX - 3, DY + 256, 58),
                      (DX + DEV_W - 2, DY + 212, 92)):
        D.rrect(cr, x, y, 5, h, 2)
        cr.set_source_rgb(*D.hex_rgb('#55575C'))
        cr.fill()
    # body: a titanium-grey rim, then the black bezel
    D.rrect(cr, DX, DY, DEV_W, DEV_H, DEV_R)
    g = cairo.LinearGradient(DX, 0, DX + DEV_W, 0)
    for stop, c in ((0, '#7B7D83'), (0.04, '#4A4C51'), (0.5, '#3B3D42'), (0.96, '#4A4C51'), (1, '#7B7D83')):
        g.add_color_stop_rgb(stop, *D.hex_rgb(c))
    cr.set_source(g)
    cr.fill()
    D.rrect(cr, DX + 3, DY + 3, DEV_W - 6, DEV_H - 6, DEV_R - 3)
    cr.set_source_rgb(0.04, 0.04, 0.045)
    cr.fill()
    del btn


def draw_status_bar(cr, D, ink):
    t = time.strftime('%-I:%M')
    D.text(cr, t, SX + 66, SY + 17, 17, 'SemiBold', ink, 'center')
    rx = SX + SCREEN_W - 32
    D.glyph_battery(cr, rx - 14, SY + 20, 27, 13, 1.0, ink)
    D.glyph_wifi(cr, rx - 33, SY + 32, 12, ink)
    D.glyph_signal(cr, rx - 70, SY + 32, 17, ink)


def draw_island(cr, D):
    D.rrect(cr, SX + SCREEN_W / 2.0 - 62.5, SY + 11, 125, 37, 18.5)
    cr.set_source_rgb(0, 0, 0)
    cr.fill()


def draw_home_indicator(cr, D, ink):
    D.rrect(cr, SX + SCREEN_W / 2.0 - 70, SY + SCREEN_H - 13, 140, 5, 2.5)
    cr.set_source_rgba(*ink)
    cr.fill()


def render_frame_png(out):
    import mbdraw as D
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, WIN_W, WIN_H)
    cr = cairo.Context(surf)
    draw_frame(cr, D)
    cr.save()
    D.rrect(cr, SX, SY, SCREEN_W, SCREEN_H, SCR_R)
    cr.clip()
    cr.set_source(D.vgrad(SY, SY + SCREEN_H, '#3A6FD8', '#1B2E5C'))
    cr.paint()
    draw_status_bar(cr, D, (1, 1, 1, 1))
    draw_island(cr, D)
    draw_home_indicator(cr, D, (1, 1, 1, 0.9))
    cr.restore()
    surf.write_to_png(out)
    print(out, WIN_W, WIN_H)


# ------------------------------------------------------------------------- installed apps
def ios_app_dirs():
    env = os.environ.get('MACBOX_IOS_APPS')
    if env:
        return [os.path.expanduser(p) for p in env.split(':') if p]
    return [os.path.expanduser(p) for p in ('~/Applications/iOS', '~/Apps', '~', '/opt/macbox/ios-apps')]


def scan_apps():
    from mbx import read_info_plist
    seen, apps = set(), []
    for d in ios_app_dirs():
        for b in sorted(glob.glob(os.path.join(d, '*.app'))):
            if not os.path.isfile(os.path.join(b, 'Info.plist')):
                continue   # flat iOS bundles only (macOS bundles have Contents/Info.plist)
            info = read_info_plist(b)
            exe = info.get('CFBundleExecutable') or os.path.splitext(os.path.basename(b))[0]
            key = info.get('CFBundleIdentifier') or b
            if key in seen:
                continue
            seen.add(key)
            apps.append({'path': os.path.realpath(b), 'exe': exe, 'info': info,
                         'name': info.get('CFBundleDisplayName') or info.get('CFBundleName')
                         or os.path.splitext(os.path.basename(b))[0]})
    return apps


def bundle_icon_files(app):
    info, b = app['info'], app['path']
    names = []
    for k in ('CFBundleIcons', 'CFBundleIcons~ipad'):
        prim = (info.get(k) or {}).get('CFBundlePrimaryIcon') or {}
        if isinstance(prim, dict):
            names += prim.get('CFBundleIconFiles') or []
            if prim.get('CFBundleIconName'):
                names.append(prim['CFBundleIconName'])
    names += info.get('CFBundleIconFiles') or []
    if info.get('CFBundleIconFile'):
        names.append(info['CFBundleIconFile'])
    names.append('AppIcon')
    files = []
    for n in names:
        base = os.path.splitext(n)[0]
        files += sorted(glob.glob(os.path.join(b, glob.escape(base) + '*.png')), key=len, reverse=True)
        if os.path.isfile(os.path.join(b, n)):
            files.append(os.path.join(b, n))
    return files


# ------------------------------------------------------------------------- the window
class Simulator:
    def __init__(self, opts):
        import gi
        gi.require_version('Gtk', '3.0')
        gi.require_version('Gdk', '3.0')
        from gi.repository import Gdk, GdkPixbuf, GLib, Gtk
        import mbdraw as D
        from mbx import XHelper
        from Xlib import X
        self.Gdk, self.GdkPixbuf, self.GLib, self.Gtk, self.D, self.X = Gdk, GdkPixbuf, GLib, Gtk, D, X
        self.xh = XHelper()
        self.app = None            # {'wid','exe','name','strip','top','bottom','visible','path'}
        self.pending = None        # launch in progress
        self.apps = []
        self.icons = {}
        self.home_hits = []
        self.toast = None
        self.focused = False
        self.home_bg = self.desk_bg = None
        self.run_script = self.find_run_script()

        w = self.win = Gtk.Window(title=TITLE)
        w.set_wmclass('macbox-simulator', 'Simulator')
        w.set_decorated(False)
        w.set_resizable(False)
        w.set_default_size(WIN_W, WIN_H)
        w.set_size_request(WIN_W, WIN_H)
        vis = w.get_screen().get_rgba_visual()
        if vis is not None:
            w.set_visual(vis)
        w.set_app_paintable(True)
        scr = w.get_screen()
        x = opts.get('x', scr.get_width() - WIN_W - 36)
        y = opts.get('y', 26)
        w.move(int(x), int(y))
        w.add_events(Gdk.EventMask.BUTTON_PRESS_MASK | Gdk.EventMask.BUTTON_RELEASE_MASK |
                     Gdk.EventMask.FOCUS_CHANGE_MASK | Gdk.EventMask.STRUCTURE_MASK)
        w.connect('draw', self.draw)
        w.connect('button-press-event', self.on_press)
        w.connect('focus-in-event', self.on_focus_in)
        w.connect('focus-out-event', self.on_focus_out)
        w.connect('destroy', lambda *_: self.quit())
        w.connect('configure-event', lambda *_: (not w.get_screen().is_composited()) and w.queue_draw())
        w.show_all()
        gw = w.get_window()
        # Input only where something is drawn: the toolbar and the device body.
        import cairo as _c
        reg = _c.Region(_c.RectangleInt(M, TOP, DEV_W, TB_H))
        reg.union(_c.RectangleInt(DX - 3, DY, DEV_W + 6, DEV_H))
        gw.input_shape_combine_region(reg, 0, 0)
        self.top_xid = gw.get_xid()
        self.load_home_bg(opts.get('wallpaper'))
        self.rescan()
        GLib.io_add_watch(self.xh.d.fileno(), GLib.PRIORITY_DEFAULT, GLib.IO_IN, self.on_x)
        GLib.timeout_add(1000, self.tick)
        self.serve()
        if opts.get('embed'):
            GLib.idle_add(lambda: self.adopt(int(opts['embed'], 0), None) and False)
        if opts.get('app'):
            GLib.idle_add(lambda: self.launch(opts['app']) and False)

    # ---------------------------------------------------------------- helpers
    def find_run_script(self):
        env = os.environ.get('MACBOX_UIKIT_RUN')
        if env:
            return env
        for c in ('macbox-run-uikit-app', os.path.join(HERE, '..', '..', 'uikit', 'run-uikit-app.sh'),
                  '/opt/macbox/runtime/uikit/run-uikit-app.sh'):
            p = c if os.path.isabs(c) else (subprocess.run(['sh', '-c', 'command -v ' + c],
                                                           capture_output=True, text=True).stdout.strip())
            if p and os.path.exists(p):
                return p
        return 'macbox-run-uikit-app'

    def load_home_bg(self, wallpaper):
        D = self.D
        wp = (wallpaper or os.environ.get('MACBOX_WALLPAPER')
              or os.path.join(os.environ.get('MACBOX_DESKTOP_PREFIX', '/usr/local/share/macbox-desktop'), 'wallpaper.jpg'))
        self.desk_bg = None
        if wp and os.path.exists(wp):
            try:
                scr = self.win.get_screen()
                self.desk_bg = D.cover_pixbuf(wp, scr.get_width(), scr.get_height())
            except Exception as e:
                log('desktop wallpaper:', e)
        if wp and os.path.exists(wp):
            try:
                self.home_bg = D.cover_pixbuf(wp, SCREEN_W, SCREEN_H)
            except Exception as e:
                log('home wallpaper:', e)

    def rescan(self):
        self.apps = scan_apps()
        for a in self.apps:
            if a['path'] in self.icons:
                continue
            pb = None
            for f in bundle_icon_files(a):
                try:
                    pb = self.GdkPixbuf.Pixbuf.new_from_file_at_size(f, 180, 180)
                    break
                except Exception:
                    continue   # e.g. Xcode's CgBI-crushed PNGs
            self.icons[a['path']] = pb

    def screen_root_xy(self):
        ox, oy = self.win.get_window().get_origin()[1:]
        return ox + SX, oy + SY

    # ---------------------------------------------------------------- drawing
    def draw(self, w, cr):
        D = self.D
        cr.set_operator(cairo.OPERATOR_SOURCE)
        cr.set_source_rgba(0, 0, 0, 0)
        cr.paint()
        cr.set_operator(cairo.OPERATOR_OVER)
        if self.desk_bg is not None and not w.get_screen().is_composited():
            # no compositor: paint the wallpaper that is behind the window instead of black
            ox, oy = w.get_window().get_origin()[1:]
            D.paint_pixbuf(cr, self.desk_bg, -ox, -oy)
        draw_frame(cr, D)
        cr.save()
        D.rrect(cr, SX, SY, SCREEN_W, SCREEN_H, SCR_R)
        cr.clip()
        if self.app and self.app.get('visible'):
            top, bot = self.app.get('top', (1, 1, 1)), self.app.get('bottom', (1, 1, 1))
            cr.set_source_rgb(*top)
            cr.rectangle(SX, SY, SCREEN_W, APP_Y + 2)
            cr.fill()
            cr.set_source_rgb(*bot)
            cr.rectangle(SX, SY + APP_Y + 2, SCREEN_W, SCREEN_H - APP_Y - 2)
            cr.fill()
            ink_top = (0, 0, 0, 1) if lum(top) > 0.55 else (1, 1, 1, 1)
            ink_bot = (0, 0, 0, 0.9) if lum(bot) > 0.55 else (1, 1, 1, 0.9)
            draw_status_bar(cr, D, ink_top)
            draw_island(cr, D)
            draw_home_indicator(cr, D, ink_bot)
        else:
            self.draw_home(cr)
        if self.toast:
            msg, until = self.toast
            if time.time() < until:
                tw, th = D.text_size(cr, msg, 13, 'Medium')
                D.rrect(cr, SX + (SCREEN_W - tw) / 2 - 14, SY + SCREEN_H / 2 - 18, tw + 28, 36, 18)
                cr.set_source_rgba(0, 0, 0, 0.7)
                cr.fill()
                D.text(cr, msg, SX + SCREEN_W / 2, SY + SCREEN_H / 2 - th / 2, 13, 'Medium', (1, 1, 1, 1), 'center')
        cr.restore()

    def draw_home(self, cr):
        D = self.D
        if self.home_bg is not None:
            D.paint_pixbuf(cr, self.home_bg, SX, SY)
            cr.set_source_rgba(0, 0, 0, 0.12)
            cr.paint()
        else:
            cr.set_source(D.vgrad(SY, SY + SCREEN_H, '#3A6FD8', '#1B2E5C'))
            cr.paint()
        draw_status_bar(cr, D, (1, 1, 1, 1))
        draw_island(cr, D)
        self.home_hits = []
        icon, cols, mx = 62, 4, 27
        pitch = (SCREEN_W - 2 * mx - icon) / float(cols - 1)
        for i, a in enumerate(self.apps[:24]):
            cx = SX + mx + (i % cols) * pitch
            cy = SY + 72 + (i // cols) * 104
            cr.save()
            D.soft_shadow(cr, cx, cy, icon, icon, 15, spread=5, alpha=0.18, dy=2)
            pb = self.icons.get(a['path'])
            if pb is not None:
                D.icon_pixbuf(cr, cx, cy, icon, pb)
            else:
                D.icon_letter(cr, cx, cy, icon, a['name'])
            if self.pending and self.pending.get('path') == a['path']:
                D.squircle(cr, cx, cy, icon)
                cr.set_source_rgba(0, 0, 0, 0.35)
                cr.fill()
            cr.restore()
            label = a['name'] if len(a['name']) <= 13 else a['name'][:12] + '…'
            D.text(cr, label, cx + icon / 2.0 + 0.6, cy + icon + 6.6, 12, 'Medium', (0, 0, 0, 0.35), 'center')
            D.text(cr, label, cx + icon / 2.0, cy + icon + 6, 12, 'Medium', (1, 1, 1, 1), 'center')
            self.home_hits.append((cx - SX, cy - SY, icon, a))
        if not self.apps:
            D.text(cr, 'No iOS apps installed', SX + SCREEN_W / 2, SY + 330, 15, 'SemiBold', (1, 1, 1, 0.95), 'center')
            D.text(cr, 'Put flat .app bundles in ~/Applications/iOS', SX + SCREEN_W / 2, SY + 354, 12,
                   'Regular', (1, 1, 1, 0.8), 'center')
        # search pill + home indicator
        pw = 92
        D.rrect(cr, SX + (SCREEN_W - pw) / 2, SY + SCREEN_H - 128, pw, 30, 15)
        cr.set_source_rgba(1, 1, 1, 0.28)
        cr.fill()
        D.glyph_search(cr, SX + SCREEN_W / 2 - 22, SY + SCREEN_H - 113, 12, (1, 1, 1, 0.95))
        D.text(cr, 'Search', SX + SCREEN_W / 2 + 8, SY + SCREEN_H - 121, 13, 'Medium', (1, 1, 1, 0.95), 'center')
        draw_home_indicator(cr, D, (1, 1, 1, 0.9))

    def redraw(self):
        self.win.queue_draw()

    def show_toast(self, msg, secs=2.5):
        self.toast = (msg, time.time() + secs)
        self.redraw()

    # ---------------------------------------------------------------- input
    def on_press(self, w, ev):
        x, y = ev.x, ev.y
        if ev.button != 1:
            return False
        if TOP <= y <= TOP + TB_H and M <= x <= M + DEV_W:
            for i, act in enumerate(('close', 'min', 'zoom')):
                if abs(x - (M + 18 + i * 20)) <= 8 and abs(y - (TOP + TB_H / 2.0)) <= 8:
                    return self.toolbar(act)
            if abs(x - (M + DEV_W - 62)) <= 13:
                return self.toolbar('home')
            if abs(x - (M + DEV_W - 26)) <= 13:
                return self.toolbar('screenshot')
            self.win.begin_move_drag(ev.button, int(ev.x_root), int(ev.y_root), ev.time)
            return True
        sx, sy = x - SX, y - SY
        if 0 <= sx < SCREEN_W and 0 <= sy < SCREEN_H:
            if sy >= SCREEN_H - HB_H:          # the home-indicator band acts as the Home button
                self.go_home()
                return True
            if not (self.app and self.app.get('visible')):
                for hx, hy, s, a in self.home_hits:
                    if hx <= sx <= hx + s and hy <= sy <= hy + s + 18:
                        self.launch(a['path'])
                        return True
            return True
        # the bezel: drag the device like the real thing
        self.win.begin_move_drag(ev.button, int(ev.x_root), int(ev.y_root), ev.time)
        return True

    def toolbar(self, act):
        if act == 'close':
            self.quit()
        elif act == 'min':
            self.win.iconify()
        elif act == 'home':
            self.go_home()
        elif act == 'screenshot':
            p = self.screenshot()
            self.show_toast('Saved %s' % os.path.basename(p) if p else 'Screenshot failed')
        return True

    def on_focus_in(self, *_):
        self.focused = True
        self.focus_app()
        return False

    def on_focus_out(self, *_):
        self.focused = False
        return False

    def focus_app(self):
        if self.app and self.app.get('visible'):
            try:
                self.xh.win(self.app['wid']).set_input_focus(self.X.RevertToParent, self.X.CurrentTime)
                self.xh.d.flush()
            except Exception as e:
                log('focus:', e)

    # ---------------------------------------------------------------- apps
    def launch(self, path):
        path = os.path.realpath(os.path.expanduser(path))
        if self.app and self.app.get('path') == path:
            self.show_app()
            return {'ok': True, 'already_running': True, 'wid': hex(self.app['wid'])}
        from mbx import read_info_plist
        info = read_info_plist(path)
        exe = info.get('CFBundleExecutable') or os.path.splitext(os.path.basename(path))[0]
        name = info.get('CFBundleDisplayName') or info.get('CFBundleName') or exe
        if self.app:
            self.close_app()
        logf = '/tmp/macbox-simulator-app-%s.log' % exe
        before = set(self.xh.clients())
        try:
            proc = subprocess.Popen([self.run_script, '-t', '.', path], stdin=subprocess.DEVNULL,
                                    stdout=open(logf, 'w'), stderr=subprocess.STDOUT, start_new_session=True)
        except OSError as e:
            self.show_toast('Cannot run %s' % name)
            return {'ok': False, 'error': str(e)}
        self.pending = {'path': path, 'exe': exe, 'name': name, 'before': before, 'proc': proc,
                        'deadline': time.time() + 120, 'log': logf}
        self.show_toast('Opening %s…' % name, 60)
        self.GLib.timeout_add(150, self.poll_launch)
        log('launching', path, 'via', self.run_script)
        return {'ok': True, 'launching': path, 'log': logf}

    def poll_launch(self):
        p = self.pending
        if not p:
            return False
        for wid in self.xh.clients():
            if wid in p['before']:
                continue
            inst, cls = self.xh.wm_class(wid)
            if inst in ('macbox-simulator', 'macbox-shell'):
                continue
            if inst == p['exe'] or cls == p['exe'] or time.time() > p['deadline'] - 100:
                self.pending = None
                self.toast = None
                self.GLib.timeout_add(250, lambda: self.adopt(wid, p) and False)
                return False
        if time.time() > p['deadline']:
            self.pending = None
            self.show_toast('%s did not open' % p['name'])
            return False
        return True

    def adopt(self, wid, p):
        """Reparent an app's top-level X window into the device screen."""
        X = self.X
        w = self.xh.win(wid)
        try:
            g = w.get_geometry()
        except Exception as e:
            log('adopt: bad window', hex(wid), e)
            return False
        inst, cls = self.xh.wm_class(wid)
        strip = self.detect_strip(w, g.width, g.height)
        try:
            w.change_save_set(X.SetModeInsert)
            w.unmap()
            self.xh.d.sync()
            for _ in range(40):           # let the window manager release (unframe) it
                if w.query_tree().parent == self.xh.root:
                    break
                time.sleep(0.025)
            w.change_attributes(event_mask=X.StructureNotifyMask)
            cont = self.container()
            cont.map()
            # The container clips Darling's in-window menu strip (top `strip` px) and anything taller
            # than the area between the status bar and the home indicator.
            w.reparent(cont, 0, -strip)
            h = min(g.height, APP_MAX_H + strip)
            w.configure(width=SCREEN_W, height=h)
            w.map()
            self.xh.d.sync()
        except Exception as e:
            log('adopt failed:', e)
            return False
        self.app = {'wid': wid, 'exe': (p or {}).get('exe') or inst, 'name': (p or {}).get('name') or cls,
                    'path': (p or {}).get('path'), 'strip': strip, 'h': h, 'visible': True,
                    'top': (1, 1, 1), 'bottom': (1, 1, 1)}
        log('embedded %s (%s) strip=%d h=%d' % (hex(wid), self.app['name'], strip, h))
        # runtime/uikit's run script starts a focus helper meant for WM-less displays; under the
        # desktop the window manager and this window handle focus, so stop its 50 ms polling.
        fh = os.path.join(os.path.dirname(os.path.realpath(self.run_script)), 'tools', 'focus-new-windows.sh')
        if os.path.exists(fh) and os.environ.get('MACBOX_SIM_KEEP_FOCUS_HELPER') != '1':
            subprocess.run([fh, 'stop'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.GLib.timeout_add(300, lambda: self.sample_colors() and False)
        self.focus_app()
        self.redraw()
        return True

    def container(self):
        """A plain depth-24 child window covering the app area; the app is reparented into it."""
        if getattr(self, 'cont', None) is None:
            X = self.X
            scr = self.xh.d.screen()
            top = self.xh.win(self.top_xid)
            self.cont = top.create_window(SX, SY + APP_Y, SCREEN_W, APP_MAX_H, 0, scr.root_depth,
                                          X.InputOutput, scr.root_visual, background_pixel=0xffffff,
                                          border_pixel=0, colormap=scr.default_colormap)
            self.xh.d.sync()
        return self.cont

    def set_cont_bg(self, rgb):
        if getattr(self, 'cont', None) is None:
            return
        px = (int(rgb[0] * 255) << 16) | (int(rgb[1] * 255) << 8) | int(rgb[2] * 255)
        if px != getattr(self, '_cont_px', None):
            self._cont_px = px
            self.cont.change_attributes(background_pixel=px)
            self.cont.clear_area(0, 0, 0, 0, False)
            self.xh.d.flush()

    def detect_strip(self, w, width, height):
        env = os.environ.get('MACBOX_SIM_STRIP')
        if env is not None:
            return int(env)
        # Darling June-2026 AppKit reserves a 23 px in-window main-menu strip (#E5E5E5) at the top
        # of titled windows; HEAD hides it when the menu is empty. Clip it if it is there.
        try:
            for _ in range(20):
                row = self.pixels(w, 0, 11, width, 1)
                if row and any(px != (0, 0, 0) for px in row):
                    break
                time.sleep(0.1)
            if row and all(px == (229, 229, 229) for px in row[::7]):
                return 23
            # macbox's AppKit theme (runtime/fidelity) turns that strip into a 32 px title bar
            # with traffic lights (centres x=16/39/62 at y=16): clip it too.
            r = self.pixels(w, 0, 16, 80, 1)
            red = r[16][0] > 200 and r[16][1] < 140 and r[16][2] < 140
            grey = r[16] == r[39] == r[62] and r[16] != r[4] and r[27] == r[4] == r[76]
            return 32 if red or grey else 0
        except Exception:
            return 0

    def pixels(self, w, x, y, width, height):
        img = w.get_image(x, y, width, height, self.X.ZPixmap, 0xffffffff)
        d = img.data
        return [(d[i + 2], d[i + 1], d[i]) for i in range(0, len(d) - 3, 4)]

    def sample_colors(self):
        a = self.app
        if not a:
            return False
        try:
            w = self.xh.win(a['wid'])
            top = self.pixels(w, 2, a['strip'] + 2, 1, 1)[0]
            bot = self.pixels(w, 2, a['h'] - 3, 1, 1)[0]
            a['top'] = tuple(c / 255.0 for c in top)
            a['bottom'] = tuple(c / 255.0 for c in bot)
            self.set_cont_bg(a['bottom'])
            self.redraw()
        except Exception:
            pass
        return False

    def go_home(self):
        if self.app and self.app.get('visible'):
            try:
                self.cont.unmap()
                self.xh.d.flush()
            except Exception:
                pass
            self.app['visible'] = False
        self.rescan()
        self.redraw()
        return {'ok': True, 'home': True}

    def show_app(self):
        a = self.app
        if not a:
            return
        self.cont.map()
        self.xh.d.flush()
        a['visible'] = True
        self.focus_app()
        self.redraw()

    def close_app(self):
        if not self.app:
            return
        try:
            self.xh.d.kill_client(self.app['wid'])
            self.cont.unmap()
            self.xh.d.sync()
        except Exception:
            pass
        self.app = None

    def on_x(self, *_):
        X = self.X
        try:
            while self.xh.d.pending_events():
                ev = self.xh.d.next_event()
                a = self.app
                if not a or getattr(ev, 'window', None) is None or ev.window.id != a['wid']:
                    continue
                if ev.type == X.DestroyNotify or (ev.type == X.ReparentNotify and ev.parent.id != self.cont.id):
                    log('app window gone')
                    self.app = None
                    self.cont.unmap()
                    self.rescan()
                    self.redraw()
                elif ev.type == X.ConfigureNotify and a.get('visible'):
                    want = (0, -a['strip'])
                    if (ev.x, ev.y) != want:     # the app moved its own window: put it back
                        self.xh.win(a['wid']).configure(x=want[0], y=want[1])
                        self.xh.d.flush()
        except Exception as e:
            log('x events:', e)
        return True

    def tick(self):
        self.on_x()
        m = time.strftime('%M')
        if m != getattr(self, '_minute', None):
            self._minute = m
            self.redraw()
        if self.app and self.app.get('visible'):
            self.sample_colors()
        if self.toast and time.time() > self.toast[1]:
            self.toast = None
            self.redraw()
        return True

    def screenshot(self, out=None):
        out = out or os.path.expanduser('~/Desktop/Simulator Screenshot %s.png' % time.strftime('%Y-%m-%d at %H.%M.%S'))
        os.makedirs(os.path.dirname(out), exist_ok=True)
        x, y = self.screen_root_xy()
        r = subprocess.run(['import', '-window', 'root', '-crop', '%dx%d+%d+%d' % (SCREEN_W, SCREEN_H, x, y),
                            '+repage', out], capture_output=True)
        return out if r.returncode == 0 else None

    # ---------------------------------------------------------------- control socket
    def serve(self):
        p = sock_path()
        try:
            os.unlink(p)
        except OSError:
            pass
        self.srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.srv.bind(p)
        self.srv.listen(4)
        self.GLib.io_add_watch(self.srv.fileno(), self.GLib.PRIORITY_DEFAULT, self.GLib.IO_IN, self.on_conn)

    def on_conn(self, *_):
        c, _ = self.srv.accept()
        c.settimeout(5)
        try:
            line = b''
            while not line.endswith(b'\n'):
                ch = c.recv(4096)
                if not ch:
                    break
                line += ch
            res = self.command(line.decode().strip().split(' ', 1))
        except Exception as e:
            res = {'ok': False, 'error': str(e)}
        try:
            c.sendall((json.dumps(res) + '\n').encode())
        finally:
            c.close()
        return True

    def status(self):
        x, y = self.screen_root_xy()
        ox, oy = self.win.get_window().get_origin()[1:]
        st = {'ok': True, 'window': hex(self.top_xid), 'title': TITLE,
              'window_rect': {'x': ox, 'y': oy, 'w': WIN_W, 'h': WIN_H},
              'screen': {'x': x, 'y': y, 'w': SCREEN_W, 'h': SCREEN_H},
              'app_area': {'x': x, 'y': y + APP_Y, 'w': SCREEN_W, 'h': APP_MAX_H},
              'home_button': {'x': x + SCREEN_W // 2, 'y': y + SCREEN_H - 12},
              'apps': [{'name': a['name'], 'path': a['path']} for a in self.apps],
              # where each home-screen icon is (centre, root coordinates), valid while 'app' is hidden
              'home_icons': [{'name': a['name'], 'x': x + int(hx + sz / 2), 'y': y + int(hy + sz / 2)}
                             for hx, hy, sz, a in self.home_hits],
              'launching': self.pending['path'] if self.pending else None, 'app': None}
        if self.app:
            st['app'] = {'name': self.app['name'], 'path': self.app['path'], 'window': hex(self.app['wid']),
                         'visible': self.app['visible'], 'content_origin': {'x': x, 'y': y + APP_Y},
                         'strip_clipped': self.app['strip']}
        return st

    def command(self, parts):
        cmd = parts[0]
        arg = parts[1] if len(parts) > 1 else ''
        if cmd == 'status':
            return self.status()
        if cmd == 'home':
            return self.go_home()
        if cmd == 'launch':
            return self.launch(arg)
        if cmd == 'embed':
            return {'ok': bool(self.adopt(int(arg, 0), None))}
        if cmd == 'screenshot':
            p = self.screenshot(arg or None)
            return {'ok': bool(p), 'path': p}
        if cmd == 'quit':
            self.GLib.idle_add(self.quit)
            return {'ok': True}
        return {'ok': False, 'error': 'unknown command %r' % cmd}

    def quit(self, *_):
        self.close_app()
        try:
            os.unlink(sock_path())
        except OSError:
            pass
        self.Gtk.main_quit()
        return False


def lum(rgb):
    r, g, b = rgb
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def main():
    a = sys.argv[1:]
    if a[:1] == ['--ctl']:
        sys.exit(ctl(a[1:] or ['status']))
    if a[:1] == ['--render-frame']:
        render_frame_png(a[1] if len(a) > 1 else 'iphone-style-frame.png')
        return
    opts = {}
    i = 0
    while i < len(a):
        k = a[i].lstrip('-')
        if k in ('app', 'embed', 'x', 'y', 'wallpaper') and i + 1 < len(a):
            opts[k] = a[i + 1]
            i += 2
        else:
            print('usage: simulator.py [--app App.app] [--embed WID] [--x X --y Y] [--wallpaper F]\n'
                  '       simulator.py --ctl status|home|quit|launch <App.app>|embed <wid>|screenshot [out]\n'
                  '       simulator.py --render-frame out.png', file=sys.stderr)
            sys.exit(2)
    # one Simulator per display: hand --app to the running one
    if os.path.exists(sock_path()):
        if opts.get('app') and ctl(['launch', os.path.realpath(opts['app'])]) == 0:
            return
        if not opts.get('app') and ctl(['status']) == 0:
            return
    import gi
    gi.require_version('Gtk', '3.0')
    from gi.repository import Gtk
    Simulator(opts)
    Gtk.main()


if __name__ == '__main__':
    main()
