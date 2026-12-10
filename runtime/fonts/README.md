# runtime/fonts: app fonts, Apple font names and SF Symbols for apps under Darling

Users' apps do three things with fonts that Darling, as shipped, gets wrong:

1. They bundle their own fonts and register them in one of these ways:
   - iOS `Info.plist` `UIAppFonts`
   - macOS `ATSApplicationFontsPath`
   - at run time, with `CTFontManagerRegisterFontsForURL` or `CTFontManagerRegisterGraphicsFont`
2. They ask for Apple fonts by name (SF Pro, Helvetica Neue, Menlo, PingFang SC, ...).
3. They use SF Symbols.

This directory fixes all three with open fonts and clean-room code only. **No Apple font or SF
Symbols artwork is copied, downloaded or shipped.** The Mac was used only to *measure* its own
fonts in place (CoreText, offscreen, numbers only).

Status (2026-12-10). Everything below was verified in E2B on the `macbox-uikit` template:
Ubuntu 24.04, Darling `v0.1.20260608` debs, with the UIKit build of `runtime/uikit`. The final
run was `tests/run-e2e.sh` on a fresh sandbox, which was killed afterwards.

| piece | what | where |
|---|---|---|
| launcher step | `register-app-fonts.sh`: per-app `FONTCONFIG_FILE` that adds the bundle's fonts | no code in the app |
| shim | `libmacbox-fonts.dylib`: CTFontManager registration, exact PostScript/full-name lookup, Apple-name lookup, UIAppFonts/ATSApplicationFontsPath, `UIFont` family API, SF Symbols | `shim/` (built with `runtime/scripts/mac-cc`) |
| system map | `conf/20-macbox-apple-font-map.conf`: 82 Apple names, each mapped to measured open substitutes | `conf/` (source: `system-font-map.json`) |
| installer | `install-fonts.sh`: pinned downloads (URL at tag/commit + SHA-256 in `fonts.lock`), conf, icon fonts, symbol map, shim | |
| SF Symbols map | `symbols/sf-symbols-map.json`: 6,187 of 9,155 symbol names, mapped to Phosphor (MIT) / Tabler (MIT) glyphs | `symbols/gen-symbol-map.py` |
| tests | `tests/run-e2e.sh` + AppKit, UIKit and gallery test apps | `tests/` |
| measurements | Mac (real fonts) vs Darling (substitutes) | `measure/`, `measure/results/` |

Owners of `crates/macbox-darling` and `runtime/uikit`: see **[INTEGRATION.md](INTEGRATION.md)**.

## How Darling finds fonts (sources)

Sources: `darlinghq/darling-cocotron` at `c8d38d16`, which is the commit Darling `v0.1.20260608`
pins, and `darlinghq/darling` at `0f49f030` for UIKit.

- **Every lookup goes through one function: `+[O2Font_freetype filenameForPattern:]`**
  (`Onyx2D/O2Font_freetype.m`). `NSFont -initWithName:size:`, `CGFontCreateWithFontName` and
  `CTFontCreateWithName` all end there, through `O2FontCreateWithFontName`.
  - It passes the *name* to `FcNameParse`, then `FcFontMatch`, on one private config,
    `O2FontSharedFontConfig()` (`FcInitLoadConfigAndFonts`). It then opens face **0** of the
    matched file with `FT_New_Face`.
  - `-[X11Display substituteFamilyName:]` and `fontTypefacesForFamilyName:`
    (`AppKit/X11.backend/X11Display.m`) do the family queries on the same config.
- **`libfontconfig.dylib` is a native wrapper.** It sits at
  `/usr/libexec/darling/usr/lib/native/libfontconfig.dylib` and wraps the Linux library. Three
  things were measured in E2B:
  - The Linux `/etc/fonts` config applies.
  - `FONTCONFIG_FILE` set on `darling shell` reaches it.
  - It opens paths in the **Linux** namespace. `FcConfigAppFontAddFile` with
    `/tmp/x.ttf` returned 1; with the Darling path `/Volumes/SystemRoot/tmp/x.ttf` it returned 0.
- **PostScript names break.** `FcNameParse` reads `-...` as a point size:
  - `Lato-Bold` becomes family `Lato`, and any face of it is used.
  - `RobotoSlab-Bold` becomes `RobotoSlab`, which no family matches, so DejaVu Sans is used.
