# Independent verification of macbox-publish output with rea

Date: 2026-12-10. Host: macOS 26 (Apple Silicon), Command Line Tools only (no Xcode, no iOS
SDK). Tools: rea 6.7.0 (`npx -y rea-agents`), rcodesign (apple-codesign) 0.29.0, Apple's
`/usr/bin/assetutil`, `codesign`, `plutil`, `lipo` (called by rea).

`<scratch>` stands for the temporary working directory. It was deleted after the run.

## Scope and independence

This is a second check of what `crates/macbox-publish` emits, using rea's inspectors instead of
the crate's own parsers (`car::parse_car`, `package::parse_macho`, `preflight`).

**How independent it is.** rea's provenance records show that its Apple providers wrap Apple's
tools on this Mac:

| rea command | wraps |
|---|---|
| `inspect-asset-catalog` | `assetutil --info` |
| `inspect-plist` | `file` and `plutil -convert json` |
| `inspect-signature` | `codesign -d --verbose=4`, `-r-`, `--entitlements` |
| `list-architectures` | `lipo -detailed_info` |
| `inspect-macho` | otool/dyld_info-style load-command dumps |

So the check is independent of macbox-publish's code, but not of Apple's tools. For Assets.car
it uses the same oracle (`assetutil`) as `crates/macbox-publish/tests/car_assetutil.rs`. What it
adds is a second, crate-independent reading of the plist, Mach-O and signature, plus a diff
against Apple-built catalogs and plists done outside the crate.

**What it cannot show.** The host has no Apple-built iOS (`ios` platform) catalog, no
Xcode-signed iOS app and no Xcode. Every Apple baseline below is a Mac Catalyst
(`macosx-ios`) or macOS system app. Differences that depend on platform (`ios` vs
`macosx-ios`, phone/pad vs universal idioms, PlatformVersion) are therefore marked
**indeterminate**, not scored as risks. Nothing here has been uploaded to App Store Connect.

## Test artifacts (all synthetic, created at runtime)

- **Generator.** A scratch Rust program (`<scratch>/gen`, path dependency on
  `crates/macbox-publish`) calls the crate's real pipeline:
  `package::package_with(&PackageOptions{ icon: IconInput::Png1024(..),
  uses_non_exempt_encryption: Some(false), rcodesign: Some(..), .. }, &XcodeToolchain::new(xid))`,
  then `preflight::preflight(&ipa)`. It also writes a standalone
  `car::build_app_icon_car(.., CarOptions::ios("17.0"))`.
- **Crate revision.** Built from the working tree while another agent was editing it. HEAD was
  `cc11320` and `car.rs` / `tests/car_assetutil.rs` had uncommitted changes. Commit `344495f`
  ("ci: … rustfmt, clippy …") then touched exactly those two files, and the crate was clean at
  `344495f` when this report was written. To re-check newer code you need a fresh `.ipa`: either
  rebuild a generator like the one described here, or run `macbox publish … --dry-run` with a
  real distribution identity. Then run `scripts/verify-publish-with-rea.sh` on the result. The
  scratch generator itself was deleted with the scratch directory.
- **Executable.** `clang -arch arm64 -O2` of `int main(void){return 0;}` (macOS target), retargeted
  with `vtool -set-build-version ios 17.0 26.1 -replace`. The result is a real linked arm64 Mach-O
  (`__PAGEZERO`/`__TEXT`/`__LINKEDIT`, chained fixups, LC_MAIN) with `LC_BUILD_VERSION` platform
  IOS. It is *not* an Xcode/iOS-SDK build: `ntools = 0` is a vtool artifact.
- **Info.plist input.** Bundle ID `com.example.demo`, version 1.0 (1), MinimumOSVersion 17.0,
  UIDeviceFamily [1,2], UILaunchScreen {}, UIRequiredDeviceCapabilities [arm64], and a
  PrivacyInfo.xcprivacy. Everything except DT*, CFBundleIconName, CFBundleIcons{,~ipad} and
  ITSAppUsesNonExemptEncryption is generator input, not crate output.
- **Icon.** A 1024x1024 opaque RGB PNG (gradient plus disc), the same as the crate's oracle test.
- **Signing.** `rcodesign generate-self-signed-certificate --profile apple-distribution
  --team-id TEAM123456` gives `CN=Apple Distribution: Example Dev (TEAM123456), OU=TEAM123456`.
  It was packed to `.p12` with `openssl pkcs12 -export` (3DES, test-only password).
