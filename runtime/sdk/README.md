# macbox clean-room macOS SDK (headers only)

These headers let the stock Linux clang (Ubuntu `clang-18`) compile C and Objective-C into
x86_64 Mach-O programs. The programs link against Darling's real dylibs and frameworks and
run under `darling shell`. No Apple SDK, Xcode, CLT or other Apple file is used or shipped.

```
runtime/scripts/mac-cc -O2 -o hello hello.c
runtime/scripts/mac-cc -fobjc-arc -framework Foundation -o tool tool.m
runtime/scripts/mac-cc -fobjc-arc -framework AppKit -o app app.m
darling shell true </dev/null >/dev/null 2>&1        # start the Darling daemons detached, once
darling shell /Volumes/SystemRoot$PWD/hello            # Linux / is /Volumes/SystemRoot inside Darling
```

## What `mac-cc` passes to clang

- `--target=x86_64-apple-macos11.0 -nostdlibinc -isystem runtime/sdk/include`
- On link: `-fuse-ld=lld -B <dir of ld64.lld>` (finds `/usr/lib/llvm-18/bin/ld64.lld`),
  `-Wl,-syslibroot,/usr/libexec/darling -L/usr/libexec/darling/usr/lib
  -F/usr/libexec/darling/System/Library/Frameworks -lobjc` and the test-build marker below.
- clang's Darwin driver adds `-lSystem` and `-platform_version macos 11.0.0 11.0.0` itself.
  The resulting binary has `LC_BUILD_VERSION platform 1 minos 11.0 sdk 11.0` and loads only
  `/usr/lib/libobjc.A.dylib` and `/usr/lib/libSystem.B.dylib` (plus any `-framework`).
- `-lobjc` is on every link so that `mac-cc -c x.m` followed by a separate link works.
- ObjC ARC: pass `-fobjc-arc` (clang's ARC runtime calls resolve in Darling's libobjc).

## Test-build marker (publish tooling must refuse these builds)

This is the `MACBOX_TEST_BUILD` marker. Everything built here links against Darling's
dylibs, so it is never a shippable macOS binary. Two markers say so. Both are unconditional:
no environment variable or flag turns them off.

1. **Mach-O section.** Every `mac-cc` link adds
   `-Wl,-sectcreate,__TEXT,__macbox_test,runtime/sdk/share/macbox_test_build.txt`.
   The section is segment `__TEXT`, section `__macbox_test`, and holds exactly these 21 bytes:
   `MacboxTestBuild=true\n`
   (`4d 61 63 62 6f 78 54 65 73 74 42 75 69 6c 64 3d 74 72 75 65 0a`).
   Detect it by the section being present, for example
   `llvm-objdump --macho --section=__TEXT,__macbox_test --full-contents <bin>` prints
   `Contents of (__TEXT,__macbox_test) section`. A plain byte search for
   `MacboxTestBuild=true` also works. The section survives `-O2 -Wl,-dead_strip` (tested).
   Negative control (E2B): the same clang-18 link without `-sectcreate` has no such section,
   and the byte search finds nothing.
2. **Info.plist key.** `runtime/scripts/mac-bundle` writes
   `<key>MacboxTestBuild</key><true/>` into `Contents/Info.plist`.

A publisher should refuse a bundle if its Info.plist has `MacboxTestBuild` = true, or if any
Mach-O inside it has a `__TEXT,__macbox_test` section. `crates/macbox-publish` does not check
either marker yet; that crate belongs to a different workstream.

## Tests

The tests are in `runtime/tests/darwin-bins/run_tests.sh`. To check every declared symbol
against Darling's binaries, run `python3 runtime/sdk/verify_symbols.py`. It must run on the
Linux host where Darling is installed. `--self-test` (header-parser regression tests) and
`--parse-only` (what would be checked) need no Darling.

## Provenance and licence

- Every header in `include/` was written from scratch for macbox and is
  `SPDX-License-Identifier: MIT OR Apache-2.0`. No text was copied from Apple headers.
