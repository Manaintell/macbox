# iPhone apps on Darling: verified state and plan

Status on 2026-12-10. Everything under "Verified" and "What ran" was run in one E2B sandbox:
template `macbox-darling-6g` (Ubuntu 24.04, 4 vCPU, 5940 MB, Darling debs v0.1.20260608 /
package version `0.1.20260609~noble`), sandbox `iwxjclw2hfflyfv0503tr`, killed afterwards.
Darling source: `darlinghq/darling` HEAD `0f49f030b4db8edf0c57275bd3dbe6742f5699bb`
(2026-12-10 13:50 +0100), plus tag `v0.1.20260608` (`e947f0d5`) for SDK headers.
No Apple software (Xcode, CLT, SDK, IPSW) was downloaded or used.

## Result in one paragraph

Darling's own UIKit (new in Darling HEAD, not in any release) builds in **8 s** on Linux with
Ubuntu clang-18 + ld64.lld. Installed into the Darling prefix, it runs an iOS-shaped
Objective-C app on Xvfb: `UIApplicationMain`, delegate, `UIWindow`, `UIViewController`,
`UILabel` and `UIButton`. Two xdotool clicks on the button reached the app's target-action
(`TAP 1`, `TAP 2` in the log), and the label changed to "Taps: 1" and then "Taps: 2" in the
screenshots. One limit matters. Upstream UIKit has **no input path and does not draw
UIButton**. The click and the button drawing work only because of a 60-line extension we
compile into the framework: `uikit-ext/MacboxUIKitInput.m`. 14 of the 19 upstream UIKit tests
pass by our criterion (exit 0 and no line starting with FAIL). A binary tagged as an iOS-simulator app is refused by Darling's dyld. Retagged as Mac
Catalyst, it runs.

## Layout of this directory

| Path | What |
|---|---|
| `scripts/setup_sdk.sh` | shallow clone of Darling `v0.1.20260608` + the 78 submodules its SDK header symlinks point into |
| `scripts/build_uikit.sh` | builds `UIKit.framework` (21 upstream `.m` + `uikit-ext` + `compat`) and app `.m` files into Mach-O x86_64 |
| `scripts/install_uikit.sh` | puts the framework at `/System/iOSSupport/System/Library/Frameworks/UIKit.framework` in the prefix overlay (`~/.darling`), as `runtime/gui/darling-fix-corecrypto.sh` does |
| `scripts/run_uikit_demo.sh` | AppKit baseline, upstream `uikit_hello_window`, then `uikit_tap`. It finds the blue button in the screenshot, clicks it twice, takes screenshots and reads the logs. It uses `runtime/gui/run-gui-app.sh` and `gui-ctl.sh` |
| `scripts/run_upstream_tests.sh` | builds and runs Darling's 19 `tests/src/uikit_*.m` |
| `scripts/simulator_abi_probe.sh` | checks whether Darling's dyld loads an iOS-simulator-shaped binary |
| `uikit-ext/MacboxUIKitInput.m` | UIControl mouse→control events, UIButton drawing (compiled into UIKit) |
| `compat/compat_darling_20260608.{h,m}` | version-skew shim: HEAD UIKit against the June AppKit |
| `apps/uikit_tap.m`, `apps/appkit_win.m` | the test app (pure UIKit/Foundation source) and the AppKit baseline |
| `screenshots/` | PNGs from the run (1280x800 Xvfb root window) |

To reproduce in a `macbox-darling` or `macbox-darling-6g` sandbox, run as `user`:
1. Run `runtime/gui/setup-sandbox.sh`.
2. Run `scripts/setup_sdk.sh`.
3. Clone Darling HEAD sparsely into `~/dhead` and pin it (5 s):
   `git clone -q --filter=blob:none --sparse https://github.com/darlinghq/darling.git ~/dhead && cd ~/dhead && git checkout -q 0f49f030b4db8edf0c57275bd3dbe6742f5699bb && git sparse-checkout set src/frameworks/UIKit tests`.
   The run itself used `--depth 1` at HEAD, which was `0f49f030` at the time.
4. Run `build_uikit.sh ~/dt ~/dhead/src/frameworks/UIKit ~/out apps/*.m ~/dhead/tests/src/uikit_hello_window.m`.
5. Run `install_uikit.sh ~/out/fw/UIKit.framework`.
6. Run `run_uikit_demo.sh ~/out <runtime/gui> ~/shots`.

