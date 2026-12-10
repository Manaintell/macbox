# Integrating runtime/assets

How `crates/macbox-darling` (install and launch) and `runtime/uikit` should call the asset-catalog
pieces. This directory does not change either of them. The calls below are proposals with exact
hook points.

There are two pieces:

| piece | when it runs | what it does |
|---|---|---|
| `car-extract extract <Assets.car> <dir>` | once, at install time, on the host (Linux) | writes loose `name[@Nx][~idiom].png` files next to the catalog, plus `macbox-assets/` (`index.plist`, `colors.json`, every dark/idiom variant, vectors, data assets) |
| `libmacbox_assets.dylib` (the shim) | in the app process, under Darling | wraps `+[NSImage imageNamed:]` and adds `+[NSColor colorNamed:(bundle:)]`, `+[UIImage imageNamed:(inBundle:compatibleWithTraitCollection:)]` and `+[UIColor colorNamed:(inBundle:compatibleWithTraitCollection:)]`, all backed by `macbox-assets/index.plist` |

The loose files alone are enough for `+[NSImage imageNamed:]` in light mode, because Cocotron
already finds `name.png` through `-[NSBundle pathForImageResource:]`. Named colours, every UIKit
lookup, dark variants and correct point sizes for `@2x`-only images all need the shim. Measured
results are in README.md, "Test results".

## 1. crates/macbox-darling: install

Hook point: `DarlingBackend::install_blocking` in `crates/macbox-darling/src/backend.rs`, right
after `bundle::copy_tree_safe(&src_app, &staged)?;` and before the staged bundle is renamed into
place. At that point the bundle is a private copy, so writing into it is safe and the result moves
in atomically.

```rust
// After copy_tree_safe(&src_app, &staged)?;
// Convert every compiled asset catalog in the bundle: the app's own, plus those of embedded
// frameworks, plug-ins and resource bundles. Each catalog's loose files go next to it, because
// imageNamed:/inBundle: lookups are per bundle.
for car in walk(&staged).filter(|p| p.file_name() == Some("Assets.car".as_ref())) {
    let dir = car.parent().unwrap();
    let idiom = if info.is_ios_app { "phone" } else { "mac" };   // UIDeviceFamily / LSRequiresIPhoneOS
    let out = Command::new(&cfg.car_extract)                      // e.g. /opt/macbox/bin/car-extract
        .args([car.as_os_str(), dir.as_os_str(), "--primary-idiom".as_ref(), idiom.as_ref()])
        .output()?;
    if !out.status.success() { tracing::warn!(?car, "asset catalog conversion failed: {}", String::from_utf8_lossy(&out.stderr)); }
    // stdout is one JSON line: {"renditions":..,"images":..,"colors":..,"failed":..,"failures":[..]}
}
```

Notes:

- **Overwriting.** The default is `keep_existing`: a loose file the app already ships is never
  overwritten. Pass `--overwrite` only for re-installs of a bundle that this step converted before.
- **Cost.** It took 16.8 s in total for all 65 `/System/Applications` catalogs (24,808 renditions, 269 MB of
  output) on the development Mac. A typical app catalog takes well under a second. The output size is the
  decoded PNGs and is bounded by the catalog's pixel count.
- **Linking against it.** `car-extract` is also a library (`car_extract::{car, extract}`), so
  macbox-darling can depend on it by path instead of spawning it. It is a separate Cargo workspace
  (`runtime/assets/car-extract/Cargo.toml` has its own `[workspace]`). To use it as a library, add it
  to the root workspace as a path dependency, or keep calling the binary.
- **Failures** never block the install. Unsupported codecs are listed in `failures` per rendition:
  `palette-img`, `jpeg-lzfse`, `astc`, `hevc`, `dxtc` and legacy `deepmap-lzfse`. None of them
  occurred in the 65 Apple catalogs.

## 2. crates/macbox-darling: launch

Hook point: `launch_argv` / `launch_script` in `backend.rs`. The `darling shell /bin/sh -c` script
is the place to export environment variables for the app, because they must be set inside Darling.

```rust
pub fn launch_script(token: &str, assets: Option<&AssetsEnv>) -> String {
    let mut s = String::new();
    if let Some(a) = assets {
        // path as seen inside the prefix, e.g. /usr/local/lib/macbox/libmacbox_assets.dylib
        s += &format!("export DYLD_INSERT_LIBRARIES={}; ", a.shim_in_prefix);
        if let Some(ap) = &a.appearance { s += &format!("export MACBOX_APPEARANCE={ap}; "); } // "dark" | "light"
        if let Some(i) = &a.idiom { s += &format!("export MACBOX_IDIOM={i}; "); }          // "phone" | "pad" | "mac"
    }
    s + &format!("echo {PID_MARKER}{token}=$$; exec \"$0\" \"$@\"")
}
```

