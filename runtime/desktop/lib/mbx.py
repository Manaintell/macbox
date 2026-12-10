# mbx.py - small EWMH/X11 helpers on python-xlib, shared by the shell and the Simulator.
import os
import plistlib
import re

from Xlib import X, Xatom, display, error  # noqa: F401

OWN_CLASSES = {'macbox-shell', 'macbox-simulator'}


class XHelper:
    def __init__(self, name=None):
        self.d = display.Display(name)
        self.root = self.d.screen().root
        self._atoms = {}
        self._names = {}

    def atom(self, n):
        a = self._atoms.get(n)
        if a is None:
            a = self._atoms[n] = self.d.intern_atom(n)
        return a

    def win(self, wid):
        return self.d.create_resource_object('window', wid)

    def prop(self, w, name, typ=X.AnyPropertyType):
        try:
            p = w.get_full_property(self.atom(name), typ)
            return p.value if p else None
        except error.XError:
            return None

    def clients(self):
        v = self.prop(self.root, '_NET_CLIENT_LIST', Xatom.WINDOW)
        return list(v) if v is not None else []

    def active(self):
        v = self.prop(self.root, '_NET_ACTIVE_WINDOW', Xatom.WINDOW)
        return v[0] if v is not None and len(v) and v[0] else None

    def wm_class(self, wid):
        try:
            return self.win(wid).get_wm_class() or (None, None)
        except error.XError:
            return (None, None)

    def title(self, wid):
        v = self.prop(self.win(wid), '_NET_WM_NAME', self.atom('UTF8_STRING'))
        if v:
            return v.decode('utf-8', 'replace') if isinstance(v, bytes) else str(v)
        try:
            n = self.win(wid).get_wm_name()
            return n.decode('latin-1') if isinstance(n, bytes) else (n or '')
        except error.XError:
            return ''

    def window_type(self, wid):
        v = self.prop(self.win(wid), '_NET_WM_WINDOW_TYPE', Xatom.ATOM)
        return [self.d.get_atom_name(a) for a in v] if v is not None else []

    def is_hidden(self, wid):
        v = self.prop(self.win(wid), '_NET_WM_STATE', Xatom.ATOM)
        return bool(v is not None and self.atom('_NET_WM_STATE_HIDDEN') in list(v))

    def pid(self, wid):
        v = self.prop(self.win(wid), '_NET_WM_PID', Xatom.CARDINAL)
        return int(v[0]) if v is not None and len(v) else None

    def send_root_msg(self, wid, msg, data):
        from Xlib.protocol import event
        data = (list(data) + [0] * 5)[:5]
        ev = event.ClientMessage(window=self.win(wid), client_type=self.atom(msg), data=(32, data))
        self.root.send_event(ev, event_mask=X.SubstructureRedirectMask | X.SubstructureNotifyMask)
        self.d.flush()

    def activate(self, wid):
        if self.is_hidden(wid):
            self.win(wid).map()
        self.send_root_msg(wid, '_NET_ACTIVE_WINDOW', [2, X.CurrentTime, 0])

    def close(self, wid):
        self.send_root_msg(wid, '_NET_CLOSE_WINDOW', [X.CurrentTime, 2])

    def minimize(self, wid):
        from Xlib.protocol import event
        ev = event.ClientMessage(window=self.win(wid), client_type=self.atom('WM_CHANGE_STATE'), data=(32, [3, 0, 0, 0, 0]))
        self.root.send_event(ev, event_mask=X.SubstructureRedirectMask | X.SubstructureNotifyMask)
        self.d.flush()

    def toggle_max(self, wid):
        self.send_root_msg(wid, '_NET_WM_STATE', [2, self.atom('_NET_WM_STATE_MAXIMIZED_VERT'),
                                                   self.atom('_NET_WM_STATE_MAXIMIZED_HORZ'), 2])

    def set_strut(self, wid, left=0, right=0, top=0, bottom=0, top_x=(0, 0), bottom_x=(0, 0)):
        w = self.win(wid)
        w.change_property(self.atom('_NET_WM_STRUT'), Xatom.CARDINAL, 32, [left, right, top, bottom])
        w.change_property(self.atom('_NET_WM_STRUT_PARTIAL'), Xatom.CARDINAL, 32,
                          [left, right, top, bottom, 0, 0, 0, 0, top_x[0], top_x[1], bottom_x[0], bottom_x[1]])
        self.d.flush()

    # ---- application names -------------------------------------------------------------
    def app_name(self, wid):
        """What the menu bar shows: CFBundleName of a Darling app's bundle when it can be found,
        else the WM_CLASS class, else the title."""
        inst, cls = self.wm_class(wid)
        key = (inst, cls)
        if key in self._names:
            return self._names[key]
        name = None
        bundle = find_bundle_for(inst, self.pid(wid))
        if bundle:
            name = bundle_display_name(bundle)
        name = name or cls or inst or self.title(wid) or 'App'
        self._names[key] = name
        return name


def _proc_cmdlines():
    for p in os.listdir('/proc'):
        if not p.isdigit():
            continue
        try:
            with open('/proc/%s/cmdline' % p, 'rb') as f:
                yield int(p), f.read().split(b'\0')
        except OSError:
            pass


_APP_RE = re.compile(r'^(.*?\.app)(/|$)')


def find_bundle_for(exe_name, pid=None):
    """Linux path of the .app bundle whose executable is exe_name (Darling processes show
    /Volumes/SystemRoot/<linux path> in argv)."""
    if not exe_name:
        return None
    cands = []
    if pid:
        try:
            with open('/proc/%d/cmdline' % pid, 'rb') as f:
                cands.append(f.read().split(b'\0'))
        except OSError:
            pass
    if not cands:
        cands = [c for _, c in _proc_cmdlines()]
    for argv in cands:
        for a in argv[:3]:
            s = a.decode('utf-8', 'replace')
            if os.path.basename(s) != exe_name or '.app/' not in s:
                continue
            if s.startswith('/Volumes/SystemRoot/'):
                s = s[len('/Volumes/SystemRoot'):]
            m = _APP_RE.match(s)
            if m and os.path.isdir(m.group(1)):
                return m.group(1)
    return None


def read_info_plist(bundle):
    for p in (os.path.join(bundle, 'Contents', 'Info.plist'), os.path.join(bundle, 'Info.plist')):
        if os.path.isfile(p):
            try:
                with open(p, 'rb') as f:
                    return plistlib.load(f)
            except Exception:
                return {}
    return {}


def bundle_display_name(bundle):
    info = read_info_plist(bundle)
    return (info.get('CFBundleDisplayName') or info.get('CFBundleName')
            or os.path.splitext(os.path.basename(bundle))[0])
