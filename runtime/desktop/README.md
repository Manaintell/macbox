# runtime/desktop: a Mac-style desktop and iPhone-style Simulator for the sandbox screen

The sandbox's own X display (Xvfb) now looks like a Mac running the Simulator, so screenshots,
streams and agents see the same desktop a person would. The desktop has:

- **Menu bar:** our own box mark, the focused app's name in bold, menus, and status glyphs with
  a clock on the right.
- **Dock:** centred, with a frosted shelf, running-app dots and hover labels.
- **Wallpaper:** a public-domain landscape.
- **Window chrome:** title bars with red/yellow/green buttons and centred titles, rounded corners
  and soft shadows.
- **iPhone-style Simulator window:** iOS (UIKit-on-Darling) apps run inside it at 393x852
  points, under a status bar and above a home indicator. Its home screen lists the installed iOS
  apps.

Everything is drawn inside the X display. Nothing from Apple is used: no logo, wallpaper, icons,
SF fonts or device artwork.

![desktop with a Mac app and the Simulator](screenshots/06-final-desktop.png)

## Files

| path | what |
|---|---|
| `setup-desktop.sh` | one-time install on Ubuntu 24.04: apt packages, plus pinned downloads checked against `assets.lock` (SHA-256) |
| `start-desktop.sh` | `start` (default), `stop [--all]`, `status`, `restart`. Idempotent. Prints `DESKTOP_READY=1` |
| `assets.lock` | every downloaded file, with URL and SHA-256 |
| `config/` | `xfwm4.xml` (xfconf defaults), `picom.conf`, `gtk-settings.ini` |
| `shell/macbox-shell.py` | menu bar and dock (one GTK 3 process, two windows) |
| `simulator/simulator.py` | the Simulator: device window, app embedding, home screen, control socket |
| `simulator/iphone-style-frame.png` | the frame design, rendered by `simulator.py --render-frame` |
| `lib/mbdraw.py` | cairo drawing: the icons, glyphs and device frame, all our own designs |
| `lib/mbx.py` | EWMH helpers (python-xlib); app names from the `.app` bundle's `CFBundleName` |
| `lib/mbtool.py` | wallpaper pre-scaling, title-bar recolouring, readiness waits |
| `INTEGRATION.md` | how `macbox --backend darling boot`, the templates and Docker should use this |
| `screenshots/` | proof images from a fresh E2B sandbox (below) |

## Use

```sh
sudo runtime/desktop/setup-desktop.sh            # once (template build)
DISPLAY=:99 runtime/desktop/start-desktop.sh     # every boot; ~0.5 s warm
MACBOX_DESKTOP=bare runtime/desktop/start-desktop.sh   # old black screen (just Xvfb)

# a Mac app: unchanged, it just gets a themed title bar
runtime/gui/run-gui-app.sh -t "macbox Notes" NotesApp.app

# iOS apps: flat .app bundles in ~/Applications/iOS appear on the Simulator's home screen
python3 runtime/desktop/simulator/simulator.py &                       # home screen
python3 runtime/desktop/simulator/simulator.py --ctl launch ~/Applications/iOS/TapSim.app
python3 runtime/desktop/simulator/simulator.py --ctl status            # JSON: screen rect, app origin, icons
python3 runtime/desktop/simulator/simulator.py --ctl home | screenshot [out.png] | quit
```

**Tapping a UIKit point.** A tap at UIKit point (x, y) is a click at
`status.app.content_origin + (x, y)`, for example
`xdotool mousemove $((CX+195)) $((CY+240)) click 1`.

**Clicks inside the Simulator.**
- **Inside the app:** clicks reach the app directly, because its X window is *inside* the
  Simulator window.
- **Elsewhere on the device:** a click on the home-indicator band, or the toolbar's house icon,
  goes Home. Dragging the toolbar or the bezel moves the window.

## Design

