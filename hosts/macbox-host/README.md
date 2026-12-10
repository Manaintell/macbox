# macbox-host

`macbox-host` is a daemon for a shared Mac host: a Mac mini, or an EC2 Mac Dedicated Host. It serves macbox sessions over an authenticated HTTP/JSON API and provides two things:

1. **macOS VMs** through Apple's Virtualization.framework:
   - build a base image from an IPSW, or register an existing one;
   - clone a copy-on-write VM per session;
   - start, stop, pause and resume it, and save or restore its memory state;
   - enforce the 2-VM limit.
2. **UI control** of the iOS Simulator and of macOS apps:
   - read the Accessibility tree, query it, and act on elements;
   - send clicks and taps, type text and press keys (CGEvent);
   - take window screenshots (ScreenCaptureKit);
   - drive `simctl` to boot, install, launch and screenshot simulators.

3. **Workspaces and release builds**: incremental source upload (manifest + plain tar), `xcodebuild archive` + `-exportArchive` jobs with streamed logs, and chunked artifact downloads. See API.md "Workspaces and builds" and [docs/RELEASE.md](../../docs/RELEASE.md).

It is a Swift package with **zero third-party dependencies**: only Foundation, Network, Virtualization, ApplicationServices, AppKit, CoreGraphics, ImageIO and ScreenCaptureKit.

The full HTTP contract is in [API.md](API.md). The UI tree JSON is identical to the Rust `macbox_core::UiNode` (`crates/macbox-core/src/types.rs:169-185`), so a Rust client can deserialize it directly.

```
Sources/MacboxHostCore/
  HTTP/        NWListener HTTP/1.1 server, incremental parser, router, bearer auth, pipeline
  Support/     JSON logger, JSON coding, APIError catalogue, Process runner, signal trap
  VM/          models, JSON registry, VMBackend protocol, VZBackend (real), VMManager (actor)
  Simulator/   simctl wrapper (argv only, timeouts)
  UI/          UiNode, AX tree/query/refs (generic, unit-tested), AXUIElement adapter,
               CGEvent input, ScreenCaptureKit capture, UIController
  Workspace/   tar extractor (path-safe), workspace manager, xcodebuild plan + runner
  API/         route table, /v1/info, CLI/env config
Sources/macbox-host/main.swift      executable: config, auth, wiring, graceful shutdown
Tests/MacboxHostCoreTests/          swift-testing suites with fakes for VZ, simctl, AX
```

## Requirements

- **Apple silicon** for macOS guests: `VZMacPlatformConfiguration` is arm64-only. On Intel the simulator and UI routes still work, and `virtualization.supported` is `false`.
- **macOS 14 or later** (the deployment target). Save/restore and `VZMacKeyboardConfiguration` need 14.
- **Swift 6 toolchain**: Xcode, or the Command Line Tools.
- **Full Xcode** (selected with `xcode-select`) for the `/v1/simulator/*` routes. Without it they return `503 simctl_unavailable`.

## Build, test, sign

```sh
cd hosts/macbox-host
swift build -c release
swift test                       # swift-testing; works with Command Line Tools only
scripts/sign.sh                  # ad-hoc signs .build/release/macbox-host with the entitlement
sudo install -m 755 .build/release/macbox-host /usr/local/libexec/macbox-host
# re-sign after copying if your copy tool strips signatures:
sudo scripts/sign.sh /usr/local/libexec/macbox-host
```

`macbox-host.entitlements` contains only `com.apple.security.virtualization`.

- **The entitlement is required.** Without it every VZ configuration fails validation, and `/v1/info` reports `virtualization.supported: false`.
- **Ad-hoc signing is enough** to run the binary locally. To distribute it, set `SIGN_IDENTITY="Developer ID Application: …"` before running `sign.sh`; that also enables the hardened runtime and a secure timestamp.
- **Optional entitlements** are not used by the MVP:
  - `com.apple.vm.networking`, for bridged networking (needs a provisioning profile);
  - `com.apple.security.network.client`, for NBD disks.

