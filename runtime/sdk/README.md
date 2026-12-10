# macbox clean-room macOS SDK (headers + compat library)

These headers let the stock Linux clang (Ubuntu `clang-18`) compile C and Objective-C into
x86_64 Mach-O programs. The programs link against Darling's real dylibs and frameworks and
run under `darling shell`. No Apple SDK, Xcode, CLT or other Apple file is used or shipped.
A small clean-room static library (`compat/`, see below) supplies the common AppKit and
Foundation API that Darling lacks, so typical small apps build and run unchanged.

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
- When the link names `-framework Foundation`, `AppKit` or `Cocoa`: the compat archives,
  as `-Wl,-force_load,<cache>/libmacbox_compat_appkit.a` (AppKit/Cocoa only) and
  `-Wl,-force_load,<cache>/libmacbox_compat_foundation.a`. They hold only categories,
  which a plain `-l` would never pull in, hence `-force_load`. `mac-cc` builds them on
  first use with `compat/build.sh` (below). `MACBOX_NO_COMPAT=1` leaves them out.
- `-framework Cocoa` also adds `-framework AppKit -framework Foundation`. Darling's
  `Cocoa.framework` links both but does not re-export them (no `LC_REEXPORT_DYLIB`,
  checked with `llvm-otool -l`), so `-framework Cocoa` alone left every AppKit symbol
  undefined.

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

## Compat library (`compat/`)

`compat/MacboxCompatFoundation.m`, `compat/MacboxCompatAppKit.m` and
`compat/MacboxCompatLayout.m` are Objective-C categories written from scratch for macbox.
Each one implements public API that the SDK headers declare and Darling's binaries lack,
using only API that Darling has. `compat/build.sh` compiles them with `mac-cc -c` into
`libmacbox_compat_foundation.a` and `libmacbox_compat_appkit.a`. The output goes to
`${MACBOX_COMPAT_CACHE:-${XDG_CACHE_HOME:-~/.cache}/macbox-compat}/<key>/`, never into the
source tree. `<key>` hashes the sources, every SDK header, `build.sh`, the clang version and
`MACBOX_COMPAT_STRICT`. The build is `-Wall`; `MACBOX_COMPAT_STRICT=1` (set by
`run_tests.sh`) adds `-Werror`. It is off for users so that a newer clang's warnings cannot
break every link. Headers mark compat-provided declarations with `macbox compat`.

`verify_symbols.py` scans the archives too (see below). It fails if a compat category
replaces a method that Darling really implements on the same class. Replacing a Darling
method that only logs "unimplemented" is allowed.

What it provides:

- **Controls** (10.12+ constructors): `+[NSTextField labelWithString:]`,
  `wrappingLabelWithString:`, `labelWithAttributedString:` and `textFieldWithString:`;
  `+[NSButton buttonWithTitle:target:action:]`, `buttonWithImage:...`,
  `buttonWithTitle:image:...`, `checkboxWithTitle:...` and `radioButtonWithTitle:...`;
  `+[NSSlider sliderWithTarget:action:]` and `sliderWithValue:...`;
  `+[NSImageView imageViewWithImage:]`; `-[NSTableColumn title]` and `setTitle:` (through
  the header cell).
- **Colours and fonts.** The semantic and system colours (`secondaryLabelColor`,
  `separatorColor`, `controlAccentColor`, `systemRedColor` ... `systemIndigoColor`) are fixed
  light-appearance sRGB approximations; there is no dark mode. `+colorWithHue:...` is also
  provided. `+[NSFont systemFontOfSize:weight:]` gives the bold system font for
  `NSFontWeightSemibold` and above, otherwise the regular one.
  `monospacedSystemFontOfSize:weight:` gives `userFixedPitchFontOfSize:`, and
  `monospacedDigitSystemFontOfSize:weight:` gives the proportional system font.
- **Images.** `+[NSImage imageWithSize:flipped:drawingHandler:]` draws once, immediately,
  with `-lockFocus`.
- **Controllers and windows.** `-[NSViewController viewDidLoad]`: Darling's `-view` never
  sends it, so compat swizzles `-[NSViewController view]` (`method_setImplementation`) to
  send it once, the first time a view is returned. `-[NSWindow contentViewController]`,
  `setContentViewController:` and `+windowWithContentViewController:` are also provided.
