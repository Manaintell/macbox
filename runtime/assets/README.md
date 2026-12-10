# runtime/assets: asset catalogs (Assets.car) for apps running under Darling

Real macOS and iOS apps keep their images, app icons and named colours in an asset catalog. Xcode's
`actool` compiles `Assets.xcassets` into `Assets.car`, and at run time `UIImage imageNamed:`,
`NSImage imageNamed:`, `UIColor colorNamed:`, `NSColor colorNamed:` and SwiftUI `Image("x")` /
`Color("x")` read from it through Apple's private CoreUI framework. **Darling cannot read
`Assets.car`**, so without this directory an app's catalog images and colours are missing.

This directory contains:

- **`car-extract/`**: a Rust CLI and library (its own Cargo workspace). It reads every rendition of
  any `Assets.car`, decodes the bitmaps, and converts the catalog into loose files plus an index. It
  also writes test catalogs.
- **`shim/`**: `libmacbox_assets.dylib`, a clean-room ObjC library built with
  `runtime/scripts/mac-cc`. It gives Darling's AppKit and UIKit `imageNamed:` / `colorNamed:` that
  read the extracted files, including dark-mode variants.
- **`tests/`**: AppKit and UIKit test apps, plus `e2e.sh`, which ran the whole flow in E2B.
- **[INTEGRATION.md](INTEGRATION.md)**: where `crates/macbox-darling` (install and launch) and
  `runtime/uikit` should call these pieces.
- **`results/`**: the measured outputs quoted below. **`screenshots/`**: the E2B screenshots.

Status: built and measured on 2026-12-10.
- The reader matches Apple's `assetutil` on 65 of 65 Apple catalogs: 24,808 renditions, 0
  disagreements.
- Decoded pixels match macOS's own AppKit on 245 of 247 sampled images. 194 of those are bit-exact.
- In E2B, with the install-time conversion plus the shim, catalog images and named colours render in
  AppKit and UIKit test apps under Darling, in light and dark mode (see Test results).

## 1. Darling cannot read Assets.car (evidence)

| where | what the source / binary shows |
|---|---|
| Darling CoreUI, `src/private-frameworks/CoreUI/src/CUICatalog.m` at release tag `v0.1.20260608` (commit `e947f0d5`, the debs installed in the macbox templates), blob `65aa7763` | `CUICatalog` has no methods: `-methodSignatureForSelector:` returns `v@:` and `-forwardInvocation:` only does `NSLog(@"Stub called: %@ in %@", …)` (lines 24-32). At HEAD `e65f402b` it forwards to `DarlingStubForwardInvocation`. Every CoreUI catalog lookup is a no-op that returns nil. |
| Cocotron AppKit (`darling-cocotron`), the submodule pinned by `v0.1.20260608`: `c8d38d16a9f613d300157bebbab2b9501bc0c274`, `AppKit/NSImage.m` | `+imageNamed:` (line 345) loops over the main bundle and AppKit's bundle, calling `-[NSBundle pathForImageResource:]` (line 1276). That method only tries `name.<ext>` for each registered image file type. It never looks at Assets.car or `@2x` names, and has no appearance handling. |
| same commit, `AppKit/NSColor.subproj/` | There is no `colorNamed:` anywhere in Cocotron (`grep -rn colorNamed` returns nothing). `[NSColor colorNamed:]` is an unrecognised selector. |
| Darling UIKit at `0f49f030` (pinned by `runtime/uikit/pins.env`), `src/frameworks/UIKit/src/UIImage.m`, `UIColor.m` | `UIImage` has only `init`, `initWithCGImage:(scale:orientation:)`, `imageWithCGImage:…`, `CGImage`, `scale`, `imageOrientation` and `size`. There is no `imageNamed:`. `UIColor` has no `colorNamed:`. There is no `UIImageView` either (the UIKit test app draws its images itself). |
| E2B, `macbox-uikit` template (Darling 0.1.20260609 debs) | `llvm-nm` finds `+[NSImage imageNamed:]` in AppKit and no `imageNamed`/`colorNamed` in UIKit. The test apps with only `Assets.car` print `NSImage imageNamed:Logo -> nil` and `NSColor colorNamed: … unsupported (no selector)`. Darling's AppKit SDK headers do not even declare `+[NSColor colorNamed:]` (a clang error when the test app called it directly). |

