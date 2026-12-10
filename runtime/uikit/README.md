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
- **Typical iPhone apps run:** navigation controllers, table views, text fields and text views
  with X11 keyboard input, image views with bundle PNGs, gesture recognizers, Auto Layout with
  stack views, alerts and action sheets, switches, sliders and segmented controls. A sample
  to-do app (`apps/sample_todo`) is driven end to end by xdotool, as a Catalyst-style build and as
  a genuine iOS-simulator build: 27 of 27 checks pass (below).
- **Coverage:** 33 of the 42 UIKit classes that six typical sample apps reference are present
  (16 before); 13 of their 158 selectors are missing (91 before). See `COVERAGE.md`.
- **Upstream tests:** 17 of 19 Darling UIKit tests pass. The one new failure is deliberate:
  `uikit_keyboard_notifications` asserts that `UIKeyboardFrameEndUserInfoKey` is not exported,
  and the extension now exports it, as iOS does (details below).
- **Input:** real touch semantics from X11 mouse events, with `UIScrollView` drag, wheel and paging.
- **iOS-simulator binaries:** genuine x86_64 iOS-simulator binaries (platform 7) run after a
  test-only retag.
- **Nibs:** NIBArchive nibs and `.storyboardc` bundles that the test generates itself load, with
  their outlets and actions. No Xcode-built iOS nib was available to try (see `NIB.md`).
- **Fonts:** Inter stands in for San Francisco, and bold system text renders bold.
- **Test-build marker:** every binary `build-app.sh` links carries `__TEXT,__macbox_test`
  ("MacboxTestBuild=true\n", 21 bytes) and every bundle's Info.plist `MacboxTestBuild=true`.

## Layout

| path | what |
|---|---|
| `pins.env`, `submodules.lock` | pinned Darling commits; the 84 submodule SHAs the header tree comes from |
| `build-uikit.sh` | `fetch` (pinned clones), `sdk` (dereferenced header tree), `framework` (UIKit.framework + iOS-path stub) |
| `install-uikit.sh` | installs into the Darling prefix overlay: `/System/iOSSupport/...` + `/System/Library/Frameworks/UIKit.framework/UIKit` stub |
| `build-app.sh` | compiles app `.m` files: Catalyst-style (default) or `--sim` genuine iOS-simulator; `--bundle` makes a flat iOS `.app` |
| `run-uikit-app.sh` | launches an `.app` or binary on Xvfb. It retags simulator binaries on a copy and starts the focus helper |
| `ext/` | the extension compiled into UIKit (below) and its headers `ext/include/UIKit/*.h`; `MacboxUIKitInternal.h` is shared by the `.m` files and not installed |
| `compat/` | version-skew shims: HEAD UIKit on the June AppKit and CoreGraphics |
| `tools/macbox-sim-retag.py` | TEST-BUILD-ONLY: LC_BUILD_VERSION platform 7 (iOS simulator) to 6 (Mac Catalyst), x86_64 slices only |
| `tools/gen-sim-sdk.sh` | `.tbd` stub "iPhoneSimulator SDK" generated from Darling's own dylibs, so ld64.lld can link `-platform_version ios-simulator` |
| `tools/focus-new-windows.sh` | gives X focus to newly mapped windows. There is no WM, and June Cocotron only becomes key on FocusIn |
| `tools/nibarchive.py` | NIBArchive reader/writer (format in `NIB.md`) |
| `tools/uikit-coverage.py` | ranks UIKit API used by sample apps that this UIKit lacks (`COVERAGE.md`) |
| `fonts/` | fontconfig rules and installer: Inter (SIL OFL) for "San Francisco" and the other Apple system font names |
| `apps/` | test apps: `uikit_tap`, `uikit_touch`, `uikit_nib`, `uikit_fonts`, `appkit_win`, and `uikit_nav`, `uikit_table`, `uikit_text`, `uikit_image`, `uikit_gestures`, `uikit_layout`, `uikit_controls`; `sample_todo/` (the "Todos" sample app and its asset generator) |
| `tests/` | `run-upstream-tests.sh`, `touch-e2e.sh`, `sim-e2e.sh`, `nib-e2e.sh`, `nav-e2e.sh`, `table-e2e.sh`, `text-e2e.sh`, `image-e2e.sh`, `gestures-e2e.sh`, `layout-e2e.sh`, `controls-e2e.sh`, `todo-e2e.sh`, their helpers `lib-e2e.sh` and `make-test-pngs.py`, the nib generator, CG probe, coverage samples |
| `e2b/` | template recipe `macbox-uikit` (`build.mjs`, 2 vCPU / 4 GB) and the acceptance run `verify.mjs` |
| `screenshots/` | proof images (listed at the end) |