- **Tables.** `reloadDataForRowIndexes:columnIndexes:`, `insertRowsAtIndexes:withAnimation:`,
  `removeRowsAtIndexes:withAnimation:`, `beginUpdates` and `endUpdates` reload the whole
  table, with no animation.
- **Foundation.** `-[NSString localizedCaseInsensitiveContainsString:]`,
  `stringByAddingPercentEncodingWithAllowedCharacters:` and `localized{Upper,Lower,Capitalized}String`;
  `+[NSCharacterSet URL{Query,Path,Host,Fragment}AllowedCharacterSet]` (RFC 3986 sets);
  `-[NSCalendar component:fromDate:]`, `dateByAddingUnit:value:toDate:options:`,
  `startOfDayForDate:` and `isDateInToday:`; and a raising
  `-[NSObject observeValueForKeyPath:ofObject:change:context:]` so that the usual `super`
  fallback in KVO observers works.
- **Darling stubs replaced.** These Darling methods only log "unimplemented":
  `-[NSView ancestorSharedWithView:]`, `acceptsFirstMouse:` and `mouseDownCanMoveWindow`.
- **Auto Layout and NSStackView** (`MacboxCompatLayout.m`). In Darling, `NSLayoutConstraint`,
  `NSLayoutAnchor`, `NSLayoutDimension` and `NSStackView` are forwarding stubs: every message
  is logged and returns nil. There is no `NSLayoutXAxisAnchor` or `NSLayoutYAxisAnchor`, and
  `NSView` has no anchors. Compat adds the anchor properties, the anchor
  `constraint...ToAnchor:/...Constant:/multiplier:` methods,
  `+constraintWithItem:attribute:...`, `+activateConstraints:`, `active`, `constant`,
  `priority`, `-[NSView addConstraint:]`, `constraints`, `intrinsicContentSize` (controls:
  the cell size), `fittingSize`, `layout`, `layoutSubtreeIfNeeded`, `needsLayout` and
  `updateConstraints`, plus `-[NSWindow layoutIfNeeded]`. A small direct solver lays out each
  container's subviews that have `translatesAutoresizingMaskIntoConstraints == NO`:
  - It solves equations that have one unknown left: required ones first, then lower
    priorities.
  - When stuck, it gives one unknown a default. A size defaults to the intrinsic size, a
    position to the current frame. Inequalities that bound that unknown clamp the default.
  - Frames are rounded to whole points.
  - Layout runs on the next run-loop turn after any change, on `NSWindowDidResizeNotification`,
    and synchronously from `layoutSubtreeIfNeeded` and `-[NSWindow layoutIfNeeded]`.
  - `NSStackView` arranges its arranged subviews directly. It supports orientation, spacing,
    custom spacing, edge insets, all alignments, and `detachesHiddenViews`. Distributions:
    fill (the view that hugs least takes the slack), fill equally, fill proportionally and
    equal spacing. Equal centering is treated as equal spacing. Gravity areas packs from the
    leading edge, and `addView:inGravity:` ignores the gravity. The stack's own
    `setHuggingPriority:forOrientation:` is stored but not used.

  Limits: it is not Cassowary. Over-constrained systems keep the first solution, inequalities
  only clamp defaults, and conflicting priorities are not traded off. Containers are not sized
  from their content, except stack views (whose intrinsic size is the sum of their views). A
  constraint to a view in another subtree reads that view's current frame. Baselines are
  approximated by the top/bottom edge. The visual format language (`constraintsWithVisualFormat:`),
  layout guides and `safeAreaLayoutGuide` are not provided. Active constraints retain their
  views until they are deactivated.

  Note for dylibs and bundles: compat is force-loaded into *every* Foundation/AppKit link,
  so a dylib or plug-in bundle built with `mac-cc` embeds its own copy. Loading it into an
  app that also has compat duplicates the `NSLayoutXAxisAnchor`/`NSLayoutYAxisAnchor`
  classes and the categories (the runtime warns and picks one). Link such dylibs with
  `MACBOX_NO_COMPAT=1`.

