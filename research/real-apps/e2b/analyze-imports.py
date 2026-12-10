#!/usr/bin/env python3
"""analyze-imports.py - which of an app's imported symbols does Darling export?

Runs inside the E2B sandbox (needs llvm-nm-18 / llvm-objdump-18). Inputs are files made on the Mac
by research/real-apps/build.sh: data/otool/<app>.txt (otool -L) and data/imports/<app>.tsv
("<library leaf>\t<symbol>\t<weak 0|1>", from dyld_info -imports).

For each library an app links, the install name is looked up first in the prefix overlay
(~/.darling, where shims/overlays are installed) and then in /usr/libexec/darling. Its exports
(llvm-nm -gU, x86_64 slice) are merged with those of every LC_REEXPORT_DYLIB, transitively.
An import is "ok" if the named library (two-level namespace) or its re-exports define it,
"elsewhere:<lib>" if only another Darling library defines it (still a load failure), "nolib" if
the library file is missing or not a Mach-O (e.g. a Git-LFS pointer), else "missing".

Usage: analyze-imports.py <data-dir> [roots...] > report.tsv
       analyze-imports.py --dylib <file>... > report.tsv   (imports read with llvm-nm -m -u)
Output TSV: app, library, symbol, weak, status   (plus a summary on stderr)
"""
import collections
import os
import re
import subprocess
import sys

DATA = sys.argv[1]
ROOTS = sys.argv[2:] or [os.path.expanduser("~/.darling"), "/usr/libexec/darling"]
NM = "llvm-nm-18"
OBJDUMP = "llvm-objdump-18"
_exports, _reexports, _all = {}, {}, None


def find(install_name):
    for r in ROOTS:
        p = r + install_name
        if os.path.isfile(p) and os.path.getsize(p) > 1024:
            return p
    return None


def macho_reexports(path):
    out = subprocess.run([OBJDUMP, "--macho", "--arch=x86_64", "--dylibs-used", path],
                         capture_output=True, text=True).stdout
    return [l.strip().split(" (")[0] for l in out.splitlines() if "reexport" in l]


def exports(install_name, seen=None):
    """All symbols visible through install_name (own exports + re-exports, transitively)."""
    if install_name in _exports:
        return _exports[install_name]
    seen = seen or set()
    if install_name in seen:
        return set()
    seen.add(install_name)
    p = find(install_name)
    if p is None:
        _exports[install_name] = None
        return None
    out = subprocess.run([NM, "-gUj", "--arch=x86_64", p], capture_output=True, text=True).stdout
    syms = set(out.split())
    for r in macho_reexports(p):
        sub = exports(r, seen)
        if sub:
            syms |= sub
    _exports[install_name] = syms
    return syms


def all_darling_exports():
    """symbol -> one library that defines it, over every dylib/framework Darling ships."""
    global _all
    if _all is not None:
        return _all
    _all = {}
    base = "/usr/libexec/darling"
    for d, _, files in os.walk(base):
        for f in files:
            p = os.path.join(d, f)
            if os.path.islink(p) or not (f.endswith(".dylib") or re.search(r"\.framework/Versions/[^/]+/[^/.]+$", p)):
                continue
            out = subprocess.run([NM, "-gUj", "--arch=x86_64", p], capture_output=True, text=True).stdout
            for s in out.split():
                _all.setdefault(s, p[len(base):])
    return _all


def leaf(install_name):
    b = os.path.basename(install_name)
    b = re.sub(r"\.dylib$", "", b)
    return re.sub(r"\.(A|B|C|1)$", "", b)


def dylib_mode(paths):
    """Imports of arbitrary Mach-O files (e.g. the swift.org runtime) against Darling."""
    pat = re.compile(r"\(undefined\) (weak )?external (\S+) \(from ([^)]+)\)")
    print("file\tlibrary\tsymbol\tweak\tstatus")
    summary = collections.Counter()
    for p in paths:
        deps = {}
        out = subprocess.run([OBJDUMP, "--macho", "--arch=x86_64", "--dylibs-used", p], capture_output=True, text=True).stdout
        for l in out.splitlines()[1:]:
            name = l.strip().split(" (")[0]
            deps[leaf(name)] = name
        out = subprocess.run([NM, "-m", "-u", "--arch=x86_64", p], capture_output=True, text=True).stdout
        for l in out.splitlines():
            m = pat.search(l)
            if not m:
                continue
            weak, sym, lib = ("1" if m.group(1) else "0"), m.group(2), m.group(3)
            inst = deps.get(lib) or deps.get(re.sub(r"\.(A|B|C|1)$", "", lib)) or lib
            ex = exports(inst)
            status = "nolib" if ex is None else ("ok" if sym in ex else ("elsewhere:" + all_darling_exports()[sym] if sym in all_darling_exports() else "missing"))
            summary[(os.path.basename(p), status.split(":")[0], weak)] += 1
            print(f"{os.path.basename(p)}\t{inst}\t{sym}\t{weak}\t{status}")
    for k in sorted(summary):
        sys.stderr.write("%s\t%s\tweak=%s\t%d\n" % (k[0], k[1], k[2], summary[k]))


def main():
    apps = sorted(f[:-4] for f in os.listdir(os.path.join(DATA, "imports")) if f.endswith(".tsv"))
    summary = collections.Counter()
    print("app\tlibrary\tsymbol\tweak\tstatus")
    for app in apps:
        libs = {}
        for line in open(os.path.join(DATA, "otool", app + ".txt")):
            name = line.strip().split(" (")[0]
            libs[leaf(name)] = name
        for line in open(os.path.join(DATA, "imports", app + ".tsv")):
            parts = line.rstrip("\n").split("\t")
            if len(parts) < 3:
                continue
            lib, sym, weak = parts
            inst = libs.get(lib) or libs.get(re.sub(r"\.(A|B|C|1)$", "", lib)) or lib
            ex = exports(inst)
            if ex is None:
                status = "nolib"
            elif sym in ex:
                status = "ok"
            else:
                other = all_darling_exports().get(sym)
                status = "elsewhere:" + other if other else "missing"
            summary[(app, status.split(":")[0], weak)] += 1
            print(f"{app}\t{inst}\t{sym}\t{weak}\t{status}")
    for k in sorted(summary):
        sys.stderr.write("%s\t%s\tweak=%s\t%d\n" % (k[0], k[1], k[2], summary[k]))


if __name__ == "__main__":
    if DATA == "--dylib":
        ROOTS[:] = [os.path.expanduser("~/.darling"), "/usr/libexec/darling"]
        dylib_mode(sys.argv[2:])
    else:
        main()
