# report.py cmp.json src-dl.json src-base.json milestone.json outdir
import json, sys, collections, re
res = json.load(open(sys.argv[1])); dl = json.load(open(sys.argv[2])); base = json.load(open(sys.argv[3]))
ms = set(json.load(open(sys.argv[4]))); out = sys.argv[5]
def key(x): return (x['ext'] or '', x['kind'], x['name'])
bk = set(map(key, base))
types_dl = collections.defaultdict(list)
for x in dl:
    if x['kind'] in ('struct','class','enum','protocol','typealias','actor'): types_dl[x['name']].append(x)
added_types = {x['name'] for x in dl if key(x) not in bk and x['kind'] in ('struct','class','enum','protocol')}
def plat(c):
    ui = re.search(r'os\(iOS\)|canImport\(UIKit\)|os\(visionOS\)', c); ak = re.search(r'os\(macOS\)|canImport\(AppKit\)', c)
    if ui and not ak: return 'uikit'
    if ak and not ui: return 'appkit'
    if re.search(r'canImport\(Darwin\)|canImport\(ObjectiveC\)|canImport\(QuartzCore\)|canImport\(CoreGraphics\)|_OPENSWIFTUI_SWIFTUI_RENDER|OPENSWIFTUI_LINK', c): return 'darwin'
    return 'all'
LAYOUT = {'type metadata'}
DESC = {'nominal type descriptor','type metadata accessor','protocol conformance descriptor','method descriptor','protocol witness table',
        'protocol descriptor','associated type descriptor','associated conformance descriptor','base conformance descriptor',
        'protocol requirements base descriptor','opaque type descriptor','enum case','property descriptor'}
def layer(kd): return 'layout' if kd in LAYOUT else ('descriptor/witness' if kd in DESC else 'function')
rows = []
for k, f, kd, g, v, st in res:
    gg = g.replace(' (modifier methods)', '')
    why = ''
    if st == 'missing':
        if gg in added_types: why = 'type added by Darling fork (not in base build)'
        elif gg in types_dl:
            ps = {plat(h['cond']) for h in types_dl[gg]}
            why = 'type present, Linux-excluded: ' + ','.join(sorted(ps - {'all'})) if 'all' not in ps else 'type present; member/conformance missing'
        else: why = 'type absent from OpenSwiftUI'
    rows.append(dict(mangled=k, apps=f, kind=kd, layer=layer(kd), group=g, status=st, why=why, demangled=v, milestone=k in ms))
with open(out + '/gap.tsv', 'w') as fo:
    fo.write('apps\tstatus\tmissing_reason\tlayer\tkind\tgroup\tmilestone\tmangled\tdemangled\n')
    for r in sorted(rows, key=lambda r: (-r['apps'], r['group'])):
        fo.write(f"{r['apps']}\t{r['status']}\t{r['why']}\t{r['layer']}\t{r['kind']}\t{r['group']}\t{'yes' if r['milestone'] else ''}\t{r['mangled']}\t{r['demangled']}\n")
def tab(rs, keyf, title):
    c = collections.Counter(); w = collections.Counter()
    for r in rs: c[keyf(r)] += 1; w[keyf(r)] += r['apps']
    T = len(rs) or 1; TW = sum(r['apps'] for r in rs) or 1
    print(f'## {title}  (n={len(rs)}, weight={TW})')
    for kk, n in c.most_common(): print(f'  {str(kk):70s} {n:5d} {100*n/T:5.1f}%  w {w[kk]:6d} {100*w[kk]/TW:5.1f}%')
tab(rows, lambda r: r['status'], 'status, all')
tab([r for r in rows if r['apps'] >= 10], lambda r: r['status'], 'status, apps>=10')
tab([r for r in rows if r['milestone']], lambda r: r['status'], 'status, milestone')
tab(rows, lambda r: (r['layer'], r['status']), 'layer x status')
tab([r for r in rows if r['status'] == 'missing'], lambda r: r['why'].split(':')[0], 'missing reasons')
# per group
g = collections.defaultdict(lambda: collections.Counter())
for r in rows: g[r['group']][r['status']] += r['apps']; g[r['group']]['_n'] += 1
print('## groups by missing weight')
for gr, c in sorted(g.items(), key=lambda kv: -kv[1]['missing'])[:40]:
    tot = sum(v for k, v in c.items() if k != '_n')
    print(f"  {gr:45s} missing_w {c['missing']:5d} / {tot:5d}  match {c['match']}  plat {c['match-modulo-platform-types']}")
print('## milestone rows')
for r in sorted([r for r in rows if r['milestone']], key=lambda r: r['status']): print('  ', r['status'], '|', r['why'], '|', r['demangled'][:140])
