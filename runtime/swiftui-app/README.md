# SwiftUI counter app on Darling: milestone run

Status: run on 2026-12-10 in two E2B sandboxes. Both were killed afterwards.

**Result: the milestone was reached.** A SwiftUI app ran under Darling + Xvfb in an E2B Linux sandbox:

- The app is `@main App`, `WindowGroup`, `VStack`, two `Text`s, a `Button`, a `@State` counter and `.padding()` (`app/CounterApp.swift`).
- It was compiled on Linux for `x86_64-apple-macos26.0`.
- Three `xdotool` clicks on "Increment" changed the window from "Count: 0" to "Count: 1", "Count: 2" and "Count: 3".
- The app log has one `TAP n` line and one `body count=n` line per click.
- A click on empty window area produced no tap.

There is one condition. It ran on a **Darling HEAD build** (`darlinghq/darling@0f49f030`, built here) installed over the `macbox-darling-6g` template. It did not run on the template's June debs (see "Why Darling HEAD").

## Screenshots and log

| File | What |
|---|---|
| `screenshots/0-launched.png` | 1280x800 Xvfb root. The borderless 500x300 window at +640+101 shows "Hello, World!", "Count: 0" and "Increment" |
| `screenshots/1-after-click-1.png` … `3-after-click-3.png` | after each click: "Count: 1", "Count: 2", "Count: 3" |
| `screenshots/4-click-outside.png` | after a click at window (+20,+20): still "Count: 3" |
| `screenshots/app.log` | the app's stderr. 454 `Stub called: … in NSStringDrawingContext` lines from Darling's AppKit were removed; their count is noted at the end |

The demo script crops the "Count: N" line (200x14) and compares it with the previous screenshot (`compare -metric AE`). It reported 80, 53 and 65 changed pixels for clicks 1, 2 and 3.

The `Button` shows as plain text "Increment", with no bezel. Darling's fork renders `Button` as its label plus a tap gesture (`OpenSwiftUI/0013`, "a tap on the label runs the action"); there is no button style. The window has no title bar because Xvfb runs no window manager.

## What was built and how

The sandboxes, in time order:

| Sandbox | Template | Used for |
|---|---|---|
| build | `macbox-swift63` (`swift:6.3-noble`, Swift 6.3.3, 8 vCPU / 8 GB, 25 GB disk) | cloning and building Darling HEAD with SwiftUI, compiling the app |
| run | `macbox-darling-6g` (Ubuntu 24.04, 4 vCPU / 5.9 GB, June Darling debs) | runtime check on the June debs, then Darling HEAD installed over them, linking and running the app |

### 1. The Swift runtime (no Apple SDK, Xcode, CLT or IPSW)

- **Source.** The macOS Swift runtime (`libswiftCore.dylib`, `libswift_Concurrency.dylib`, …) is the Git LFS content of `darlinghq/darling-swift@376a7f98`, Darling's `src/external/swift` pin. It was fetched with `git lfs pull --include='*.dylib'` (6 s).
- **Provenance and licence.** darling-swift's README says these are the unmodified `usr/lib/swift/macosx` binaries of `swift-6.3.3-RELEASE-osx.pkg` from download.swift.org. It names the pkg's SHA-256 as `ee82e577…cc91d0` and the licence as Apache-2.0 with the Runtime Library Exception; `LICENSE.txt` in that repo is the pkg's copy.
  - What was checked here: the x86_64+arm64 universal `libswiftCore.dylib` has SHA-256 `30b5c17c4605133b01d265bdd5801b9eec43a3a751f0951a49c3dda23c34348a`.
  - What was not checked: the pkg itself was not downloaded, so its hash was not compared.
- **The macOS stdlib module interfaces** (`stdlib-modules/*.swiftmodule/*.swiftinterface`) come from the same pkg and repo. A Linux toolchain has no macOS standard library module, and swiftc needs these to compile for macOS.
- **The Darwin SDK overlays** (`libswiftDarwin`, `libswiftFoundation`, `libswiftObjectiveC`, `libswiftDispatch`, …) are not from Apple. Darling's CMake compiles them from open-source Swift sources.
- **Building the runtime from source was not attempted.** Swift's build system builds the Darwin stdlib only on a Darwin host with Apple's SDK. A cross build from Linux against Darling's SDK is a separate project, so the swift.org binaries were used.
- **Gate check on the June debs.** The runtime was installed into the June prefix, and a C program that `dlopen`s the libraries was built with clang-18 and ld64.lld (`scripts/e2b/` drove it):
  - `libswiftCore`, `libswift_StringProcessing`, `libswiftSynchronization` and `libswiftSwiftOnoneSupport` loaded.
  - `libswift_Concurrency` and `libswiftObservation` failed only because the debs' `libswiftDarwin.dylib` is a Git LFS pointer file.

