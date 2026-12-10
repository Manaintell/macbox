# publish: what Xcode stamps into an iOS app, and what App Store validation checks

Scope: what Xcode adds to an iOS `.app`, its Info.plist and the `.ipa` at build, archive and export time; which of those things App Store Connect checks; and where in the user's own `Xcode.xip` each value comes from. The goal is for macbox-publish to produce, from Linux (xtool + SDK built from the user's xip), an upload that App Store Connect treats like an Xcode build.

Research date: 2026-12-10. Sources and their versions:
- xtool: commit 27c3022 (2026-12-04).
- xcbuild (facebookarchive): commit dbaee55 (2019, archived).
- bazelbuild/rules_apple: master at 22c1f07e (2026-12-10).
- fastlane: master at 0954e637 (2026-12-09).
- Apple docs: DocC JSON fetched from developer.apple.com/tutorials/data/documentation/....

Evidence grades used below:
- **[doc]**: Apple documentation I fetched and read.
- **[src]**: open-source code I read (file:line).
- **[obs]**: observed on this Mac (macOS 26.7.1, 25G241, Command Line Tools 27.0, no Xcode.app installed).
- **[forum]**: an Apple Developer Forums page I fetched and read.
- **[snippet]**: wording from a web-search summary only, not a page I fetched. Treat it as a lead.
- **[inference]**: my reasoning. Not verified.

Limitation: **no iPhoneOS.platform, iPhoneOS.sdk, Xcode.app or .xip exists on this machine.** I checked `/Applications`, `~/.swiftpm/swift-sdks`, `~/.config/swiftpm/swift-sdks` and the scratchpad. Every iOS-side path or key name below is either cited from source code that reads it, or labelled "by analogy with the macOS SDK, unverified". The verification step at the end exists to close this gap on a real xip.

## Facts

### A. DT* / build-environment keys