## Tests

The tests are in `runtime/tests/darwin-bins/run_tests.sh`. To check every declared symbol
against Darling's binaries, run `python3 runtime/sdk/verify_symbols.py`. It must run on the
Linux host where Darling is installed. `--self-test` (header-parser regression tests) and
`--parse-only` (what would be checked) need no Darling.

Besides `hello`, `files`, `objc_foundation` and `appkit_window`, six sample apps use the API
that small macOS apps typically use. Each is compiled with `-Wall -Werror` and checked
line for line against its `.expected` stdout:

| test | covers |
|---|---|
| `foundation_collections` | `@[]`/`@{}`/`@()` literals and subscripting, NSString/NSArray/NSDictionary/NSSet/NSIndexSet API, `NSPredicate`, `NSSortDescriptor`, KVC collection operators, `NSRegularExpression`, `NSAttributedString`, `@try`/`@catch` |
| `foundation_files` | `NSFileManager`, `NSData`/base64, `NSURL`, `NSJSONSerialization`, `NSUserDefaults` (suite), `NSError`, `NSDateFormatter` (format and all styles), `NSCalendar`, `NSNumberFormatter` (all styles), `NSUUID`, `NSProcessInfo` |
| `foundation_async` | blocks, GCD (global/serial/concurrent queues, groups, semaphores, `dispatch_once`/`after`/`apply`/barriers, timer sources, `dispatch_main`), `NSOperationQueue` with dependencies, block `NSTimer`, `NSNotificationCenter` (selector and block), KVO, background URL loading |
| `appkit_controls` (GUI) | main menu with submenus and key-equivalent modifiers, the compat control constructors, slider, progress bar, pop-up, box, `NSImage` drawing handler in an `NSImageView`, custom `drawRect:` with `NSBezierPath`, system colours and attributed text, `NSAlert -runModal` stopped by a timer in `NSModalPanelRunLoopMode`, `-[NSApp sendAction:to:from:]` |
| `appkit_layout` (GUI) | `NSViewController` + `+windowWithContentViewController:` + `viewDidLoad`, nested `NSStackView`s, anchors (`constant:`, `LessThanOrEqual`, `multiplier:`), `+activateConstraints:`; it prints the solved frames and checks them, including after a resize |
| `appkit_table` (GUI) | `NSScrollView` + cell-based `NSTableView` with data source and delegate, sort descriptors, selection, `NSTableViewSelectionDidChangeNotification`, predicate filtering, live updates from an `NSTimer` |

GUI tests have a `<name>.gui` file (`ready=` regex, `min_colours=`). `run_tests.sh` runs them
under Xvfb with MIT-SHM off. When the READY line appears it captures the root window with
ImageMagick, and fails the test if the capture has fewer distinct colours than required. Without
ImageMagick the GUI tests are skipped. `appkit_window` is now screenshotted on every run as
well; `MACBOX_SCREENSHOT` is no longer needed. Per-test compile flags live in `<name>.flags`.

## Provenance and licence

- Every header in `include/` was written from scratch for macbox and is
  `SPDX-License-Identifier: MIT OR Apache-2.0`. No text was copied from Apple headers.
- `compat/*.m` were written from scratch for macbox (same licence). They contain no Apple or
  Darling code; they call only public API that Darling implements.
- Numeric constants and struct layouts were cross-checked against Darling's open-source
  APSL-2.0 sources. Only the facts were used; no header text was copied. Each header names
  the file it was checked against:
  - errno values: `darling-xnu/bsd/sys/errno.h`
  - `O_*` and `F_*` flags: `darling-xnu/bsd/sys/fcntl.h`
  - `struct stat` (64-bit inode, 144 bytes): `darling-xnu/bsd/sys/stat.h` and `_types/_s_ifmt.h`
  - `struct dirent` and `DT_*`: `darling-xnu/bsd/sys/dirent.h`
  - `CLOCK_*`: `darling-libc/include/time.h`
  - pthread sizes and initializer signatures: `darling-libpthread/include/sys/_pthread/_pthread_types.h`, `include/pthread/pthread_impl.h`
  - AppKit enums, priorities and defaults (layout attributes, stack view, alert, table, box,
    image, progress, control enums, `NSModalResponse*`): `darling-cocotron/AppKit/include/AppKit/*.h`
    (GPL/MIT; facts only) and `darling-cocotron/AppKit/NSStackView.m` for the stack view's
    default spacing, alignment and distribution.
  - Foundation enums (JSON, data, string, regex, search paths, errors, operation queue):
    `darling-foundation/include/Foundation/*.h`.
  - GCD constants and `QOS_CLASS_*`: `darling-libdispatch` (`dispatch/time.h`,
    `dispatch/queue.h`, `sys/qos.h`).

  All of these are under https://github.com/darlinghq. The comparison is mechanical (see
  "What is declared" below).
