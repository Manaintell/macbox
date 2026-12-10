# Swift side of Foundation for SDK-built apps on Darling

Status: measured on 2026-12-10 in two E2B sandboxes, both killed afterwards. Nothing here was committed by the run.

## Answer first

- **No new Swift Foundation had to be built.** Darling HEAD (`darlinghq/darling@0f49f030`) already compiles the
  Swift Foundation overlay. It is darling-swift's `libswiftFoundation.dylib`, module `Foundation`, built with library
  evolution.
- **HEAD's `Foundation.framework` already re-exports it**, so the `$s10Foundation…` symbols are reachable through
  Foundation's install name, which is where Apple-SDK-built apps bind them. This is the central evidence, from
  `llvm-objdump --macho --dylibs-used` on the installed HEAD Foundation:

  ```
  /System/Library/Frameworks/Foundation.framework/Versions/C/Foundation (compatibility version 300.0.0, current version 1349.0.0)
  /System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation (..., reexport)
  /usr/lib/libobjc.A.dylib (..., reexport)
  /usr/lib/swift/libswiftFoundation.dylib (compatibility version 300.0.0, current version 1349.0.0, reexport)
  ```

  So the Fix-2-style Foundation shim this task planned is not needed on HEAD. It was not used.
- **Symbol coverage for the six Swift corpus apps, with exact mangled names on the two-level namespace path**
  (research/real-apps/e2b/analyze-imports.py against the HEAD install tree):

  | Bound to Foundation | Distinct across the 6 apps | Resolved on HEAD |
  |---|---:|---:|
  | `$s…` Swift symbols | 108 | **98** |
  | all (Swift + Objective-C classes/functions) | 115 | **105** |
  | per-app import entries | 143 | **133** |

research/real-apps/REPORT.md gives 135 for this gap. None of the counts above reproduces that number, and the
difference was not reconciled.

  The 10 that are missing are all async URLSession API, imported only by app 15:
  - `URLSession.data(for:delegate:)` and `data(from:delegate:)`, each with its `Tu` async function pointer;
  - `bytes(from:delegate:)` (with `Tu`);
  - `URLSession.AsyncBytes` (`Ma`, `makeAsyncIterator()`);
  - `_AsyncBytesBuffer.reloadBufferAndNext()` (with `Tu`).

  These postdate the last open-source Darwin overlay, and darling-swift does not have them.
- **The one new artifact is a CoreData re-export shim** (`scripts/build-reexport-shim.sh`, `scripts/install-reexport-shim.sh`):
  - The problem is the same as Foundation's, on a framework HEAD does not fix. App 13 binds
    `NSManagedObjectContext.fetch(_:)` and `count(for:)` to `CoreData.framework`, while Darling has them only in
    `/usr/lib/swift/libswiftCoreData.dylib`.
  - The shim takes CoreData's install name and re-exports both Darling's CoreData (renamed in place to `CoreDat0`)
    and `libswiftCoreData.dylib`.
- **Runtime results on HEAD:**
  - **06 (SwiftPM, Codable, async/await) and 10 (Combine) pass. 07 (Swift AppKit) passes**, with Auto Layout,
    NSStackView and `CGRect.fill` rendering.
  - 13 loads only with the CoreData shim, then fails inside Cocotron CoreData.
  - 15 stops on the 10 async URLSession symbols.
  - 09 stops on SwiftUI symbols (out of scope here).
- **Every result below is on Darling HEAD installed over `macbox-darling-6g`.** The June debs were not retried
  here. runtime/swiftui-app/README.md ("Why Darling HEAD") found that HEAD's Swift overlays, installed into the
  June prefix, need a chain of HEAD userland libraries.
- **The result needs a HEAD configured with a Swift toolchain** (`-DSWIFT_TOOLCHAIN=/usr`, as
  `build-darling-head.sh` does). darling-swift skips its Swift overlays and Combine when no toolchain is found. A
  HEAD build without one, for example a deb build that does not pass the flag, was not checked and may lack
  `libswiftFoundation`, `libswiftCoreData` and Combine.
- **The HEAD tarball used here is gone** (it lived in the killed build sandbox). Reproducing the result means
  rebuilding it.

## Results per corpus app

- Column 1 is cited from research/real-apps/REPORT.md and was not re-measured.
- Columns 2 and 3 were measured here, each in one clean sequence on the same sandbox:
  1. shim uninstalled, all six apps run;
  2. shim installed, all six apps run again.
