# Darling backend (`--backend darling`)

The `darling` backend runs macOS command-line and AppKit programs on Linux under
[Darling](https://github.com/darlinghq/darling), on a headless Xvfb display. No Apple hardware,
SDK, Xcode or Command Line Tools are used. The code is in `crates/macbox-darling`; the E2B
sandbox template is in `templates/e2b-darling` (see its README for what the template contains
and how it was measured).

## Pieces

- **Build**: `runtime/scripts/mac-cc` wraps Ubuntu's clang-18 with `--target=x86_64-apple-macos11.0`,
  macbox's own clean-room headers (`runtime/sdk`) and `ld64.lld`, and links against Darling's own
  dylibs and frameworks under `/usr/libexec/darling`. Darling's `cc`/`clang`/`swiftc` are stubs
  that expect Apple's CLT and are not used. `runtime/scripts/mac-bundle` wraps the executable into
  a minimal `.app` (Info.plist + `Contents/MacOS/<exe>`).
- **corecrypto shim**: `runtime/gui/darling-fix-corecrypto.sh` installs a small
  `libcorecrypto.dylib` shim into a prefix; its header explains the missing Security symbols it
  works around. Whether it is required is not settled: on 2026-12-10 the template's prefix had
  no shim (`~/.darling/usr/lib/system` had no corecrypto files), and the AppKit demo
  (`runtime/gui/demo/hello_appkit.m`) still launched, drew its window and took input there through
  macbox. The first-ever-prefix runs below applied the shim before launching.
- **Screenshots and input**: in-process over one X11 connection (`GetImage`, XTEST), with
  ImageMagick `import` and `xdotool` as fallbacks; see [Performance](#performance).
- **Device commands**: each `macbox --backend darling <cmd>` is its own process. State (X display,
  Xvfb pid, per-app client pid, its start time, the app's pid inside Darling, log file) is in
  `$MACBOX_DARLING_STATE`, else `$XDG_RUNTIME_DIR/macbox-darling`, else `/tmp/macbox-darling-<uid>`
  (`state.json`). See `crates/macbox-darling/src/session.rs`.

## The first `darling shell` hang

Darling's launcher starts `darlingserver`, when no container runs, with `fork()` + `execl()` and
no `dup2`/`setsid` (`spawnInitProcess()` in
[src/startup/darling.c at v0.1.20260608, lines 780-820](https://github.com/darlinghq/darling/blob/v0.1.20260608/src/startup/darling.c#L780-L820)).
The daemon therefore inherits the caller's stdout/stderr. Measured in E2B on 2026-12-10: after
`darling shutdown`, `darling shell echo hi | cat` left the launcher exited and `cat` waiting, with
darlingserver's `fd/1` on the same pipe as `cat`'s `fd/0`; `cat` got EOF only after another
`darling shutdown`. A caller that reads the output through a pipe (E2B `commands.run`, `$(...)`,
subprocess pipes) waits for that EOF, which is the "first call hangs for minutes" symptom.

How macbox avoids it:

- `macbox boot` warms Darling with `darling shell /bin/sh -c true` and **all three fds on
  `/dev/null`**, waiting for the process exit. The daemon then holds `/dev/null`.
- `SystemRunner::run` waits for the process exit, not pipe EOF, and drains output for 400 ms only.
- The E2B template also boots the container before its snapshot and installs a
  `/usr/local/bin/darling` shim that boots a stopped container detached (`setsid`, fds on a log
  file) before running the real launcher.

Verified in E2B (2026-12-10, sandboxes `ie680w97rl0ai36bp9f42` and `irt4v0ii74m2vfaay5a55`) with
the container stopped, the prefix moved away (a first-ever prefix) and `PATH=/usr/bin:/bin`, so the
shim was **not** used: `macbox --backend darling --json boot` returned through the `commands.run`
pipe in 3.76 s and 3.08 s, created `~/.darling` (24 MB), and darlingserver's `fd/0,1,2` were all
`/dev/null`. The fd measurement above was in sandbox `ihaz0oqitrztpwljr9ctr`.

## Installing bundles safely

`install` copies the `.app` (or a `.zip` after validating its entry names) into the prefix's
`/Applications`. Symlinks are kept only if relative and, resolved **on disk** (following links
already in the bundle), they point to an existing path inside the bundle. A purely textual check
is not enough: with `a -> .`, the link `leak -> a/a/a/../secret` looks like `a/a/secret` but reaches
the bundle's parent directory. Absolute, escaping, dangling and looping links, devices and fifos
are refused. Tested by `bundle::tests::copy_tree_rejects_escape_through_inner_links`, and in E2B
through the CLI (`install` failed with `refusing symlink .../leak -> a/a/a/../secret`).

## Stopping apps safely (pid reuse)

A launched app is tracked by the host pid of its `darling shell` client **and that process's start
time** (field 22 of `/proc/<pid>/stat`, unchanged by `exec`). `status`, `terminate`, `boot` and
`shutdown` treat the app as running only if both match, so after the client exits and its pid is
reused by another process, macbox neither reports it nor sends `darling shell /bin/kill` or a host
signal. State written before `host_start` existed has no start time; such apps are treated as gone
and never signalled. Xvfb is checked by pid plus `Xvfb` in its command line.

## Terminate and zombie `mldr` processes

`terminate` sends **SIGKILL** to the app (its host process when it can be found, else
`darling shell /bin/kill -KILL`). It used to send SIGTERM first, and every launch + terminate
cycle left one defunct `mldr` (research/perf/BASELINE.md, "Zombie leak").

What was measured in E2B (`macbox-darling-6g`, 2026-12-10, `/bin/sleep 1000` launched the way the
backend does, then signalled):

- The zombie is the **app process itself**. Its parent is Darling's `launchd` (pid 1 of the
  container), not macbox and not the `darling` client, so no `waitpid` in macbox can reap it.
- The per-session `shellspawn` child, which started the app and would reap it
  (`src/shellspawn/shellspawn.c` at v0.1.20260608 ends with `waitpid(shell_pid)`), was already gone
  within 0.2 s of the signal; the app was re-parented to launchd, which does not reap it.
- It depends on the signal: SIGTERM, SIGINT and SIGHUP each left one zombie per cycle
  (3/3, 2/2, 2/2); **SIGKILL left none (0/3)**, and a normal exit leaves none. Signalling from
  inside Darling (`darling shell /bin/kill -TERM`) leaves one too. A catchable signal goes through
  Darling's own signal handling in the app; SIGKILL does not.

So the fix is the signal, not reaping. `DarlingConfig::graceful_terminate = true` restores
SIGTERM-then-SIGKILL for apps that clean up on SIGTERM, at the cost of the zombie. Tests:
`terminate_signals_host_process_directly` (SIGKILL only), `graceful_terminate_sends_term_first`,
and the eval scenarios below check the zombie count before launch and after terminate.

## Optional runtime pieces (inspector, asset catalogs, AppKit theme)

The backend picks these up when they exist. Each is resolved from its `DarlingConfig` field, else
the environment variable, else `<share>/macbox/...`, where `<share>` is `<macbox exe>/../share`,
then `/usr/local/share`, then `/usr/share` (`DarlingConfig::with_discovered_tools`, called by
`DarlingBackend::new`, so the `macbox` CLI and MCP server get it too). An environment value of
`off` disables discovery. Missing pieces only log a warning; nothing fails.

| Piece | Config / env | Default location | Built by |
|---|---|---|---|
| UI tree + actions | `inspector_dylib` / `MACBOX_INSPECTOR_DYLIB` | `<share>/macbox/inspector/libmacbox_inspector.dylib` | `runtime/inspector/build.sh <dir>` (`mac-cc`) |
| Asset catalogs (install) | `car_extract` / `MACBOX_CAR_EXTRACT` | `<share>/macbox/bin/car-extract` | `cargo build --release` in `runtime/assets/car-extract` (its own workspace) |
| Asset catalogs (launch) | `assets_shim` / `MACBOX_ASSETS_SHIM` | `<share>/macbox/assets/libmacbox_assets.dylib` | `runtime/assets/shim/build.sh <out.dylib>` (`mac-cc`) |
| Appearance | `appearance` / `MACBOX_APPEARANCE` (`light`, `dark`) | unset | |
| AppKit theme + fixes | `appkit_theme` / `MACBOX_APPKIT_THEME` | `<share>/macbox/fidelity/MacboxTheme.backend` | `runtime/fidelity/build-appkit-theme.sh build <dir>` (`mac-cc`) |
| Fonts shim | `fonts_shim` / `MACBOX_FONTS_SHIM` | `<share>/macbox-fonts/lib/libmacbox-fonts.dylib` | `runtime/fonts/shim/build-shim.sh`, installed by `sudo runtime/fonts/install-fonts.sh --shim <dylib>` |
| App fonts (launcher) | `register_app_fonts` / `MACBOX_REGISTER_APP_FONTS` | `<share>/macbox-fonts/register-app-fonts.sh`, then `<share>/macbox/runtime/fonts/register-app-fonts.sh` | `runtime/fonts/register-app-fonts.sh` (copy it there) |
| NSURLSession, view-based tables, Foundation fixes | `compat2` / `MACBOX_COMPAT2` | `<share>/macbox/compat2/libMacboxCompat2.dylib` | `runtime/compat2/build.sh <dir>` (`mac-cc`) |
| std::filesystem (libc++ shim) | `libcxxfs_dir` / `MACBOX_LIBCXXFS_DIR` | `<share>/macbox/compat2/libcxxfs/` (must hold `libc++.1.dylib`) | built on a Mac (`runtime/compat2/libcxxfs/build-mac.sh`), installed with `install.sh env <shim> <dir>`; not in the Linux-built images |
| Mac-style desktop | `desktop_script` / `MACBOX_DESKTOP_SCRIPT`; `MACBOX_DESKTOP=bare` turns it off | `<share>/macbox/runtime/desktop/start-desktop.sh` | `runtime/desktop/setup-desktop.sh` (root) |

`MACBOX_DARLING_FONTS=0` turns off both font pieces. The font map itself
(`/etc/fonts/conf.d/20-macbox-apple-font-map.conf` and the substitute fonts) is system-wide and
installed by `runtime/fonts/install-fonts.sh` (root) at image build time; the backend does not
install it.

`scripts/install-runtime-extras.sh` (root) builds and installs all of them at these default
paths; `docker/Dockerfile` (and so the E2B templates in `templates/e2b`) and
`scripts/install-ubuntu.sh` run it. The libcxxfs shim is the exception: it needs the macOS SDK's
libc++ headers, so it is built on a Mac and only installed when passed with `--libcxxfs-shim`;
without it the backend sets no `DYLD_LIBRARY_PATH`.

### Desktop (`runtime/desktop`)

With `desktop_script` set, `boot` runs `start-desktop.sh start` on the display it uses (DISPLAY,
`MACBOX_SCREEN` from `screen`), which brings up xfwm4 (title bars), picom, the menu bar and dock
on it; the private Xvfb's default screen becomes 1512x982 (`DESKTOP_SCREEN`). It is idempotent
(~0.2 s when already running) and recorded (`desktop` in `state.json`), so a warm `boot` does not
run it again. `shutdown` runs `start-desktop.sh stop` only on macbox's own Xvfb; an external
display (the template's `:99`, `MACBOX_DARLING_DISPLAY`) keeps its desktop. A failure only logs a
warning. Under the window manager:

- `windows()` lists the WM's clients (`_NET_CLIENT_LIST_STACKING`) at their absolute position
  (`TranslateCoordinates`), not the root's children (WM frames and helpers), and skips the menu
  bar / dock; in-process input no longer gives X focus itself (xfwm4 focuses on click).
- Inspector frames stay X root pixels: measured in E2B, `ui-tree`'s Notes window frame equalled
  the client's absolute origin from `xwininfo` (476,254), and a pixel `tap-element Clear` landed.
- The AppKit theme draws its own title bar with traffic lights; the desktop's shell removes the
  WM frame of such windows (`_MOTIF_WM_HINTS`), so there is one title bar
  (`MACBOX_DESKTOP_APP_CHROME=wm` keeps both). The Simulator clips that 32 px bar like Darling's
  23 px menu strip.

### compat2 (`runtime/compat2`)

`launch` adds `libMacboxCompat2.dylib` to `DYLD_INSERT_LIBRARIES` (see the order under Fonts)
and, when the libcxxfs dir exists, `DYLD_LIBRARY_PATH=/Volumes/SystemRoot<dir>`. Every compat2
module probes for the Darling bug it fixes first, so it is inert where Darling is already right.
`MACBOX_COMPAT2=off` opts out; `MACBOX_COMPAT2_DISABLE=<modules>` turns off single modules
(runtime/compat2/INTEGRATION.md). Like the other dylibs it is set on the Linux side of
`darling shell`, so it also loads into the wrapper shell (a few ms).

### UI tree and direct actions (`runtime/inspector`)

With the inspector configured, every launch adds to the `darling shell` environment (Linux side,
which reaches the app): `DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot<dylib>`,
`MACBOX_INSPECTOR_SOCKET=/Volumes/SystemRoot/tmp/macbox-insp-<pid>_<n>.sock` (one socket per launch;
`/tmp` keeps the Darling-side path under the 103-byte limit) and
`MACBOX_INSPECTOR_TARGET=<executable>`. The Linux socket path is kept with the app (`state.json`
for CLI sessions) and removed at terminate.

- `ui_tree` sends `tree` to every running app launched with the inspector (newest first). One app:
  its tree; several: a `Screen` root with one child per app. Frames are X11 root pixels, so a
  node's `frame.center()` goes straight to `tap` (`tap_element` and MCP `observe` work unchanged).
  For up to `inspector_ready_timeout` (10 s) after a launch, a missing socket is retried (the
  listener starts in the dylib constructor, before `main`). Every request is bounded by
  `inspector_timeout` (10 s).
- Without the inspector, or with no app launched with it, `ui_tree` stays `Unsupported`, with the
  reason, so agents fall back to screenshots and pixel taps as before.
- `macbox_core::ElementActions` (re-exported as `macbox_darling::ElementActions`, implemented by
  `DarlingBackend` and offered through `DeviceBackend::element_actions()` when the inspector
  dylib is configured): `press_element(target)` (`-[NSControl performClick:]`) and
  `set_text(target, text)` (`-setStringValue:`). A target is a label, identifier, value or the
  inspector's `path`, optionally narrowed by role (`ElementTarget::parse("path:0/0/2")`). They do
  not use keyboard focus or pointer events, so they are not affected by the AppKit focus bug
  below. A view that is not an `NSControl` falls back to a pixel tap at its centre (plus typing
  for `set_text`). `inspector_raw_tree` returns the tree with `path`s.
- CLI: `macbox --backend darling press 'Add note' --role Button`,
  `macbox --backend darling set-text 'path:0/0/2' 'Buy milk'` (or a label / `id:` target),
  `macbox --backend darling ui-tree --raw`. MCP: `tap_element` presses enabled buttons through
  `press_element`, `type_text` with `element` (and the `act` step `type {text, element}`) uses
  `set_text`; see docs/MCP.md. `cargo run -p macbox-darling --example inspect` drives the same
  calls.

### Asset catalogs (`runtime/assets`)

`install` copies the bundle into a private staging directory, runs
`car-extract extract <Assets.car> <its dir> --primary-idiom mac|phone` on every regular file named
`Assets.car` in that copy (symlinks are not followed; `phone` when the bundle has no `Contents/`),
then moves the copy into place. `--overwrite` is never passed, so files the app ships are kept, and
the user's original bundle is never written. `launch` adds the assets shim to
`DYLD_INSERT_LIBRARIES` and passes `MACBOX_APPEARANCE`. The order of `DYLD_INSERT_LIBRARIES` is
under Fonts below.

### Fonts (`runtime/fonts`)

`launch` adds `libmacbox-fonts.dylib` to `DYLD_INSERT_LIBRARIES` (bundled fonts, run-time
registration, Apple font names, SF Symbols). For a bundle whose `Info.plist` declares
`ATSApplicationFontsPath` or `UIAppFonts`, it also runs `bash register-app-fonts.sh <Linux path of
the installed bundle> [--state-dir <state_dir>/fonts]` and passes the printed `FONTCONFIG_FILE`
(a Linux path: fontconfig is native) to the app. It runs at every launch, so it follows
reinstalls; bundles that declare no fonts skip it. A failing script only logs a warning.

The variable is set on the Linux side of `darling shell`, like the inspector's, so the dylibs are
also loaded into the `/bin/sh` wrapper and `/bin/bash` that `darling shell` starts. Each of them
gates itself (the fonts shim installs only when `NSFont`/`UIFont` exists, the inspector only in an
AppKit process), so this costs load time only.

Order of `DYLD_INSERT_LIBRARIES`: **assets shim, fonts shim, compat2, inspector**, then any
value from `DarlingConfig::app_env`, all joined with `:` into one variable. The shims hook in their
constructors and touch different classes (compat2 uses `class_replaceMethod` on NSURLSession,
NSURLComponents, NSTableView, NSDocument and Foundation classes, so its place is not critical);
the inspector only reads views on request.

### AppKit theme and fixes (`runtime/fidelity`)

`boot` and `launch` copy `MacboxTheme.backend` into
`<prefix>/System/Library/Frameworks/AppKit.framework/Versions/C/Resources/Backends/` when it is
missing or its `Info.plist` or binary differs (staged, then renamed into place). The prefix
directory is the upper layer of Darling's overlay, so no root is needed and `/usr/libexec/darling`
is not touched; in E2B a bundle copied there was listed by `darling shell ls` of that folder at
once, with darlingserver running. Apps switch it off with `MACBOX_THEME=off` (look) and
`MACBOX_APPKIT_FIXES=off` (focus/click/CPU fixes) in macbox's environment, which `darling shell`
passes through. The Inter font mapping of `build-appkit-theme.sh install` needs root and is not
done by the backend.

## Performance

Every agent-facing operation was measured before and after the in-process work (2026-12-10, E2B
template `macbox-darling`, 2 vCPU / 4 GB, release builds, the AppKit demo
`runtime/gui/demo/hello_appkit.m` on screen). CLI columns: `macbox` built from the previous
`macbox-darling` ("before") and from the current one ("after"), each command its own process,
interleaved on one Xvfb. Library columns (`examples/perf.rs`): the current crate forced onto the
old mechanisms (no X connector, so `import`/`xdotool`; a runner that never finds host pids or a
running darlingserver) vs. the current defaults. Medians, p95 in brackets; 20 runs unless noted.

| Operation | `macbox` CLI (one process per command) before | after | Library call (`DarlingBackend`) before | after |
|---|---|---|---|---|
| `screenshot` (1280x800 PNG) | 54.2 ms (55.7) | 10.9 ms (12.2) | 48.9 ms (52.3) | 3.8 ms (5.1) |
| `tap` | 107.0 ms (108.3) | 4.3 ms (5.0) | 103.4 ms (111.4) | 0.17 ms (0.34) |
| `button` / `press_button` (one key) | 18.6 ms (20.5) | 3.9 ms (4.2) | 15.4 ms (17.5) | 0.18 ms (0.24) |
| `type` (5 chars) | 40.6 ms (42.5) | 4.2 ms (4.7) | 37.6 ms (38.2), n=10 | 0.16 ms (0.79), n=10 |
| `type` (100 chars, mixed case + symbols) | | | 742 ms, n=2 | 1.3-1.9 ms, n=2 |
| `swipe` (duration 0) | | | 2.8 ms (3.8) | 0.13 ms (0.16) |
| `boot` (session already booted) | 106.9 ms (107.7) | 4.2 ms (4.3) | 120.3 ms (121.3) | 0.42 ms (0.70) |
| `terminate` | 186.0 ms (190.4), n=8 | 24.9 ms (28.3), n=8 | 91.7 ms (100.0), n=8 | 19.5 ms (20.4), n=8 |
| `launch` (returns when the app's pid is known) | 108.2 ms (108.9), n=8 | 93.3 ms (94.1), n=8 | 88.6 ms (96.7), n=8 | 88.8 ms (116.3), n=8 |
| `status` | 3.5 ms (4.5) | 3.6 ms (4.3) | | |

The CLI numbers include starting the `macbox` process (~3.5 ms, see `status`). Window screenshot
(`DarlingBackend::screenshot_window`, 560x322): 0.73 ms. Of the 3.8 ms full screenshot, `GetImage`
is 2.7 ms and PNG encoding 0.7 ms. The `darling shell /bin/sh -c true` round trip is 73-107 ms
(median, two sandboxes); `darling shell /bin/true` exits 127 (Darling's userland has no
`/bin/true`).

What changed:

- **Screenshots** read the root window with one X11 `GetImage` over a cached pure-Rust connection
  (`x11rb`, no libxcb) and encode PNG in-process (`png` crate, fast `fdeflate` level), instead of
  running ImageMagick `import`. MIT-SHM is not used: the Xvfb macbox starts has it disabled for
  Darling. **Pixel-identical**: decoded to RGBA, the new PNG equals `import`'s for the same screen
  (an old/new/old capture, accepted only when both `import` frames match, so the text caret's
  blink cannot hide a difference), through the library (AppKit demo and Notes app on screen) and
  through the CLI; `tests/real_x.rs::capture_matches_imagemagick_import` checks it against
  `import` on a drawn screen. The PNG is larger (27 KB vs 5 KB for the demo screen:
  ImageMagick writes a palette PNG; the screens have more than 256 colours, so ours is RGB with
  fast compression; zlib "balanced" would give ~12 KB at ~4x the encode time).
- **Input** is sent with XTEST over the same connection: pointer motion, button press/release,
  and key events with keysym -> keycode resolution from the server's keyboard map (`Shift_L` held
  for level-1 symbols, the first keycode carrying a keysym wins, chords pressed in order and
  released in reverse), i.e. what `xdotool` sends. Every call ends with a round trip, so the
  server has processed the events before the call returns. Characters or key names the keymap
  cannot express (e.g. `€`, `XF86AudioPlay`) go to `xdotool` for that call. **Same app
  behaviour**: three field -> type -> button cycles produced identical app logs with `xdotool`
  and with XTEST, in the demo (`MACBOX_EVENT button-click count=N text="..."`) and in the Notes
  app (`ADD ...`), including the two Darling AppKit failures described below, which both paths
  hit the same way. A 100-character mixed-case/symbol string arrived exactly with 0, 1, 2, 6 and
  12 ms per-key delay (2 runs each), and at 0 ms in 20/20 runs in the demo, 20/20 in Notes (the
  last run of each typed immediately after the window appeared) and 10/10 in Notes with focus
  handling on. In-process typing therefore uses `DarlingConfig::x_type_delay_ms = 0`;
  `type_delay_ms` (12) still applies to `xdotool`.
- **X input focus**: Xvfb has no window manager and Darling's AppKit (June 2026 Cocotron) never
  requests focus; it makes a window key/active only on an X `FocusIn`. With
  `DarlingConfig::x_focus_on_input` (default on), in-process input first gives X input focus
  (`SetInputFocus`) to the top-level window under the pointer if it does not have it, as a
  click-to-focus window manager would: after the pointer motion of a tap/swipe, before key
  events. Verified: after the cycles the focus was the app window (the tools path left it
  elsewhere). The `Subprocess` mode does not do this. It does not fix the Notes issue below.
- **`terminate`** signals the app's own Linux process when it can be identified (pid namespace
  `NSpid` ending in the pid Darling reported, command line containing the executable name; the
  app runs as the invoking user), instead of starting `darling shell /bin/kill`. Otherwise, or if
  the signal fails, it falls back to `darling shell /bin/kill`.
- **`boot`** of a detached session that is already warm skips the `darling shell` warm-up while
  darlingserver for the prefix is running (`/proc` scan); it still warms after a crash or with a
  new display.
- **Waits** that poll (Xvfb socket, warm-up exit, launch pid marker, app exit) start at 2 ms and
  back off to 20-50 ms instead of fixed 50-100 ms sleeps. `DarlingBackend::wait_for_window`
  (mapped top-level window by name) uses the same backoff; it is an additional helper, `launch`
  returns at the same point as before.
- Not done: a persistent helper inside Darling to avoid the `darling shell` start for `launch`.
  The client start is ~70-110 ms of the launch, against ~2 s for an AppKit app to show its
  window, and the helper would have to keep the stdio-inheritance problem above under control;
  not worth the risk for now.

Modes: `DarlingConfig::x_mode` (`Auto` default: in-process, else the tools; `InProcess`;
`Subprocess` = the old behaviour), overridable with `MACBOX_DARLING_X=auto|inprocess|subprocess`.
Extra library helpers: `capture_frame` (raw RGB, optionally a rectangle), `windows`,
`wait_for_window`, `screenshot_window`, and `frame::changed_region` (bounding box of the pixels
that differ between two frames, for streaming). Reproduce with
`crates/macbox-darling/examples/perf.rs` (`perf <App.app> <bundle-id> demo|notes <out-dir>` and
`perf typing <App.app> <bundle-id>`) and `cargo test -p macbox-darling --test real_x -- --ignored`.

## Known AppKit issue: a text field stops taking input after its action clears it

Fixed by the `runtime/fidelity` AppKit fixes bundle, which the backend installs (see above;
`MACBOX_APPKIT_FIXES=off` switches the fixes off). Verified in E2B on 2026-12-10: the
`darling-mac-notes` eval (pixel taps and typing only) added all 3 notes with the bundle installed.
The inspector's `set_text` + `press_element` do not depend on the fix: the
`darling-mac-notes-inspector` eval adds 3 notes with `MACBOX_APPKIT_FIXES=off`. The analysis
below is of stock Darling AppKit.

Seen with `examples/darling-notes/NotesApp.m`: click the field, type, click "Add note" (whose
action calls `[input setStringValue:@""]`): the first note is added; on every later cycle the
typed text is lost. This is in Darling's AppKit, not in macbox's input path:

- It happens identically with `xdotool` and with in-process XTEST, with a slow button click
  (150 ms between press and release), with 3 s pauses, with two clicks on the field 600 ms apart,
  with Tab, and when typing without re-clicking the field.
- An instrumented copy of the app (an `NSWindow` subclass logging `sendEvent:` and the window's
  `firstResponder`) shows why. First click on the field: first responder `NSWindow` ->
  `NSTextView` (the field editor; editing starts). Clicking "Add note" runs the action while the
  field editor is first responder; `setStringValue:@""` ends editing and leaves the
  **`NSTextField` itself** as the window's first responder, without a field editor. The next
  click on the field calls `makeFirstResponder:` with the responder that already is first, which
  does nothing, so editing never starts again and key events reach the bare `NSTextField`, which
  drops them (the action then sees `length 0`).
- X input focus is not the cause: the instrumented app receives every key event
  (`sendEvent:` logs them) in the failing cycles, and giving the window X focus before every
  click and before typing (`xdotool windowfocus --sync`, and macbox's `x_focus_on_input`, with
  the focus verified to be the app window) still adds only the first note.
- Workarounds: in the app, `[[input window] makeFirstResponder:nil]` after `setStringValue:`
  (verified: three cycles all added); for an agent driving an unmodified app, click a
  non-editable area (e.g. a label) before clicking the field (verified: three cycles all added).
- Clicking Darling's drawn title bar first (y = window top + ~10) and then the field made even
  the first cycle fail (0 notes added); avoid clicks on the title bar before typing.
- Darling's AppKit counts clicks less than ~1 s apart as one multi-click (`clickCount` 1, 2,
  3, ... even across different views); clicks 1 s or more apart reset to 1. This causes a second
  failure, seen in the demo: field -> type -> button cycles 0.3-0.6 s apart; on the third cycle
  the field click arrives with `clickCount` 5 and every following key raises
  `NSApplication got exception: range (-1,0) beyond NSAttributedString bounds (32)` in the field
  editor, so the text is dropped (it happened after a second text of 19+ characters, not after
  2-3 characters; identical with `xdotool` and XTEST). With 1.5 s between cycles all three
  cycles work. Agents should leave about 1 s between clicks on the same window when the next
  step types.

## Verification record (2026-12-10, E2B template `macbox-darling`, 2 vCPU / 4 GB)

Final run on the final source, sandbox `irt4v0ii74m2vfaay5a55` (killed afterwards):

- `cargo build -p macbox-cli`: 1 m 14 s, peak `free -m` used 1254 MB.
- `cargo test -p macbox-darling`: 45 passed. `cargo test -p macbox-cli`: 50 + 17 passed.
  `cargo fmt --check` (both crates): clean.
- `cargo clippy -p macbox-darling -p macbox-cli --all-targets -- -D warnings` failed in
  `macbox-publish` (a dependency of macbox-cli, not this backend). The previous run
  (`ie680w97rl0ai36bp9f42`, same macbox-darling code apart from comments) was clean.
- Template prefix, through the `/usr/local/bin/darling` shim: `boot` 1.20 s, `install`, `launch`,
  window shown, `status` listed `running: [dev.macbox.demo]`, the recorded `host_start` equalled
  field 22 of the client's `/proc/<pid>/stat` (client command line `/usr/bin/darling shell ...`,
  i.e. after the shim's `exec`), `terminate` left no app process and `running: []`, `shutdown`
  stopped Xvfb.
- First-ever prefix, real launcher: `boot` 3.08 s; corecrypto shim 1.8 s; `install`, `launch`;
  `screenshot` 1280x800 PNGs (5240 B before, 5677 B after input); `tap`/`type`/`tap` produced
  `MACBOX_EVENT button-click count=1 text="hello from macbox"`; `mcp` listed 17 tools and answered
  `status`; `terminate` left no app process; `install` of a bundle with `a -> .` and
  `leak -> a/a/a/../secret` was refused; `shutdown` stopped Xvfb (darlingserver stays up by design).

Pid reuse itself was not reproduced live; it is covered by the fake-runner tests
`detached_session_ignores_reused_pid` and `detached_session_without_start_time_is_not_signalled`.

## Verification record: inspector, assets, fonts, theme, terminate (2026-12-10, E2B `macbox-darling-6g`)

The source was the uncommitted working tree on top of `645c86b`, uploaded as a tarball. A private
copy of `evals/run.mjs` did this, because `run.mjs` tests `git archive` of a commit. Each run
used a fresh sandbox: `cargo build -p macbox-cli` took 41 to 57 s.

| Scenario | Result | What it showed |
|---|---|---|
| `darling-mac-notes` (pixel taps + typing, theme bundle installed by the backend) | pass, 21/21 | 3 `ADD` lines in order, `ui-tree` `Notes: 3`, `MacboxTheme.backend` present in the prefix, no `could not load inserted library`, zombie `mldr` count unchanged after terminate |
| `darling-mac-notes-inspector` (AppKit fixes off) | pass | `ui-tree` `Button "Add note"` at `{452,380,80,32}` (window at 80,278), TextField path `0/0/2`; 6/6 `set_text`/`press_element` via the inspector; 3 `ADD` lines; `Notes: 3`; no zombie |
| asset catalogs (private check) | pass, 17/17 | installed copy got `Logo`/`Badge`/... loose PNGs + `macbox-assets/index.plist`, the original bundle kept only `Assets.car`; `Logo -> found` (install hook), `Badge -> found` and `colorNamed:BrandColor -> 0.100 0.450 0.900` (shim injected), `MACBOX_APPEARANCE=dark` reached the app, light vs dark screenshots differ by 16,720 px |
| fonts (private check, `install-fonts.sh --shim`) | pass, 9/9 | bundled Lobster (`ATSApplicationFontsPath`): row width 473 px with `MACBOX_DARLING_FONTS=0` (fallback face), 361 px with only the launcher `FONTCONFIG_FILE`, 361 px with the shim, which resolved `<state>/fonts/dev.macbox.fontsappkit/fonts/Lobster-Regular.ttf` and listed Lobster among 51 families |
| `mcp-contract` | pass | darling `ui_tree` with no app launched is still `Unsupported` |

Unit tests: `cargo test -p macbox-darling` 84 passed. They include a fake inspector served on a
real unix socket (tree, `set_text`, `press`, not-a-control pixel fallback, readiness retry,
request timeout, detached-session socket), car-extract and theme install, font injection and
fallbacks, SIGKILL terminate. `cargo clippy -p macbox-darling --all-targets -D warnings` is clean
on Rust 1.95 and 1.100.

