# Integrating runtime/fonts (for the owners of crates/macbox-darling and runtime/uikit)

Nothing outside `runtime/fonts/` was changed. This file says what to add where. Measurements and
the reasons behind each piece are in [README.md](README.md).

## What a sandbox needs

1. **At template build time** (root, network). The installer downloads only pinned, SHA-256
   checked files (about 70 MB with CJK), installs `/etc/fonts/conf.d/20-macbox-apple-font-map.conf`,
   and runs `fc-cache`.
   ```sh
   SHIM=$(runtime/fonts/shim/build-shim.sh /tmp/macbox-fonts-build)   # needs clang-18 + ld64.lld + Darling (mac-cc)
   sudo runtime/fonts/install-fonts.sh --with-cjk --shim "$SHIM" --cache /var/cache/macbox-fonts
   ```
   It leaves:
   - `/usr/local/share/fonts/macbox/*.ttf|otf`: substitutes (Liberation, Inter, Gelasio,
     JetBrains Mono, Nunito Sans, Nunito, Noto Emoji, Noto Sans CJK)
   - `/usr/local/share/macbox-fonts/icons/`: Phosphor and Tabler icon fonts
   - `/usr/local/share/macbox-fonts/symbols/sf-symbols-map.json`
   - `/usr/local/share/macbox-fonts/licenses/`
   - `/usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib`

   The install must be **system-wide**. Darling apps see `HOME=/Users/<user>`, so per-user
   fontconfig locations do not reach them.

2. **At app launch**, one or both of:
   - **Shim (recommended):** set
     `DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot/usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib`
     (a *Darling* path) in the app's environment. It covers bundled fonts (`UIAppFonts`,
     `ATSApplicationFontsPath`), run-time registration, PostScript and full names, Apple names,
     `UIFont` family API and SF Symbols.
     - `DYLD_INSERT_LIBRARIES` on `darling shell` also loads the dylib (with Foundation, CoreText
       and CoreGraphics) into the `/bin/sh` that `darling shell` starts, and into any other
       process that inherits it. The shim does nothing there: it installs only when `NSFont` or
       `UIFont` exists. But those processes pay the load cost. Better: set the variable only on
       the app's `exec` inside the `sh -c` script, for example
       `exec env DYLD_INSERT_LIBRARIES=... "$0" "$@"`.
   - **Launcher step only** (no code injected): `eval "$(runtime/fonts/register-app-fonts.sh
     <Linux path of App.app>)"` gives `FONTCONFIG_FILE=...` for that bundle. It covers bundled
     fonts requested by family name or `Family-Style` PostScript name.
     - It does not cover full names, run-time registration, other PostScript names, `UIFont`
       family queries or symbols.
     - It is safe to combine with the shim.

Optional environment: `MACBOX_FONTS_TRACE=1` (log to stderr), `MACBOX_FONTS_DISABLE=1`,
`MACBOX_SYMBOLS_DISABLE=1`, `MACBOX_FONTS_HOME=<Linux dir>` (default
`/usr/local/share/macbox-fonts`).

## crates/macbox-darling

- **Template** (`templates/e2b-darling`, `docker/Dockerfile`): add the two commands of step 1.
  Run them after Darling is installed, because `build-shim.sh` links against
  `/usr/libexec/darling`.
- **Launch:** `DarlingBackend::launch` already appends `self.cfg.app_env` to the launch
  environment (`crates/macbox-darling/src/backend.rs`, the `env.extend(self.cfg.app_env...)`
  line before `launch_argv`). The smallest change is a default in `DarlingConfig`:
  ```rust
  // when /usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib exists on the host:
  app_env.push(("DYLD_INSERT_LIBRARIES".into(),
                "/Volumes/SystemRoot/usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib".into()));
  ```
  - Do not overwrite an existing `DYLD_INSERT_LIBRARIES`. Join with `:`.
  - Allow turning it off (for example `MACBOX_DARLING_FONTS=0`), so a misbehaving app can be run
    without the shim.
- **Launcher-only alternative** (or in addition): at `install`, after the bundle is copied into
  `<prefix>/Applications/X.app`, run
  `register-app-fonts.sh <prefix>/Applications/X.app --state-dir <state_dir>/fonts`.
  - It prints `export FONTCONFIG_FILE=<path>`. Store that path in the session state and add
    `FONTCONFIG_FILE` to the launch env of that bundle.
  - The bundle path is a Linux path (the prefix on the host). Fontconfig needs Linux paths.
- **Do not** pass Darling paths (`/Volumes/SystemRoot/...` or `/Applications/...`) to fontconfig.
  The native library resolves Linux paths only. This is why Cocotron's own
  `ATSApplicationFontsPath` support fails.
