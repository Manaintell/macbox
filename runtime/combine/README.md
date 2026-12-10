# Combine for SDK-built apps on Darling

Status: measured on 2026-12-10 in E2B, in the same Darling HEAD build and run as `runtime/swift-foundation/`.
Both sandboxes were killed afterwards.

## Answer first

- **Darling HEAD already builds Combine from OpenCombine.** darling-swift's `overlays/Combine/combine.cmake`
  compiles OpenCombine (MIT) as the Swift module `Combine`:
  - flags, from the generated `build.ninja`: `-module-name Combine -enable-library-evolution -parse-as-library
    -target x86_64-apple-macosx26.0`;
  - no `-module-abi-name` is needed, because the module name itself is `Combine`;
  - installed as `/System/Library/Frameworks/Combine.framework/Versions/A/Combine`, the install name apps bind.
  This work did not write or patch a Combine. It measured that one.
- **Symbols.** The corpus apps import 57 distinct `Combine` symbols (73 import entries: app 10 has 57, app 09 has 16).
  **All 57 are exported** under the exact mangled names, by HEAD's framework (1,931 exported names).
  - These include `Published` (including the `_enclosingInstance` subscript), `ObservableObject` and its
    associated-type descriptors, `PassthroughSubject` and `CurrentValueSubject`.
  - They include `Publishers.Map`, `Filter`, `Scan`, `Drop`, `Output`, `Collect`, `Debounce`, `Merge` and
    `Autoconnect`, with their conformance descriptors.
  - They include `Just`, `AnyCancellable.store(in:)` and `sink(receiveValue:)`.
- **Foundation's Combine integration.** App 10 also binds `Timer.publish(every:tolerance:on:in:options:)`,
  `Timer.TimerPublisher : ConnectablePublisher`, `RunLoop : Scheduler` and
  `RunLoop.SchedulerTimeType.Stride.milliseconds`.
  - These bind to Foundation, not Combine.
  - They are present because HEAD's `libswiftFoundation` builds the `release/5.4` `Publishers+Timer` and
    `Schedulers+RunLoop` files, and HEAD's Foundation re-exports `libswiftFoundation` (see
    `runtime/swift-foundation/README.md`).
- **Runtime:**

| # | App | June debs + Fixes 1-3 (research/real-apps/REPORT.md) | Darling HEAD: Combine symbols | Darling HEAD: run |
|---|---|---|---|---|
| 10 | Swift Combine + Timer CLI | FAIL: `Combine.framework` not found | 57/57 (and Foundation 13/13, CoreFoundation 3/3) | **PASS 7/7**: subject-filter-map, currentvalue-scan, published-sink, timer-publish, debounce, foundation-timer, merge-collect |
| 09 | SwiftUI (@Observable, ObservableObject, NavigationStack) | FAIL: `Combine.framework` not found | 16/16 | FAIL in dyld on SwiftUI (`WindowGroup.init(_:content:)`, 19 SwiftUI symbols missing). Combine is no longer what blocks it |

App 10 passed in both clean runs, with and without the CoreData shim. Logs:
`runtime/swift-foundation/data/logs/10-swift-combine-timer.log` and the two `summary-*.tsv` files. App 09 aborts in
dyld before a window appears, so there is no screenshot.

Combine is built only when Darling is configured with a Swift toolchain (`-DSWIFT_TOOLCHAIN=/usr` in
`runtime/swiftui-app/scripts/build-darling-head.sh`). A HEAD build without one, for example a deb build that does
not pass the flag, was not checked and may have no Combine.framework.

## What was built, exactly

Pins (`git rev-parse` in the build tree):

| Component | Repository | Commit |
|---|---|---|
| Darling | darlinghq/darling | `0f49f030b4db8edf0c57275bd3dbe6742f5699bb` |
| Build rules, patches, extra sources | darlinghq/darling-swift (`src/external/swift`) | `376a7f98874e66cd352289e37496c6d874814e19` |
| OpenCombine | darlinghq/OpenCombine (`src/external/OpenCombine`) | `1c6f02c7ed8140c0ba7a783aaddb6e0685a0037b` |