Implementing CoreUI itself in Darling would mean reproducing a large private framework and its
whole lookup semantics. The two-part approach below fits the problem: an install-time conversion
plus a small runtime shim.

## 2. car-extract: a general Assets.car reader

```sh
cd runtime/assets/car-extract && cargo build --release        # its own [workspace]; target/ stays here
car-extract info    App.app/Contents/Resources/Assets.car     # assetutil-style JSON, every rendition + key
car-extract verify  Assets.car assetutil.json                 # compare with `assetutil --info` output
car-extract extract Assets.car <resource-dir> [--primary-idiom mac|phone|pad] [--no-loose] [--overwrite]
car-extract build   spec.json out.car                         # test catalogs: images (any/light/dark, idioms, 1x-3x, template) + colours
car-extract fixtures <dir>                                    # the PNGs + spec-{ios,macos}.json the test apps use
car-extract pngdiff a.png b.png                               # pixel comparison
```

**What it reads.** The BOMStore container, with B+ trees of any depth. It reads CARHEADER,
EXTENDED_METADATA, KEYFORMAT, APPEARANCEKEYS, FACETKEYS and RENDITIONS. Each CSI rendition record
gives the header, TLVs and internal links (layout 1003 crops of packed atlases, lower-left origin).
The bodies it understands are:

- `MLEC` bitmaps;
- `DWAR` raw data (PDF and SVG vectors, JPEG and HEIF originals, data assets, optionally LZFSE);
- `RLOC` named colours (colour space plus float64 components);
- `SISM` multisize indexes.

Key attributes cover idiom (universal, phone, pad, tv, car, watch, marketing, mac, vision), scale,
appearance (with names from APPEARANCEKEYS), display gamut, direction, localisation, glyph
weight and size, and deployment target. Template rendering intent is read from CSI flags bits 3..5
(1 = template, 2 = automatic). That mapping was derived and then checked against all 14,799
"Template Mode" values assetutil prints. Only 1 and 2 occur; 3 is assumed to mean "original" but was
never observed.

**Decoders.**

| MLEC compression | status |
|---|---|
| 0 uncompressed, 1 rle, 2 zip (gzip/zlib, KCBC chunks), 3 lzvn, 4 lzfse (direct or KCBC chunks) | decoded |
| 11 deepmap2: raw, default (predictor + YCoCg-R + LZFSE/LZVN), lossless, palette, KCBC bands | decoded |
| 5 jpeg-lzfse, 6 blurred, 7 astc, 8 palette-img, 9 hevc, 10 deepmap-lzfse, 12 dxtc | reported per rendition as unsupported. None occur in the 65 Apple app catalogs. |

Pixel formats: `ARGB` (stored BGRA, premultiplied), `GA8` (gray plus alpha), `RGBW` (ARGB-16). `GA16` is
handled in the code, but no sample exists in the catalogs examined, so it is unverified. Output is
straight-alpha RGBA PNG.

**Provenance.** The BOM and CSI layouts come from this repository's
`crates/macbox-publish/src/car.rs` and `docs/research/publish-car-format.md`, from facts observed
on Apple catalogs read in place, and from carfile-go's format notes. The deepmap2, LZVN and RLE decoders
are **ports** of carfile-go (MIT, commit `fd018181`). They are not clean-room code; see
[THIRD_PARTY.md](THIRD_PARTY.md). Their output was checked independently against macOS's own
decoder (§4).

### Validation against Apple's assetutil

`/usr/bin/assetutil --info` (macOS 26.7.1, DumpToolVersion 975.2) was run read-only on every
top-level `Contents/Resources/Assets.car` of all 65 apps in `/System/Applications` and
`/System/Applications/Utilities`. The files were read in place, and nothing Apple-built is in
this repository. Full table: [results/apple-catalogs-verify.md](results/apple-catalogs-verify.md).

- **Join key.** assetutil's `SHA1Digest` is the SHA-256 of the rendition's CSI block, and
  `SizeOnDisk` is its length. Every rendition therefore has an exact identity.
- **Rendition list.** 65 catalogs; assetutil lists 24,808 renditions and car-extract 24,808. The
  multiset of digests is identical: 0 unmatched on either side.
- **Fields.** Fields compared on every pair: AssetType, Name, NameIdentifier, Scale, Idiom,
  Appearance, Icon Index, DisplayGamut, RenditionName, Template Mode, Compression, Encoding,
  Colorspace, PixelWidth, PixelHeight, Opaque, Color components and Sizes. There are **0
  disagreements**. The only one-sided fields are the pixel size, Opaque and colour space of the 2
  raw JPEG/HEIF renditions, whose CSI says 0x0.
