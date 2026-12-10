# macbox roadmap

The order is rough. Each item lists what is known and what is still open. Nothing here is a
commitment.

## Near term: make the current paths real

1. **End-to-end validation.** Build `docker/Dockerfile` on amd64 and arm64. Then:
   - run `scripts/extract-sdk.sh` on a real `Xcode.xip` and record the SDK size and build time;
   - build `examples/hello-ios` to an `.ipa` and install it on a vphone VM;
   - build `examples/hello-mac-rs` through osxcross.
2. **CLI and MCP front-ends.** Finish `macbox-cli` and `macbox-mcp`. Every MCP tool returns
   structured JSON, and screenshots come back as image content.
3. **Snapshots that work.** `savevm` is expected to fail on vphone (the GPU state blocks
   migration, and the NVRAM and SEP drives are raw). Options, best first:
   - CRIU checkpoint and restore of the QEMU process, as vphone-ios-runner does. It needs the
     `VPHONE_VSOCK_DETACH` QEMU patch and CRIU on the host. Restores took about 3 s there.
   - Disk-only "clean state" copies, with a cold boot.

   This needs an option in `macbox-core` to pick the snapshot mechanism.
4. **WebDriverAgent provisioning.** Document or automate getting a WDA build and its
   `.xctestconfiguration`. Today both need macOS and Xcode once. Then port vphone-ios-runner's
   `wda-up.sh` readiness state machine:
   - load testmanagerd;
   - upload the xctestconfiguration;
   - launch WDA through FrontBoard (`script.eval`);
   - poll `/status`.

## Streaming (WebRTC)

Goal: a live view of the device for humans watching an agent, and lower-latency frames for agents.

- **Sources:**
  - WDA's MJPEG stream on port 9100 (JPEG parts with `Content-Length`);
  - repeated vphoned `screen.screenshot` calls;
  - QMP `screendump`.

  vphone-linux has no VNC or SPICE output (`-display none`). Its only window is reims-vgpu's own
  SDL window, so a frame tap inside reims-vgpu is a longer-term option.
- **Pipeline:** decode the JPEG, encode VP8/H.264, then send it over a WebRTC track (for example
  the `webrtc` or `str0m` crates). Input comes back on a data channel and maps to `tap`, `swipe`
  and `type`.
- **Signalling:** a small HTTP endpoint next to `macbox mcp`. Sandboxes expose one port.
- **Open questions:**
  - frame rate under TCG;
  - the resolution and scale of the vphoned JPEG;
  - whether QMP `screendump` returns real frames when headless with lavapipe (unverified).

## User-mode iOS emulation on ARM64 hosts (research)

Today iOS needs a full-system emulator: QEMU with the vresearch101 machine, the SEP, an iOS
kernel and the GPU driver from cloudOS. That brings very slow TCG boots and large hosting
requirements.

The research question: on ARM64 Linux hosts, can iOS app binaries run natively as user-mode
processes against a reimplemented or forwarded subset of the Darwin syscall and Mach interfaces,
like Wine or darling do for macOS?

- **What to evaluate:** Mach-O loading, dyld shared cache handling, Mach IPC (ports, messages),
  XNU syscalls, the UIKit and SwiftUI dependency surface, and Metal for rendering (for example
  over Vulkan, as vphone-linux's metal2vulkan does at the driver level).
- **Prior art to study, design only:** darling (macOS userland on Linux), vphone-linux's
  KVM fast path (Apple Silicon with the linux-aurora-kvm kernel).
- **Constraints:** Apple frameworks would still come from IPSWs or SDKs that the user supplies,
  so the same licensing caveats apply.
- **Status:** an idea, not a plan. The likely first milestone is a "headless logic tests" runner
  for Swift packages that never touch UIKit.

## macOS VM backend on KVM hosts (WSM-style)

Goal: *run and observe* macOS apps, not only build them. This would be a new `DeviceBackend` for
a macOS guest under stock QEMU and KVM on x86_64 Linux hosts.

**WSM** ("Windows Subsystem for macOS") is the design reference. It has **no licence file**, so
macbox takes ideas only and uses **no code** from it. The ideas, translated to Linux and KVM
(docs/research/wsm.md):

- A read-only base image built unattended from the installer. Per-instance qcow2 overlays.
- `-accel kvm` with a stable Intel-vendor CPU model that never changes after install.
  OpenCore + OVMF.
- A config disk (a tar image) instead of cloud-init. A first-boot launchd service writes a
  "done" marker that the readiness probe checks.
- All guest commands go over SSH on a slirp `hostfwd` port (pooled sessions). QMP and the serial
  console are unix sockets.
- Suspend and resume: QMP `stop`, then `migrate` to `file:` (QEMU 8.2 or later); `-incoming
  file:`, then `cont`. Plus a freshness check (disk length and mtime, RAM, vCPUs) and a clock
  sync after resume.
- GUI control through QMP `screendump` and `input-send-event` (usb-tablet, usb-kbd).
  Accessibility through an in-guest helper using AXUIElement over SSH.

Open questions:

- macOS licensing: macOS may be virtualized only on Apple hardware.
- AMD hosts (CPUID patches).
- TCG viability: nothing shows macOS booting under TCG, so treat it as unsupported.

This backend would only ever run on user-provisioned hosts, never in a public image.

## Smaller items

- `macbox doctor --fix` for the sandbox:
  - install the darwin SDK from `/opt/apple/darwin.xtoolsdk`;
  - check `/dev/vhost-vsock`, `/dev/shm` and `vm.max_map_count`.
- A seccomp profile that allows AF_VSOCK, instead of `seccomp=unconfined`.
- Several vphone VMs per host: a unique CID and WDA port per VM, or one network namespace per VM
  (per vphone-ios-runner).
- Real-device installs through usbmuxd forwarding (`USBMUXD_SOCKET_ADDRESS`), once xtool auth can
  run non-interactively.