| piece | choice | why |
|---|---|---|
| X server | Xvfb 1512x982x24 (14" MacBook logical size), `-dpi 96`, `-extension MIT-SHM` | A 393x852 device at 1:1, plus its toolbar, needs about 950 px of height. For MIT-SHM, see INTEGRATION.md §5. |
| window manager | **xfwm4** 4.18 with its compositor **off**; WhiteSur-Light xfwm4 theme; buttons `CHM\|` (close, minimise, zoom on the left); title centred, Inter Semi-Bold | Themeable and EWMH-complete; the WhiteSur theme exists for it. Measured RSS is 94 MB, mostly shared GTK pages; see the PSS figures below. Its settings come from xfconf, so a D-Bus session is started. |
| compositor | **picom** v10, `xrender` backend: corner radius 11, shadow radius 12 (subtle), excluding docks and the Simulator | xfwm4's compositor cannot round bottom corners; picom can, and adds shadows with no GL, at 7 MB RSS. picom v10's xrender shadow kernel fades out at large radii (24 and 40 were barely visible in E2B), so shadows stay small; the Simulator and dock draw their own soft shadows. The `glx` backend was tried: about 150 MB RSS and constant llvmpipe CPU, so it was rejected. |
| menu bar and dock | our own GTK 3 + cairo program (`shell/`) | Stock panels (xfce4-panel, plank) cannot match the look without many dependencies. Plank also needs bamf. The "vibrancy" is a pre-blurred copy of the wallpaper with a white tint, so it needs no compositor blur. |
| Mac title bars | xfwm4's. WhiteSur's title bar is recoloured to #E5E5E5 to merge with Darling's in-window menu strip | Darling (June debs) draws no title bar of its own; see INTEGRATION.md §4. |
| Simulator | a GTK 3 ARGB window (undecorated, with its own Simulator-style toolbar) plus a depth-24 child "app area" window. The app's X window is `XReparentWindow`ed into that child at `(0, -23)`, which clips Darling's menu strip | The app keeps real X input with exact coordinates, and the window moves as one piece. The status bar, island pill, home indicator and unpainted areas are drawn around it in the app's sampled edge colours. |
| fonts | Inter (SIL OFL), from `runtime/fonts` or `fonts-inter` | the UI font; no SF |

## Measured (fresh `macbox-uikit` E2B sandbox, 2 vCPU / 4 GB)

All of this comes from a private E2B harness (not in the repository) that runs these steps in a fresh sandbox:

1. `setup-desktop.sh` from scratch, then `start-desktop.sh`.
2. Build `examples/darling-notes` and run it. Type two notes.
3. Build `uikit_tap` and `uikit_touch` as iOS-simulator bundles in `~/Applications/iOS`.
4. Start the Simulator and **click the TapSim icon on its home screen**.
5. Click "Tap me" twice inside the Simulator, then press Home and reopen the app.
6. Take screenshots and measure.

| metric | result |
|---|---|
| `setup-desktop.sh` from scratch (apt + 2 downloads + theme install) | 15-50 s across four fresh sandboxes (apt speed varies) |
| disk added | ~0.1 GB (df): 120 packages including GTK 3 and the Adwaita icons; `/usr/share/themes/WhiteSur-Light` 1.2 MB; `/usr/local/share/macbox-desktop` 9.4 MB |
| `start-desktop.sh`, first start after setup | 0.69-0.87 s |
| `start-desktop.sh`, warm restart | **0.53 s** (target < 3 s) |
| `start-desktop.sh` when already running (idempotent no-op) | 0.16-0.19 s |
| Simulator start (process to control socket up) | 0.32-0.37 s |
| RAM added by the desktop (`free` used: bare Xvfb vs desktop) | **+80 MB** (376-378 -> 458-459 MB) |
| PSS of the desktop processes (xfwm4, picom, shell, dbus, xfconfd) | 105-109 MB; 124-142 MB with the Simulator running (target < 250 MB) |
| RSS per process (with apps) | xfwm4 94 MB (shared GTK pages), shell 63 MB, Simulator 58 MB, picom 7 MB, xfconfd 6 MB, dbus 2.5 MB |
| idle CPU of all desktop processes, 10 s window | 2-3 ticks = **0.2-0.3 % of one core** (Xvfb 14 ticks, about 1.4 %) |
| tap through the Simulator | TapSim opened from its home-screen icon; two clicks on "Tap me" -> `uikit_tap: TAP 1 received`, `TAP 2 received`; Home hides the app (`visible=false`) and its icon brings it back with its state ("Taps: 2") |

**Known issue, not caused by the desktop.** In `02-mac-notes.png`, only the first note
("Buy milk") is added. The second click into the text field does not start editing again. This
is the same failure as the repository's `darling-mac-notes` eval (`known_issue`, bare display,
`['Buy milk']`), and it reproduces here with the window manager and compositor stopped, so it is
a Darling June-2026 AppKit text-field problem.