**Tests with only the Command Line Tools (Swift 6.4, observed 2026-12-10):**
- On a clean scratch directory, plain `swift test` (also after a plain `swift build`) fails with `external macro implementation type 'TestingMacros…' could not be found … plugin for module 'TestingMacros' not found`.
- The frontend command lines show that the default build system passes `-load-resolved-plugin` only for the Observation and SwiftMacros plugins.
- Loading the plugin by hand works: 107 tests passed then; 152 after the workspace/build routes were added (2026-12-10).

```sh
swift test -Xswiftc -load-plugin-library \
  -Xswiftc /Library/Developer/CommandLineTools/usr/lib/swift/host/plugins/testing/libTestingMacros.dylib
```

The behaviour with full Xcode was not tested.

**Building inside a restrictive sandbox:** SwiftPM writes its build manifests atomically through the per-user temp directory (`/var/folders/.../T`). A sandbox that forbids that directory makes `swift build` fail with `EPERM` on `manifest.json` or `output-file-map.json`, even for an empty package. Build outside such a sandbox.

**Linker warning:** `ld: warning: search path '/Library/Developer/CommandLineTools/Developer/...' not found` comes from the Command Line Tools toolchain itself. It appears for empty packages too, and is not caused by this code.

## Install as a LaunchAgent

The daemon must run as a **LaunchAgent in the logged-in user's GUI (Aqua) session**, not as a system LaunchDaemon:

- Accessibility, CGEvent posting and ScreenCaptureKit only work inside a window-server session.
- Since macOS 15, starting a VM needs the user's **unlocked login keychain**. Without it VZ fails with errors such as `SecKeyCreateRandomKey_ios failed`.

The fix for both is auto-login for the service user. The same observation appears in the cirruslabs/tart FAQ; that project is used here as a design reference only.

```sh
# 1. dedicated user "macbox" with automatic login (System Settings > Users & Groups)
# 2. token (>= 32 chars), readable only by that user
mkdir -p ~/.config/macbox-host && umask 077
openssl rand -hex 32 > ~/.config/macbox-host/token
# 3. plist (edit paths / home dir first)
cp launchd/dev.macbox.host.plist ~/Library/LaunchAgents/
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.macbox.host.plist
launchctl kickstart -k gui/$(id -u)/dev.macbox.host     # restart
tail -f ~/Library/Logs/macbox-host.log                   # JSON lines
```

The example plist is in [`launchd/dev.macbox.host.plist`](launchd/dev.macbox.host.plist).

- `KeepAlive.SuccessfulExit=false` restarts the daemon after a crash, but not after a clean SIGTERM.
- `ExitTimeOut=60` gives graceful shutdown time to drain requests and power off VMs.

### Configuration

| Flag | Env | Default |
|---|---|---|
| `--listen host:port` | `MACBOX_HOST_LISTEN` | `127.0.0.1:7420` |
| `--data-dir path` | `MACBOX_HOST_DATA_DIR` | `~/Library/Application Support/macbox-host` |
| `--token-file path` | `MACBOX_HOST_TOKEN_FILE` | n/a |
| n/a | `MACBOX_HOST_TOKEN` (the token itself) | n/a |
| `--insecure-dev` | n/a | off |
| `--max-vms 1\|2` | n/a | `2` |
| `--max-body-bytes n` | n/a | `1048576` |
| `--read-timeout secs` | n/a | `30` |
| `--head-timeout secs` | n/a | `10` (capped at the read timeout) |
| `--max-connections-per-peer n` | n/a | `16` (non-loopback IPs only) |
| `--request-timeout secs` | n/a | `300` |
| `--max-upload-bytes n` | n/a | `67108864` (upload and manifest routes only) |
| `--upload-timeout secs` | n/a | `600` (upload and manifest routes, after auth) |
| `--max-concurrent-builds n` | n/a | `1` |
| `--max-workspaces n` | n/a | `32` |
| `--log-level debug\|info\|warn\|error` | `MACBOX_HOST_LOG_LEVEL` | `info` |