### 2. Darling HEAD with SwiftUI.framework

The exact steps are in `scripts/build-darling-head.sh`. That script consolidates commands that were run one at a time; it was not re-run end to end as one script.

1. **Clone.** `darlinghq/darling@0f49f030` with `git submodule update --init --depth 1 --jobs 16` (97 s, 6.0 GB). This was followed by the nested submodules of the 7 submodules that have them, which configure needs: openpam's `pam_modules`, metal's `mslc` and `indium`, OpenAttributeGraph's `swift-runtime-headers`, and others. Then `git lfs pull` in `src/external/swift`.
2. **Configure.**

   ```sh
   cmake -G Ninja -DCMAKE_C_COMPILER=clang-18 -DCMAKE_CXX_COMPILER=clang++-18 \
     -DDARLING_ARCHS=x86_64 -DSWIFT_TOOLCHAIN=/usr -DSWIFT_TOOLCHAIN_REQUIRED=ON \
     -DDARLING_BUILD_OPENSWIFTUI=ON -DCMAKE_BUILD_TYPE=Release
   ```

   Configure stopped three times on missing host packages: `xz-utils` (icu), `libxi-dev` (X11 checks) and the nested submodules. A full-build step later needed `libswscale-dev`: CoreAudio's wrapgen `dlopen`s `libswscale.so`. All four are in the script.
3. **`ninja openswiftui`** (6,801 steps). It stopped once in OpenAttributeGraph:
   - The error was `OAGGraph.h:107: use of undeclared identifier 'count'` (`__counted_by__`).
   - The cause: Darling's SDK has no `<ptrcheck.h>`, so `OAG_COUNTED_BY` expands to the real clang attribute. Swift 6.3.3's clang rejects it when the count parameter comes after the pointer.
   - Fix: `patches/OpenAttributeGraph-0001-counted-by-darling-sdk.patch` makes the macro empty. That only drops a bounds annotation; the C symbol is unchanged.
   - With the fix and the milestone patch applied, the rest built. All 896 staged Swift files compiled as the module `SwiftUI` (`-module-abi-name SwiftUI`, library evolution) in under 46 s.
4. **`ninja`** for the rest of Darling (stock components, 23,547 steps in total). Then `DESTDIR=/w/inst ninja install`: 677 MB installed, 184 MB as `darling-head.tgz`.

