# Real Mac apps on Darling: corpus, results, fixes

Date: 2026-12-10.

- **Built on:** a Mac with Apple's Command Line Tools only (swiftc 6.4, Apple clang 21, macOS SDK 27.0 and 26.5). No Xcode.
- **Run on:** E2B template `macbox-darling-6g` (4 vCPU / 6 GB, Darling v0.1.20260608, package `0.1.20260609~noble`).

Approach "A": every app was written for this study; no third-party project was cloned or built; only the corpus
binaries and macbox's own fix binaries were uploaded (no Apple SDK files, no Apple dylibs from the Mac).

## 1. Summary

**Before any fix, 1 of 16 apps worked** (the C CLI). **After the three fixes in `fixes/`, 5 pass fully**
(01, 03, 05, 11, 12) **and 2 launch and take input** (04, 16).

The Swift runtime fix works: the stdlib-only Swift app passes 12 of 12 checks. It does not, by itself, unlock the
other Swift apps; each stops at the next missing layer: the Swift side of Foundation (6 apps), Combine (2), SwiftUI (2).

**Supported app profile today** (with the fixes installed):
- C programs, and C++ programs that do not use `std::filesystem`.
- Objective-C command-line tools on Foundation: collections, JSON, files, GCD and blocks, timers, plists,
  NSUserDefaults, NSKeyedArchiver - including unmodified binaries using `@[]`, `@{}` and `@42` literals.
- Pure-Swift command-line tools that do not import Foundation.
- Objective-C AppKit apps with frame-based layout: windows, buttons, text fields, menus, NSDocument windows,
  custom `drawRect:` drawing with CoreGraphics.

**Not supported yet:** Swift code importing Foundation/AppKit/SwiftUI, Combine, NSURLSession networking, Core Data's
`NSPersistentContainer`, view-based `NSTableView`, Auto Layout anchors, arm64-only binaries.

## 2. Corpus and results

16 apps in `apps/` plus 5 build variants, all `x86_64-apple-macos13`. `build.sh` writes `data/build-matrix.tsv`,
`data/otool/`, `data/imports/` (dyld_info imports with weak flag) and `data/selectors/` (ObjC messages sent).
CLI apps print `CHECK name ok|FAIL` and `RESULT PASS|FAIL n`. GUI apps pass when the window appears, the screenshot is
not a single colour, and every expected `MACBOX_EVENT` line appears after scripted xdotool input; less = "launches".
Driver: `e2b/run-corpus.sh`.

| # | App | Builds | Before fixes | After fixes | What still blocks it |
|---|---|---|---|---|---|
| 01 | C CLI (files, pthreads) | ok, 13.8 KB | PASS 9/9 | PASS 9/9 | - |
| 02 | C++17 CLI (thread, filesystem, regex) | ok, 137 KB | FAIL: `std::filesystem` symbols missing | FAIL (same) | Darling's `libc++.1.dylib` predates `std::filesystem` (8 symbols) |
| 03 | ObjC Foundation CLI | ok, 31 KB | FAIL: `_OBJC_CLASS_$_NSConstantArray` not found | PASS 22/22 (Fix 2) | - |
| 04 | ObjC AppKit (table, menu) | ok, 39 KB .app | FAIL: no window (exception swallowed) | Launches: window, typing and Add work; table rows empty | Cocotron NSTableView is cell-based only; window needs Fix 3 |
| 05 | Swift, stdlib only | ok, 55 KB | FAIL: `libswiftCore.dylib: file too short` (Git-LFS pointer) | PASS 12/12 (Fix 1) | - |
| 06 | SwiftPM CLI (Codable, async/await, actor) | ok, 135 KB | FAIL: libswiftCore | FAIL: `$s10Foundation11JSONDecoder...` | Swift side of Foundation (72 symbols) |
| 07 | Swift AppKit (NSViewController, Auto Layout) | ok, 52 KB .app | FAIL: libswiftCore | FAIL: `$s10Foundation12Notification...` | Swift Foundation; then anchors, viewDidLoad, windowWithContentViewController:, CGRect.fill |
| 08 | SwiftUI counter | ok, 56 KB (SDK 26.5) | FAIL: SwiftUI.framework not found | FAIL (same) | No SwiftUI in this release (see runtime/swiftui-app for Darling HEAD) |
| 09 | SwiftUI (@Observable, NavigationStack) | ok, 107 KB | FAIL: Combine.framework not found | FAIL (same) | No Combine/SwiftUI; Swift Foundation |
| 10 | Swift Combine + Timer | ok, 56 KB | FAIL: Combine not found | FAIL (same) | No Combine |
| 11 | ObjC CoreGraphics custom drawing | ok, 27 KB .app | Window black: `-[NSGraphicsContext CGContext]` unrecognized | PASS: drawing renders, 2 clicks add 2 dots (Fix 3) | `CGContextDrawLinearGradient` draws nothing |
| 12 | ObjC persistence (plist, defaults, archiver) | ok, 25 KB | FAIL: NSConstantArray | PASS 11/11, 3/3 read back in a 2nd process (Fixes 2+3) | - |
| 13 | Swift Core Data (SQLite) | ok, 48 KB | FAIL: libswiftCore | FAIL: Swift CoreData symbol | Swift CoreData/Foundation layers; no `NSPersistentContainer` |
| 14 | ObjC NSURLSession to a local server | ok, 24 KB | FAIL: NSConstantDictionary | FAIL: `-[NSURLSessionDataTask initWithRequest:completionHandler:]` unrecognized | NSURLSession is a stub (loopback itself works) |
| 15 | Swift URLSession async/await | ok, 83 KB | FAIL: libswiftCore | FAIL: `$s10Foundation10URLRequest...` | Swift Foundation, then NSURLSession |
| 16 | ObjC NSDocument, multi-window | ok, 40 KB .app | FAIL: no window | Launches: 3 windows, typing edits the document | Async save produced no event; empty X window titles |