- Numeric constants and struct layouts were cross-checked against Darling's open-source
  APSL-2.0 sources. Only the facts were used; no header text was copied. Each header names
  the file it was checked against:
  - errno values: `darling-xnu/bsd/sys/errno.h`
  - `O_*` and `F_*` flags: `darling-xnu/bsd/sys/fcntl.h`
  - `struct stat` (64-bit inode, 144 bytes): `darling-xnu/bsd/sys/stat.h` and `_types/_s_ifmt.h`
  - `struct dirent` and `DT_*`: `darling-xnu/bsd/sys/dirent.h`
  - `CLOCK_*`: `darling-libc/include/time.h`
  - pthread sizes and initializer signatures: `darling-libpthread/include/sys/_pthread/_pthread_types.h`, `include/pthread/pthread_impl.h`

  All of these are under https://github.com/darlinghq.
- `limits.h` uses `#include_next` to pull in clang's own `<limits.h>` (LLVM,
  Apache-2.0 WITH LLVM-exception). `stddef.h`, `stdint.h`, `stdarg.h` and `stdbool.h` come
  directly from clang's resource directory.

## What is declared, and how it was verified

Output of `python3 runtime/sdk/verify_symbols.py`, run on 2026-12-10 in a fresh E2B sandbox from
the `macbox-darling` template (Darling v0.1.20260608 debs, Python 3.12.3, llvm-18 tools):

```
binaries scanned: 43; exported symbols: 16734; method symbols: 14436
declared: 353 C functions, 22 C data, 38 classes, 623 ObjC methods/accessors
OK: 1023   cluster/other-class: 13   MISSING: 0
```

An earlier version of the verifier matched one regex per source line, so it saw only the
first prototype on each line. `ctype.h` and `math.h` put several on a line, which left 32
functions unchecked (`isalpha`, `isdigit`, `pow`, `cos`, `powf`, ...). It reported 321 C
functions. It also never applied the `__MACBOX_INODE64`/`__MACBOX_EXTSN` renames, so it checked
`_stat` rather than `_stat$INODE64`. The parser now splits each line on `;` and searches the
whole statement for the rename. `--self-test` covers both. All 32 added functions and the 11
renamed symbols are exported (for example `_pow` and `_cosf` from libsystem_m,
`_opendir$INODE64` from libsystem_c, `_stat$INODE64` from libsystem_kernel).

Negative controls:
- A copy of the SDK with a planted header declaring `int macbox_bogus_function_xyz(int)` and
  `-[NSString macboxBogusMethodXyz]` reported both as `MISSING` and exited 1.
- A copy with `int macbox_bogus_second_xyz(int c);` added as the *second* declaration on
  `ctype.h`'s first prototype line reported `MISSING: 1` (`_macbox_bogus_second_xyz`) and
  exited 1. The old parser would have missed it.

The verifier reads all 61 headers under `include/`.

- C functions and data were checked against the Mach-O export trie
  (`llvm-objdump --macho --exports-trie`). The trie includes re-exports such as `_memcpy`, which
  resolves to `__platform_memmove`.
- Classes were checked via `_OBJC_CLASS_$_Name`.
- Methods were checked against the `[+-][Class(Category) sel]` symbols of the declaring class
  or one of its superclasses. "Cluster" means only a private subclass implements the method;
  for example, NSNumber's `intValue` is implemented by `__NSCFNumber`.
- Protocol methods are not checked.

Darwin ABI details these headers get right (all were checked against the real binaries):

- On x86_64, `stat`/`fstat`/`lstat`/`opendir`/`readdir`/`fdopendir`/`rewinddir` bind to their
  `$INODE64` symbols (`__asm` labels).
- `fopen`, `fdopen`, `popen` and `realpath` bind to their `$DARWIN_EXTSN` variants.
- `errno` is `(*__error())`, and `stdout` is `__stdoutp`.
- `O_CREAT` is 0x200, `EAGAIN` is 35, `CLOCK_MONOTONIC` is 6, and `SIGUSR1` is 30.
- `sizeof(struct stat)` is 144, and `sizeof(pthread_mutex_t)` is 64.
- On x86_64 `BOOL` is `signed char`.