Flags override environment variables.

The token is looked up in this order: `--token-file`, then `MACBOX_HOST_TOKEN`, then `MACBOX_HOST_TOKEN_FILE`. After it is loaded, the daemon unsets `MACBOX_HOST_TOKEN` and `MACBOX_HOST_TOKEN_FILE`. Every child process (simctl, xcodebuild, and the script phases, package plugins and macros a build runs) gets an environment with all `MACBOX_HOST_*` variables removed. The token never reaches build code or a job log.

The daemon **refuses to start** (exit code 78) in these cases:
- there is no token and `--insecure-dev` is not set;
- the token is shorter than 32 characters;
- `--insecure-dev` is combined with a non-loopback bind.

### Data directory layout

```
<data-dir>/registry.json            images + sessions (0600, atomic temp+fsync+rename)
<data-dir>/images/<img_id>/         installed bundles: disk.img, aux.img, hardware-model.bin
<data-dir>/sessions/<ses_id>/       disk.img + aux.img (APFS clones), machine-identifier.bin,
                                    state.vzvmsave (when saved)
<data-dir>/workspaces/<ws_id>/      workspace.json, src/ (uploads), DerivedData/, jobs/<job_id>/
                                    (latest build's archive/export), logs/, artifacts.json
```

Keep the data dir and any registered image bundles **on the same APFS volume**. `clonefile(2)` returns `EXDEV` across volumes and `ENOTSUP` on non-APFS filesystems; the API reports both as `503 clone_unsupported`. A clone uses no extra space at first, but the guest's later writes can still hit `ENOSPC`, so monitor free space.

## Security model

- **Authentication.** A single shared bearer token, compared in constant time; the comparison time does not depend on where the first byte differs. Every route except `GET /healthz` requires it. `/healthz` reveals only `{"status":"ok","version":…}`.
- **Transport.** There is no built-in TLS. Keep the default **loopback bind** and reach the host through one of:
  - an SSH tunnel;
  - a TLS-terminating reverse proxy on the host;
  - a private network (VPC security groups, WireGuard/Tailscale) that only the macbox control plane can reach.

  Binding to a non-loopback address logs a warning.
- **Request hardening:**
  - Size limits: body 1 MiB, headers 16 KiB and 100 lines.
  - Deadlines: the request head must arrive within 10 s and the whole request within 30 s. Handlers get 300 s.
  - Auth runs as soon as the head is parsed, before the body is read or buffered, and before `100 Continue` is sent. So an unauthenticated peer cannot make the server wait for or buffer bodies.
  - Connection caps: at most 64 concurrent connections, and at most 16 per non-loopback peer IP.
  - These limits shorten slowloris attacks but do not stop them. A peer that can reach the port can still keep slots busy by repeatedly sending heads slowly (up to 10 s each). Loopback peers are exempt from the per-IP cap, because all local and SSH-tunnelled clients share 127.0.0.1. On a non-loopback bind, a reverse proxy in front (which absorbs slow clients) is the real defence.
  - Chunked encoding is rejected, and conflicting `Content-Length` headers are refused.
  - Every request gets a request id and a structured JSON access-log line on stderr.
- **Browsers (CSRF and DNS rebinding).** A web page open on the same Mac can send requests to `127.0.0.1:7420`. With a token this is harmless, because the page cannot obtain the token. In `--insecure-dev` mode, however, it would let any page drive the GUI. So:
  - every request carrying an `Origin` header, or a `Sec-Fetch-Site` header other than `none`, gets `403 cross_origin_forbidden` (in all modes);
  - non-empty bodies must be declared `Content-Type: application/json`;
  - in `--insecure-dev` mode, `Host` must be a loopback name, which defeats DNS rebinding.

  `--insecure-dev` still has no per-run secret, so any **local process** can drive the host. Use a token whenever anything untrusted runs on the machine.
