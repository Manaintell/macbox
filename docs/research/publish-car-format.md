# Compiled asset catalogs (`Assets.car`) for App Store publishing from Linux

Status: research notes for `crates/macbox-publish` (task: car-format). Written 2026-12-10.

Scope: the `.car` binary format, what Xcode's `actool` writes for an iOS **AppIcon**, the existing open-source writers, and what it would take to produce an `Assets.car` that App Store Connect accepts like an Xcode-built one.

## 0. Findings that block the design (read first)

1. **`assetutil --info` is not a sufficient oracle.** AssetKit, a clean-room writer, was gated in CI on `assetutil --info` (its README, "Tests"). The project's own format doc lists defects that parse cleanly in `assetutil` but fail at runtime ([AssetKit `docs/coreui-970-format.md`:32][ak-doc], §§4–6). Separately, a third party reported that an AssetKit `Assets.car` that `assetutil` accepted made App Store Connect leave the build in `PROCESSING` forever, with no error. Replacing only `Assets.car` with actool's output gave `VALID` in about 2 minutes ([xtool PR #219][pr219], comment by TartanLeGrand, 2026-10-12; [AssetKit PR #3][ak3]). **macbox-publish therefore needs three gates:**
   - (a) `assetutil --info` parses the file;
   - (b) a structural diff against an actool-produced reference catalog (§6);
   - (c) a real App Store Connect upload that reaches `VALID`.

   It should also offer an escape hatch: the user can supply a precompiled `Assets.car` and its partial Info.plist, compiled once on any Mac with their Xcode.
2. **The causes of the reported `PROCESSING` hang were found in BOM tree details, not in the image data.** I confirmed them independently on this Mac's own Apple catalogs (§2.3):
   - the tree header stores a big-endian key length;
   - each leaf of a fixed-length-key tree carries a copy of the keys;
   - bitmap rows are padded to 32 bytes.

   The fixes come from one reporter in an unmerged fork ([AssetKit PR #6][ak6], gulian, opened 2026-11-09). That reporter says builds then reached `VALID` and installed from TestFlight, but this is **third-party, not verified by us**.
3. **No writer is merged anywhere.** The xcbuild `actool` clone does not put app icons in the `.car` at all (§4.1). AssetKit main (SHA `e763558`) lacks the fixes above. xtool main (SHA `27c3022`) has no asset catalog support: it copies one loose PNG and sets `CFBundleIconFile` (`Sources/PackLib/Packer.swift:189-209`). This does not meet the App Store's asset catalog requirement for iOS 11+ ([Apple forums 92638][f92638]).
4. **What this host cannot show.** This Mac has Command Line Tools only (`xcode-select -p` gives `/Library/Developer/CommandLineTools`), so there is no `actool`. There is also no iOS-platform catalog with an AppIcon. Every Apple dump below comes from **Mac Catalyst (`macosx-ios`) and macOS** catalogs built by Xcode 26.3 / CoreUI 975. These are a proxy for iOS (`iphoneos`) output, not a substitute. §6 gives the commands to settle the remaining questions on a Mac with Xcode.

Evidence tiers used below:
- **[OBS]**: observed by me on this Mac. Read-only parsing of Apple-built `.car` files under `/System` with my own BOM parser, cross-checked with `/usr/bin/assetutil` (macOS 26.7.1, `DumpToolVersion` 975.2).
- **[SRC]**: read in source, cited as repo@SHA:path:line.
- **[3P]**: reported by a third party, not reproduced.

Where an [OBS] fact contradicts a [SRC] or [3P] claim, [OBS] wins, and the conflict is noted.

---

## 1. Sources found

| Source | What it is | Writes `.car`? |
|---|---|---|
| Timac, "Reverse engineering the .car file format" (2018) [timac] | The standard public write-up: BOM, CARHEADER, KEYFORMAT, CSI header, TLV and compression enums | no |
| facebookarchive/xcbuild @ `dbaee55` (2019, BSD) `Libraries/libbom`, `libcar`, `acdriver` | C/C++ BOM + CAR **reader and writer**, plus an `actool` re-implementation | yes, but old format (§4.1) |
| xtool-org/AssetKit @ `e763558` (MIT, Swift, 2026-05) | Clean-room actool for CoreUI 970 / Xcode 26, extracted from [xtool PR #219][pr219] (open, unmerged) | yes (§4.2) |
| gulian/AssetKit `app-store-processing` @ `e077f81` ([PR #6][ak6], [PR #3][ak3] discussion) | Fork with the BOM, row-padding and alpha fixes plus single-size master | yes; reported to pass App Store Connect [3P] |
| alexzielenski/ThemeEngine @ `4eb23a1` | Writes through Apple's **private** `CUIMutableCommonAssetStorage` (`ThemeKit/ThemeKit/CoreUI/CUIMutableCommonAssetStorage.h:11-15`) | macOS-only, via CoreUI; not usable on Linux |
| insidegui/AssetCatalogTinkerer @ `f520862`, bartoszj/acextract @ `df3b018`, steventroughtonsmith/cartool @ `7d2ca0a` | Readers built on private `CUICatalog` (`ACS/Source/AssetCatalogReader.m:112`, `acextract/AssetsCatalog.swift:63`, `cartool/main.m:59`) | no |
| PyPI `libCAR`, Go `carfile-go`, crates.io `car-parser-bom` 0.0.1 | Parsers only (search results; not cloned) | no |
| DBG.RE, "A Deep Dive into Apple's .car File Format" (2026) | Newer write-up. AssetKit says its attribute IDs are wrong for CoreUI 970 ([ak-doc]:36) | no |

Searches for "actool alternative linux" and "xcassets compiler open source" turned up nothing else. Flutter, Kivy and Godot all hand an Xcode project to Xcode. Tauri's bundler shells out to macOS `actool` and requires version 26 or later (docs.rs `tauri-bundler` 2.9.x `src/bundle/macos/icon.rs`, from search results; not cloned).

---

## 2. Container: BOM ("BOMStore")

### 2.1 Header and tables

| Offset | Type (big-endian) | Field | Notes |
|---|---|---|---|
| 0 | char[8] | `BOMStore` | |
| 8 | u32 | version = 1 | |
| 12 | u32 | number of blocks | Apple: equals the block-table count |
| 16 | u32 | index (block table) offset | Apple puts the tables **at the end**. Screen Time: blocks start at 512, vars at 116720, index at 116848 [OBS] |
| 20 | u32 | index length | |
| 24 | u32 | vars offset | |
| 28 | u32 | vars length | |

- Block table: `u32 count`, then `count × {u32 addr, u32 len}`. Block 0 is null. ([xcbuild `libbom/Headers/bom/bom_format.h`:71-100][xcb], [AssetKit `BOM/BOMWriter.swift`:9-13][ak])
- Vars table: `u32 count`, then `{u32 blockID, u8 nameLen, name}`.
- Var order in Apple output [OBS, 785 `/System` catalogs]:
  - `CARHEADER, RENDITIONS, FACETKEYS, [APPEARANCEKEYS], [COLORS], [LOCALIZATIONKEYS], KEYFORMAT, EXTENDED_METADATA, [CARGLOBALS], BITMAPKEYS`
  - The two most common orders are the 7-var form (440 catalogs) and the same without `APPEARANCEKEYS` (286).
  - AssetKit claims the order is load-bearing for iOS ([ak-doc]:28). Unverified; copying Apple's order costs nothing.

### 2.2 BOM tree ("tree")

Tree header block, 29 bytes [OBS, all catalogs]:

```
'tree'  u32 version=1  u32 childBlockID  u32 blockSize  u32 pathCount  u8 isPathInternal
u32 BE keyLength      <-- fixed key length, or 0xFFFFFFFF if keys differ in length
u32 0
```

Node block (`isLeaf u16, count u16, forward u32, backward u32`, then `count × {u32 valueBlockID, u32 keyBlockID}`) ([xcb] `bom_format.h`:102-122).

### 2.3 Leaf layout that App Store Connect depends on [OBS + 3P]

Counts are trees in the 785 `/System` catalogs. The script is `treestat.py` (§7).

| Tree | Fixed-length keys: header `keyLength` = key length **and** leaf = entries + `u32 0` + copy of every key in entry order, leaf size = `blockSize + Σ key lengths` | Variable-length keys: header `0xFFFFFFFF`, no key copy, leaf size = `blockSize` |
|---|---|---|
| RENDITIONS | 727 / 728 single-leaf trees | — |
| FACETKEYS | 163 | 541 (+72 older catalogs with header 0) |
| APPEARANCEKEYS | 86 | 365 |

- `RENDITIONS` has 44 trees with an internal (non-leaf) root, and `FACETKEYS` has 8. Large catalogs are multi-level B-trees; an icon-only catalog fits in one leaf.
- `BITMAPKEYS` uses `isPathInternal = 1` with inline u32 keys (the NameIdentifier), `blockSize 1024`, and key length 0.

This is exactly the defect reported to cause the App Store hang:
- AssetKit main writes key length 0 and no key copy ([AssetKit `BOM/BOMTree.swift`:57-84][ak]).
- The fork's bisect [3P, [ak3]] says:
  - patching the key length alone turned "stuck" into "FAILED, ITMS-90022/90023/91111 icons missing";
  - adding the leaf key copy gave `VALID`;
  - zeroing the copy failed again.

**Block allocation order (conflict).**
- AssetKit says value blocks must be allocated before key blocks, or `UIImage(named:)` fails ([ak-doc]:97-103).
- In Apple's Xcode 26.3 output, the **key block comes first**. Screen Time: FACETKEYS `AppIcon` key=10, value=11; renditions key=69, value=70 [OBS].
- A writer should follow Apple.

### 2.4 Keys are sorted

AssetKit sorts tree entries by byte comparison ([ak] `BOM/BOMTree.swift`:35-39) on the assumption that CoreUI binary-searches them. I did not verify sort order across Apple files. Treat it as a gate (b) diff item.

---

## 3. CoreUI blocks

Values are little-endian unless noted. Magics read "RATC", "ISTC" and "tmfk" on disk (LE multi-char constants `CTAR`, `CTSI`, `kfmt`), while `MLEC`, `KCBC`, `DWAR`, `META`, `COLR` and `SISM` are stored as written ([ak-doc]:54-66). On disk "SISM" is the LE constant `MSIS`.

### 3.1 CARHEADER: 436 bytes

Layout: [timac], [xcb] `car_format.h`:189-205, [ak] `CAR/CARHeader.swift`:22-55. Values are [OBS] for Xcode 26.3 output.

| Offset | Field | Apple value [OBS] |
|---|---|---|
| 0 | magic | `RATC` |
| 4 | coreuiVersion | 975 (CoreUI-975.2). AssetKit writes 970 |
| 8 | storageVersion | 17 |
| 12 | storageTimestamp | **0** (deterministic) |
| 16 | renditionCount | number of RENDITIONS entries (Screen Time: 50) |
| 20 | mainVersionString[128] | `@(#)PROGRAM:CoreUI  PROJECT:CoreUI-975.2 [LAR]` |
| 148 | versionString[256] | `Xcode 26.3 (17E6107) via AssetCatalogAgent-AssetRuntime` |
| 404 | uuid[16] | **all zero** |
| 420 | associatedChecksum | 0 |
| 424 | schemaVersion | 2 in most catalogs (522 of 785); 4 and 5 also occur |
| 428 | colorSpaceID | 1 |
| 432 | keySemantics | 2 in app catalogs that hold an AppIcon (Screen Time, Batteries); 1 in most framework catalogs |

Recommendation: do **not** claim to be Xcode in the version strings. The fork made tool mimicry opt-in, and spoofing them did not fix the hang ([ak3]).

### 3.2 EXTENDED_METADATA: 1028 bytes

`META` + 252 zero bytes, then three slots of (4 zero bytes + 252-byte NUL-padded string) for PlatformVersion, Platform and Authoring Tool, then 4 zero bytes ([ak] `CAR/ExtendedMetadata.swift`:3-41).

[OBS] Platform strings seen: `macosx`, `macosx-ios`, `ios`. Catalyst writes the macOS version (`26.7`) as PlatformVersion. For iOS it is presumably the deployment target; [3P] AssetKit writes the deployment target. Authoring Tool: `@(#)PROGRAM:CoreThemeDefinition  PROJECT:CoreThemeDefinition-653.4 ...`. **Unverified for `iphoneos`:** whether actool writes `ios` and the minimum deployment target (gate b).

### 3.3 KEYFORMAT ("tmfk")

`u32 version=0, u32 count, count × u32 attribute ID` ([timac]; [xcb] `car_format.h`:212-217).

[OBS] The token list is **per catalog**: it contains only the attributes the catalog uses, in an order actool picks.
- Screen Time (pad + marketing AppIcon + SF Symbol): `[12 scale, 15 idiom, 16 subtype, 26 glyphWeight, 27 glyphSize, 9 dimension2, 8 dimension1, 25 deploymentTarget, 17 identifier, 1 element, 2 part, 10 state]`
- Batteries (single 1024 universal icon, appearances): `[7 appearance, 12, 15, 16, 9, 17, 1, 2, 10]`

The fork reports that actool 26.5 writes ten tokens for a multi-size iPhone/iPad AppIcon, including Dimension1 ([ak3]).

AssetKit main hard-codes nine tokens ([ak] `CAR/KeyFormat.swift`:24-34). That is self-consistent but not actool's list.

Attribute IDs (from [timac] and [xcb] `car_format.h`:96-122; 26/27 inferred from assetutil's `kCRThemeGlyphWeightName` / `kCRThemeGlyphSizeName` order):

| ID | Attribute | ID | Attribute |
|---|---|---|---|
| 1 | element | 12 | scale |
| 2 | part | 13 | localization |
| 7 | appearance | 15 | idiom |
| 8 | dimension1 | 16 | subtype |
| 9 | dimension2 (assetutil "Icon Index") | 17 | identifier (NameIdentifier) |
| 10 | state | 25 | deploymentTarget |
| 26 | glyphWeight | 27 | glyphSize |

A rendition key is `count × u16 LE` tokens in KEYFORMAT order: 2 × count bytes (24 for Screen Time, 18 for Batteries).

Idiom values: 0 universal, 1 phone, 2 pad, 3 tv, 4 car, 5 watch, 6 marketing ([xcb] `car_format.h`:172-180; confirmed [OBS]: assetutil shows idiom `pad`=2 and `marketing`=6).

### 3.4 FACETKEYS

- Key: asset name (no NUL).
- Value: `u16 hotspotX, u16 hotspotY, u16 n, n × (u16 attr, u16 value)` ([timac]; [xcb] `car_format.h`:222-231).

[OBS] For `AppIcon`, the value is `(1=85 element, 2=220 part, 17=6849 identifier)`. Example bytes: `0000 0000 0300 0100 5500 0200 dc00 1100 c11a`.

**NameIdentifier for "AppIcon" is 6849 in every Apple catalog examined.**
- That covers 143 `/System` catalogs with an `AppIcon` facet, and older-CoreUI catalogs in the wider scan. So it is a deterministic function of the name.
- The general hash is **unknown**. It is not CRC32, FNV-1a, djb2/sdbm, CFStringHash, MD5 or SHA-1 (any 16-bit slice).
- Partial observation: incrementing the last character of a name adds 33³ (35937) mod 2¹⁶. The leading characters mix non-linearly.
- AssetKit uses `CRC32(name) & 0xFFFF` for other names ([ak] `CAR/FacetKeys.swift`:53-67). The fork hard-codes 6849 for `AppIcon` ([ak3]); that alone did not fix the hang.
- The identifier only has to be consistent between FACETKEYS, RENDITIONS and BITMAPKEYS inside one file. The claim that SpringBoard recomputes it ([ak-doc]:237) is unverified.

### 3.5 APPEARANCEKEYS

- Key: name string. Value: `u16` ID.
- iOS-family catalogs use `UIAppearanceAny`=0 and `UIAppearanceDark`=1, plus `UIAppearanceLight`=4 [OBS, Business.appex]. macOS catalogs use `NSAppearanceName*`, and `ISAppearanceTintable`=10 for tinted icons [OBS].
- Screen Time (icon only) has just `UIAppearanceAny`.

### 3.6 BITMAPKEYS: decoded here [OBS]

- Tree with inline u32 key = NameIdentifier.
- Value: `u32 1, u32 0, u32 len, then (len/4) u32s = [count, count × mask]`, followed by one trailing `u32 1`. Total = 12 + len + 4: 64 bytes for 12 KEYFORMAT tokens, 52 for 9.
- **Each mask is a bitmask of the values that attribute takes across the facet's renditions, in KEYFORMAT order. Identifier, element and part are `0xFFFFFFFF`.**
- Screen Time `AppIcon`: `scale=0b110` (1x,2x), `idiom=0x44` (pad, marketing), `subtype=1`, `glyphW=1`, `glyphS=1`, `dimension2=0x7f` (icon index 0..6), `dim1=1`, `deploy=1`, `-1,-1,-1`, `state=1`.
- The SF Symbol facet in the same file: glyphWeight mask `0x3fe` (weights 1–9), glyphSize `0x0e` (1–3), deploymentTarget `0x20` (5). This is consistent with the hypothesis.
- AssetKit main writes fixed templates with an "idiom × subtype count" ([ak] `CAR/BitmapKeys.swift`:17-80). For AppIcon these coincide with masks only by accident. The fork's `multisizeIcons` option switches to idiom and icon-index masks ([ak3]).

### 3.7 RENDITIONS values: CSI ("ISTC")

184-byte header ([timac]; [ak] `CAR/CSIHeader.swift`:46-78):

`tag, version=1, renditionFlags, width, height, scaleFactor(×100), pixelFormat, colorSpace, modtime(0), u16 layout, u16 0, name[128], u32 tvlLength, u32 bitmapCount, u32 0, u32 renditionLength`

This is followed by `tvlLength` bytes of TLVs `{u32 type, u32 len, data}`, then the body.

TLV types (the [timac] enum, plus [OBS] meanings):

| Type | Meaning |
|---|---|
| 1001 | slices `(1, 0, 0, w, h)` |
| 1003 | metrics `(1, 0,0,0,0, w, h)` |
| 1004 | blend/opacity `(0, 1.0f)`; `(0, 0)` on SISM records |
| 1006 | EXIF orientation / flag `1` |
| 1007 | bytesPerRow |
| 1010 | `INLK` internal link into a packed atlas |
| 1012 | icon-stack data |
| 1018, 1019 | symbol metrics |

Layouts [OBS]:

| Layout | Meaning |
|---|---|
| 12 | one-part-scale bitmap; standalone icon bitmaps |
| 1003 | internal reference (`INLK` to a packed atlas) |
| 1004 | packed image (`ZZZZPackedAsset-*`) |
| 1009 | color |
| 1010 | multisize-image index (`SISM`) |
| 1017 | SF Symbol SVG |
| 1019 | icon image stack (`.icon` files) |

Pixel formats on disk read `BGRA` (`ARGB`), ` 8AG` (`GA8 `), ` GVS` (`SVG `), `ATAD` (`DATA`).

**Bitmap body (MLEC) [OBS]**

`'MLEC', u32 A, u32 compression, u32 chunkCount`, then per chunk `'KCBC', 8 zero bytes, u32 rows, u32 len, LZFSE stream ('bvx2'/'bvxn')`.
- **compression** follows assetutil's "Compression": 4 = lzfse (all icon bitmaps), 11 = deepmap2 (most images). This matches the [timac] enum (`lzfse = 4`); deepmap2 = 11 [OBS].
- **chunking**: a 1024×1024 icon is **4 chunks, rows 341/341/341/1** (Screen Time). AssetKit's "1 or 3 chunks" ([ak] `CAR/MLECBody.swift`:21-24) is a guess. Chunking is probably not load-bearing ([3P]: a 1-chunk AssetKit body passed after the BOM fixes), but gate (b) should flag it.
- **u32 A: unresolved.** Across `/System` icon bitmaps (CSI flags `0x0`, compression 4) A = 1 in 1159 cases. Image renditions show A ∈ {0, 1, 2, 3}. Three different readings exist:
  - xcbuild: flags ([xcb] `car_format.h`:398-408);
  - AssetKit main: "compressionType 3";
  - fork: "1 = has alpha, 3 = opaque app-icon catalogs", where writing 3 everywhere made transparent pixels render black [3P].

  For icons, copy Apple's **1**.
- **bytesPerRow (TLV 1007)** is a multiple of 32 in **all 5189 `/System` layout-12 BGRA renditions** [OBS]. Pixel rows must be padded to match. A 180 px icon uses 736 bytes per row, not 720 ([ak6] [3P]: unpadded rows hung processing).

**Multisize index (part 218, layout 1010) [OBS]**

`'SISM', u32 1, u32 n, n × {u32 widthPt, u32 heightPt, u32 iconIndex}`, keyed with scale=1, the idiom, and dimension2=0. Non-integer sizes are truncated: 83.5 pt is stored as 83.

**CSI renditionFlags for icons [OBS]:** `0x0`. Imagesets use `0x10`, vector-derived images `0x114`, symbols `0x4`.

---

## 4. Existing writers

### 4.1 xcbuild `acdriver` (2019): not usable as-is

- `AppIconSet::Compile` copies PNGs to `AppIcon<w>x<h>@Nx~ipad.png` and writes `CFBundleIcons{,~ipad}.CFBundlePrimaryIcon.CFBundleIconFiles`. It **never adds the icon to the `.car`** ([xcb] `acdriver/Sources/Compile/AppIconSet.cpp`:97-141). That is pre-iOS-11 behaviour.
- `libcar` `Writer.cpp` uses old constants (`ui_version 0x131`, `storage_version 0xC`, random UUID, gzip "MLEC" with compression 2): [xcb] `libcar/Sources/Writer.cpp`:100-117 and `Rendition.cpp` `Encode`, lines 453-503.
- It also writes trees without sorting or key copies.
- Useful only as a BSD-licensed format reference.

### 4.2 AssetKit (MIT): the closest base, needs the fork fixes

- Main @ `e763558`: BOM tree key length 0 and no key copy ([ak] `BOM/BOMTree.swift`:57-84); MLEC first word 3; rows not padded; fixed 9-token KEYFORMAT; no part-218 SISM records; CRC32 identifiers. Per [3P], this output **hangs in App Store processing**.
- Fork @ `e077f81` (`gulian/AssetKit` branch `app-store-processing`) adds:
  - BOM key length, key copy, and variable-length `0xFFFFFFFF`;
  - 32-byte row padding;
  - alpha word = 1;
  - named colors in actool's form;
  - `OutputOptions` `dimension1Key`, `multisizeIcons` (part 218 plus iPhone 60pt@3x copy at subtype 1792), `actoolIdentifiers` (6849), `singleSizeMaster`;
  - all of these sit at `Sources/AssetKit/XCAssetCompiler.swift`:75-96 in the fork.

  The reported results are below [3P, [ak3] / [ak6]].

**Reported App Store Connect results for the fork [3P]**

| Build | Change | Result |
|---|---|---|
| 46 | container laid out like actool, key length 0 | stuck |
| 53 | key length patched | FAILED (icons missing) |
| 61, 66, 68 | key copy added | VALID |
| 67 | key copy zeroed | FAILED |
| 72 | unpadded rows | stuck |
| 73 | padded rows | VALID, icon shown |
| 70 | single-size master | accepted in about 3 minutes, installed from TestFlight |

- **Inconsistency to note:** the fork's own doc says the single-size path "has not been checked against actool output" (fork `docs/coreui-970-format.md`:251). The code comment says actool 26 stores only the master, once for iPhone and once for iPad (fork `XCAssetCompiler.swift`:87-90). The PR #3 discussion attributes the single-size shape to actool 26.6 ([ak3]).
- Licensing: AssetKit is MIT and vendors Apple's BSD-3 LZFSE reference encoder ([ak] README "Compression"). Rust options are a port, or the `lzfse` / `lzfse_rust` crates (not evaluated here).

---

## 5. What actool emits for an iOS AppIcon

### 5.1 Legacy size list (`.appiconset` with explicit sizes)

[OBS] proxy: Screen Time.app, Catalyst, Xcode 26.3, iPad sizes + marketing.

- **Bitmaps:** one part-220 rendition per source PNG. The CSI name is the source file name.
  - Key: scale (1|2), idiom, dimension2 = icon index.
  - Icon indexes: 1=20pt, 2=29, 3=40, 4=76, 5=83.5, 6=1024 marketing.
  - The fork reports a different numbering for an iPhone + iPad set compiled by Xcode 26.5: 20, 29, 40, 60, 76, 83.5 → 1–6, and marketing → 8 (fork doc:246) [3P]. So the numbering depends on which sizes the set contains. Copy actool rather than hard-coding.
- **Marketing 1024:** standalone layout-12 bitmap (MLEC lzfse, 4 chunks), idiom 6, scale 1.
- **Small sizes:** stored as **layout 1003 `INLK` links** into `ZZZZPackedAsset-*` atlas renditions (element 9, part 181, layout 1004). The fork's TestFlight passes suggest standalone layout-12 bitmaps are accepted instead [3P].
- **Size index:** one `SISM` part-218 record per (idiom[, subtype]) listing (points, index). Screen Time: pad `[20,29,40,76,83 → 1..5]`, marketing `[1024 → 6]`.
- **iPhone 60pt@3x:** also stored as a 2x rendition at subtype 1792, index 7, 90 pt ([3P] fork `ImageRenderer.swift`:105-117, from an actool 26.5 dump). Not visible on this Mac.

### 5.2 Single-size (Xcode 14+ default: one 1024×1024 universal image)

Apple: "iOS, iPadOS, tvOS, and watchOS apps can auto-generate all icon variations from a single 1024×1024 pixel image. This is the default..." ([Apple: Configuring your app icon][apple-icon]). Dark and Tinted variants are supported for iOS and iPadOS (same page).

- [OBS] Closest proxy: Batteries.app (Catalyst, built from an Icon Composer source).
  - One part-220 bitmap, 1024×1024, **idiom 0 (universal)**, dimension2=1.
  - One SISM record: universal `[1024 → 1]`.
  - Plus part-245 "IconImageStack" renditions (layout 1019, per appearance: Any, Dark, Tintable). The part-245 facet appears in 62 `/System` catalogs; all are Icon Composer (`.icon`) icons, which are out of scope for `.appiconset`.
- [3P] For an iOS `.appiconset` single-size source, actool 26.6 stores **only the 1024 master, once as idiom iphone and once as idiom ipad (icon index 1)**, plus two SISM records and no smaller renditions ([ak3]). **Not verified here.**
- Partial Info.plist for this case: **unverified** (§6).

### 5.3 Info.plist entries actool writes (`--output-partial-info-plist`)

- **Required:** `CFBundleIconName` = the app icon set name ("The name of the asset that represents the app icon", [Apple CFBundleIconName][apple-cfbin]). Without an asset-catalog icon, iOS 11+ submissions fail ([f92638]).
- [3P] Reported for actool 26.5 with a multi-size iPhone + iPad set (fork doc:248):
  - Loose PNGs next to `Assets.car`: **only** `AppIcon60x60@2x.png` and `AppIcon76x76@2x~ipad.png`.
  - `CFBundleIcons.CFBundlePrimaryIcon = { CFBundleIconFiles: ["AppIcon60x60"], CFBundleIconName: "AppIcon" }`
  - `CFBundleIcons~ipad.CFBundlePrimaryIcon = { CFBundleIconFiles: ["AppIcon60x60", "AppIcon76x76"], CFBundleIconName: "AppIcon" }`
  - The exact `~ipad` file list is unverified.
- AssetKit main writes every size as a loose file, without `~ipad`, and adds a top-level `CFBundleIconFiles` ([ak] `AppIcon/AppIconPlist.swift`:53-81). That differs from actool. Whether App Store validation cares is **unknown**.
- [OBS] Catalyst bundles are not a guide here. Screen Time's `Info.plist` has `CFBundleIconName = AppIcon` and `CFBundleIconFile = AppIcon` with no `CFBundleIcons`, but it is a macOS bundle.

---

## 6. Verification plan (gate b): run on a Mac with the user's Xcode 26+

These commands use only the user's own Xcode. Nothing Apple-built is copied into the repo.

```sh
# one catalog per case: multi-size iphone+ipad, single-size, single-size + dark/tinted
xcrun actool --compile out --platform iphoneos --minimum-deployment-target 17.0 \
  --target-device iphone --target-device ipad --app-icon AppIcon \
  --output-partial-info-plist out/partial.plist --output-format human-readable-text X.xcassets
xcrun assetutil --info out/Assets.car > out/ref.json
plutil -p out/partial.plist; ls out
```

The command shape follows AssetKit fork doc:255-259 and [ak-doc]:245-252. Then compare our writer's output with a field-by-field structural differ (BOM trees, KEYFORMAT, BITMAPKEYS masks, SISM, CSI/TLV, MLEC header), not a byte diff:
- LZFSE output and block numbering differ legitimately;
- UUID and timestamp are zero in both.

This settles:
- the iOS EXTENDED_METADATA platform strings;
- the KEYFORMAT token list for iPhone + iPad;
- the icon-index numbering;
- the single-size shape;
- the partial plist and loose PNG list;
- dark and tinted appearance renditions.

Gate (c): upload a throwaway build to App Store Connect / TestFlight. Watch for:
- `PROCESSING` that never finishes (BOM-level defect);
- ITMS-90022 / 90023 / 91111 (icons not found) or ITMS-90713 (missing `CFBundleIconName`).

---

## 7. Reproduction artifacts (outside the repo)

My read-only BOM/CAR parser and survey scripts are in `<scratch>/tmp/`:

| Script | Purpose |
|---|---|
| `carparse.py` | parser |
| `dump.py <car> [identifier]` | full structural dump |
| `tree.py`, `treestat.py` | BOM tree key length / key copy survey |
| `bpr.py` | bytesPerRow / MLEC survey |
| `sism.py` | AppIcon SISM shapes |
| `scan*.py` | platform, version and var-order census |

Run them with `python3 -I`. Clones are in `<src>/`: `facebookarchive_xcbuild`, `xtool-org_AssetKit` (branches `main`, `gulian-asp`, `pr2`, `pr3`), `xtool-org_xtool`, and the readers.

## 8. Recommendation for macbox-publish

1. **Default path: compile on a Mac.** If the user has Mac access (macbox-remote or CI), run their own Xcode's `actool` and import `Assets.car` plus `partial.plist` as artifacts. Results match Xcode exactly, which is the only route that is "indistinguishable" by construction.
2. **Linux path: port the fixed writer to Rust.** Port AssetKit with the fork's fixes, scoped to `.appiconset` only, and match actool's structure everywhere it is observable:
   - BOM tables at the end;
   - key-first block allocation;
   - tree key length and leaf key copy;
   - per-catalog KEYFORMAT;
   - BITMAPKEYS masks;
   - SISM part-218 records;
   - 32-byte-padded rows;
   - MLEC `1 / 4 / chunks` with LZFSE;
   - zero UUID and timestamp;
   - honest tool strings.

   Ship it behind all three gates. Treat any App Store Connect build that sits in `PROCESSING` for more than 15 minutes as a writer failure.
3. **Required in both paths:** write `CFBundleIconName` (and `CFBundleIcons` / `CFBundleIcons~ipad`, per §6) into Info.plist.
4. **Not recommended:** running the user's `actool` under Darling on Linux. It is possible in principle with macbox-darling, but actool depends on `AssetCatalogAgent` / CoreThemeDefinition. Untested.

[ak]: https://github.com/xtool-org/AssetKit/tree/e763558b55fcbb5a443b1d7b2c6f0972d8bd14f7
[ak-doc]: https://github.com/xtool-org/AssetKit/blob/e763558b55fcbb5a443b1d7b2c6f0972d8bd14f7/docs/coreui-970-format.md
[ak3]: https://github.com/xtool-org/AssetKit/pull/3
[ak6]: https://github.com/xtool-org/AssetKit/pull/6
[pr219]: https://github.com/xtool-org/xtool/pull/219
[xcb]: https://github.com/facebookarchive/xcbuild/tree/dbaee552d2f13640773eb1ad3c79c0d2aca7229c/Libraries
[timac]: https://blog.timac.org/2018/1018-reverse-engineering-the-car-file-format/
[f92638]: https://developer.apple.com/forums/thread/92638
[apple-icon]: https://developer.apple.com/documentation/xcode/configuring-your-app-icon
[apple-cfbin]: https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleiconname
