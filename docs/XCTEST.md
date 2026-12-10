# XCTest configuration without Xcode (`macbox-xctest`)

`crates/macbox-xctest` writes and reads the `.xctestconfiguration` file that
WebDriverAgent (WDA) needs at launch. It is pure Rust with no new dependencies,
so it runs on Linux. Before this crate, this file was the one WDA input that
still needed macOS and Xcode (docs/research/critic.md, "Still unknown").

## What the file is

An XCTest runner such as `WebDriverAgentRunner-Runner.app` reads the environment
variable `XCTestConfigurationFilePath`. The file at that path is a binary
`NSKeyedArchiver` archive of XCTest's private class `XCTestConfiguration`. It
names the `.xctest` bundle to load, the session UUID, whether results go to an
IDE, and similar settings.

- vphone-ios-runner creates it on macOS with Xcode's own class
  (`sarut0bi/vphone-ios-runner@4153cd3:wda/make-xctestconfig.swift:14-26`, run
  by `private-workflows/xctestconfig.yml:13-22` on a `macos-26` runner).
- It loads the file through `XCTestConfigurationFilePath` (`docs/03-webdriveragent.md:53-60`).
- Building the file inside the guest is not possible: loading XCTestCore in
  `script.eval` gets the process killed (`docs/03-webdriveragent.md:59`).

## Sources

All repositories were shallow clones taken on 2026-12-10. Citations below use
`repo@commit:path:lines`.

| Source | Commit | What it gives |
|---|---|---|
| danielpaulus/go-ios | `ce32dae` | Go NSKeyedArchiver encoder and decoder. The `XCTestConfiguration` builder. An **Xcode-written** archive fixture. |
| doronz88/pymobiledevice3 | `fd1676f` | Python (bpylist2) `XCTestConfiguration` defaults and launch environment. |
| alibaba/tidevice | `7bfd4d6` | A self-contained Python keyed-archive codec and `XCTestConfiguration` defaults. |
| appium/appium-ios-remotexpc | `d8a1436` | A TypeScript `XCTestConfiguration` encoder. appium-xcuitest-driver@`33d7bdb` delegates to it (`lib/device/xctest-remotexpc.ts:13-24`). |
| sarut0bi/vphone-ios-runner | `4153cd3` | The only configuration known to work in the vphone guest (no IDE). |

### The Xcode-written reference

`go-ios@ce32dae:ios/nskeyedarchiver/fixtures/xctestconfiguration.bin` was
written by Xcode's `NSKeyedArchiver` for a WDA run. It carries real Xcode-only
details, such as `formatVersion`, `performanceTestConfiguration`,
`traceCollectionEnabled_v2` and integer capability values. go-ios loads it in
`archiver_test.go:77-84`.

The crate commits a copy at
`crates/macbox-xctest/tests/fixtures/xcode-wda-go-ios.xctestconfiguration`. The
only change is one same-length byte substitution: a developer's home directory
name became `example-user`. go-ios is MIT-licensed. This file is the ground
truth for wire types below.

## Archive layout

```
bplist00 dict
  $version  = 100000
  $archiver = "NSKeyedArchiver"
  $top      = { root = UID(1) }
  $objects  = [ "$null", <XCTestConfiguration>, ... ]
```

- **Constants.** `$archiver`, `$version`, `$top`, `$objects`, `$class`,
  `$classname`, `NS.keys`, `NS.objects` and `$null`, with version 100000
  (`go-ios@ce32dae:ios/nskeyedarchiver/archiverconstants.go:3-18`). The
  skeleton with `$top.root` is at `archiver.go:35-61`. tidevice writes the same
  skeleton (`tidevice@7bfd4d6:tidevice/bplist.py:492-506`).
- **`$objects[0]`** is the string `"$null"`. `UID(0)` means nil.
- **Plain values.** Strings and NSNumbers are stored directly in `$objects`.
  Everything else is a dict with `$class` pointing to a class record
  `{ $classname, $classes: [most-derived, ..., "NSObject"] }`
  (`go-ios@ce32dae:ios/nskeyedarchiver/archiverutils.go:67-69`).
- **Inline values.** `encodeBool:` and `encodeInteger:` values sit inline in the
  object dict. `encodeObject:` values are UID references. tidevice keeps bools
  and ints inline except `formatVersion` (`tidevice/bplist.py:232-236`).