## Verified facts

### 1. What the installed debs contain for iOS

All paths below are under `/usr/libexec/darling`.

- **No iOS support.** `System/iOSSupport` does not exist. No file or directory matching
  `*UIKit*`, `*SwiftUI*` or `*AttributeGraph*` exists anywhere under `/usr/libexec/darling`.
  `System/Library/Frameworks` has 113 entries (AppKit, Foundation, CoreGraphics, QuartzCore,
  Metal, MetalKit, ...). None of them is UIKit or SwiftUI.
- **No usable Swift runtime.** `usr/lib/swift/` has 44 `libswift*.dylib`, and every one is
  130-132 bytes. They are Git LFS pointer files, not Mach-O.
  - `libswiftCore.dylib` reads `version https://git-lfs.github.com/spec/v1 … size 6718752`.
  - Package: `darling-system` (`dpkg -S`).
  - So the release debs cannot run any Swift binary.
- **Metal→Vulkan exists.** `System/Library/Frameworks/Metal.framework/Versions/A/Metal` is in
  package `darling-cli-devenv-gui-common`.
  - It is 757,448 bytes, fat x86_64+i386, and exports 238 symbols, among them
    `_MTLCreateSystemDefaultDevice` and `_MTLCopyAllDevices`.
  - It links `/usr/lib/darling/libindium.dylib` (same package, 4.19 MB), which links
    `libiridium.dylib`.
  - libindium loads `libvulkan.so.1` itself: its strings include `libvulkan.so.1` and
    `Indium::DynamicVK::vkCreateInstance`.
  - The template has Mesa's Vulkan ICDs, including lavapipe (`/usr/share/vulkan/icd.d/lvp_icd.json`).
  - We did not exercise Metal.
- **No SDK headers.** Only 267 `.h` files are shipped: Python 2.7 (92), Perl 5.28 and 5.18 (153), lzma (14), cups/ppdc (3), PyObjC (2) and one in `usr/include`.
  Darling's own `cc`/`clang`/`swiftc` are stubs that expect Apple's CLT
  (`templates/e2b-darling/README.md`).
- **Releases.** The newest Darling release is still `v0.1.20260608` (published 2026-06-09,
  GitHub releases API). Every UIKit and SwiftUI commit is newer, so no release ships them.

### 2. What Darling's source has (HEAD 0f49f030)

- `.gitmodules` has 170 submodules. The relevant pins:
  - `src/external/OpenSwiftUI` @ `275d02c1`
  - `src/external/swift` (darling-swift) @ `376a7f98`
  - `src/external/metal` @ `77c88c83`
  - `src/external/cocotron` @ `be6c300a`
- **UIKit**: `src/frameworks/UIKit`, 21 `.m` files and 2,109 lines.
  - `CMakeLists.txt` builds it as `add_framework(UIKit IOSSUPPORT … VERSION A)`, 64-bit only,
    depending on Foundation, AppKit, CoreFoundation, CoreGraphics, ImageIO and objc.
  - Wired in by `src/frameworks/CMakeLists.txt:106` `darling_add_unit(fw-UIKit UIKit)`.
  - Installed at `/System/iOSSupport/System/Library/Frameworks/UIKit.framework`, the Mac
    Catalyst location.
  - History: 26 commits, from `22057a4dfc` (2026-11-14, compositional layout values) to
    `e741d008e5` (2026-12-02, UIView geometry, UIControl target-action, UIButton, UIDevice).
  - It is a clean-room implementation, partly adapted from BSD Chameleon (`LICENSE.Chameleon`).
- **UIKit design.** `UIView : NSView` (`include/UIKit/UIView.h:30`, `isFlipped` YES), so UIKit
  renders through Darling's AppKit (Cocotron) on X11. `UIResponder : NSObject`, and the README
  says "`UIView` here is an `NSView`, not a `UIResponder`".
  - `UIControl.m` has target-action bookkeeping and `-sendActionsForControlEvents:`, but no
    `mouseDown:`, `touchesBegan:` or any other input method.
  - `UIButton.m` stores titles and colours per state but has no `drawRect:`. A button is
    therefore its background colour with no title, and cannot be clicked.