- **Filesystem.**
  - Server-generated ids (`img_…`, `ses_…`, `job_…`) are validated before they are used in a path.
  - Deleting a session removes only paths inside `<data-dir>/sessions/`.
  - The registry and the bundles are created `0600`/`0700`.
- **Uploads.** Tar archives are fully validated before anything is written: regular files and directories only (no symlinks, hard links or devices), no absolute paths or `..`, checksums verified, entry and size caps. Every parent directory is `lstat`-checked so nothing is written through a symlink a build left behind, and files land via `O_NOFOLLOW|O_EXCL` temp files plus `rename`. See API.md "Upload rules".
- **Subprocesses.** `simctl` runs through `/usr/bin/xcrun` with an argv array and no shell. UDIDs and bundle ids are validated against strict patterns, output is capped at 64 MiB per stream, and every call has a timeout (SIGTERM, then SIGKILL after 2 s).
- **Trust boundary.** Any holder of the token gets broad power on this host:
  - control of the GUI session (it can click and type into any app the service user can see);
  - screenshots of any window;
  - creating VMs;
  - **running arbitrary code**: `POST /v1/workspaces/:id/build` runs xcodebuild on uploaded projects, and a project's Run Script phases, Swift package plugins and macros execute as the service user. The build arguments are typed and validated, but the project itself is code.

  Treat the token like root on the host. Run the service user with nothing else in its session, and use one host or user per tenant (see the licensing notes).
- **Guests.** VMs use NAT (`VZNATNetworkDeviceAttachment`), so guests can reach the host's networks. Per-tenant egress policy is not implemented (see Roadmap).

## Permissions to pre-grant (TCC)

The **`macbox-host` binary itself** needs the grants below, in System Settings > Privacy & Security. The terminal it happens to be launched from does not count.

| Permission | Needed for | Check |
|---|---|---|
| Accessibility | `/v1/ui/tree`, `query`, `act`, `tap`, `type`, `key`, `device-frame` | `/v1/info` → `permissions.accessibility_trusted` (`AXIsProcessTrusted()`) |
| Screen & System Audio Recording | `/v1/ui/screenshot` (ScreenCaptureKit) | `permissions.screen_recording_granted` (`CGPreflightScreenCaptureAccess()`) |

`/v1/info` → `permissions.hints` lists exactly what is missing.

- **Ad-hoc grants do not survive a rebuild.** TCC keys an ad-hoc signed binary by its code hash, so grant again after each rebuild and re-sign. A stable Developer ID signature avoids this.
- **Headless hosts (EC2).** Granting needs a GUI once (VNC or Screen Sharing) or an MDM Privacy Preferences Policy Control (PPPC) profile. Which services MDM can pre-approve, as opposed to only letting the user approve them, differs by macOS version (Screen Recording is commonly reported as user-approval-only). This is **unverified here**: check Apple's PPPC payload documentation for your macOS version.
- **Simulator typing.** Keystrokes reach the iOS app only when *I/O > Keyboard > Connect Hardware Keyboard* is enabled in Simulator.

## VM manager design

- **Install** (`POST /v1/images/install`):
  1. `VZMacOSRestoreImage.load(from:)` reads a local IPSW.
  2. `mostFeaturefulSupportedConfiguration` supplies the hardware model.
  3. `VZMacAuxiliaryStorage(creatingStorageAt:hardwareModel:)` creates the aux storage, and a sparse raw `disk.img` is created next to it.
  4. `VZMacOSInstaller` runs, with its progress sampled every 2 s.

  The job holds a VM slot while it runs. `GET /v1/images/latest-restore-image` returns Apple's current IPSW URL; download it yourself, e.g. `curl -o`.