- **Collections.**
  - NSArray: `{NS.objects: [UID...]}` (`go-ios archiver.go:94-114`).
  - NSSet: the same shape with class `NSSet` (`archiver.go:138-158`;
    `tidevice/bplist.py:97-112`).
  - NSDictionary: `{NS.keys: [UID...], NS.objects: [UID...]}` (`archiver.go:160-206`).
- **NSURL.** `{NS.base: UID(0), NS.relative: UID -> "file:///..."}`
  (`go-ios objectivec_classes.go:442-458`;
  `pymobiledevice3@fd1676f:pymobiledevice3/dtx/ns_types.py:129-145`;
  `tidevice/bplist.py:287-319`;
  `appium-ios-remotexpc@d8a1436:src/services/ios/testmanagerd/xctestconfiguration.ts:88-104`).
- **NSUUID.** `{NS.uuidbytes: <16 bytes>}` (`go-ios objectivec_classes.go:400-413`;
  `pymobiledevice3 dtx/ns_types.py:110-126`; `tidevice/bplist.py:269-284`).
- **NSNull.** An object with class `["NSNull","NSObject"]`, which is not the
  same as `$null` (`tidevice/bplist.py:62-84`).
- **Object order.** In the Xcode fixture, an object's slot is reserved first,
  its children are appended in encode order, and its class record comes last.
  Class records, strings and equal NSNumbers are shared. For example, all three
  capability values point to the same `1`. The crate follows the same order. A
  test checks that re-encoding the decoded Xcode fixture gives an **identical
  `$objects` table**: same indices, same sharing, and only the key order inside
  dicts differs (CoreFoundation hash order).

## `XCTestConfiguration` fields

Wire column: "inline" is a bool or int in the root dict; "ref" is a UID to an
object (nil allowed). "Xcode" is the value in the Xcode-written fixture.

| Key | Wire | Xcode | go-ios `objectivec_classes.go` | pymobiledevice3 `xctest_types.py` | tidevice `bplist.py` | Crate default (`new`) |
|---|---|---|---|---|---|---|
| `testBundleURL` | ref NSURL | `file:///private/var/containers/Bundle/Application/<UUID>/WebDriverAgentRunner-Runner.app/PlugIns/WebDriverAgentRunner.xctest` | :147 | required, `xcuitest.py:283` | required, :203 | caller |
| `sessionIdentifier` | ref NSUUID | UUID | :142 | required | required | caller |
| `formatVersion` | ref NSNumber | 2 | commented out, :135 | `UID(2)`, :62 | 2 "store in UID", :175 | 2 (NSNumber, as Xcode) |
| `productModuleName` | ref NSString | `WebDriverAgentRunner` | :119 (with target app) | `WebDriverAgentRunner`, :66 | same, :179 | nil |
| `targetApplicationBundleID` | ref | nil | :120 | None, :72 | None | nil |
| `targetApplicationPath` | ref | nil | :121 | placeholder path, :74 | placeholder, :187 | nil |
| `targetApplicationArguments` | ref NSArray | `[]` | n/a | `[]`, :71 | `[]` | `[]` |
| `targetApplicationEnvironment` | ref NSDictionary | `{}` | n/a | None, :73 | None | nil |
| `testApplicationDependencies` | ref NSDictionary | `{runner id: path}` | n/a | `{}`, :75 | `{}` | `{}` |
| `automationFrameworkPath` | ref NSString | `/Developer/Library/PrivateFrameworks/XCTAutomationSupport.framework` | `/System/Developer/...` for iOS >= 17, :125-129 | same switch, `xcuitest.py:285-289` | `/Developer/...` | `/Developer/...` |
| `aggregateStatisticsBeforeCrash` | ref NSMutableDictionary | `{XCSuiteRecordsKey: {}}` | :124 | :55 | :166-168 | same (NSMutableDictionary) |
| `defaultTestExecutionTimeAllowance` | ref NSNumber | 600 | nil, :132 | None | None | nil |
| `maximumTestExecutionTimeAllowance` | ref | nil | :138 | None | None | nil |
| `randomExecutionOrderingSeed` | ref | nil | :139 | None | None | nil |
| `IDECapabilities` | ref XCTCapabilities `{capabilities-dictionary: NSDictionary}` | 3 keys with value int 1 | 10 keys with value bool true, :155-166, encoded at :415-432 | the same 10, :89-100, class :33-48 | absent | the go-ios/pymobiledevice3 10 |
| `testsToRun` / `testsToSkip` | ref NSSet of `Class/method` | nil | :94-104, :222-224 | None, :82-85 | None | nil |
| `testIdentifiersToRun` / `testIdentifiersToSkip` | ref XCTTestIdentifierSet (iOS 17+) | absent | :106-116, :169-175 | :83-85, `xctest_types.py:186-218` | absent | not modeled (kept if decoded) |
| `baselineFileRelativePath`, `baselineFileURL`, `testApplicationUserOverrides`, `testBundleRelativePath` | ref | nil | :130-131, :145-146 | None | None | nil (in `extra`) |
| `performanceTestConfiguration`, `traceCollectionEnabled_v2` | ref | nil | absent | absent | absent | absent (kept if decoded) |
| `initializeForUITesting` | inline bool | true | `!isXCTest`, :137 | true | true | true |
| `reportResultsToIDE` | inline bool | true | true, :141 | true | true | true |
| `reportActivities` | inline bool | true | true, :140 | true | true | true |
| `testsMustRunOnMainThread` | inline bool | true | true, :150 | true | true | true |
| `testsDrivenByIDE`, `testTimeoutsEnabled`, `treatMissingBaselinesAsFailures`, `disablePerformanceMetrics`, `emitOSLogs`, `gatherLocalizableStringsData` | inline bool | false | false, :133-152 | false | false | false |
| `systemAttachmentLifetime` | inline int | 2 | 2 (delete always), :143 | 2 | 2 | 2 |
| `userAttachmentLifetime` | inline int | 1 | 0 (keep always), :153, constants :14-16 | 0, :87 | 1, :198 | 0 |
| `testExecutionOrdering` | inline int | 0 | 0, :148 | 0 | 0 | 0 |
| `preferredScreenCaptureFormat` | inline int | absent | 2, :154 | 2, :88 | absent | 2 |