`combine.cmake` copies `Sources/OpenCombine` into the build directory and applies four patches to the copy. Each
patch's header says what it changes:

| Patch | What it does |
|---|---|
| `0001-qualify-nested-types-with-Combine` | `OpenCombine.Publisher`/`Subscriber`/`Subject` qualifiers become `Combine.`. The header says the qualifier is not part of a mangled name |
| `0002-drop-inlinable-for-library-evolution` | removes `@inlinable`, `@usableFromInline` and `@_fixed_layout`, which do not compile with library evolution (48 errors). Cost: no cross-module inlining of `Subscribers.Demand` arithmetic or the `AnyPublisher`/`AnySubscriber` boxes |
| `0003-import-helpers-implementation-only` | the C helper module is imported implementation-only, so clients need no module map |
| `0004-freeze-sdk-frozen-types` | `@frozen` on `Subscribers.Demand`, `Subscribers.Completion`, `AnySubscriber` and `AnyPublisher`, as Apple's interface declares them. Without it, an SDK-built client passes them by value while the framework expects them indirectly (the header records a crash in `Notification.Subscription.request(_:)`) |

Other source files:
- `overlays/Combine/helpers.c` replaces OpenCombine's C++ helpers (identifier counter, locks), so the framework
  needs no libc++.
- `overlays/Combine/Sources/` adds `Publishers.Merge`, `CombineLatest`, `CollectByTime` and `ZipEquatable`. Their
  file headers say "OpenCombine … Created by Kyle … Audited for 2023 Release": these files are newer than the pinned
  OpenCombine commit, and they are compiled unpatched.

### Layout caveat (not verified)

Patch 0004 aligns four types with Apple's `@frozen` declarations. No other Combine type was compared with Apple's
layout. A type that is frozen in Apple's SDK but resilient here, or the reverse, would break SDK-built clients that
pass it by value, and this run would not show that. App 10's seven checks and app 09's 16 imports are the whole
test.

## Recipe

1. Build Darling HEAD in E2B `macbox-swift63`. Combine comes out of `ninja openswiftui` already as
   `build/src/external/swift/Combine.framework/Versions/A/Combine`. Use `runtime/swiftui-app/scripts/build-darling-head.sh`;
   see `runtime/swift-foundation/README.md` for the one parallel-build retry this run needed.
2. Compare the symbols:

   ```sh
   runtime/combine/scripts/check-combine-symbols.sh <build>/src/external/swift/Combine.framework/Versions/A/Combine \
       research/real-apps/data/imports/09-swiftui-observable-nav.tsv research/real-apps/data/imports/10-swift-combine-timer.tsv
   ```

   The 57/57 above came from the same comparison, run inline in the build sandbox:
   `llvm-nm-18 -gUj` against the deduplicated import list.

   `check-combine-symbols.sh` packages that command. The script itself was written afterwards and has not been run.
3. Install HEAD on `macbox-darling-6g` and run the apps with `runtime/swift-foundation/scripts/run-swift-apps.sh`.

## Licences

- **OpenCombine:** MIT, "Copyright (c) 2019 Sergej Jaskiewicz" (`LICENSE` in the OpenCombine checkout,
  `overlays/Combine/LICENSE-OpenCombine` in darling-swift).
- **darling-swift's `combine.cmake`:** headed "Copyright (C) 2026 Lubos Dolezel", with no licence tag.
- **`helpers.c` and the four patches:** no licence header.
- **darling-swift's repository `LICENSE.txt`:** the Swift project's Apache-2.0 text.
- **The main Darling repository:** GPL-3.0.

No source from any of these is copied into this directory. The framework is built in E2B by Darling's own CMake.
`scripts/check-combine-symbols.sh` is macbox's own.

## Files

| Path | What |
|---|---|
| `scripts/check-combine-symbols.sh` | exact-name comparison of a built Combine against apps' import tables |