- `limits.h` uses `#include_next` to pull in clang's own `<limits.h>` (LLVM,
  Apache-2.0 WITH LLVM-exception). `stddef.h`, `stdint.h`, `stdarg.h` and `stdbool.h` come
  directly from clang's resource directory.

## What is declared, and how it was verified

Output of `python3 runtime/sdk/verify_symbols.py`, run on 2026-12-10 in a fresh E2B sandbox from
the `macbox-darling` template (Darling v0.1.20260608 debs, Python 3.12.3, llvm-18 tools):

```
binaries scanned: 44; exported symbols: 17300; method symbols: 14818
declared: 403 C functions, 71 C data, 112 classes, 1813 ObjC methods/accessors
compat archives: libmacbox_compat_appkit.a, libmacbox_compat_foundation.a; compat method symbols: 155
Darling methods that only log 'unimplemented': 483 (+55 that do so on some path); replaced by compat: 3; declared stubs accepted: 3 (...)
OK (Darling): 2223   compat: 144   cluster/other-class: 29   MISSING: 0   STUB: 0   SHADOW: 0
```

Coverage before and after this round (the verifier is the current one in both rows; "before"
is the `HEAD` SDK checked with `--no-compat`):

| | headers | C functions | C data | classes | ObjC methods/accessors | total | OK (Darling) | compat | cluster | accepted stubs |
|---|---|---|---|---|---|---|---|---|---|---|
| before | 61 | 353 | 22 | 38 | 623 | 1036 | 1022 | 0 | 13 | 1 |
| after | 111 | 403 | 71 | 112 | 1813 | 2399 | 2223 | 144 | 29 | 3 |

The old README reported "OK: 1023, cluster 13" for the same `HEAD` SDK. The current verifier is
stricter: `-[NSApplication activateIgnoringOtherApps:]` now counts as an accepted stub, not OK.

Negative control: with `--no-compat` the same headers report `MISSING: 140, STUB: 3` and exit 1.
These are exactly the compat-provided declarations: 140 compat-only, plus the 3 Darling stubs
compat replaces, plus `observeValueForKeyPath:...`, which then counts as cluster.

How it checks:

- C functions and data are checked against the Mach-O export trie
  (`llvm-objdump --macho --exports-trie`). The trie includes re-exports such as `_memcpy`, which
  resolves to `__platform_memmove`. The binaries are libSystem's `usr/lib/system/*.dylib`,
  libobjc, Foundation, CoreFoundation, AppKit, CoreGraphics, ApplicationServices, QuartzCore,
  CoreText and (new) CFNetwork.
- Classes are checked via `_OBJC_CLASS_$_Name`.
- Methods are checked against the `[+-][Class(Category) sel]` symbols of the declaring class
  or one of its superclasses. The nearest implementation in the chain counts, and a compat
  category on the same class wins over Darling's.
- **cluster**: only a private concrete class implements the method. Private means a name
  starting with `_` or `NSCF`, or containing `Concrete` or `Placeholder`, plus
  `NSAutoCalendar` and `*CheckingResult`. For example, NSNumber's `intValue` is implemented by
  `__NSCFNumber`. If only unrelated *public* classes implement a selector, it is MISSING. That
  is new: it caught `-[NSTableColumn title]`, `-[NSControl controlSize]`, `-[NSString
  unsignedLongLongValue]` and others, which a message to the declared class would not reach.
