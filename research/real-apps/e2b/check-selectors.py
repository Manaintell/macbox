#!/usr/bin/env python3
"""check-selectors.py - Objective-C selectors an app sends that no Darling library implements.

ObjC message sends are not symbol imports, so dyld accepts an app that later dies with
"unrecognized selector sent to instance". data/selectors/<app>.txt (from tools/objc-selrefs.py on
the Mac) lists the selectors an app sends and does not implement itself. This prints those that no
"-[Class(Category) sel]" / "+[Class sel]" symbol in Darling's frameworks and libraries defines
(Darling's dylibs keep their local symbols, so llvm-nm sees every method, categories included).
A hit is a strong candidate, not a proof: a method can also be resolved dynamically or forwarded.

Usage: check-selectors.py <data-dir> > selectors.tsv
"""
import os
import re
import subprocess
import sys

DATA = sys.argv[1]
BASE = "/usr/libexec/darling"


SYM = re.compile(r"[-+]\[\S+ ([^\]]+)\]")


def methods(path):
    out = subprocess.run(["llvm-nm-18", "--arch=x86_64", path], capture_output=True, text=True).stdout
    return set(SYM.findall(out))


def main():
    impl = set()
    for root, _, files in os.walk(BASE):
        for f in files:
            p = os.path.join(root, f)
            if os.path.islink(p):
                continue
            if f.endswith(".dylib") or re.search(r"\.framework/Versions/[^/]+/[^/.]+$", p):
                impl |= methods(p)
    sys.stderr.write(f"darling framework methods: {len(impl)}\n")
    print("app\tselector")
    for f in sorted(os.listdir(os.path.join(DATA, "selectors"))):
        app = f[:-4]
        used = {l.strip() for l in open(os.path.join(DATA, "selectors", f)) if l.strip()}
        for s in sorted(used - impl):
            print(f"{app}\t{s}")


if __name__ == "__main__":
    main()
