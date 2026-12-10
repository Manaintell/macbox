# Fix: Swift runtime for Darling (`/usr/lib/swift`)

Darling's release debs (v0.1.20260608, package `0.1.20260609~noble`) ship all 44
`/usr/lib/swift/libswift*.dylib` as Git-LFS pointer files of about 130 bytes. Every Swift binary
fails at load:

```
dyld: Library not loaded: /usr/lib/swift/libswiftCore.dylib
  Reason: no suitable image found.  Did find:
	/usr/lib/swift/libswiftCore.dylib: file too short
```

This fix puts a working Swift runtime into the Darling prefix. It has two parts.

| Part | Where it comes from | Files |
|---|---|---|
| Swift runtime: `libswiftCore`, `_Concurrency`, `_StringProcessing`, `_RegexParser`, `RegexBuilder`, `Observation`, `Synchronization`, `SwiftOnoneSupport`, `Distributed`, `_Differentiation`, `_Builtin_float`, `_Volatile`, `Runtime` | Unmodified x86_64 slices of `usr/lib/swift/macosx` from the swift.org toolchain package `swift-6.3.3-RELEASE-osx.pkg` (download.swift.org, SHA-256 `ee82e57774d6650f94aa06302435d6f44a055b9411698db8ecb85d9a3bcc91d0`). This is the source Darling's own darling-swift uses. License: Apache-2.0 with the Runtime Library Exception. It is downloaded inside the Linux sandbox, never copied from a Mac. | `fetch-swift-runtime.sh` |
| Darwin SDK overlays that the toolchain does not contain: `Darwin`, `ObjectiveC`, `Dispatch`, plus empty stubs for the other 40 names | macbox's own clean-room sources in `overlays/`, written from the public Swift API and compiled on a Mac with the Command Line Tools. No Apple overlay source, `.swiftinterface` or binary is used. | `build-overlays.sh`, `overlays/*.swift`, `overlays/force_load.c`, `overlays/shims/` |

`install-swift-runtime.sh` copies both into the prefix's overlay upper layer (`~/.darling/usr/lib/swift`),
which shadows the pointer files. Nothing under `/usr/libexec/darling` changes, and
`install-swift-runtime.sh uninstall` removes the files again. Installing runs `darling shutdown`,
because files can only be added while the overlay is unmounted.

## Use

```sh
# on a Mac (Command Line Tools only)
research/real-apps/fixes/swift-runtime/build-overlays.sh  /path/to/overlays
# in the Linux sandbox (needs curl, bsdtar from libarchive-tools, llvm-lipo-18, sha256sum)
fetch-swift-runtime.sh /path/to/overlays ~/swift-runtime-darling-6.3.3.tgz   # about 26 s in E2B, 4.6 MB result
install-swift-runtime.sh ~/swift-runtime-darling-6.3.3.tgz                    # about 2 s
```

The tarball contains `usr/lib/swift/README.macbox` (provenance and licenses) and `SHA256SUMS`.
It is not committed. It contains swift.org binaries, so rebuild it with the scripts.

## What it fixes and what it does not

Measured in E2B (`macbox-darling-6g`, 2026-12-10):

- `05-swift-hello` (stdlib only) goes from `Library not loaded: libswiftCore.dylib` to **PASS (12/12 checks)**.
  The checks cover generics, existentials, enums with payloads, errors, Unicode-correct `String`, `Dictionary`, `Set`, closures and ARC.
- Every other Swift app gets past `libswiftCore`, then stops at the next gap:
  - The Swift Foundation overlay. Apps built with the current SDK bind `$s10Foundation…`
    (`Data`, `URL`, `Date`, `JSONEncoder`, `String`↔`NSString` bridging, …) from
    `Foundation.framework` itself, and Darling's Foundation exports none of them.
  - Combine, SwiftUI and the Swift `CoreData` extensions are also missing.
  See `../../REPORT.md`.
- The `Dispatch` stub implements only `DispatchTime`, `DispatchTimeInterval`, `DispatchQoS`,
  `DispatchWorkItemFlags`, `DispatchQueue.main/global/async/asyncAfter/sync(execute:)`,
  `DispatchGroup.wait/notify` and `DispatchSemaphore.wait/signal`. QoS is not applied.
  `DispatchQueue(label:)`, `DispatchWorkItem`, `DispatchSource` and `DispatchData` are not provided.
- The stubs are built with `-enable-library-evolution`, so apps reach their types through
  metadata accessors. Their layout only needs to be self-consistent. `ObjCBool`, `Selector` and
  `NSZone` are `@frozen`, and their layouts follow the C types (`signed char`, `SEL`, pointer).

## Why not build the runtime from source

The task allowed either source. Building `libswiftCore` for `x86_64-apple-macosx` from swift.org
sources needs the Darwin C headers: `<mach-o/dyld.h>`, `<os/lock.h>`, `<malloc/malloc.h>`,
`<objc/runtime.h>` and others. The overlay build also needs the macOS SDK module maps. The rules
here forbid uploading Apple SDK files and cloning third-party projects, such as Darling's own
header tree, so a from-source build was blocked before it started. It was not attempted. The
swift.org binary package is the route darling-swift documents, and it took under 30 s.