- **STUB** (new): the verifier disassembles each binary (`llvm-objdump -d`). A method whose body
  is at most 24 instructions and calls `NSUnimplementedMethod()` only logs "... unimplemented
  in ..." and returns 0/nil, although its symbol exists. Darling has 483 such methods; 55 longer
  ones call it only on some path and are not counted. Declaring a stub fails the check unless
  compat replaces it. Three harmless no-ops that nearly every app calls are accepted on
  purpose: `-[NSApplication activateIgnoringOtherApps:]`, `hideOtherApplications:` and
  `unhideAllApplications:`.
- **compat**: implemented by a category or class in the compat archives (`llvm-nm`).
- **SHADOW**: a compat category method on a class whose Darling binary really implements the
  same selector. It fails the check; replacing a STUB is allowed.
- Protocol methods are not checked.
- `--self-test` covers the parser cases that went wrong before: several prototypes on one line,
  the `$INODE64`/`$DARWIN_EXTSN` renames, block-typed properties
  (`@property (copy) void (^completionBlock)(void)`) and macro invocations such as
  `__MACBOX_DISPATCH_DECL(...)`.

Earlier fixes still covered by `--self-test`: an older verifier matched one regex per source
line, so it saw only the first prototype on each line and missed 32 functions in `ctype.h` and
`math.h`. It also checked `_stat` rather than `_stat$INODE64`.

Enum and constant values were compared mechanically with Darling's open-source headers
(darling-cocotron `AppKit/include`, darling-foundation `include`, darling-libdispatch,
darling-corefoundation). The script parses every `enum`/`NS_ENUM`/`NS_OPTIONS`, `static const`
and numeric `#define` on both sides and compares values. Result: 398 identical, 2 different.
- `NSTextAlignmentRight`: Darling's header has an iOS branch first. The SDK keeps the macOS
  value 1, which was there before.
- `NSInformationalRequest`: the SDK now uses Darling's 1 (macOS uses 10).

Values with no Darling header are checked by the tests at run time instead:
- `NSCalendarUnit` and the `NSDateFormatter`/`NSNumberFormatter` styles are defined via
  `kCF*` constants whose header is not in the Darling repositories. `foundation_files` checks
  every declared unit and style against Darling's output.
- The POSIX/libc values were checked earlier against darling-xnu/libc (see Provenance).

Darwin ABI details these headers get right (all were checked against the real binaries):

- On x86_64, `stat`/`fstat`/`lstat`/`opendir`/`readdir`/`fdopendir`/`rewinddir` bind to their
  `$INODE64` symbols (`__asm` labels).
- `fopen`, `fdopen`, `popen` and `realpath` bind to their `$DARWIN_EXTSN` variants.
- `errno` is `(*__error())`, and `stdout` is `__stdoutp`.
- `O_CREAT` is 0x200, `EAGAIN` is 35, `CLOCK_MONOTONIC` is 6, and `SIGUSR1` is 30.
- `sizeof(struct stat)` is 144, and `sizeof(pthread_mutex_t)` is 64.
- On x86_64 `BOOL` is `signed char`.

API that Darling lacks entirely, so it is not declared (and compat does not fake it):