## Use

### With the E2B template

`node e2b/build.mjs` builds the `macbox-uikit` template on top of `macbox-darling`. In a sandbox:

```sh
macbox-build-uikit-app --bundle com.example.hello -o ~/Hello my_app.m   # -> ~/Hello.app (Catalyst-style)
macbox-build-uikit-app --bundle com.example.todos --resource assets/ -o ~/Todos TodoApp.m  # PNGs into the bundle
macbox-build-uikit-app --sim --bundle com.example.hello -o ~/HelloSim my_app.m   # iOS-simulator binary
macbox-run-uikit-app ~/HelloSim.app       # prints WINDOW_ID=...; retags a copy if needed
/opt/macbox/runtime/gui/gui-ctl.sh screenshot /tmp/s.png
xdotool mousemove 200 300 mousedown 1 mousemove 200 150 mouseup 1    # a drag = touch began/moved/ended
xdotool type "Hello World"; xdotool key Return                          # keys reach the focused UITextField
```

`macbox-run-uikit-app` makes `[UIScreen mainScreen].bounds` 390x750 points
(`MACBOX_UIKIT_SCREEN=WxH` to change it, `native` for the X screen), so apps that size their
window from the screen get a phone-sized window; its content origin on the X screen is the window
origin plus the title bar (window height minus 750).

Diagnostics: `MACBOX_UIKIT_TRACE=lifecycle,nav,table,text,gesture,layout,image,alert,controls`
(or `all`) prints what the extension does; a crash prints the uncaught exception or the fatal
signal with a backtrace (Darling's `mldr` otherwise exits 1 silently;
`MACBOX_UIKIT_NO_CRASH_REPORT=1` turns that off).

### Manually, in any `macbox-darling` sandbox

```sh
runtime/gui/setup-sandbox.sh
runtime/uikit/build-uikit.sh all          # about 3 min, mostly the shallow submodule fetch
runtime/uikit/install-uikit.sh
sudo runtime/uikit/fonts/install-fonts.sh
runtime/uikit/tests/run-upstream-tests.sh; runtime/uikit/tests/touch-e2e.sh; runtime/uikit/tests/sim-e2e.sh; runtime/uikit/tests/nib-e2e.sh
```

**Acceptance run.** `node e2b/verify.mjs` creates a fresh sandbox from `macbox-uikit`, copies this
checkout into it, rebuilds and installs UIKit there, runs the upstream suite and all twelve e2e
tests, downloads the screenshots into `screenshots/`, and kills the sandbox in a `finally` block
(see "Acceptance run" below).

## Typical iPhone apps (the second `ext/` round)

The first round made input work. This round implements, in `COVERAGE.md` order, the API that the
ranking found missing, as clean-room Objective-C in `ext/` on top of Darling's UIKit and the
extension's `UIScrollView`. Each feature has a test app in `apps/` and an xdotool-driven e2e test
in `tests/`, which check the app's own log lines and screen pixels.

| area | implementation | test app / e2e | checks |
|---|---|---|---|
| update cycle | `MacboxUIKitView.m` | (all) | |
| navigation and lifecycle | `MacboxUIKitNavigation.m`, `MacboxUIKitViewController.m` | `uikit_nav.m` / `nav-e2e.sh` | 18 |
| table views | `MacboxUIKitTable.m` | `uikit_table.m` / `table-e2e.sh` | 19 |
| text input | `MacboxUIKitText.m` | `uikit_text.m` / `text-e2e.sh` | 21 |
| images | `MacboxUIKitImage.m` | `uikit_image.m` / `image-e2e.sh` | 14 |
| gestures | `MacboxUIKitGestures.m` + `MacboxUIKitTouch.m` | `uikit_gestures.m` / `gestures-e2e.sh` | 13 |
| Auto Layout and stack views | `MacboxUIKitLayout.m` | `uikit_layout.m` / `layout-e2e.sh` | 11 |
| alerts and controls | `MacboxUIKitViewController.m`, `MacboxUIKitControls.m` | `uikit_controls.m` / `controls-e2e.sh` | 18 |
| a whole app | all of the above | `sample_todo/TodoApp.m` / `todo-e2e.sh` | 27 |

### The update cycle

Upstream UIKit never lays out on its own: `-setNeedsLayout` only sets a flag, and
`-layoutIfNeeded` is not recursive. The extension adds one pass, coalesced on the next run-loop
turn in the default, tracking and modal modes. It runs per window:
1. solve the Auto Layout constraints;
2. call `-layoutSubviews` top-down on every view that needs it, with the owning controller's
   `-viewWillLayoutSubviews` and `-viewDidLayoutSubviews` around it;
3. repeat while layout moved frames (at most 4 rounds);
4. `-displayIfNeeded`.

Frame-size changes, `hidden`, label text, constraint changes and `setNeedsLayout` schedule it.
Touch, key and presentation handling run it at once, so the screen is current when a handler
returns. `-layoutIfNeeded` runs it synchronously, so the usual
`[UIView animateWithDuration:... animations:^{ c.constant = 80; [view layoutIfNeeded]; }]` works.
Animations apply their final state at once and call the completion on the next turn.

Moving a view now redraws both the old and the new area of its superview; Cocotron did not.
Every UIView records the controller that owns it, so pushed and presented controllers are in the
touch responder chain and receive nil-targeted actions.

### Navigation and the view-controller lifecycle

`UINavigationController`, `UINavigationBar`, `UINavigationItem`, `UIBarItem` and
`UIBarButtonItem` are implemented.
- **Bar.** The bar is 44 points with a back button (a chevron and the previous item's back
  title), left and right items (title, system item, image or custom view), and a centred title or
  `titleView`.
- **Transitions.** Push, pop, `popToViewController:`, `popToRootViewControllerAnimated:` and
  `setViewControllers:animated:` are immediate. Their callbacks follow UIKit's order:
  `viewDidLoad`(new), `viewWillDisappear`(old), `viewWillAppear`(new), `viewDidDisappear`(old),
  `viewDidAppear`(new). The delegate's `willShow` and `didShow`, `willMove`/`didMoveToParentViewController:`
  and `isMovingTo`/`FromParentViewController` are included.
- **Lifecycle.** UIViewController gets the four `animated:` callbacks, which upstream does not
  declare, plus `beginAppearanceTransition:`/`endAppearanceTransition` with forwarding to
  visible children, child containment, `navigationItem`, `editButtonItem` with
  `setEditing:animated:`, and `presentViewController:animated:completion:` /
  `dismissViewControllerAnimated:completion:`.
- **Presentation.** The presented view covers the window's content as a sheet, leaving a dimmed
  strip of the presenter at the top. It stays in the same X window because the focus helper,
  xdotool and screenshots all work on one window.