- **UIKit tests**: 19 files, `tests/src/uikit_*.m`. `uikit_hello_window.m` is an iOS-shaped
  app with a delegate, window, view controller and one label.
- **SwiftUI.** Commit `7cbc829422` (2026-12-08), "Build SwiftUI from submodules and remove the
  Swift toolchain download", builds `SwiftUI.framework` from submodules: `OpenSwiftUI`,
  `OpenAttributeGraph`, `OpenRenderBox`, `OpenObservation`, `OpenCoreGraphics`, `swift-log` and
  `swift-runtime-headers`. darling-swift's `CMakeLists.txt` has
  `DARLING_BUILD_OPENSWIFTUI=AUTO|ON|OFF` and needs a swift.org Linux toolchain, 6.3 or newer
  (`-DSWIFT_TOOLCHAIN=`).
  - darling-swift `overlays/OpenSwiftUI/README.md` says: "Compiled as one Swift module named
    `SwiftUI`, it exports the mangled names that applications bind". It is installed as
    `/System/Library/Frameworks/SwiftUI.framework/Versions/A/SwiftUI`, and its hosting and
    controls are AppKit (`NSHostingView`, `NSSwitch`, an AppKit `TextField`).
  - It is the **macOS** SwiftUI; the README describes no UIKit hosting.
  - darling-swift `README.md` says the Swift runtime libraries are the unmodified binaries from
    `swift-6.3.3-RELEASE-osx.pkg` (download.swift.org, Apache-2.0), stored with Git LFS. That
    explains the pointer files in the debs.
- **Metal** is built by `src/CMakeLists.txt:771`, `darling_add_unit(gui-cluster external/metal)`,
  under `COMPONENT_dev_gui_common`.

## What ran, measured

| Step | Result |
|---|---|
| sandbox create (`macbox-darling-6g`) | 1.5 s; darlingserver already running from the snapshot; the first `darling shell` did not hang |
| `runtime/gui/setup-sandbox.sh` (xdotool, corecrypto fix) + AppKit demo | window in 3.47 s |
| `setup_sdk.sh`: tag clone (4 s) + 78 shallow submodules | **112 s**, 1.9 GB in the sandbox (not on the Mac); 743 header symlinks were still dangling |
| sparse shallow clone of HEAD (UIKit + tests) | 5 s |
| compile 23 files into UIKit (21 upstream + ext + compat), serial | **6.2 s**, 0 failures |
| link `UIKit.framework` with ld64.lld | 38 ms, 123,480-byte Mach-O x86_64 dylib, no undefined symbols |
| build total (UIKit + 3 apps) | **8 s** |
| upstream `uikit_hello_window` (unmodified source) | window drawn, label shown, `OK: didFinishLaunching…`, timer fired, exited. `screenshots/01-uikit-hello-window.png` |
| `uikit_tap` launch | 390x600 window (the grey window beside it in 02-04 is the AppKit baseline, which `gui-ctl.sh kill` did not stop) with red label and blue "Tap me" button. `screenshots/02-uikit-tap-launched.png` |
| click 1: xdotool at (195,440), the centre of the blue box found in the screenshot (200x80+95+400) | log `uikit_tap: TAP 1 received (sender UIButton)`; label "Taps: 1"; 2054 pixels changed. `03-…png` |
| click 2 | `TAP 2 received`; label "Taps: 2". `04-…png` |
| click outside the button | no TAP line (correct) |
| upstream UIKit tests | **14 / 19 pass** by our criterion. 13 printed a PASS line; `uikit_hello_window` exited 0 after `OK: fixture timer fired` but never printed its final `PASS: UIApplicationMain returned` line |
| AppKit baseline (`apps/appkit_win.m`) | `screenshots/00-appkit-baseline.png` |
| memory | sandbox 590 MB used with Xvfb, the Darling services and two GUI apps; the AppKit app's RSS is 211 MB |

The 45-minute time box for step 2 was not needed. Building UIKit alone is seconds, so the
8 vCPU / 8 GB custom template was not created. This is **not** Darling's CMake build: it
compiles UIKit's sources directly with the same defines and include roots as
`src/CMakeLists.txt`. The compat shim was kept from the earlier pass and was not re-tested
here: nothing was built without it. Its stated reasons (inherited, not re-verified this run):
- the June AppKit has no `-[NSScreen backingScaleFactor]`;
- its headers have no `NSTextAlignment*` spellings.

