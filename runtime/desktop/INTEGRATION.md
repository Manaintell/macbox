# Integrating the Mac-style desktop (runtime/desktop)

This note is for the owners of `crates/macbox-darling`, the E2B templates, `docker/` and
`runtime/uikit`. `runtime/desktop` does not edit any of them. Each section lists what to change,
in order of importance. The numbers come from `README.md` (measured in E2B).

## 1. Switch: `MACBOX_DESKTOP=mac|bare`

| value | screen |
|---|---|
| `mac` (proposed default for the darling templates) | wallpaper, menu bar, dock, xfwm4 title bars with traffic lights, picom shadows and rounded corners; iOS apps go in the Simulator window |
| `bare` | today's behaviour: a black Xvfb root and undecorated windows. Use it for pixel-exact tests or the lowest RAM |

`start-desktop.sh` reads `MACBOX_DESKTOP` itself, so callers can always run it. With `bare` it
only makes sure Xvfb is up.

Related variables (all optional):

| variable | default | notes |
|---|---|---|
| `DISPLAY` | `:99` | |
| `MACBOX_SCREEN` | `1512x982` | Only used when `start-desktop.sh` starts the Xvfb. The 393x852 Simulator needs a screen at least ~960 px tall. |
| `MACBOX_XVFB_SHM` | `0` | `-extension MIT-SHM`; see §5 |
| `MACBOX_DESKTOP_COMPOSITOR` | `1` | `0` drops picom: square corners, no shadows, about 10 MB and a little CPU saved |
| `MACBOX_SIMULATOR` | `0` | `1` opens the Simulator (home screen) at desktop start |
| `MACBOX_IOS_APPS` | `~/Applications/iOS:~/Apps:~:/opt/macbox/ios-apps` | Where the Simulator's home screen looks for flat `.app` bundles |
| `MACBOX_UIKIT_RUN` | `macbox-run-uikit-app`, else `runtime/uikit/run-uikit-app.sh` | |

## 2. E2B templates / Docker image (`templates/*`, `docker/Dockerfile`)

**Build time.** Run once, as root or with sudo; it needs network:

```sh
/opt/macbox/runtime/desktop/setup-desktop.sh
```

- **Time and disk:** measured at 16–53 s on a 2-vCPU E2B sandbox, mostly apt. It adds about
  0.1 GB of disk, mostly GTK 3 and its icons.
- **Packages:** xfwm4, picom, hsetroot, dbus-x11, python3-gi, gir1.2-gtk-3.0, python3-xlib,
  librsvg2-common, xz-utils, and fonts-inter if Inter is missing.
- **Downloads:** the WhiteSur theme and the wallpaper, both SHA-256-pinned in `assets.lock`.
- **Offline builds:** pre-seed `MACBOX_DESKTOP_CACHE` with the two files, named by their sha256.

**Boot time.** Have the template's start command, or `docker/entrypoint.sh` when
`MACBOX_START_XVFB=1`, run:

```sh
DISPLAY=:99 /opt/macbox/runtime/desktop/start-desktop.sh     # prints DESKTOP_READY=1 last
```

- **Ordering:** run it *before* anything else starts an Xvfb on `:99`. If an X server is already
  there, the script keeps it, whatever its size and MIT-SHM setting.
- **Cost:** 0.5–0.9 s (measured). A second call does nothing (~0.16 s). Adds about 80 MB of
  RAM (`free`), 105 MB PSS, and about 0.3 % of a core when idle.
- **Readiness:** the script waits until the WM, compositor, menu bar and dock are up before it
  returns.
- **E2B snapshots:** if the template snapshots a running sandbox, start the desktop before the
  snapshot so sandboxes resume with it already drawn.

**Entrypoint change.** `docker/entrypoint.sh` currently starts `Xvfb $DISPLAY -screen 0
1920x1080x24` *with* MIT-SHM. For Darling images, replace that with `start-desktop.sh`, or at
least add `-extension MIT-SHM`; see §5.

## 3. `macbox --backend darling boot` (`crates/macbox-darling`)

