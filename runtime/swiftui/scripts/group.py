import json, re, sys, collections
d = json.load(open(sys.argv[1]))
freq = {l.split()[1]: int(l.split()[0]) for l in open(sys.argv[2])}
def kind(v):
    m = re.match(r'^([a-z ]+?) for ', v)
    return m.group(1) if m else ('function/accessor')
LAYOUT = {'nominal type descriptor','type metadata accessor','protocol conformance descriptor','opaque type descriptor',
 'method descriptor','enum case','protocol witness table','type metadata','protocol descriptor','associated type descriptor',
 'associated conformance descriptor','base conformance descriptor','protocol requirements base descriptor','property descriptor'}
def group(v):
    v2 = re.sub(r'^[a-z ]+? for ', '', v)
    v2 = v2.replace('<<opaque return type of ', '')
    v2 = re.sub(r'^static ', '', v2)
    v2 = re.sub(r'^\(extension in SwiftUI\):', '', v2)
    v2 = re.sub(r'^< where [^>]*> ', '', v2)
    m = re.search(r'SwiftUI\.([A-Za-z_][A-Za-z0-9_]*)', v2)
    g = m.group(1) if m else '?'
    if g == 'View' and re.match(r'SwiftUI\.View\.(?!body|_make|_viewList|Body)', v2): g = 'View (modifier methods)'
    return g
rows = []
for k, v in d.items():
    rows.append((k, freq[k], kind(v), group(v), v))
json.dump(rows, open(sys.argv[3], 'w'))