- **Profile.** A fake App Store `.mobileprovision`: an XML plist inside non-CMS bytes, the same
  shape as the crate's `testutil::profile_bytes`. Team TEAM123456, `beta-reports-active`, no
  devices, `get-task-allow` false.
- **XcodeIdentity.** The example values from `docs/PUBLISHING.md`: 26.1 / 17B55 /
  iphoneos26.1 / 23B77. These are not read from a real Xcode.

Packaging succeeded. The `.ipa` preflight returned only two Info findings
(`launch-screen-empty`, `build-machine-os`) and **no errors**; see finding R1.

## Commands run

Every rea call used `--format json` and ran unsandboxed (rea spawns Apple tools).

| # | Command | Result |
|---|---|---|
| 1 | `rea --help`; `--help` for `inspect-asset-catalog`, `inspect-plist`, `inspect-macho`, `inspect-binary-layout`, `inspect-signature`, `inspect-keyed-archive` | Usage captured. `inspect-asset-catalog` takes an `.app` bundle. `inspect-binary-layout` says "Local ELF binary". |
| 2 | `cargo install apple-codesign --locked` (scratch CARGO_HOME) | rcodesign 0.29.0 built (a few minutes; not timed). |
| 3 | generator: `package_with` + `preflight` | **First run failed**: rcodesign could not reach `timestamp.apple.com:80` (blocked by the sandbox): `Error: CMS error: Time-Stamp Protocol error: bad HTTP response`. With that host allowed, the `.ipa` was written (45 KB, 11 zip entries, Payload/ only). Preflight: 0 errors, 2 info. See R3. |
| 4 | `rea inspect-asset-catalog <scratch>/ipa-x/Payload/Demo.app` | 5 records: header + 2 Icon Image (phone, pad) + 2 MultiSized Image. Platform `ios`, PlatformVersion 17.0, StorageVersion 17, SchemaVersion 2, CoreUIVersion 975. |
| 4b | Baseline selection: `assetutil --info` over every `/System/Applications/*.app` and `/System/Library/CoreServices/*.app` catalog | All have platform `macosx` or `macosx-ios`; none is `ios`. The `macosx-ios` ones with AppIcon renditions (Books, Clock, FaceTime, FindMy, Home, Journal, Maps, Messages, News, Phone, Podcasts, Stocks, Weather, Batteries) were candidates. |
| 5 | `rea inspect-asset-catalog` on `/System/Applications/{Weather,Stocks,Phone}.app` and `/System/Library/CoreServices/Batteries.app` (read in place) | All `macosx-ios`, Xcode 26.3 (17E6107), one universal 1024 Icon Image + one MultiSized Image per AppIcon. Batteries also has Icon Composer layers (IconGroup, IconImageStack, Vector, Named Gradient, Color). |
| 6 | `rea inspect-asset-catalog /System/Library/ExtensionKit/Extensions/EventKitUIRemoteUIExtension.appex` | Error `target_unavailable`: rea accepts files and `.app` bundles, not `.appex` directories. |
| 7 | `rea inspect-plist <app>` | Stamped Info.plist, 29 keys, XML format. |
| 8 | `rea inspect-plist /System/Applications/{Weather,Stocks}.app` | Apple DT* set for comparison. |
| 9 | `rea inspect-plist <app> --relative-path embedded.mobileprovision` | Error: plutil cannot decode a CMS-wrapped profile (expected; the script decodes it first with `security cms -D`). |
| 10 | `rea inspect-plist <app> --relative-path PrivacyInfo.xcprivacy` and `--relative-path _CodeSignature/CodeResources` | Privacy manifest parsed. CodeResources: `files` (6), `files2` (5), `rules` (5), `rules2` (10). |
| 11 | `rea inspect-macho <app>` and `<app>/Demo` | arm64 only, `LC_BUILD_VERSION` platform IOS, minos 17.0, sdk 26.1, ntools 0, flags 0x00200085 (NOUNDEFS, DYLDLINK, TWOLEVEL, PIE), one dependency `/usr/lib/libSystem.B.dylib`, `LC_CODE_SIGNATURE` 14336 bytes, no `LC_ENCRYPTION_INFO_64`. |
| 12 | `rea list-architectures <app>/Demo` | `[arm64]`, thin. |
| 13 | `rea inspect-binary-layout <app>/Demo` | Error `capability_unavailable`: "pwntools artifact profile supports Linux x64 only". Mach-O layout was covered by commands 11, 12 and `rcodesign print-signature-info`. |
| 14 | `rea inspect-signature <app>` and `<app>/Demo` | Signed. Identifier `com.example.demo`. SHA-256 cdhash. Authority `Apple Distribution: Example Dev (TEAM123456)`. **`team_identifier: null`**. DR `identifier "com.example.demo" and certificate root = H"…"`. Entitlements as expected. Timestamp present. hardened_runtime false. |
| 15 | `rea inspect-artifact <scratch>/out/Demo.ipa` | IPA inventory: 12 nodes, 11 edges (zip root, Mach-O, plists, Assets.car, PNGs, profile). Only the first part of the output was reviewed. |
| 16 | `rea inspect-keyed-archive <app> Info.plist` | `unsupported_target`: not an NSKeyedArchiver archive. The bundle has no nibs or storyboards, so this command does not apply to macbox-publish output. |
| 17 | Cross-checks without rea: `rcodesign print-signature-info`, `codesign --verify --deep --strict -v`, `codesign -dvvv`, `assetutil --info` | CD v0x20400, sha256 only, flags 0, exec-seg MAIN_BINARY. Blobs: CodeDirectory, RequirementSet, Entitlements (XML), DER Entitlements (slot 7), CMS. CMS signed attributes include 1.2.840.113635.100.9.1/9.2 (CDHashes plist and CDHashes2). `codesign`: "valid on disk", "satisfies its Designated Requirement", `TeamIdentifier=not set`, sealed resources v2, rules=10, files=5. |
| 18 | Re-sign a copy with `rcodesign sign --timestamp-url none --team-name TEAM123456 …`, then `rea inspect-signature` | `team_identifier: TEAM123456`, no timestamp, signing works with no network. Confirms the fixes for R1/R3. |
| 19 | CAR header timestamp: raw `CARHEADER.storage_timestamp` read from our file and from Batteries' file, compared with `stat` | Both are **0**. assetutil's "Timestamp" is the file mtime (ours showed 315513000 = 1980-01-01 because it was unzipped; the standalone file showed its own mtime). So there is no difference. |
| 19b | Opaque flag scan: `assetutil --info` over the same `/System` catalogs, counting `Icon Image` records with `Opaque: true` | 9 of 1161 are `true`: all are small iPad sizes (20–167 px) in Screen Time.app, the one classic `.appiconset` (non-Icon-Composer) catalog. Screen Time's 1024 marketing icon is `Opaque: false`, like ours. |
| 19c | `rea inspect-plist` on a plist with `<data>` and `<date>` values (as in real profiles) | Decoded: data as `{"$plist_type":"data","base64":…}`, date as `{"$plist_type":"date","iso8601":…}`. The script handles both. |
| 20 | `scripts/verify-publish-with-rea.sh` on (a) our `.ipa`, (b) the re-signed `.app`, (c) the same `.app` with a fat arm64(ios)+x86_64(iossim) binary, (d) with an `iossim`-platform binary | (a) 1 FAIL (TeamIdentifier not set). (b) 0 FAIL, exit 0. (c) FAIL architectures `[x86_64, arm64]`; rea `inspect-macho` errored on that mixed-platform fat file. (d) FAIL platform IOSSIMULATOR. The FAIL paths work. |