- **Asset types.** Image 16,937, PackedImage 1,745, Vector 1,325, Vector Glyph 1,739, Color 1,326,
  Icon Image 709, IconGroup 549, Named Gradient 199, IconImageStack 195, MultiSized Image 74 and
  Data 10. Bitmap compression as assetutil reports it: deepmap2 18,698, lzfse 689, rle 2 (one packed
  atlas in Print Center and the icon that links into it), and 2 raw JPEG/HEIF.
- **Decoding.** `car-extract check` decodes every `MLEC` bitmap rendition in the 65 catalogs, packed
  atlases included: deepmap2 2,874, lzfse 491 and rle 1, with **0 failures**.
- **Extraction.** `car-extract extract` on all 65 catalogs, final binary: 12,761 image groups (every
  name, idiom, scale and appearance) are written with **0 failures**. That includes atlas crops and
  the 2 JPEG/HEIF pass-throughs. The run also writes 9,889 loose files, 1,326 colours, 3,064 vectors
  and 10 data assets (269 MB of PNGs), and takes 16.8 s in total.
- **Geometry.** In every one of the 17,644 bitmap image renditions, the metrics TLV (1003) equals the
  stored pixel size with zero insets, so no trimmed-margin padding is needed. 35 renditions carry 3-
  or 9-part slice data (cap insets). The PNGs keep the pixels, but the slice metadata is not yet put
  in the index.

## 3. Catalogs our writer produces (no actool exists here)

This Mac has Command Line Tools only, and Linux has no `actool`. Test catalogs are therefore written
by `car-extract build`, which extends `macbox-publish`'s AppIcon writer to image sets and colours:

- **Image renditions:** element 85, part 181, layout 12, `BGRA`, sRGB, an `MLEC`/lzfse `KCBC` body,
  rows padded to 32 bytes, and flags 0x10 (automatic) or 0x08 (template).
- **Colour renditions:** element 85, part 217, layout 1009, an `RLOC` body.
- **KEYFORMAT:** appearance, scale, idiom, subtype, identifier, element, part, state.
- **Appearances:** `UIAppearanceAny` / `UIAppearanceDark` / `UIAppearanceLight`, or `NSAppearanceName*`.
- **BITMAPKEYS:** masks per identifier.

Three independent checks:

1. `assetutil --info` parses both fixture catalogs (`ios.car`, `mac.car`; 12 renditions each), and
   `car-extract verify` agrees with it on every field.
2. **macOS's own CoreUI loads them.** A bundle containing our `mac.car` was opened with public AppKit
   API on this Mac:
   - `+[NSColor colorNamed:bundle:]` returns BrandColor (0.100, 0.450, 0.900) in Aqua and
     (1.000, 0.620, 0.040) in DarkAqua, WideColor (P3) as sRGB (1, 0, 0), and InkColor 0.2 gray;
   - `Glyph` reports `isTemplate = 1`;
   - `Logo` has 48x48 pt and 4 reps;
   - Logo @1x and @2x and Badge light and dark (2x) come back **bit-identical** to the source PNGs.
3. `cargo test`: writer → reader → extractor round trip. Every image is pixel-identical, and the
   template flag, dark variants, idiom files and colours are all checked.

An Apple-built catalog's rendition list is covered by §2. Those catalogs are only read; they are not
shipped and not uploaded to E2B.

## 4. Pixel oracle (decoder correctness)

