# macbox eval report

- Commit: `9c788ba4736912dfffb17b5da93563867cc51407` (tested from `git archive`; uncommitted changes are not included)
- Template: `macbox-darling-6g`, started 2026-12-10T15:14:36.390Z, wall time 1.6 min
- Setup (upload + rustup + `cargo build -p macbox-cli`): ok, {"upload_source":5564,"rustup":14356,"cargo_build_macbox_cli":58108}
- **Pass rate: 1/1 scored scenarios** (pass / (pass + fail)); known_issue 0, skipped 0. Assertions: 16/16 passed (0 failing as known issues).

| Scenario | Status | Attempts | Assertions | Key values | Time |
|---|---|---|---|---|---|
| publish-dry-run | **pass** | 1 | 16/16 | stopped at ipa preflight: signer-not-apple only; Assets.car yes | 12 s |

## publish-dry-run: pass

`macbox publish --dry-run` on a synthetic .app (real arm64 iOS Mach-O, self-signed p12, synthetic profile): an .ipa with Payload/<App>.app/Assets.car is written and signed by rcodesign and the signed-ipa preflight runs; with the self-signed p12 it must exit 0 or stop only on signer-not-apple.

| Assertion | Result | Expected | Actual |
|---|---|---|---|
| arm64 iOS Mach-O linked on Linux | pass | Mach-O 64-bit arm64 executable | EvalApp: Mach-O 64-bit arm64 executable, flags:<NOUNDEFS\|DYLDLINK\|TWOLEVEL\|PIE> |
| fixtures prepared (bundle, icon, p12, profile) | pass | 0 | .pem -rw-r--r-- 1 user user      227 Dec 10 15:15 libSystem.tbd -rw-r--r-- 1 user user      114 Dec 10 15:15 main.c -rw-r--r-- 1 user user      528 Dec 10 15:16 main.o -rw-r--r-- 1 user user     1128 Dec 10 15:15 profile |
| publish --dry-run ends as expected (exit 0, or stopped at ipa preflight by signer-not-apple only) | pass | exit 0 \| ipa preflight stop with only signer-not-apple | stopped at ipa preflight: signer-not-apple only |
| the .app preflight ran (report line, or its findings logged) | pass | .app preflight findings | 2026-12-10T15:16:06.665397Z  INFO Info.plist has no CFBundleIconName; apps built with the iOS 11+ SDK must supply icons in an asset catalog (ITMS-90713) code=icon-name-missing severity=Error |
| packaging was reached ("packaged App Store ipa") | pass | packaged App Store ipa | null |
| no upload attempted (report says skipped, or stopped before upload) | pass | upload skipped / before upload | null |
| no network / App Store Connect key was needed | pass | no ASC key error | null |
| EvalApp.ipa was written | pass | zip | zip |
| ipa has Payload/EvalApp.app/Assets.car | pass | Payload/EvalApp.app/Assets.car | null |
| ipa has embedded.mobileprovision | pass | embedded.mobileprovision | null |
| ipa has _CodeSignature/CodeResources (rcodesign signed the bundle) | pass | _CodeSignature/CodeResources | null |
| Info.plist got CFBundleIconName | pass | AppIcon (any) | AppIcon |
| Info.plist stamped with DT* keys from the Xcode identity | pass | DTXcode=2610 DTSDKName=iphoneos26.1 | {"dtx":"2610","sdk":"iphoneos26.1"} |
| ITSAppUsesNonExemptEncryption=false set | pass | False | False |
| the executable carries a CMS signature | pass | cms present | - slot: Entitlements (5)         - slot: DER Entitlements (7)         - slot: CMS Signature (65536)           identifier: dev.macbox.evalapp           team_name: EVALTEAM01           - 'Entitlements (5): 541a403251dba84e |
| the signed .ipa preflight ran (0 errors, or only signer-not-apple) | pass | ipa preflight: 0 errors \| signer-not-apple | stopped at ipa preflight: signer-not-apple only |

Timings (ms): {"total":12119,"rcodesign_install":6476,"publish_dry_run":1456}

Sandbox memory used: 410 MB; top RSS: mldr 71 MB, darlingserver 26 MB, envd 25 MB, mldr 24 MB, mldr 13 MB, systemd 12 MB, mldr 12 MB, mldr 10 MB

Notes:
- rcodesign: apple-codesign 0.29.0
- macbox publish --dry-run exit 1
- publish outcome: stopped at ipa preflight: signer-not-apple only
