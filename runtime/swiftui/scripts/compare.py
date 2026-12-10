# compare.py rows.json osui_syms.txt osui_demangled.txt out_prefix
import json, re, sys, collections
rows = json.load(open(sys.argv[1]))
syms = [l.strip() for l in open(sys.argv[2]) if l.strip()]
dem = [l.rstrip('\n') for l in open(sys.argv[3])]
assert len(syms) == len(dem), (len(syms), len(dem))
def norm_mod(s): return re.sub(r'\bOpenSwiftUI(Core)?\b', 'SwiftUI', s)
PLAT = [(r'\bFoundation\.CGFloat\b', 'CoreGraphics.CGFloat'), (r'\bFoundation\.(CG(Point|Size|Rect|AffineTransform|Vector))\b', r'__C.\1'),
        (r'\bFoundation\.Bundle\b', '__C.NSBundle'), (r'\bFoundation\.NS', '__C.NS'), (r'\bOpenCoreGraphicsShims\.', '__C.'),
        (r'\bOpenCoreGraphics\.', '__C.'), (r'\bFoundationEssentials\.', 'Foundation.'),
        (r'\bOpenCombine\.', 'Combine.'), (r'\bOpenObservation\.', 'Observation.')]
FOREIGN = re.compile(r'\b(Foundation|FoundationEssentials|FoundationInternationalization|CoreGraphics|OpenCoreGraphics\w*|__C|CoreText|'
                     r'Combine|OpenCombine|Observation|OpenObservation|os|ObjectiveC|Dispatch|CoreFoundation)\.')
def norm_loose(s):
    s = FOREIGN.sub('', s)
    s = re.sub(r'\bNS(?=[A-Z])', '', s)
    return re.sub(r'Ref\b', '', s)
def norm_plat(s):
    for a, b in PLAT: s = re.sub(a, b, s)
    return s
exact = set(); plat = {}; loose = set()
for m, d in zip(syms, dem):
    n = norm_mod(d); exact.add(n); plat.setdefault(norm_plat(n), m); loose.add(norm_loose(n))
APPLE_PLAT = [(r'\bCoreGraphics\.CGFloat\b', 'CoreGraphics.CGFloat')]
res = []
for k, f, kd, g, v in rows:
    if v in exact: st = 'match'
    elif norm_plat(v) in plat: st = 'match-modulo-platform-types'
    elif norm_loose(v) in loose: st = 'match-modulo-foreign-module-spelling'
    else: st = 'missing'
    res.append((k, f, kd, g, v, st))
json.dump(res, open(sys.argv[4] + '.json', 'w'))
c = collections.Counter(r[5] for r in res); w = collections.Counter()
for r in res: w[r[5]] += r[1]
T = len(res); TW = sum(r[1] for r in res)
for s in ('match', 'match-modulo-platform-types', 'match-modulo-foreign-module-spelling', 'missing'):
    print(f'{s:30s} {c[s]:5d} ({100*c[s]/T:.1f}%) weighted {w[s]:6d} ({100*w[s]/TW:.1f}%)')
