# macbox

**Build iOS, macOS and Electron apps in a Linux sandbox, then run, see and drive them. Usable by
people and by AI agents over MCP, or by many clients at once through the `macboxd` HTTP API.**

macbox is a Rust CLI and MCP server. It wraps the open-source tools that make Apple development
possible on Linux:

- **xtool** builds SwiftPM iOS apps into `.app` and `.ipa` bundles.
- **osxcross** and Swift's darwin SDK build macOS apps.
- **rcodesign** signs and notarizes.
- **electron-builder** packages Electron apps (an unpacked Linux build, or an unsigned macOS
  `.app` that rcodesign then signs).

It also gives one device interface (`DeviceBackend`) over the places those apps can run:

- an emulated iPhone under QEMU (**vphone-linux**),
- the iOS Simulator on a Mac, local or over SSH (**simctl**),
- a Linux Electron build in the sandbox, under Xvfb, driven over the Chrome DevTools Protocol
  (**electron**),
- x86_64 macOS apps under **Darling** in the Linux sandbox, on Xvfb, driven with xdotool
  (**darling**),
- the iOS Simulator on a Mac that runs the `macbox-host` daemon, over HTTP (**machost**). The
  same daemon runs `xcodebuild archive` / `-exportArchive` for `macbox release`.

> **Status: early and partly unverified.** The crates, the `macbox` CLI, the MCP server and the
> `macboxd` daemon exist and carry unit and mock tests. Darling has been verified for real in E2B
> sandboxes: the `darling` backend, the headless AppKit GUI scripts and the clean-room `mac-cc`
> toolchain. Nothing has been tested end to end against a real Xcode SDK, a real vphone VM, a
> real Simulator, real Electron or `xcodebuild` yet. The per-feature matrix is in
> [docs/STATUS.md](docs/STATUS.md); see also [Status and limitations](#status-and-limitations).

## Architecture

```
            Agent (Claude Code, ...)            Human
                     |  MCP (stdio)               |  CLI
                     v                            v
   +---------------------------- macbox -----------------------------+
   |  macbox-mcp  /  macbox-cli                                        |
   |        |                         |                                |
   |  BUILD (macbox-build)        RUN + OBSERVE (DeviceBackend)        |
   |   xtool dev build  -> .ipa    vphone  (macbox-vphone + macbox-wda) |
   |   swift build      -> .app    simctl  (macbox-remote, local / ssh) |
   |   cargo + osxcross -> .app                                         |
   |   rcodesign sign / notarize                                        |
   +--------------------------------------------------------------------+
          |                                   |
          v                                   v
   Linux sandbox (docker/Dockerfile)     iOS guest in QEMU (vphone-linux)
   Swift 6.4, xtool, rcodesign,            vphoned  (vsock 1339): install, launch,
   Rust, LLVM, osxcross (private)                    screenshot, tap, swipe, logs
                                           QMP (unix socket): screendump, input,
                                                    snapshots
                                           WebDriverAgent (tcp 8100): UI tree, typing
                                         or a Mac with the iOS Simulator (simctl over ssh)

   sandbox ──> build ──> sign ──> install ──> launch ──> observe (screenshot / ui-tree / logs)
                                                    └──> act (tap / swipe / type / button)
```

More detail: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Backends

| Backend | Platform | Where it runs | Install / launch | Screenshot | Tap / swipe / button | Type text / UI tree | Logs | Snapshots |
|---|---|---|---|---|---|---|---|---|
| `vphone` | iOS 26 (emulated iPhone) | Linux host or privileged container with QEMU (vphone-linux) | vphoned RPC; `.ipa` only (`apps.install` signs in the guest, so no Apple ID is needed) | vphoned (JPEG), QMP `screendump` fallback | vphoned `input.*` (points) | only through WebDriverAgent (`wda_port`), which must be built on macOS once | vphoned `logs.syslog` (60 s or less per call) | Disk.qcow2 overlay; `savevm` is unverified (see below) |
| `simctl` (local) | iOS Simulator | macOS with Xcode | `xcrun simctl install` / `launch` | `simctl io screenshot` | unsupported (simctl has no input commands): use WDA, or the optional Dioxus accessibility-cli helper (`MACBOX_AXCLI`; tested only with mocks) | same (helper: `--type` replaces the focused field's value) | `log show` | n/a |
| `simctl` (ssh) | iOS Simulator | a shared remote Mac over SSH | same, via `ssh` and uploaded artifacts | same | same | same | same | n/a |
| `darling` | x86_64 macOS (Darling, macOS 11.7.4) | the Linux sandbox: Darling plus a private Xvfb | copies the `.app` into the prefix; `darling shell` launch | ImageMagick `import -window root` (PNG) | xdotool, in X screen pixels; `button` takes key names (no hardware buttons) | xdotool typing; UI tree unsupported | app stdout/stderr | n/a |
| `machost` | iOS Simulator | a Mac running `hosts/macbox-host` (`--host-url`, token in `MACBOX_HOST_TOKEN`, device `--host-udid`) | host simctl routes; a local `.app` is uploaded first | host simctl screenshot route | taps via the host's CGEvent routes; home/lock sent as Simulator keyboard shortcuts (unverified); swipe and volume unsupported | typing via the host's keyboard route (needs Simulator's hardware keyboard connected); UI tree via the host's Accessibility routes | unsupported | n/a |
| `electron` | Linux build of an Electron app | the sandbox itself: `$DISPLAY` or a private Xvfb | `install` records `linux-unpacked/`; `launch` starts it with `--remote-debugging-port=0` (bundle id ignored) | CDP `Page.captureScreenshot` (PNG) | CDP mouse events in CSS pixels; `button` unsupported | CDP `Input.insertText` / accessibility tree | console + main-process output | n/a |

The `electron` backend keeps the app inside the macbox process, so use it from a long-running
front-end (`macbox mcp`, `macbox view --install`, `macbox bench --artifact`, `macboxd` sessions);
one-shot device commands other than `status` exit 3 with a hint.

Build paths (`macbox build` detects the kind automatically):

| Kind | Detected by | Tooling | Output |
|---|---|---|---|
| `xtool-ios` | `xtool.yml` (or a SwiftPM package with only a library product) | `xtool dev build [--ipa]` + xtool darwin SDK | `xtool/<Product>.app` / `.ipa` |
| `swiftpm-macos` | `Package.swift` with an executable product | `swift build --swift-sdk arm64-apple-macosx` + xtool darwin SDK | `<Name>.app` |
| `cargo-macos` | `Cargo.toml` | `cargo build --target aarch64-apple-darwin` + osxcross | `<name>.app` |
| `electron` (checked first) | `package.json` with `electron` in (dev)dependencies | `electron-builder --linux dir` (default) or `--mac zip --arm64/--x64` (`--platform macos` / `--triple`), from the project's `node_modules` | `dist/linux*-unpacked/` or an unsigned `dist/mac*/<Product>.app` + zip |

Electron notes: dmg and universal (x64+arm64) builds need a macOS host and are refused on Linux.
`macbox sign` on an Electron `.app` adds per-helper scoped entitlements (rcodesign does not
inherit entitlements into nested bundles); whether such a bundle passes notarization is
unverified. The zip electron-builder made predates signing, so re-zip (keeping symlinks) after
signing.

## Quickstart

1. **Build the sandbox image.** It holds no Apple software. Details are in
   [docker/README.md](docker/README.md).

   ```sh
   docker buildx build -f docker/Dockerfile -t macbox-sandbox .
   ```

2. **Make the SDK from your own Xcode download.** macbox never downloads Xcode:

   ```sh
   docker run --rm -it -v ~/apple:/opt/apple -v macbox-sdks:/home/macbox/.swiftpm/swift-sdks macbox-sandbox
   macbox-extract-sdk --xtool-build /opt/apple --install-built /opt/apple/Xcode_27.1.xip
   ```

3. **Build an example** (intended CLI syntax):

   ```sh
   cp -r /usr/local/share/macbox/examples/hello-ios . && cd hello-ios
   macbox doctor
   macbox build --ipa .             # -> xtool/HelloIOS.ipa
   ```

4. **Run it.** On a host with a vphone VM (`scripts/vphone-setup.sh steps`), or with a Mac
   configured under `[remote]`:

   ```sh
   macbox boot
   macbox install xtool/HelloIOS.ipa
   macbox launch com.example.HelloIOS
   macbox screenshot -o shot.jpg
   macbox ui-tree                   # needs WebDriverAgent on vphone
   macbox tap 215 480
   ```

Configuration lives in `macbox.toml`. macbox looks for it in this order:

1. `$MACBOX_CONFIG`
2. `./macbox.toml`
3. `~/.config/macbox/macbox.toml`

Every section is optional:

```toml
[sdk]
osxcross_root = "/opt/osxcross"

[sign]
p12_file = "/opt/apple/secrets/dev.p12"
p12_password_env = "MACBOX_P12_PASSWORD"

[vphone]
vphone_dir = "/opt/vphone-linux"
vm_dir = "/var/lib/macbox/vphone/vm"
vsock = "vhost"          # "uds" needs QEMU from the vsock-uds branch
snapshot = ""            # unused: -loadvm is never passed (see Status and limitations)

[remote]
host = "me@build-mac.local"
simulator = "iPhone 17"
```

## CLI commands

`macbox <command> --help` is authoritative. Global flags: `--config`, `--backend
vphone|sim|sim-ssh|electron|darling|machost` (or `MACBOX_BACKEND`), `--json`, `-v`, and for
`machost` / `release`: `--host-url` (or `MACBOX_HOST_URL`), `--host-udid` (default `booted`),
`--host-window-title`. The macbox-host token is read only from `MACBOX_HOST_TOKEN`.

| Command | What it does |
|---|---|
| `macbox build [DIR]` | Detect the project kind and build `.app`/`.ipa` (`--release`, `--ipa`, `--kind`, `--triple`) |
| `macbox sign <ARTIFACT>` | rcodesign: ad hoc by default, or with the `[sign]` `.p12` and entitlements |
| `macbox notarize <ARTIFACT>` | rcodesign `notary-submit --wait --staple` with the App Store Connect API key |
| `macbox doctor` | Report which tools (xtool, swift, rcodesign, osxcross, qemu, ssh) and SDKs are present, plus a host *capabilities* section: KVM status, memory, the accelerator `accel` resolves to and a vphone resource recommendation (informational; never changes the exit code) |
| `macbox boot` | Start the device: vphone VM (cold boot; `-loadvm` is not used) or simulator. Idempotent |
| `macbox install <ARTIFACT>` | Install an `.app`/`.ipa` on the device |
| `macbox launch <BUNDLE_ID>` | Launch an installed app |
| `macbox terminate <BUNDLE_ID>` | Terminate a running app |
| `macbox screenshot [-o FILE]` | Capture the screen (PNG or JPEG) |
| `macbox tap <X> <Y>` | Tap at device points |
| `macbox swipe <X1> <Y1> <X2> <Y2> [--duration S]` | Swipe or drag |
| `macbox type <TEXT>` | Type into the focused element (WDA) |
| `macbox button <home\|power\|volume-up\|volume-down>` | Press a hardware button |
| `macbox ui-tree` | Print the accessibility hierarchy as JSON (WDA) |
| `macbox logs [--process P] [--seconds S]` | Collect device / app log lines |
| `macbox snapshot save <NAME>` | Save a VM snapshot (vphone, QMP `savevm`; unverified) |
| `macbox mcp` | Serve all of the above as MCP tools over stdio |
| `macbox bench [--runs N] [--warmup W] [--scenario S]... [--artifact P] [--bundle-id ID] [--tap X,Y] [--project DIR] [--out r.json] [--markdown r.md]` | Hyperfine-style benchmark of the selected backend ([docs/BENCHMARKS.md](docs/BENCHMARKS.md)); exit 1 if a scenario failed |
| `macbox bench --compare a.json b.json ...` | Side-by-side Markdown comparison of saved reports |
| `macbox view [--listen 127.0.0.1:7701] [--install P] [--launch ID]` | Live viewer (HTML, MJPEG, WebSocket with input) for the selected backend; prints the URL. No auth: non-loopback needs `--allow-remote`; requests from other web origins (and, on loopback without `--allow-remote`, with a non-loopback `Host`) get 403; a proxy in front must forward `Host` |
| `macbox serve [--server-config macboxd.toml] [--listen ADDR] [--data-dir DIR] [--insecure-dev]` | Run the `macboxd` multi-session HTTP API in-process ([docs/SERVER.md](docs/SERVER.md)) |
| `macbox publish <APP> --profile P --p12 K --p12-password-env VAR` | Package, preflight and upload an iOS app to App Store Connect / TestFlight ([docs/PUBLISHING.md](docs/PUBLISHING.md); no real upload has been done yet) |
| `macbox release [DIR] --scheme S [--export-method M] [--team-id T] [--workspace-id ID]` | Upload an Xcode project to a `macbox-host` Mac, run `xcodebuild archive` + `-exportArchive` there, stream the log to stderr and download the artifact ([docs/RELEASE.md](docs/RELEASE.md)). Needs `--host-url` and `MACBOX_HOST_TOKEN`. Never run against a real Xcode yet |

## Use from Claude Code (MCP)

```sh
claude mcp add macbox -- macbox mcp
```

Or in a project `.mcp.json`:

```json
{
  "mcpServers": {
    "macbox": { "command": "macbox", "args": ["mcp"], "env": { "MACBOX_CONFIG": "/workspace/macbox.toml" } }
  }
}
```

The agent can then build the example, install it, take a screenshot, find `incrementButton` in the
UI tree, tap it and check that `counterLabel` reads `Count: 1`.

## Repository layout

| Path | Contents |
|---|---|
| `crates/macbox-core` | Shared types, `DeviceBackend` trait, config, errors, process helpers |
| `crates/macbox-build` | xtool / SwiftPM / cargo+osxcross builds, rcodesign sign and notarize, doctor |
| `crates/macbox-vphone` | vphone-linux backend: launcher, vphoned client (vsock / uds), QMP |
| `crates/macbox-wda` | WebDriverAgent HTTP client (UI tree, typing, gestures) |
| `crates/macbox-remote` | simctl backend, locally or over SSH |
| `crates/macbox-electron` | Electron: electron-builder builds, entitlements, CDP `DeviceBackend` (Xvfb) |
| `crates/macbox-stream` | Live screen streaming (viewer, MJPEG, WebSocket input) for any backend |
| `crates/macbox-bench` | Benchmarks of any backend, JSON / Markdown reports |
| `crates/macbox-server` | `macboxd`: multi-session HTTP API, tokens, builds, metrics ([docs/SERVER.md](docs/SERVER.md)) |
| `crates/macbox-darling` | Darling backend: macOS apps in the Linux sandbox on Xvfb ([docs/DARLING.md](docs/DARLING.md)) |
| `crates/macbox-publish` | App Store packaging, preflight and App Store Connect upload ([docs/PUBLISHING.md](docs/PUBLISHING.md)) |
| `crates/macbox-hostclient`, `hosts/macbox-host` | Client and Swift daemon for a real Mac: Simulator, UI automation, workspaces and `xcodebuild` releases ([docs/RELEASE.md](docs/RELEASE.md)) |
| `crates/macbox-mcp`, `crates/macbox-cli` | MCP server and the `macbox` binary |
| `runtime/` | Darling runtime: clean-room `mac-cc` toolchain and headers (`scripts/`, `sdk/`, `tests/`), headless GUI scripts (`gui/`), UIKit-on-Darling work (`ios/`) |
| `docker/` | Sandbox image and hosting notes |
| `.github/`, `deny.toml` | CI (fmt, clippy, tests, shellcheck, hadolint, cargo-deny, image policy) and release workflows |
| `templates/` | Sandbox templates (E2B, Daytona, Modal, Cloudflare, Vercel) and `probe-vphone.sh`; see [docs/DEPLOY.md](docs/DEPLOY.md) |
| `scripts/extract-sdk.sh` | `Xcode.xip`/`Xcode.app` to xtool SDK and osxcross SDK tarball |
| `scripts/vphone-setup.sh` | Build vphone-linux, print the VM-creation steps, create the qcow2 overlay, snapshot notes |
| `examples/` | `hello-ios` (xtool), `hello-mac` (SwiftPM AppKit), `hello-mac-rs` (cargo) |
| `docs/` | [Architecture](docs/ARCHITECTURE.md), [Server](docs/SERVER.md), [Benchmarks](docs/BENCHMARKS.md), [Deploy](docs/DEPLOY.md), [Roadmap](docs/ROADMAP.md), research notes |

## Status and limitations

The full per-feature matrix (verified for real / built and tested / mock-only / not started) is
in [docs/STATUS.md](docs/STATUS.md).

**Verified:**
- In E2B sandboxes with Darling (docs/DARLING.md, runtime/gui/NOTES.md, runtime/sdk/README.md):
  - the `darling` backend through the CLI and MCP;
  - headless AppKit apps on Xvfb, with clicks and typing;
  - the clean-room `mac-cc` x86_64 toolchain (17 of 17 tests, ~2,200 verified APIs);
  - a UIKit app on Darling's source-only UIKit receiving taps, through macbox's own input
    extension (runtime/ios/PLAN.md; 14 of 19 upstream UIKit tests pass).
- The `macbox-host` daemon on a Mac without Xcode, over real TCP: uploads, incremental sync and
  hostile-tar rejection from the Rust client, and ranged downloads in a Swift test (with a fake
  build's artifact; the Rust client's download has only run against a mock).
  `macbox --backend machost status` and `macbox release` were run against it; `release` stops
  with `xcodebuild_unavailable`.
- Library crates carry unit and mock-server tests for every parser and protocol client. Run them
  with `cargo test --workspace`. These cover protocol encoding, not real devices.
- The shell scripts' syntax and argument validation.
- `examples/hello-mac-rs` builds and tests on a macOS host. It also builds for
  `aarch64-apple-darwin`.
- The `hello-mac` Swift source type-checks against the macOS SDK.

**Not yet verified:**
- The Docker image build.
- `xtool sdk build` / `install` on a real `Xcode.xip`.
- osxcross packaging and linking of Rust binaries (osxcross has no Rust guidance; the cargo
  environment macbox uses is inferred).
- Any vphone VM interaction.
- The simctl backend against a real Mac, the accessibility-cli helper, and the `machost`
  backend against a real Simulator.
- `xcodebuild archive` / `-exportArchive` through `macbox release`.
- Any real App Store Connect upload (`macbox publish`).
- electron-builder, real Electron and Xvfb (the CDP layer was tested against headless Chrome).
- KVM detection and the Linux-only vphone code paths against a real VM. Their unit tests ran on
  aarch64 Linux in Docker (commit 7e41cf8); nothing more.

Limitations:
- **iOS on Linux runs only in vphone-linux's QEMU.** It needs IPSWs that you download, about an
  hour to create the VM, 16-32 GB RAM, a Vulkan driver and many cores. Under TCG, unlocking takes
  1-5 minutes and a cold app launch about 20 s. KVM works only on Apple Silicon hosts running a
  patched Linux kernel.
- **UI tree and text input** have no vphoned RPC. They need WebDriverAgent running in the guest.
  Building WDA and its `.xctestconfiguration` still requires macOS and Xcode once.
- **Snapshots.** QEMU `savevm`/`loadvm` does not work for vphone, so macbox never passes `-loadvm`
  and `macbox snapshot save` reports it as unsupported:
  - vphone-ios-runner reports that the paravirtual GPU blocks QEMU migration.
  - The writable raw NVRAM and SEP drives cannot hold internal snapshots.

  The qcow2 overlay (cheap disk resets) and CRIU (vphone-ios-runner) are the working
  alternatives.
- **vphone environment knobs.** `MACBOX_VPHONE_LAUNCH=direct` runs QEMU directly instead of
  `run-vphone.sh`; `MACBOX_VPHONE_MEMFD=1` (direct mode only) backs guest RAM with memfd;
  `MACBOX_VPHONE_CRIU` points at the `criu` binary. CRIU checkpoints of a vhost-vsock VM need a QEMU
  with the vsock-detach patch and `VPHONE_VSOCK_DETACH=1` plus `GFX_ISOLATION=off` exported
  before boot (see `crates/macbox-vphone/src/criu.rs`).
- **vsock in containers.** The default `vsock = "uds"` needs a QEMU built from the unmerged
  `vsock-uds` branch. Otherwise use `vhost`, which needs `/dev/vhost-vsock`.
- **macOS apps run on Linux only under Darling** (x86_64, macOS 11.7.4 userland, no Swift
  runtime). There is no macOS VM backend yet; see the [roadmap](docs/ROADMAP.md). The xtool `macosx` triple is not a supported macOS app path. macbox
  builds macOS apps with plain SwiftPM or cargo and wraps them itself.
- **Real-device installs and App Store signing** use xtool's Apple login, which is interactive.
  macbox does not automate it.

## Legal

**macbox distributes no Apple software.** You are responsible for complying with Apple's license
agreements.

- **Xcode and its SDKs** come with the Xcode and Apple SDKs Agreement. It generally limits use to
  Apple-branded hardware. Extracting the SDK from `Xcode.xip` and using it on Linux may not be
  permitted by those terms. Get legal advice if this matters to you.
- **iOS firmware (IPSWs)** is licensed for Apple devices. Running iOS in an emulator, and using
  Xcode's Developer Disk Image for WebDriverAgent, may breach Apple's terms. vphone-ios-runner says
  the same.
- **Never publish images, volumes or snapshots that contain Apple files**: `Xcode.xip`, the darwin
  SDK, osxcross SDK tarballs or toolchains built from them, VM bundles, IPSWs or WDA builds. The
  Dockerfile keeps these out of the default image, and `docker/Dockerfile.dockerignore` keeps them
  out of the build context. Private images built with `docker/Dockerfile.osxcross` (which bakes in your SDK) are
  marked `/opt/osxcross/CONTAINS_APPLE_SDK` and must stay private.
- **Signing certificates and API keys** are your secrets. Mount them at runtime. Never bake them
  into an image or commit them.

Third-party licences of the tools macbox drives as separate processes (they are not linked):

| Project | Licence | How macbox uses it |
|---|---|---|
| xtool | MIT | AppImage shipped in the image |
| apple-codesign (rcodesign) | MPL-2.0 | binary built from crates.io in the image |
| osxcross | GPL-2.0 | unmodified source shipped at `/opt/osxcross-src`; the toolchain is built only in private images |
| vphone-linux | MIT glue; its QEMU fork is GPL-3.0 with AGPL-3.0 parts; reims-vgpu and metal2vulkan are GPL-2.0+/LGPL-3.0+ | not shipped; spoken to over QMP and vsock only |
| vphone-ios-runner | MIT | reference for the WDA and snapshot flows |
| WebDriverAgent | BSD | runs inside the guest; not shipped |
| WSM | no licence file | design inspiration only; no code used |

macbox itself is licensed MIT OR Apache-2.0.