## Findings, ranked by App Store risk

Source tags:

- **crate**: macbox-publish behavior.
- **harness**: caused by the synthetic test inputs.
- **baseline-limit**: the Apple baseline on this host is not iOS, so the difference cannot be
  scored.

Risk ratings:

- **High**: likely to block upload or processing.
- **Medium**: can let a bad build through, or depends on Apple behavior that is not verified.
- **Low**: cosmetic, or tolerated as far as is known.
- **None**: identical, or the difference is expected.

### R. Issues found (act on these)

| ID | Area | Our output | Expected / Apple | Source | Risk | Notes |
|---|---|---|---|---|---|---|
| R1 | `.ipa` preflight: team ID | A CodeDirectory with **no TeamIdentifier** passes preflight with 0 errors | The App Store needs a distribution signature whose team matches the profile | crate (`preflight.rs` `check_signing`, L951 at `344495f`: `if let (Some(p), Some(team)) = …` skips the check when the team is `None`) | **Medium** | Real Apple certs get the team ID automatically (rcodesign 0.29 `set_team_id_from_signing_certificate` returns early unless the cert is Apple-signed: `signing_settings.rs` ~L484), so normal users are fine. `docs/research/rcodesign.md` says the team ID is set "when one is present"; it should say "when the certificate is Apple-issued". A wrong or self-made cert would pass preflight and fail at upload (ITMS-90035-class invalid signature). |
| R2 | `.ipa` preflight: signer trust | A self-signed "Apple Distribution: …" cert, with DR `certificate root = H"…"`, passes preflight | DR `anchor apple generic and certificate leaf[subject.CN] = … and certificate 1[field.1.2.840.113635.100.6.2.1]`; CMS chain to the Apple WWDR CA | crate (no check of DR or chain) | **Medium** | Same false-negative class as R1. It only matters with a non-Apple cert. |
| R3 | Signing needs network | rcodesign calls `http://timestamp.apple.com/ts01`; with no egress it fails hard (`Time-Stamp Protocol error`) | `docs/PUBLISHING.md` says "The dry run never contacts Apple" | crate (`macbox-build::argv::rcodesign_sign_args` never passes `--timestamp-url`) | **Low** for rejection, **High** for operation | The dry run fails in egress-filtered sandboxes and contradicts the docs. Apple re-signs App Store binaries; whether App Store Connect wants a secure timestamp is unverified. Xcode's codesign for iOS distribution is not observable here. |
| R4 | Team ID passed explicitly | Not passed (relies on rcodesign deriving it from the cert) | `--team-name <profile TeamIdentifier>` makes it deterministic | crate | Low | Belt and braces for R1. Verified in command 18. |

