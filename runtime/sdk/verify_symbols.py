#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Check every API declared in the macbox clean-room SDK against Darling's real
Mach-O binaries (llvm-nm --arch=x86_64).

* C functions / extern data: must be in the export trie
  (llvm-objdump --macho --exports-trie) of some Darling dylib/framework, honouring __asm renames ($INODE64, $DARWIN_EXTSN).
* Objective-C methods/properties: the `[+-][Class(Category) selector]` symbol
  must exist for the declaring class or one of its superclasses (as declared in
  our headers). If it is only implemented by some *other* class (typical for
  class clusters such as NSArray -> __NSArrayI) it is reported as "cluster".
* Classes: `_OBJC_CLASS_$_Name` must be exported.
* Stubs: a method whose Darling body calls NSUnimplementedMethod() (it only
  logs "unimplemented" and returns 0/nil) is reported as STUB, not OK.

C declarations are split on `;` first, so a line holding several prototypes
(`int isalpha(int c); int isdigit(int c);`) yields every one of them.

Compat: declarations that Darling lacks may be supplied by the macbox compat
static libraries (runtime/sdk/compat, linked by mac-cc with -force_load). The
archives are scanned too; such declarations count as "compat". A compat method
on the very class where Darling already implements the same selector is a
SHADOW error (the category would silently replace Darling's code).

Usage: verify_symbols.py [--darling-root /usr/libexec/darling] [--nm llvm-nm] [-v]
                         [--compat-dir DIR | --no-compat]
       verify_symbols.py --parse-only [-v]   # header parse only (no Darling needed)
       verify_symbols.py --self-test         # parser regression tests (no Darling needed)
Exit status 1 if anything is MISSING (or a self-test fails).
"""
import argparse, glob, os, re, subprocess, sys
from collections import defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
INC = os.path.join(HERE, "include")

ap = argparse.ArgumentParser()
ap.add_argument("--darling-root", default="/usr/libexec/darling")
ap.add_argument("--nm", default=None)
ap.add_argument("-v", "--verbose", action="store_true")
ap.add_argument("--parse-only", action="store_true",
                help="parse the headers and print what would be checked; needs no Darling")
ap.add_argument("--self-test", action="store_true", help="run the header-parser regression tests")
ap.add_argument("--compat-dir", default=None,
                help="directory with libmacbox_compat_*.a (default: build/locate via compat/build.sh)")
ap.add_argument("--no-compat", action="store_true", help="ignore the compat libraries (Darling only)")
opt = ap.parse_args()

# ---------------------------------------------------------------- header parse
def strip_comments(s):
    s = re.sub(r"/\*.*?\*/", " ", s, flags=re.S)
    return re.sub(r"//[^\n]*", " ", s)

C_SKIP = re.compile(r"(static|typedef|struct\s+\w+\s*\{|enum|#|NS_INLINE|@)")
C_DATA = re.compile(r"(?:extern|FOUNDATION_EXPORT|APPKIT_EXTERN|OBJC_EXPORT)\s+[^()]*?\b(\w+)\s*(\[\])?\s*;")
C_FUNC = re.compile(r"(?:(?:extern|FOUNDATION_EXPORT|APPKIT_EXTERN|OBJC_EXPORT)\s+)?[\w\s\*]*?\b(\w+)\s*\(.*\)\s*(.*);")

def parse_c_line(rel, line, cfuncs, cdata):
    """Top-level (non-ObjC) line: may hold several declarations. Split on ';' and
    parse each statement on its own (a single regex over the line only ever saw
    the first prototype)."""
    if C_SKIP.match(line):
        return
    for stmt in line.split(";"):
        stmt = stmt.strip()
        if not stmt or "{" in stmt or "}" in stmt or stmt.startswith("return"):
            continue
        stmt += ";"
        m = C_DATA.match(stmt)
        if m and "(" not in stmt:
            cdata.append((rel, m.group(1))); continue
        # `void (^b)(void)` / `int (*fp)(int)`: a block or function-pointer variable,
        # not a function.
        if re.match(r"[^(]*\(\s*[\^*]", stmt):
            continue
        m = C_FUNC.match(stmt)
        if m:
            fname = m.group(1)
            if fname in ("__attribute__", "_Static_assert") or fname.startswith("__MACBOX"):
                continue
            sym = "_" + fname
            # Search the whole statement: the greedy `\(.*\)` in C_FUNC swallows a
            # trailing `__MACBOX_INODE64(sym)`, so the captured tail never held it.
            r = re.search(r"__MACBOX_(INODE64|EXTSN)\((\w+)\)", stmt)
            if r:
                sym = "_" + r.group(2) + ("$INODE64" if r.group(1) == "INODE64" else "$DARWIN_EXTSN")
            cfuncs.append((rel, fname, sym))

def parse_headers(files):
    """files: iterable of (rel, text). Returns (supers, decls, cfuncs, cdata, classes)."""
    supers, decls, cfuncs, cdata, classes = {}, [], [], [], set()
    for rel, text in files:
        text = strip_comments(text)
        # join multi-line declarations
        text = re.sub(r"\\\n", " ", text)
        cur = None  # (class) inside @interface, or "PROTO" inside @protocol
        for raw in text.split("\n"):
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            m = re.match(r"(?:\w+\s+)*@interface\s+(\w+)\s*(<[^>]*>)?\s*(?:\(([^)]*)\))?\s*(?::\s*(\w+))?", line)
            if m:
                cur = m.group(1)
                if m.group(4):
                    supers[cur] = m.group(4)
                if m.group(3) is None:
                    classes.add(cur)
                continue
            if line.startswith("@protocol") and not line.endswith(";"):
                cur = "PROTO"; continue
            if line.startswith("@end"):
                cur = None; continue
            if cur and cur != "PROTO":
                if line[0] in "+-":
                    kind = line[0]
                    body = re.sub(r"\([^()]*(\([^()]*\)[^()]*)*\)", " ", line[1:])  # drop (types)
                    body = body.split(";")[0]
                    body = re.sub(r"__\w+|NS_\w+(\([^)]*\))?|API_\w+(\([^)]*\))?", " ", body)
                    kw = re.findall(r"(\w+)\s*:", body)
                    sel = "".join(k + ":" for k in kw) if kw else body.split()[0]
                    decls.append((rel, cur, kind, sel))
                elif line.startswith("@property"):
                    m = re.match(r"@property\s*(?:\(([^)]*)\))?\s*(.*?)\s*;", line)
                    if not m:
                        continue
                    attrs = [a.strip() for a in (m.group(1) or "").split(",")]
                    blk = re.search(r"\(\s*\^\s*(\w+)\s*\)", m.group(2))  # block-typed property
                    name = blk.group(1) if blk else re.findall(r"(\w+)\s*$", re.sub(r"__\w+|NS_\w+", "", m.group(2)))[0]
                    kind = "+" if "class" in attrs else "-"
                    getter = next((a.split("=")[1].strip() for a in attrs if a.startswith("getter=")), name)
                    decls.append((rel, cur, kind, getter))
                    if "readonly" not in attrs:
                        decls.append((rel, cur, kind, "set" + name[0].upper() + name[1:] + ":"))
                continue
            if cur == "PROTO":
                continue
            parse_c_line(rel, line, cfuncs, cdata)
    return supers, decls, cfuncs, cdata, classes

def self_test():
    """Regression tests for the header parser (no Darling needed)."""
    hdr = """
int isalnum(int c); int isalpha(int c); int isdigit(int c); int isspace(int c);
double sqrt(double); double pow(double, double); float sinf(float); float powf(float, float);
extern int errno_like; extern char **environ;
int stat(const char *, struct stat *) __MACBOX_INODE64(stat); char *realpath(const char *, char *) __MACBOX_EXTSN(realpath);
void qsort(void *b, size_t n, size_t w, int (*cmp)(const void *, const void *)); int one(void);
typedef struct { int a; int b; } pair_t;
static inline int helper(void) { g(); return h(1); }
void (^block_decl)(void); int (*fn_ptr)(int);
__MACBOX_DISPATCH_DECL(dispatch_queue, dispatch_object);
@interface Op : NSObject
@property (copy) void (^completionBlock)(void);
@property (readonly, getter=isDone) BOOL done;
@end
"""
    _, decls, cfuncs, cdata, _ = parse_headers([("t.h", hdr)])
    names = [f for _, f, _ in cfuncs]
    want = ["isalnum", "isalpha", "isdigit", "isspace", "sqrt", "pow", "sinf", "powf", "stat", "realpath", "qsort", "one"]
    fails = []
    if names != want:
        fails.append(f"C functions: got {names}, want {want}")
    syms = {f: s for _, f, s in cfuncs}
    if syms.get("stat") != "_stat$INODE64" or syms.get("realpath") != "_realpath$DARWIN_EXTSN":
        fails.append(f"asm renames: got {syms.get('stat')}, {syms.get('realpath')}")
    if [d for _, d in cdata] != ["errno_like", "environ"]:
        fails.append(f"C data: got {cdata}")
    # Block-typed properties are named by the identifier after '^'; macro
    # invocations such as __MACBOX_DISPATCH_DECL(...) are not functions.
    sels = sorted(sel for _, cls, _, sel in decls if cls == "Op")
    if sels != ["completionBlock", "isDone", "setCompletionBlock:"]:
        fails.append(f"properties: got {sels}")
    # The real headers: every prototype on the multi-declaration lines is seen.
    real = [(os.path.relpath(p, INC), open(p).read()) for p in sorted(glob.glob(os.path.join(INC, "**/*.h"), recursive=True))]
    _, _, rf, _, _ = parse_headers(real)
    have = {f for _, f, _ in rf}
    for f in ("isalnum", "isalpha", "isdigit", "isspace", "toupper", "tolower", "sqrt", "pow", "cos", "sinf", "powf", "cosf"):
        if f not in have:
            fails.append(f"real headers: {f} not parsed")
    rs = {f: sy for _, f, sy in rf}
    if rs.get("opendir") != "_opendir$INODE64":
        fails.append(f"real headers: opendir -> {rs.get('opendir')}, want _opendir$INODE64")
    if len(rf) != len({(r, f) for r, f, _ in rf}):
        fails.append("real headers: a function was recorded twice in one header")
    for f in fails:
        print("FAIL", f)
    print("self-test:", "FAILED" if fails else "ok")
    return not fails

def header_files():
    return [(os.path.relpath(p, INC), open(p).read())
            for p in sorted(glob.glob(os.path.join(INC, "**/*.h"), recursive=True))]

if opt.self_test:
    sys.exit(0 if self_test() else 1)

supers, decls, cfuncs, cdata, classes = parse_headers(header_files())
if opt.parse_only:
    print(f"headers: {len(header_files())}")
    print(f"declared: {len(cfuncs)} C functions, {len(cdata)} C data, {len(classes)} classes, {len(decls)} ObjC methods/accessors")
    if opt.verbose:
        for rel, f, sym in cfuncs:
            print(f"  C func {sym:40s} ({rel})")
    sys.exit(0)

NM = opt.nm or next((p for p in ["llvm-nm", "/usr/lib/llvm-18/bin/llvm-nm"] + sorted(glob.glob("/usr/lib/llvm-*/bin/llvm-nm"))
                     if subprocess.run(["sh", "-c", f"command -v {p}"], capture_output=True).returncode == 0), None)
if not NM:
    sys.exit("llvm-nm not found")
OBJDUMP = os.path.join(os.path.dirname(subprocess.run(["sh", "-c", f"command -v {NM}"], capture_output=True, text=True).stdout.strip()), "llvm-objdump")
R = opt.darling_root
FW = os.path.join(R, "System/Library/Frameworks")
BINS = (glob.glob(os.path.join(R, "usr/lib/system/*.dylib")) +
        [os.path.join(R, "usr/lib", x) for x in ("libSystem.B.dylib", "libobjc.A.dylib")] +
        [os.path.join(FW, f"{x}.framework/{x}") for x in
         ("Foundation", "CoreFoundation", "AppKit", "CoreGraphics", "ApplicationServices", "QuartzCore", "CoreText",
          "CFNetwork")])
BINS = [b for b in BINS if os.path.exists(b)]

exported, methods = set(), defaultdict(set)   # methods[(kind, selector)] -> {class}
mre = re.compile(r"([+-])\[([A-Za-z0-9_]+)(?:\([^)]*\))? ([^\]]+)\]$")
for b in BINS:
    out = subprocess.run([NM, "--arch=x86_64", b], capture_output=True, text=True).stdout
    for line in out.splitlines():
        parts = line.split(None, 2)
        if len(parts) < 2:
            continue
        typ, name = (parts[1], parts[2]) if len(parts) == 3 else (parts[0], parts[1])
        m = mre.search(line)
        if m:
            methods[(m.group(1), m.group(3))].add(m.group(2))
            continue
    # Exported names come from the export trie, which (unlike nm) also lists
    # re-exports such as libsystem_c's _memcpy -> libsystem_platform's
    # __platform_memmove.
    trie = subprocess.run([OBJDUMP, "--macho", "--exports-trie", "--arch=x86_64", b],
                          capture_output=True, text=True).stdout
    for line in trie.splitlines():
        m = re.search(r"(?:^0x[0-9A-Fa-f]+\s+|\]\s+)(?:\[[^\]]*\]\s+)*(_\S+)", line)
        if m:
            exported.add(m.group(1))

# Cocotron-derived code marks many methods as stubs: they exist (so the symbol
# check passes) but only log "... unimplemented in ..." via NSUnimplementedMethod()
# and return 0/nil. Disassemble the binaries and record every method whose body
# calls it, so such declarations are reported as STUB, not OK.
# Only short bodies count: a long method that calls it on one rare branch (e.g.
# -[NSWindow sendEvent:] for unhandled event types) is a real implementation.
# Measured: the stubs are 11-16 instructions; real methods that call it on a side
# branch are far longer.
STUB_MAX_INSNS = 24
stubs = defaultdict(set)   # (kind, selector) -> {class}
partial = defaultdict(set)
fre = re.compile(r"^([+-])\[([A-Za-z0-9_]+)(?:\([^)]*\))? ([^\]]+)\]:$")
def _flush(cur, n, calls):
    if cur and calls:
        (stubs if n <= STUB_MAX_INSNS else partial)[(cur[0], cur[1])].add(cur[2])
for b in BINS:
    dis = subprocess.run([OBJDUMP, "-d", "--no-show-raw-insn", "--arch=x86_64", b],
                         capture_output=True, text=True, errors="replace").stdout
    cur, n, calls = None, 0, False
    for line in dis.splitlines():
        if line.endswith(":") and not line.startswith((" ", "\t")):
            _flush(cur, n, calls)
            m = fre.match(line)
            cur, n, calls = ((m.group(1), m.group(3), m.group(2)) if m else None), 0, False
        elif cur and line.startswith((" ", "\t")):
            n += 1
            if "NSUnimplementedMethod" in line and "call" in line:
                calls = True
    _flush(cur, n, calls)

# Stubs that stay declared on purpose: they are harmless no-ops that nearly every
# app calls, so compiling them is more useful than refusing (README lists them).
ACCEPTED_STUBS = {("-", "NSApplication", "activateIgnoringOtherApps:"),
                  ("-", "NSApplication", "hideOtherApplications:"),
                  ("-", "NSApplication", "unhideAllApplications:")}

# ------------------------------------------------------------- compat archives
compat_methods, compat_syms, compat_libs = defaultdict(set), set(), []
if not opt.no_compat:
    cdir = opt.compat_dir
    if not cdir:
        r = subprocess.run(["bash", os.path.join(HERE, "compat", "build.sh")], capture_output=True, text=True)
        if r.returncode != 0:
            sys.exit("compat build failed:\n" + r.stderr)
        cdir = r.stdout.strip()
    compat_libs = sorted(glob.glob(os.path.join(cdir, "libmacbox_compat_*.a")))
    if not compat_libs:
        sys.exit(f"no libmacbox_compat_*.a in {cdir}")
    for lib in compat_libs:
        out = subprocess.run([NM, "--defined-only", lib], capture_output=True, text=True).stdout
        for line in out.splitlines():
            m = mre.search(line)
            if m:
                compat_methods[(m.group(1), m.group(3))].add(m.group(2))
                continue
            parts = line.split()
            if len(parts) >= 3 and parts[1] in "TDSB":
                compat_syms.add(parts[2])

# ------------------------------------------------------------------- checking
# "cluster": the declaring class has no implementation, but a private concrete
# class does (NSNumber -> __NSCFNumber, NSCalendar -> __NSCFCalendar). If only
# unrelated *public* classes implement the selector, the declaration is wrong.
PRIVATE_IMPL = re.compile(r"^_|^NSCF|Concrete|Placeholder|^NSAutoCalendar$|CheckingResult$")

def chain(c):
    while c:
        yield c
        c = supers.get(c)

missing, cluster, compat, stub, accepted, ok = [], [], [], [], [], 0
for rel, fname, sym in cfuncs:
    if sym in exported:
        ok += 1
    elif sym in compat_syms:
        compat.append(f"C func   {sym}")
    else:
        missing.append(f"C func   {sym:40s} ({rel})")
for rel, name in cdata:
    if "_" + name in exported:
        ok += 1
    elif "_" + name in compat_syms:
        compat.append(f"C data   _{name}")
    else:
        missing.append(f"C data   _{name:39s} ({rel})")
for c in sorted(classes):
    if f"_OBJC_CLASS_$_{c}" in exported:
        ok += 1
    elif f"_OBJC_CLASS_$_{c}" in compat_syms:
        compat.append(f"class    {c}")
    else:
        missing.append(f"class    {c:40s}")
for rel, cls, kind, sel in decls:
    impl = methods.get((kind, sel), set())
    cimpl = compat_methods.get((kind, sel), set())
    # The implementation a message to `cls` reaches: the nearest class in the
    # chain that has one (a compat category on the same class wins over Darling's).
    hit = next((("compat" if c in cimpl else "darling", c) for c in chain(cls) if c in cimpl or c in impl), None)
    if hit and hit[0] == "darling" and hit[1] in stubs.get((kind, sel), set()):
        if (kind, hit[1], sel) in ACCEPTED_STUBS:
            accepted.append(f"{kind}[{cls} {sel}]")
        else:
            stub.append(f"method   {kind}[{cls} {sel}] -> {hit[1]} only logs 'unimplemented' ({rel})")
    elif hit and hit[0] == "darling":
        ok += 1
    elif hit:
        compat.append(f"method   {kind}[{cls} {sel}]")
    elif any(PRIVATE_IMPL.search(c) for c in impl) or (cls == "NSObject" and sel in ("load", "initialize")):
        cluster.append(f"{kind}[{cls} {sel}] -> implemented by {', '.join(sorted(impl)[:4])}")
    elif impl:
        # Only unrelated public classes implement it: a message to `cls` fails.
        missing.append(f"method   {kind}[{cls} {sel}] ({rel}) -- only on {', '.join(sorted(impl)[:4])}")
    else:
        missing.append(f"method   {kind}[{cls} {sel}] ({rel})")
# A compat category method on a class whose Darling binary already implements
# that selector would replace Darling's implementation: refuse.
# Replacing a Darling stub (NSUnimplementedMethod) is allowed: that is the point.
shadow = sorted(f"{k}[{c} {sel}]" for (k, sel), cs in compat_methods.items() for c in cs
                if c in methods.get((k, sel), set()) and c not in stubs.get((k, sel), set())
                and not c.startswith("MBX"))
replaced = sorted(f"{k}[{c} {sel}]" for (k, sel), cs in compat_methods.items() for c in cs
                  if c in stubs.get((k, sel), set()))

print(f"binaries scanned: {len(BINS)}; exported symbols: {len(exported)}; method symbols: {sum(len(v) for v in methods.values())}")
print(f"declared: {len(cfuncs)} C functions, {len(cdata)} C data, {len(classes)} classes, {len(decls)} ObjC methods/accessors")
if compat_libs:
    print(f"compat archives: {', '.join(os.path.basename(l) for l in compat_libs)}; "
          f"compat method symbols: {sum(len(v) for v in compat_methods.values())}")
print(f"Darling methods that only log 'unimplemented': {sum(len(v) for v in stubs.values())} "
      f"(+{sum(len(v) for v in partial.values())} that do so on some path); replaced by compat: {len(replaced)}; "
      f"declared stubs accepted: {len(accepted)} ({', '.join(accepted)})")
print(f"OK (Darling): {ok}   compat: {len(compat)}   cluster/other-class: {len(cluster)}   "
      f"MISSING: {len(missing)}   STUB: {len(stub)}   SHADOW: {len(shadow)}")
if opt.verbose:
    for c in cluster:
        print("  cluster ", c)
    for c in compat:
        print("  compat  ", c)
    for c in replaced:
        print("  replaced stub", c)
for m in missing:
    print("  MISSING ", m)
for m in stub:
    print("  STUB    ", m)
for m in shadow:
    print("  SHADOW  ", m)
sys.exit(1 if missing or stub or shadow else 0)
