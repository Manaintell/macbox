#!/usr/bin/env python3
"""make-test-nibs.py <app-dir> - write the test nibs for apps/uikit_nib.m into a flat .app:
  Hello.nib                 File's Owner (NibOwnerVC) + a view with a label, a button and a
                            NibCustomView; outlets view/label/custom, action tapped: on TouchUpInside
  Main.storyboardc/         Info.plist + entry VC nib (NibStoryVC, UINibName -> view nib) + view nib
Everything is generated here from scratch through tools/nibarchive.py (NIBArchive writer); no
Apple-made nib is used. Keys: UIKit's nib keys as documented in runtime/uikit/NIB.md."""
import json, os, plistlib, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.join(HERE, '..', 'tools', 'nibarchive.py')


class Graph:
    def __init__(self):
        self.objects = [{'class': 'NSObject', 'values': []}]  # 0 = root

    def obj(self, cls, *values):
        self.objects.append({'class': cls, 'values': [list(v) for v in values]})
        return len(self.objects) - 1

    def string(self, s):
        return self.obj('NSString', ('NS.bytes', 'data', 'utf8:' + s))

    def array(self, items, cls='NSArray'):
        return self.obj(cls, *[('UINibEncoderEmptyKey', 'ref', i) for i in items])

    def dict(self, pairs):
        vals = []
        for k, v in pairs:
            vals += [('UINibEncoderEmptyKey', 'ref', k), ('UINibEncoderEmptyKey', 'ref', v)]
        return self.obj('NSDictionary', *vals)

    def number(self, n):
        return self.obj('NSNumber', ('NS.intval', 'int', n))

    def color(self, r, g, b, a=1.0):
        return self.obj('UIColor', ('UIRed', 'double', r), ('UIGreen', 'double', g), ('UIBlue', 'double', b), ('UIAlpha', 'double', a))

    def view(self, cls, x, y, w, h, *extra, subviews=None, bg=None):
        vals = [('UIBounds', 'ref', self.string('{{0, 0}, {%g, %g}}' % (w, h))),
                ('UICenter', 'ref', self.string('{%g, %g}' % (x + w / 2, y + h / 2)))]
        if bg: vals.append(('UIBackgroundColor', 'ref', bg))
        vals += list(extra)
        if subviews: vals.append(('UISubviews', 'ref', self.array(subviews, 'NSMutableArray')))
        return self.obj(cls, *vals)

    def proxy(self, ident):
        return self.obj('UIProxyObject', ('UIProxiedObjectIdentifier', 'ref', self.string(ident)))

    def outlet(self, label, src, dst):
        return self.obj('UIRuntimeOutletConnection', ('UILabel', 'ref', self.string(label)), ('UISource', 'ref', src), ('UIDestination', 'ref', dst))

    def action(self, sel, src, dst, mask):
        return self.obj('UIRuntimeEventConnection', ('UILabel', 'ref', self.string(sel)), ('UISource', 'ref', src),
                        ('UIDestination', 'ref', dst), ('UIEventMask', 'int', mask))

    def finish(self, top, connections, path):
        self.objects[0]['values'] = [['UINibTopLevelObjectsKey', 'ref', self.array(top)],
                                     ['UINibConnectionsKey', 'ref', self.array(connections)]]
        with tempfile.NamedTemporaryFile('w', suffix='.json', delete=False) as f:
            json.dump({'objects': self.objects}, f)
        subprocess.check_call([sys.executable, TOOL, 'encode', f.name, path])
        os.unlink(f.name)


def hello_nib(path):
    g = Graph()
    owner = g.proxy('IBFilesOwner')
    font = g.obj('UIFont', ('UISystemFont', 'bool', True), ('UIFontPointSize', 'double', 24.0), ('UIFontTraits', 'int', 2))
    label = g.view('UILabel', 20, 30, 340, 40, ('UIText', 'ref', g.string('Loaded from Hello.nib')),
                   ('UITextColor', 'ref', g.color(0.1, 0.4, 0.1)), ('UIFont', 'ref', font))
    content = g.obj('NSDictionary')  # filled below: {"UITitle": .., "UITitleColor": ..}
    g.objects[content]['values'] = [['UINibEncoderEmptyKey', 'ref', g.string('UITitle')], ['UINibEncoderEmptyKey', 'ref', g.string('Nib button')],
                                    ['UINibEncoderEmptyKey', 'ref', g.string('UITitleColor')], ['UINibEncoderEmptyKey', 'ref', g.color(1, 1, 1)]]
    stateful = g.dict([(g.number(0), content)])
    button = g.view('UIButton', 95, 100, 200, 60, ('UIButtonStatefulContent', 'ref', stateful), bg=g.color(0.5, 0.0, 0.7))
    custom = g.view('NibCustomView', 20, 190, 340, 60, ('UITag', 'int', 42), bg=g.color(1.0, 0.8, 0.3))
    root = g.view('UIView', 0, 0, 390, 300, subviews=[label, button, custom], bg=g.color(0.92, 0.97, 0.92))
    conns = [g.outlet('view', owner, root), g.outlet('label', owner, label), g.outlet('custom', owner, custom),
             g.action('tapped:', button, owner, 1 << 6)]
    g.finish([owner, root], conns, path)


def storyboard(dirpath):
    os.makedirs(dirpath, exist_ok=True)
    entry, view_nib = 'UIViewController-sbEntry', 'sbEntry-view-sbRoot'
    g = Graph()
    owner = g.proxy('IBFilesOwner')  # the storyboard
    vc = g.obj('NibStoryVC', ('UINibName', 'ref', g.string(view_nib)), ('UIStoryboardIdentifier', 'ref', g.string('sbEntry')),
               ('UITitle', 'ref', g.string('Storyboard VC')))
    g.finish([owner, vc], [], os.path.join(dirpath, entry + '.nib'))
    g = Graph()
    owner = g.proxy('IBFilesOwner')  # the view controller
    label = g.view('UILabel', 20, 40, 350, 40, ('UIText', 'ref', g.string('Hello from Main.storyboard')),
                   ('UIFont', 'ref', g.obj('UIFont', ('UISystemFont', 'bool', True), ('UIFontPointSize', 'double', 22.0))))
    root = g.view('UIView', 0, 0, 390, 260, subviews=[label], bg=g.color(0.88, 0.92, 1.0))
    g.finish([owner, root], [g.outlet('view', owner, root), g.outlet('titleLabel', owner, label)], os.path.join(dirpath, view_nib + '.nib'))
    with open(os.path.join(dirpath, 'Info.plist'), 'wb') as f:
        plistlib.dump({'UIStoryboardDesignatedEntryPointIdentifier': 'sbEntry',
                       'UIViewControllerIdentifiersToNibNames': {'sbEntry': entry}, 'UIStoryboardVersion': 1}, f)


if __name__ == '__main__':
    app = sys.argv[1]
    hello_nib(os.path.join(app, 'Hello.nib'))
    storyboard(os.path.join(app, 'Main.storyboardc'))
    info = os.path.join(app, 'Info.plist')
    if os.path.exists(info):
        with open(info, 'rb') as f:
            p = plistlib.load(f)
        p['UIMainStoryboardFile'] = 'Main'
        with open(info, 'wb') as f:
            plistlib.dump(p, f)
    print('test nibs written to', app)