**3a. Who owns the display.**
- **Today:** `DarlingConfig::display = None` spawns a private Xvfb (1280x800) and nothing
  decorates it.
- **Proposal:** when `MACBOX_DESKTOP=mac` (or a new `DarlingConfig::desktop` field), `boot`
  runs `start-desktop.sh` with `DISPLAY=:<free N>` and `MACBOX_SCREEN=WxH` from
  `config.screen`, then uses that display as if it were external. `bare` keeps today's path.
- **Default screen:** make it 1512x982 in mac mode. The script prints `DISPLAY=` and
  `DESKTOP_READY=1`.
- **Shutdown:** `start-desktop.sh stop --all` stops everything, including the Xvfb it started.

**3b. Window discovery must use EWMH under a window manager (required).**
- **Why the current code breaks:** `xserver.rs::windows()` lists the root's direct children.
  A dump in E2B (`xwininfo -root -children`, desktop plus Notes plus the Simulator) shows 16
  children:
  - **xfwm4 frames, no name:** one per managed window, including the menu bar (1512x24+0+0)
    and the dock (387x107 at the bottom). Every title lives on the client child *inside* its
    frame.
  - **xfwm4 helpers:** four 1 px screen-edge windows (`1x982+-1+0`, `1x982+1512+0`,
    `1512x1+0+-1`, `1512x1+0+982`) and some off-screen windows.
  - **Small helpers:** a 1x1 window for picom and 10x10 ones for GTK clients.

  picom's Composite Overlay Window (`0x3f`) is **not** listed by QueryTree. Captures of the root
  still show the composited image.
- **Fix:**
  - Read `_NET_CLIENT_LIST`, or `_NET_CLIENT_LIST_STACKING` for z-order, from the root. Those
    are the app (client) windows.
  - Get their absolute rects with `TranslateCoordinates(client, root, 0, 0)`.
  - Skip `WM_CLASS` `macbox-shell`, and skip types `_NET_WM_WINDOW_TYPE_DOCK` and `_DESKTOP`.
  - The Simulator is a client too (`macbox-simulator`/`Simulator`). An iOS app embedded in it is
    *not* in the client list. Find it with `simulator.py --ctl status` (`app.window`,
    `app.content_origin`).
  - Fall back to QueryTree only when `_NET_SUPPORTING_WM_CHECK` is absent, which means bare mode.
- **Same bug in `runtime/gui/run-gui-app.sh`:** without `-t`, it picks "the first new visible
  window", which under a WM is a frame or an xfwm4 helper. In E2B it reported `0x200227`, an
  xfwm4 id. Always pass `-t <title regex>`, or switch it to the client list. Same for
  `run-uikit-app.sh`.

**3c. Focus.**
- **WM case:** xfwm4 now focuses new windows and focuses on click, so Darling's June AppKit gets
  its `FocusIn` and key windows work.
- **Stop the helper:** `runtime/uikit/tools/focus-new-windows.sh` is only needed *without* a WM.
  Under the desktop it polls `xdotool search` every 50 ms and steals focus for every new mapped
  window (menus, the Simulator). The Simulator stops it after it embeds an app; set
  `MACBOX_SIM_KEEP_FOCUS_HELPER=1` to keep it.
- **Proposal:** `run-uikit-app.sh` should skip starting it when `_NET_SUPPORTING_WM_CHECK` is set.

**3d. Coordinates.**
- **Screen-coordinate input:** XTEST works unchanged.
- **Window-relative input:** client positions now include a title-bar offset. On June debs a
  Mac window's content starts about 28 px (WM title) + 23 px (Darling's menu strip) below the
  frame top. Compute positions from the *client* window's absolute origin: XTranslateCoordinates,
  or `xwininfo -id <client>` "Absolute upper-left".
- **Do not use `xdotool getwindowgeometry` for reparented clients.** In E2B it reported
  `+477+286` for a client whose real origin was `476,258`, off by the title-bar height.
  `run-gui-app.sh` prints its `WINDOW_GEOMETRY` this way, so that line is wrong under the desktop
  and should switch to `xwininfo` or XTranslateCoordinates.
