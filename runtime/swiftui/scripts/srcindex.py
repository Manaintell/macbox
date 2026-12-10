# Index public/open type and member declarations in an OpenSwiftUI checkout with the #if conditions around them.
import os, re, sys, json
root = sys.argv[1]
decl = re.compile(r'^\s*(?:@[\w.()":, ]+\s+)*(?:(?:public|open)\s+)(?:(?:final|static|class|nonisolated|mutating|override|indirect|required|convenience|dynamic|@\w+)\s+)*(struct|class|enum|protocol|typealias|actor|func|var|let|init|subscript|case)\b\s*([A-Za-z_`][\w`]*)?')
frozen = re.compile(r'@frozen')
out = []
for dp, _, fs in os.walk(os.path.join(root, 'Sources')):
    if 'docc' in dp or 'Macros' in dp: continue
    for f in fs:
        if not f.endswith('.swift'): continue
        p = os.path.join(dp, f); stack = []; prev = ''; ext = None
        for i, l in enumerate(open(p, errors='ignore')):
            s = l.strip()
            if s.startswith('#if'): stack.append(s[3:].strip())
            elif s.startswith('#elseif'): stack[-1:] = ['!(' + (stack[-1] if stack else '') + ') && ' + s[7:].strip()]
            elif s.startswith('#else'): stack[-1:] = ['!(' + (stack[-1] if stack else '') + ')']
            elif s.startswith('#endif'): stack.pop() if stack else None
            m = re.match(r'^(?:@[\w.()":, ]+\s+)*(?:public\s+)?extension\s+([\w.]+)', s)
            if m and not l.startswith((' ', '\t')): ext = m.group(1)
            elif re.match(r'^(public |open |package |internal |@frozen |@\w+ )*(struct|class|enum|protocol|actor)\s', s) and not l.startswith((' ', '\t')): ext = None
            m = decl.match(l)
            if m:
                kind, name = m.group(1), (m.group(2) or '').strip('`')
                if kind == 'init': name = 'init'
                top = not l.startswith((' ', '\t'))
                out.append(dict(file=os.path.relpath(p, root), line=i + 1, kind=kind, name=name, top=top,
                                ext=ext if not top else None, frozen=bool(frozen.search(prev + l)), cond=' && '.join(stack)))
            prev = l
json.dump(out, open(sys.argv[2], 'w'))
print(len(out))
