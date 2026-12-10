# runtime/uikit: a scripted UIKit runtime for Linux sandboxes (Darling)

This directory builds Darling's open-source UIKit from source with a macbox extension, installs it
into a Darling prefix, and runs iOS-shaped apps on a headless X display, where they can be clicked,
dragged and screenshotted. Everything here was run in E2B sandboxes: Ubuntu 24.04 with the Darling
`v0.1.20260608` release debs.

No Apple software was downloaded or used: no Xcode, CLT, SDK or IPSW. Darling's own sources and
headers are used, and Apple's compiled nibs on the development Mac were only read in place, to
document the format.

It evolves the one-off proof in `runtime/ios/` (see `runtime/ios/PLAN.md`), which is left unchanged.

**Status, 2026-12-10.**
- **Builds from source:** Darling HEAD `0f49f030` UIKit plus `ext/`, pinned and reproducible.
- **Upstream tests:** 18 of 19 Darling UIKit tests pass. Before this work the count was 14.
- **Input:** real touch semantics from X11 mouse events, with `UIScrollView` drag, wheel and paging.
- **iOS-simulator binaries:** genuine x86_64 iOS-simulator binaries (platform 7) run after a
  test-only retag.
- **Nibs:** NIBArchive nibs and `.storyboardc` bundles that the test generates itself load, with
  their outlets and actions. No Xcode-built iOS nib was available to try (see `NIB.md`).
- **Fonts:** Inter stands in for San Francisco, and bold system text renders bold.

## Layout

| path | what |
|---|---|
| `pins.env`, `submodules.lock` | pinned Darling commits; the 84 submodule SHAs the header tree comes from |
| `build-uikit.sh` | `fetch` (pinned clones), `sdk` (dereferenced header tree), `framework` (UIKit.framework + iOS-path stub) |
| `install-uikit.sh` | installs into the Darling prefix overlay: `/System/iOSSupport/...` + `/System/Library/Frameworks/UIKit.framework/UIKit` stub |
| `build-app.sh` | compiles app `.m` files: Catalyst-style (default) or `--sim` genuine iOS-simulator; `--bundle` makes a flat iOS `.app` |
| `run-uikit-app.sh` | launches an `.app` or binary on Xvfb. It retags simulator binaries on a copy and starts the focus helper |
| `ext/` | the extension compiled into UIKit (below) and its headers `ext/include/UIKit/*.h` |
| `compat/` | version-skew shims: HEAD UIKit on the June AppKit and CoreGraphics |
| `tools/macbox-sim-retag.py` | TEST-BUILD-ONLY: LC_BUILD_VERSION platform 7 (iOS simulator) to 6 (Mac Catalyst), x86_64 slices only |
| `tools/gen-sim-sdk.sh` | `.tbd` stub "iPhoneSimulator SDK" generated from Darling's own dylibs, so ld64.lld can link `-platform_version ios-simulator` |
| `tools/focus-new-windows.sh` | gives X focus to newly mapped windows. There is no WM, and June Cocotron only becomes key on FocusIn |
| `tools/nibarchive.py` | NIBArchive reader/writer (format in `NIB.md`) |
| `tools/uikit-coverage.py` | ranks UIKit API used by sample apps that this UIKit lacks (`COVERAGE.md`) |
| `fonts/` | fontconfig rules and installer: Inter (SIL OFL) for "San Francisco" and the other Apple system font names |
| `apps/` | test apps (`uikit_tap`, `uikit_touch`, `uikit_nib`, `uikit_fonts`, `appkit_win`) |
| `tests/` | `run-upstream-tests.sh`, `touch-e2e.sh`, `sim-e2e.sh`, `nib-e2e.sh`, the nib generator, CG probe, coverage samples |
| `e2b/` | template recipe `macbox-uikit` (`build.mjs`, 2 vCPU / 4 GB) and the acceptance run `verify.mjs` |
| `screenshots/` | proof images (listed at the end) |

## Use

### With the E2B template

`node e2b/build.mjs` builds the `macbox-uikit` template on top of `macbox-darling`. In a sandbox:

```sh
macbox-build-uikit-app --bundle com.example.hello -o ~/Hello my_app.m   # -> ~/Hello.app (Catalyst-style)
macbox-build-uikit-app --sim --bundle com.example.hello -o ~/HelloSim my_app.m   # iOS-simulator binary
macbox-run-uikit-app ~/HelloSim.app       # prints WINDOW_ID=...; retags a copy if needed
/opt/macbox/runtime/gui/gui-ctl.sh screenshot /tmp/s.png
xdotool mousemove 200 300 mousedown 1 mousemove 200 150 mouseup 1    # a drag = touch began/moved/ended
```

### Manually, in any `macbox-darling` sandbox

```sh
runtime/gui/setup-sandbox.sh
runtime/uikit/build-uikit.sh all          # about 3 min, mostly the shallow submodule fetch
runtime/uikit/install-uikit.sh
sudo runtime/uikit/fonts/install-fonts.sh
runtime/uikit/tests/run-upstream-tests.sh; runtime/uikit/tests/touch-e2e.sh; runtime/uikit/tests/sim-e2e.sh; runtime/uikit/tests/nib-e2e.sh
```

**Acceptance run.** `node e2b/verify.mjs` creates a fresh sandbox from `macbox-uikit`, runs the four
test scripts the template installed, downloads the screenshots into `screenshots/`, and kills the
sandbox in a `finally` block.

## The build (item 1)

### Pins and checks

- **Darling HEAD.** `DARLING_UIKIT_COMMIT=0f49f030b4db8edf0c57275bd3dbe6742f5699bb` is checked
  out sparsely: only `src/frameworks/UIKit` and `tests/src`.
- **Darling tag for the headers.** `DARLING_SDK_COMMIT=e947f0d5a3c6bba27e3631d9bf0da2a9840e6894`
  is tag `v0.1.20260608`, so the headers match the installed debs.
- **Verification.** Both checkouts are compared with `git rev-parse HEAD`, and the build aborts on
  a mismatch. The submodule set is compared with `submodules.lock` (84 entries).

### Headers

- **Submodule selection.** Only the submodules that the SDK header symlinks point into are
  initialized. They are found by resolving every dangling link with `readlink -m` and matching it
  to the owning submodule, including nested ones such as
  `IOKitUser/darling/submodules/IOHIDFamily`. This is repeated until a pass resolves nothing new.
- **Rounds.** Round 1 initializes 78 submodules and round 2 initializes 6 more.
- **`sdk` step.** It copies the tree dereferenced into `~/uikit-out/sdk`: 24,198 files, 191 MB. The
  1.9 GB of git checkouts can then be deleted, which the template does.

### Compiler and linker flags

These are Ubuntu `clang-18` (18.1.3) and `ld64.lld`, mirroring darling `src/CMakeLists.txt`:

- **Compile:** `-target x86_64-apple-macos11.0 -nostdinc -isystem <clang resource>/include`,
  `-I sdk/usr/include -I sdk/framework-include -I sdk/framework-private-include`,
  `-DDARLING -D__APPLE__ -D__DYNAMIC__ -D__MACH__ -D_DARWIN_C_SOURCE -D_POSIX_C_SOURCE -DDARWIN`,
  `-DTARGET_OS_MAC=1 -DPLATFORM_MacOSX -fobjc-arc -fblocks -O1 -fno-stack-check -fno-stack-protector`.
- **Link:** `ld64.lld -dylib -arch x86_64 -platform_version macos 11.0 11.0 -syslibroot /usr/libexec/darling`
  `-install_name /System/iOSSupport/System/Library/Frameworks/UIKit.framework/Versions/A/UIKit`
  `-framework Foundation AppKit CoreFoundation CoreGraphics ImageIO -lobjc -lSystem`.
- **Output.** `BUILDINFO` records both commits, the clang version, sha256, size and class count.
  The script fails if UIKit imports any `$UNIX2003` symbol.

### Measured

