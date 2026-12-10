# macbox architecture

macbox has two halves:

- **build**: turn source into a signed Apple bundle inside a Linux sandbox;
- **device**: install, run, observe and drive that bundle through one trait, `DeviceBackend`.

The agent-facing MCP server and the human-facing CLI are thin layers over both halves.

The protocol facts below come from `docs/research/*.md`. `docs/research/critic.md` overrides the
per-repo notes where they disagree. Each research note cites `file:line` in the upstream sources.

## Crate map

```
                    macbox-cli (bin "macbox")      macbox-mcp (rmcp, stdio)
                              \                       /
                               +---------+-----------+
                                         |
          +------------------------------+-------------------------------+
          |                              |                               |
    macbox-build                  macbox-vphone                    macbox-remote
    xtool / swift / cargo         DeviceBackend: iOS in QEMU       DeviceBackend: simctl
    rcodesign sign+notarize       launcher, vphoned, QMP           local or over ssh
    doctor                               |
          |                         macbox-wda (WebDriverAgent HTTP client)
          |                              |                               |
          +------------------------------+-------------------------------+
                                         |
                                    macbox-core
       types (Artifact, Screenshot, UiNode, Point, Swipe, LogQuery ...), DeviceBackend trait,
       MacboxConfig (macbox.toml), Error, process helpers (timeouts, stdin=/dev/null)
```

| Crate | Responsibility | Talks to |
|---|---|---|
| `macbox-core` | The frozen contract: shared types, `DeviceBackend`, `MacboxConfig`, `Error`, process runner | none |
| `macbox-build` | Project detection (`xtool-ios`, `swiftpm-macos`, `cargo-macos`), builds, `.app` wrapping, rcodesign signing and notarization, `doctor` | `xtool`, `swift`, `cargo`, osxcross wrappers, `rcodesign` (subprocesses) |
| `macbox-vphone` | `VphoneBackend`: launches `run-vphone.sh`, waits for vphoned, maps the trait to vphoned RPC, QMP and WDA | QEMU (process), vphoned (vsock or uds), QMP (unix socket), WDA (tcp) |
| `macbox-wda` | Async WebDriverAgent client: status, session, screenshot, `/source` to `UiNode`, tap, swipe, keys, buttons, apps | WDA HTTP on port 8100 |
| `macbox-remote` | `SimctlBackend`: `xcrun simctl` locally or over `ssh -o BatchMode=yes`, `log show` parsing | `ssh`, `xcrun simctl` |
| `macbox-electron` | Electron: detection, electron-builder builds (`--linux dir`, `--mac zip`), entitlements, and `ElectronBackend` (Xvfb + CDP) | `electron-builder` via the project's package manager, Xvfb, the app (CDP over WebSocket) |
| `macbox-stream` | `StreamHub` (one adaptive screenshot poller per device, only while watched) and an axum router: HTML viewer, `/frame`, `/mjpeg`, `/ws` with input | any `DeviceBackend` |
| `macbox-bench` | Hyperfine-style benchmarks of any `DeviceBackend` (and builds), JSON/Markdown reports, comparisons | any `DeviceBackend`, macbox-build |
| `macbox-mcp` | Exposes build and device operations as MCP tools (rmcp, stdio transport) | the crates above |
| `macbox-server` | `macboxd`: multi-session HTTP JSON API (tokens, owner isolation, limits, build jobs, metrics, per-session stream) and `daemon` (bind/serve/shutdown) shared with `macbox serve` | the crates above |
| `macbox-cli` | The `macbox` binary: subcommands plus `mcp`, `bench`, `view` (macbox-stream) and `serve` (macbox-server) | the crates above |

Dependency notes: macbox-electron depends only on macbox-core; macbox-build depends on it for
Electron builds and signing (no cycle). macbox-server's `vphone`, `electron` and `stream`
features are on by default.

External tools always run as **separate processes**. No GPL or AGPL code is linked into macbox:

- QEMU is reached over QMP and vsock;
- osxcross runs as a compiler;
- rcodesign runs as a CLI, rather than linking the `apple-codesign` crate and its heavy MPL
  dependency tree.