### Assets.car (ours vs Apple macosx-ios AppIcon catalogs: Batteries, Phone, Stocks, Weather)

| Field | Ours | Apple | Source | Risk |
|---|---|---|---|---|
| AssetType / Icon Index / Scale / PixelWidth x PixelHeight | Icon Image / 1 / 1 / 1024x1024 | same | — | None |
| Encoding / Compression / ColorModel / Colorspace / BitsPerComponent | ARGB / lzfse / RGB / srgb / 8 | same | — | None |
| Opaque | false (for an opaque source PNG) | false for all 4 Icon Composer icons, and false for the 1024 **marketing** icon in Screen Time.app (the closest classic `.appiconset` catalog); only Screen Time's small iPad icons are true | — | None on this evidence: Apple's own `.appiconset` 1024 icon carries the same flag. The ITMS-90717 alpha check presumably reads pixels, which come from an opaque PNG; not verified against App Store processing. |
| NameIdentifier | 6849 | 6849 | — | None |
| MultiSized Image record | one per idiom, `1024x1024 index:1 idiom:<idiom>` | one, `idiom:universal` | — | None (shape matches) |
| StorageVersion / SchemaVersion / CoreUIVersion | 17 / 2 / 975 | 17 / 2 / 975 | — | None |
| CARHEADER storage timestamp | 0 | 0 | — | None (assetutil shows file mtime) |
| Idiom | phone + pad (master stored twice, `IconLayout::PerIdiomMaster`) | universal | baseline-limit | Indeterminate (Medium if wrong). The Apple samples are Catalyst Icon Composer builds. `docs/research/publish-car-format.md` §5.2 already records both shapes: Batteries universal [OBS], and actool 26.6 iOS per-idiom [3P, "Not verified here"]. `docs/PUBLISHING.md` ("What is verified") says the writer has not been diffed against iOS actool output. Do not change it on this evidence. |
| Platform | `ios` | `macosx-ios` | baseline-limit | None expected (device build) |
| PlatformVersion | 17.0 (= MinimumOSVersion) | 26.7 (equals both their SDK and minimum OS) | baseline-limit | Indeterminate |
| Key Format | Scale, Idiom, Subtype, **Dimension2**, Identifier, Element, Part, State (8) | Batteries: same minus Dimension2 (7). Phone: Appearance + same 8 (9). Weather/Stocks: Appearance + 7 | crate | Low (the key format is self-describing; both shapes occur in Apple output) |
| Appearances | `{UIAppearanceAny: 0}` | Batteries: same; others add Dark/Light/Tintable | — | None |
| RenditionName | `AppIcon1024x1024.png` | `AppIcon1024x1024_UIAppearanceAny_<UUID>-<n>-<hex>.png` | crate / baseline-limit | Low (internal name; the Apple suffix comes from the Icon Composer pipeline) |
| AssetStorageVersion / MainVersion / Authoring Tool | `macbox-publish 0.1.0 (CoreUI 975 storage 17 layout)` / `@(#)PROGRAM:macbox-publish …` | `Xcode 26.3 (17E6107) via AssetCatalogAgent-AssetRuntime` / `@(#)PROGRAM:CoreUI PROJECT:CoreUI-975.2` / `CoreThemeDefinition-653.4 …` | crate (deliberate, honest strings) | Low; App Store processing use of these strings is unverified |
| ThinningParameters / "Thinning With CoreUI Version" header keys | absent | present | baseline-limit (installed, thinned system catalogs) | None (an uploaded catalog is not thinned yet) |
| Icon Composer layers (IconGroup, IconImageStack, Vector, Named Gradient, Color `AppIcon_Assets/*`) | absent (flat icon) | present in Batteries | crate scope | Low for rejection; UX gap: no Liquid Glass dark, tinted or clear variants |

