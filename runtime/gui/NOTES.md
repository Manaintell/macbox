# runtime/gui: macOS GUI apps under Darling, headless, driven from Linux

Status (2026-12-10): **works.** An AppKit program runs under Darling inside an E2B sandbox
on Xvfb. From Linux we can list its window, screenshot it, click it and type into it, and
before/after screenshots plus the app's own stdout confirm each step. Every number and log
excerpt below comes from real E2B runs on the `macbox-darling` template (Ubuntu 24.04,
2 vCPU / 4 GB, Darling release v0.1.20260608 debs, package version `0.1.20260609~noble`).

No Apple software is used anywhere. The demo app is compiled on Linux with Ubuntu's
clang-18 + ld64.lld against Darling's own dylibs. Its source declares the AppKit API it uses
by hand, because there are no SDK headers.

## Files

| File | What it does |
|---|---|
| `setup-sandbox.sh` | Run once per sandbox. Installs xdotool if missing (the template already has it), boots the Darling prefix with all stdio detached, and runs the corecrypto fix. |
| `run-gui-app.sh` | Starts Xvfb if needed, launches a Mach-O or `.app` under `darling shell`, waits for its first visible X window, and prints `DISPLAY`, `APP_LOG`, `TIME_TO_WINDOW_MS`, `WINDOW_NAME`, `WINDOW_GEOMETRY` and `WINDOW_ID`, with `WINDOW_ID` on the last line. Exits 0 when a window appears, 1 on a usage or environment error, and 2 when the app exits or the wait times out. |
| `gui-ctl.sh` | Observe and drive: `windows`, `wait`, `screenshot`, `click`, `click-in`, `type`, `key`, `diff`, `stats`, `kill`. |
| `build-demo.sh` | Compiles `demo/hello_appkit.m` into an x86_64 Mach-O on Linux. |
| `demo/hello_appkit.m` | A minimal AppKit app: a label, a text field, a "Copy text" button and a click counter. It prints `MACBOX_EVENT ...` lines to stdout, so input has an effect you can both see and read by machine. |
| `darling-fix-corecrypto.sh` | Installs an overlay shim that makes `Security.framework` loadable. A plain AppKit app does not need it (see Failures and fixes). |
| `screenshots/` | Real PNGs copied byte for byte out of the sandboxes (listed below). |

## Exact working sequence (inside an E2B `macbox-darling` sandbox)

```sh
# copy runtime/gui to ~/gui in the sandbox, then:
chmod +x ~/gui/*.sh
~/gui/setup-sandbox.sh                 # "setup ok: 11.7.4 xdotool=1:3.20160805.1-5build1" (4.4 s)
~/gui/build-demo.sh                    # -> Mach-O 64-bit x86_64 executable (0.65 s)
~/gui/run-gui-app.sh --title 'macbox AppKit demo' ~/gui/demo/hello_appkit
#   DISPLAY=:99
#   APP_LOG=/tmp/macbox-gui-hello_appkit.log
#   TIME_TO_WINDOW_MS=606
#   WINDOW_NAME=macbox AppKit demo
#   WINDOW_GEOMETRY=560x322+80+398
#   WINDOW_ID=0x200004
export DISPLAY=:99
~/gui/gui-ctl.sh windows               # 0x200004 560x322+80+398 macbox AppKit demo
~/gui/gui-ctl.sh screenshot /tmp/f1.png
~/gui/gui-ctl.sh click-in 0x200004 200 109      # focus the text field (window-relative)
~/gui/gui-ctl.sh type 'hello from xdotool'
~/gui/gui-ctl.sh screenshot /tmp/f2.png
~/gui/gui-ctl.sh click-in 0x200004 470 109      # press "Copy text" (twice in the run below)
~/gui/gui-ctl.sh screenshot /tmp/f3.png
~/gui/gui-ctl.sh diff /tmp/f1.png /tmp/f2.png   # 524 px differ
grep MACBOX /tmp/macbox-gui-hello_appkit.log
#   MACBOX_EVENT window-shown number=...
#   MACBOX_EVENT button-click count=1 text="hello from xdotool"
#   MACBOX_EVENT button-click count=2 text="hello from xdotool"
~/gui/gui-ctl.sh kill /home/user/gui/demo/hello_appkit   # window gone from `windows`
```