| step | result |
|---|---|
| full build, 4 vCPU dev sandbox (`macbox-darling-6g`) | 175 s total: fetch 172 s (shallow submodules), sdk copy 0.7 s, compile of 25–26 files in parallel 1.2–1.4 s, link 40–340 ms |
| same build inside the template build, 2 vCPU | fetch 211–226 s, compile 4.1 s; `macbox-uikit` template build 4 min 27 s (`cd e2b && npm install && node build.mjs`, as documented) |
| reproducibility | three template builds (2 vCPU) and the dev build (4 vCPU) produced the **same UIKit sha256** (`4cddb39c0dcebd62...`) |
| UIKit binary | 225,320 bytes, 35 Objective-C classes. Upstream alone was 123,480 bytes, 21 classes |
| template disk | `~/uikit-out` 192 MB (headers, framework, sim SDK); `~/uikit-work` 37 MB (pinned UIKit sources and tests) |
| fresh `macbox-uikit` sandbox | created in 1.2–2.4 s; container already booted; 347 MB used at start |
| test scripts in a fresh sandbox | upstream 23–27 s, touch 17 s, sim 15 s, nib 6.3 s. With the four test apps' processes left over, 249 MB RSS for Xvfb + darlingserver + Darling processes; 674 MB after the README step adds two more apps |

## Acceptance run (fresh template, nothing set up by hand)

`node e2b/verify.mjs`: a new `macbox-uikit` sandbox ran only what the template installed, and the
sandbox was killed in `finally`. Final run (`iwpcqe7okixmdcy6fr8op`), 0 failing steps, 72 s end to
end:

- upstream UIKit tests: 18 of 19 pass;
- `touch-e2e`: 17 of 17;
- `sim-e2e`: 7 of 7, plus chained fixups and the no-stub variant;
- `nib-e2e`: 5 of 5;
- the README quick-start commands run verbatim, through the `/usr/local/bin` symlinks: they build
  `Hello.app` and `HelloSim.app`; the simulator one is retagged and opens its window in 358 ms,
  and the Catalyst-style one opens too.

The screenshots in `screenshots/` (except the two font images) are from this run.

## Upstream UIKit tests (item 2): 18 of 19 pass

There are 19 test files, `tests/src/uikit_*.m` at `0f49f030`, and their sources are not modified.
A test passes when it exits 0 and prints no line starting with `FAIL`, the same criterion as
`runtime/ios`. Before this work, 14 passed.

| test | before | now | what it was, what was done |
|---|---|---|---|
| `uikit_graphics_context` | link error `_pthread_cond_wait$UNIX2003` | **PASS** | Our flags lacked `-DPLATFORM_MacOSX`. Darling's CMake passes it (`src/CMakeLists.txt:110`), and xnu's `sys/cdefs.h` needs it to select `__DARWIN_ONLY_UNIX_CONFORMANCE 1` on x86_64. Without it, every pthread call binds to the i386 `$UNIX2003` names. The flag is added to every build. |
| `uikit_view_additive` | compile error: `CGAffineTransformEqualToTransform` undeclared | **PASS** | There were two problems. (1) The June CoreGraphics neither declares nor exports this public function (checked with `llvm-nm -gU`). `compat/` now declares it in `<UIKit/MacboxCompat.h>` and exports an implementation from UIKit; tests are compiled with `-include UIKit/MacboxCompat.h`. (2) After that it failed at `view.alpha == 1.0`, because June Cocotron's `-[NSView alphaValue]`/`setAlphaValue:` are `NSUnimplementedMethod` stubs that return 0. `compat/` stores the value (default 1.0). This also matters for hit-testing. |
| `uikit_application_launch` | `FAIL log ... now 1` (stays Inactive) | **PASS** | June Cocotron reports activation only from an X11 FocusIn on a window, and its `activateIgnoringOtherApps:` is `NSUnimplementedMethod`. HEAD Cocotron has `_becomeActive`. `compat/` posts Will/DidBecomeActive once, 0.3 s after launch, if no window took focus. Disable with `MACBOX_UIKIT_NO_LAUNCH_ACTIVATION=1`. |
| `uikit_window_scene` | `FAIL line 58: WaitUntilKey(keyed)` | **PASS** | June Cocotron's `-[X11Window makeKey]` is `ensureMapped` plus `XRaiseWindow`. It never requests input focus, and with no window manager there is never a FocusIn, so no window becomes key. `tools/focus-new-windows.sh` does what a WM would: `XSetInputFocus` on each newly mapped window. It does not move or decorate windows. It tracks the previous poll's visible set, because X reuses window IDs across clients, and a first version that remembered all IDs failed for that reason. |
| `uikit_bitmap_context` | exit 1, no output | **still FAIL (crash)** | June Onyx2D cannot create a surface for `kCGImageAlphaNoneSkipFirst`: it logs `O2Surface -init error, return` and returns a context with no surface, and the first `CGContextFillRect` segfaults. `tests/probes/cg_fill_probe.m` shows this with CoreGraphics alone: skip-first formats crash, premultiplied-first and premultiplied-last work. HEAD Cocotron fixed it in `cb8c40c5` ("Onyx2D: write skip-alpha 32-bit surfaces"). UIKit is right to ask for that format (Apple uses it for opaque image contexts, and the test checks it), so this needs a newer CoreGraphics, not a UIKit change. |