### Info.plist (stamped; Apple baseline = Weather/Stocks, macOS-family)

| Key | Ours | Apple | Source | Risk |
|---|---|---|---|---|
| DTXcode | `2610` from 26.1 | `2630` from 26.3 (same `%02d%d%d` rule) | — | None |
| DTXcodeBuild / DTSDKBuild / DTCompiler / DTPlatformName / DTPlatformVersion / DTSDKName | present, consistent (`iphoneos26.1`, `iphoneos`, `26.1`, `com.apple.compilers.llvm.clang.1_0`) | present (macOS values) | — (values are the example identity) | None |
| DTPlatformBuild | `23B77` (= DTSDKBuild) | `""` on the macOS apps | baseline-limit | Low. `docs/research/publish-xcode-stamps.md` records the same: rules_apple copies DTSDKBuild, third-party Xcode-built Mac apps have DTPlatformBuild = DTSDKBuild, and Apple first-party apps have `""`. |
| BuildMachineOSBuild | absent | present (`23A344017`) | crate (deliberate) | Low to Medium, unverified; the crate already reports it as Info `build-machine-os` |
| CFBundleIconName | `AppIcon` | `AppIcon` | — | None |
| CFBundleIcons / CFBundleIcons~ipad | `CFBundlePrimaryIcon {CFBundleIconFiles:[AppIcon60x60(,AppIcon76x76)], CFBundleIconName: AppIcon}` plus loose `AppIcon60x60@2x.png`, `AppIcon76x76@2x~ipad.png` | macOS uses CFBundleIconFile (not comparable) | baseline-limit | Low (matches the reported actool iOS shape; no iOS baseline here) |
| ITSAppUsesNonExemptEncryption | `false` (as requested) | n/a | — | None |
| File format | XML | Xcode writes binary plists for iOS targets | crate | Low (ASC accepts XML Info.plist) |

### Executable (harness input; crate only re-signs it)

| Check | Result | Risk |
|---|---|---|
| Architectures (`list-architectures`, `inspect-macho`) | thin arm64; no x86_64, arm64e or simulator slices | None |
| LC_BUILD_VERSION | platform IOS (2), minos 17.0 (= MinimumOSVersion), sdk 26.1 | None (sdk is the harness value) |
| ntools | 0 | harness (vtool); an Xcode or ld64 build records the ld version. None for the crate |
| Encryption | no LC_ENCRYPTION_INFO_64 | None |
| Dependencies | `/usr/lib/libSystem.B.dylib` only | None |
| Load commands after signing | LC_BUILD_VERSION still IOS 17.0 / 26.1 after signing; LC_CODE_SIGNATURE grew from 280 to 14336 bytes (so `__LINKEDIT` grew too). Other load commands were not diffed. | None |

### Code signature (rcodesign via macbox-publish)

The "Expected" column is from Apple's codesign behavior as documented and from rcodesign's
source. It was **not observed** on this host: there is no Xcode-signed iOS app here.

| Field | Ours | Expected (not observed here) | Source | Risk |
|---|---|---|---|---|
| CodeDirectory | v0x20400, SHA-256 only, flags 0, exec-seg MAIN_BINARY, 7 special slots | same shape (SHA-1 alt CD only needed for minOS < 11) | — | None |
| Blobs | CD, Requirements, XML entitlements, **DER entitlements (slot 7)**, CMS | same | — | None |
| CMS signed attributes | content type, message digest, signing time, CDHashes plist (100.9.1), CDHashes2 (100.9.2), timestamp token | same set | — | None |
| TeamIdentifier | **not set** | team ID | harness (self-signed cert) + crate (R1, R4) | see R1 |
| Designated requirement | `identifier … and certificate root = H"…"` | `anchor apple generic and …` | harness (self-signed) + crate (R2) | see R2 |
| Certificate chain in CMS | leaf only | leaf + Apple WWDR G3 (+ root) | harness | n/a here |
| Entitlements | application-identifier `TEAM123456.com.example.demo`, com.apple.developer.team-identifier, get-task-allow false, beta-reports-active true | Xcode's App Store export: the same core set | — | None |
| keychain-access-groups | dropped (profile has `TEAM123456.*`) | Xcode adds it only when the target requests it, as far as is known | crate | Low, unverified |
| CodeResources | rules (5) and rules2 (10) equal the iOS default set; seals Assets.car, both loose icons, embedded.mobileprovision, PrivacyInfo.xcprivacy; Info.plist bound via special slot 1 | same | — | None |
| `codesign --verify --deep --strict` | valid on disk, satisfies DR | — | — | None |