### The 5 failing upstream tests

Nothing was built without `uikit-ext` or `compat`, so it is not shown that neither caused these.
The 743 dangling header links left by `setup_sdk.sh` are a candidate cause for both build
failures.

| Test | Failure | Cause |
|---|---|---|
| `uikit_graphics_context` | link: undefined `_pthread_cond_wait$UNIX2003` | likely our compile flags select the UNIX2003 symbol variants (a harness issue); not checked |
| `uikit_view_additive` | compile: `CGAffineTransformEqualToTransform` undeclared | likely missing from the June-tag CoreGraphics headers (version skew); not checked |
| `uikit_application_launch` | `FAIL log (will, did) will 1 did 1 now 1` | not investigated |
| `uikit_bitmap_context` | exit 1, no output | not investigated |
| `uikit_window_scene` | `FAIL line 58: WaitUntilKey(keyed)`, then timeout | key window never set without a window manager (likely; not confirmed) |

### iOS-simulator ABI probe (`scripts/simulator_abi_probe.sh`)

We emulated what `xtool dev build --triple x86_64-apple-ios-simulator` would emit, using only
our own binaries: UIKit referenced as `/System/Library/Frameworks/UIKit.framework/UIKit` and
`LC_BUILD_VERSION` platform 7 (IOSSIMULATOR).
- `clang -target x86_64-apple-ios14.0-simulator` compiles `uikit_tap.m` against Darling's
  headers.
- ld64.lld refuses to link a simulator executable against Darling's macOS-platform dylibs ("has
  platform macOS, which is different from target platform iOS Simulator"), and refuses a
  simulator-target object in a macOS link. A real simulator build links against Apple's `.tbd`
  stubs instead. So the linked object is the **macOS-target** compile (the simulator-target
  object was only compiled), linked as macOS, with `LC_BUILD_VERSION` patched afterwards.
- The probe binary references Foundation at `…/Foundation.framework/Versions/C/Foundation`, not
  the flat iOS path `…/Foundation.framework/Foundation` that a real simulator build would use.
  That path should resolve through the framework symlink, but this was not tested.