**Dangling SDK header symlinks.** The count went from 743 to 54. The remaining 54 are listed in
`sdk-dangling.txt`:
- 34 point into `build/`. These are headers that CMake generates during a full Darling build
  (MIG output, libm and others) and cannot exist in a source checkout.
- 19 belong to the python, ruby and openjdk trees, which are deliberately not fetched (hundreds of
  MB, irrelevant to UIKit), or are links chained through them.
- 1 is the `libobjc.dylib` library link. It is not a header.

The earlier `setup_sdk.sh` missed 4 whole submodule families (DirectoryService, IOStorageFamily,
IONetworkingFamily, architecture; 680 links). Their links are relative to nested paths, so
grepping the link text for `src/external/...` never matched them.

**Ext and compat A/B.** This was run in a `macbox-uikit` sandbox with the upstream suite.
- **Without `ext/`** (`UIKIT_NO_EXT=1`): 18 of 19 pass, the same set. The extension neither causes
  nor fixes any upstream result.
- **Without `compat/`** (`UIKIT_NO_COMPAT=1`): UIKit itself does not compile against the June
  headers. `UIScreen.m:80` hits "no visible @interface for 'NSScreen' declares the selector
  'backingScaleFactor'", and `UILabel.m:30` has `NSTextAlignmentLeft` undeclared. This confirms the
  reasons inherited from `runtime/ios`.

## Touch (item 3)

`ext/MacboxUIKitTouch.m` is compiled into UIKit and replaces the older direct UIControl
`mouseDown:`/`mouseUp:` category.

### How a click becomes touches

- **Event path.** X11 button press, motion and release become Cocotron `NSLeftMouseDown`,
  `NSLeftMouseDragged` and `NSLeftMouseUp`, which reach `-[UIView mouseDown:]`.
- **Hit test.** A UIKit hit test (`-hitTest:withEvent:`, `-pointInside:withEvent:`) honours
  hidden, alpha and `userInteractionEnabled`. Labels default to NO, as in UIKit.
- **Tracking loop.** A single `UITouch` is delivered through
  `touchesBegan`, then `touchesMoved` repeatedly, then `touchesEnded` (or `touchesCancelled`). The
  events come from a tracking loop (`nextEventMatchingMask:`, as AppKit controls do), so a touch
  stays with its view even outside the window.
- **Touch fields.** `UITouch` provides `locationInView:`, `previousLocationInView:`, `phase`,
  `tapCount` (from the click count), `timestamp`, `view` and `window`. `UIEvent` provides
  `allTouches` and `touchesForView:`.

### Responder chain

- **Forwarding.** Default `touches*` forward along the UIKit chain: view, then its view controller
  (if it is a root view), then the superview, up to UIWindow, then UIApplication, then the delegate.
- **Where they are defined.** They are on both `UIView` and `UIResponder`, because upstream's
  UIView is an NSView, not a UIResponder. `-nextResponder` on UIView is deliberately not overridden,
  so AppKit's chain still works.