- **Tests to copy:** `runtime/fonts/tests/run-e2e.sh` is self-contained. It needs `sudo`, Xvfb and
  the `runtime/gui` scripts at `/opt/macbox/runtime/gui` or next to `runtime/fonts`. It prints
  `RESULT diff <run> row=<i> req=<font> pixels=<n>` lines; the control row must be 0 and every
  other row must be greater than 0.

## runtime/uikit

- **`fonts/99-macbox-apple-system-font.conf`** (San Francisco → Inter) and
  `ext/MacboxUIKitFonts.m` (bold system font) stay as they are. They are compatible:
  - `20-macbox-apple-font-map.conf` maps the same San Francisco names to Inter, and maps
    `SF Pro Display`/`.SF NS Display` to **Inter Display** (measured +0.9% width against SF Pro
    Display, against +10.7% for Inter).
  - The bold fix looks faces up by fontconfig pattern strings (`Inter:style=Bold...`). The shim
    passes any name containing `:` or `=` straight to the original lookup.
  - Verified together under map + shim: `runtime/uikit/apps/uikit_fonts.m` with
    `MACBOX_UIKIT_TRACE_FONTS=1` logged
    `bold system font: family San Francisco, 18 faces, bold face Inter:style=Bold...`, and
    `+boldSystemFontOfSize:` returned that face. The 18 faces are Ubuntu's Inter OTFs plus the
    Inter 4.1 TTFs this installer adds. `fc-match 'San Francisco:bold'` gives `Inter-Bold.ttf`.
- **`e2b/build.mjs`:** add step 1 after `install-fonts.sh` of `runtime/uikit/fonts`. Keep both;
  the uikit installer only adds Inter and the alias file.
- **`run-uikit-app.sh`:** before `exec "$GUI/run-gui-app.sh"`, export
  `DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot/usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib`
  when that file exists. `run-gui-app.sh` passes the environment through `darling shell`
  (verified: the UIKit app had the shim loaded in run B). For the launcher-only path, add
  `eval "$(…/register-app-fonts.sh "$APP")"` there too. It reads the flat iOS bundle's
  `Info.plist` `UIAppFonts`.
- **Compiling the shim into UIKit.framework** instead of injecting it would also work, because
  the code only uses the ObjC runtime and C functions. But `shim/macbox_fonts_decls.h` is a
  clean-room header for `mac-cc` and conflicts with Darling's SDK headers that `build-uikit.sh`
  uses. The `__DATA,__interpose` section also has no effect in a non-inserted image. Keep it a
  separate dylib.
- **API the shim adds to UIKit** only when missing (`class_addMethod`; nothing is replaced):
  - `-[UIFont familyName]`, `+familyNames`, `+fontNamesForFamilyName:`
  - `+[UIImage systemImageNamed:]` and its `withConfiguration:` / `compatibleWithTraitCollection:`
    forms
  - `-imageWithConfiguration:`, `-imageByApplyingSymbolConfiguration:`, `-imageWithTintColor:`,
    `-imageWithRenderingMode:`, `-isSymbolImage`
  - the class `UIImageSymbolConfiguration`, created when absent

  If UIKit later implements any of these, UIKit's version wins.
- **For a future `UIImageView`:** symbol images are ordinary `UIImage`s built from
  `CGImageRef`, 1x scale, size about 1.2 x point size. The tint is baked in: black by default, or
  the configuration's colour. `-imageWithRenderingMode:` returns the same image.

## Recommended follow-ups (outside runtime/fonts)

1. **Glyph fallback in Cocotron** (the largest remaining gap). Text is drawn in one face. Missing
   glyphs (CJK in a Latin UI font, emoji) are dropped with zero advance. A per-run cascade using
   `FcFontSort` on `O2FontSharedFontConfig()` in the Onyx2D layout path would fix mixed-script
   text. Non-BMP code points also need surrogate-pair handling: they measured width 0 in every
   font.
2. **`CTFontManagerRegisterFontsForURLs` / `CTFontManagerRegisterFontURLs` /
   `CTFontManagerCopyAvailablePostScriptNames`** are not exported by Darling's CoreText. Apps
   that import them fail to load, and interposition cannot add a missing export. They need to be
   added to Darling's CoreText; the shim's registry functions can back them.
3. **`fontWithName:` returns non-nil for unknown names** (`FcFontMatch` always matches). Apple
   returns nil. The shim leaves this unchanged, because changing it could break Darling's own
   callers. A strict mode could compare the request against the shim's name table.