Except where a file is named, line numbers in the go-ios column are
`go-ios@ce32dae:ios/nskeyedarchiver/objectivec_classes.go`, in the
pymobiledevice3 column `pymobiledevice3@fd1676f:pymobiledevice3/services/dvt/testmanaged/xctest_types.py`,
and in the tidevice column `tidevice@7bfd4d6:tidevice/bplist.py`.

The appium-ios-remotexpc builder matches the tidevice defaults, with
`userAttachmentLifetime: 1` and a placeholder `targetApplicationPath`
(`xctestconfiguration.ts:149-200`).

### Where the encoders disagree

- **`formatVersion`.** Xcode writes a UID to a separate `$objects` entry
  holding the integer 2.
  - pymobiledevice3 (`xctest_types.py:62`) and appium-ios-remotexpc
    (`xctestconfiguration.ts:122-131,164-165`) put a raw `UID(2)` object in
    `$objects` instead.
  - go-ios leaves the key out.
  - The crate **writes it the Xcode way** and **reads all three**.
- **Capability values.** Xcode writes the integer `1`; go-ios and
  pymobiledevice3 write `true`. The crate keeps whatever it reads as a generic
  `Value` and writes `true` by default.
- **Nil versus absent.** Xcode writes every key, using `UID(0)` for nil. go-ios
  leaves out the keys for a missing target app (`:118-122`). Both decode to nil
  in Foundation. The crate writes nil explicitly for every modeled reference
  field.

## How the IDE and standalone flows differ

- **Through testmanagerd's DTX session.** go-ios, pymobiledevice3 and
  appium-ios-remotexpc mostly do not write the file on iOS 17+. They return the
  archive over testmanagerd's DTX session and set
  `XCTestConfigurationFilePath=""` and `XCTestManagerVariant=DDI`
  (`pymobiledevice3 xcuitest.py:373-376`;
  `go-ios@ce32dae:ios/testmanagerd/xcuitestrunner.go:519-526`). go-ios now
  does the same on iOS 14-16 (`xcuitestrunner_12.go:24-30,133-137`).
- **As a file.** tidevice writes the file to
  `<container>/tmp/<name>-<UUID>.xctestconfiguration` and points the variable
  at it (`tidevice@7bfd4d6:tidevice/_device.py:867-875,886-899`). go-ios's older
  path does the same (`xcuitestrunner.go:644-670`).
- **The vphone flow** has no DTX peer, so it needs the file **and**
  `reportResultsToIDE = NO` (`vphone-ios-runner docs/03-webdriveragent.md:55-58`).

## API

```rust
use macbox_xctest::{encode, decode, random_session_id, XcTestConfiguration};

let cfg = XcTestConfiguration::standalone_wda(app_path_in_guest, random_session_id()?);
let bytes: Vec<u8> = encode(&cfg);           // binary NSKeyedArchiver archive
let back = decode(&bytes)?;                  // typed, unknown keys kept in `extra`
```