- **`fontWithName:` is never nil.** `FcFontMatch` always returns some font.
- **`-[NSFont familyName]` is wrong for most names.** It returns the raw name (`Lato-Bold`) or
  truncates multi-word names (`Times New Roman` gives `Times New`, `Liberation Serif` gives
  `Liberation`).
- **`ATSApplicationFontsPath` is read but fails.** `O2FontSharedFontConfig()` does read it, but
  passes the Darling path of the bundle to the native library. The bundled font never loads: in
  the stock run, Lobster was drawn in the fallback face. **`UIAppFonts` is not read at all.**
- **Run-time registration is stubbed.** `CoreText/CTFontManager.m` has four stubs that do
  `printf("STUB ...")` and return false or nil: `CTFontManagerRegisterGraphicsFont`,
  `UnregisterGraphicsFont`, `CopyAvailableFontFamilyNames` and `RegisterFontsForURL`.
  `CTFontManagerUnregisterFontsForURL` is not exported at all. `CGFontCreateWithDataProvider` is
  also a stub (measured: "STUB CGFontRef CGFontCreateWithDataProvider").
- **UIKit's `UIFont` is minimal** (`src/frameworks/UIKit/src/UIFont.m`):
  - `+fontWithName:size:` stores the name, and `-nsFont` calls `+[NSFont fontWithName:size:]`.
  - There is no `-familyName`, `+familyNames` or `+fontNamesForFamilyName:`.
  - `UIImage` has no `+systemImageNamed:`, and AppKit has no `+imageWithSystemSymbolName:`.
- **No per-glyph font fallback.** Text is drawn in the one matched face. Characters the face
  lacks are not drawn and have zero width. Measured: Chinese text in a Latin font has width 0.
- **Characters outside the BMP are never drawn,** in any font. Emoji such as U+1F600 measured
  width 0 even in Noto Emoji. BMP symbols such as U+2764 do draw.
- **Colour-bitmap fonts are not usable.** Noto Color Emoji (CBDT) logs "FreeType font face is
  not scalable" and has NaN metrics.

## 1. App-bundled fonts

### (a) Launcher step, no code in the app: `register-app-fonts.sh`

```sh
eval "$(runtime/fonts/register-app-fonts.sh /path/to/App.app)"   # prints export FONTCONFIG_FILE=...
# or: register-app-fonts.sh App.app -- darling shell /Volumes/SystemRoot/path/to/App.app/...
```

- **What it reads.** `UIAppFonts` (relative to the flat iOS bundle) and `ATSApplicationFontsPath`
  (relative to `Contents/Resources`; a file or a directory). It handles XML and binary plists.
- **What it builds.** It hard-links each font, or copies it across filesystems, into
  `$XDG_RUNTIME_DIR/macbox-app-fonts-<uid>/<bundle-id>/fonts`. Links that lead outside the bundle
  are refused.
- **What it writes.** A `fonts.conf` with `<include>/etc/fonts/fonts.conf</include>` (so the
  system fonts and the Apple-name map stay in effect), `<dir>` for the bundle's fonts and a
  private `<cachedir>`.
- **Result** (run C: no shim, only `FONTCONFIG_FILE`):
  - Lobster, `Lobster-Regular` and `Lato-Bold` from the bundle rendered: 5,704, 5,384 and 5,327
    pixels differ from the stock render in those rows.
  - Rows that need the shim stayed identical to stock (0 px): the full name `Lato Bold`, the
    URL-registered Roboto Slab, and the graphics-font Font Awesome.

### (b) Shim: `libmacbox-fonts.dylib`

Build it with `shim/build-shim.sh`. It uses `mac-cc` and the clean-room
`shim/macbox_fonts_decls.h`. Load it with
`DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot/usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib`.

- **Interposes with `__DATA,__interpose`:**
  - `CTFontManagerRegisterFontsForURL` and `CTFontManagerRegisterGraphicsFont`.
  - `CTFontManagerUnregisterGraphicsFont` and `CTFontManagerCopyAvailableFontFamilyNames`.
  - `CGFontCreateWithDataProvider`, which goes to `O2FontCreateWithDataProvider`. The data is
    written to `/tmp/macbox-fonts-<uid>/mem-*.ttf` when the font is registered.