- **Per-session clone.** `clonefile(2)` makes copy-on-write clones of `disk.img` and `aux.img`. Each session also gets:
  - a **new `VZMacMachineIdentifier`**, because Apple says two VMs running at once must not share one;
  - a random locally-administered MAC.

  The hardware model is shared with the base image.
- **Device set.** It is the set tart's `--suspendable` mode uses, so that save/restore validates:
  - Mac graphics (default 1920×1080 at 144 ppi);
  - one virtio block disk;
  - virtio NAT network;
  - `VZMacKeyboardConfiguration` + `VZMacTrackpadConfiguration`;
  - a `VZVirtioSocketDeviceConfiguration`;
  - no audio, entropy or USB devices.
- **Limit.** At most 2 macOS VMs may run at once (`--max-vms` accepts only 1 or 2). Paused, saving and restoring VMs count, and so do running installs. The `VMManager` actor reserves the slot before its first `await`, so concurrent starts cannot oversubscribe. Virtualization's own `VZErrorVirtualMachineLimitExceeded` (code 6) is mapped to the same `429 vm_limit_exceeded`.
- **Save/restore.**
  - `save-state` requires `paused`, runs `validateSaveRestoreSupport()`, and writes to `state.vzvmsave.partial`, renamed into place on success.
  - `restore-state` creates a new VM, restores, then resumes (unless told not to), and **deletes** the saved file.
  - A cold `start` also discards the saved file, because the disk diverges from it. So does `resume` of a VM that was saved without `stop_after`: the guest writes to its disk once it runs again.
  - **Reentrancy.** Virtualization delegate events (guest stop, VM error) can arrive while a lifecycle call is suspended. Every call checks the machine generation after each `await`. If the VM stopped in the meantime, the call fails with `409 vm_stopped` and keeps the `stopped`/`error` state. It never writes `paused` or `running` over it, which would leave a machine-less session holding a VM slot.
  - Saved files are encrypted to the host and user account; they cannot be moved between EC2 hosts. For idle and resume across hosts, see Roadmap.
- **Crash safety.** VMs die with the daemon. On startup, sessions recorded as active are reset to `stopped`, interrupted installs are marked `failed`, and `has_saved_state` is recomputed from the files on disk. On SIGTERM or SIGINT the daemon stops accepting connections, drains requests for 10 s, powers off every VM, persists the registry and exits 0. A second signal exits immediately.
- **Guest agent channel (vsock).** Each VM has a `VZVirtioSocketDevice`.
  - Host side: `vm.socketDevices[0]` supports `connect(toPort:)` and `setSocketListener(_:forPort:)`.
  - Guest side: the SDK provides `AF_VSOCK`/`sockaddr_vm` (`<sys/vsock.h>`, `VMADDR_CID_HOST = 2`).
  - The guest agent and an API to proxy it are **out of scope**. A planned convention is the guest listening on vsock port 1024.
- **Networking.** The MVP uses NAT, on the framework's default 192.168.64.0/24 with DHCP. Guests get outbound access through the host. Inbound connections from other machines need port forwarding, which is not provided.

## EC2 Mac notes

- **Hosts.** Use Apple-silicon types (`mac2*`, `mac-m4*`); `mac1` is Intel and cannot run macOS guests.
- **Billing.** Dedicated Hosts have a **24-hour minimum allocation**.
- **Volumes.** The root EBS volume is APFS. Put `--data-dir` on the same volume as your images so clones work, and size the gp3 volume or its IOPS for it. EBS throughput dominates VM boot time.
- **GUI session.** Enable auto-login for the service user, so that a GUI session exists and the login keychain is unlocked, and run macbox-host as that user's LaunchAgent. Grant TCC permissions once over Screen Sharing (port 5900, through an SSH tunnel).
- **Network.** Keep port 7420 closed in the security group, and reach the host through SSM port forwarding, an SSH tunnel, or a private subnet behind the control plane.
- **FileVault** is not supported on EC2 Mac. Do not rely on disk encryption at rest for guest images.

## Licensing (read before operating a multi-tenant fleet)