What run-gui-app.sh does under the hood:

```sh
setsid Xvfb :99 -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb99.log 2>&1 &
timeout 120 darling shell true </dev/null >/dev/null 2>&1          # boot Darling detached from our pipes
setsid darling shell /bin/sh -c 'export MESA_SHADER_CACHE_DISABLE=true; exec "$0" "$@"' \
    /Volumes/SystemRoot/home/user/gui/demo/hello_appkit </dev/null >"$LOG" 2>&1 &
# then poll every 100 ms with: xdotool search --onlyvisible --name <title>
```

- **Linux paths become Darling paths** by adding `/Volumes/SystemRoot` in front.
- **For a `.app` bundle,** the script reads `CFBundleExecutable` from `Contents/Info.plist`.
  An earlier run verified this with a hand-made `/tmp/Demo.app`: time to window 4204 ms, rc 0.
- **Env:** the app inherits `DISPLAY` through `darling shell`. Nothing else is required.
  `MESA_SHADER_CACHE_DISABLE=true` only silences "Failed to create /Users for shader cache".
- **No window manager is used.** Windows are undecorated X windows, and a click focuses a
  control. All input goes through XTEST (`xdotool` without `--window`), which AppKit treats
  as real hardware input.

## How Darling picks the GUI backend (X11 vs Wayland), with sources