- **Registration** calls `FcConfigAppFontAddFile` on `O2FontSharedFontConfig()` with **Linux**
  paths. Files under `/Volumes/SystemRoot` are used in place; others (for example a bundle in
  the prefix's `/Applications`) are copied to `/tmp/macbox-fonts-<uid>/`.
- **Apple-like errors:**
  - 101 file not found
  - 103 unrecognized format
  - 105 already registered (measured: registering the same URL twice gave `ok=0 err=105`)
  - 201 not registered
- **Unregistering** calls `FcConfigAppFontClear` and then re-adds the other registered fonts.
- **Bundle fonts.** `UIAppFonts` and `ATSApplicationFontsPath` are registered on first font
  use.
- **Lookup.** `+filenameForPattern:` is swizzled. It tries, in order:
  1. An exact PostScript or full name of any fontconfig face (face 0).
  2. Apple PostScript names. For example `HelveticaNeue-Bold` becomes
     `Helvetica Neue:weight=200:slant=0`; the table also covers `MT`/`PS` suffixes and Hiragino
     `W0`-`W9` weights. Fontconfig then applies the system map.
  3. The original lookup.
- **`-[NSFont familyName]`** answers from fontconfig's data.
- **UIKit additions,** only when missing: `-[UIFont familyName]`, `+[UIFont familyNames]` and
  `+[UIFont fontNamesForFamilyName:]`.
- **Environment:** `MACBOX_FONTS_TRACE=1` logs every decision to stderr, and
  `MACBOX_FONTS_DISABLE=1` turns the shim off.
- **Scope.** The shim is inert outside AppKit/UIKit processes, and loading it twice is a no-op.

**Result** (run B, AppKit test app `tests/apps/fonts_appkit.m`; `familyName` is the value after
the shim's fix):

| requested | resolved file | `familyName` | px differing from stock |
|---|---|---|---|
| `Lobster` | bundle `Fonts/Lobster-Regular.ttf` (ATSApplicationFontsPath) | Lobster | 5,704 |
| `Lobster-Regular` (PostScript) | same | Lobster | 5,384 |
| `Lato-Bold` (PostScript) | bundle `Lato-Bold.ttf` (not Lato-Regular) | Lato | 5,564 |
| `Lato Bold` (full name) | bundle `Lato-Bold.ttf` | Lato | 3,161 |
| `RobotoSlab-Bold` | `Runtime/RobotoSlab-Bold.ttf` via `CTFontManagerRegisterFontsForURL` | Roboto Slab | 6,584 |
| `FontAwesome6Free-Solid` | `CGFontCreateWithDataProvider` + `CTFontManagerRegisterGraphicsFont` | Font Awesome 6 Free | 5,337 |
| `NoSuchFontMacbox` (control) | DejaVu Sans (fallback) | NoSuchFontMacbox | **0** |

- **Fonts requested before registration.** Cocotron caches `NSFont`s by name and size without
  invalidation. Before the fix, `RobotoSlab-Bold` at 27 pt requested before
  `CTFontManagerRegisterFontsForURL` stayed the fallback face afterwards (same object, 160 px
  instead of 148.3 px). The shim now records each font's file and the registration generation,
  and evicts and rebuilds stale entries. Final run: after registration a new object came back,
  measuring 151.0 px (the real face; the fallback measured 160 px), and the trace logged
  `cached font was .../DejaVuSans.ttf, now .../RobotoSlab-Bold.ttf: rebuilding`.
- **Unregister** (`MacboxCTFontManagerUnregisterFontsForURL`; Darling exports no
  `CTFontManagerUnregisterFontsForURL`) dropped Roboto Slab, which then resolved to DejaVu Sans.
  Registering it again restored it, and Lobster from the bundle stayed registered throughout.
- **Bundle installed in the prefix** (`<prefix>/Applications/FontsAppKit.app`, launched as
  `/Applications/...`, as `macbox install` does):
  - The shim copied the fonts to `/tmp/macbox-fonts-<uid>/<hash>-Lobster-Regular.ttf` etc.
  - Every row matched run B: the same differing-pixel counts, and the control row at 0.
  - `register-app-fonts.sh` on the Linux prefix path also worked (run C2, same counts as C).
  - Copies are refreshed when the source's size or mtime changes.
- **Families.** `CTFontManagerCopyAvailableFontFamilyNames` returned 60 families, including
  Lobster, Lato, Roboto Slab and Font Awesome 6 Free. The stock stub returns nil.
- **UIKit** (`tests/apps/fonts_uikit.m`, `UIAppFonts = [Lobster-Regular.ttf, Lato-Bold.ttf]`):
  - `UIFont fontWithName:@"Lobster"` has `familyName` Lobster; `Lato-Bold` has Lato; the
    URL-registered `RobotoSlab-Bold` has Roboto Slab.
  - `+familyNames` returned 58 families, Lobster, Lato and Roboto Slab included.
  - `fontNamesForFamilyName:@"Lato"` returned `Lato-Bold`, the only Lato face in that bundle.
  - Rows differing from stock: 5,679 / 5,030 / 5,623 px. The control row: 0 px.
- **Pixel diffs** were measured on window captures (`import -window`), cropped per 40 px row and
  compared with `compare -metric AE`. The 0 px control row shows that the rows line up.

Screenshots: `screenshots/01-appkit-stock.png` vs `02-appkit-installed-shim.png` vs
`03-appkit-launcher-only.png`; `04`/`05`/`06` for UIKit.

## 2. Apple font names: map, choice and measured error

Install with `sudo install-fonts.sh [--with-cjk] [--shim build/libmacbox-fonts.dylib]`.

- **What it does.** It downloads the pinned files in `fonts.lock`, checks each SHA-256, and
  installs:
  - the fonts into `/usr/local/share/fonts/macbox/`
  - the icon fonts and the symbol map into `/usr/local/share/macbox-fonts/`
  - `conf/20-macbox-apple-font-map.conf` into `/etc/fonts/conf.d/`
  Then it runs `fc-cache`.
- **Why "20".** Fontconfig inserts each later `<prefer>` list right before the requested family,
  so the earliest file wins. Ubuntu's `30-metric-aliases.conf` would otherwise put Nimbus fonts
  first.
- **Static files only.** Darling opens face 0, so only the default instance of a variable font is
  reachable. Collections (`.ttc`) are avoided.
- **Licences** are in `licenses/` and are also installed: SIL OFL 1.1, Apache-2.0 and MIT.
- **Per-user font locations are not seen.** Darling apps have `HOME=/Users/<user>` (measured),
  so `~/.config/fontconfig` and `~/.local/share/fonts` point at a Linux path that does not exist
  (inferred from that; not tested). Install system-wide.

**How the widths were measured.** The same 4 Latin strings, 2 CJK strings and 2 emoji/symbol
strings, at 40 pt (SF Pro also at 17 pt):

- **Mac.** Real fonts, CoreText, offscreen (`measure/measure_mac.m`). Each font was verified to
  be the real one by its returned PostScript name.
- **Darling.** `-[NSString sizeWithAttributes:]` with the font requested by the name apps use,
  for example `HelveticaNeue` or `TimesNewRomanPSMT` (`measure/measure_darling.m`).

Width error = (Darling - Mac) / Mac, averaged over the Latin strings ("max" is the worst
string). Line height = ascent + descent + leading. Cocotron rounds advances to whole pixels,
which accounts for about 0.3% at 40 pt. Raw data: `measure/results/`.

| Apple font (name requested) | stock template: font used | stock width err | substitute | **width err (mean / max)** | line-height err | why |
|---|---|---|---|---|---|---|
| Helvetica | Nimbus Sans | -0.6% | Liberation Sans | **-0.6% / 1.0%** | +11.7% | metric-compatible: Arial = Helvetica widths; OFL, unlike Nimbus (AGPL + font exception) |
| Helvetica Neue (`HelveticaNeue`) | DejaVu Sans | +12.5% | Liberation Sans | **-1.2% / 2.1%** | -6.4% | closest measured |
| Arial (`ArialMT`) | DejaVu Sans | +13.1% | Liberation Sans | **-0.6% / 1.0%** | -2.8% | metric-compatible |
| Times New Roman (`TimesNewRomanPSMT`) | DejaVu Sans | +21.7% | Liberation Serif | **+0.2% / 1.0%** | -3.7% | metric-compatible |
| Times (`Times-Roman`) | Nimbus Roman | +0.3% | Liberation Serif | **+0.3% / 1.0%** | +10.7% | metric-compatible |
| Georgia | DejaVu Serif | +15.7% | Gelasio | **+0.2% / 0.4%** | +11.7% | Gelasio is Georgia-metric |
| Courier New (`CourierNewPSMT`) | DejaVu Sans | -12.9% | Liberation Mono | **0.0% / 0.0%** | 0.0% | metric-compatible |
| Courier | Nimbus Mono PS | 0.0% | Liberation Mono | **0.0% / 0.0%** | +13.3% | metric-compatible |
| Menlo (`Menlo-Regular`) | DejaVu Sans | -13.1% | DejaVu Sans Mono | **-0.3% / 0.3%** | 0.0% | Menlo derives from Bitstream Vera Sans Mono, as does DejaVu Sans Mono |
| Monaco | DejaVu Sans | -12.9% | JetBrains Mono | **0.0% / 0.0%** | -1.0% | same 0.600 em advance; DejaVu Sans Mono's line height is -12.7% |
| SF Mono (`SFMono-Regular`) | DejaVu Sans | -15.4% | DejaVu Sans Mono | **-2.9% / 2.9%** | -1.2% | SF Mono is 0.618 em, every open mono is 0.600 em; JetBrains Mono's line height is +12.1% |
| SF Pro, `+systemFontOfSize:17` | Inter (template's uikit conf) | +6.3% | Inter | **+6.3% / 7.2%** | +2.7% | no metric clone exists; look-alike; Liberation Sans would be -1.9% |
| SF Pro, `+systemFontOfSize:40` | Inter | +10.7% | Inter | **+10.7% / 14.3%** | +2.7% | SF switches to its Display optical size at >= 20 pt, Inter does not |
| SF Pro Display (`SFProDisplay-Regular`) | Inter | n/m | Inter Display | **+0.9% / 3.7%** | +2.7% | Inter's display cut |
| SF Pro Rounded (`SFProRounded-Regular`) | DejaVu Sans | +16.7% | Inter | **+10.6% / 13.8%** | +2.7% | look-alike Nunito measured +5.9% width but +15.8% line height |
| New York (`NewYork-Regular`) | DejaVu Sans | +15.9% | Gelasio | **+3.2% / 7.6%** | +6.4% | no clone; Liberation Serif was -4.6% / 6.9% |
| Avenir (`Avenir-Book`) | DejaVu Sans | +12.5% | Nunito Sans | **+2.1% / 6.9%** | -0.1% | look-alike |
| Avenir Next (`AvenirNext-Regular`) | DejaVu Sans | +10.6% | Nunito Sans | **+0.4% / 3.4%** | -0.1% | look-alike |
| Lucida Grande (`LucidaGrande`) | DejaVu Sans | +3.1% | Inter | **-2.3% / 3.1%** | +2.7% | Liberation Sans was -8.9% |
| PingFang SC (`PingFangSC-Regular`) | DejaVu Sans (draws nothing) | **-100%** | Noto Sans CJK SC (`--with-cjk`) | **+0.2% / 0.4%** | +3.4% | full-width ideographs |
| Hiragino Sans (`HiraginoSans-W3`) | DejaVu Sans (draws nothing) | **-100%** | Noto Sans CJK SC | **+0.2% / 0.4%** | -3.5% | same |
| Apple Color Emoji | DejaVu Sans | -100% | Noto Emoji (monochrome) | astral emoji **-100%** (not drawable); BMP symbols U+2600-2764: 306 px vs 240 px (+27.5%) | | see limits |

Notes on the table:

- The "stock template" column is the `macbox-uikit` template without these files. Its uikit conf
  already maps San Francisco to Inter.
- In stock Darling, `HelveticaNeue`, `TimesNewRomanPSMT`, `CourierNewPSMT` and the other
  PostScript names fall to DejaVu Sans (`measure/results/stock-fc-match.txt`).
- `Helvetica`, `Times-Roman` and `Courier` were already metric-correct in stock, through
  Ubuntu's URW aliases.

**Same-engine check** (both fonts through CoreText on the Mac, `measure/intrinsic.py`). This
separates the font's own error from Cocotron's:

| pair | width error |
|---|---|
| Helvetica, Arial, Times New Roman and Courier New vs their Liberation fonts | 0.0% |
| Georgia vs Gelasio | -0.1% |
| Monaco vs JetBrains Mono | 0.0% |
| Avenir Next vs Nunito Sans | +0.5% |
| SF Pro Text (17 pt) vs Inter | +5.3% |
| SF Pro Display (40 pt) vs Inter Display | +0.7% |
| PingFang SC vs Noto Sans CJK SC | +0.1% |

Line-height differences come from the fonts' own vertical metrics (for example, Liberation Sans
ascent + descent is 1.117 em against Helvetica's 1.0 em). Fontconfig cannot change them.

## 3. SF Symbols fallback

SF Symbols are Apple-licensed and are **not used**. The shim adds the missing API and draws open
icons instead:

- **UIKit:**
  - `+[UIImage systemImageNamed:]`, `...withConfiguration:`, `...compatibleWithTraitCollection:`
  - `-imageWithConfiguration:`, `-imageByApplyingSymbolConfiguration:`
  - `-imageWithTintColor:(renderingMode:)`, `-imageWithRenderingMode:`, `-isSymbolImage`
  - `UIImageSymbolConfiguration` (point size, weight, scale, text style, font, hierarchical and
    palette colour, multicolor/monochrome preference, `configurationByApplyingConfiguration:`)
- **AppKit:**
  - `+[NSImage imageWithSystemSymbolName:accessibilityDescription:]` and its `variableValue:` form
  - `-imageWithSymbolConfiguration:`
  - `NSImageSymbolConfiguration`
  - `-[NSImage drawInRect:]`, which Cocotron lacks. It honours flipped views: Cocotron's
    `respectFlipped:` variant is a stub.
- **Never nil, never a crash.** An unmapped name gives a visible placeholder (a crossed box) and
  one stderr line: `[macbox-symbols] no open icon for SF Symbol '<name>': drawing a placeholder`.

**Icon sets** (both MIT; licences in `licenses/`):

- **Phosphor 2.1.2:** 1,530 icons. Thin, Light, Regular and Bold weights plus Fill, one codepoint
  per icon in every weight.
- **Tabler 3.57.0:** 5,625 outline icons in 3 stroke weights, and 1,376 filled ones.

They are used as **icon fonts**. Each glyph is drawn with `CGContextShowGlyphsAtPoint` into a
coverage mask, centred, and tinted, so any size and weight are vector-sharp. Darling's
CoreGraphics stores this bitmap format as A,B,G,R in memory. The shim probes the byte order once
at run time; assuming R,G,B,A had made black ink invisible.

**Variants:**

| SF variant | how it is drawn |
|---|---|
| weight (ultraLight ... black) | Phosphor thin / light / regular / bold, or Tabler 200 / 300 / 400 |
| `.fill` | Phosphor Fill, or Tabler filled. When an icon has no filled form, the outline is drawn (98 names, flagged `fill_fallback`) |
| scale | small 0.78x, medium 1x, large 1.29x |
| multicolor / hierarchical / palette | **one colour** (the first one given) |

**The mapping** (`symbols/sf-symbols-map.json`, built by `symbols/gen-symbol-map.py`) is keyed by
SF Symbol *names*. The name list (9,155 names, SF Symbols 1.0-7.0) comes from the MIT package
`sf-symbols-typescript` 2.2.0. It is used only to enumerate names; only mapped names are
written. Each name resolves in this order:

1. **curated:** 902 base names written by hand. Every target is machine-checked to exist in its
   icon set, and about 120 common ones were checked visually. Examples: `square.and.arrow.up` to
   Phosphor `export` or `gearshape` to `gear-six`.
2. **rule:** naming rules.
   - Token translation: person becomes user, xmark becomes x.
   - Containers: `X.circle` becomes Phosphor `X-circle` or Tabler `circle-X`.
   - Modifiers: `.slash` becomes `-slash`/`-off`; `.badge.plus`/`minus`/`checkmark`/`xmark` become
     `-plus` etc.
   - Directions: `.left`/`.right`/`.up`/`.down`/`.forward`/`.backward`, with
     `chevron`/`arrow`/`arrowtriangle`.
   - Single digits and letters in circles and squares.
3. **approx:** leading modifiers dropped (`arrow.down.heart` becomes heart), then trailing
   tokens dropped (`person.2.badge.gearshape` becomes `users`). Script variants (`.ar`, `.hi`,
   ...) map to the base symbol and are flagged approx.

| | names | share |
|---|---|---|
| curated | 1,431 | 15.6% |
| rule | 543 | 5.9% |
| **curated + rule** | **1,974** | **21.6%** |
| approx (drawn silently, no log line) | 4,213 | 46.0% |
| placeholder (not in the map) | 2,968 | 32.4% |
| **mapped** | **6,187** | **67.6%** |
| `symbols/common-names.txt` (223 commonly used names) | 213 curated + 10 rule | **100%** |

By set: 5,543 Phosphor, 644 Tabler. A spot check found three kinds of wrong mapping, and all were
fixed: multi-digit numbers (`22.square`) had mapped to their last digit, script variants had
been counted as rules, and `play.rectangle` had mapped to a brand mark (the generator now never
picks `*-logo`/`brand-*` icons). Approximate entries keep the main object but may lose a badge or modifier.

**Verified.** Gallery app `tests/apps/symbols_gallery.m`, screenshot
`screenshots/07-symbols-gallery.png`:

- 120 common names drawn, 9 weights, 3 scales, outline and fill pairs, three tinted images.
- Exactly 1 placeholder line in the log (the deliberate `macbox.unmapped.example`).
- UIKit: 13 `systemImageNamed:` images plus a `configurationWithPointSize:28 weight:bold
  scale:large` + `imageWithTintColor:red` image (43x43), in `screenshots/05-uikit-installed-shim.png`.
- Weight changes the ink: the `star` outline has 139 opaque pixels at regular and 210 at bold
  (24 pt).

## Limits and open items

- **No glyph fallback in Darling's AppKit.**
  - Mixed-script text (CJK in a Latin UI font) is not drawn. The map only helps when the app
    asks for a CJK font by name.
  - Emoji outside the BMP are never drawn.
  - The fix belongs in Cocotron's text layout (per-glyph cascade via fontconfig `FcFontSort`);
    see INTEGRATION.md.
- **Colour emoji.** Noto Color Emoji is opt-in (`--with-color-emoji`) because Darling cannot
  draw CBDT. Noto Emoji (monochrome) is the default.
- **Face 0 only.** Variable fonts give their default instance; other faces of `.ttc` files are
  unreachable (the shim skips them).
- **`fontWithName:` still never returns nil** for unknown names, unlike Apple (unchanged; apps
  get the fallback font).
- **`CTFontManagerRegisterFontsForURLs`** (the array form), `CTFontManagerRegisterFontURLs` (with
  a block) and `CTFontManagerCopyAvailablePostScriptNames` are not exported by Darling's
  CoreText. An app that imports them fails to load whatever this shim does.
- **SwiftUI** `Font.custom` / `Image(systemName:)` were **not tested**. SwiftUI runs only on a
  Darling HEAD build (`runtime/swiftui-app`). Text there goes through the same Cocotron lookup;
  whether OpenSwiftUI's `Image(systemName:)` calls `NSImage`/`UIImage` is not verified.
- **Line heights** of the metric-compatible substitutes differ by up to 13% (see table).

## Reproduce

```sh
# in a macbox-uikit sandbox (sudo is needed: installs into /usr/local and /etc/fonts)
runtime/fonts/tests/run-e2e.sh ~/fonts-e2e     # A stock -> install -> B shim -> C launcher; prints RESULT lines
# on a Mac, offscreen, for the real-font numbers
clang -fobjc-arc -framework Foundation -framework CoreText -framework AppKit runtime/fonts/measure/measure_mac.m -o measure_mac
./measure_mac <dir with the substitute .ttf/.otf files> > mac-metrics.json
python3 runtime/fonts/measure/compare.py mac-metrics.json darling-metrics-stock.json darling-metrics-after.json width-errors.json
# regenerate the conf and the symbol map
python3 runtime/fonts/conf/gen-conf.py
python3 runtime/fonts/symbols/gen-symbol-map.py --phosphor <@phosphor-icons/web>/src --tabler <@tabler/icons-webfont>/dist \
  --names <sf-symbols-typescript>/dist/index.d.ts --out runtime/fonts/symbols/sf-symbols-map.json
```

Screenshots (window captures from the final E2B run):

| file | shows |
|---|---|
| `01-appkit-stock.png` | Darling as shipped: every row in a fallback font, no symbols (the API is missing) |
| `02-appkit-installed-shim.png` | bundled, URL-registered and graphics fonts; Apple names through the map; SF Symbols row with a placeholder |
| `03-appkit-launcher-only.png` | `FONTCONFIG_FILE` only: bundled fonts by family / PostScript name; run-time registration rows still fall back |
| `04-uikit-stock.png`, `05-uikit-installed-shim.png`, `06-uikit-launcher-only.png` | the same for UIKit (`UIAppFonts`) |
| `07-symbols-gallery.png` | 120 common symbols, weights, scales, outline/fill, tints, placeholder |
| `08-appkit-prefix-installed-shim.png` | the AppKit app installed in the prefix's `/Applications`, with the shim |
| `09-uikit-bold-system-font.png` | `runtime/uikit/apps/uikit_fonts.m` under map + shim: bold system text is Inter Bold |