Build variants: 03/12/14 built with `-fno-constant-ns{array,dictionary,number}-literals` (03 passes without Fix 2);
01 arm64-only: `No supported architecture found in fat binary.`; 01 universal: PASS (Darling runs the x86_64 slice).

| | Before | After all fixes |
|---|---|---|
| Pass | 1 | 5 |
| Launches with partial input | 1 (11, black window) | 2 (04, 16) |
| Fail | 14 | 9 |

Screenshots: `screenshots/` (11 before/after/2-clicks, 04 launched/after-add, 16 launched/after-typing).

## 3. Fixes

### Fix 1: Swift runtime (`fixes/swift-runtime/`)
- **Problem:** all 44 of Darling's `/usr/lib/swift/libswift*.dylib` are ~130-byte Git-LFS pointer files.
- **Runtime:** `fetch-swift-runtime.sh` downloads swift.org's `swift-6.3.3-RELEASE-osx.pkg` inside E2B, checks
  SHA-256 `ee82e57774d6650f94aa06302435d6f44a055b9411698db8ecb85d9a3bcc91d0`, extracts 13 runtime dylibs (x86_64):
  Core, _Concurrency, _StringProcessing, _RegexParser, RegexBuilder, Observation, Synchronization, SwiftOnoneSupport,
  Distributed, _Differentiation, _Builtin_float, _Volatile, Runtime (the recipe darling-swift documents).
- **Overlays:** clean-room macbox overlays built with library evolution: Darwin, ObjectiveC, Dispatch (common API),
  plus 40 empty stubs with the right install names.
- **Install:** `install-swift-runtime.sh` copies the 4.6 MB tarball into `~/.darling/usr/lib/swift` (~2 s; runs
  `darling shutdown`; can be uninstalled).
- **Result:** Swift app 05 passes 12/12.
- **Provenance:** swift.org binaries (Apache-2.0 with Runtime Library Exception), built and signed by Apple,
  downloaded only in E2B, not committed. Building from source was not attempted (needs Darwin C headers/SDK module maps).

### Fix 2: Objective-C constant literals (`fixes/objc-literals/`)
- **Problem:** for macOS 11+ targets Apple clang emits `NSConstantArray`, `NSConstantDictionary`,
  `NSConstant{Integer,Double,Float}Number` objects, classes Darling lacks.
- **Fix:** `ConstantLiterals.m` (macbox code) implements them; built into CoreFoundation/Foundation shims that re-export
  the originals (renamed in place to same-length `CoreFoundatio0`/`Foundatio0`), installed into the prefix overlay.
- **Result:** app 03 goes from load failure to 22/22. Build-side alternative: `-fno-constant-ns*-literals`.
- **Limits:** x86_64 only (i386 processes can no longer load CoreFoundation); install runs `darling shutdown`.