- "Symbols" counts the app's imports from the libraries named, resolved on the exact mangled name.

| # | App | June debs + Fixes 1-3 (REPORT) | HEAD as built: symbols | HEAD as built: run | HEAD + CoreData shim: run |
|---|---|---|---|---|---|
| 06 | SwiftPM CLI (Codable, async/await, actor) | FAIL: `$s10Foundation11JSONDecoder…` not found | Foundation 75/75 | **PASS 10/10** | **PASS 10/10** |
| 07 | Swift AppKit (NSViewController, Auto Layout) | FAIL: `$s10Foundation12Notification…` | Foundation 7/7, libswiftAppKit 1/1 (`CGRect.fill(using:)`) | **PASS** (window, typing, Greet → `greet count=1 name="Darling"`) | **PASS** |
| 09 | SwiftUI (@Observable, NavigationStack) | FAIL: Combine.framework not found | Combine 16/16, Foundation 8/8, SwiftUI 87/106 | FAIL in dyld: `$s7SwiftUI11WindowGroupV_7content…` | FAIL (same) |
| 10 | Swift Combine + Timer CLI | FAIL: Combine not found | Combine 57/57, Foundation 13/13, CoreFoundation 3/3 | **PASS 7/7** | **PASS 7/7** |
| 13 | Swift Core Data (SQLite) | FAIL: Swift CoreData symbol | Foundation 16/16, CoreData 10/12 | FAIL in dyld: `$sSo22NSManagedObjectContextC8CoreDataE5count…` | loads; `CHECK load-store FAIL`, `store error: … Code=134020`, then uncaught `-[NSPersistentStoreCoordinator _persistentStoreForObjectID:] no persistent stores` |
| 15 | Swift URLSession async/await | FAIL: `$s10Foundation10URLRequest…` | Foundation 14/24, CFNetwork 3/3 | FAIL in dyld: `$s10Foundation17_AsyncBytesBuffer…` | FAIL (same) |

**Summary for these six apps:**
- June debs + Fixes 1-3: 0 pass.
- HEAD as built: 3 pass (06, 07, 10).
- HEAD + CoreData shim: 3 pass, and 13 now runs to its first check.
- Only these six apps were run on HEAD. This is not a corpus-wide HEAD result.