The macOS Software License Agreement (Tahoe 26, Section 2B(iii)):
- allows **up to two additional macOS instances in VMs** per Apple-branded computer, for development, testing, macOS Server, or personal non-commercial use;
- forbids "service bureau, time-sharing, terminal sharing, relay service or other similar types of services" except as Section 3 allows.

Section 3 (leasing) has these conditions:
- each lease must last at least 24 hours, with the lessee having "sole and exclusive use and control";
- Apple must be notified in advance;
- the lessor and the lessee may not both virtualize.

This software enforces the technical cap of 2. Whether a given deployment complies with the license is a **legal question that this code cannot answer**. Get legal review before running sessions for multiple customers on one host. Source: https://www.apple.com/legal/sla/docs/macOSTahoe.pdf

## Accessibility approach and limits

- **Tree reads** use public AX APIs only (`AXUIElementCopyMultipleAttributeValues`), with a 2 s messaging timeout per call. `max_depth` and `max_nodes` bound each walk.
- **Simulator coverage is unverified.** It is an **unverified assumption** that Simulator.app's public AX tree exposes iOS content richly enough; this was not tested here, because this build host has no Xcode. Apple's Accessibility Inspector shows simulator content through the same bridge. However, the research notes on DioxusLabs/accessibility-cli report two things:
  - with the private `AXPTranslator` path, only the frontmost app is covered, and web content is missing;
  - failures show up as empty labels or zero frames.

  If coverage turns out insufficient, the recommended next step is to run `accessibility-cli` (MIT/Apache-2.0) as a pinned helper binary and map its JSON to UiNode, rather than adding private frameworks here.
- **Input** goes through the HID event tap after the target is made frontmost, so **the cursor moves** and focus changes. Per-process posting through private SkyLight APIs is deliberately not used.
- **Device-point taps** depend on the Simulator window's device-screen rect (a heuristic) and assume 1:1 point scaling. Pass `screen_frame` and `device_size` for deterministic mapping; see API.md.
- **Screenshots** use `SCScreenshotManager`. The deprecated `CGWindowListCreateImage` fallback is not needed with a macOS 14 deployment target.

## Roadmap / not implemented

- Per-VM user-space networking with egress policy (`VZFileHandleNetworkDeviceAttachment`) instead of NAT.
- NBD-backed disks and object-store snapshots, for idle and resume across hosts.
- A guest agent over vsock, plus an HTTP proxy to it.
- A VNC or streaming view of VMs, and UI control *inside* VMs (needs the guest agent).
- `VZMacGuestProvisioningOptions` (macOS 27 hosts and guests) for first-boot user creation.
- Keep-alive connections and TLS.
- Persisted jobs; IPSW download as a job.

## Verification status

| Area | Status |
|---|---|
| HTTP parser, router, auth, pipeline, NWListener server (TCP) | unit and integration tested; smoke-tested with curl |
| Registry, VMManager state machine, VM limit, save/restore flow | unit tested against a fake `VMBackend` |
| simctl argv and JSON parsing, error mapping | unit tested against a fake runner |
| AX tree, query and refs; UiNode JSON shape | unit tested with fake elements; live read-only tree and query against Finder checked once |
| Ref fingerprints (stale on reorder), tap hit-test, AX window-title fill | pure logic unit tested; **not executed** against live apps |
| Activation check (`AXFrontmost` read-back), per-chunk focus check | **not executed** (tests do not drive the live desktop) |
| Browser guard (Origin / Sec-Fetch-Site / Host), early auth, head deadline | unit and TCP integration tested with raw requests; **not reproduced** from a real browser |
| Real VZ install, start, stop, save and restore | **not executed** (sandboxed build host); compiles against the macOS 27 SDK |
| CGEvent tap and type, ScreenCaptureKit capture, Simulator device-frame heuristic | **not executed** |
| simctl against real devices | **not executed** (no Xcode on the build host) |