- **`NSURLSession`.** `+[NSURLSession sharedSession]` throws "`+[__NSCFURLSessionConfiguration
  defaultSessionConfiguration]`: unrecognized selector", and no task class implements
  `-resume`. Load data with `+[NSData dataWithContentsOfURL:options:error:]` on a background
  queue; `foundation_async` does this. `NSURLRequest` and `NSURLResponse` are declared.
- **`NSURLComponents` and `NSURLQueryItem`.** Darling implements only the scheme, host and URL
  accessors.
- **View-based `NSTableView`.** There is no `-makeViewWithIdentifier:owner:`, no
  `tableView:viewForTableColumn:row:` support and no `NSTableCellView` behaviour. Use
  cell-based tables (`tableView:objectValueForTableColumn:row:`).
- **Layout.** The visual format language, `NSLayoutGuide` and `safeAreaLayoutGuide` are not
  provided (see the compat limits above).
- **`NSGridView` and `NSVisualEffectView`.** Both are forwarding stubs.
- **Darling stubs**, not declared: `NSView`'s `alphaValue`, `bitmapImageRepForCachingDisplayInRect:`
  and `cacheDisplayInRect:toBitmapImageRep:`; `NSWindow`'s `contentMinSize`/`contentMaxSize`;
  `-[NSImage isValid]`; `-[NSBitmapImageRep colorAtX:y:]`; `-[NSTableView autosaveName]`;
  `-[NSAttributedString boundingRectWithSize:options:]`.
- `+[NSScreen deepestScreen]`, `-[NSScreen backingScaleFactor]`, `-[NSValue getValue:size:]`,
  `+[NSImage imageWithSystemSymbolName:...]` (no SF Symbols), and the
  `-[NSButton contentTintColor]`/`bezelColor` family.

`+[NSButton buttonWithTitle:target:action:]` and `+[NSTextField labelWithString:]` were on this
list; compat now provides them.

Darling bugs in declared API. The sample apps avoid these and say so in comments; the APIs stay
declared because they exist and work in the common case:

- `NSMutableIndexSet` with more than one range: adding an index next to an existing range
  (`{0,2}` + 3) leaves the ranges out of order. After that, `firstIndex`, `lastIndex` and
  `containsIndex:` are wrong. Single-range sets are fine.
- `-[NSString enumerateLinesUsingBlock:]` calls the block once per character.
  `-commonPrefixWithString:options:` returns `@""`.
- `NSJSONWritingSortedKeys` is ignored.
- `NSCalendarIdentifierGregorian` holds the string `"NSCalendarIdentifierGregorian"`, so
  `-initWithCalendarIdentifier:` returns nil. `+currentCalendar` works.
- `-[NSFileManager subpathsOfDirectoryAtPath:error:]` returns bare names, not paths relative
  to the directory. A failed `-removeItemAtPath:error:` reports NSPOSIXErrorDomain/ENOENT, not
  NSCocoaErrorDomain/NSFileNoSuchFileError.
- Cell-based `NSTableView`: with column widths 300/80/70 in a 471-point table, the third
  column's cells are never drawn (the data source is never asked), although its header is.
  With widths 200/80/70 all three are drawn.
- X11 window resize: after `-setContentSize:` makes a shown window larger, the newly
  exposed area is never repainted.
- `+[NSFont boldSystemFontOfSize:]` logs "convertFont:toHaveTrait: failed" and returns the
  regular face.
- Radio buttons that share a superview and action are not grouped. `NSBox` titles are not
  drawn.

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

`BUILD_DIR=$HOME/rt1 bash runtime/tests/darwin-bins/run_tests.sh`. The suite was then run a
second time in the same sandbox with the compat cache warm, with the same result:

```
PASS toolchain:build_version
PASS toolchain:marker_dead_strip
PASS toolchain:two_step_objc
PASS toolchain:load_commands
PASS toolchain:compat_appkit_linked
PASS toolchain:compat_not_for_c
PASS toolchain:bundle_plist
PASS hello (146ms)
PASS files (112ms)
PASS objc_foundation (346ms)
PASS appkit_window (5662ms)
PASS appkit_controls (5424ms)
PASS appkit_layout (4740ms)
PASS appkit_table (5049ms)
PASS foundation_async (850ms)
PASS foundation_collections (201ms)
PASS foundation_files (378ms)
pass=17 fail=0 skip=0
```

Screenshots (distinct colours): appkit_window 317, appkit_controls 492, appkit_layout 253,
appkit_table 575. In the captures, the controls window shows the menu bar, controls, bar chart
and drawn icon. The layout window shows the blue banner, the stacked form and the orange badge
pinned bottom-right. The table window shows sorted rows, the selection and the live-updated
first row.

Negative control: the same `+[NSTextField labelWithString:]` program linked with
`MACBOX_NO_COMPAT=1` dies with "unrecognized selector" (exit 1). Linked normally, it exits 0.
AppKit needs an X display even to create a text field. `examples/darling-notes/NotesApp.m`
also builds unchanged with the new headers and compat
(`mac-cc -fobjc-arc -framework AppKit -framework Foundation`).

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
