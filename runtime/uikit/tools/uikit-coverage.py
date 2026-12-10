#!/usr/bin/env python3
"""uikit-coverage.py - rank the UIKit API that typical app code uses but the macbox UIKit lacks.

    uikit-coverage.py --exports uikit-exports.json --uikit-bin UIKit \
        [--objc-bin AppKit --objc-bin Foundation] <samples-dir> > report.md

  --exports    classes/methods of the built UIKit.framework, as produced from
               `rea inspect-native-dispatch-metadata` (see COVERAGE.md for the conversion)
  --uikit-bin  the UIKit binary (exported C functions and constants are looked up in it)
  --objc-bin   other Darling binaries whose method-name strings count as "provided" for
               selectors (UIView is an NSView, so AppKit's NSView/NSResponder methods are inherited)
  samples-dir  Objective-C sources of typical UIKit app code

Heuristic source scan (no compiler): classes = UI* names used as a type, receiver of a class
message or superclass; functions = UI*( calls; constants = UI*Notification / *Key / TextStyle*;
selectors = keyword/unary message sends plus dot-syntax getters/setters. A selector counts as
present when the UIKit exports implement it or its name occurs in a --objc-bin method-name table
(an over-approximation: present somewhere, not necessarily on the right class).
"""
import argparse
import collections
import glob
import json
import os
import re
import sys


def strip_comments(s):
    s = re.sub(r'//[^\n]*', '', s)
    s = re.sub(r'/\*.*?\*/', '', s, flags=re.S)
    return re.sub(r'@"(\\.|[^"\\])*"', '@""', s)


def message_selectors(src):
    """keyword and unary selectors of [receiver ...] sends (balanced-bracket scan)."""
    sels = []
    stack = []
    for i, ch in enumerate(src):
        if ch == '[':
            stack.append(i)
        elif ch == ']' and stack:
            start = stack.pop()
            body = src[start + 1:i]
            # blank out nested brackets/blocks/parens so only top-level keywords remain
            depth, flat = 0, []
            for c in body:
                if c in '[({': depth += 1
                if depth == 0: flat.append(c)
                else: flat.append(' ')
                if c in '])}': depth -= 1
            flat = ''.join(flat)
            kws = re.findall(r'(?<![\w.])([A-Za-z_]\w*)\s*:', flat)
            if kws:
                sels.append(''.join(k + ':' for k in kws))
            else:
                m = re.match(r'\s*[\w.\->]+(?:\s*\([^)]*\))?\s+([A-Za-z_]\w*)\s*$', flat)
                if m: sels.append(m.group(1))
    return sels