### Presets

- **`XcTestConfiguration::new(test_bundle_url, uuid)`** uses the defaults
  go-ios and pymobiledevice3 send to testmanagerd: IDE-driven, full
  `IDECapabilities`, and the `/Developer` automation framework path.
- **`XcTestConfiguration::standalone_wda(app_path, uuid)`** mirrors
  `wda/make-xctestconfig.swift:16-23`:
  - `testBundleURL = file://<app>/PlugIns/WebDriverAgentRunner.xctest`
  - `reportResultsToIDE = NO`
  - `initializeForUITesting = YES`
  - `testsMustRunOnMainThread = YES`
  - `reportActivities = NO`
  - `productModuleName = WebDriverAgentRunner`
  - `automationFrameworkPath = <app>/Frameworks/XCTAutomationSupport.framework`

  It sets `targetApplicationEnvironment = {}` as Xcode does. Other fields keep
  the `new` defaults. `.with_automation_framework_path(..)` overrides the
  framework path.

### Generic model

`macbox_xctest::archive` exposes `Value` and `Field`:

- `Value` covers nil, NSNull, NSNumber (bool, int, real), NSString, NSData,
  NSArray, NSSet, NSDictionary, NSURL, NSUUID, a raw UID, and any class with a
  `$classes` chain.
- `Field` is either inline or a reference.

It also provides `archive` and `unarchive` functions.

### Lower layer

`macbox_xctest::bplist` is a `bplist00` writer and reader. The reader
bounds-checks every offset and caps nesting depth (256) and node count (1M). It
also rejects reference cycles, and a fuzz-style mutation test checks that it
never panics. The keyed-archive decoder applies the same depth and node caps
while following UID references, so `decode` is safe on untrusted input.

The `plist` crate 1.10.5 is already in `Cargo.lock` and can write binary UIDs
(`Value::Uid`). It was not used, so this crate adds no dependencies and keeps
full control of object order and value sharing.

### Example tool

The example below is a small CLI. It writes a file you can upload, or dumps an
existing file.

```
cargo run -p macbox-xctest --example xctestconfig -- standalone <app-path-in-guest> out.xctestconfiguration [uuid]
cargo run -p macbox-xctest --example xctestconfig -- dump some.xctestconfiguration
```

## How macbox-vphone will use it

This follows the readiness sequence of `vphone-ios-runner@4153cd3:ci/wda-up.sh`,
summarized in docs/research/vphone-ios-runner.md:

1. Install the fixed-up WDA. `apps.install` returns `bundle_path`.
   `apps.info {bundle_id: com.facebook.WebDriverAgentRunner.xctrunner}` returns
   `data_path` (`wda-up.sh:67-68`).
2. Call `XcTestConfiguration::standalone_wda(bundle_path, random_session_id())`
   and `encode`. The configuration embeds the install path, so rebuild it after
   every reinstall (`docs/03-webdriveragent.md:60`). That is now cheap and needs
   no macOS step.
3. Upload it with vphoned `PUT /v1/files/content?path=<data_path>/tmp/wda.xctestconfiguration`
   (`wda-up.sh:69-73`).
4. Launch through `script.eval` and FrontBoard (`wda-up.sh:75-105`). Use
   `__DebugOptions.__Environment`: `XCTestManagerVariant=DDI`,
   `XCTestConfigurationFilePath=<that path>`, `USE_PORT=8100` and
   `NSUnbufferedIO=1`.
   - Optional: pass `XCTestSessionIdentifier=<cfg.session_identifier_string()>`
     as the go-ios and pymobiledevice3 environments do
     (`pymobiledevice3 xcuitest.py:366`). vphone-ios-runner does not set it.
5. Poll WDA `/status` on the forwarded port as before.

This replaces the `WDA_CONFIG=<dirname REF>/wda.xctestconfiguration` input
that vphone-ios-runner mounts from a macOS-built artifact.

## Verification done

### Tests

`cargo test -p macbox-xctest` runs 27 tests (16 unit, 7 golden, 4 Xcode-fixture) and 1 doctest. The `external`
suite adds 4 more, which are ignored by default.

- **Unit tests.** bplist round trips of every type, wide refs, truncation,
  corruption, cycle rejection and 5000 random mutations. Archive layout, value
  sharing, a round trip of every Foundation type, and rejection of bad
  archives. Presets, UUID and URL helpers, and config round trips.
