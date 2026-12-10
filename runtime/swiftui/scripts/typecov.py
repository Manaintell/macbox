import json, sys, collections, re
rows = json.load(open(sys.argv[1])); src = json.load(open(sys.argv[2]))
types = collections.defaultdict(list)
for x in src:
    if x['kind'] in ('struct','class','enum','protocol','typealias','actor'): types[x['name']].append(x)
def platform(c):
    if re.search(r'os\(iOS\)|canImport\(UIKit\)|os\(visionOS\)', c) and not re.search(r'os\(macOS\)|canImport\(AppKit\)', c): return 'uikit-only'
    if re.search(r'os\(macOS\)|canImport\(AppKit\)', c) and not re.search(r'os\(iOS\)|canImport\(UIKit\)', c): return 'appkit-only'
    if re.search(r'canImport\(Darwin\)|canImport\(ObjectiveC\)|OPENSWIFTUI_LINK|_OPENSWIFTUI_SWIFTUI_RENDER', c): return 'darwin'
    return 'all'
res = {}
for k, f, kd, g, v in rows:
    gg = g.replace(' (modifier methods)', '')
    if gg not in res:
        hits = types.get(gg, [])
        if not hits: st = 'absent'
        else:
            ps = set(platform(h['cond']) for h in hits)
            st = 'all' if 'all' in ps else sorted(ps)[0]
        res[gg] = st
w = collections.Counter(); n = collections.Counter()
for k, f, kd, g, v in rows:
    st = res[g.replace(' (modifier methods)', '')]; w[st] += f; n[st] += 1
tot = sum(n.values()); totw = sum(w.values())
for st in n: print(f'{st:12s} symbols {n[st]:5d} ({100*n[st]/tot:.1f}%)  weighted {w[st]:6d} ({100*w[st]/totw:.1f}%)')
json.dump(res, open(sys.argv[3], 'w'), indent=0)