API that Darling lacks, so it is deliberately not declared:

- `+[NSButton buttonWithTitle:target:action:]`
- `+[NSTextField labelWithString:]`
- `+[NSScreen deepestScreen]`
- `-[NSScreen backingScaleFactor]`
- `-[NSValue getValue:size:]`

Use `-initWithFrame:` with setters instead of the two convenience constructors.
`-[NSApplication activateIgnoringOtherApps:]` exists, but it only logs "unimplemented".

## Darling behaviours worth knowing (observed in E2B, Darling v0.1.20260608)

1. **The first-start "hang" comes from inherited stdio.** This applies to a stock Darling
   install. The `macbox-darling` template now snapshots a running container behind a `darling`
   shim (see `templates/e2b-darling/README.md`); there the prewarm took 91-116 ms.
   - The first `darling` command forks `darlingserver`, `launchd` and `shellspawn`. These are
     long-lived daemons, and they keep that command's fd 1 and fd 2 (confirmed with
     `ls -l /proc/<pid>/fd`).
   - If stdout is a pipe, the reader never sees EOF. This happens under E2B `commands.run`,
     CI, and `subprocess.run(capture_output=True)`. The `darling` client itself has already
     exited, and is left as a zombie.
   - Reproduced: `darling shell echo X` over a pipe timed out at 40 s. Run warm, the same
     command took 0.4 s.
   - Fix: `darling shell true </dev/null >/dev/null 2>&1` once before anything else. First
     start then takes about 3 s, and the prefix is created at `~/.darling`, about 24 MB.
2. **`NSLog` writes to stdout, not stderr.** Darling's Cocotron AppKit also NSLogs diagnostics
   such as `MapNotify` and `... unimplemented in ...`.
3. **AppKit draws through X11.** It needs `DISPLAY`; Xvfb works. MESA and EGL warnings on
   stderr are harmless. Start Xvfb with `-extension MIT-SHM`. With MIT-SHM enabled, the window
   maps but stays black: the screenshot had 1 colour, against 317 without it. The likely cause is
   that the app runs in Darling's own IPC namespace, so X shared memory cannot attach. This was
   first found in `runtime/gui/run-gui-app.sh`.

## Test run (E2B, 2026-12-10, fresh `macbox-darling` sandbox)

`BUILD_DIR=/tmp/dbins MACBOX_SCREENSHOT=1 bash runtime/tests/darwin-bins/run_tests.sh`:

```
PASS toolchain:build_version
PASS toolchain:marker_dead_strip
PASS toolchain:two_step_objc
PASS toolchain:load_commands
PASS toolchain:bundle_plist
PASS hello (118ms)
PASS files (92ms)
PASS objc_foundation (333ms)
PASS appkit_window (11552ms)
pass=9 fail=0 skip=0
```

The run compared each test's full stdout with its `.expected` file. The AppKit screenshot shows
the titled window, with the label set to "Button clicked" by the programmatic click and the
"Click me" button.

## Not supported (yet)

- **C++.** Darling ships `libc++.1.dylib`, but there are no libc++ headers here.
- **Swift (`mac-swiftc`).** Not feasible today:
  - The 44 `usr/lib/swift/libswift*.dylib` files in Darling's debs are Git-LFS pointer text
    files, not Mach-O binaries.
  - No macOS `.swiftmodule` or `.swiftinterface` files are shipped.
  - A Linux `swiftc` can emit x86_64-apple-macosx objects, but it would need a Swift standard
    library built for Darwin, plus a `Darwin` clang module. Without Apple's SDK, both would
    have to be cross-built from swift.org sources against these headers. That is a project of
    its own.
- **arm64.** `MACBOX_ARCH=arm64` is untested. Darling's mature target is x86_64.