`nav-e2e.sh` checks the order of every callback during push, back button and `popToRoot`, the
delegate, bar-button target/action, `editButtonItem` and the bar's pixels. Sheet presentation is
exercised by the sample app. Full-screen presentation (`modalPresentationStyle` FullScreen, which
also sends the presenter's disappear callbacks) and `titleView` are implemented but not exercised
by a test.

### Table views

`UITableView` (plain, grouped, insetGrouped), `UITableViewCell` (default, value1, value2 and
subtitle styles, `imageView`, accessories, selection, separators),
`UITableViewHeaderFooterView`, `UITableViewController`, `UIContextualAction` and
`UISwipeActionsConfiguration`, and `UIListContentConfiguration` (mapped onto the default
labels) are implemented. `NSIndexPath` gains `row` and `section`.
- **Cells and reuse.** Only visible rows have cells. Each reuse identifier has its own queue,
  filled by `registerClass:`/`registerNib:` or by the data source's own allocation, and the
  table re-tiles on every scroll.
- **Row heights.** A row's height is `rowHeight`, the delegate's height, or automatic. Automatic
  rows use the estimate until they are first shown, then measure: content laid out with Auto
  Layout goes through `systemLayoutSizeFittingSize:`, and the default styles measure their
  labels.
- **Selection.** A tap highlights the row on touch-down and selects it through
  `willSelect`/`didSelect`; a drag scrolls instead.
- **Editing.** Swiping left reveals the trailing swipe actions, or "Delete" when the data source
  implements `commitEditingStyle:`. Editing mode shows the red delete control.
- **Updates.** Insert and delete for rows and sections, `beginUpdates`/`endUpdates` and
  `performBatchUpdates:` check the new counts as UIKit does. A mismatch raises
  `NSInternalInconsistencyException` with UIKit's "Invalid update: invalid number of rows in
  section..." message. Selection is remapped across updates.

Implemented but not exercised by a test: grouped and insetGrouped styles, value2 cells,
`registerNib:`, `UIListContentConfiguration`, section updates and `performBatchUpdates:`, and
row heights measured through Auto Layout content.

`table-e2e.sh` checks:
- that only visible rows get cells, and that at least 15 dequeues reuse a cell while 35 rows
  scroll by;
- selection, the checkmark from `reloadRowsAtIndexPaths:`, and insert with `scrollToRowAtIndexPath:`;
- swipe to delete, and editing-mode delete;
- the consistency exception.

### Text input

`UITextField` (border styles, placeholder, secure entry, clear button, left and right views,
input traits) and `UITextView` (multi-line, word-wrapped, scrolling to the caret) draw their own
text. They take X11 keys as AppKit `-keyDown:`:
- **Characters.** Printable characters are inserted at the caret. X applies shift, so
  `xdotool type "Hello World"` arrives as typed, and `@` and `.` work too.
- **Editing keys.** BackSpace and Delete delete; Left, Right, Home and End move the caret.
- **Return.** In a field, Return calls `textFieldShouldReturn:` and sends `EditingDidEndOnExit`;
  in a text view it inserts a newline.
- **Tab.** Tab moves to the next text input in reading order; shift+Tab moves back.

Each change goes through `shouldChangeCharactersInRange:` and then sends `EditingChanged` and
`UITextFieldTextDidChangeNotification`.

**First responder.** UIKit's `-becomeFirstResponder` is a request, while AppKit's is the
callback from `-[NSWindow makeFirstResponder:]`. The extension wraps `makeFirstResponder:` to
tell the two apart, so the begin and end delegate calls arrive in UIKit's order without
recursion.

**Keyboard notifications.** There is no on-screen keyboard. `UIKeyboardWill`/`DidShow` and
`Hide` are posted with a zero-height frame at the bottom of the screen. When focus moves from
one field to another, `WillHide` is not posted, and `WillShow`/`DidShow` are posted again for
the new field.

Text fields' left and right views are implemented but not exercised by a test.

`text-e2e.sh` types, deletes, moves the caret, has the delegate refuse past 20 characters,
returns from field to field, tabs, submits a secure field, types two lines in a text view, ends
editing from a tap recognizer and uses the clear button.

### Images

`+[UIImage imageNamed:]` looks in the main bundle for `name`, `name.png`, `@2x` and `@3x`,
taking the scale from the suffix, and caches the result. Also implemented:
- `imageWithContentsOfFile:`, `imageWithData:` (decoded by Darling's ImageIO),
  `UIImageJPEGRepresentation`, and `drawInRect:`/`drawAtPoint:`;
- template rendering with `tintColor`;
- `UIImageView` with every `UIViewContentMode`.

`build-app.sh --resource DIR` copies PNGs into the bundle.

Two quirks of the June CoreGraphics needed workarounds:
- `CGContextDrawImage` draws bottom-up in UIKit's flipped views, so images are drawn through a
  local counter-flip.
- Onyx2D's clip-to-mask and path clips ignore alpha. Tinted images are therefore real tinted
  bitmaps, and `layer.cornerRadius` with `masksToBounds` on an image view is applied to a bitmap.

`view.layer` on a view that is not layer-backed returns a `CALayer` that stores
`cornerRadius`, `borderWidth`/`borderColor`, `masksToBounds`, `backgroundColor` and the shadow
properties. UIView, UILabel, UIButton and UIImageView draw the first four; shadows are stored but
not drawn. `image-e2e.sh` checks each content mode, the `@2x` scale, tinting, the image in a
system button, and a circular photo and a bordered card by pixel.

### Gesture recognizers

`UITapGestureRecognizer` (number of taps), `UILongPressGestureRecognizer`,
`UIPanGestureRecognizer` (translation, `setTranslation:`, velocity),
`UIScreenEdgePanGestureRecognizer`, `UISwipeGestureRecognizer`, and inert pinch and rotation
recognizers are implemented. Pinch and rotation never recognize, because one X pointer is one
touch.
- **Delivery.** Recognizers on the touched view and its ancestors see every phase before the
  view. Once one has begun or recognized with `cancelsTouchesInView`, the view gets
  `touchesCancelled` instead of the rest of the touch.
- **Controls first.** A tap recognizer on an ancestor does not take taps that land on a
  UIControl, as in UIKit, so the "tap the background to dismiss the keyboard" pattern works.
- **Arbitration.** `requireGestureRecognizerToFail:` holds a single tap until the double tap
  fails, 0.35 s after the last tap. Delegate `shouldBegin`, `shouldReceiveTouch` and
  `shouldRecognizeSimultaneously` are honoured.
- **Long press timing.** Long press needs time to pass with no events, but
  `nextEventMatchingMask:untilDate:` only notices its deadline when the run loop wakes up. The
  tracking loop therefore runs a 50 ms tracking-mode timer.

Implemented but not exercised by a test: screen-edge pan, and the delegate methods.

### Auto Layout and UIStackView

The anchor API (`leading`/`trailing`/`left`/`right`/`top`/`bottom`/`width`/`height`/`centerX`/`centerY`/
baselines, constants, multipliers, system spacing) and `NSLayoutConstraint` are implemented,
including `activateConstraints:`, `addConstraint:`, `priority`, a mutable `constant` and a subset
of the visual format language. Also implemented:
- `UILayoutGuide`: custom guides, `safeAreaLayoutGuide`, `layoutMarginsGuide` and
  `readableContentGuide`;
- intrinsic content size with content hugging and compression resistance;
- `systemLayoutSizeFittingSize:`;
- `UIStackView`: horizontal or vertical axis, spacing and custom spacing, the fill, fillEqually,
  fillProportionally, equalSpacing and equalCentering distributions, the fill, leading, center
  and trailing alignments, and `layoutMarginsRelativeArrangement`.

Darling's Foundation already exports stub classes named `NSLayoutConstraint`, `NSLayoutAnchor`
and `NSLayoutDimension`. A second class of the same name would leave which one runs undefined,
so the API is added to those classes as categories with associated state.

**The solver** is a dense incremental simplex in the Cassowary formulation (Badros, Borning and
Stuckey, ACM TOCHI 2001).
- Every participating view or guide has x, y, width and height in window coordinates.
- Frame-based views and the window are pinned by required rows.
- User constraints are rows with error variables weighted by priority (1000 maps to 1e9,
  p < 1000 to 10^(8p/1000)), so a conflict never aborts the solve: the lower priority gives way.
- Stack views generate their own rows, so stacks nest and size to their content.

Implemented but not exercised by a test: the equalSpacing and equalCentering distributions,
`readableContentGuide` and `systemLayoutSizeFittingSize:` on its own.

`layout-e2e.sh` checks the frames the app logs from `viewDidLayoutSubviews` for:
- safe-area, margin and centre constraints, a `0.5` multiplier, and an aspect ratio through
  `2 * height`;
- fillEqually and leading stacks, and hugging in a fill stack;
- the visual format;
- a constant change inside an animation block with `layoutIfNeeded`.

### Alerts and controls

`UIAlertController` (upstream has the model only) is presented in-window:
- **Alert style.** A centred box over a dimmed window: title and message, text fields from
  `addTextFieldWithConfigurationHandler:` (the first one becomes first responder), and actions.
  Two actions sit side by side with Cancel on the left; otherwise they are stacked with Cancel
  last. Destructive actions are red, and the cancel or preferred action is bold.
- **Action sheet style.** A bottom sheet with a separate Cancel button. A tap outside it runs
  Cancel.
- **Handlers.** An action's handler runs after the dismissal.

`UISwitch` (51x31), `UISlider`, `UISegmentedControl`, `UIStepper`, `UIActivityIndicatorView`
(one still frame) and `UIProgressView` are flat iOS-style UIControls. They send
`UIControlEventValueChanged`.

Other additions:
- the system colours (`systemBlueColor`, `labelColor`, `systemGroupedBackgroundColor` and the
  rest, at their light-appearance values);
- `preferredFontForTextStyle:` and `systemFontOfSize:weight:`;
- UILabel `numberOfLines`, word wrap, truncation, alignment and vertical centring (upstream
  ignored `textAlignment`);
- system-style UIButton drawing (tint colour, 15 pt, an image beside the title);
- `NSValue` geometry (`CGRectValue` and friends), `NSStringFromCGRect` and the string parsers;
- no-op feedback generators.

### The sample app: "Todos" (`apps/sample_todo`)

A to-do app written as typical UIKit code (Objective-C, no storyboard):
- **List.** A `UINavigationController` with a `UITableViewController` list. Rows are subtitle
  cells with a priority dot image from the bundle and a checkmark when done. The bar has
  `editButtonItem` and "+", and rows have the trailing swipe actions Delete and Done.
- **Add form.** "+" presents a navigation controller modally with an Auto Layout and
  `UIStackView` form: title and notes fields, a priority segmented control and a "Done already"
  switch. Save is enabled only while the title is non-empty.
- **Detail.** A row opens a detail screen with a Completed switch, a double-tap gesture on the
  title, and "Delete Todo" behind a confirmation `UIAlertController`.

`tests/todo-e2e.sh` drives it with xdotool through the following steps, 27 checks:
1. Add "Water plants" (typed, High priority, done), and check that Save enables.
2. Open it, toggle it with the switch and with a double tap, then go back.
3. Swipe "Buy milk" to Done, then to Delete.
4. Delete "Call mom" from its detail screen through the alert.
5. Delete "Book dentist" in editing mode.
6. Cancel an add.
7. Build the same source with `--sim`. This is a genuine iOS-simulator binary (platform 7) with
   the marker section. Launch it (retagged on a copy), check the list, and open a row.

`build-app.sh --sim` regenerates the simulator `.tbd` stubs whenever UIKit is newer than them.
Without that, a rebuilt UIKit's new classes would not link.

The checks read the model dump the app prints after every change (for example
`LIST 2: [x] Water plants (High) | [ ] Book dentist (Low)`) and the screen's pixels. The app
prints its controls' positions, so the test taps the right place.

### Test-build marker

`build-app.sh` adds the marker that `runtime/sdk/README.md` specifies, unconditionally:
- the Mach-O section `__TEXT,__macbox_test` holding exactly the 21 bytes `MacboxTestBuild=true\n`
  (`-sectcreate` on both the Catalyst-style and the `--sim` link);
- `<key>MacboxTestBuild</key><true/>` in every `--bundle` Info.plist.

`todo-e2e.sh` checks the section bytes and size (`llvm-objdump`, `llvm-size -m` reports 21) and
the plist key, and the README step checks the section in `Hello.app` and the key in
`HelloSim.app`.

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
  `-framework Foundation AppKit CoreFoundation CoreGraphics ImageIO QuartzCore -lobjc -lSystem`.
  QuartzCore is linked since the second round, for the `CALayer` styling category.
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
| second round: `build-uikit.sh framework` in a `macbox-uikit` sandbox (2 vCPU) | 35 source files, about 12 s with install; UIKit 820,744 bytes, 95 Objective-C classes, sha256 `3cdcecb3aa1933fa...`, identical in the dev sandbox and the acceptance sandbox |

## Acceptance run (fresh template, this checkout rebuilt in it)

`node e2b/verify.mjs` creates a new `macbox-uikit` sandbox with metadata `owner=macbox-uikit2` and
copies this checkout's `runtime/uikit` and `runtime/gui` over the template's
`/opt/macbox/runtime`. It rebuilds UIKit from the template's pinned sources with this `ext/`
(`build-uikit.sh framework` and `install-uikit.sh`) and runs every test. It then downloads the
screenshots and kills the sandbox in `finally`. `--no-sync` checks the template as built instead.

Final run (`ico66rmvknecnovsj9tf7`): 0 failing steps, 230 s end to end, sandbox created in 1.0 s.

| step | result | time |
|---|---|---|
| rebuild UIKit + install | sha256 `3cdcecb3aa1933fa...`, 820,744 bytes, 95 classes (the same as the dev sandbox's build) | 12.3 s |
| upstream UIKit tests | 17 of 19 (see below: one deliberate change); the step fails unless exactly `uikit_bitmap_context` and `uikit_keyboard_notifications` fail | 19.8 s |
| `touch-e2e` | 17 of 17 | 17.4 s |
| `sim-e2e` | 7 of 7, plus chained fixups and the no-stub variant | 15.0 s |
| `nib-e2e` | 5 of 5 | 6.3 s |
| `nav-e2e` | 18 of 18 | 11.1 s |
| `table-e2e` | 19 of 19 | 27.2 s |
| `text-e2e` | 21 of 21 | 19.7 s |
| `image-e2e` | 14 of 14 | 5.2 s |
| `gestures-e2e` | 13 of 13 | 16.2 s |
| `layout-e2e` | 11 of 11 | 5.8 s |
| `controls-e2e` | 18 of 18 | 17.7 s |
| `todo-e2e` (the sample app, Catalyst-style and `--sim`) | 27 of 27 | 31.1 s |
| README quick-start, verbatim | `Hello.app` and the retagged `HelloSim.app` open; `llvm-size -m` shows `__macbox_test: 21` in both binaries; both Info.plists have the key | 4.3 s |

Windows open 359–467 ms after launch. With the test apps' processes left over, Xvfb,
darlingserver and the Darling processes use 664 MB RSS; the sandbox has 3.4 GB available.

Before the second round, the same script ran only the four first-round tests against the
template as built (`iwpcqe7okixmdcy6fr8op`, 72 s). The screenshots in `screenshots/` (except the
two font images) are from the final run.

## Upstream UIKit tests (item 2): 17 of 19 pass (18 before the second round)

There are 19 test files, `tests/src/uikit_*.m` at `0f49f030`, and their sources are not modified.
A test passes when it exits 0 and prints no line starting with `FAIL`, the same criterion as
`runtime/ios`. Before the first round, 14 passed; after it, 18.

**The second round changes one result, deliberately.** `uikit_keyboard_notifications` passes all
its checks on the notification names. It now fails on `line 46`:
`dlsym(library, "UIKeyboardFrameEndUserInfoKey") == NULL`. The test asserts that upstream does
not export the keyboard user-info keys. iOS UIKit exports them; apps read the keyboard frame with
them (`02_login_form.m` among the coverage samples) and link against the symbol. The extension
exports `UIKeyboardFrameBeginUserInfoKey`, `UIKeyboardFrameEndUserInfoKey`,
`UIKeyboardAnimationDurationUserInfoKey`, `UIKeyboardAnimationCurveUserInfoKey` and
`UIKeyboardIsLocalUserInfoKey`. Defining them as header macros instead would keep the test green
but break binaries built against Apple's SDK. The other 18 results are unchanged.

| test | before | now | what it was, what was done |
|---|---|---|---|
| `uikit_graphics_context` | link error `_pthread_cond_wait$UNIX2003` | **PASS** | Our flags lacked `-DPLATFORM_MacOSX`. Darling's CMake passes it (`src/CMakeLists.txt:110`), and xnu's `sys/cdefs.h` needs it to select `__DARWIN_ONLY_UNIX_CONFORMANCE 1` on x86_64. Without it, every pthread call binds to the i386 `$UNIX2003` names. The flag is added to every build. |
| `uikit_view_additive` | compile error: `CGAffineTransformEqualToTransform` undeclared | **PASS** | There were two problems. (1) The June CoreGraphics neither declares nor exports this public function (checked with `llvm-nm -gU`). `compat/` now declares it in `<UIKit/MacboxCompat.h>` and exports an implementation from UIKit; tests are compiled with `-include UIKit/MacboxCompat.h`. (2) After that it failed at `view.alpha == 1.0`, because June Cocotron's `-[NSView alphaValue]`/`setAlphaValue:` are `NSUnimplementedMethod` stubs that return 0. `compat/` stores the value (default 1.0). This also matters for hit-testing. |
| `uikit_application_launch` | `FAIL log ... now 1` (stays Inactive) | **PASS** | June Cocotron reports activation only from an X11 FocusIn on a window, and its `activateIgnoringOtherApps:` is `NSUnimplementedMethod`. HEAD Cocotron has `_becomeActive`. `compat/` posts Will/DidBecomeActive once, 0.3 s after launch, if no window took focus. Disable with `MACBOX_UIKIT_NO_LAUNCH_ACTIVATION=1`. |
| `uikit_window_scene` | `FAIL line 58: WaitUntilKey(keyed)` | **PASS** | June Cocotron's `-[X11Window makeKey]` is `ensureMapped` plus `XRaiseWindow`. It never requests input focus, and with no window manager there is never a FocusIn, so no window becomes key. `tools/focus-new-windows.sh` does what a WM would: `XSetInputFocus` on each newly mapped window. It does not move or decorate windows. It tracks the previous poll's visible set, because X reuses window IDs across clients, and a first version that remembered all IDs failed for that reason. |
| `uikit_keyboard_notifications` | PASS | **FAIL (by design, above)** | The extension exports the keyboard user-info keys, which the test asserts are absent. |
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

**Ext and compat A/B.** This was run in a `macbox-uikit` sandbox with the upstream suite, with
the first-round `ext/`.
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
  (since the second round, any controller's view, not only the window's root controller), then the
  controller's superview (or parent or presenting controller), up to UIWindow, then UIApplication,
  then the delegate.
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

See `COVERAGE.md`.
- **Exports.** `rea inspect-native-dispatch-metadata` on the built UIKit finds 95 classes, 29
  categories and 1,604 methods. Before this round it found 35 classes and 390 methods.
- **Samples.** The six typical sample apps reference 42 UIKit classes. 33 are present now, against
  16 before, and the 9 still missing are collection views, scenes and tab bars. Of the 158
  selectors the samples send, 13 are missing, against 91 before.
- **Compile check.** Three of the six unmodified samples compile and link, failing only on
  `main`, which these fragments do not have.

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

Since this round, UIKit installs a crash reporter (`MacboxUIKitView.m`). An uncaught Objective-C
exception prints its name, reason and call stack, and a fatal signal prints a `backtrace()`
before the process dies, so a crashing app is no longer just "exit 1". Disable it with
`MACBOX_UIKIT_NO_CRASH_REPORT=1`.

`rea inspect-macho` on the first-round UIKit reported:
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

- **Coverage.** 33 of the 42 classes that typical apps use are present (`COVERAGE.md`).
  - `UICollectionView`, `UITabBarController`, `UIScene` and its session and delegate,
    `UISearchController`, `UIPageViewController`, `UIDatePicker`/`UIPickerView` and SwiftUI are
    missing.
  - An App Store app that uses them stops at the missing class or selector; the crash reporter
    shows which.
- **No animation.** View animations, navigation pushes and modal presentations apply their final
  state at once (completions still run, on the next run-loop turn). There is no scroll
  deceleration or rubber-banding.
- **One pointer.** One X pointer is one touch, so pinch and rotation recognizers never fire.
- **Text input.**
  - The caret is an insertion point: there is no selection, copy/paste, undo, input method or
    autocorrection.
  - `UITextView` has no rich text, and `attributedText` keeps only the string.
- **Layout.**
  - Constraints are solved in window coordinates with scroll offsets ignored, so constraints
    from a scroll view's content to the scroll view's edges do not set `contentSize`.
  - `safeAreaInsets` is always zero, because the window has no status bar or home indicator.
  - The navigation bar is opaque: content starts below it.
- **Drawing.** The June Onyx2D ignores non-rectangular clips, so `masksToBounds` with a corner
  radius only clips image views (through a bitmap). Layer shadows are stored but not drawn, and
  `view.layer` sublayers are not composited.
- **`view.window`.** It is the AppKit `NSWindow`, since UIView is an NSView upstream; use
  `-macbox_uiWindow` or the app delegate's window. `presentedViewController` and the rest work.
- **CoreGraphics.** `uikit_bitmap_context` crashes on the June CoreGraphics; the opaque
  `UIGraphicsBeginImageContextWithOptions` path is affected. A HEAD Darling build fixes it.
- **Version skew.** `compat/` exists only because UIKit is HEAD while AppKit and CoreGraphics are
  June. A full Darling HEAD build in the template would remove `compat/`, the launch-activation shim
  and probably the focus helper. It was not attempted here: it takes hours of build.
- **Swift.** No Swift apps run, because the debs' Swift runtime is Git LFS pointers (PLAN.md). The
  simulator path is proven with Objective-C only.
- **Nib keys.** The UIKit property keys in nibs are a subset, and several encodings are ours. No
  real Xcode-compiled iOS nib was available to check them against (`NIB.md`).
- **Upstream.** Everything in `ext/` is local. It is written against Apple's public documentation
  and could be proposed to Darling's UIKit.
- **Template.** The `macbox-uikit` template in E2B was not rebuilt with this round, and
  `e2b/build.mjs` was not run on this tree. `verify.mjs` copies this checkout into a fresh
  sandbox and rebuilds UIKit there, which takes 12 s. Run `node e2b/build.mjs` to bake it in.

## Next steps

1. `UICollectionView` with `UICollectionViewFlowLayout`, on the table view's reuse and tiling
   code.
2. The scene lifecycle (`UIWindowSceneDelegate`, `UISceneSession`) and `UITabBarController`.
3. Animations: interpolate frames, alpha and colours over the duration on a run-loop timer, and
   give the navigation controller its slide.
4. Text selection and the pasteboard (`UITextInput`), and scroll-view zoom.
5. Build Darling HEAD (AppKit, CoreGraphics) into an 8 vCPU template. Then drop `compat/` and
   the CoreGraphics workarounds, and re-run the A/B and the 19 tests.
6. Check the nib keys against a real `ibtool` output once a user supplies an Xcode-built app.

## Screenshots

All are 1280x800 Xvfb root windows. For the second-round apps the phone window is the 390x773 rectangle at the left (390x750
content under a 23 px title bar). Except the two font images, they come from the final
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
| `60-nav-root.png` .. `63-nav-back-at-root.png` | `uikit_nav.m`: root with Edit and + bar items; pushed Detail with back chevron "Inbox" and Done; Level 3; back at the root |
| `70-table-launched.png` | `uikit_table.m`: plain section header, subtitle cells (measured 60 pt), disclosure indicators |
| `71-table-scrolled.png`, `72-table-checkmark.png` | scrolled into "Vegetables" (value1 cells); a checkmark set through `reloadRowsAtIndexPaths:` |
| `73-table-inserted.png` .. `77-table-done.png` | insert + `scrollToRowAtIndexPath:`; swipe-revealed Delete; editing mode with delete controls; delete confirmation; done |
| `80-text-launched.png` .. `84-text-cleared.png` | `uikit_text.m`: placeholders; typed text with caret and clear button; secure bullets; two-line text view; cleared field |
| `90-image-modes.png` | `uikit_image.m`: scaleToFill, aspectFit, aspectFill (clipped), center (@2x icon), purple template tint, system button image, avatar, circular photo (`cornerRadius` + `masksToBounds`), bordered rounded card |
| `100-gestures-launched.png` .. `102-gestures-done.png` | `uikit_gestures.m`: tap / long-press / pan / swipe areas; the green square after a pan of (+200,+100) |
| `110-layout.png`, `111-layout-grown.png` | `uikit_layout.m`: anchors, multipliers, fillEqually / leading / fill stacks, visual format footer; after the constant change |
| `120-controls.png` .. `126-controls-after.png` | `uikit_controls.m`: switch, slider, segmented control, stepper, spinner, progress; alert with a destructive action; alert with a text field; action sheet |
| `130-todo-list.png` .. `137-todo-final.png`, `138-todo-sim-detail.png` | the "Todos" sample: list; modal add sheet; filled form; new row with checkmark; detail screen; swipe actions; delete alert; final list; the iOS-simulator build showing a detail screen |