### Controls

- **Tracking API.** `beginTrackingWithTouch:`, `continueTrackingWithTouch:`,
  `endTrackingWithTouch:`, `cancelTrackingWithEvent:`, `tracking` and `touchInside`.
- **Events sent.** TouchDown, TouchDownRepeat (tapCount > 1), DragInside, DragOutside, DragEnter,
  DragExit, TouchUpInside or TouchUpOutside, TouchCancel, and PrimaryActionTriggered for buttons.
- **Highlight.** The button is highlighted while the touch is inside.

### UIScrollView (new; upstream has none)

- **Offset.** `contentOffset` is `bounds.origin`. `contentSize`, `scrollEnabled`, `pagingEnabled`
  (a swipe snaps to the next or previous page when faster than 300 pt/s), clamping, and
  `setContentOffset:animated:`/`scrollRectToVisible:` without animation are supported.
- **Delegate callbacks.** `scrollViewDidScroll:`, `scrollViewWillBeginDragging:`,
  `scrollViewDidEndDragging:willDecelerate:`, `scrollViewDidEndDecelerating:` (after a page snap)
  and `scrollViewDidEndScrollingAnimation:`.
- **Wheel.** Each notch scrolls 40 pt.
- **`canCancelContentTouches`.** A drag of more than 10 pt that starts on a control inside a scroll
  view sends the control `touchesCancelled` (giving `UIControlEventTouchCancel`) and scrolls
  instead.
- **Not implemented:** deceleration and momentum, rubber-banding, zoom, indicators,
  `delaysContentTouches` timing, and multi-touch. One X pointer means one touch.

### Test: `tests/touch-e2e.sh`, 17 of 17 checks pass

The test uses xdotool `mousedown`, stepped `mousemove`s and `mouseup` (XTEST) on
`apps/uikit_touch.m`.

- **Pad drag.** One began, at least 10 moved (12 seen) and one ended, in that order. Began is
  logged at pad (20,20) and ended at pad (320,140). These are exactly the xdotool points minus the
  window origin and the 22 px title bar, calibrated from a first tap and cross-checked against the
  X window geometry.
- **Button.** A tap gives TouchDown, TouchUpInside and PrimaryActionTriggered. Dragging off the
  button gives DragInside, DragExit and DragOutside, then TouchUpOutside, and no TouchUpInside.
- **Responder chain.** A tap on a plain `UIView` reaches `-[UIViewController touchesBegan/Ended]`.
- **Release outside the window.** A drag off the button released 200 px to the right of the
  window gives TouchUpOutside. The tracking loop still gets the mouse-up (X11's implicit pointer
  grab), and the next tap gives TouchUpInside, so the app does not hang.
- **Scroll view.**
  - A drag starting on a button inside the scroll view gives TouchDown and then TouchCancel, and
    the view scrolls to offset 100.
  - A 200 pt swipe on rows (labels do not take touches) scrolls from offset 100 to 300.
  - Three wheel notches change the screen.
- **Screenshots.** `11-touch-pad-drag.png` (the red trail is the drag path) and
  `12-touch-scrolled.png` (rows 6–12 visible, "offset 300").

## iOS-simulator apps (item 4)

**The problem.** Darling's dyld refuses LC_BUILD_VERSION platform 7: "dyld: attempt to run
simulator program outside simulator (DYLD_ROOT_PATH not set)". With `DYLD_ROOT_PATH` set, it
requires every dependency to be iOS-sim (see `runtime/ios/PLAN.md`).

### The least invasive fix

The fix is `tools/macbox-sim-retag.py`, applied by `run-uikit-app.sh` to a **copy** of the bundle
at launch.

- **What it changes.** It rewrites `LC_BUILD_VERSION` platform 7 to 6 (Mac Catalyst) in x86_64
  slices only, keeping minos and sdk. Old `LC_VERSION_MIN_IPHONEOS` becomes
  `LC_VERSION_MIN_MACOSX` 10.15.