- Install the shim once per prefix: copy `libmacbox_assets.dylib` to
  `<prefix>/usr/local/lib/macbox/` when the backend boots. Never put it inside an app bundle. It is
  linked by `mac-cc`, so it carries the `__TEXT,__macbox_test` test-build marker, and publish tooling
  refuses any bundle that contains such a Mach-O (runtime/sdk/README.md). It is built by `runtime/assets/shim/build.sh`
  with `runtime/scripts/mac-cc`.
- If `DYLD_INSERT_LIBRARIES` is already set (another macbox shim), join the values with `:`.
- **Appearance** is read once per lookup, not tracked live. A session setting such as "dark mode"
  should export `MACBOX_APPEARANCE=dark` and relaunch the app. The shim also honours the macOS
  default `AppleInterfaceStyle=Dark` in the app's defaults domain.

## 3. runtime/uikit

Choose one of the following:

- **Inject (no UIKit rebuild).** In `run-uikit-app.sh`, add
  `DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot/<path>/libmacbox_assets.dylib` to the environment of the
  `darling shell` command. This is what `runtime/assets/tests/e2e.sh` does.
- **Compile it into UIKit.** Add `runtime/assets/shim/macbox_assets_shim.m` to the `ext/` sources
  that `build-uikit.sh` compiles into UIKit.framework. Its constructor installs the hooks. It uses
  only the ObjC runtime and Foundation, and it guards every AppKit/UIKit call with
  `objc_getClass` / `respondsToSelector:`. Once this UIKit gains a real `+[UIImage imageNamed:]`,
  the shim wraps it instead of replacing it: it calls the original first and falls back to the
  index.
- **App install.** `build-app.sh --bundle` and any installer of user `.app`s should run
  `car-extract extract <app>/Assets.car <app> --primary-idiom phone`. For iPad-first apps, use
  `--primary-idiom pad` or set `MACBOX_IDIOM=pad`.

**Composition with runtime/uikit's own `imageNamed:`.** At the time of writing, `runtime/uikit/ext`
has uncommitted work in progress (`MacboxUIKitImage.m`, `MacboxUIKitView.m`). It adds a loose-file
`+[UIImage imageNamed:(inBundle:…)]` (name, name.png, name@2x.png) and a `+[UIColor colorNamed:]` that
returns nil. The shim composes with both:
- it wraps them and calls them first;
- it falls back to the index when they return nil, which is always the case for colours;
- it asks the index first when dark mode is wanted and the catalog has a dark variant, so the light
  loose file does not win.

That combination was **not** run in E2B. The E2B template predates that work.

UIKit gets `UIImage` from `imageWithCGImage:scale:orientation:`, with the CGImage decoded by
Cocotron's `NSBitmapImageRep`. The scale is the variant's scale, so `size` is in points. The idiom
order is the wanted idiom, then universal, then (for pad) phone. The scale order is the smallest
scale at or above `UIScreen.scale` (or `MACBOX_SCALE`), else the largest.

## 4. SwiftUI (`Image("x")`, `Color("x")`)

The ObjC shim does **not** cover SwiftUI. On Apple platforms SwiftUI resolves catalog names
through CoreUI directly, not through `imageNamed:`. Darling's SwiftUI is OpenSwiftUI (see
`runtime/swiftui/ABI-GAP.md`). The hook point is OpenSwiftUI's named-image and named-colour
providers (`Image(_:bundle:)`, `Color(_:bundle:)`). Make them call `+[UIImage imageNamed:inBundle:…]`
/ `+[NSImage imageNamed:]` and `+[UIColor colorNamed:…]` / `+[NSColor colorNamed:bundle:]`, which the
shim provides, or have them read `macbox-assets/index.plist` themselves (format below). This has not
been built or measured here.

## 5. `macbox-assets/index.plist` format (version 1)

```text
format = 1
generator = "car-extract 0.1.0"
colors = { <name> = { <appearance>[~idiom] = { space = "srgb"|"p3"|"gray gamma 22"|…, components = [..], srgb = [r,g,b,a] } } }
images = { <name> = [ { file = "macbox-assets/img/<appearance>/<name>@2x~ipad.png", scale = 2, idiom = "pad",
                        appearance = "any"|"light"|"dark"|"any-hc"|"dark-hc"|"tinted", width = px, height = px,
                        template = bool, [vector = true] } ] }
data   = { <name> = { file = "macbox-assets/data/<name>", uti = "<CSI name>" } }
```

`srgb` is what a runtime without colour management should use. For Display P3 it is converted to sRGB
and clamped, which matches macOS's `colorUsingColorSpace:sRGB`. Gray values map to `(v, v, v, a)`, which
also matches macOS. Paths are relative to the directory that holds `Assets.car`, which is the bundle's
`resourcePath`.
