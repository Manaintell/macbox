# macbox feature status

Last updated 2026-12-10. This page sorts every feature by the strongest evidence that exists
for it. It does not promote anything: a feature is "verified for real" only if a real run is
recorded in this repository, with the place given in the Evidence column.

| Label | Meaning |
|---|---|
| **Verified for real** | Ran end to end against the real thing (real Darling, real Apple tool, real daemon over TCP), with the run recorded. |
| **Partly verified** | Some real runs exist, but important parts have only been tested with fakes or never run. The table names the parts. |
| **Built + tested** | Code exists and passes unit tests or tests against a mock or fake. It has never run against the real target. |
| **Mock-only** | Like Built + tested, but the only test target is a mock server or fake runner shaped from source code or docs. |
| **Not started** | No code yet. Only plans or research. |

Whole workspace on 2026-12-10 (macOS arm64, this repository's `target/`):

- `cargo build --workspace --all-targets`: OK.
- `cargo test --workspace`: 647 passed, 0 failed, 9 ignored. The ignored tests need real
  hosts, Chrome or `assetutil`.
- `cargo +1.95 clippy --workspace --all-targets -- -D warnings`: clean.

## Build, sign, publish

| Feature | Status | Evidence / gaps |
|---|---|---|
| xtool iOS builds (`macbox build`, `xtool-ios`) | Built + tested | `xtool sdk build`/`install` on a real `Xcode.xip` has never run (README, Status and limitations). |
| SwiftPM macOS builds (`swiftpm-macos`) | Partly verified | The `hello-mac` source type-checks against the macOS SDK. The Linux cross build has never run (README). |
| cargo macOS builds (`cargo-macos`, osxcross) | Partly verified | `examples/hello-mac-rs` builds for `aarch64-apple-darwin` on a macOS host. osxcross linking on Linux has never run (README). |
| Electron builds (electron-builder) | Built + tested | electron-builder has never run for real (README). |
| rcodesign sign / notarize | Built + tested | No real notarization (docs/ARCHITECTURE.md). |
| Clean-room macOS x86_64 toolchain (`runtime/scripts/mac-cc`, `runtime/sdk`, `mac-bundle`) | **Verified for real** (E2B, Darling) | `runtime/tests/darwin-bins/run_tests.sh` passed 17 of 17 in a fresh `macbox-darling` sandbox (incl. Foundation collections/files/async, AppKit controls, Auto Layout + NSStackView via compat, tables). `verify_symbols.py`: 2,223 OK (144 from the compat library), 0 missing/stub/shadow. Every binary carries the `__TEXT,__macbox_test` test-build marker. Gaps: no C++, no Swift, arm64 untested, protocol methods not checked (runtime/sdk/README.md). |
| App Store publishing (`macbox publish`, `crates/macbox-publish`) | Partly verified | Apple's `assetutil` accepts the generated Assets.car (macOS-only ignored test). The App Store Connect client has been tested only against a mock server. **No real upload to Apple** (docs/PUBLISHING.md). It does **not yet reject test builds** that carry the mac-cc marker. |
| Release on a real Mac (`macbox release`, `release()` in `crates/macbox-hostclient`, host workspace and build routes) | Partly verified | Real local runs, all on a Mac **without Xcode**. By the hostclient work: uploads (a 20 MB tar over TCP arrived byte-identical), incremental sync and rejection of a hostile tar. This session: the CLI `macbox release`, which fails fast with `503 xcodebuild_unavailable`, exit 1. The CLI's success output has no test. **`xcodebuild archive` / `-exportArchive` has never run.** Signing, the export output and artifact names are unverified. A successful release has been seen only with the Rust mock and the Swift fake runner (docs/RELEASE.md). |

## Run and observe: device backends

| Backend / feature | Status | Evidence / gaps |
|---|---|---|
| `vphone` (iOS in QEMU, vphone-linux) | Built + tested | The test suite ran on aarch64 Linux in Docker (commit 7e41cf8). **No vphone VM interaction has been verified** (README). Snapshots via `savevm` are unsupported by design. |
| `sim` / `sim-ssh` (simctl) | Built + tested | Never run against a real Mac with Xcode (README). Tap, swipe, type and the UI tree are unsupported without a helper. |
| accessibility-cli helper for `sim` / `sim-ssh` (`MACBOX_AXCLI`, `crates/macbox-remote/src/axcli.rs`) | Mock-only | MockRunner tests only. The flags were read from Dioxus accessibility-cli at commit `bf169cfc`. The PATH probe ran under the real `/bin/sh`. `type_text` relies on `:focused`, which is the least certain path. When the helper is missing, `macbox --backend sim tap 1 1` exits 3 with the install hint and the pinned commit (checked this session). |
| WebDriverAgent client (`crates/macbox-wda`) | Mock-only | `tests/mock_wda.rs`. WDA itself must be built on macOS once. |
| `electron` (CDP under Xvfb) | Partly verified | The CDP layer was tested against headless Chrome (README; `tests/real_chrome.rs` is ignored by default). Real Electron and Xvfb have not been verified. |
| `darling` (macOS x86_64 apps under Darling, `crates/macbox-darling`) | **Verified for real** (E2B) | docs/DARLING.md, Verification record. Covered: `boot`, `install`, `launch`, `screenshot`, `tap`, `type`, `terminate` and `shutdown` through the CLI; `mcp` listed 17 tools; hostile symlinks refused. Pid reuse is covered by fake-runner tests only. |
| Headless AppKit GUI scripts (`runtime/gui`) | **Verified for real** (E2B) | runtime/gui/NOTES.md. Window found, screenshots, xdotool click and type confirmed by the app's own output; time to window about 3.6-4.2 s. Gaps: the X11 clipboard; Metal/OpenGL. |
| iOS UIKit apps on Darling (`runtime/ios`) | Partly verified (E2B) | runtime/ios/PLAN.md. Darling HEAD UIKit was built in E2B. A UIKit app rendered and received 2 of 2 taps, but only **through macbox's own input extension**. **14 of 19** upstream UIKit tests pass. The iOS-simulator ABI runs only when retagged as Mac Catalyst. No Swift runtime, SwiftUI or real xtool build. |
| `machost` (Simulator on a Mac running macbox-host, `MacHostBackend`) | Mock-only for device actions | Status, boot, launch, terminate, screenshot, tap, UI tree, `press_button` and `install`: tested only against the axum mock. Real runs this session, against a locally built macbox-host on a Mac without Xcode: `macbox --backend machost status` reported "simctl unavailable", `ui-tree` returned not-found (no Simulator.app), `swipe` exited 3, and a wrong token got 401. No real Simulator has been driven. |
| macbox-host daemon (Swift, `hosts/macbox-host`) | Partly verified | 154 Swift tests. Real TCP runs: the 64 MiB upload limit, ranged downloads with matching SHA-256 (fake build), and real `/bin/sh` build-runner behaviour. VM, simctl and xcodebuild paths have never run with Xcode (hosts/macbox-host/README.md). |

## Front-ends and services

| Feature | Status | Evidence / gaps |
|---|---|---|
| `macbox` CLI | Built + tested | 53 unit tests and 20 binary tests. With Darling it was run for real in E2B (see `darling`). `--backend machost` and `release` were run against a real local macbox-host this session (see above). |
| MCP server (`macbox mcp`) | Partly verified | Stdio handshake test. In E2B with the darling backend, it listed 17 tools and answered `status` (docs/DARLING.md). |
| `macboxd` multi-session HTTP API (`crates/macbox-server`) | Built + tested | API tests only. "Nothing has been tested against a real vphone VM, a real Simulator or a real build toolchain" (docs/SERVER.md). |
| Live view / streaming (`macbox view`, `crates/macbox-stream`) | Built + tested | Stream tests with fake backends. WebRTC is not started (docs/ROADMAP.md). |
| Benchmarks (`macbox bench`) | Built + tested | Tests use fake backends (docs/BENCHMARKS.md); `restore` has no verified snapshot mechanism. |
| Sandbox templates (E2B, Daytona, Modal, Cloudflare, Vercel) | Partly verified | The E2B `macbox-darling` template was used for every Darling run above. The others have not been deployed (docs/DEPLOY.md). |

## Research and not started

| Item | Status | Evidence / gaps |
|---|---|---|
| KVM on generic ARM64 servers (vphone-linux kernel patch, `research/kvm-port`) | Partly verified (E2B, TCG only) | The patch applies to linux-aurora and compiles unmodified (4K and 16K pages). The KVM exit tests passed under QEMU TCG with `-cpu neoverse-v1`. **Not run on real silicon** (c7g.metal), and nothing was booted on AWS. Its REPORT.md was **not saved** to `research/kvm-port/`; only configs, logs, patches and tools are on disk. |
| macOS VM backend on KVM hosts (WSM-style) | Not started | docs/ROADMAP.md |
| WebRTC streaming | Not started | docs/ROADMAP.md |
| Swift runtime / SwiftUI on Darling | Not started | Darling ships Git-LFS pointers, not Swift dylibs. OpenSwiftUI is not built (runtime/ios/PLAN.md). |
| xtool iOS-simulator builds running on Darling | Not started | Needs the user's Xcode.xip. Only planned (runtime/ios/PLAN.md). |
| Publish-time rejection of mac-cc test builds | Not started | The marker spec is in runtime/sdk/README.md. macbox-publish does not check it yet. |
| Automated real-device install / Apple ID signing | Not started | xtool's Apple login is interactive (README). |
| `crates/macbox-xctest` | Not assessed | Another workflow added it to the workspace while this page was being written. It builds; it has no tests yet (only `src/lib.rs`). |