- **Properties.** It is idempotent, `--check` reports whether a retag is needed, and it warns that
  an existing code signature becomes invalid.
- **Why Catalyst.** It is the platform under which a macOS process may load iOS-API frameworks from
  `/System/iOSSupport` together with macOS dylibs. That is exactly how Darling's UIKit is
  installed, and x86_64 iOS-simulator and Catalyst share the ABI.
- **Scope.** This is documented as a transform for test builds only. The clean fix, teaching
  Darling's dyld to treat IOSSIMULATOR like Mac Catalyst, would be an upstream Darling change.

### A genuine simulator binary, built without Apple's SDK

- **Link stubs.** `tools/gen-sim-sdk.sh` writes TAPI v4 `.tbd` stubs tagged `x86_64-ios-simulator`
  with the flat iOS install names (`/System/Library/Frameworks/UIKit.framework/UIKit`, Foundation,
  CoreFoundation, CoreGraphics, `/usr/lib/libobjc.A.dylib`, `/usr/lib/libSystem.B.dylib`). The
  stubs come from `llvm-nm` of Darling's own dylibs and our UIKit.
- **Compile and link.** `build-app.sh --sim` compiles with `--target=x86_64-apple-ios17.0-simulator`
  and links with `ld64.lld -platform_version ios-simulator 17.0 17.0` against those stubs.
- **Result.** The binary carries platform 7, minos and sdk 17.0, and iOS install names. That is the
  shape `xtool dev build --triple x86_64-apple-ios-simulator` produces, except that no Apple SDK
  was involved.

### `tests/sim-e2e.sh`: 7 of 7 checks pass, plus two extra findings

- Before the retag: `abort_with_payload: reason: attempt to run simulator program outside
  simulator`.
- Through `run-uikit-app.sh`: the copy is retagged to platform 6, the original stays at 7, and a
  second retag changes 0 load commands. The window opens in about 480 ms. One click on "Tap me"
  logs `TAP 1 received`: `screenshots/21-sim-app-after-tap.png`.
- **Old-style binaries.** An `ios11.0-simulator` link gets `LC_VERSION_MIN_IPHONEOS` instead of
  `LC_BUILD_VERSION`. The tool rewrites it to `LC_VERSION_MIN_MACOSX` 10.15 (sdk kept) and the app
  opens its window. This was a one-off run, not part of `sim-e2e.sh`.
- **Chained fixups work.** The same app linked with `-fixup_chains` (`LC_DYLD_CHAINED_FIXUPS`, the
  format Xcode emits for iOS 13.4+) also runs under Darling's dyld. The default lld link used
  `LC_DYLD_INFO_ONLY`.
- **The iOS-path stub is not needed.** Without the stub at
  `/System/Library/Frameworks/UIKit.framework/UIKit` (`install-uikit.sh --no-ios-path`), the
  retagged app still finds UIKit. Darling's dyld applies the Mac Catalyst `/System/iOSSupport`
  path prefix to a platform-6 process. The stub is installed anyway because it is harmless.
- Not tested: an xtool or Swift build (there is no Swift runtime in the debs; see PLAN.md), and
  arm64 slices, which the retag tool leaves alone.

## Fonts (item 5)

**Before.** Cocotron asks fontconfig for the family "San Francisco", and so does UIKit's UIFont. It
fell back to DejaVu Sans. On top of that, `+[NSFont boldSystemFontOfSize:]` always failed with
`convertFont:toHaveTrait: failed, San Francisco 2`, so all bold system text rendered regular. See
`screenshots/30-fonts-before-dejavu.png`.

**The fix has two parts.**
- **Fontconfig.** Darling's `libfontconfig.dylib` is a native wrapper over the Linux library, so
  the Linux `/etc/fonts` rules apply. `fonts/99-macbox-apple-system-font.conf` contains aliases
  only. It makes "San Francisco", ".AppleSystemUIFont", "SF Pro", "SF Pro Text"/"Display",
  "SF UI Text"/"Display" and "system-ui" prefer **Inter** (SIL Open Font License 1.1, Ubuntu
  `fonts-inter`), with DejaVu Sans after it. No font claims the San Francisco name:
  `fc-list : family` lists no such family. A first version also appended "San Francisco" to
  Inter's family names at scan time. A test without that rule gave identical output, both the
  `NSFont` names and the screenshot, so it was removed.