`assetutil` does not show pixels. On this Mac, a 30-line ObjC tool (public API:
`-[NSBundle imageForResource:]` and the representation's `CGImage`, saved as PNG) was compared with
`car-extract extract` output. The sample was 8 random plain bitmap images per catalog, at any
appearance, sRGB gamut, universal or mac idiom, across 44 apps.

- **247 images compared.** 245 are within tolerance (alpha diff ≤ 1, colour diff ≤ 2 where alpha ≥ 32).
  **194 are bit-exact**: all 139 ARGB images (68 standalone deepmap2, 71 atlas crops) and 55 of 106 gray
  ones. The other 51 gray images differ by ≤ 2 levels in colour because of AppKit's gray→RGB conversion.
- **The 2 failures are not codec errors.** `golfball` is a raw JPEG, which is passed through as
  `.jpg`, so there was no PNG to diff. `Player_Scrubber_Track` (TV) is a 3-part sliced image whose
  1x (9x7 px) and 2x (33x14 px) renditions differ in point size. For the 1x request AppKit returned
  the 2x representation, so the sizes differ. Our `@2x` PNG is bit-exact against AppKit's.
- **7 lookups failed in the oracle itself**, because `-[NSBundle imageForResource:]` returned nil:
  FindMy `NotificationAuthIcon` (2x), `SatelliteMap` (1x, 3x) and `ExploreMap` (3x); Journal
  `multicolor_button` (3x); News `ios_news_firstlaunch_button-solid` (2x); VoiceMemos
  `VocalLayer_Onboarding` (3x). Most are 3x-only or iOS-family names, which AppKit does not serve.
  They were not compared.

## 5. Runtime strategy (chosen and measured)

**Both parts, layered.**

**(a) Install-time conversion.** `car-extract extract` writes the loose files that
`imageNamed:`-style lookups expect: `name.png`, `name@2x.png`, `name@3x.png`, `name~iphone.png`,
`name@2x~ipad.png`, … It writes them only for the any/light appearance, never overwrites files the
app ships, and gives un-suffixed names to the primary idiom, then universal. It also writes
`macbox-assets/`:
- `index.plist` and `colors.json`;
- every variant, including dark and high-contrast, under `img/<appearance>/`;
- PDF/SVG vectors and data assets.

**(b) The shim** (`shim/macbox_assets_shim.m`, MIT OR Apache-2.0, clean-room, Foundation plus the
ObjC runtime only, built with `runtime/scripts/mac-cc`).
- It is injected with `DYLD_INSERT_LIBRARIES`. A constructor and a `_dyld_register_func_for_add_image`
  callback install the hooks whenever AppKit/UIKit appear.
- It wraps `+[NSImage imageNamed:]` (original first, the index on a miss, the index first if a dark
  variant exists and dark is wanted).
- It adds `+[NSColor colorNamed:]`, `+[NSColor colorNamed:bundle:]`, `+[UIImage imageNamed:]`,
  `+[UIImage imageNamed:inBundle:compatibleWithTraitCollection:]`, `+[UIColor colorNamed:]` and
  `+[UIColor colorNamed:inBundle:compatibleWithTraitCollection:]`. If a method already exists, it is
  wrapped, not replaced.
- Variants are chosen by appearance (`MACBOX_APPEARANCE`, or the `AppleInterfaceStyle` default),
  then idiom (`MACBOX_IDIOM`), then scale (smallest ≥ `UIScreen.scale` / `MACBOX_SCALE`).
- NSImage point size is set to pixels / scale. The template intent is applied with `setTemplate:`.

**Why both parts.** (a) alone fixes only `+[NSImage imageNamed:]` for names that have a 1x
any-appearance bitmap. That is 1 of 4 images in the AppKit test app and 0 of 7 lookups in UIKit.
Colours, UIKit, dark mode and `@2x`-only images need (b). Without (a), (b) would have to decode
`Assets.car` in-process inside Darling. Converting once at install keeps the runtime part small: a
plist read and an image load. It also makes the result inspectable on the host, and lets other
consumers (SwiftUI, data assets, tools) use the same index.

## 6. Test results (E2B)

`tests/e2e.sh` was run in a fresh `macbox-uikit` sandbox:
- Ubuntu 24.04.5, 2 vCPU / 4 GB;
- Darling debs 0.1.20260609~noble, Darling UIKit 0f49f030 plus runtime/uikit `ext/`;
- tagged `owner=macbox-assets` and killed afterwards.

Inside the sandbox it built car-extract with rustc 1.100.1 (`cargo test --release` passed there
too) and built the shim with `runtime/scripts/mac-cc`. It wrote the fixture catalogs with
car-extract's writer, then built the two apps with `runtime/uikit/build-app.sh`. The AppKit app ran
as a `Contents/{MacOS,Resources}` bundle with `mac.car`; the UIKit app as a flat iOS-style bundle
with `ios.car`. Each app ran in four modes. Full log: [results/e2b-run.md](results/e2b-run.md).

| lookup (from the apps' PROBE lines) | 0: Assets.car only | 1: + `car-extract extract` | 2: + shim | 3: + shim, `MACBOX_APPEARANCE=dark` |
|---|---|---|---|---|
| `NSImage imageNamed:` Logo (1x/2x/3x) | nil | **found** 48x48 pt | found 48x48 | found 48x48 |
| `NSImage imageNamed:` Badge (2x only; light/dark) | nil | nil | found 40x40 pt, light | found 40x40, **dark variant** |
| `NSImage imageNamed:` Glyph (template) | nil | nil | found 32x32, `isTemplate=1` | same |
| `NSImage imageNamed:` Device (phone/pad only) | nil | nil | found 40x40 (`~iphone`) | same |
| `NSColor colorNamed:` BrandColor / WideColor (P3) / InkColor (gray) | **no such selector** | no such selector | 0.100 0.450 0.900 / 1 0 0 / 0.2 gray | **1.000 0.620 0.040** / 1 0 0 / 0.2 gray |
| `UIImage imageNamed:` Logo, Badge, Device, Glyph | **no such selector** | no such selector | found: Logo 48x48 @1x, Badge 40x40 @2x, Device 40x40 @2x (`~iphone`), Glyph 32x32 @2x | same, Badge **dark** |
| `UIColor colorNamed:` BrandColor, WideColor, InkColor | **no such selector** | no such selector | 0.100 0.450 0.900 / 1 0 0 / 0.2 | **1.000 0.620 0.040** / 1 0 0 / 0.2 |

These colour values equal what macOS's own `+[NSColor colorNamed:bundle:]` returns for the same
catalog: Aqua (0.100, 0.450, 0.900), DarkAqua (1.000, 0.620, 0.040), P3 red as sRGB (1, 0, 0), and
gray 0.2 (§3).

Screenshots (each window, captured on Xvfb):

| | AppKit | UIKit |
|---|---|---|
| 0: Assets.car only | ![](screenshots/appkit-0-car.png) | ![](screenshots/uikit-0-car.png) |
| 1: + extracted loose files | ![](screenshots/appkit-1-loose.png) | ![](screenshots/uikit-1-loose.png) |
| 2: + shim | ![](screenshots/appkit-2-shim.png) | ![](screenshots/uikit-2-shim.png) |
| 3: + shim, dark | ![](screenshots/appkit-3-shim-dark.png) | ![](screenshots/uikit-3-shim-dark.png) |

The variants are easy to tell apart on screen:
- Logo's 1x/2x/3x renditions are red, green and blue discs with 1, 2 and 3 bars. The red disc on
  screen means the 1x rendition was chosen, which is right for Darling's scale-1 X display.
- Badge is orange with 1 bar in light mode and purple with 2 bars in dark mode.
- Device is teal on iPhone and magenta on iPad.
- The swatches are the named colours.

**Known gaps** (measured or by construction):
- **Template images are not tinted.** Glyph is marked template (`isTemplate=1`), but Cocotron draws
  template images as-is, and Darling's UIKit has no `renderingMode`.
- **No live appearance tracking.** Appearance is chosen per lookup, from the environment or
  defaults. Switching to dark mode means relaunching the app.
- **The idiom for `Device` in AppKit is `~iphone`.** The catalog has no mac or universal variant,
  and phone and pad tie.
- **Not supported:** SwiftUI `Image("x")`/`Color("x")` (see INTEGRATION.md §4), `NSDataAsset`
  (data assets are extracted but not served), symbol images (SF Symbols rasterisations are
  extracted, Regular/Medium preferred, but vector glyph rendering is not), and sliced/9-part cap
  insets.
- **Darling's UIKit has no `UIImageView`.** The UIKit test app draws the `UIImage`'s CGImage itself.

## Layout

```text
car-extract/           Rust CLI + library (own [workspace]); src/{bom,car,codec/{lzvn,deepmap2,mod},assetutil,extract,writer,main}.rs; tests/roundtrip.rs
shim/                  macbox_assets_shim.m, build.sh (mac-cc)
tests/apps/            appkit_assets.m, uikit_assets.m
tests/e2e.sh           the E2B run (build, write catalogs, 4 modes x 2 apps, screenshots)
tests/oracle/          macOS-only pixel/colour oracle (public AppKit API) + driver
results/               apple-catalogs-verify.md, pixel-oracle.md, e2b-run.md
screenshots/           E2B screenshots
INTEGRATION.md         how macbox-darling and runtime/uikit call this
THIRD_PARTY.md         carfile-go (MIT) notice for the ported decoders (deepmap2, lzvn, rle)
```