App 09's 19 missing SwiftUI symbols (2 of them weak) are:
- `WindowGroup.init(_: Text, content:)`;
- `SceneBuilderV.buildBlock` (OpenSwiftUI's `SceneBuilder` is an enum, see runtime/swiftui-app);
- `NavigationStack`, `NavigationPath`, `NavigationLink`, `List`;
- `navigationTitle`, `navigationDestination` and `toolbar`;
- `ForEach.create`;
- `Bindable.init(wrappedValue:)`.

The app aborts in dyld before any window, so there is no screenshot. The scripted click for 09 (`act_09`) never ran.

Data:
- `data/resolve-head-stock.tsv`: every import of the six apps with `ok` or `missing`, HEAD as built.
- `data/resolve-head-coredata-shim.tsv`: the same with the shim installed.
- `data/logs/summary-head-stock.tsv`, `data/logs/summary-head-coredata-shim.tsv`: the two clean runs.
- `data/logs/*.log`: app output with Darling's `Stub called` lines removed. These logs, and the app 07 screenshots,
  come from the first runs. For 07 that run already had the CoreData shim installed. The clean sequence gave the
  same verdicts (the two `summary-*.tsv` files).
- dyld reports only the first missing symbol. The counts of 19 (app 09) and 10 (app 15) come from the resolver alone.

### Screenshots (app 07, HEAD with the CoreData shim installed)

| Launched | After typing "Darling" and clicking Greet |
|---|---|
| ![07 launched](screenshots/07-swift-appkit-gui-launched.png) | ![07 after greet](screenshots/07-swift-appkit-gui-after-greet.png) |

The NSStackView rows, the Auto Layout widths, the slider and the custom `GaugeView` (`bounds.fill()` is the AppKit
overlay's `CGRect.fill`) all render. Xvfb runs no window manager, so the window has no title bar.

## What the gaps are, and what was not done

- **App 15, async URLSession (10 symbols).**
  - Not implemented. The app imports `AsyncBytes.makeAsyncIterator()` and the out-of-line
    `_AsyncBytesBuffer.reloadBufferAndNext()`, but no `Iterator.next()`. So the per-byte `next()` is inlined into
    the app and works on `_AsyncBytesBuffer`'s stored fields directly. (This is inferred from the import table;
    the inlined code was not disassembled.) A replacement would have to reproduce Apple's field layout exactly.
  - That layout is not in any open-source code found here: a search of file names in swiftlang/swift-foundation
    and swift-corelibs-foundation found no `AsyncBytes`. File contents were not searched.
  - The only other source is the SDK's `.swiftinterface`, which this work does not use.
  - `data(for:)` and `data(from:)` alone could be written from public API, but the app would still fail to load on
    `bytes(from:)`.
  - HEAD's CFNetwork has an `__NSCFURLSession` implementation (method symbols were seen). No request was made, so
    whether it works is not known.
- **App 13 after the shim.**
  - The observed error is Cocoa error 134020 from `loadPersistentStores`, then "no persistent stores" on insert.
  - The cause was not investigated. It may be Cocotron CoreData's SQLite store support, or the renamed install
    name `CoreDat0`, which is visible in the backtrace; the rename is not ruled out.
- **AppKit overlay (`CGRect.fill`).** Nothing was built for it: HEAD's `libswiftAppKit` already exports
  `(extension in AppKit):CGRect.fill(using:)`, and app 07 draws with it.
- **App 09.** It needs SwiftUI work (runtime/swiftui, runtime/swiftui-app), not Foundation or Combine.
- **Data layout.** The import tables show that apps reach `Data`'s internals directly: direct type metadata for
  `Data` and `Data._Representation`, plus `LargeSlice.ensureUniqueReference()`, `RangeReference`, `Data.Iterator`
  and `__DataStorage`'s initializers and accessors. So the overlay's `Data` layout has to match the one the SDK
  compiled against. App 06's Codable, file and JSON round trips pass. No field-by-field comparison was made.
- **Fix 2 (objc-literals) on HEAD.** The five class symbols exist in HEAD; no literal-using app (03, 12, 14) was run
  on HEAD:
  - `NSConstantArray` and `NSConstantDictionary` in CoreFoundation;
  - `NSConstantIntegerNumber`, `NSConstantDoubleNumber` and `NSConstantFloatNumber`, found one class per `nm` query.

  The Fix 2 shim and the CoreData shim do not touch the same file. A Foundation shim, if one were ever needed,
  would collide with Fix 2's.

## Recipe

### 1. Build Darling HEAD (E2B `macbox-swift63`, 8 vCPU / 8 GB)

- Upload `runtime/swiftui-app/scripts/build-darling-head.sh` and the two patches in `runtime/swiftui-app/patches/`.
  Run `build-darling-head.sh <patch dir>`.
- So "HEAD as built" includes those two OpenSwiftUI/OpenAttributeGraph patches. They touch only SwiftUI and its
  graph library.
- In this run, the full `ninja` stopped once on a parallel-build ordering failure: `ruby/big5.bundle` linked before
  `libcoretls_cfhelpers.dylib` existed. Re-running `ninja -j8` finished it (5,668 more steps), and then the
  script's `DESTDIR=/w/inst ninja install` and `tar` ran.
- Wall time was not measured reliably (the sandbox clock and the local clock disagree). The tarball is 193 MB.

Pins (`git rev-parse` in the build tree):

| Component | Repository | Commit |
|---|---|---|
| Darling | darlinghq/darling | `0f49f030b4db8edf0c57275bd3dbe6742f5699bb` |
| Swift overlays, Combine build rules | darlinghq/darling-swift (`src/external/swift`) | `376a7f98874e66cd352289e37496c6d874814e19` |
| swift-foundation files used by the overlay | darlinghq/swift-foundation (`src/external/swift-foundation`, branch release/6.3) | `d72ae913dc24638420d319df8d6805b8b7f55592` |
| swift-cmark (AttributedString Markdown) | darlinghq/swift-cmark | `924936d0427cb25a61169739a7660230bffa6ea6` |
| Objective-C Foundation | darlinghq/darling-foundation | `2a40b6c8aaa01c6a18985d5c9027ac88a31d088e` |

The overlay is compiled as follows (from the generated `build.ninja`):
- `swiftc -frontend` with `-target x86_64-apple-macosx26.0 -module-name Foundation -enable-library-evolution -parse-as-library`;
- no `-module-abi-name`, because the module name already is `Foundation`;
- linked as `/usr/lib/swift/libswiftFoundation.dylib`.

### 2. Check the symbols (still in the build sandbox)

```sh
# data dir = research/real-apps/data/{imports,otool}/<app>.* for 06 07 09 10 13 15 (made on the Mac by build.sh)
python3 research/real-apps/e2b/analyze-imports.py <data dir> /w/inst/usr/libexec/darling > resolve-head-stock.tsv
```

### 3. Install and run (E2B `macbox-darling-6g`)

```sh
runtime/swiftui-app/scripts/install-darling-head.sh <url of darling-head.tgz>   # 16 s; sw_vers -> 26.4
# CoreData shim (optional; app 13)
F=/System/Library/Frameworks/CoreData.framework/Versions/A
runtime/swift-foundation/scripts/build-reexport-shim.sh /usr/libexec/darling $F/CoreData $F/CoreDat0 \
    /usr/lib/swift/libswiftCoreData.dylib ~/shim/CoreData
runtime/swift-foundation/scripts/install-reexport-shim.sh ~/shim/CoreData $F/CoreData $F/CoreDat0
#   ... uninstall:  install-reexport-shim.sh uninstall $F/CoreData $F/CoreDat0
# corpus binaries in ~/corpus/<app>/, research/real-apps/e2b/httpserver.py in ~/realapps/e2b/
runtime/swift-foundation/scripts/run-swift-apps.sh <phase>          # writes ~/results/<phase>/summary.tsv
```

How the shim is built and installed:
- `build-reexport-shim.sh` needs only `clang-18`, `ld64.lld-18`, `llvm-objdump-18` and python3. It links against the
  installed Darling tree (`-syslibroot`); no Apple SDK file is involved.
- `install-reexport-shim.sh` writes to the prefix's overlay upper layer (`~/.darling`) and runs `darling shutdown`.
  `/usr/libexec/darling` is unchanged. The uninstall path was run once in the clean sequence.

`run-swift-apps.sh` sets up the GUI apps the way HEAD needs them:
- Xvfb **with** MIT-SHM, and `DARLING_APPKIT_BACKEND=x11`;
- the window is found by name;
- the process is killed by path, because HEAD shows apps as `mldr`.

### 4. Corpus binaries

- Apps 06, 07, 09, 10, 13 and 15 were rebuilt on the Mac with `research/real-apps/build.sh` (`ONLY=…`).
- The build ran in a scratch copy, so the repository's `data/` files were not rewritten.
- 06's SwiftPM step ran outside the Seatbelt sandbox, as build.sh documents.
- The rebuilt binaries' `dyld_info -imports` are byte-identical to the committed `research/real-apps/data/imports/*.tsv`.
- Only those six binaries were uploaded to E2B; no Apple SDK file was uploaded.

## Licences of what the result is built from

Nothing below is vendored in this directory. It is built from source inside E2B by Darling's own build.

- **darling-swift `overlays/Foundation`:**
  - apple/swift `release/5.4` `stdlib/public/Darwin/Foundation`, Apache-2.0 with Runtime Library Exception;
  - files from apple/swift-foundation, same licence (`LICENSE-swift-foundation.md`, `NOTICE-swift-foundation.txt`
    in that directory);
  - Darling-written files such as `Locale+Darling.swift` carry the Swift project's Apache-2.0-with-RLE header;
  - swift-cmark is compiled in with hidden visibility (`LICENSE-swift-cmark.txt`: "Copyright (c) 2014, John
    MacFarlane", a BSD-style licence).
- **darling-swift's repository `LICENSE.txt`** is the Swift project's Apache-2.0 text.
- **The main Darling repository** is GPL-3.0 (its `LICENSE` is the GNU GPL version 3 text). darling-swift's CMake files (e.g. `combine.cmake`, "Copyright (C)
  2026 Lubos Dolezel") carry no SPDX tag.
- **This directory's scripts are macbox's own.** `rename-install-name.py` uses the same technique as
  `research/real-apps/fixes/objc-literals`.

## Files

| Path | What |
|---|---|
| `scripts/build-reexport-shim.sh` | builds a code-less shim with a framework's install name that re-exports the renamed framework and a Swift overlay dylib |
| `scripts/install-reexport-shim.sh` | installs / uninstalls such a shim in the Darling prefix's upper layer |
| `scripts/rename-install-name.py` | same-length in-place `LC_ID_DYLIB` rename (thin or fat Mach-O) |
| `scripts/run-swift-apps.sh` | runs the six Swift corpus apps on Darling HEAD with run-corpus.sh's verdicts |
| `data/` | resolution tables and run logs (see above) |
| `screenshots/` | app 07 on HEAD |