- **Screenshots:** root captures (`import -window root`, XGetImage on root) show the composited
  desktop, as verified in E2B.

**3e. iOS apps.**
- **Opening an iOS app:** use the Simulator instead of a bare window:

  ```sh
  python3 /opt/macbox/runtime/desktop/simulator/simulator.py --app ~/Applications/iOS/MyApp.app &
  # or, if the Simulator is already running:
  python3 /opt/macbox/runtime/desktop/simulator/simulator.py --ctl launch ~/Applications/iOS/MyApp.app
  python3 /opt/macbox/runtime/desktop/simulator/simulator.py --ctl status   # JSON, see below
  ```

- **What `status` returns:**
  - `screen`, the 393x852 device screen in root coordinates;
  - `app_area`, below the status bar;
  - `app.content_origin`, the root position of the app's UIWindow (0,0), so a tap at UIKit
    point (x,y) is at `content_origin + (x,y)`;
  - `home_button`;
  - `home_icons`, each icon's centre;
  - `app.window`, the X id of the embedded app window, for window-relative capture.
- **Other commands:** `home`, `screenshot [file]` (crops exactly the device screen) and
  `embed <wid>`, which adopts an app window that is already running.

## 4. Mac title bars: one bar, not two (task item 3)

- **Darling draws no title bar.** On the June-2026 debs it creates plain, managed X11 windows
  (`_NET_WM_WINDOW_TYPE_NORMAL`, no Motif hints, not override-redirect), so xfwm4 decorates them.
- **What the grey band is:** on June debs it measures 23 px of #E5E5E5 under the title. We
  identify it as Cocotron's **in-window main-menu strip**, not a title bar. That identification is
  inferred from the HEAD source: `NSMainMenuView +menuHeight` returns 22, plus a 1 px edge, and
  HEAD hides the strip while the menu has no items (`-[NSWindow hasMainMenu]`). The June source
  was not checked.
- **How it is handled:**
  - **Mac apps:** `setup-desktop.sh` recolours the WhiteSur title bar to #E5E5E5
    (`MACBOX_TITLEBAR_COLOR`). Title and strip then read as one macOS-style unified toolbar, with
    traffic lights on the left and the title centred.
  - **iOS apps:** the Simulator clips the strip, detecting it by its colour
    (`MACBOX_SIM_STRIP` overrides).
- **Darling upstream:** if Darling ever draws its own decorations, the WM's should be dropped
  with `_MOTIF_WM_HINTS` on those windows. Today there is nothing to drop.

## 5. MIT-SHM decision

| Darling | Xvfb MIT-SHM | why |
|---|---|---|
| June-2026 debs (`0.1.20260609~noble`) | **off** (`-extension MIT-SHM`, the default) | Apps run in Darling's own IPC namespace. Mesa's software EGL then cannot attach to the X server's SysV shm ("Failed to attach to x11 shm") and windows stay black. Measured by `crates/macbox-darling` and `runtime/gui`. |
| HEAD with the in-process X backend | **not measured here**; keep it off (`MACBOX_XVFB_SHM=1` keeps MIT-SHM for whoever tests it) | Untested with this desktop. Off costs nothing measurable here: xfwm4, picom (xrender) and GTK do not need MIT-SHM. |

## 6. What the desktop does not do (yet)

- **Mac app menus:** a Mac app's real NSMenu items still appear in Darling's in-window strip, not
  in the top menu bar. The top bar shows the app's name and generic menus, plus working Window
  and app menus: Hide, Quit, Minimize, Zoom and the window list.
- **Dock items with no command:** Files, Terminal (unless `x-terminal-emulator` exists), Notes
  and Settings are pinned decorations. Clicking one activates a matching running app if there is
  one. A running app that is not pinned appears after the separator with its bundle icon, or a
  lettered one.
- **Sizes and timing:**
  - The Simulator renders at 1:1 (393x852 points) and does not scale.
  - On June debs, UIKit content keeps the size the app gave its UIWindow; the area below it is
    filled with the app's own edge colour.
  - `uikit_tap` quits by itself after 180 s, and the Simulator then shows the home screen again.
