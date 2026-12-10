# electron

Nothing was run on Linux. This host is darwin, so every finding comes from reading source code and docs at pinned commits.

**What works on Linux:**
- electron-builder accepts `--mac` on Linux. Only Windows hosts are rejected for macOS builds.
- It produces an unsigned `.app` plus a `zip`. The zip keeps the framework symlinks (`7za -snl`).

**What does not work on Linux:**
- Signing and notarization are always skipped off macOS. With `forceCodeSigning` on, the build fails instead of skipping.
- The `dmg` target needs a macOS 11+ host. The DMG tool it downloads (dmgbuild) runs on macOS and calls Apple's `hdiutil`. A bare `--mac` asks for both zip and dmg, so set `mac.target: zip` explicitly.
- The `universal` (x64+arm64) arch throws an error off darwin. The merge library (`@electron/universal`) checks for macOS and shells out to Apple's `lipo` tool. `@electron/packager` skips universal on non-darwin hosts.
- The ASAR integrity digest (Electron 41+, electron-builder v27) is skipped off macOS, with a warning, in both electron-builder and packager.
- `@electron/packager --platform=darwin` runs on Linux but cannot sign; its README says signing needs a macOS host.

**Signing and notarizing with rcodesign:**
- rcodesign can sign a real Electron `.app` on Linux. It signs nested frameworks and helper apps recursively by default.
- Its test suite includes an Electron-shaped bundle, but it is synthetic and ad-hoc signed.
- Field reports are mixed:
  - #28: a real Electron app notarized with status Accepted after fixes in late 2023.
  - #118: still open. After 0.25, the hardened-runtime flag and entitlements stopped propagating to nested code.
  - Fixes added since: `--for-notarization`, which forces the hardened runtime on every signed entity and requires a Developer ID cert, and `--shallow`.
  - A user on 0.29.0 (August 2025) still signed each helper separately, inside-out, before the outer app.
- Entitlements are **not** inherited by nested code. Only digest and runtime-version settings carry down.
  - Entitlements must be scoped per path with the `scope:file.plist` syntax.
  - A scope that names a nested bundle path becomes that bundle's main scope, so it applies to that helper's main executable.
- `notary-submit` accepts a bundle, zip, dmg or xar. `--staple` implies `--wait`.
- Stapling works on a `.app` or DMG but not a zip. The release order is therefore: sign, notarize and staple the `.app`, then re-zip with symlinks preserved.

**Testing the Linux build headless:**
- Playwright's Electron support is experimental. The docs at main say Electron v32+; the live site showed "v21+" through a paraphrasing fetch.
- `_electron.launch` always prepends `--inspect=0 --remote-debugging-port=0`. A production build that disables the `nodeCliInspect` fuse will time out under Playwright, so test a build with that fuse left on.
- On Linux, Playwright adds `--no-sandbox` unless `chromiumSandbox: true`.
- Electron needs a display, so run under Xvfb (`xvfb-run`).
- Screenshots come from `page.screenshot()`.
- `page.accessibility` was removed in Playwright 1.57. Use `page.ariaSnapshot()` / `locator.ariaSnapshot({mode:'ai'})`, which returns YAML with `[ref=eN]` references, or `ariaSnapshotJSON` (v1.63).

## Facts

- **provenance**: Sources read at pinned commits:
- electron-builder a09debc3246229a412b53d77d67c0bb9ff8bab82 (2026-12-07), master = 27.0.0-alpha.17
- @electron/packager 4a886793c5546d47c1b3df67f968d88c16c26344
- @electron/osx-sign 575d27645fa1dfd0a099fad8b65b01942afdc907
- @electron/universal 920e6c0b71f15143c50046df754ea3ae8323b1d8
- indygreg/apple-platform-rs 0ebbd2ef3b96d5adccc30b1cad4deea38cd735c4 (2026-08-08)
- microsoft/playwright main 1ae6ed1bd1fd83d54a8b39f1b9a37447871f91a2
npm dist-tags for electron-builder: latest=26.18.0, next=27.0.0-alpha.17. Clones are in /private/tmp/claude-501/s/289008262194/scratchpad/src (temporary).  
  _source: git log -1 in each clone; https://registry.npmjs.org/electron-builder_
- **electron-builder: mac on Linux**: The only host rejected for macOS builds is Windows: `if (platform === Platform.MAC && process.platform === Platform.WINDOWS.nodeName) throw ... 'Build for macOS is supported only on macOS'`. Linux hosts go on to pack a darwin .app.  
  _source: electron-builder@a09debc packages/app-builder-lib/src/packager.ts:604-605_
- **electron-builder: signing on Linux**: isSignAllowed() returns false off darwin and logs 'skipped macOS application code signing (supported only on macOS)'. With forceCodeSigning, macSigningUnavailableError() throws: 'macOS code signing needs a macOS host. Build the macOS targets on macOS, or pass ... to build them unsigned'. The signing identity is also null when process.platform !== 'darwin'. electron-builder 26.18.0 has the same isSignAllowed guard.  
  _source: electron-builder@a09debc packages/app-builder-lib/src/codeSign/mac/macCodeSign.ts:31-37,67-72; macPackager.ts:83; raw electron-builder@26.18.0 macCodeSign.ts:29-35_
- **electron-builder: official doc stance**: The multi-platform doc says: 'macOS Code Signing works only on macOS. [Cannot be fixed]'. This describes electron-builder's own codesign-based signer, not signing from Linux in general (rcodesign can do that).  
  _source: electron-builder@a09debc website/docs/features/multi-platform-build.md:8 (live: https://www.electron.build/docs/features/multi-platform-build)_
- **electron-builder: dmg on Linux**: The dmg docs say: 'DMGs are built on macOS. The dmgbuild runtime that electron-builder downloads and bundles needs a macOS 11 or later build host.' The code runs the downloaded `dmgbuild` bundle and `hdiutil`. I found no explicit host guard in DmgTarget, so on Linux it would fail when it tries to run the tool (not observed). In v27 the dmg filesystem defaults to APFS.  
  _source: electron-builder@a09debc website/docs/dmg.md:18,129; packages/dmg-builder/src/dmgUtil.ts:42-58,255-262; hdiuil.ts:55_
- **electron-builder: default mac targets**: The default macOS targets for Electron are ["zip", "dmg"]. A bare `--mac` on Linux therefore includes the dmg target, so set `mac.target: ["zip"]` (or `dir`).  
  _source: electron-builder@a09debc packages/app-builder-lib/src/electron/ElectronFramework.ts:153; macPackager.ts:228-230_
- **electron-builder: zip preserves symlinks**: The mac zip target archives with 7za `-snl` so that framework symlinks such as `Versions/Current` stay links. Comment: 'Modern 7-Zip (24.09) dereferences symlinks by default ... Without -snl, a macOS .framework Versions/Current extracts' broken. The zip is built during the build, before any external signing, so an external signer has to re-zip afterwards.  
  _source: electron-builder@a09debc packages/app-builder-lib/src/targets/archive.ts:107-108,297-302; targets/ArchiveTarget.ts:64-90_
- **electron-builder: ASAR integrity digest**: With Electron 41+ (FIRST_ELECTRON_MAJOR_WITH_ASAR_INTEGRITY_DIGEST = 41), v27 embeds a digest into Electron Framework and re-signs it ad hoc with `codesign --sign - --deep`. Off darwin this step is skipped with the warning 'supported only on macOS, where codesign can sign the modified Electron Framework again'. Migration doc: 'It is skipped on non-macOS hosts (with a warning)'. @electron/packager does the same.  
  _source: electron-builder@a09debc packages/app-builder-lib/src/electron/mac/asarIntegrityDigest.ts:17,103-106; macPackager.ts:460-463; website/docs/migration/v27-runtime-changes.md:441; electron/packager@4a88679 src/mac.ts:642-650_
- **fuses on non-mac**: @electron/fuses with `resetAdHocDarwinSignature` spawns Apple `codesign --sign - --force --deep` on the .app. That tool does not exist on Linux, so this option needs macOS. Re-signing the whole app with rcodesign afterwards replaces the ad-hoc signature anyway.  
  _source: https://raw.githubusercontent.com/electron/fuses/main/src/index.ts:290-299_
- **universal builds**: @electron/universal `makeUniversalApp` throws '@electron/universal is only supported on darwin platforms' and shells out to `lipo`. @electron/packager logs 'Skipping universal arch for <platform> because @electron/universal only works on darwin'. electron-builder's universal pack uses @electron/universal, so `--universal` cannot run on Linux. Per-arch x64 and arm64 builds are the Linux-feasible option.  
  _source: electron/universal@920e6c0 src/index.ts:105-106,234; electron/packager@4a88679 src/targets.ts:74-76; electron-builder@a09debc packages/app-builder-lib/src/macPackager.ts:53,324-410_
- **@electron/packager on Linux**: Packager runs on Linux hosts and targets darwin and mas (x86_64, arm64, universal). Its README footnote says: 'the .app bundle can only be signed when building on a host macOS platform.' Signing goes through @electron/osx-sign, which calls Apple `codesign` and `security`.  
  _source: electron/packager@4a88679 README.md:40-52; src/mac.ts:735-765; electron/osx-sign@575d276 src/sign.ts:143,391-419; src/util-identities.ts:19_
- **entitlements (Electron defaults)**: Default entitlements per entity (electron-builder v27 mac.md and osx-sign):
- App bundle: `com.apple.security.cs.allow-jit` only.
- GPU and Renderer helpers: allow-jit.
- Plugin helper: allow-jit, `allow-unsigned-executable-memory` and `disable-library-validation`.
- Frameworks, .node modules and unpacked binaries: default.darwin.plist, which is allow-jit plus device.{audio-input,bluetooth,camera,print,usb} and personal-information.{location,photos-library}.
osx-sign picks the file by path substring: '(Plugin).app', '(GPU).app', '(Renderer).app'. The hardened runtime is required for notarization.  
  _source: electron-builder@a09debc website/docs/mac.md:110-126,171-184; packages/app-builder-lib/templates/entitlements.mac.plist; electron/osx-sign@575d276 entitlements/default.darwin*.plist, src/sign.ts:153-175_
- **rcodesign: nested signing**: Docs say: 'if you sign a bundle, we'll recursively sign nested bundles/frameworks and Mach-O binaries inside that bundle unless told otherwise.' Versioned frameworks are handled: each `Versions/X` is signed as its own bundle and the symlinks are kept.  
  _source: apple-platform-rs@0ebbd2e apple-codesign/docs/apple_codesign_rcodesign_signing.rst:14-20; src/bundle_signing.rs:554-575_
- **rcodesign: Electron test**: tests/cmd/sign-bundle-electron.trycmd builds a fake Electron.app containing Electron Framework.framework (Helpers/chrome_crashpad_handler, Libraries/libEGL.dylib), an 'Electron Helper (GPU).app' and Mantle.framework, all with symlinks. It signs them ad hoc with a per-path `--code-signature-flags '<path>:runtime'`, and the output shows the nested signing order. This shows the bundle is traversed correctly, not that a real app passes notarization.  
  _source: apple-platform-rs@0ebbd2e apple-codesign/tests/cmd/sign-bundle-electron.trycmd; tests/cli_tests.rs:285_
- **rcodesign: settings not inherited**: `ScopedSetting::inherit_nested_bundle()` and `inherit_nested_macho()` return only [Digest, ExtraDigests, RuntimeVersion]. Main-scope entitlements and code-signature flags therefore do not reach nested bundles or Mach-O files. This was an intentional change in 0.25.  
  _source: apple-platform-rs@0ebbd2e apple-codesign/src/signing_settings.rs:270-276; issue #118 comment by indygreg 2023-11-17_
- **rcodesign: scoping syntax**: `--entitlements-xml-file` and `--code-signature-flags` accept `scope:value`; the value splits on the first ':'. A Path scope equal to a nested bundle's path is remapped to that bundle's Main scope. A bundle's main executable inherits all of the bundle's Main settings. Other Mach-O files in that bundle inherit only digest and runtime-version. Example: `-e "Contents/Frameworks/MyApp Helper (Plugin).app:plugin.plist"` should cover the plugin helper's executable (inferred from code, not run). Scopes are relative to the entity being signed, not to the current directory.  
  _source: apple-platform-rs@0ebbd2e apple-codesign/src/cli/mod.rs:1193-1203,1231-1247; src/signing_settings.rs:1157-1181,1204-1224; docs/apple_codesign_settings_scope.rst; issue #118 comment 2023-11-18_
- **rcodesign: --for-notarization**: `--for-notarization` requires an Apple-issued Developer ID certificate and a timestamp server. It sets the hardened runtime flag on every scope: `code_signature_flags()` inserts RUNTIME whenever for_notarization is set, and the setting is global, so it survives the nested clone. A user in #118 confirmed on 2024-09-24 that it let them run the whole pipeline with rcodesign. It does not add entitlements.  
  _source: apple-platform-rs@0ebbd2e apple-codesign/src/cli/mod.rs:1480-1499; src/signing_settings.rs:699-708,1276,1388-1410; https://github.com/indygreg/apple-platform-rs/issues/118_
- **rcodesign: Electron field reports**: Issue #28 (closed 2023-11-06): after the Mach-O detection fixes, a real Electron app ('Bob.app', 13 nested bundles including app.asar.unpacked) notarized with status 'Accepted'. Issue #118 (open): the hardened-runtime error after 0.25. A user on 0.29.0 (2025-08-14) signed chrome_crashpad_handler, Squirrel ShipIt and each Helper .app separately, inside-out, with `--for-notarization --code-signature-flags runtime -e <plist>`, then signed the outer app. No Electron-specific fix has been released since.  
  _source: https://github.com/indygreg/apple-platform-rs/issues/28 ; https://github.com/indygreg/apple-platform-rs/issues/118_
- **rcodesign: native modules**: Issue #28 reports .node native modules and binaries under Contents/Resources (app.asar.unpacked) that were not deep-signed in 2022. The maintainer added Mach-O detection; the Unreleased changelog also refines Mach-O sniffing (#175). Verify with `rcodesign print-signature-info` that every Mach-O shows a signature with `CodeSignatureFlags(RUNTIME)`.  
  _source: https://github.com/indygreg/apple-platform-rs/issues/28 ; apple-platform-rs@0ebbd2e apple-codesign/CHANGELOG.md (Unreleased)_
- **rcodesign: notarization and stapling**: `notary-submit [--wait] [--staple] [--max-wait-seconds N] <path>` accepts a bundle, xar, zip or dmg. `--staple` implies `--wait`. `staple` works on dmg, bundle and xar, not on zip. A .app is zipped in memory by `bundle_to_zip`, which writes symlinks as real zip symlinks. Auth: `--api-key-file` (App Store Connect API key JSON) or `--api-issuer` + `--api-key`.  
  _source: apple-platform-rs@0ebbd2e apple-codesign/src/notarization.rs:55-110,203; docs/research/rcodesign.md:41-53 (prior research)_
- **rcodesign: DMG**: rcodesign can sign a DMG but cannot create one or sign files inside it: 'we don't (yet) have a cross-platform mechanism for reading and writing HFS+ filesystems'. Sign the contents first, build the DMG with another tool, then sign that DMG.  
  _source: apple-platform-rs@0ebbd2e apple-codesign/docs/apple_codesign_quirks.rst:30-60_
- **rcodesign: exclude example**: The config-file docs show `[default.sign.path."Contents/Frameworks/Electron Framework.framework/**"] exclude = true`. This is a syntax example only, not a notarization recipe: a notarized app needs that framework signed.  
  _source: apple-platform-rs@0ebbd2e apple-codesign/docs/apple_codesign_rcodesign_config_files.rst:120-136_
- **Playwright Electron**: Electron support is experimental. Supported versions on main: 'v32+'; the live playwright.dev page (paraphrased by WebFetch) showed 'v21+'. Known issue: if launch times out, make sure the `nodeCliInspect` fuse (FuseV1Options.EnableNodeCliInspectArguments) is not set to false. `executablePath` launches a packaged app; otherwise `node_modules/.bin/electron` is used. Native dialogs are not intercepted and must be stubbed through electronApp.evaluate.  
  _source: microsoft/playwright@1ae6ed1 docs/src/electron-api/class-electron.md:5,43-50,84-92; https://playwright.dev/docs/api/class-electron_
- **Playwright Electron launch args**: launch() always passes `--inspect=0 --remote-debugging-port=0` before the user args. On Linux it adds `--no-sandbox` unless `chromiumSandbox` is true. This is why the nodeCliInspect fuse must stay enabled in the build under test.  
  _source: microsoft/playwright@1ae6ed1 packages/playwright-core/src/server/electron/electron.ts:181-187_
- **headless Linux**: Electron docs: Electron 'requires a display driver to function', so on headless CI use Xvfb (xvfb-maybe or `xvfb-run`). Playwright CI docs: 'headed execution requires Xvfb to be installed'; the Docker image (e.g. mcr.microsoft.com/playwright:v1.64.1-noble) has Xvfb pre-installed; prefix commands with `xvfb-run`.  
  _source: https://www.electronjs.org/docs/latest/tutorial/testing-on-headless-ci ; https://playwright.dev/docs/ci_
- **accessibility snapshot**: Release notes for Playwright 1.57: 'we removed page.accessibility from our API'. Replacements:
- `locator.ariaSnapshot()` (since v1.49) returns YAML.
- `page.ariaSnapshot()` (since v1.59).
- Options: `mode: 'ai'` (v1.59) adds `[ref=eN]` element references and includes iframes; `depth` (v1.59); `boxes` (v1.60) adds bounding boxes.
- `ariaSnapshotJSON` (v1.63).
Screenshots: `window.screenshot({path})` on the Page returned by `electronApp.firstWindow()`.  
  _source: microsoft/playwright main docs/src/release-notes-js.md:1112 (## Version 1.57); docs/src/api/class-locator.md:153-240; docs/src/api/class-page.md:4439,4473_
- **Electron Wayland default**: Electron 38 changed the `--ozone-platform` default to `auto`; `--ozone-platform=x11` forces X11. The effect under Xvfb (no Wayland session) was not verified.  
  _source: https://electronjs.org/blog/electron-38-0 (via search summary)_
- **electronjs.org code-signing doc**: The Electron code-signing tutorial uses @electron/osx-sign and @electron/notarize and lists Xcode ('requires a computer running macOS') as a prerequisite. It does not cover signing from Linux.  
  _source: https://www.electronjs.org/docs/latest/tutorial/code-signing_

## Unknowns

- Nothing was run on Linux; this host is darwin. The exact failure (message and exit code) when the electron-builder dmg target runs on Linux was not observed; the docs only say a macOS 11+ host is needed.
- Whether rcodesign 0.29.x or the current main can sign and notarize a current Electron app (v38-44) in one recursive `sign --for-notarization` call with per-helper `-e` scopes. Reports conflict: #28 says yes on 2023 main; a 2025 report on 0.29.0 signed the pieces separately; #118 is still open.
- Whether a nested-bundle path scope for `--entitlements-xml-file` actually reaches the helper's main executable in practice. This was inferred from clone_strip_prefix and as_bundle_main_executable_settings, not run. One #118 commenter said frameworks need Mach-O-level scopes.
- Whether electron-builder's `latest*.yml` / blockmap auto-update metadata (built from the unsigned zip) still matches after an external rcodesign sign, staple and re-zip. It almost certainly has to be regenerated; the exact procedure is unverified.
- How electron-builder 26.18.0 (npm latest) differs from the 27.0.0-alpha.17 master read here in config keys (`mac.sign.*` vs flat keys) and in the APFS/dmgbuild behaviour. Only the isSignAllowed guard was checked on 26.18.0.
- Whether @electron/fuses flipFuses with resetAdHocDarwinSignature errors out on Linux or only warns when `codesign` is missing. Only the spawn call was read.
- There is no supported way to make a universal (x64+arm64) Electron app on Linux. Feasibility of llvm-lipo or cctools-port lipo with manual ASAR/Info.plist merging was not researched.
- Building a DMG on Linux (e.g. genisoimage/libdmg-hfsplus or an APFS writer) at production quality was not researched. rcodesign can only sign a DMG made elsewhere.
- Whether the ASAR integrity digest (Electron 41+, enableEmbeddedAsarIntegrityValidation fuse) could be embedded on Linux and then covered by an rcodesign re-sign. electron-builder and packager skip it off macOS; the effect on the fuse at runtime was not tested.
- Playwright's minimum supported Electron version: the main-branch docs say v32+, while the live page (paraphrased) said v21+. Which applies to a given Playwright release is unconfirmed.
- Whether Electron 38+ under Xvfb needs an explicit `--ozone-platform=x11`, and whether `--no-sandbox` (added by Playwright) or `chromiumSandbox: true` works in the user's sandbox. Neither has a primary source or a test.
- Apple's current notarization requirements for Electron helpers (for example whether the plugin helper's disable-library-validation is still accepted) were not re-checked against developer.apple.com.

## Recommendation

**Build on Linux:**
- Build only `dir`/`zip` per arch: `electron-builder --mac zip --x64` and `--arm64`, or `@electron/packager --platform=darwin --arch=x64|arm64`.
- Do not offer `dmg` or `universal` on Linux, and set `mac.target` explicitly, because the default is zip+dmg.
- Expect a warning that the ASAR integrity digest is skipped.

**Sign with rcodesign:**
- Sign the extracted `.app` with `rcodesign sign --for-notarization --p12-file/--pem-source ...`.
- Pass entitlements per scope, because they are not inherited:
  - app: allow-jit
  - `Contents/Frameworks/<Name> Helper (Plugin).app:plugin.plist` (allow-jit, allow-unsigned-executable-memory, disable-library-validation)
  - the GPU and Renderer helpers: allow-jit
- Where recursive signing proves unreliable, fall back to the documented inside-out sequence. Sign each of these, then the outer app:
  - `Electron Framework.framework/Versions/A/Helpers/chrome_crashpad_handler`
  - `Squirrel.framework/.../ShipIt`
  - every Helper `.app`
  - every `.node` and binary under `app.asar.unpacked`
- Check every Mach-O with `rcodesign print-signature-info`; each should show `RUNTIME`.

**Notarize and package:**
- Run `rcodesign notary-submit --api-key-file key.json --staple <App>.app`.
- Then re-zip with symlinks preserved (`7za -snl` or `zip -y`) and regenerate any update metadata.
- This is the same rcodesign wrapper as in docs/research/rcodesign.md, so macbox can reuse it.

**Test the Linux build headless:**
- Build a test variant with the `nodeCliInspect` fuse left enabled.
- Run `xvfb-run -a node test.js`, where the script:
  - calls `_electron.launch({executablePath: '<linux-unpacked>/<app>', args: [...]})`. Playwright adds `--no-sandbox` on Linux by default.
  - calls `const w = await app.firstWindow()`.
  - calls `w.screenshot({path})`.
  - calls `w.locator('body').ariaSnapshot({mode: 'ai'})` (YAML with refs), or `page.ariaSnapshot` / `ariaSnapshotJSON` on Playwright 1.59+/1.63+. Do not use the removed `page.accessibility`.
- Add `--ozone-platform=x11` to args if launch fails under Xvfb.

**Before shipping:**
- Run one real end-to-end sign, notarize and staple of a current Electron app on Linux, and a launch on a Mac, before calling this production-ready.
- Re-research DMG and universal builds only if customers need them. Otherwise route those jobs to a macOS host.