### IPA container

| Field | Ours | Risk |
|---|---|---|
| Top-level entries | `Payload/` only (no SwiftSupport needed for minOS 17 without Swift dylibs) | None |
| Zip timestamps | 1980-01-01 (DOS epoch, deliberate for reproducibility) | Low (Xcode IPAs use real times; no known check) |
| Compression | deflate; directories stored | None |

## Concrete code fixes (not applied: crates/macbox-publish is owned by another agent)

1. **R1, preflight.rs L951** (`check_signing`, main-executable block). When a signature is
   required, add an Error finding `team-id-missing` if `sig.team_id` is `None`, for example
   "the CodeDirectory has no TeamIdentifier; sign with the Apple Distribution certificate of
   team <profile team>". Keep the existing `team-mismatch` comparison. Add a unit test with
   `FakeMachO { cms: true, team_id: None, .. }`.
2. **R2, preflight.rs + package.rs `CodeSignatureInfo`.** Parse the RequirementSet blob (slot 2)
   or the CMS certificate set, and warn (or error, for an App Store `.ipa`) unless the designated
   requirement anchors at Apple (`anchor apple generic`) or the CMS set contains a cert issued by
   "Apple Worldwide Developer Relations". At minimum, check that the leaf subject OU equals the
   profile team.
3. **R3, macbox-build/src/argv.rs `SignArgs` / `rcodesign_sign_args`.** Add
   `timestamp_url: Option<String>` and emit `--timestamp-url none` by default for App Store
   signing (package.rs step 8), or make it explicit with a CLI flag. If the timestamp is kept,
   change `docs/PUBLISHING.md` ("The dry run never contacts Apple") to name
   `timestamp.apple.com` as the one host contacted during signing.
4. **R4, argv.rs `SignArgs`.** Add `team_name: Option<String>` → `--team-name`. In
   `package_with`, set it from `profile.team_id()` so the CodeDirectory team always matches the
   profile.
5. **Optional, Info.plist format.** Write the stamped Info.plist as a binary plist (`plist` crate
   `to_writer_binary`) to match Xcode's iOS output. This is low value; do it only if a byte-level
   diff with actool/Xcode output matters later.
6. **Open question, not a fix.** Confirm the phone+pad vs universal icon layout against a real
   Xcode 26 actool iOS build (gate (b) in `docs/research/publish-car-format.md`). Nothing on this
   host can settle it.

## rea limitations seen

- `inspect-binary-layout` supports only Linux x86-64 ELF (rea 6.7.0).
- `inspect-asset-catalog` accepts `.app` bundles or files, not `.appex` directories.
- `inspect-macho` failed ("Analysis could not complete") on a fat file mixing arm64/ios and
  x86_64/iossim slices. `list-architectures` still listed both slices.
- `inspect-plist` cannot read a CMS-wrapped `.mobileprovision`; decode it first
  (`security cms -D -i`).
- Plist dates come back as `{"$plist_type": "date", "iso8601": …}`.

## Reusable script

`scripts/verify-publish-with-rea.sh <App.ipa|App.app> [--out DIR] [--keep]` runs the commands
above on any `.ipa`:

- **What it inspects:** the app and every `.appex`, `Frameworks/*` Mach-O and nested binary
  (found by magic number), plus the decoded profile and the privacy manifest.
- **What it checks:** several dozen App Store rules (SDK ≥ 26, MinimumOSVersion ≥ 13, arm64-only
  device slices, platform IOS, Distribution signer, team ID = profile team, entitlements ⊆
  profile, get-task-allow false, beta-reports-active parity, AppIcon/CFBundleIconName, App Store
  profile kind and expiry, appex bundle-ID prefix, and others).
- **Output:** FAIL/WARN/INFO lines. It exits 1 on any FAIL.
- **Requirements:** macOS, npx (or `REA=/path/to/rea`), python3 and unzip.
