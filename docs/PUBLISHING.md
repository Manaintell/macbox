# Publishing an iOS app to TestFlight and the App Store

`macbox publish` takes an iOS app built in a Linux sandbox and turns it into an App
Store-signed `.ipa`. It then uploads that `.ipa` to App Store Connect, waits for Apple to
process it, and can add it to TestFlight groups or submit it for review. There is no Mac in
the loop. The library behind it is `crates/macbox-publish`.

> **Status: experimental.** The pieces are built and tested offline (see
> [What is verified](#what-is-verified-and-what-is-not)). **No build made this way has been
> uploaded to Apple yet.** Run `--dry-run` first. Upload to TestFlight before you submit
> anything for review. For a release that must not slip, use the
> [Mac fallback](#safe-fallback-build-and-upload-on-a-real-mac).

## What you need

All of the following are yours. macbox never ships, downloads or bundles Apple software or
credentials.

| What | Where it comes from | Flag / variable |
|---|---|---|
| Apple Developer Program membership | developer.apple.com | (none) |
| An app record in App Store Connect | App Store Connect > Apps > New App. The API cannot create apps. | `--app-id` or `--bundle-id` |
| App Store Connect API key (`AuthKey_<KEYID>.p8`, key ID, issuer ID) | App Store Connect > Users and Access > Integrations. A team key with the App Manager or Admin role is the safe choice (the minimum role for each step is not confirmed yet). An individual key also works: leave out the issuer ID. | `--asc-key-id`, `--asc-issuer-id`, `--asc-key-file`, or `MACBOX_ASC_KEY_ID`, `MACBOX_ASC_ISSUER_ID`, `MACBOX_ASC_KEY_PATH` (or the PEM itself in `MACBOX_ASC_KEY_P8`) |
| Distribution certificate and private key (`.p12`) | An "Apple Distribution" certificate, exported with its key | `--p12`, plus `--p12-password-env VAR` naming the variable that holds the password |
| App Store provisioning profile (`.mobileprovision`) | Certificates, Identifiers & Profiles > Profiles > "App Store Connect" type, for the app's bundle ID | `--profile` |
| Your own Xcode 26 or later | Download `Xcode.xip` from Apple yourself, then run `xtool sdk install Xcode.xip` | `--xcode` (default: the SDK that `xtool sdk install` installed) |
| A 1024x1024 PNG icon, no alpha | Your design files | `--icon` (or `--assets-car`, see below) |
| `rcodesign` on `PATH` | github.com/indygreg/apple-platform-rs releases | `--rcodesign` |

Secrets stay out of argv and output. The `.p12` password is read from the variable you name,
the API key is read from a file or `MACBOX_ASC_KEY_P8`, and the report prints none of them.
Error messages do not echo key material.

### Your Xcode and the SDK

Since 2026-04-28 Apple only accepts uploads built with Xcode 26 or later and the iOS 26 SDK.
macbox reads the version stamps Xcode would write into `Info.plist` (DTXcode, DTXcodeBuild,
DTSDKName, DTSDKBuild, DTPlatformVersion, ...) from your Xcode, and writes them into every
bundle. It never invents them.

- `xtool sdk install Xcode.xip` (the normal flavor) keeps `Xcode.app/Contents/version.plist`
  inside the installed `darwin.artifactbundle`, so `macbox publish` finds everything by
  itself.
- `xtool sdk install --slim` drops `version.plist`, so the Xcode version and build cannot be
  read from it. Either reinstall without `--slim`, or put a
  `macbox-xcode-identity.json` in the bundle (or anywhere) and pass it with `--xcode`.
  `xcode_version` and `xcode_build` are what `xcodebuild -version` prints (or
  `Xcode.app/Contents/version.plist`: `CFBundleShortVersionString`, `ProductBuildVersion`).
  The SDK fields come from the iPhoneOS SDK the slim install kept:
  `SDKSettings.json` (`CanonicalName` → `sdk_name`, `Version` → `platform_version`,
  `DefaultProperties.PLATFORM_NAME` → `platform_name`, `DefaultProperties.DEFAULT_COMPILER`
  → `compiler`) and `System/Library/CoreServices/SystemVersion.plist`
  (`ProductBuildVersion` → `sdk_build` and `platform_build`):

  ```json
  {
    "format": 1,
    "xcode_version": "26.1",
    "xcode_build": "17B55",
    "sdk_name": "iphoneos26.1",
    "sdk_build": "23B77",
    "platform_name": "iphoneos",
    "platform_version": "26.1",
    "platform_build": "23B77",
    "compiler": "com.apple.compilers.llvm.clang.1_0"
  }
  ```

  The values above are an example of the shape only. Use your own.
- `--xcode` also accepts `Xcode.app`, a `darwin.artifactbundle`, or an `iPhoneOS*.sdk`
  directory. A `.xip` is not read directly; install it with `xtool sdk install` first.

`BuildMachineOSBuild` is the macOS build of the Mac that ran Xcode. A Linux build has no
honest value for it, so macbox leaves it out.

## Step by step from a Linux sandbox

### 1. Build a release `.app` with xtool

```sh
xtool sdk install ./Xcode_26.xip     # once; your own copy of Xcode
cd MyApp                              # the SwiftPM package with Package.swift
xtool dev build -c release            # writes xtool/MyApp.app
```

`macbox build --release --platform ios` runs the same xtool build. Do not pass `--sign` to
xtool: that signs for development, and development builds are refused for the App Store.

### 2. Dry run: package, sign and preflight, with no network

```sh
export DIST_P12_PASSWORD='...'        # set it in your secret store, not in shell history
macbox publish xtool/MyApp.app \
  --profile MyApp_AppStore.mobileprovision \
  --p12 AppleDistribution.p12 --p12-password-env DIST_P12_PASSWORD \
  --icon AppIcon-1024.png \
  --uses-non-exempt-encryption false \
  --dry-run
```

The dry run never contacts Apple and needs no API key. Signing is offline too (see
[Signing details](#signing-details)). It runs this chain and stops before the upload:

1. Preflight the `.app` (arm64 device slices only, no simulator or test build, Info.plist
   keys, minimum OS, privacy manifest and required-reason APIs, and so on).
2. Package it: compile the icon into `Assets.car` and set `CFBundleIconName`, stamp the
   Xcode DT* keys, set `ITSAppUsesNonExemptEncryption` if you asked, embed the profile,
   check entitlements against the profile, sign inside-out with rcodesign using your
   `.p12` and the profile's team, and zip `Payload/` (plus `SwiftSupport/` when needed)
   into an `.ipa`.
3. Preflight the signed `.ipa` again, with signature, profile, team and signer-trust checks
   on.

Any error-severity finding stops the chain. The command then exits 1 and prints one error
on stderr that lists each **error** finding with its fix; warnings are not included, and
`--json` gives only the error string, not structured findings. Re-run with `-v` to log every
finding, warnings included. (The hint line under that error says "check macbox.toml"; ignore
it, `macbox publish` does not read macbox.toml.)

When nothing blocks, the report shows:

- the Xcode and SDK used;
- every finding, as `severity[code]: message` followed by `fix: ...`. Errors listed under
  "before packaging" may be ones that packaging fixes, such as the icon or export
  compliance. The `.ipa` preflight is the one that gates the upload;
- the `.ipa` path, bundle ID, version and build number.

Add `--json` for a machine-readable report: `ok`, `dry_run`, `xcode`, `app_findings`,
`ipa_findings`, `ipa`, `bundle_id`, `short_version`, `build_version`, `upload`,
`processing`, `testflight_group_ids`, `beta_review` and `review_submission`. Failures go
to stderr as `{"ok": false, "error", "kind", "hint", "exit_code"}`. The exit code is 0 on
success, 1 on any failure (including blocking preflight findings), 2 for usage errors and
4 when a tool such as `rcodesign` is missing.

### 3. Upload to App Store Connect

Drop `--dry-run` and give the API key:

```sh
export MACBOX_ASC_KEY_ID=ABC123DEFG
export MACBOX_ASC_ISSUER_ID=00000000-0000-0000-0000-000000000000
export MACBOX_ASC_KEY_PATH=$PWD/AuthKey_ABC123DEFG.p8
macbox publish xtool/MyApp.app \
  --profile MyApp_AppStore.mobileprovision \
  --p12 AppleDistribution.p12 --p12-password-env DIST_P12_PASSWORD \
  --icon AppIcon-1024.png --uses-non-exempt-encryption false
```

- The app record is found by the app's own `CFBundleIdentifier`. Pass `--bundle-id` or
  `--app-id` to choose it explicitly.
- Credentials and the app selector are checked before signing, so a missing key fails in
  seconds.
- The upload uses Apple's REST build-upload API (`buildUploads` / `buildUploadFiles`). It
  needs only HTTPS and works from Linux. Transporter is not used: on Linux it needs an
  `AppStoreInfo.plist` that only `xcodebuild` can produce.
- After the upload, macbox waits until the build's processing state is `VALID` and prints
  any warnings and notes Apple attached to the upload. Pass `--no-wait` to return
  right after the upload; it cannot be combined with the steps below.
- Every upload needs a `CFBundleVersion` higher than earlier uploads of the same version.

### 4. TestFlight

```sh
macbox publish ... \
  --testflight-group "Internal QA" --testflight-group "Beta" \
  --what-to-test "New onboarding flow" \
  --submit-beta-review              # only needed for external groups
```

Groups are looked up by name in the app's TestFlight groups and must already exist.
Internal groups with access to all builds get every `VALID` build automatically. Use
`--what-to-test-locale` for a locale other than `en-US`.

### 5. App Store review

```sh
macbox publish ... --submit-for-review
```

This finds or creates the App Store version for `CFBundleShortVersionString`, attaches the
build, and submits a review submission. The version's metadata must already be complete in
App Store Connect: description, keywords, screenshots, age rating, pricing and App Privacy.
If anything is missing, Apple answers with an error that lists it, and macbox prints that
error as Apple sent it. If the app's open review submission already holds other items (in-app
purchases, custom product pages), the submission is refused with a message listing them.

### Signing details

`macbox publish` runs `rcodesign sign` once on the staged `.app` with:

- **`--timestamp-url none`**: no secure timestamp, so signing needs no network. Without this
  flag rcodesign contacts `http://timestamp.apple.com/ts01` whenever it signs with a
  certificate (apple-codesign 0.29 `src/cli/mod.rs`: the `APPLE_TIMESTAMP_URL` constant at
  line 69, the `--timestamp-url` default at 1446-1451, its use at 1532-1537). Offline is also
  what Apple's own `codesign` does by default for an Apple Distribution certificate. When
  `--timestamp` is not given, it asks for a timestamp only if the leaf certificate carries
  the Developer ID marker extension. See Security,
  `OSX/libsecurity_codesigning/lib/CodeSigner.cpp`, `SecCodeSigner::Parser::Parser`: the
  "pick default" branch sets `mWantTimeStamp` from
  `certificateHasField(signerCert, devIdLeafMarkerOID)`. The `codesign(1)` man page says only
  that the default is "system-specific" and "may result in some but not all code signatures
  being timestamped". Library users can opt in to a time-stamp server with
  `PackageOptions::timestamp_url`.
- **`--team-name <TeamIdentifier of the profile>`**: the CodeDirectory always carries the
  profile's team. rcodesign otherwise takes the team from the certificate, and only when the
  certificate chains to an Apple CA (`signing_settings.rs` 470-500).

Not verified: the exact arguments Xcode's export passes for App Store distribution, and that
App Store Connect accepts a signature with no secure timestamp. Apple re-signs App Store
binaries, so it is expected to; no upload has tested it yet.

The `.ipa` preflight then checks who signed it:

- `team-id-missing` (error): the main executable has a CMS signature but no TeamIdentifier.
- `signer-not-apple` (error): neither sign of an Apple-issued certificate is present. The
  designated requirement does not demand `anchor apple generic` (a self-signed certificate
  gives `certificate root = H"..."`), **and** the CMS signature embeds none of Apple's root
  or WWDR CA certificates. Certificates are matched by the SHA-256 of the whole DER
  certificate, not by name. When only one of the two signs is present, the finding is the
  warning `signer-chain-incomplete`.
- `signer-not-in-profile` (error): the profile lists `DeveloperCertificates` and none of them
  is the certificate in the signature.

None of these is a cryptographic verification; App Store Connect does that.

**Self-signed test certificates.** Test fixtures and offline experiments can sign with a
self-signed "Apple Distribution" certificate (`rcodesign generate-self-signed-certificate
--profile apple-distribution`). Set `PackageOptions::allow_untrusted_signer` (library only;
there is no CLI flag) so that `signer-not-apple` and `signer-not-in-profile` are reported as
warnings, and the rest of the pipeline still runs. `publish` refuses this option unless
`dry_run` is set. Such a build can never be uploaded.

**Test builds are refused.** Packaging and preflight refuse any bundle that carries the
macbox test-build markers ([runtime/sdk/README.md](../runtime/sdk/README.md), "Test-build
marker"):

- the `MacboxTestBuild` key in any `Info.plist` in the bundle, at any depth, including the
  macOS `Contents/Info.plist` that `runtime/scripts/mac-bundle` writes. The spec is `true`;
  any value is refused;
- a Mach-O section named `__macbox_test`. The spec is `__TEXT,__macbox_test` holding exactly
  `MacboxTestBuild=true\n`; the section name in any segment is refused;
- the bytes `MacboxTestBuild=true` anywhere in a Mach-O file.

The finding code is `test-build`. Packaging stops with `refusing to package ...` and names
the file.

### Icon options

- `--icon PNG`: macbox writes `Assets.car` itself (a Rust port of the open-source CoreUI
  writer, with the fixes the community found necessary for App Store processing).
- `--assets-car FILE [--partial-info-plist FILE] [--icon-file FILE ...]`: use a catalog
  compiled by your own Xcode's `actool` on any Mac. This matches Xcode by construction and is
  the safest choice until the generated catalog has been through a real upload. On a Mac:

  ```sh
  xcrun actool --compile out --platform iphoneos --minimum-deployment-target 17.0 \
    --target-device iphone --target-device ipad --app-icon AppIcon \
    --output-partial-info-plist out/partial.plist Assets.xcassets
  ```

  Then pass `--assets-car out/Assets.car --partial-info-plist out/partial.plist` and one
  `--icon-file` for each loose PNG `actool` wrote to `out/`.
- Neither: the app must already contain `Assets.car` and `CFBundleIconName`.

## What is verified, and what is not

Verified:

- **Assets.car**: Apple's own `assetutil --info` (macOS) parses the generated catalog and
  lists the AppIcon renditions with the expected sizes, scales and idioms
  (`assetutil_accepts_generated_car` in `crates/macbox-publish/tests/car_assetutil.rs`, a
  macOS-only `--ignored` test). That file also holds macOS-only tests that compare the
  structure field by field with an Apple-built AppIcon catalog shipped in macOS, and check
  that Apple's `compression_tool` decodes the compressed chunks.
- **App Store Connect requests**: the paths, methods and request bodies follow Apple's
  OpenAPI specification for the App Store Connect API, version 4.6.1. JWT signing (ES256,
  team and individual keys, at most 20-minute tokens) and the whole client are tested
  against a local mock server (`crates/macbox-publish/tests/asc_client.rs`). The tests cover
  part uploads, commit retries, the three processing state machines, failures with ITMS
  details, 401 and 429 handling, TestFlight, beta review and review submission.
- **Packaging and preflight**: unit-tested on synthetic bundles, profiles and Mach-O files,
  including refusal of simulator slices, test builds (synthetic Mach-O files with the
  `__TEXT,__macbox_test` section), development profiles, expired profiles, entitlement
  mismatches, missing team IDs and self-signed signers.
- **Offline signing with the real rcodesign** (macOS `--ignored` test
  `oracle_real_rcodesign_offline_self_signed` in `crates/macbox-publish/src/package.rs`). It
  signs a real clang-built arm64 Mach-O, retargeted to iOS with `vtool`, using a self-signed
  Apple Distribution `.p12`, inside a sandbox that blocks `timestamp.apple.com`. `codesign
  -dvvv` then shows `TeamIdentifier` set to the profile's team and no timestamp, and preflight
  reports `signer-not-apple`. Without `--timestamp-url none`, the same signing fails with
  `Time-Stamp Protocol error`.
- **Designated-requirement reader**: `oracle_requirement_reader_matches_codesign` (macOS,
  `--ignored`) compares it with `codesign -d -r-` on signed host binaries (`anchor apple` and
  `anchor apple generic`), and checks that each one's CMS embeds an Apple CA certificate.

Not verified yet:

- **No real upload to Apple has been done.** Nobody has yet uploaded a macbox-built `.ipa`
  and seen it reach `VALID`, appear in TestFlight, or pass review.
- The writer follows the structure observed in Apple-built macOS and Mac Catalyst
  catalogs. It has not been diffed against `actool` output for an iOS app icon, which is
  the real reference.
- `assetutil` accepting a catalog is not enough on its own. A third-party writer whose
  output `assetutil` accepted left App Store builds stuck in `PROCESSING` with no error.
  The fixes macbox includes for that are reported to work by a third party, not by us.
  Treat a build that stays in `PROCESSING` for more than 15 minutes as a likely icon catalog
  problem, and retry with `--assets-car`.
- Which DT* keys Apple checks, and how it decides "built with Xcode 26 / iOS 26 SDK".
  Apple probably also reads the SDK version from each binary's `LC_BUILD_VERSION`, so the
  stamps and the binaries must agree.
- Xcode's uploader sends extra metadata files that a Linux client cannot produce. Reported
  REST uploads succeed without them. Whether leaving them out changes anything later is
  unknown.
- The exact metadata Apple requires before a review submission succeeds, and whether every
  external TestFlight build needs its own Beta App Review submission.

The research behind these points is in `docs/research/publish-asc-upload.md`,
`docs/research/publish-car-format.md` and `docs/research/publish-xcode-stamps.md`.

## Safe fallback: build and upload on a real Mac

Use the Mac lane when a release must not depend on unverified parts. A release lane on a
real Mac, `macbox release`, is being built; it is not available yet. Until then, open the
project in your own Xcode on any Mac, archive it, and upload it with Xcode's Organizer. A middle path keeps the
Linux upload but takes the riskiest part from a Mac: compile the icon with `actool` once and
pass it with `--assets-car`.

## Troubleshooting

Preflight finds most of these before upload. The finding code is shown in brackets, and the
fix printed with each finding says what to change. Apple publishes no index of ITMS codes.
Several of the numbers below come from forum posts and search snippets, not from an Apple
page. When a finding's own message names an ITMS code, that pairing comes from the
preflight code; the other pairings in the "related finding" column are best guesses.

| Apple's code | Meaning | Related macbox finding | What to do |
|---|---|---|---|
| ITMS-90713 | `CFBundleIconName` missing; iOS 11+ apps must use an asset catalog | `icon-name-missing`, `assets-car-missing` | Pass `--icon` or `--assets-car`. |
| ITMS-90022 / 90023 / 91111, ITMS-90704, ITMS-90717 | Required icon sizes or the 1024 "Any Appearance" icon not found; missing 1024 icon; large icon has alpha | (none) | Use a 1024x1024 PNG without alpha. If it persists, use `--assets-car` from `actool`. |
| (no code) build stuck in `PROCESSING` | Reported for defective `Assets.car` files | (none) | Retry with `--assets-car` from `actool`. |
| ITMS-90534 | Unsupported SDK or Xcode version (beta, or not a release Apple accepts) | `xcode-stamps-missing`, `sdk-stamp-mismatch`, `sdk-name-mismatch` | Install a release (not beta) Xcode 26+ with `xtool sdk install` and rebuild with it. |
| ITMS-90725 | Built with an SDK older than Apple requires | `sdk-too-old` | Rebuild with the iOS 26 SDK or later. Prebuilt binaries linked against an old SDK cause this too. |
| ITMS-90111 | Invalid toolchain | (none) | As for ITMS-90534. |
| ITMS-90530 | `MinimumOSVersion` missing or invalid | `minimum-os-missing`, `minimum-os-too-low` | Set a deployment target of iOS 13 or later (Apple's rule since 2026-09-09). |
| ITMS-90208 | The executable's minimum OS is newer than `MinimumOSVersion` | `minimum-os-mismatch` | Make the package's deployment target and `MinimumOSVersion` agree. |
| ITMS-90087 | Unsupported architectures (simulator x86_64 or i386 slices) | `simulator-binary`, `unsupported-arch` | Build for `arm64-apple-ios`, not the simulator, and remove simulator slices from prebuilt frameworks. |
| ITMS-90482 | Binary contains bitcode | `bitcode` | Rebuild prebuilt frameworks without bitcode. |
| ITMS-90426 | `SwiftSupport` folder missing | `swift-support-missing`, `swift-support-needed` | The app bundles `libswift*.dylib` (back-deployed runtime for minimum iOS below 26). macbox copies them into `SwiftSupport/iphoneos/` only when they still carry Apple's signature. Raise the deployment target to iOS 26, or rebuild so the toolchain's unmodified dylibs are embedded. |
| ITMS-90474 | iPad multitasking needs all orientations | `ipad-orientations` | Add the iPad orientations to Info.plist (xtool sets all four). |
| ITMS-90475 | iPad multitasking needs a launch screen | `launch-screen-missing` | Add `UILaunchScreen` (xtool sets an empty one). |
| ITMS-90683 | Missing purpose string (`NS*UsageDescription`) | (none) | Add the purpose string for each protected API the app uses. |
| ITMS-91053 | Required-reason API used without a declaration in the privacy manifest | `privacy-api-undeclared` | Add `PrivacyInfo.xcprivacy` at the app root with `NSPrivacyAccessedAPITypes`. The symbol scan is best effort. |
| ITMS-91061 / 91065 | A listed third-party SDK lacks a privacy manifest or a signature | (none) | Update the SDK to a version that ships both. |
| ITMS-90034 / 90035 | Missing or invalid signature | `binary-unsigned`, `adhoc-signature`, `not-signed`, `team-id-missing`, `signer-not-apple`, `signer-chain-incomplete`, `signer-not-in-profile` | Check that `rcodesign` is the real tool, the `.p12` holds the Apple-issued Apple Distribution certificate (with its key) that the profile lists, and the password variable is set. |
| (none; never uploadable) | A macbox test build (Darling / `mac-cc` / `mac-bundle` output) | `test-build` | Build the app for the device with `xtool dev build -c release` against the real iOS SDK. |
| ITMS-90161 | Invalid provisioning profile (missing, or a development / ad hoc profile) | `profile-missing`, `profile-not-app-store`, `profile-invalid`, `profile-expired` | Download an "App Store Connect" distribution profile for the bundle ID. |
| ITMS-90164 / 90046 | Signed entitlements do not match the profile (for example `get-task-allow = true`, or another app ID) | `get-task-allow`, `entitlements-app-id`, `profile-bundle-id`, `team-mismatch`, `beta-reports-active` | Use the App Store profile for this exact bundle ID and team. Never upload an `xtool dev build --sign` build. |
| (no code) duplicate build | A build with the same version and build number already exists | (upload error) | Raise `CFBundleVersion`. |

Other failures:

- **`no --xcode given and no xtool darwin SDK found`**: run `xtool sdk install Xcode.xip`, or
  pass `--xcode`.
- **`Xcode identity JSON: missing string ...` or a missing `version.plist`**: a slim SDK
  install. See [Your Xcode and the SDK](#your-xcode-and-the-sdk).
- **`App Store Connect credentials: ...`**: set `--asc-key-id` and `--asc-key-file` (or the
  `MACBOX_ASC_*` variables). A newly created key can be refused for a few minutes; macbox
  retries 401 answers a few times first.
- **HTTP 403**: the key was revoked or its role is too low for the step.
- **HTTP 409 or 422 on `--submit-for-review`**: Apple's message lists the metadata that is
  still missing in App Store Connect.
- **HTTP 429**: the per-key hourly request limit was reached. macbox backs off and retries;
  wait and run again if it gives up.
- **The error hint says "check macbox.toml"**: that is the generic hint for configuration
  errors. `macbox publish` does not read macbox.toml; follow the error message itself.
- Re-run with `-v` (or `-vv`) for a log of each step on stderr.