Every subprocess gets `stdin=/dev/null` and a timeout, so interactive prompts fail fast instead
of hanging. One example is xtool's "Path to Xcode.xip:" prompt.

## Build pipeline

```
project dir ──detect──> electron ───> electron-builder --linux dir | --mac zip --arm64|--x64 ──> dist/...
                  │                   (package.json with electron; checked first)
                  ├────> xtool-ios ──> xtool dev build [-c release] [--ipa]  ──> xtool/<P>.app|.ipa
                  │                   (darwin SDK at ~/.swiftpm/swift-sdks/darwin.artifactbundle)
                  ├────> swiftpm-macos ─> swift build --swift-sdk arm64-apple-macosx ──> <Name>.app
                  └────> cargo-macos ──> cargo build --target aarch64-apple-darwin
                                         (linker aarch64-apple-darwinNN-clang from osxcross) ──> <name>.app
                                    │
                                    v
                      rcodesign sign [--p12-file ...] [-e @main:<ent.plist>]   (ad hoc when no cert)
                      rcodesign notary-submit --wait --staple                (macOS distribution)
```

Notes:

- xtool needs no Apple ID for `dev build`. Without entitlements the app is left unsigned. With an
  `entitlementsPath` it is ad-hoc signed. vphoned's `apps.install` signs the app inside the guest,
  so unsigned IPAs install on vphone.
- rcodesign's main-binary scope is `@main` (critic.md). `main:` is parsed as a bundle path.
- osxcross supports macOS SDKs only. iOS always goes through xtool.
- Electron: the default output is an unpacked Linux build for the `electron` backend; a
  `*-apple-darwin` triple (or `--platform macos`) builds an unsigned `.app` + zip. dmg and
  universal builds need a macOS host. Signing an Electron `.app` adds one `-e <helper>:<plist>`
  per `Contents/Frameworks/* Helper*.app` (entitlements are not inherited by nested bundles in
  rcodesign; docs/research/electron.md). Not verified against notarization.

## Device control planes (vphone)

The iOS guest runs on vphone-linux's QEMU fork (machine `vresearch101`). macbox reaches it
through three channels.

```
 macbox-vphone ──────────────────────────────────────────────────────────────┐
   │                                                                          │
   │ 1. vphoned  HTTP/1.1 over vsock, guest port 1339                         │
   │    host: AF_VSOCK to CID (vhost-vsock), or unix socket                   │
   │          $VSOCK_DIR/$CID.sock + "CONNECT 1339\n" -> "OK <n>\n" (vsock-uds)│
   │    GET  /v1/health                     -> {name:"vphoned", status:"ok"}  │
   │    POST /v1/rpc {method, params, id}   -> {type:"response", result|error}│
   │    PUT  /v1/files/content?path=...     (upload; 4 MiB socket buffers)    │
   │    methods: apps.install/launch/terminate/uninstall, screen.screenshot   │
   │    (base64 JPEG), input.tap/swipe/button (points), device.screen,        │
   │    screen.unlock, logs.syslog (seconds 0.1-60), logs.crashes,            │
   │    system.shutdown                                                       │
   │                                                                          │
   │ 2. QMP  unix socket (-qmp unix:<path>,server,nowait), one client at a time│
   │    qmp_capabilities; screendump (png/ppm); input-send-event (abs 0..32767│
   │    on a fixed 1290x2796 grid, btn left); send-key qcodes; middle = Home; │
   │    human-monitor-command savevm/loadvm (unverified, see Snapshots)       │
   │                                                                          │
   │ 3. WebDriverAgent  HTTP on 127.0.0.1:<wda_port> -> guest :8100           │
   │    via QEMU user networking:                                             │
   │    -nic user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:<port>-:8100     │
   │    GET /status, POST /session, GET /source?format=json (UI tree),        │
   │    GET /screenshot (PNG), POST /session/{sid}/wda/tap, /wda/keys,        │
   │    /actions, /wda/pressButton. Bodies always carry Content-Length.       │
   └──────────────────────────────────────────────────────────────────────────┘
```

As implemented in `crates/macbox-vphone/src/backend.rs`:

| `DeviceBackend` method | Implementation |
|---|---|
| `boot` | Resolves ACCEL from host capabilities (`caps.rs`: `auto` picks KVM only on a vphone-ready arm64 host, an explicit `kvm` is never downgraded), then spawns `run-vphone.sh` (GFX, CID, VSOCK, MEM, SMP, ACCEL; plus `-qmp` and the WDA `hostfwd` when `wda_port` is set) in its own session (`setsid`), or with `MACBOX_VPHONE_LAUNCH=direct` the equivalent QEMU command (`direct.rs`; `MACBOX_VPHONE_MEMFD=1` backs RAM with memfd). `-loadvm` is never passed (see Snapshots). Then polls `/v1/health` and calls `screen.unlock`. If vphoned is already up, it only unlocks. |
| `install` | `.ipa` only: upload to `/var/root/Library/Caches/<name>.ipa`, then `apps.install {path}`. `.app` bundles return `Unsupported` (build with `--ipa`). |
| `launch` / `terminate` | vphoned `apps.launch {bundle_id}` / `apps.terminate` |
| `screenshot` | vphoned `screen.screenshot` (JPEG); falls back to QMP `screendump` (PNG) when the QMP socket exists |
| `tap` / `swipe` / `press_button` | vphoned `input.tap`, `input.swipe`, `input.button`, in points. The QMP input helpers exist in `qmp.rs` but are not wired in as a fallback. |
| `type_text` / `ui_tree` | WDA; `Unsupported` when `wda_port` is not set |
| `logs` | vphoned `logs.syslog {seconds, process, max_lines}` |
| `shutdown` | vphoned `system.shutdown {force:true}`, then waits for the QEMU child to exit |

Every vphoned request:

- sends `Host: localhost` and `Connection: close`;
- never half-closes the socket;
- stops reading at `Content-Length`, because vphoned keeps the socket open for about 30 s.

`VphonedClient` serializes its calls behind a mutex, so one is in flight per VM.

### Snapshots

vphone-linux ships no `savevm`/`loadvm` tooling. macbox's original design restored a named
internal snapshot with `-loadvm`; the launcher no longer passes it and `snapshot save` refuses
(`VphoneBackend::save_snapshot` returns `Unsupported`), because of two obstacles:

- vphone-ios-runner reports that QEMU migration, which `savevm` uses, is blocked by the
  reims-vgpu GPU state;
- `nvram.bin` and `SEPStorage` are writable raw drives, which cannot hold internal snapshots.

What works today:

- a qcow2 overlay for cheap disk resets;
- stopped-state copies of `Disk.qcow2`, `nvram.bin` and `SEPStorage`;
- CRIU checkpoints of the whole QEMU process with a vsock-detach QEMU patch (vphone-ios-runner,
  about 3 s restores). `VphoneBackend::checkpoint` / `restore` implement this
  (`crates/macbox-vphone/src/criu.rs`): Linux, root, `criu` (`MACBOX_VPHONE_CRIU`), TCG, a
  `Disk.qcow2` overlay, a QEMU started by the same backend instance, and `VPHONE_VSOCK_DETACH=1`
  plus `GFX_ISOLATION=off` exported before boot. They are library APIs only (no CLI command yet,
  because a one-shot `macbox` process never owns the running QEMU).

## Device control plane (simctl)

`macbox-remote` runs `xcrun simctl` either locally or as
`ssh -o BatchMode=yes -p <port> [-i key] <host> -- '<quoted argv>'`. Uploads stream through `ssh`
into `remote_dir`.

- Supported: boot, install, launch, terminate, screenshot (`simctl io`) and logs
  (`log show --style ndjson`).
- Not supported: simctl has no touch, keyboard, button or accessibility commands, so those
  methods return `Unsupported` and point at WebDriverAgent.

## Device control plane (electron)

`ElectronBackend` (macbox-electron) runs `linux-unpacked/<exe>` with
`--remote-debugging-port=0` and a private profile, under `$DISPLAY` or an Xvfb it spawns, reads
`DevToolsActivePort`, and attaches to the page target over CDP:

- screenshot: `Page.captureScreenshot` (PNG); tap/swipe: `Input.dispatchMouseEvent` in CSS pixels;
  type: `Input.insertText`; UI tree: `Accessibility.getFullAXTree` plus `DOM.getBoxModel` frames;
  logs: console/exception events and the app's stdout/stderr, kept in a ring buffer.