- **Bold.** Cocotron looks the bare family name up as a typeface name. `ext/MacboxUIKitFonts.m`
  swizzles `+boldSystemFontOfSize:` to pick the face whose style is "Bold" from the family AppKit
  resolves for the system font. It falls back to the original when there is none. Disable with
  `MACBOX_UIKIT_NO_BOLD_FIX=1`.

**After.** Regular text is Inter and bold is Inter Bold:
`NSFont Inter:style=Bold:slant=0:weight=200:width=100`, with the trace showing
`family San Francisco, 18 faces, bold face Inter:style=Bold...`. See `screenshots/31-fonts-after-inter-bold.png`. The
template installs both parts.

## Nibs and storyboards (extra scope: REA)

See `NIB.md`.
- **The format.** `rea decode-interface-builder` was used on TextEdit, and
  `rea inspect-keyed-archive` correctly refused modern nibs as "a compiled NIBArchive, not a
  Foundation plist archive". Together they established that compiled nibs are the binary
  `NIBArchive` container. It is documented and implemented in `tools/nibarchive.py` (reader and
  writer) and in `ext/MacboxUIKitNib.m` (`UINib`, `UIStoryboard`, `initWithNibName:bundle:`,
  `UIMainStoryboardFile`).
- **The test.** `tests/nib-e2e.sh` generates its own nib and storyboard and passes 5 of 5 checks.
  The checks cover the main storyboard window, the view nib with outlets, a custom-class
  `initWithCoder:` with `awakeFromNib`, and an action fired by a click. See
  `screenshots/41-nib-after-tap.png`.

## Coverage (extra scope: REA)

See `COVERAGE.md`. `rea inspect-native-dispatch-metadata` on the built UIKit found 35 classes and
390 methods. Six typical sample apps reference 42 UIKit classes; 16 are present and 26 are missing.

The missing classes, ranked: `UINavigationController`, `UITableView`, `UITableViewCell`,
`UITextField`, `UITableViewController`, `UIImageView`, `UIScene`, `UICollectionView`, the gesture
recognizers, `UISwitch`, `UISlider`, `UISegmentedControl`, and others.

## Crash diagnosis (extra scope: REA)

`rea inspect-recorded-crash` takes a Linux ELF core. No core could be produced for the
`uikit_bitmap_context` segfault. These were all in place:
- `core_pattern=/tmp/cores/core.%e.%p`;
- `suid_dumpable=2`;
- an unlimited `RLIMIT_CORE`, set through `setpriv`, because `runuser`'s PAM resets it to 0.

Darling's `mldr` turns the SIGSEGV into exit status 1 (the kernel audit log shows `sig=11` for the
app's mldr, the `sh` and the `darling shell`). A crash also takes down the Darling shell that
started it. So the crash was diagnosed by bisection instead:
- an instrumented copy of the test located the crashing statement, `CGContextFillRect`;
- `tests/probes/cg_fill_probe.m` isolated it to CoreGraphics bitmap formats;
- the Cocotron source diff gave the fix (`cb8c40c5`).

`rea inspect-macho` on the built UIKit reports:
- `LC_BUILD_VERSION` MACOS 11.0, sdk 11.0, tool LLD 18.1.3;
- 7 dependencies: Foundation C, CoreFoundation, libobjc, AppKit C, CoreGraphics, ImageIO,
  libSystem;
- 123 exports: 35 `_OBJC_CLASS_$` entries plus 21 C symbols, including `UIApplicationMain`, the
  `UIGraphics*` functions, `UIKeyboard*Notification`, `UINibExternalObjects` and the compat
  `CGAffineTransformEqualToTransform`.

`inspect-native-dispatch-metadata` gave the class and method inventory in `COVERAGE.md`.

**Next step for crashes.** Make mldr dump core (a Darling option or patch), or attach
`rea debug-with-gdb` to the mldr process before the crash.