- **Xcode stamps a fixed set of build-environment keys into every bundle's Info.plist.** xcbuild's Info.plist processor (an open reimplementation of Xcode's) writes DTCompiler, DTXcode, DTXcodeBuild, BuildMachineOSBuild, DTPlatformName, DTPlatformBuild, DTPlatformVersion, DTSDKName and DTSDKBuild. It also writes MinimumOSVersion (from the deployment target) and UIDeviceFamily (from TARGETED_DEVICE_FAMILY). [src] facebookarchive_xcbuild/Libraries/builtin/Sources/infoPlistUtility/Driver.cpp:96-140
- **The best open-source recipe for deriving these values is rules_apple.** Bazel's rules_apple is a non-Xcode build system used for App Store apps, and it generates the keys from the toolchain. [src] rules_apple tools/environment_plist/environment_plist.sh:66-88:
  - `BuildMachineOSBuild` = `sw_vers -buildVersion`, the host macOS.
  - `DTCompiler` = `DefaultProperties:DEFAULT_COMPILER` read from `<iPhoneOS.platform>/Info.plist`.
  - `DTSDKBuild` = `ProductBuildVersion` from `xcodebuild -version -sdk iphoneos`.
  - `DTPlatformBuild` = **the same value as DTSDKBuild** (`platform_build=$"${sdk_build}"`, line 74).
  - `DTPlatformVersion` = `PlatformVersion` from `xcodebuild -version -sdk`.
  - `DTXcodeBuild` = the "Build version" line of `xcodebuild -version`.
  - `DTXcode` = `printf '%02d%d%d'` over the dotted Xcode version (line 80). So 7.1 → `0710`, 7.1.1 → `0711`, 26.0 → `2600`, 27.1 → `2710`.
- **rules_apple sets the platform keys statically.** It forces `CFBundleSupportedPlatforms = [platform.name_in_plist]` (`iPhoneOS`), `DTPlatformName = name.lower()` (`iphoneos`), `DTSDKName = "iphoneos" + sdk_version` (e.g. `iphoneos26.2`) and `MinimumOSVersion = minimum_deployment_os`. It also adds UIDeviceFamily and, when a launch storyboard is given, UILaunchStoryboardName. [src] rules_apple apple/internal/resource_actions/plist.bzl:333-373
- **xcbuild reads the build numbers from these files:**
  - SDK build: `<SDK>/System/Library/CoreServices/SystemVersion.plist:ProductBuildVersion`. [src] xcsdk/Sources/SDK/Product.cpp:33,73
  - Platform build: `<Platform>/version.plist:ProductBuildVersion`. [src] xcsdk/Sources/SDK/PlatformVersion.cpp:31,78
  - Xcode's version and build: xcbuild only hardcodes them (`XCODE_VERSION_ACTUAL "0720"`, `XCODE_PRODUCT_BUILD_VERSION "7C68"` in pbxsetting/Sources/DefaultSettings.cpp:167-168). Do not use xcbuild as the source for DTXcode.
- **A platform's own Info.plist carries DT* keys, but they describe the platform bundle, not the app.** xcbuild's Platform parser lists DTSDKBuild, DTPlatformBuild, DTXcode, DTXcodeBuild and BuildMachineOSBuild under "Ignored: build machine info" when it parses `<Platform>.platform/Info.plist`. The same file has an `AdditionalInfo` dictionary whose contents for iPhoneOS I could not see. [src] xcsdk/Sources/SDK/Platform.cpp:165-202. **Unverified** for iPhoneOS.
- **The macOS SDK on this Mac shows where those values live (format reference).** [obs]
  - `MacOSX26.5.sdk/SDKSettings.json` has top-level `Version: "26.5"`, `CanonicalName: "macosx26.5"`, `DisplayName`, `DefaultDeploymentTarget`, `MaximumDeploymentTarget: "26.5.99"`, and `DefaultProperties.DEFAULT_COMPILER = "com.apple.compilers.llvm.clang.1_0"` and `PLATFORM_NAME = "macosx"`.
  - The `SupportedTargets.<target>.SwiftCompatibilityLibraryNotNeededStartingIn` map gives, for example, `libswiftCompatibilitySpan.dylib: 26.0`.
  - SDKSettings.plist has the same keys. **It does NOT contain the SDK build number.** That number is in `MacOSX26.5.sdk/System/Library/CoreServices/SystemVersion.plist`: `ProductBuildVersion "25F70"`, `ProductVersion "26.5"`.
  - By analogy, an iPhoneOS SDK gives `DTSDKName` = `CanonicalName` (`iphoneos26.x`), `DTPlatformVersion` = `Version`, and `DTSDKBuild` = `SystemVersion.plist:ProductBuildVersion`. Unverified on iPhoneOS.
- **Real stamps observed on shipped apps.** [obs] `plutil -p /Applications/*.app/Contents/Info.plist`:
  - Ghostty and Transmission: `DTXcode 2710`, `DTXcodeBuild 27A9275`, `DTSDKName macosx27.0`, `DTSDKBuild 26A425`, `DTPlatformBuild 26A425` (equal to DTSDKBuild), `DTPlatformVersion 27.0`, `DTPlatformName macosx`, `DTCompiler com.apple.compilers.llvm.clang.1_0`, `BuildMachineOSBuild 26A434`.
  - Docker: `DTXcode 1640` / `16F6` with `macosx15.5` / `24F74`.
  - Apple's own Calculator: `DTXcode 2630`, `DTXcodeBuild 17E6107`, `DTPlatformBuild ""` (empty).
  - Several Electron apps (Claude, Cursor, Antigravity) have only DTCompiler, DTSDKBuild, DTSDKName, DTXcode and DTXcodeBuild. They are not App Store apps, so this says nothing about App Store acceptance.
- **Lead, not proof: a non-Xcode-built Mac app with a partial stamp set.** Edits.app (Meta, `FBBuck2 = true`, so built with Buck2) has DTPlatformBuild, DTPlatformName, DTPlatformVersion, DTSDKBuild, DTSDKName, DTXcode and DTXcodeBuild. It has **no DTCompiler and no BuildMachineOSBuild**, and it includes `embedded.provisionprofile`. [obs] There was no `_MASReceipt` in the bundle, so I could not confirm it came from the Mac App Store. It is also macOS, not iOS. Treat it as a hint that those two keys may not be checked.
- **An iOS-side forum report: DT* stamps do not decide the SDK verdict.** The archive Info.plist said `DTSDKName iphoneos26.2`, `DTPlatformVersion 26.2` and `DTXcode 2620`, yet App Store Connect still reported "This app was built with the iOS 18.1 SDK". The cause was a prebuilt executable linked against the old SDK. [forum] https://forums.unrealengine.com/t/ios-26-sdk-app-store-submission/2717478. **[inference]** Apple most likely reads the SDK version from each Mach-O's `LC_BUILD_VERSION` (`sdk` field), not only from the plist, so the plist stamps and the binaries must agree.
- **App Store Connect rejects builds it believes come from a beta or unsupported toolchain.**
  - Error text [forum, from a thread quoting it]: "ITMS-90534 Unsupported SDK or Xcode version. Your app was built with an SDK or version of Xcode that isn't supported. Although you can use beta versions of SDKs and Xcode to build and upload apps to App Store Connect, you need to use the latest Release Candidates (RC) for SDKs and Xcode to submit the app."
  - That thread shows the real iOS stamps `DTXcode 2720`, `DTXcodeBuild 27B52`, `DTSDKName iphoneos27.2`, `DTSDKBuild 24B8118`. **On iOS the SDK build (24B…) differs from the Xcode build (27B…).** https://developer.apple.com/forums/thread/854462
  - Apple's reply points to https://developer.apple.com/help/app-store-connect/release-notes/ for which builds are accepted.
  - Related, older code: ITMS-90111 "Invalid Toolchain". https://developer.apple.com/forums/thread/117438 [snippet]
- **A non-Xcode builder that omitted DT keys was told it used beta Xcode.** A Mac app built by a game engine with no DTPlatformBuild, DTXcodeBuild or DTSDKBuild got "This build is using a beta version of Xcode and can't be submitted" at external-TestFlight submission. [forum] https://developer.apple.com/forums/thread/725737. That the missing keys caused it is **the poster's belief only**: there is no Apple reply and no resolution. Even so, it is the strongest public signal that leaving the DT keys out is risky.
- **Upload deadline.** Since 2026-04-28, "Apps uploaded to App Store Connect must be built with Xcode 26 or later using an SDK for iOS 26…". Since 2026-09-09, "iOS and iPadOS apps uploaded to App Store Connect must target iOS 13 or later." [doc] https://developer.apple.com/news/upcoming-requirements/
- **Xcode's supported deployment range.** Xcode 26.6 through 27.3 beta 2 list deployment targets "iOS 15–27". Xcode 27.x needs macOS Tahoe 26.6 or later. [doc] https://developer.apple.com/xcode/system-requirements/ (fetched 2026-12-10). xtool's default minimum is `13.0` ([src] xtool Sources/PackLib/Planner.swift:25). That passes Apple's iOS 13 rule but is below what Xcode itself will build for.
- **fastlane reads `DTPlatformName` to decide the upload platform.** `iphoneos` maps to `ios`, and a missing key defaults to `ios`. It reads `CFBundleIdentifier`, `CFBundleShortVersionString` and `CFBundleVersion` from `Payload/*.app/Info.plist`. [src] fastlane fastlane_core/lib/fastlane_core/ipa_file_analyser.rb:11-37,57-70

### B. Other Info.plist keys

- **MinimumOSVersion.** "The App Store uses this key to indicate the OS releases on which your app can run. Don't specify `MinimumOSVersion` in the Info.plist file for apps built in Xcode. It uses the value of the Deployment Target." [doc] bundleresources/information-property-list/minimumosversion. Outside Xcode, the builder must write it and keep it equal to `LC_BUILD_VERSION.minos` [inference]. Mismatches are reported as ITMS-90208 "does not support the minimum OS version" [snippet]. An empty or too-low value is ITMS-90530 "Invalid MinimumOSVersion" [snippet].
- **UIRequiredDeviceCapabilities.** "Your app must include the UIRequiredDeviceCapabilities key in the Information Property List file that you submit with your binary." `arm64`: "Include this key for all 64-bit apps and embedded bundles, like extensions and frameworks." On updates "you can only maintain or relax capability requirements." [doc] bundleresources/information-property-list/uirequireddevicecapabilities. xtool sets `["arm64"]` on apps only, not on extensions. [src] xtool Sources/PackLib/Packer.swift:200-201
- **LSRequiresIPhoneOS.** "A Boolean value indicating whether the app must run in iOS." [doc] (the page has no further text). xtool sets `true`. [src] Packer.swift:202
- **CFBundleSupportedPlatforms.** xtool derives `["iPhoneOS"]` from the triple, or `["iPhoneSimulator"]` for simulator triples. [src] Packer.swift:203,221-239. rules_apple does the same. [src] plist.bzl:369. A simulator triple must never reach publish.
- **UIDeviceFamily.** Xcode derives it from TARGETED_DEVICE_FAMILY ("1,2" → `[1,2]`). [src] xcbuild Driver.cpp:117-139. xtool default is `[1,2]`. [src] Planner.swift:185
- **UILaunchScreen / UILaunchStoryboardName.** UILaunchScreen configures the launch UI "in a way that doesn't rely on storyboards. If you prefer to use storyboards, use UILaunchStoryboardName instead." [doc] bundleresources/information-property-list/uilaunchscreen. xtool sets `UILaunchScreen = {}`. [src] Planner.swift:193
  - Historically, iPad multitasking support without a launch storyboard was ITMS-90475, and missing orientations was ITMS-90474. Both date from Xcode 7 and predate UILaunchScreen. [snippet]
  - xtool sets all four iPad orientations. [src] Planner.swift:186-192
  - **[inference]** An empty `UILaunchScreen` dict should satisfy the launch-screen requirement on iOS 14+. Whether validation accepts an empty dict is unverified.
- **CFBundleIconName / CFBundleIcons / Assets.car.**
  - Known App Store Connect message: "Missing Info.plist value - A value for the Info.plist key 'CFBundleIconName' is missing in the bundle '…'. Apps built with iOS 11 or later SDK must supply app icons in an asset catalog and must also provide a value for this Info.plist key." [forum] https://developer.apple.com/forums/thread/92638. Commonly coded ITMS-90713 [snippet].
  - Related codes [snippet]: ITMS-90704 (missing 1024×1024 PNG icon in the asset catalog), ITMS-90717 (large icon has alpha), ITMS-90022/90023 (missing required icon sizes), and the newer ITMS-91111 (missing "Any Appearance" 1024 icon).
  - xtool only writes `CFBundleIconFile` (a loose PNG). It produces no Assets.car and no CFBundleIconName. [src] Packer.swift:206-209
  - **[inference, unverified]** Xcode's actool also emits loose `AppIcon60x60@2x.png` / `AppIcon76x76@2x~ipad.png` and a partial plist with `CFBundleIcons.CFBundlePrimaryIcon.{CFBundleIconFiles, CFBundleIconName}` and `CFBundleIcons~ipad`. Confirm with a real actool `--output-partial-info-plist`.
- **ITSAppUsesNonExemptEncryption.** Set `NO` if the app uses no encryption or only exempt encryption. "If you don't have the ITSAppUsesNonExemptEncryption key… App Store Connect walks you through an export compliance questionnaire every time you upload". If `YES`, you usually also set `ITSEncryptionExportComplianceCode`. [doc] bundleresources/information-property-list/itsappusesnonexemptencryption. Xcode does not add it. It is a user decision, but leaving it out blocks TestFlight distribution until someone answers the questionnaire.
- **Purpose strings** (NS*UsageDescription). Missing ones are commonly reported as ITMS-90683 [snippet, from general knowledge]. These come from the user's plist, not from Xcode.

### C. Privacy manifest

- **File name and location.** The file is `PrivacyInfo.xcprivacy`. "If you build an iOS… app, place the privacy manifest at the root of your app's bundle" (`Sample.app/PrivacyInfo.xcprivacy`). For iOS frameworks it goes at the framework root. "If you don't use Xcode to build your product, use the information below to place the privacy manifest in the correct location." [doc] bundleresources/adding-a-privacy-manifest-to-your-app-or-third-party-sdk
- **Keys.** Top-level keys are NSPrivacyTracking (bool), NSPrivacyTrackingDomains ([string]), NSPrivacyCollectedDataTypes ([dict]) and NSPrivacyAccessedAPITypes ([dict] with NSPrivacyAccessedAPIType and NSPrivacyAccessedAPITypeReasons). Required-reason API declarations are needed on iOS, iPadOS, tvOS, visionOS and watchOS. [doc] bundleresources/privacy-manifest-files
- **Validation.** "App Store Connect rejects app submissions that include invalid privacy manifest files", meaning unexpected keys or values. Since 2025-02-12, listed third-party SDKs must carry a valid manifest. [doc] same page as above. Since 2024-05-01, approved reasons are required for listed APIs, "including from third-party SDKs". [doc] upcoming-requirements
- **Error codes** [snippet]: ITMS-91053 (missing API declaration; App Store Connect finds required-reason API symbols in the binary statically), ITMS-91061 (missing privacy manifest for a listed SDK), ITMS-91065 (missing signature for a listed SDK).
- **SwiftPM and Xcode.** SwiftPM packages must declare `PrivacyInfo.xcprivacy` as a resource. "Xcode doesn't recognize privacy manifest files as resources by default." [doc] same page. Xcode itself only aggregates manifests into a *privacy report*. It does not merge them into the app's manifest. [inference from the same doc: each bundle keeps its own copy at its own root]

### D. Code signature and provisioning for distribution

- **xtool signs for development only.** Its Apple-ID signing path forces `get-task-allow = YES` ("required for dev certs"). [src] xtool Sources/XKit/DeveloperServices/App IDs/DeveloperServicesAddAppOperation.swift:208-214. It writes `embedded.mobileprovision` per bundle before signing [src] Sources/XKit/Signer/AutoSigner.swift:78-82. xtool cannot produce an App Store-signed build.
- **beta-reports-active.** It "is a new entitlement added to App Store profiles in September 2014 to allow App Store code signed builds to be tested using iTunes Connect." "App Store provisioning profiles are the only profiles containing the beta-reports-active entitlement." [doc] https://developer.apple.com/library/archive/qa/qa1830/_index.html
- **rules_apple checks entitlements against the profile before signing.** [src] tools/plisttool/plisttool.py:1186-1310:
  - `application-identifier` (TEAMPREFIX.bundleid) must match the bundle ID (wildcards allowed).
  - `com.apple.developer.team-identifier` must be in the profile's `TeamIdentifier`.
  - `application-identifier` must match the profile's value.
  - "If beta-reports-active is in either the profile or the entitlements file it must be in both or the upload will get rejected by Apple" (line 1266).
  - `keychain-access-groups`, `com.apple.security.application-groups` and `associated-domains` must be subsets of the profile.
  - About 20 more keys must match exactly, e.g. `aps-environment` (lines 299-320).
  - The profile must not be expired (line 1202).
- **Related error codes** [snippet]: ITMS-90164 / ITMS-90046 (signature entitlements don't match the profile), ITMS-90161 (invalid provisioning profile, e.g. a development profile on an App Store upload), ITMS-90034/90035 (missing or invalid signature).
- **What an App Store signature needs** [inference from the above]:
  - an "Apple Distribution" (or iOS Distribution) certificate;
  - an App Store provisioning profile copied to `<bundle>/embedded.mobileprovision` in **every** signed bundle (app and each .appex);
  - entitlements taken from the profile's `Entitlements` dict, narrowed to what the app requests, with `get-task-allow = false` and `beta-reports-active = true`;
  - nested code (frameworks, dylibs, appex) signed inside-out before the app seal.
  - rcodesign supports scoped `-e` entitlements and p12 signing (see docs/research/rcodesign.md).

### E. Binary and IPA layout

- **arm64 only, no simulator slices.**
  - Mach-O `LC_BUILD_VERSION = 0x32`, `PLATFORM_IOS = 2`, `PLATFORM_IOSSIMULATOR = 7`. [obs] MacOSX26.5.sdk/usr/include/mach-o/loader.h:341,1307,1326,1331
  - Uploads carrying x86_64/i386 (simulator) slices in any embedded binary fail with ITMS-90087 "Unsupported Architectures". [snippet]
  - Every Mach-O in the payload must be `arm64` with platform 2. [inference]
- **No bitcode.** "Starting with Xcode 14… the App Store no longer accepts bitcode submissions from Xcode 14." IPAs containing bitcode have it stripped. [doc] Xcode 14 release notes. Embedded bitcode is reported as ITMS-90482 "Invalid Executable … contains bitcode" [snippet]. lld/xtool builds don't emit `__LLVM,__bundle`; check anyway.
- **SwiftSupport.**
  - rules_apple packages `SwiftSupport/<platform>/` (e.g. `SwiftSupport/iphoneos/libswift*.dylib`) at the **archive (IPA) root** only when the app bundles Swift runtime dylibs. [src] apple/internal/partials/swift_dylibs.bzl:205-235
  - It skips scanning entirely when MinimumOSVersion ≥ 26.0, "the minimum OS version at which we no longer need to bundle any Swift dylibs… either the pre-ABI-stable runtime or back-deployed runtimes (e.g., Concurrency and Span)". [src] swift_dylibs.bzl:64-80,146-155
  - With minimum iOS 15–25, an app that uses Span (and, below 15, Concurrency) gets back-deploy dylibs in `Frameworks/`. In that case App Store Connect expects `SwiftSupport/iphoneos/`, otherwise ITMS-90426 "Invalid Swift Support - The SwiftSupport folder is missing". [forum/snippet] https://developer.apple.com/forums/thread/783746
  - xtool has **no** SwiftSupport or libswift handling (grep found nothing in Sources/). Whether its lld link embeds back-deploy dylibs is unknown.
- **IPA layout and symbols.** An Xcode App Store export is `Payload/<App>.app`, plus `SwiftSupport/` when needed, plus optional `Symbols/` (from Apple's macOS-only `symbols` tool, used for crash symbolication). **[inference]** Symbols/ is optional. Uploading without it only loses server-side symbolication. xtool zips with `zip -yqru0 app.ipa Payload`. [src] xtool.md, ProcessZIPCompressor.swift:11-24

### F. Upload API (checked, because the goal depends on it)

- **App Store Connect has a REST build-upload flow.**
  - `POST /v1/buildUploads` creates an upload. BuildUploadCreateRequest attributes (all required): `cfBundleShortVersionString`, `cfBundleVersion`, `platform`.
  - `POST /v1/buildUploadFiles` is "Create a Reservation for a Build Upload File". Required attributes: `assetType`, `fileName`, `fileSize`, `uti`. The response includes `uploadOperations: [DeliveryFileUploadOperation]` and `sourceFileChecksums`.
  - `PATCH /v1/buildUploadFiles/{id}` is "Commit a Build Upload File".
  - BuildUploadState values: AWAITING_UPLOAD, PROCESSING, FAILED, COMPLETE. The `BUILD_UPLOAD_STATE_UPDATED` webhook reports changes.
  - "You can also use Xcode or Transporter to upload app binaries."
  - [doc] https://developer.apple.com/documentation/appstoreconnectapi/build-uploads and its child pages (builduploadcreaterequest, builduploadfilecreaterequest, builduploadfile, builduploadstate)
  - So reserve, upload and commit **exists** and needs no macOS. Server-side validation (ITMS codes) still runs during PROCESSING. **[inference]**

### G. Per-key table

The "slim?" column says whether the value's source survives xtool's `--slim` SDK. The slim filter keeps only `Contents/Developer/{Toolchains/…/usr/lib/{swift,swift_static,clang}, Platforms/{iPhoneOS,MacOSX,iPhoneSimulator}.platform/{Info.plist, Developer/{SDKs, Library/{Frameworks,PrivateFrameworks}, usr/lib}}}`. [src] xtool Sources/XToolSupport/SDKBuilder.swift:860-880. The normal flavor keeps `Xcode.app/Contents/{Info.plist, version.plist, Developer}`. [src] SDKBuilder.swift:476,679-697

| Key | Format / example | Source in the user's Xcode.xip | Slim? | xtool sets? | Grade |
|---|---|---|---|---|---|
| DTXcode | `printf %02d%d%d` of the Xcode version: `2600`, `2620`, `2710` | `Xcode.app/Contents/version.plist:CFBundleShortVersionString` (path by analogy, unverified) | **no** | no | src (rules_apple:80) + obs |
| DTXcodeBuild | `27B52`, `17A324`-style | `Xcode.app/Contents/version.plist:ProductBuildVersion` (unverified path) | **no** | no | src + forum |
| DTSDKName | `iphoneos26.2` | `iPhoneOS.sdk/SDKSettings.json:CanonicalName` | yes | no | src (plist.bzl:371) + obs (macOS analogue) |
| DTSDKBuild | `24B8118` | `iPhoneOS.sdk/System/Library/CoreServices/SystemVersion.plist:ProductBuildVersion` | yes | no | src (Product.cpp:73) + forum |
| DTPlatformName | `iphoneos` | constant, or `SDKSettings.json:DefaultProperties.PLATFORM_NAME` | yes | no | src + obs |
| DTPlatformVersion | `26.2` | `SDKSettings.json:Version` | yes | no | src (env_plist:85) |
| DTPlatformBuild | same as DTSDKBuild (rules_apple). Apple's own apps sometimes have `""` | rules_apple copies DTSDKBuild; xcbuild uses `iPhoneOS.platform/version.plist` | yes (via SDK) | no | src + obs |
| DTCompiler | `com.apple.compilers.llvm.clang.1_0` | `iPhoneOS.platform/Info.plist:DefaultProperties.DEFAULT_COMPILER` (also in SDKSettings) | yes | no | src (env_plist:67) + obs |
| BuildMachineOSBuild | host macOS build, e.g. `26A434` | **no truthful source on Linux** (it is `sw_vers` of the build Mac) | n/a | no | src + obs |
| CFBundleSupportedPlatforms | `["iPhoneOS"]` | constant | n/a | yes | src |
| MinimumOSVersion | `"17.0"`, equal to LC_BUILD_VERSION minos | Package.swift `.iOS(...)` | n/a | yes | doc + src |
| UIDeviceFamily | `[1,2]` | project setting | n/a | yes | src |
| UIRequiredDeviceCapabilities | `["arm64"]` (required) | constant | n/a | yes (app only) | doc |
| LSRequiresIPhoneOS | `true` | constant | n/a | yes | src |
| UILaunchScreen / UILaunchStoryboardName | `{}` dict / storyboard name | user | n/a | yes (`{}`) | doc |
| CFBundleIconName + CFBundleIcons + Assets.car | `AppIcon` | actool (macOS-only) | n/a | **no** (CFBundleIconFile only) | forum |
| ITSAppUsesNonExemptEncryption | bool | user decision | n/a | no | doc |
| PrivacyInfo.xcprivacy | plist at bundle root | user / SDKs | n/a | only if listed as a resource | doc |
| embedded.mobileprovision | App Store profile (CMS-signed plist) | Developer portal / ASC API | n/a | dev profile only | doc + src |

## Unknowns

- The exact paths and keys inside a 2026 `Xcode.xip`: `Contents/version.plist` fields, whether `iPhoneOS.platform/version.plist` still exists, the iPhoneOS `AdditionalInfo` contents, and iPhoneOS `SDKSettings.json` field names. Nothing iOS-side could be inspected here.
- Which DT* keys App Store Connect actually validates, and how. There is no Apple statement. The evidence is mixed:
  - An Apple first-party app has `DTPlatformBuild ""`.
  - A Buck2-built Mac app omits DTCompiler and BuildMachineOSBuild (its App Store status is not confirmed).
  - A forum poster blames missing DT keys for a "beta Xcode" rejection.
  - Apple appears to also read the binary's `LC_BUILD_VERSION` sdk.
- Whether App Store Connect checks that DTXcodeBuild and DTSDKBuild are a *consistent pair* from a known release. [inference: likely, given ITMS-90534 talks about "supported" SDK/Xcode versions]
- BuildMachineOSBuild has no honest value on Linux. Options: omit it (Edits.app-style), take the value from the user (the Mac they downloaded the xip on), or use a placeholder. Inventing a macOS build is misrepresentation-adjacent and could fail a consistency check. This is an open design decision.
- Whether an empty `UILaunchScreen` dict passes validation.
- Whether xtool/lld output links `@rpath/libswift*.dylib` back-deploy libraries for MinimumOSVersion < 26. If so, SwiftSupport is needed, and its exact expected contents are unknown: Xcode's `swift-stdlib-tool` copies unmodified toolchain dylibs from `Toolchains/XcodeDefault.xctoolchain/usr/lib/swift*/iphoneos`, which the slim SDK keeps.
- The exact Info.plist keys and loose PNG names that actool's partial plist emits for single-size (Xcode 14+) and Icon Composer (iOS 26) icons.
- The full ITMS code list. Apple publishes no index. Codes marked [snippet] were not checked against a fetched page.
- Whether `Symbols/` affects anything beyond crash symbolication.

## Recommendation

1. **Capture stamps when the SDK is installed, not when publishing.** When macbox runs `xtool sdk install <xip>`, read these files once from the extracted xip and save them as `stamps.json` next to the SDK:
   - `Xcode.app/Contents/version.plist`
   - `Xcode.app/Contents/Info.plist`
   - `Developer/Platforms/iPhoneOS.platform/{Info,version}.plist`
   - `iPhoneOS.sdk/{SDKSettings.json, System/Library/CoreServices/SystemVersion.plist}`

   Do this because `--slim` drops the Xcode version plists (SDKBuilder.swift:860-880). Do not hardcode version tables. Parse the values and fail loudly if a file or key is missing, since that is the signal the layout changed.
2. **Stamp the Info.plist with the rules_apple recipe** (environment_plist.sh:66-88 plus plist.bzl:364-373):
   - DTXcode = `%02d%d%d` of the Xcode short version
   - DTXcodeBuild = Xcode ProductBuildVersion
   - DTSDKName = SDK CanonicalName
   - DTSDKBuild = SDK SystemVersion ProductBuildVersion
   - DTPlatformBuild = DTSDKBuild
   - DTPlatformVersion = SDK Version
   - DTPlatformName = `iphoneos`
   - DTCompiler = DEFAULT_COMPILER
   - CFBundleSupportedPlatforms = `["iPhoneOS"]`

   Make BuildMachineOSBuild opt-in (`--build-machine-os-build <value>`), off by default, and document why.

   Stamp every bundle: the app and each .appex. Add `UIRequiredDeviceCapabilities` with arm64 to extensions too.
3. **Preflight validator, run before signing.** Make it a pure-Rust parse of every Mach-O in the bundle. Fail if any binary:
   - has a non-arm64 slice;
   - has a missing `LC_BUILD_VERSION`, or one whose platform ≠ 2 (`PLATFORM_IOS`);
   - has `minos` ≠ MinimumOSVersion;
   - has an `sdk` field whose major.minor ≠ DTPlatformVersion;
   - contains a `__LLVM` segment (bitcode);
   - links a dylib with `@rpath/libswift*` but no matching file in `Frameworks/`.

   Also fail on:
   - MinimumOSVersion below 13.0, the Apple rule. Warn below 15.0, Xcode's floor.
   - SDK major below 26, the 2026-04-28 rule.
   - A missing CFBundleIconName or Assets.car.
   - A missing ITSAppUsesNonExemptEncryption (warn).
   - A missing or malformed PrivacyInfo.xcprivacy at the bundle root (warn).
   - An invalid privacy manifest: only the four documented top-level keys are allowed.

   Several of these checks are inference (marked above). Keep them as errors, but make each one individually overridable.
4. **SwiftSupport.** If MinimumOSVersion < 26 and `Frameworks/` contains `libswift*.dylib`, copy the **unmodified toolchain originals** from the SDK's `Toolchains/XcodeDefault.xctoolchain/usr/lib/swift*/iphoneos/` into `SwiftSupport/iphoneos/` at the IPA root, mirroring rules_apple swift_dylibs.bzl. Otherwise leave SwiftSupport out. Verify against a real Xcode export before relying on it.
5. **Distribution signing.** Do it in macbox-publish, never through xtool.
   - Inputs: the user's Apple Distribution p12 (password from a file or env var) and an App Store profile (from a file, or fetched through the ASC API).
   - Decode the profile with CMS. Check that it is not expired, that the `TeamIdentifier` matches, and that the `application-identifier` matches the bundle ID.
   - Derive the entitlements from the profile with `get-task-allow=false` and `beta-reports-active=true`. Run the rules_apple subset checks for keychain-access-groups, app groups and associated-domains.
   - Write `embedded.mobileprovision` into each bundle. Sign inside-out with rcodesign using scoped `-e`.
6. **Package and upload.**
   - Zip `Payload/` (plus `SwiftSupport/` when present), with no `Symbols/` in v1.
   - Upload through the documented App Store Connect build-upload API: POST buildUploads, POST buildUploadFiles to reserve, run the uploadOperations PUTs, then PATCH to commit. Poll BuildUploadState.
   - Surface server-side ITMS codes verbatim.
7. **Verification (needs one real Xcode run, done once by a maintainer, not shipped).**
   - On a Mac with the same Xcode as the user's xip, archive and export a trivial SwiftUI app. Diff its `Info.plist`, IPA tree, entitlements (`codesign -d --entitlements`) and `LC_BUILD_VERSION` against macbox output.
   - Use `assetutil --info` on both Assets.car files.
   - Then upload the macbox build to a TestFlight test app and confirm it reaches external-testing "Ready to Submit" without the beta-toolchain error.