- swipe scrolls by default (`SwipeMode::Scroll`: `mouseWheel` events at the start point with
  `delta = from - to`, so "swipe up" scrolls down as on iOS); a desktop page does not scroll on
  a mouse drag. `SwipeMode::Drag` (left-button press, moves, release) is a config option for
  sliders and drag-and-drop; macboxd uses the default.
- `--no-sandbox` is passed by default on Linux (as Playwright does) and as root; set
  `no_sandbox = Some(false)` to keep Chromium's sandbox. If the app dies because the sandbox
  cannot start, launch returns a config error naming that option.
- Xvfb is stopped with SIGTERM (then SIGKILL after `kill_grace`) so it removes its lock and
  socket; a lock left by a killed server (its pid no longer exists) is reclaimed on the next boot.
- `press_button` is `Unsupported`; `launch` ignores the bundle id (it starts the installed exe).
- State (the installed exe, the running app, Xvfb) lives in the process that owns the backend.

## Streaming, benchmarks and the daemon

- `macbox view` mounts `macbox_stream::guarded_router` (it has no tokens: a foreign `Origin` gets
  403, which stops cross-site WebSocket hijacking, and on loopback so does a non-loopback `Host`,
  which stops DNS rebinding); each `macboxd` session mounts the plain `macbox_stream::router`
  behind macboxd's own auth. Each uses one `StreamHub`.
  The hub polls `screenshot()` only while a viewer is connected, with backoff on unchanged frames.
  macboxd applies no request timeout to stream routes (they are long-lived).
- `macbox bench` / macbox-bench time each scenario with warmups, prepare steps and per-run
  timeouts and write JSON (schema 1) plus Markdown ([BENCHMARKS.md](BENCHMARKS.md)).
- `macboxd` / `macbox serve`: see [SERVER.md](SERVER.md).

## Configuration and environment

`macbox.toml` sections are `[sdk]`, `[sign]`, `[vphone]` and `[remote]` (see `macbox-core/src/config.rs`).

Environment overrides:

- `MACBOX_CONFIG`, `OSXCROSS_ROOT`, `MACBOX_REMOTE_HOST`, `MACBOX_VPHONE_MEMORY_MB`,
  `MACBOX_VPHONE_CPUS`, `MACBOX_BACKEND` (CLI);
- vphone launch: `MACBOX_VPHONE_LAUNCH` (`script` default, or `direct`), `MACBOX_VPHONE_MEMFD`
  (`1`, direct only), `MACBOX_VPHONE_CRIU` (criu path); for CRIU snapshots export
  `VPHONE_VSOCK_DETACH=1` and `GFX_ISOLATION=off` before boot;
- macboxd: `MACBOXD_TOKENS_FILE`, `MACBOXD_TOKEN` (see SERVER.md);
- build: `MACBOX_GIT_SHA` at compile time is recorded in bench reports;
- xtool's own variables: `XTL_TOOLSET_TARBALL`, `XTL_OAM_TARBALL` (set in the Docker image),
  `XDG_CONFIG_HOME` (SDK location) and `USBMUXD_SOCKET_ADDRESS`.

## Sandbox image

`docker/Dockerfile` is multi-stage:

| Stage | What it does |
|---|---|
| `base` | Swift 6.4 noble plus OS packages |
| `rust` | rustup with the Apple targets |
| `rcodesign-build` | builds rcodesign |
| `macbox-build` | builds the workspace binaries (`macbox`, `macboxd`) |
| `xtool` | extracts the AppImage and seeds the offline tarballs |
| `node` | Node.js and npm for electron-builder (Electron projects) |
| `osxcross-src` | pinned osxcross source |
| `sdk` | empty by default; replace it with `--build-context` |
| `osxcross-build` | builds the toolchain only when an SDK tarball is supplied |
| `macbox` | the final image, non-root user `macbox`; `tini` runs `macbox-entrypoint`, with `macbox-healthcheck` for `macboxd` (see [DEPLOY.md](DEPLOY.md)) |

The default image holds no Apple software (see [docker/README.md](../docker/README.md)).