## What does not work / limits

- **Coverage.** UIKit covers 16 of the 42 classes that typical apps use (`COVERAGE.md`). Navigation,
  tables, text fields, Auto Layout and gesture recognizers are missing. A real App Store app will
  stop at a missing class or selector.
- **CoreGraphics.** `uikit_bitmap_context` crashes on the June CoreGraphics; the opaque
  `UIGraphicsBeginImageContextWithOptions` path is affected. A HEAD Darling build fixes it.
- **Version skew.** `compat/` exists only because UIKit is HEAD while AppKit and CoreGraphics are
  June. A full Darling HEAD build in the template would remove `compat/`, the launch-activation shim
  and probably the focus helper. It was not attempted here: it takes hours of build.
- **Swift.** No Swift apps run, because the debs' Swift runtime is Git LFS pointers (PLAN.md). The
  simulator path is proven with Objective-C only.
- **Touch input.** There is a single pointer, so no multi-touch or pinch, and no momentum
  scrolling.
- **Nib keys.** The UIKit property keys in nibs are a subset, and several encodings are ours. No
  real Xcode-compiled iOS nib was available to check them against (`NIB.md`).
- **No test-build marker yet.** `runtime/sdk` (a clean-room header SDK that another workflow
  uses through `runtime/scripts/mac-cc`) stamps a `MACBOX_TEST_BUILD` marker so that publish tooling
  refuses Darling-linked binaries. `build-app.sh` does not add it yet. It uses Darling's own tag
  headers instead of `runtime/sdk`, because those match the installed binaries. Adding the same
  marker is a next step.
- **Upstream.** Everything in `ext/` is local. It is written against Apple's public documentation
  and could be proposed to Darling's UIKit.

## Next steps

1. Implement `UINavigationController` with `UIBarButtonItem`, and `UITableView` (on `UIScrollView`)
   with `UITableViewCell`. These are the top of `COVERAGE.md`.
2. Implement `UITextField` backed by NSTextField, and add the keyboard notification constants.
3. Add gesture recognizers on the existing `UITouch` stream.
4. Check whether Cocotron has a constraint solver, then add Auto Layout anchors.
5. Build Darling HEAD (AppKit, CoreGraphics) into an 8 vCPU template. Then drop `compat/`, re-run
   the A/B and the 19 tests, and expect `uikit_bitmap_context` to pass.
6. Find a crash-dump route for mldr so that `rea inspect-recorded-crash` applies.
7. Check the nib keys against a real `ibtool` output once a user supplies an Xcode-built app.

## Screenshots

All are 1280x800 Xvfb root windows. Except the two font images, they come from the final
acceptance run (`e2b/verify.mjs` on a fresh `macbox-uikit` sandbox). The font images come from
`apps/uikit_fonts.m` in a dev sandbox: "before" with the font rules removed, "after" with the
aliases-only rules that ship.

| file | shows |
|---|---|
| `10-touch-launched.png` | `apps/uikit_touch.m` at launch: pad, button, plain view, scroll view |
| `11-touch-pad-drag.png` | a 12-step xdotool drag drawn by `touchesMoved` (red trail, green end marker) |
| `12-touch-scrolled.png` | `UIScrollView` after a cancelled-control drag (+100) and a 200 pt swipe: offset 300 |
| `13-touch-wheel.png` | after 3 wheel notches: offset 420 |
| `20-sim-app-launched.png`, `21-sim-app-after-tap.png` | a genuine `ios17.0-simulator` binary, retagged at launch, before and after one tap: "Taps: 1" |
| `30-fonts-before-dejavu.png` | system font falls back to DejaVu Sans; bold renders regular |
| `31-fonts-after-inter-bold.png` | Inter regular and Inter Bold through the alias plus the bold fix |
| `40-nib-storyboard-launched.png`, `41-nib-after-tap.png` | left: window from `Main.storyboardc`; right: `Hello.nib` view, before and after its button's action fired |
| `50-readme-hellosim.png` | the README quick-start commands run verbatim: the simulator build of `uikit_tap.m` |