- **`tests/xcode_fixture.rs`.** Decodes the Xcode-written archive into the
  expected values. Re-encodes it and checks that the per-key wire kinds match
  Xcode and that the whole `$objects` table is identical modulo dict key order.
- **`tests/golden.rs`.** Byte-level goldens for both presets
  (`tests/fixtures/standalone-wda.xctestconfiguration` and
  `ide-default.xctestconfiguration`), determinism, and the wire layout of the
  standalone preset. Also covers the NSSet `testsToRun`, the third-party
  `formatVersion` UID quirk, and unicode or escaped paths. To regenerate, set
  `MACBOX_XCTEST_BLESS=1`.
- **`tests/external.rs`** (`#[ignore]`; skips when a tool is missing):
  - `plutil -lint` and `-convert xml1`.
  - Foundation `NSKeyedUnarchiver` through `tests/swift/decode_xctestconfig.swift`.
    It maps `XCTestConfiguration` and `XCTCapabilities` to stand-in classes
    that call `decodeBool`, `decodeInteger` and `decodeObject` per key.
  - Python `plistlib`.
  - `npx rea-agents inspect-keyed-archive` and `inspect-plist`.

  All 4 passed on the committed fixtures (run outside the sandbox for npm and
  the clang module cache).

### Manual cross-decodes on 2026-12-10

These are not committed as tests because they need third-party checkouts.

- **go-ios.** `nskeyedarchiver.Unarchive` (go-ios@ce32dae, built in a scratch
  directory) decoded both presets and the Xcode fixture. All three came back as
  the same `PartiallyExtractedXcTestConfig`, with matching values.
- **tidevice.** `bplist.objc_decode` (tidevice@7bfd4d6) gave
  `XCTestConfiguration` objects with `NSURL(None, file:///...)`, a `UUID`,
  `formatVersion = 2` and the expected booleans for all three.
- **pymobiledevice3.** `XCTestConfiguration` and `NSUUID`/`NSURL` from
  pymobiledevice3@fd1676f, run on bpylist2 4.1.1, unarchived all three without
  error. Its `decode_archive` returns the raw field dict, the same for Xcode's
  file and ours.
- **Reverse check.** An archive written by pymobiledevice3 (raw-UID
  `formatVersion`, NSSet `testsToRun`) decoded with this crate to the expected
  typed configuration.
- **rea-agents 6.7.0.**
  - `inspect-keyed-archive` reports `binary-plist`, `roots.root = UID 1`, and
    no truncation. It finds the classes XCTestConfiguration, NSURL, NSUUID,
    NSArray, NSDictionary, NSMutableDictionary and XCTCapabilities, with 34, 32
    and 30 objects for standalone, IDE default and Xcode.
  - Archived objects show `status: unknown-class` in our files and in Xcode's
    alike. That is rea's baseline: it never instantiates classes.
  - `inspect-plist` (native-macos provider) parses the files as `binary`.

## What is still unverified

- **No guest or device run.** Neither preset has been used to launch WDA in a
  vphone guest or on a device. The real test is whether WDA, started with
  `XCTestConfigurationFilePath` pointing at the standalone file, serves `:8100`.
- **Xcode 26 defaults.** The Xcode-written reference is from an older Xcode
  (iOS < 17 `/Developer` paths, 3 capabilities). vphone-ios-runner builds its
  file with Xcode 26's class, whose `-init` defaults and extra keys are unknown.
  XCTest could require a newer `formatVersion` or a field this crate does not
  write. If it does, add it through `extra` or a typed field.
- **`automationFrameworkPath` in the vphone guest.** The value comes from
  vphone-ios-runner's script: inside the app, because `prepare-wda.py` copies
  the DDI frameworks in. It has not been checked against a patched-DDI guest.
- **`IDECapabilities` when `reportResultsToIDE = NO`.** Whether a standalone
  run needs or ignores this is unknown. The preset keeps the go-ios and
  pymobiledevice3 set.
- **No test filters.** `testIdentifiersToRun` (XCTTestIdentifierSet, iOS 17+)
  is not modeled. WDA does not need filters, but other XCUITest runners might.
- **NSURL encoding.** `file_url` percent-encodes like
  `-[NSURL fileURLWithPath:]` for typical paths. Trailing-slash behaviour for
  directories (NSURL adds `/` when the path exists on disk at encode time) is
  not reproduced. The Xcode fixture has no trailing slash.