- With platform 7, Darling's dyld aborts: `dyld: attempt to run simulator program outside
  simulator (DYLD_ROOT_PATH not set)`.
- With `DYLD_ROOT_PATH=/` it gets further, then fails: `Library not loaded:
  /System/Library/Frameworks/UIKit.framework/UIKit … mach-o, but not built for platform iOS-sim`.
  Every dependency would have to carry the simulator platform.
- Retagged to platform 6 (MACCATALYST), with a re-export stub at
  `/System/Library/Frameworks/UIKit.framework/UIKit` pointing to the iOSSupport UIKit, the same
  app **launches and renders**: `screenshots/05-simulator-abi-retagged-catalyst.png`.

## Blockers (current)

1. **UIKit coverage is tiny**: 21 classes and functions in 2.1 k lines. There is no
   `UITableView`, `UINavigationController`, `UIScrollView`, `UITextField`, `UIImageView`,
   `UIStackView`, Auto Layout, `UITouch`/`UIEvent`, `UIScene` delegate lifecycle, storyboards
   or asset catalogs. A real app built against Apple's SDK will hit unbound symbols at launch.
2. **No input in upstream UIKit.** Our extension maps mouse to `UIControl` events only. There
   are no touches, no gestures and no `hitTest:` (section (c)).
3. **Version skew.** HEAD UIKit runs on June debs and needs `compat/`. Two upstream tests fail
   on missing June APIs. A build of Darling HEAD (all frameworks) has not been done here.
4. **Swift**: the debs' Swift runtime is LFS pointers, so no Swift app (and so no xtool app) can
   start on these debs.
5. **Simulator platform tag**: dyld refuses platform 7; a retag or a dyld change is needed (see (a)).
6. **Class hierarchy**: apps compiled against Apple's headers assume `UIView` is a
   `UIResponder`. Here it is an `NSView` (`include/UIKit/UIView.h:30`), so code that relies on
   the UIResponder chain through views (for example `nextResponder` or `touchesBegan:` on a view)
   behaves differently.
7. **SDK for xtool**: xtool's darwin SDK comes from a user-supplied `Xcode.xip`
   (`scripts/extract-sdk.sh`, `docs/research/xtool.md`). macbox never downloads it, so (a)
   always depends on the user providing it.
8. **Fonts**: "San Francisco" is absent, so `convertFont:toHaveTrait: failed` and the bold text
   renders regular. This is cosmetic.

## Plan

Estimates are engineering days for one agent with E2B access. Each step ends in an E2B-verified
artifact, as above.

### (a) UIKit apps built by xtool for x86_64 iOS simulator

1. **Package the runtime (0.5 d).**
   - Add an E2B template variant `macbox-darling-ios` that runs `setup_sdk.sh` and
     `build_uikit.sh` at build time, and installs UIKit both at the iOSSupport path and as the
     `/System/Library/Frameworks/UIKit.framework/UIKit` re-export stub (proven by the probe).
   - Add a `run-ios-app.sh` that accepts a flat iOS `.app`: read `CFBundleExecutable` from the
     top-level `Info.plist`. Today's `run-gui-app.sh` only knows `Contents/MacOS`.
2. **Platform tag (0.5 d retag, or 2-4 d dyld).**
   - Quick path, proven above on our binary: at install, retag `LC_BUILD_VERSION` 7 to 6 in the
     app executable and its embedded frameworks. Retagging invalidates any code signature, but
     xtool builds without `--sign` are unsigned anyway.
   - Clean path: teach Darling's dyld to treat IOSSIMULATOR as Mac Catalyst, and upstream it.
3. **Swift runtime (1-2 d).**
   - Build darling-swift at `376a7f98` in E2B with the swift.org 6.3.3 Linux toolchain, or
     fetch its Git LFS objects. darling-swift's README says those runtime binaries are the
     unmodified `usr/lib/swift/macosx` contents of `swift-6.3.3-RELEASE-osx.pkg` from
     download.swift.org (Apache-2.0 with Runtime Library Exception). The June deb's pointer
     gives 6,718,752 bytes for `libswiftCore`; the size at `376a7f98` was not checked.
   - **Decision for the user:** these are Swift-project binaries, not the Apple SDK, but they
     are built by Apple and ship in a macOS package. Confirm that fetching them in a sandbox fits
     the no-Apple-software rule before doing it.
   - Install them into the prefix and verify a Swift "hello" built by xtool for
     x86_64-apple-ios-simulator, with no UIKit, prints under Darling.
4. **First real xtool app (1 d, needs the user's Xcode.xip in a sandbox).**
   - Run `xtool dev build --triple x86_64-apple-ios-simulator` on a minimal UIKit SwiftPM app.
     The SDK registers that triple (`docs/research/xtool.md` line 27).
   - Then retag, install and run it. Record every missing symbol with
     `DARLING_DYLD_COLLECT_MISSING`, which the darling-swift README describes for SwiftUI. It is
     not checked whether the June dyld supports it.
5. **Symbol-gap tool (1 d).** Compare `llvm-nm -u` of the app (plus chained fixups) with the
   exports of Darling UIKit, Foundation and so on, and print a coverage table. This turns "does
   app X run" into a list of numbers.
6. **Fill UIKit gaps (weeks to months; open-ended).** Use the order the gap tool reports. The
   likely first wave is `UIImageView`, `UIScrollView`, `UITableView` (basic),
   `UINavigationController`, `UITextField` (backed by NSTextField), `UIStackView` and Auto
   Layout anchors (whether Cocotron/AppKit has a constraint solver to reuse was not checked). Work upstream where possible: Darling
   accepts clean-room UIKit (its README's "rung" provenance rules), and duplicating code locally
   is acceptable but drifts.
7. **Drop the skew (2-3 d of compute and fixing).**
   - Build Darling HEAD (all components) in an 8 vCPU / 8 GB E2B template. This is hours of
     build, which is why it was not done in this pass.
   - Ship it in the template, delete `compat/`, and re-run the 19 upstream tests.

### (b) SwiftUI (the OpenSwiftUI ABI question)

What is known from the darling-swift README:
- OpenSwiftUI is compiled as one module named `SwiftUI`, so its mangled names match what apps
  bind for every declaration with the same signature.
- It is hosted on AppKit (`NSHostingView`).
- It installs as `/System/Library/Frameworks/SwiftUI.framework/Versions/A/SwiftUI`. An iOS app's
  `…/SwiftUI.framework/SwiftUI` resolves through the framework symlink, but this is not tested.

What is **not** known (not measured here):
- whether iOS-only API (`UIHostingController`, `UIViewRepresentable`, `UIApplicationDelegateAdaptor`, iOS `App`/`WindowGroup` scene glue) exists at all;
- what fraction of an iOS SwiftUI app's `$s7SwiftUI…` imports the Darling build exports.

Steps:
1. **Build SwiftUI.framework (1-2 d).** Build darling-swift with
   `DARLING_BUILD_OPENSWIFTUI=ON` in an 8 vCPU / 8 GB sandbox. Run its own
   `tests/run_swiftui_smoke.sh` and `run_swiftui_gui.sh` on Xvfb, then a macOS SwiftUI
   `NSHostingView` hello app with a screenshot. This proves the stack on the June debs, or shows
   which newer Darling pins it needs: `prerequisites.cmake` demands darling-foundation#213 and
   darling-corefoundation#97/#128.
2. **ABI measurement (1 d, needs the user's Xcode.xip).**
   - Build a minimal iOS SwiftUI app with xtool for x86_64-apple-ios-simulator.
   - List its SwiftUI imports and the exports of the Darling SwiftUI, and report the
     intersection.
   - Run it retagged, with missing-symbol collection.
   - This answers the ABI question with numbers.
3. **iOS hosting (1-3 weeks).** Implement `UIHostingController` and the iOS `App` entry on Darling
   UIKit. Because a `UIView` is an `NSView` there, the simplest design is a `UIView` that
   embeds OpenSwiftUI's `NSHostingView`. Upstream to darling-swift's OpenSwiftUI fork.

### (c) Touch input mapping

Now (proven): X11 pointer → XTEST (xdotool) → Cocotron `NSEvent` → `-[UIControl mouseDown:/mouseUp:]`
(our extension) → `UIControlEventTouchDown`, then `TouchUpInside` or `TouchUpOutside`.

Plan:
1. **Generalise the extension (1-2 d).** Add `UITouch`, `UIEvent` and
   `-touchesBegan/Moved/Ended/Cancelled:withEvent:` on `UIView` (via a responder bridge, since
   UIView is not a UIResponder upstream), and route `NSEvent` mouse down, drag and up into them,
   with `hitTest:withEvent:` and `pointInside:`. Implement UIControl's tracking
   (`beginTrackingWithTouch:` and the rest) on top, and remove the direct `mouseDown:` category.
   Upstream to Darling as a UIKit PR.
2. **Gestures (2-3 d).** Add `UIGestureRecognizer`, `UITapGestureRecognizer` and
   `UIPanGestureRecognizer` on the touch stream. Swipes are pan gestures with velocity from the
   event timestamps.
3. **Multi-touch (1-2 d).** xdotool has one pointer. Use XInput2 touch events: Xvfb has no
   touchscreen, so use `uinput` or Xvfb with an XI2 test device. A simpler route is a macbox
   control socket inside the app that injects synthetic `UITouch` sets, which is exact and
   deterministic for agents.
4. **Agent API (1 d).** Expose `tap x y`, `swipe x1 y1 x2 y2 ms` and `type text` in the macbox CLI
   and MCP, in iOS points. Map them to X11 coordinates using the window origin from
   `xdotool getwindowgeometry` plus the 22 px title bar seen in the screenshots: the window
   content starts at y = window y + 22. Verify each with a before/after screenshot diff, as
   `run_uikit_demo.sh` does.

## Honesty notes

- The tap works only through `uikit-ext/MacboxUIKitInput.m`, our code compiled into UIKit.
  Upstream UIKit at `0f49f030` cannot receive a click or draw a button title.
- The "simulator app" in the probe is our own binary made to look like one. No xtool or Apple
  SDK build was run.
- `uikit_tap.m` is ours. Upstream's unmodified `uikit_hello_window.m` is the no-extension
  baseline, and it ran.
- Metal→Vulkan, SwiftUI and the Swift runtime were inventoried, not run.