### Fix 3: AppKit/Foundation convenience methods (`fixes/appkit-compat/`)
- `libMacboxCompat.dylib` via `DYLD_INSERT_LIBRARIES` (Darling's loader honours it): ~25 methods from the
  macOS 10.10-10.13 era Cocotron lacks (`buttonWithTitle:target:action:`, `labelWithString:`, `textFieldWithString:`,
  `NSGraphicsContext.CGContext`, `NSTableColumn.title`, `ephemeralSessionConfiguration`, `writeToURL:error:`,
  `unarchivedObjectOfClasses:fromData:error:`, ...), added only when missing. Links only Foundation and patches AppKit
  classes when AppKit loads.
- **Result:** 11 black window -> pass; 04/16 no window -> windows with input; 12 crash -> pass; 14 reaches the next gap.

## 4. Remaining gaps, ranked

| Rank | Gap | Apps | Fix and effort |
|---|---|---|---|
| 1 | **Swift side of Foundation** (135 missing `$s10Foundation...` symbols: Data, URL, Date, UUID, JSONEncoder/Decoder, URLRequest, Notification, bridging, async URLSession) | 6 | swiftlang swift-foundation (Apache-2.0) + bridging, re-exported via a Fix-2-style shim: ~2-4 weeks; or clean-room subset ~1-3 weeks |
| 2 | Cocotron API gaps: view-based NSTableView, Auto Layout anchors/NSStackView, viewDidLoad, windowWithContentViewController:, CG gradients, async NSDocument save | 4 | Extend Fix 3; tables and Auto Layout solver are weeks each |
| 3 | NSURLSession is a stub | 2 | Implement on CFNetwork or curl: ~1-2 weeks |
| 4 | Combine missing (73 symbols) | 2 | A Combine implementation: ~1-2 weeks |
| 5 | SwiftUI missing (167 symbols) | 2 | See runtime/swiftui/ABI-GAP.md; needs ranks 1 and 4 |
| 6 | libc++ too old (8 `std::filesystem` symbols) | 1 | Newer libc++ or shim: ~2-3 days |
| 7 | Core Data `NSPersistentContainer` | 1 | Clean-room container ~2 days |
| 8 | Swift AppKit overlay (`CGRect.fill`) | 1 | Hours, after rank 1 |
| 9 | arm64-only binaries | - | Ship universal/x86_64; check `lipo -archs` at install |

Build-side findings (CLT only): with SDK 27, SwiftUI `@State` is a macro whose plugin ships only with Xcode (app 08
needs SDK 26.5); SwiftPM 6.4 fails inside a restrictive sandbox; CLT has no ibtool/momc/actool, so nibs, storyboards,
`.xcdatamodeld` and asset catalogs are untested here.

## 5. arm64-only builds
An arm64-only binary fails to load; a universal build passes (x86_64 slice). The qemu-aarch64 route can't be evaluated
on this release (no aarch64 loader, no EMULATOR hook in its mldr). Recommendation: ship universal or x86_64 slices.

## 6. Reproduce
```sh
research/real-apps/build.sh $TMPDIR/realapps/out
research/real-apps/fixes/swift-runtime/build-overlays.sh $TMPDIR/realapps/overlays
research/real-apps/fixes/objc-literals/build.sh $TMPDIR/realapps/literals
research/real-apps/fixes/appkit-compat/build.sh $TMPDIR/realapps/compat
# E2B macbox-darling-6g:
~/gui/setup-sandbox.sh
~/realapps/e2b/run-corpus.sh before
~/realapps/fixes/swift-runtime/fetch-swift-runtime.sh ~/overlays ~/swift-runtime-darling-6.3.3.tgz
~/realapps/fixes/swift-runtime/install-swift-runtime.sh ~/swift-runtime-darling-6.3.3.tgz
~/realapps/fixes/objc-literals/install-objc-literals.sh ~/literals
COMPAT=$HOME/compat/libMacboxCompat.dylib ~/realapps/e2b/run-corpus.sh after
```
Notes: `darling shell` is setuid root, so `timeout` can't kill hung apps (run-corpus.sh kills the app process then the
launcher); Cocotron silently swallows exceptions in `applicationDidFinishLaunching:` (use `REALAPPS_TRACE=1`).