**Build timings** (8 vCPU, ninja's own runs; the apt installs took about a minute):

| Step | Time |
|---|---|
| clone with submodules | 97 s, plus about 15 s for the nested submodules |
| configure | 12 s |
| `ninja openswiftui`, first run to the OAG error (6,695 / 6,801) | 242 s |
| `ninja openswiftui`, rest (incl. all of SwiftUI) | 46 s |
| `ninja`, rest of Darling | 158 s to the libswscale error + 384 s |
| install + tar | 70 s |
| **total compile** | about 14 min |

The first time-box estimate ("1–2 days to build Darling", `runtime/ios/PLAN.md`) did not hold here: the x86_64-only build took about 14 minutes of compile time.

### 3. The two milestone symbols (ABI-GAP.md work item 2)

`patches/OpenSwiftUI-0001-milestone-Button-WindowGroup.patch` applies to `darlinghq/OpenSwiftUI@275d02c1`.

- **`Button`.** It adds `extension Button where Label == Text { public init(_ titleKey: LocalizedStringKey, action: @escaping () -> Void) }`.
  - Upstream HEAD declares the same initializer `@preconcurrency … @MainActor () -> Void`, which mangles as a plain `() -> ()`.
  - The fork's `Button.init(action:label:)` takes a plain closure, so this one does too.
- **`WindowGroup`.** It adds `@usableFromInline nonisolated init(id: String?, title: Text?, lazyContent: @escaping () -> Content)`, and makes `init(content:)` `@_alwaysEmitIntoClient`, forwarding to it, as Apple's SwiftUI does.
  - This removes the exported `init(content:)` symbol. No sampled Apple-built app imports it (ABI-GAP.md §2.3).

Results, from the built Mach-O (`llvm-nm -gU`, exact mangled names):

- `SwiftUI.framework` exports 68,438 names, 66,232 of them `$s7SwiftUI…`.
- **54 of the 55** symbols of `runtime/swiftui/data/milestone-symbols.tsv` are exported, including both that were missing:
  - `_$s7SwiftUI6ButtonVA2A4TextVRszrlE_6actionACyAEGAA18LocalizedStringKeyV_yyctcfC`
  - `_$s7SwiftUI11WindowGroupV2id5title11lazyContentACyxGSSSg_AA4TextVSgxyctcfC`
- **The one not exported** is `_$s7SwiftUI12SceneBuilderV10buildBlock…`. Apple's `SceneBuilder` is a struct (`V`); OpenSwiftUI's is an enum (`O`), so it exports `…SceneBuilderO10buildBlock…`.
  - ABI-GAP.md counted this as a match because `swift-demangle --compact` prints both as `SwiftUI.SceneBuilder`.
  - An app built with Apple's SDK would fail to bind it. Demangled-name matching hides struct/enum differences like this one. [`data/milestone-check.txt`]
- **The counter app imports 55 `$s7SwiftUI` names, and all 55 are exported.** [`data/app-swiftui-imports.txt`] 44 of them are in the predicted milestone set. The others include `_VStackLayout`, `_PaddingLayout : ViewModifier`, `ModifiedContent : View`, `State.projectedValue`, `App.rendererConfiguration` and `SceneBuilderO.buildBlock`.
- **The linked executable binds both milestone symbols** to `/System/Library/Frameworks/SwiftUI.framework/Versions/A/SwiftUI` (`llvm-objdump --macho --lazy-bind`).

This app was compiled against Darling's module, not Apple's SDK. It proves that Darling's SwiftUI is self-consistent and runs. It does not prove that a binary built by Xcode runs; for example, `SceneBuilderV` above would be missing.

### 4. Compiling the app on Linux for macOS (build sandbox)

`scripts/build-app.sh` uses the same compiler setup as darling-swift's `tests/run_swiftui_gui.sh`:

```sh
swiftc -c -parse-as-library -module-name CounterApp -target x86_64-apple-macosx26.0 \
  -sdk  /w/darling/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk   # Darling's open-source SDK
  -resource-dir /w/build/swift-resource            # the build's resource dir (no Linux module maps)
  -I /w/darling/src/external/swift/stdlib-modules   # swift.org macOS stdlib .swiftinterface files
  -I /w/build/swift-overlay-modules/x86_64          # SwiftUI, Foundation, AppKit, ... modules of this build
  -Xcc -iframework -Xcc <SDK>/System/Library/Frameworks/CoreServices.framework/Frameworks \
  -swift-version 5 @/w/build/src/external/swift/openswiftui-test-flags.rsp -Onone -o CounterApp.o CounterApp.swift
```

- The compiler is the `swift:6.3-noble` image's Linux swiftc 6.3.3.
- `openswiftui-test-flags.rsp` is written by Darling's CMake. It holds the `-Xcc` module maps and defines that the `SwiftUI` module's clang dependencies need.
- The cold compile took about 28 s, mostly building the clang module cache.
- `FileHandle` was not available through Darling's Foundation overlay in this setup, so the app logs with `fputs(…, stderr)`.

### 5. Linking and running (run sandbox)

1. **Install Darling HEAD.** `scripts/install-darling-head.sh <url>` stops darlingserver and fetches `darling-head.tgz`. In this run it was fetched over the build sandbox's E2B port URL (`python3 -m http.server`, serving only the tarball directory, stopped afterwards). Then the script:
   - unpacks it over `/` (`--no-same-owner --no-overwrite-dir`);
   - makes `/usr/bin/darling` setuid root again (the deb does this; a tar install does not);
   - resets the prefix (`~/.darling`).

   `darling shell sw_vers` then reports macOS 26.4 (25E246). The install took 19 s.

   The first attempt of this run unpacked without `--no-same-owner`, which made `/` and `/usr` owned by `user`. It was fixed by hand; the script has the fix.
2. **Link.** `scripts/link-app.sh` links with ubuntu's `ld64.lld` against the installed root:

   ```sh
   ld64.lld -execute -arch x86_64 -platform_version macos 26.0 26.0 -syslibroot /usr/libexec/darling \
     -o CounterApp CounterApp.o -L $R/usr/lib/swift -L $R/usr/lib -F $R/System/Library/Frameworks -ignore_auto_link \
     -lSystem -lobjc -lswiftCore -lswift_Concurrency -lswift_StringProcessing -lswiftSwiftOnoneSupport -lswiftDarwin \
     -lswiftFoundation -lswiftObjectiveC -lswiftDispatch -lswiftCoreFoundation -lswiftCoreGraphics -lswiftAppKit \
     -lswiftCoreText -lswiftUniformTypeIdentifiers -lswiftXPC -framework Combine -framework Symbols -framework SwiftUI
   ```

   The link is two-level with no `-undefined dynamic_lookup`.
   - `-ignore_auto_link` is needed because the object's autolink entry `-lswiftSwiftUI` names no library; SwiftUI is a framework here.
   - The extra overlay libraries are there for their `__swift_FORCE_LOAD_$_swift*` markers.

   The script wraps the result in `Counter.app` (50 KB executable).
3. **Run.** `scripts/run-counter-demo.sh Counter.app <outdir>`:
   - It starts Xvfb `:98` **with MIT-SHM** and runs `darling shell env DISPLAY=:98 DARLING_APPKIT_BACKEND=x11 …/CounterApp`.
   - It finds the window by class, clicks at the window centre + 16 px three times, takes a screenshot after each click, then clicks outside.
   - It prints the log, the pixel diffs and RSS.

**Run measurements** (run sandbox, 4 vCPU / 5.9 GB):

| Metric | Value |
|---|---|
| launch to window mapped | 341 ms (prefix already booted) |
| first `body` evaluation | about 0.35 s after launch (log line; the demo then waits 2 s) |
| click to redraw | within the 1.5 s wait each time |
| app RSS (`mldr` process) | 186 MB |
| darlingserver RSS | 33 MB |
| sandbox memory used (`free -m`) | 539 MB, with Xvfb, the Darling services and the app |

## Why Darling HEAD, not the template's June debs

The first attempt installed only this build's Swift pieces into the June prefix: the runtime, the overlays, SwiftUI, Combine, Symbols and the four Open* dylibs. dyld then stopped at launch on names that only HEAD has:

1. `_OBJC_CLASS_$_OS_dispatch_queue_serial_executor` (libswiftDispatch → HEAD libdispatch);
2. `_NSInlinePresentationIntentAttributeName` (Foundation);
3. CoreAutoLayout;
4. `NSMachPort` (CoreFoundation);
5. `NSCocoaErrorDomain`, which moved from CoreFoundation to Foundation and is bound by Security;
6. with HEAD Security, `_DERAccessDescriptionItemSpecs` through the flat namespace.

Replacing libraries one at a time (a resolver script, not kept) became a chain through libSystem's children, Foundation, CoreFoundation and Security. A full HEAD build was cheaper (about 9 more minutes of compile time), so that was done instead.

So **a SwiftUI app needs Darling HEAD userland**; the June release debs are too old. That matches `prerequisites.cmake`, which requires darling-foundation#213 and darling-corefoundation#97/#128.

## Things that differ from the existing runtime notes

- **MIT-SHM must be on.** `runtime/gui/run-gui-app.sh` starts Xvfb with `-extension MIT-SHM`, because the June debs' Mesa EGL path could not attach to shm. With Darling HEAD it is the reverse:
  - with MIT-SHM disabled, the SwiftUI window is all black (`screenshots` not kept; a 1,143-byte all-black PNG);
  - with MIT-SHM enabled, it renders.

  `run-gui-app.sh` was not changed (this task owns only this directory). It needs a switch before it can run HEAD-based apps.
- **`DARLING_APPKIT_BACKEND=x11`.** darling-swift's GUI tests set it. With it, the window rendered text once MIT-SHM was on. Without it, and with MIT-SHM off, the window was black; the combination without it and with MIT-SHM on was not tried.
- **Process names.** Under HEAD, `ps` shows the app's process as `mldr` with the program path as its argument, so `pkill -x CounterApp` does not find it. The demo matches on the path instead.
- **`runtime/gui/darling-fix-corecrypto.sh`** (a June-deb fix) was not applied on HEAD (`--no-fix`).

## What does not work, or was not verified

- **Not an Xcode-built binary.** As noted in step 3, the app was compiled against Darling's own module. A binary from Apple's SDK would at least hit `SceneBuilderV.buildBlock`, plus the frozen-layout risk of ABI-GAP.md §4, which was not measured.
- **No button styling.** The window size is fixed at 500x300 by `AppKitAppDelegate`'s FIXME. AppKit's `NSStringDrawingContext` logs about 450 "Stub called" lines per run.
- **Coordinate-based click.** The demo clicks a coordinate derived from the window geometry: the centre of a three-line VStack plus 16 px. It does not locate the button by accessibility.
- **The from-source Swift runtime was not attempted** (see 1).
- **The darling-swift tests** (`run_swiftui_smoke.sh`, `run_swiftui_gui.sh`) were not run; the app was run directly.
- **No template exists for this setup.** The HEAD install exists only in the killed sandbox. A `macbox-darling-head` template that bakes in `darling-head.tgz` is the obvious next step.

## Reproduce

With an E2B key in `E2B_API_KEY` (or `~/.e2b/config.json`), `scripts/e2b/run.mjs <name> <cmds-file> [new]` creates or reconnects a named sandbox and runs commands from a file. Commands are separated by `\n---\n`; the prefixes are `@T=secs`, `@R` for root and `@BG` for background. `UPLOAD=` and `DOWNLOAD=` move files. Sandbox IDs go to `ids/`, and `scripts/e2b/kill.mjs all` kills exactly those.

1. **Build sandbox** (`TPL=macbox-swift63`):
   1. Upload `patches/`, `app/CounterApp.swift` and `scripts/build-*.sh`.
   2. Run `build-darling-head.sh <patches dir>` with `@BG`, and poll the log.
   3. Run `build-app.sh CounterApp.swift`.
   4. Serve `/w/out` on port 8000, or download `darling-head.tgz` and `/w/app/CounterApp.o`.
2. **Run sandbox** (`TPL=macbox-darling-6g`):
   1. Run `install-darling-head.sh <tarball url>`.
   2. Upload `CounterApp.o` and run `link-app.sh <dir>`.
   3. Run `run-counter-demo.sh <dir>/Counter.app /tmp/shots`, then download `/tmp/shots`.
3. Run `kill.mjs all`.

## Files

| Path | What |
|---|---|
| `app/CounterApp.swift` | the milestone app (ABI-GAP.md §6) plus stderr log lines |
| `patches/OpenSwiftUI-0001-milestone-Button-WindowGroup.patch` | the two milestone symbols (against `darlinghq/OpenSwiftUI@275d02c1`) |
| `patches/OpenAttributeGraph-0001-counted-by-darling-sdk.patch` | build fix for `OAG_COUNTED_BY` with Darling's SDK |
| `scripts/build-darling-head.sh` | Darling HEAD + SwiftUI build and DESTDIR tarball (build sandbox) |
| `scripts/build-app.sh` | swiftc command for the app (build sandbox) |
| `scripts/install-darling-head.sh` | installs the tarball over the June debs (run sandbox) |
| `scripts/link-app.sh` | ld64.lld link + `.app` bundle (run sandbox) |
| `scripts/run-counter-demo.sh` | launch, 3 clicks, screenshots, log and RSS checks (run sandbox) |
| `scripts/e2b/run.mjs`, `kill.mjs` | E2B driver used for every step |
| `data/milestone-check.txt` | each of the 55 predicted symbols: HAVE/MISS in the built SwiftUI. The second column is ABI-GAP.md's status against the Linux proxy |
| `data/app-swiftui-imports.txt`, `data/app-other-imports.txt` | the compiled app's undefined `$s7SwiftUI` names and the other undefined names |
| `screenshots/` | see above |