**Window positions under the WM.** Use the client window's absolute origin from `xwininfo`
("Absolute upper-left") or XTranslateCoordinates. `xdotool getwindowgeometry` reported y = 286
for a client actually at y = 258, so it is off by the title-bar height.

## Screenshots (`screenshots/`, from a fresh E2B sandbox)

| file | shows |
|---|---|
| `01-desktop-empty.png` | the desktop right after `start-desktop.sh`: wallpaper, menu bar, dock |
| `02-mac-notes.png` | `examples/darling-notes` with the themed title bar, rounded corners and shadow; a note typed and added through the desktop |
| `03-simulator-home.png` | the Simulator's home screen with the two installed iOS apps (own bundle icon or lettered placeholder) |
| `04-simulator-app-launched.png` | TapSim opened by clicking its home-screen icon, embedded under the status bar |
| `05-simulator-after-tap.png` | after two clicks on "Tap me" through the Simulator: the label reads "Taps: 2" and the app log has `TAP 1`, `TAP 2` |
| `06-final-desktop.png` | everything together: the Mac app focused (menu bar shows its name) and the iPhone-style Simulator running the iOS app |
| `07-no-compositor-simulator-home.png` | after `stop --all`, `MACBOX_DESKTOP_COMPOSITOR=0 MACBOX_SIMULATOR=1`: no picom (square corners, no shadows). The dock and Simulator paint the wallpaper behind themselves, so they still look right. TapSim shows its own bundle icon (`AppIcon60x60@2x.png`); Touchpad has none, so it gets the lettered placeholder |

## Licenses of every asset

| asset | source | license | how it is used |
|---|---|---|---|
| WhiteSur-Light GTK 3 + xfwm4 theme | [vinceliuice/WhiteSur-gtk-theme](https://github.com/vinceliuice/WhiteSur-gtk-theme) @ `d5782652` (`release/WhiteSur-Light.tar.xz`), pinned in `assets.lock` | **MIT**, "Copyright (c) 2021 WhiteSur Developers". The task assumed GPL-3.0, but the repository's COPYING is MIT at this pin. | Downloaded at setup into `/usr/share/themes/WhiteSur-Light` with its `COPYING` and a `SOURCE.macbox` note. The xfwm4 title images are recoloured (#E5E5E5) at install time. Only `gtk-3.0`, `xfwm4` and `index.theme` are installed. |
| Wallpaper "Moraine Lake 17092005.jpg" | [Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Moraine_Lake_17092005.jpg), by Gorgo | **Public domain** | Downloaded at setup (SHA-256 pinned), scaled to the screen; also used blurred behind the menu bar and dock, and cropped for the Simulator's home screen |
| Inter | rsms/inter (via `runtime/fonts` or Ubuntu `fonts-inter`) | SIL OFL 1.1 | the UI font for menus, titles, labels and the status bar |
| Dock icons, menu-bar and status glyphs, the box mark, iPhone-style frame, home-screen placeholder icons | drawn in code by `lib/mbdraw.py` and `simulator/simulator.py` (this repository) | the repository's license | Our own designs: generic folder, terminal, notepad, phone, gear and bin shapes. They do not copy any Apple icon, and the box mark is not the Apple logo. |
| xfwm4, picom, hsetroot, GTK 3, PyGObject, python-xlib, D-Bus | Ubuntu 24.04 packages (installed, not redistributed here) | GPL-2.0+ / MPL-2.0 / LGPL-2.1+ / MIT, per package | runtime only |

**Not used (on purpose).**
- **WhiteSur icon theme (GPL-3.0):** many of its app icons imitate Apple's (Terminal, TextEdit,
  Calendar, System Settings, Activity Monitor), so the dock uses our own drawings instead.
- **Apple assets:** no Apple wallpapers, SF fonts, logos, or device artwork.
- **Naming:** the Simulator calls itself "iPhone (macbox)" and labels the frame "iPhone-style". The
  name refers to the device class; it is not Apple's artwork.