Darling's AppKit and CoreGraphics come from darlinghq/darling-cocotron. The release used
here, darling tag `v0.1.20260608`, pins `src/external/cocotron` to commit
`c8d38d16a9f613d300157bebbab2b9501bc0c274` (2026-06-06, "Merge pull request #68 from
darlinghq/fedora_44_fix"). I read that with `git ls-tree v0.1.20260608 src/external/` on
https://github.com/darlinghq/darling. The excerpts below are from **that pinned commit**,
fetched from `https://raw.githubusercontent.com/darlinghq/darling-cocotron/c8d38d16.../<path>`.

- **AppKit, `AppKit/NSDisplay.m` lines 53-85.** `NSDisplay` is a singleton class cluster.
  It loads every bundle that `[NSBundle bundleForClass:[NSDisplay class]]` lists under
  `pathsForResourcesOfType:@"backend" inDirectory:@"Backends"`, sorts them by the
  `NSPriority` key in each Info.plist (highest first), and uses the first one whose
  principal class's `-init` returns non-nil. If none works, it raises
  `NSWindowServerCommunicationException` with "Failed to connect to a window server.
  Available backends are: %@".
- **CoreGraphics, `CoreGraphics/CGS.m` lines 82-107 (`_CGSLoadBackend`).** It follows the
  same discover-and-sort steps, but picks the first backend class whose `+isAvailable`
  returns YES.
- **The X11 backend.** `AppKit/X11.backend/X11Display.m` `-init` calls
  `XOpenDisplay(NULL)` (that is, `$DISPLAY`), falls back to `XOpenDisplay(":0")`, and
  returns nil if both fail. `CoreGraphics/X11.backend/CGSConnectionX11.m` line 374,
  `+isAvailable`, returns YES only if `getenv("DISPLAY") != NULL`. Both Info.plists have
  `NSPriority` 200. Principal classes: `X11Display` (AppKit) and `CGSConnectionX11` (CG).
- **What the shipped debs contain** (checked inside the sandbox): only
  `AppKit.framework/Versions/C/Resources/Backends/X11.backend` and
  `CoreGraphics.framework/Versions/C/Resources/Backends/X11.backend`. There is no Wayland
  backend. **On this release, `DISPLAY` set to a reachable X server is the only way to get
  a GUI.**
- **Upstream HEAD** (`ed8adf4f`, 2026-12-10) has more. A Wayland backend was added in
  `95d03974` (2026-11-14, "feat(appkit): add a Wayland display backend (windows, shm
  drawing, input)"), with `NSPriority` 300 in `AppKit/Wayland.backend/Info.plist` and
  `CoreGraphics/Wayland.backend/Info.plist`. Because the highest priority wins, a future
  release built from HEAD would try Wayland before X11. A HEAD test comment
  (`tests/appkit-mouse-event-coalescing.m`) mentions "WAYLAND_DISPLAY with
  DARLING_APPKIT_BACKEND=wayland". My greps of HEAD `AppKit/NSDisplay.m` and
  `CoreGraphics/CGS.m` found no `getenv` of that variable, so where it is read and what it
  does is **unverified**. If a future template ships the Wayland backend, unset
  `WAYLAND_DISPLAY` to stay on the X11/Xvfb path documented here (not tested).

## Shipped GUI apps: none

- `find /usr/libexec/darling -name '*.app'` returns **0** results. There is no
  `/usr/libexec/darling/Applications` and no `System/Applications`.
- Only four executables under `usr/bin`, `usr/sbin`, `usr/libexec`, `bin` and
  `System/Library/CoreServices` reference `AppKit.framework/Versions/C/AppKit`: `pbcopy`,
  `pbpaste`, `vim` and `open`. None of them opens a window by itself.
- `/usr/bin/python` (2.7 with PyObjC) was tried as a ready-made GUI host and **failed**
  before reaching AppKit:
  `ImportError: dlopen(.../lib-dynload/pyexpat.so, 2): Library not loaded: /usr/lib/libexpat.1.dylib`.
  The error is raised from `platform.mac_ver()` → `plistlib` inside `pkg_resources`, so the
  shipped Python cannot import `AppKit`.

So, as the task anticipated, I used a tiny AppKit app compiled in the sandbox
(`build-demo.sh`):

```sh
clang-18 --target=x86_64-apple-macos11 -fuse-ld=lld -nostdlib -isysroot /usr/libexec/darling \
  -fno-objc-arc -Wno-objc-root-class \
  -F/usr/libexec/darling/System/Library/Frameworks -L/usr/libexec/darling/usr/lib \
  -framework AppKit -framework Foundation -framework CoreFoundation -lobjc -lSystem \
  -o hello_appkit hello_appkit.m
```

`-isysroot /usr/libexec/darling` lets ld64.lld follow the re-exports of Darling's
frameworks. The `@interface` declarations are inline in `demo/hello_appkit.m`.

## Measurements

Time to window is measured by run-gui-app.sh from just before `darling shell <app>` until
`xdotool search --onlyvisible` first sees the window. It polls every 100 ms, so each value
is accurate to about ±100 ms.

| Case | Values (ms) | n |
|---|---|---|
| First AppKit launch in a sandbox, or the first after Darling restarts (`darling shutdown` + reboot) | 3713, 4204, 3639, 3652 | 4 runs, 4 sandboxes |
| Later launches in the same sandbox | 666, 750, 606 | 3 |

The cold cost (about 3.6-4.2 s) shows up on the first AppKit launch after Darling boots. It
is not the Darling boot itself: `setup-sandbox.sh` had already booted Darling (4.4 s total,
including the corecrypto shim) before these runs.

Memory (RSS, `ps`, with the demo window open, `gui-ctl.sh stats`):

| Process | RSS |
|---|---|
| hello_appkit (runs under Darling's `mldr` loader) | 208-213 MB (212984 KB and 212224 KB in two runs) |
| Xvfb 1280x800x24 | 65 MB |
| darlingserver | 27 MB |
| launchd, iokitd (72 MB), securityd, opendirectoryd and the other Darling services | about 150 MB |
| **All Darling + Xvfb processes** | **460-461 MB** |
| Sandbox `free -m` "used" | 410-415 / 3931 MB |

CPU with the app idle: `top` showed 99.3% idle over 10 s.

## Failures and fixes found on the way

1. **Windows render black when Xvfb has MIT-SHM.** Darling's Mesa software EGL path cannot
   attach to the X server's SysV shm. The app log shows
   `MESA: error: Failed to attach to x11 shm` (3 times), and the window maps but stays
   black: `import` gives a 1-colour PNG, saved as `screenshots/e2e-negative-mitshm.png`.
   The cause is that Darling processes run in their own IPC namespace (app
   `ipc:[4026532111]`, Xvfb `ipc:[4026531839]`). **Fix:** start Xvfb with
   `-extension MIT-SHM`. run-gui-app.sh does this, and it warns if it finds an existing
   server that has MIT-SHM.
2. **`darling shell` "hangs" when called through pipes.** The first `darling shell` starts
   `darlingserver`, which keeps the caller's stdout and stderr open, so a caller reading a
   pipe (E2B `commands.run`, `$(...)`, `| tail`) never sees EOF. **Fix:** boot with
   `darling shell true </dev/null >/dev/null 2>&1` before anything else. Once the server
   is up, piped calls return normally (93 ms). The `macbox-darling` template snapshot
   already has darlingserver running with stdio pointed at `/tmp/darling-boot-1001.log`,
   so the first call there took 174 ms. After `rm -rf ~/.darling`, a redirected cold boot
   took 3.7 s.
3. **`Security.framework` cannot load on the shipped debs.**
   `dlopen(Security) → Symbol not found: _ccdh_ccn_size ... Expected in: /usr/lib/libSystem.B.dylib`
   (re-verified in a fresh sandbox). After `darling-fix-corecrypto.sh`, the same probe
   returns a non-null handle (`Security dlopen=0x7f1230578050`). **A plain AppKit app does
   not need this fix:** a fresh sandbox that never got the shim still showed the demo
   window (3652 ms, rc 0). run-gui-app.sh applies the fix by default (`--no-fix` skips it)
   because real apps commonly link Security. Note: the first time it runs on a prefix
   without the shim, it calls `darling shutdown`, which **stops any running Darling apps**.
   After that it does nothing.
4. **Harmless noise in app logs:** `Validation layer requested but not available`,
   `libEGL warning: DRI3 error: Could not get DRI3 device`, and
   `Fontconfig error: No writable cache directories`.
5. **`setup-sandbox.sh` bug, now fixed.** `dpkg-query -f="${Version}"` inside double quotes
   tripped `set -u` ("Version: unbound variable"). It now uses single quotes.
6. **Clipboard: unverified.** `darling shell pbcopy` (fed from a file, stdin
   `</dev/null`, `timeout 20`) hit the 90 s E2B command deadline twice, and the cause was
   not isolated. A later `darling shell pbpaste` printed `from-darling-pbcopy`, so the copy
   did land somewhere. Whether it reaches the X11 CLIPBOARD (for example, readable by
   `xclip`) was not established.

## Screenshots (real, copied out of E2B sandboxes)

| File | What it shows |
|---|---|
| `final-1-launched.png` | 1280x800 root window, demo window at +80+398, empty field, "Button clicks: 0" |
| `final-2-typed.png` | After the click on the field and `type 'hello from xdotool'` (524 px differ from 1) |
| `final-3-clicked-twice.png` | After two clicks on "Copy text": "You typed: hello from xdotool", "Button clicks: 2" (753 px differ from 2) |
| `e2e-1-launched.png`, `e2e-2-typed.png`, `e2e-3-clicked.png` | The same flow from an earlier run, typing "typed by an agent via XTEST" (1809 px differ, 1 → 3) |
| `e2e-3-window-only.png` | `import -window 0x200004`: just the app window, 560x322 |
| `e2e-negative-mitshm.png` | The control with MIT-SHM on: 1 colour (black) |
| `01-before-input.png` … `04-window-capture-after-keys.png` | First prototype run of the same flow |

## Not done / open

- No real third-party `.app` has been tried, because none ships with Darling and we will not
  download Apple software. The bundle path handling was exercised only with a hand-made
  bundle.
- The Wayland backend exists only upstream after this release and has not been tested here.
- X11 clipboard interop (item 6) is unverified.
- Metal and OpenGL content was not tested. Only Cocotron's software drawing via XPutImage
  was exercised.