def dot_selectors(src):
    out = []
    for m in re.finditer(r'\.([a-z]\w*)\s*(=(?!=))?', src):
        name, assign = m.group(1), m.group(2)
        if assign: out.append('set' + name[0].upper() + name[1:] + ':')
        else: out.append(name)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--exports', required=True)
    ap.add_argument('--uikit-bin', required=True)
    ap.add_argument('--objc-bin', action='append', default=[])
    ap.add_argument('--headers', help='UIKit include dir; functions defined static inline there count as present')
    ap.add_argument('samples')
    a = ap.parse_args()
    exports = json.load(open(a.exports))
    uikit_bytes = open(a.uikit_bin, 'rb').read()
    have_classes = set(exports)
    have_sels = set()
    for v in exports.values():
        have_sels.update(v['i']); have_sels.update(v['c'])
    other = set()
    for b in a.objc_bin:
        other.update(x.decode('latin1') for x in re.findall(rb'[A-Za-z_][\w:]{1,200}', open(b, 'rb').read()))

    inline = set()
    if a.headers:
        for h in glob.glob(os.path.join(a.headers, '**', '*.h'), recursive=True):
            inline.update(re.findall(r'static\s+inline\s+[\w\s\*]+?\b(UI\w+)\s*\(', open(h, errors='replace').read()))
    files = sorted(glob.glob(os.path.join(a.samples, '*.m')))
    own = set()  # selectors the samples define themselves (properties, methods)
    for f in files:
        s0 = strip_comments(open(f).read())
        for props in re.findall(r'@property\s*\([^)]*\)\s*[\w<>\s]+?\*?\s*([\w\s,\*]+);', s0):
            for n in re.findall(r'(\w+)\s*(?:,|$)', props.replace('*', ' ')):
                own.update([n, 'set' + n[0].upper() + n[1:] + ':'])
        for m in re.findall(r'^[-+]\s*\([^)]*\)\s*([^{;]+)', s0, flags=re.M):
            kws = re.findall(r'(\w+)\s*:', m)
            own.add(''.join(k + ':' for k in kws) if kws else m.strip())
    use_cls, use_fn, use_const, use_sel = (collections.defaultdict(lambda: [0, set()]) for _ in range(4))
    for f in files:
        s = strip_comments(open(f).read())
        name = os.path.basename(f)
        for c in re.findall(r'\[\s*(UI[A-Z]\w+)\s', s) + re.findall(r'\b(UI[A-Z]\w+)\s*\*', s) + re.findall(r'@interface\s+\w+\s*:\s*(UI[A-Z]\w+)', s):
            if c.endswith(('Delegate', 'DataSource')): continue
            use_cls[c][0] += 1; use_cls[c][1].add(name)
        for fn in re.findall(r'\b(UI[A-Z]\w+)\s*\(', s):
            use_fn[fn][0] += 1; use_fn[fn][1].add(name)
        for k in re.findall(r'\b(UI\w+(?:Notification|Key|TextStyle\w*))\b', s):
            use_const[k][0] += 1; use_const[k][1].add(name)
        for sel in message_selectors(s) + dot_selectors(s):
            if sel in own or len(sel.rstrip(':')) <= 2: continue
            use_sel[sel][0] += 1; use_sel[sel][1].add(name)

    def present_symbol(n):
        return (b'_' + n.encode() + b'\0') in uikit_bytes
    rank = lambda d: sorted(d.items(), key=lambda kv: (-len(kv[1][1]), -kv[1][0], kv[0]))
    out = []
    p = out.append
    miss_cls = [(c, u) for c, u in rank(use_cls) if c not in have_classes]
    have_cls = [(c, u) for c, u in rank(use_cls) if c in have_classes]
    p(f'Samples: {len(files)} files ({", ".join(os.path.basename(f) for f in files)}).\n')
    p(f'UIKit classes referenced: {len(use_cls)}; present in the macbox UIKit: {len(have_cls)}; missing: {len(miss_cls)}.\n')
    p('### Missing classes (ranked by number of samples, then uses)\n')
    p('| # | class | samples | uses |\n|---|---|---|---|')
    for i, (c, (n, fs)) in enumerate(miss_cls, 1):
        p(f'| {i} | `{c}` | {len(fs)} | {n} |')
    p('\n### Present classes\n')
    p(', '.join(f'`{c}`' for c, _ in have_cls) + '\n')
    p('### C functions\n')
    p('| function | samples | in UIKit binary |\n|---|---|---|')
    for fn, (n, fs) in rank(use_fn):
        p(f'| `{fn}` | {len(fs)} | {"yes" if present_symbol(fn) else ("inline in header" if fn in inline else "**no**")} |')
    p('\n### Exported constants (notifications, keys, text styles)\n')
    p('| constant | samples | in UIKit binary |\n|---|---|---|')
    for k, (n, fs) in rank(use_const):
        p(f'| `{k}` | {len(fs)} | {"yes" if present_symbol(k) else "**no**"} |')
    missing_sels = [(s, u) for s, u in rank(use_sel) if s not in have_sels and s not in other]
    p(f'\n### Selectors used but implemented nowhere (UIKit exports, {", ".join(os.path.basename(b) for b in a.objc_bin) or "no other binaries"})\n')
    p(f'{len(missing_sels)} of {len(use_sel)} distinct selectors. Top 60:\n')
    p('| selector | samples | uses |\n|---|---|---|')
    for s, (n, fs) in missing_sels[:60]:
        p(f'| `{s}` | {len(fs)} | {n} |')
    print('\n'.join(out))


if __name__ == '__main__':
    sys.exit(main())
