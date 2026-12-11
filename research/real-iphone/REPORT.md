# A real iPhone (real iOS) under Linux for macbox: what works today, measured

Date 2026-12-11. Scope: everything that does **not** need Apple files. No IPSW, Apple firmware,
DDI or Xcode was downloaded, used or stored. All third-party code was built and run in E2B
sandboxes, never on a Mac.

Not verified here: the vphone-ios-runner repository could not be cloned (its URL was not
found). Its facts come second hand from docs/research/vphone-ios-runner.md. The lavapipe build flags
are my own; only the version pin is the runner's.

Labels:

- **[RAN]**: ran for real in E2B (numbers come from that run).
- **[STATIC]**: read from source or docs at a pinned commit.
- **[EST]**: an estimate, with its basis.

Pinned sources [RAN, verified with `git rev-parse` during the build]:

| What | Commit / version |
|---|---|
| vphone-linux (MIT glue) | `5c4e0ec33c0189ee10d484d965848b3b9d37e39f` (v0.6) |
| qemu-vphone (submodule, branch vphone-kvm) | `be35519d2e04bef43d378d251748f8ae108775f5` |
| reims-vgpu | `3b74486dd6dd876625ac8985e7bb866b682f223a` |
| metal2vulkan | `6adfad109541dcfe2a103569eabdfb34bc7c4cf0` |
| Mesa lavapipe | 26.0.8, tarball sha256 `caf1c0061a68e88dfa74967a7e780c0e85d65b6c4e334cd69095a5dc54ad78bc`, LLVM 21.1.8 |
| CoreMark (benchmark) | eembc/coremark `1f483d5b8316753a742cbf5590caf5bd0a4e4777` |
| vhost-device-vsock (tested, §3) | 0.3.0 (crates.io) |
| Test kernel | Debian trixie arm64 installer `linux`, sha256 `0c57da85c644612106cba32d3528151c73b752ad72eb0f20b898f677406e5e65` |

## 1. Summary

1. **The vresearch101 QEMU builds and runs in E2B, and is packaged as the `macbox-vphone` template**
   [RAN].
   - Build time: 509 s in a sandbox and 581 s as a template step, on 8 vCPU. That covers reims-vgpu
     (Rust) plus QEMU.
   - Template totals: 688 s, plus 109 s for the pinned lavapipe layer. A sandbox starts from it in
     1.3 s.
   - The fork's boot ROMs booted on `-M vresearch101` in E2B. These are OpenAVB and OpenSEP,
     vphone-cli's open-source replacements for Apple's AVPBooter.
   - Boot log: the SEP handshake (`OpenBootROM: SEP bootstrap complete`), then
     `OpenBootROM: virtual firmware source not found`. That message is DFU mode, where a restore
     starts.
   - QMP `query-status` returned running, and QMP `screendump` returned a 640x384 frame.
   - That is as far as the machine gets without Apple firmware.
   - The ROMs came from vphone-cli's public 2.17.1 release zip (`VPhone-2.17.1.zip`, sha256
     `3aa6b4e9…b317e9`), downloaded inside the test sandbox only. OpenAVB.bin (`bbcabe73…11cb9c`) and
     OpenSEP.bin (`92690b9c…e08b12`) were extracted from it. The rest of the zip (a macOS app:
     dylibs, plists, licences) was listed by extension, not audited.
   - The ROMs, the zip and the test VM were deleted afterwards. They are in no template, and the one
     snapshot taken from that sandbox was deleted.
2. **E2B can run a VM but cannot create one** [RAN].
   - The E2B kernel (6.1.190, Firecracker) cannot load modules: `/proc/modules` and `/lib/modules`
     are absent.
   - It also lacks `CONFIG_VHOST_VSOCK`, USB/IP `vhci_hcd` and `linux-apfs-rw`, and
     `CONFIG_CHECKPOINT_RESTORE` is off.
   - VM creation (CREATE-ON-LINUX) needs `usbip attach` (vhci_hcd) and APFS mounts. It must run on
     a Linux machine that can load modules, or on a Mac. The finished bundle is then uploaded
     privately.
3. **Blocker for useful iOS in E2B: vsock.** vphoned (the install, launch, tap and screenshot RPC)
   listens on guest vsock port 1339.
   - E2B has no `/dev/vhost-vsock`.
   - The fork's `virtio-vsock-uds-pci` branch (`vsock-uds`) no longer exists on GitHub. I checked
     `git ls-remote` and every PR head.
   - The fork removed vhost-user entirely in commit `0239090de6` ("remove more QEMU cruft",
     inherited from QEMUAppleSilicon). So the ready-made userspace backend `vhost-device-vsock`
     cannot attach [RAN: `'vhost-user-vsock-pci' is not a valid device model name`].
   - Without a fix, E2B would get at most the screen (QMP screendump) and raw touch (QMP
     `input-send-event`), with no app install or launch. **Unverified with iOS:** `screendump` was
     shown only on the DFU-stage ROM with GFX=0. A GFX=1 headless screendump and touch input were
     never tried.
   - §3 lists the fixes. The cheapest is porting a QEMU-internal hybrid vsock device, which is what
     `vsock-uds` was.
4. **E2B's Mesa is the version known to crash.** Ubuntu 26.04 ships lavapipe from Mesa 26.2.4.
   vphone-ios-runner reports that version segfaults QEMU right after unlock. The template builds the
   pinned Mesa 26.0.8 lavapipe instead [RAN: `vulkaninfo` shows `Mesa 26.0.8 (LLVM 21.1.8)`].
5. **E2B is below vphone's resource floor, and iOS with the GPU may not fit at all.** This account's ceiling is 8 vCPU / 8 GiB RAM [RAN: the
   template build refused 16 GiB with "Memory can't be higher than 8192 MiB"]. vphone-linux's x86
   minimum is 8 threads and 16 GB. The vphone-ios-runner CI uses 16+ vCPU and 32 GB. macbox's own
   budget (`caps::recommend`) is 4 GiB guest + 1-2 GiB TB cache + 4 GiB GPU stack + host reserve,
   more than 8 GiB. So iOS with GFX=1 may not run in an 8 GiB sandbox at all. Treat E2B as
   unproven until a raised limit (E2B support) or a real run shows otherwise.
6. **TCG speed in E2B** [RAN].
   - Host: E2B's Ice Lake Xeon (2.6 GHz, AVX-512).
   - The vphone QEMU fork runs arm64 code **5.1x slower than native** single-thread (CoreMark 6,987
     vs 35,621 iterations/s). It scales 7.0x over 8 vCPUs.
   - On the same Linux guest it is 8% faster than Ubuntu's QEMU 10.2.1.
   - iOS estimate on an 8 vCPU E2B sandbox [EST, §5]: **7-12 min to an unlocked home screen from
     cold, about 40-60 s per cold app launch, single-digit fps**.
   - That is usable for automated tests with patience, not as an interactive phone. KVM on
     Apple-silicon Linux is the interactive path (vphoned answers in about 60 s).
7. **Snapshots: E2B pause/resume works with a running QEMU guest** [RAN].
   - Setup: an 8 GiB sandbox with 4 GiB of guest RAM in /dev/shm.
   - Pause took 0.6 s and resume 0.6 s (API time).
   - The guest kept running, QMP answered, and a pattern written into 3 GiB of guest RAM survived.
   - `createSnapshot` took 0.9 s. A new sandbox made from it came up in 15.7 s with the same QEMU
     guest still ticking.
   - This gives "boot iOS once, fork N phones", and it replaces CRIU, which is impossible in E2B.
     In that run the first command in the forked sandbox stalled about 75 s (lazy memory load).
   - Caveat: the guest's wall clock falls behind by the paused time (§10).
8. **macbox changes** (crates/macbox-vphone `prep.rs`, crates/macbox-cli):
   - `macbox vphone check`.
   - `macbox vphone create --ipsw F --cloudos F`. It refuses URLs, checks sizes, writes the
     CREATE-ON-LINUX plan, and exits non-zero where creation is impossible.
   - `macbox vphone boot`: preflight, then boot.
   - A vphone preflight section in `macbox doctor`.
   - 16 new tests (15 in `prep.rs`, 1 CLI parse test). `cargo +1.95` and `+1.100 clippy -D warnings`
     are clean for both crates. All 111 macbox-vphone lib tests pass outside the macOS sandbox (the
     existing unix-socket tests need that), and so do all macbox-cli tests.
   - `macbox vphone check` and `doctor` ran only on macOS. `detect()` has never run on Linux. Its
     facts on E2B are encoded from the probe in §2.

## 2. E2B facts [RAN]

I probed a base sandbox and the 8 vCPU template:

| Fact | Value | Consequence |
|---|---|---|
| Kernel | 6.1.190, no `/proc/modules`, no `/lib/modules`, no `modprobe` | no kernel modules at all |
| `CONFIG_VHOST_VSOCK` | not set; `/dev/vhost-vsock` absent | vphone's default `VSOCK=vhost` is impossible |
| `CONFIG_VSOCKETS`, `/dev/vsock` | yes (guest side, used by E2B's own agent) | irrelevant for QEMU |
| USB/IP vhci_hcd, apfs | absent | VM creation is impossible |
| `/dev/fuse`, `/dev/net/tun` | present | sshfs would work; slirp networking works |
| `/dev/kvm` | absent | TCG only |
| `CONFIG_CHECKPOINT_RESTORE` | not set | CRIU (vphone-ios-runner's 3 s restore) is impossible |
| CPU | "Intel Xeon Processor @ 2.60GHz", model 106 (Ice Lake-SP), AVX-512, SHA-NI | |
| vCPU / RAM ceiling | 8 / 8 GiB (team limit; "contact support" to raise it) | below vphone's floor |
| Disk | `minFreeDiskMb: 50000` accepted (54-55 GB root) | enough to run a bundle, not to create one |
| `/dev/shm` | tmpfs, half of RAM by default; `sudo mount -o remount,size=6G /dev/shm` works | guest RAM lives here with GFX=1 |
| `vm.max_map_count` | 65530; `sudo sysctl -w vm.max_map_count=1048576` works | reims-vgpu needs it |
| sudo | passwordless | |
| Ubuntu 26.04 Mesa | 26.2.4 (LLVM 22.1.2) | the version vphone-ios-runner reports crashing (§1.4) |

## 3. The vsock blocker and how to remove it

vphoned speaks HTTP over guest vsock port 1339 (vphone-linux docs/ARCHITECTURE.md). The fork at
`be35519` offers only `vhost-vsock-pci`, which needs kernel vhost [RAN: `-device help`]. Options,
cheapest first:

1. **A QEMU-internal hybrid vsock device.** It uses the Firecracker protocol: a unix socket, with
   `CONNECT <port>\n` answered by `OK <n>\n`.
   - This is exactly what vphone's former `vsock-uds` branch was (`hw/virtio/virtio-vsock-uds.c`).
     vphone-linux docs/ARCHITECTURE.md:117-121 and PERFORMANCE.md:242 still describe it.
   - macbox already speaks that protocol (`UdsConnector`, `vsock = "uds"`), and in direct mode it
     emits `-device virtio-vsock-uds-pci`.
   - Work: recreate or recover the device (ask the vphone-linux author for the branch) and rebase it
     onto `be35519`. Port the 256-entry-queue fix (`a9724ca5e6`) to it as well [EST: 1-3 days of C].
2. **Restore vhost-user in the fork and use rust-vmm's `vhost-device-vsock`.**
   - Revert the vhost-user parts of `0239090de6`: `hw/virtio/vhost-user*.c`, `vhost-user-vsock*`,
     `subprojects/libvhost-user` and the meson option.
   - Run `vhost-device-vsock` [RAN: 0.3.0 installs in 12 s] with
     `-chardev socket,id=vc,path=… -device vhost-user-vsock-pci,chardev=vc`.
   - This needs shared guest RAM, which GFX=1 already uses (`memory-backend-file … share=on`).
   - [EST: a larger revert, but the backend is maintained upstream.]
   - A test harness is written but **never passed**: `scripts/vsock-user-test.py` and the
     `mode=vsock` guest in `scripts/guest/init.c`. It stopped at the missing device. Also, the
     Debian installer kernel probably builds virtio-vsock as a module (`CONFIG_VIRTIO_VSOCKETS=m`
     in Debian's config [EST]), and the test initramfs has no modules. Use a kernel with it built
     in before trusting this harness.
3. **Ask E2B for a kernel with `CONFIG_VHOST_VSOCK=y`.** Then the stock `VSOCK=vhost` works
   unchanged.
4. **Run elsewhere.** Any VM or container host with `/dev/vhost-vsock` works today. On most cloud
   VMs that means `modprobe vhost_vsock`. This is what vphone-ios-runner does.

Until one of these lands, macbox in E2B can show and touch the phone through QMP only:

- `screendump`, through macbox's `qmp_screenshot` fallback;
- `input-send-event` on the guest's USB touchscreen.

Install, launch, unlock and WDA bring-up all go through vphoned. `macbox vphone check` reports this
as a FAIL on `vsock`, with a hint for the transport the binary actually has.

## 4. Build recipe and the `macbox-vphone` E2B template [RAN]

The scripts contain no personal paths and fetch no Apple files:

- **`scripts/deps-ubuntu.txt`**: the apt packages for Ubuntu 26.04. They are the QEMU and
  reims-vgpu subset of vphone-linux's `setup/lib/packages.sh`. Swift, kernel headers and
  libimobiledevice are left out, because only creation needs them.
- **`scripts/build-vphone-qemu.sh [DIR]`**:
  - clones vphone-linux at `5c4e0ec`, initialises the three submodules and **verifies each SHA**;
  - installs rustup (reims-vgpu pins its own toolchain, nightly-2026-11-03);
  - runs vphone-linux's own `build.sh`, then builds `qemu-img`;
  - checks that `vresearch101` exists and reports the vsock devices and the binary sha256.

  It does not run `setup/setup.sh`, which refuses root and installs the creation-only parts.
  `VSOCK_UDS=1 VSOCK_UDS_SHA=…` merges a vsock-uds commit once one exists again.
- **`scripts/build-lavapipe.sh [PREFIX]`**: builds Mesa 26.0.8 lavapipe (LLVM 21) from a
  sha256-pinned tarball and writes `PREFIX/lvp_icd.json` for `VK_DRIVER_FILES`.

| Step (8 vCPU / 8 GiB) | Sandbox run | Template run |
|---|---|---|
| apt dependencies | 190 s (deps-only template) | 66 s |
| clone, submodules, reims-vgpu (cargo release), QEMU (2079 ninja steps), qemu-img | **509 s** | **581 s** |
| Mesa 26.0.8 lavapipe (apt deps + build) | 51 s | 92 s |
| whole template | | 688 s + 109 s (lavapipe layer, earlier layers cached) |
| sandbox create from template | | 1.3 s |
| disk | tree 11 GB, rustup 1.5 GB | 15 GB used, 40 GB free |

Binary hashes:

- Sandbox build: `qemu-system-aarch64` sha256 `26b22a10d78b75a3e5aad48ac97e6a74dbcb7171b90839d7a8a5f1e4d71b56f8`.
- Template build: `891bf8c6b5773ebbe12e9bbe2dd62d68488d12cc0cb15f78446fc97109ade747`.
- `qemu-img` was identical in both (`d014ada0…cd522`).
- Version string: `qemu-vphone-0.1.0_QEMU-10.2.2_10.1.3_hybrid`.
- The two QEMU builds differ, so the build is not reproducible. **Pin sources, not binaries.**

**Template `macbox-vphone`** (the driver script is private and not in the repo):

- Contents:
  - Ubuntu 26.04 and the dependencies;
  - `/opt/vphone-linux`, built by `build-vphone-qemu.sh` (owned by `user`);
  - `/opt/lvp-26.0.8` (lavapipe);
  - `vm.max_map_count` in `/etc/sysctl.d`.
- Size: 8 vCPU / 8 GiB / 40 GB free.
- Verified on a fresh sandbox: `vresearch101` is listed, lavapipe 26.0.8 loads, and there is **no
  OpenAVB/OpenSEP, no vphone-cli release and no VM**.
- `/dev/shm` must be enlarged at run time (`sudo mount -o remount,size=…`), because the template
  cannot persist that.

**Licensing.** The QEMU binary statically links GPL-3.0/AGPL-3.0 code (qemu-vphone, from
QEMUAppleSilicon) with reims-vgpu and metal2vulkan (GPL-2.0+ or LGPL-3.0+) (vphone-linux
docs/LICENSING.md). Keeping the template private is fine. A **public** template is binary
distribution and must offer the corresponding source: the pinned commits above.

## 5. Feasibility under TCG on x86 E2B

### 5.1 Measured [RAN]

Setup:

- Guest: the Debian trixie arm64 installer kernel, plus an initramfs with a static PID 1 and
  CoreMark (`scripts/guest/`).
- QEMU: `-M virt -smp 8 -m 2048`, serial console.
- Harness: `scripts/tcg-bench.py`, driven by `scripts/sbx-phase2.sh`.
- No Apple code.

| Run | Kernel → init | CoreMark, 1 thread | 8 parallel, total | per thread in parallel |
|---|---|---|---|---|
| **native x86** (same sandbox) | | **35,621** | ~283,000 (8 x ~35,400) | ~35,400 |
| fork, `-cpu max` | 9.9 s | **6,987** (5.1x slower) | 49,189 (7.0x of 1 thread) | ~6,150 |
| fork, `-cpu max` + vphone launcher env¹ + tb-size 1024 | 4.4 s | 7,135 | 51,800 | ~6,475 |
| fork, `-cpu neoverse-v1` | 9.4 s | 6,859 | 48,744 | ~6,090 |
| fork, `-smp 1` | 1.7 s | 6,934 | | |
| Ubuntu QEMU 10.2.1, `-cpu max` | 9.6 s | 6,469 | 47,239 | ~5,900 |
| Ubuntu QEMU, `-cpu max,pauth-impdef=on` | 9.7 s | 6,456 | 45,933 | ~5,740 |

¹ `VPHONE_XPAGE_LINKS=1 VPHONE_RET_PREFETCH=2 QEMU_TLB_UNSYNCED=2 VPHONE_TLB_RANGE_PAGES=1`. These
are run-vphone.sh's defaults, minus `VPHONE_TARGET_PAGE_BITS=14`, which is wrong for a 4 KiB guest.

What the numbers say:

- **TCG costs about 5x per thread on ordinary integer code.** MTTCG scales almost linearly to 8
  vCPUs when the host has 8 free vCPUs.
- **iOS is harder than CoreMark.** arm64e signs every call and return with PAC. Before the fork's
  work, indirect-branch lookups took a third of vCPU time (PERFORMANCE.md). iOS also does heavy TLB
  maintenance.
- **The fork's 8% gain here understates it.** Its iOS-specific speedups (return-address stack, jump
  cache, SPRR) do not show on a Linux guest.
- **`pauth-impdef` made no difference**, because CoreMark contains no PAC instructions. So it says
  nothing about PAC cost in iOS.
- Kernel → init varied from 1.7 s to 9.9 s between runs (it was 4.4 s once at `-smp 8`). These are
  single runs, so read nothing into them.

### 5.2 iOS estimate for E2B [EST]

Published anchors (vphone-linux PERFORMANCE.md; vphone-ios-runner docs/04-measurements.md, as
summarised in docs/research/vphone-ios-runner.md):

| Host | Boot → unlocked | Other |
|---|---|---|
| i7-14700K (28 threads, ~5.6 GHz P-cores) + RTX 4080, 8 guest vCPUs | 151-187 s; 62-65 s with the newest GPU stack | Settings scroll 51-71 fps warm. App launch from a tap 19-20 s cold, 4-8 s warm |
| Hetzner CPX62 (16 vCPU, lavapipe, no GPU) | 220 s; vphoned answers after 90-120 s | WDA ready 361 s; a tap takes 3-5 s |
| GCP c4d-16 (lavapipe) | | WDA ready 110-152 s |

Why E2B is slower than these:

- It has 8 vCPUs in total. The guest needs SMP 6-8, lavapipe needs threads (`LP_NUM_THREADS`), and
  QEMU needs I/O threads, all on the same 8.
- Single-thread speed is roughly half of the i7's P-cores (2.6 GHz Ice Lake vs ~5.6 GHz Raptor
  Cove), about the same as a CPX62 vCPU.

| Metric | E2B 8 vCPU / 8 GiB, TCG, lavapipe |
|---|---|
| QEMU start → vphoned | 3-5 min |
| → unlocked home screen (cold) | 7-12 min |
| first boot after creation (data migration) | 40-90 min (20 min on the reference host; create-vm.sh notes "over 2 h" on slow hosts) |
| cold / warm app launch | 40-60 s / 10-20 s |
| tap → screen change | 3-10 s |
| scrolling | low single-digit fps, frequent stalls |
| guest RAM | 4 GiB at most (8 GiB total: 4 guest + 1 TB cache + ~2 lavapipe/reims + host) |

E2B pause/resume (§10) removes the boot cost after the first boot. A test session is then "resume in
seconds, then each action takes seconds". That suits agent-driven automated testing. It is not a
usable interactive phone.

### 5.3 KVM on arm64 metal (comparison)

| Path | State |
|---|---|
| Apple-silicon Mac running Asahi/Omarchy-M Linux with linux-aurora-kvm | **Works upstream.** vphoned answers in about 60 s and an install takes about 1 s (vphone-linux docs/KVM.md). An M1/M2 Mac mini (supported by Asahi) is the only proven KVM host |
| AWS Graviton3 (c7g.metal, Neoverse V1) | **Not run on silicon.** The kernel patch applies and compiles unmodified, and the KVM exit tests pass under TCG emulation of V1 (research/kvm-port/REPORT.md). Two guest blockers are known (§7) |
| Google Axion (Neoverse V2) | Tried by vphone-ios-runner. iOS reached launchd, then the SEP panicked: CNTFRQ is 1 GHz and sepOS needs 24 MHz (docs/research/kvm-bench-design.md) |

## 6. Extra question 1: how the guest GPU works [STATIC]

Sources: vphone-linux docs/ARCHITECTURE.md ("GPU: apple-gfx-mmio, reims-vgpu, metal2vulkan") and
docs/PERFORMANCE.md at `5c4e0ec`; the fork's `hw/display/apple-gfx*.c`.

- **What the guest sees.** iOS runs Apple's own paravirtual GPU driver,
  `AppleParavirtGPUMetalIOGPUFamily.bundle`, which is extracted from the user's cloudOS IPSW during
  creation.
  - The driver talks to the `apple-gfx-mmio` device: GPU MMIO at `0x30200000`, IOSurface mapper at
    `0x30210000`.
  - This is the ParavirtualizedGraphics (PGP) protocol that Virtualization.framework uses on macOS.
- **What the host does.** On macOS, ParavirtualizedGraphics.framework implements the host side on
  Metal. vphone-linux replaces it with **reims-vgpu**, a Rust library statically linked into QEMU.
  - reims-vgpu implements the PGP command FIFO, resources, IOSurfaces, displays and per-task GPU
    processes.
  - It runs the guest's Metal work on **Vulkan through metal2vulkan**. AIR (Metal IR) is compiled
    to SPIR-V, and the Metal API is mapped onto Vulkan.
- **So it is Metal → Vulkan API translation. It is not virgl or Venus, and it is not "none".**
- **The host Vulkan driver** is either a real GPU or **lavapipe**.
  - Real GPU: NVIDIA is tested; AMD needs udmabuf.
  - lavapipe is CPU software rendering. vphone-ios-runner uses it, and so would E2B, which has no
    GPU.
- Guest RAM must be a shared file mapping in `/dev/shm`, because reims-vgpu's per-task processes map
  it themselves.
- **Frame rates with an RTX 4080:**
  - Settings scrolls at 51-71 fps warm, and about 20 fps with cold shader caches.
  - Shaders compile on first use in every boot, 12-113 ms each, because iOS's Metal binary archives
    have no slice for this GPU.
  - Icon churn while paging the home screen is still an open issue.
- **Frame rates with lavapipe:** every pixel and shader runs on the same CPUs as the TCG vCPUs.
  Expect single-digit fps with stalls [EST].
  - That is enough for screenshots, taps and assertions, but not for judging animation smoothness.
  - Lower the display scale to 1x (`tools/set-scale.sh`; 9x fewer pixels) and turn on Reduce
    Motion and Reduce Transparency.
- **3D apps and games.** Metal is translated, so many apps render, with these caveats:
  - a draw or pipeline the translator refuses is skipped with a warning (reims-vgpu's "robustness
    for iOS apps");
  - ASTC textures are decoded on the CPU;
  - tile shaders on extended-range formats were added only recently.

  Expect visual errors in heavy 3D, and unusable frame rates on lavapipe. No Metal game performance
  numbers are published.

## 7. Extra question 2: CPU features for KVM (arm64e) and which hosts can work [STATIC/EST]

Under KVM, iOS's SPTM, TXM and XNU run **natively** on the host CPU (docs/KVM.md:160-175).

- Only GXF/SPRR, which is Apple-only, is emulated: those instructions are rewritten into `hvc`
  traps.
- Apple's PAC *key* diversification is done in software, but the PAC *instructions* execute on the
  host.

| Requirement | Why | Source |
|---|---|---|
| **FEAT_PAuth (Armv8.3)** | arm64e uses non-hint PAC instructions (`BLRAA`, `RETAB`, `LDRAA`, `PACIA`, `AUTIA`). Without PAuth these are UNDEFINED; only the HINT-space forms (`PACIASP`, `AUTIASP`) become NOPs | Arm ARM; research/kvm-port/REPORT.md §4C |
| 16 KiB stage-1 granule (TGran16) | iOS uses 16 KiB pages, and QEMU rejects a guest TCR that is not 16K | apple-virt.c:938, via the kvm-port report |
| ≥40-bit IPA | XNU's layout; the GXF shadow pool sits below 64 GiB | docs/KVM.md:199-200 |
| Trapped IMPDEF sysregs (HCR_EL2.TIDCP) | the image rewriting packs hvc immediates into `S3_x_C11_*` accesses | kvm-port report §4A |
| **24 MHz counter (CNTFRQ_EL0)** | sepOS `timer.c` panics otherwise, and under KVM the guest reads the host counter. A QEMU timebase fix exists only on an unpushed branch | caps.rs `APPLE_TIMEBASE_HZ`; docs/research/kvm-bench-design.md |
| MIDR override | XNU returns CPUFAMILY_UNKNOWN for non-Apple MIDRs, and qemu-vphone does not yet write MIDR | kvm-port report §4C |
| The patched host kernel (linux-aurora-kvm patch) | 6 new KVM caps, fast-path layout v2 | caps.rs |

| Host | Core | PAuth | Verdict |
|---|---|---|---|
| AWS Graviton2 (c6g.metal); Ampere Altra / Altra Max (Hetzner RX dedicated, Oracle A1, Azure Dpsv5) [instance mapping EST] | Neoverse N1, Armv8.2 | **no** | **Cannot run arm64e iOS under KVM.** TCG only |
| AWS Graviton3 (c7g/m7g/r7g.metal) | Neoverse V1 (Armv8.4 + PAuth) | yes (APA=3 in QEMU's V1 model: a failed AUT poisons the pointer; no FPAC) | Candidate. Needs the timebase fix (Graviton counters are not 24 MHz [EST]) and a MIDR override. Covered by research/kvm-port gates 0-5, ~$19 |
| AWS Graviton4 (c8g/m8g/r8g.metal-24xl/48xl) | Neoverse V2 (Armv9.0) | yes | Candidate, with the same caveats. Armv8.6+ cores have a fixed 1 GHz counter, which is what Axion (also V2) hit |
| Google Axion (c4a metal) | Neoverse V2 | yes | Tried: SEP panic at launchd (CNTFRQ). Needs the timebase fix |
| Apple M1/M2 under Asahi Linux (own hardware or colocation) | Apple | yes, with a 24 MHz counter and Apple MIDR | **The only proven KVM host.** No cloud rents Linux on Apple silicon; EC2 Mac runs macOS only |

Hetzner has no arm64 bare metal with PAuth: its arm64 cloud (CAX) and its dedicated arm64 servers
are Ampere Altra (N1). [EST from public spec sheets.] On any candidate host, check that `cpuinfo`
lists the `paca` and `pacg` features.

## 8. Extra: a per-user performance guarantee

Design for macboxd, with one iPhone VM per session:

1. **Fixed slices.** Each VM gets a fixed set of vCPUs, RAM and disk.
   - TCG tier: 8 guest vCPUs plus 4 host threads for lavapipe and QEMU I/O, so 12 dedicated host
     threads.
   - TCG tier memory: 8 GiB guest + 2 GiB TB cache + 4 GiB GPU = ~14 GiB, plus 40 GB of disk for the
     overlay.
   - KVM tier (M1/M2 under Asahi): 6 vCPUs, 6 GiB guest + 4 GiB GPU.
2. **Pinning.**
   - Give each VM a cgroup v2 `cpuset` of whole physical cores: both SMT siblings go to the same VM,
     and no core is shared across tenants.
   - `taskset` the vCPU threads (`tools/pin-threads.sh`). Pinning alone brought guestbench from
     4.4-4.9 s to 4.0-4.2 s (PERFORMANCE.md).
   - Set `memory.max` and `memory.min` to the slice, and budget guest RAM in a per-VM `/dev/shm`.
   - No CPU overcommit.
3. **Admission control.**
   - macboxd admits a session only when a whole slice is free: cores, RAM, shm and disk.
   - Otherwise it queues the request and returns `503` with `Retry-After`. It never starts a
     squeezed VM.
   - The host keeps 2 cores and 4 GiB for itself.
   - E2B-class sandboxes (8 vCPU / 8 GiB in total) cannot hold one guaranteed TCG slice, so label
     them "best effort".
4. **Eval.** It gates a host class before it is sold and is then sampled per session.
   - It runs through the real macbox paths (`macbox bench` scenarios, docs/BENCHMARKS.md) on the
     golden snapshot.
   - Use n ≥ 20 so that p95 is reported.

| Metric | How | KVM tier pass | TCG tier pass |
|---|---|---|---|
| resume → first frame | snapshot resume → `/frame` returns a non-black frame | p95 ≤ 10 s | p95 ≤ 30 s |
| cold app launch | `apps.launch` → first screen change (vphone-linux `tools/perf-apps.sh`; bench `launch` times the RPC only) | p50 ≤ 4 s | p50 ≤ 25 s |
| warm app launch | the same, the second time | p50 ≤ 1.5 s | p50 ≤ 8 s |
| scroll fps | Settings, 12 swipes, `REIMS_VGPU_STATS=1` frame statistics (`tools/scroll-measure.sh`) | average ≥ 30, no stall > 500 ms | average ≥ 10 with a GPU; report only on lavapipe |
| tap-to-photon through the stream | tap on `/ws` → next differing frame on `/ws` or `/frame` (bench `tap` = tap_to_pixel_change, which hashes encoded bytes) | p50 ≤ 250 ms, p95 ≤ 500 ms | p50 ≤ 2 s, p95 ≤ 5 s |
| stream fps | bench `screenshot-fps:10` | ≥ 10 | ≥ 2 |

The thresholds are proposals derived from the published reference numbers above. Calibrate them on
the first real run (§14). Fail a host class if its p95 drifts more than 20% between weekly runs.

## 9. The end-to-end user flow

The user does every step that involves Apple files. macbox never fetches firmware.

1. **Download the two IPSWs from Apple yourself**, accepting Apple's terms. Keep them private.
   - iPhone17,3 iOS 26.6.2 (23G90), 11,254,382,122 bytes.
   - cloudOS 26.4 beta 23E5207q, 1,199,454,323 bytes.
   - vphone-linux docs/CREATE-ON-LINUX.md §2 lists Apple's CDN links.
2. **Create the VM on a host that can** (E2B cannot, §2).
   - A suitable host: a Linux PC or cloud VM that can load kernel modules (Ubuntu 25.04+, Debian
     13+, Fedora or Arch, or WSL2), with 16+ GB RAM, ~100 GB free and root. Or a Mac with vphone-cli
     (CREATE-ON-MAC.md).
   - Build: run `scripts/build-vphone-qemu.sh`, then vphone-linux's `setup/setup.sh deps release`
     and `linux-create/build.sh` (vphone-cli for Linux; needs Swift).
   - Run `macbox vphone check`.
   - Run `macbox vphone create --ipsw ~/ipsws/iPhone…ipsw --cloudos ~/ipsws/cloudOS….ipsw -o plan.sh`.
     It validates the local files (URLs are refused, sizes are checked) and writes the
     CREATE-ON-LINUX §1-6 commands with local paths.
   - Do **not** use `setup/create-vm.sh` for this. It accepts only `IPSW_PATH` for the iOS file and
     otherwise downloads the cloudOS from its catalog (create-vm.sh:262-310). Run the generated plan
     section by section instead (`scripts/first-iphone-test.sh create` does that).
   - First boot: the data migration takes ~20 min on the reference host. Then run `setup.skip`,
     unlock, set Auto-Lock to Never and switch to 1x scale.
3. **Upload privately.**
   - Pack the bundle with `tar --zstd -Scf myphone.tar.zst -C vms myphone`, which keeps `Disk.img`
     sparse.
   - Put it in an E2B **Volume** (persistent and private to the team), or upload it to the sandbox
     with the files API.
   - Never put it in a template or a public bucket: the bundle contains Apple software.
4. **Run it in the sandbox** (template `macbox-vphone`).
   - `sudo mount -o remount,size=5G /dev/shm` and `VK_DRIVER_FILES=/opt/lvp-26.0.8/lvp_icd.json`.
   - In `macbox.toml`, under `[vphone]`: `vphone_dir=/opt/vphone-linux`, `vm_dir=<bundle>`,
     `memory_mb=4096`, `cpus=6`, `tb_size_mb=1024`, `gfx=true`.
   - Run `macbox vphone boot`.
   - **In E2B this currently stops at vsock (§3), and may not fit in RAM (§1.5).** QEMU would boot
     iOS and QMP should show the screen (unverified), but vphoned is unreachable until one of the
     §3 fixes lands. On a host with `/dev/vhost-vsock`, set
     `vsock = "vhost"` and it works as designed.
5. **vphoned comes up.** `boot()` polls `/v1/health` and unlocks the screen. Check with
   `macbox status`.
6. **Show the screen in macbox.**
   - `macbox view --listen 0.0.0.0:7655` serves `/` (the viewer), `/embed` (for an iframe),
     `/frame` (one JPEG), `/mjpeg` and `/ws` (frames plus input).
   - Frames come from vphoned's `screen.screenshot`, with a fallback to QMP `screendump`.
   - For the runtime/desktop Simulator window: run QEMU with `WINDOW=1` on the sandbox's Xvfb.
     reims-vgpu then opens its own SDL window, which also feeds input back into QEMU.
     `runtime/desktop/simulator/simulator.py` could embed that X window in the iPhone frame, as it
     does for Darling apps.
   - **Not built yet:** this needs a small change to `simulator.py` so that it adopts a foreign
     window titled `vphone-linux`.
7. **Input.**
   - Taps and swipes go through vphoned's `input.tap` and `input.swipe` (in points). Buttons go
     through `input.button`.
   - The QMP fallback is `input-send-event` and `send-key`. `input-send-event` sends an absolute
     pointer to the guest's USB touchscreen; `VPHONE_XHCI_NONREMOVABLE` makes iOS accept it as the
     built-in digitizer.
   - Typing and the UI tree need WDA (§12).
8. **Snapshot.** After step 5 and the app installs, `createSnapshot` (E2B, full memory) gives a
   booted, unlocked phone. A new session from it was usable after about 90 s in the one test run
   (§10), instead of 7-12 min.

## 10. Snapshot story [RAN]

| Mechanism | In E2B? | Measured / notes |
|---|---|---|
| QEMU `savevm` / `-loadvm` | no | reims-vgpu's GPU state blocks migration, and the raw pflash/SEPStorage drives cannot hold internal snapshots (scripts/vphone-setup.sh `snapshot`) |
| CRIU of the QEMU process (vphone-ios-runner, ~3 s) | **no** | the E2B kernel has `CHECKPOINT_RESTORE` off |
| **E2B pause → resume** (`sbx.pause()`, `Sandbox.connect`) | **yes** | see the run below |
| **E2B `createSnapshot` → `Sandbox.create(snapshot)`** | **yes** | the snapshot call returned in 0.93 s. `Sandbox.create` from it returned in 15.7 s, with the QEMU guest running. The first command in that sandbox then stalled for about 75 s (89 s including a 12 s sleep), probably because memory loads lazily on first touch. So a usable session from a snapshot is about 90 s, not 16 s [RAN once; measure again with iOS] |
| Disk only (`Disk.qcow2` overlay reset, or a stopped-state copy) | yes | a cold boot every time |

The pause/resume run:

- Setup: an 8 GiB sandbox running the fork's QEMU with a 4 GiB guest in `/dev/shm`; 3 GiB of guest
  RAM was written with a pattern.
- Pause took 0.59 s and resume 0.58 s, but these are API return times. The guest logged about
  10 s more of ticks after the pause call returned, so the actual freeze happened later than the
  call suggests. The first command after the resume took 1.2 s.
- After the resume, QEMU was alive, QMP reported `running`, the guest was still ticking, and the
  pattern was intact.

Caveat [RAN]: after a resume, the guest's clock is behind the host's wall time by about the paused
duration.

- The guest's monotonic clock continued without a jump.
- Guest realtime lagged host realtime by ~34 s after a 30 s pause. That reading was taken after
  `createSnapshot` had also run, so part of the lag may come from the snapshot.
- For iOS, TLS certificate checks, log timestamps and timers can misbehave until iOS re-syncs its
  time over the network.
- Plan a time sync after resume (a vphoned RPC or an NTP nudge), and check it on the real guest.

## 11. Template build log (excerpt)

```text
05:27:55 [builder 3/3] RUN ... build-vphone-qemu.sh /opt/vphone-linux
05:37:36 vsock: NO virtio-vsock-uds-pci (needs /dev/vhost-vsock)
05:37:36 891bf8c6...ade747  qemu/build/qemu-system-aarch64
05:37:36 d014ada0...cd522   qemu/build/qemu-img
05:37:36 == [581s] done
05:38:12 BUILT macbox-vphone in 688 s
05:40:00 [builder 4/4] lavapipe: "library_path": "/opt/lvp-26.0.8/lib/x86_64-linux-gnu/libvulkan_lvp.so"
05:40:16 BUILT macbox-vphone in 109 s  (earlier layers cached)
verify: create 1.3 s; vresearch101 listed; driverInfo = Mesa 26.0.8 (LLVM 21.1.8); 40 GB free;
        /opt/vphone-linux has no OpenAVB/OpenSEP
```

## 12. WebDriverAgent: what still needs a Mac, once

macbox already brings WDA up on the device without a Mac at run time (docs/VPHONE-WDA.md). It still
needs two Apple-derived inputs, made once on macOS with the **same Xcode**:

1. the iOS DDI from that Xcode, patched for `/var/jb/Developer`;
2. WebDriverAgentRunner built unsigned with that Xcode (`xcodebuild build-for-testing`), then
   fixed up with `prepare-wda.py`.

Can a GitHub-hosted macOS runner do this?

- **Technically, yes.**
  - GitHub's macOS images come with several Xcodes preinstalled.
  - vphone-ios-runner ships exactly these workflows: `private-workflows/extract-ddi.yml` and
    `build-wda.yml`. The `private-` prefix shows they are meant for a private repository.
  - Building WDA and extracting the DDI in the same job satisfies the same-Xcode rule.
- **On this public repo: do not.**
  - On a public repository, anyone can download workflow artifacts and logs. Uploading the DDI, or a
    WDA linked against Xcode frameworks, would redistribute Apple software.
  - The runner's Xcode is GitHub's install, not "the user's own Xcode".
  - Whether Apple's Xcode license covers that use is for the user to judge. This is not legal
    advice.
- **Options**, best first:
  1. **The user's own Mac, once.** Run the two steps locally and keep the outputs in a private E2B
     Volume.
  2. **A private repository** (the user's own fork, on their own GitHub account) running the
     runner's workflows.
     - Set artifact retention to 1 day.
     - Download the artifacts into the private Volume, then delete the run.
  3. **A public-repo workflow that never uploads anything.** It builds and immediately pushes the
     result, encrypted to a user-supplied key (age), to the user's private storage.
     - The logs stay public, so the job must print nothing derived from the DDI.
     - This is fragile: one misstep publishes Apple files. Not recommended.
  4. **appium's prebuilt WDA.** It is not a drop-in (docs/VPHONE-WDA.md), and the DDI is still
     needed.

## 13. What macbox now has, and what it still lacks

Added by this work:

- **`crates/macbox-vphone/src/prep.rs`** (15 tests):
  - Pure `run_checks` over probed facts: vresearch101 present, vsock device matching the config,
    `/dev/shm` ≥ guest RAM, `max_map_count`, a Vulkan ICD.
  - The vsock hint follows what the host and binary can do. On E2B with the pinned fork it says
    vphoned is unreachable, and it gives the modprobe hint only where modules load.
  - A warning when `VK_DRIVER_FILES` is unset, because the system Mesa would be used.
  - Pure `create_checks`: kernel modules, vhci_hcd, apfs, FUSE.
  - `validate_ipsw`: refuses URLs, compares sizes with the tested pair, flags a swapped pair.
  - `create_plan` + `plan_script`: the CREATE-ON-LINUX §1-6 commands, shell-quoted, local paths
    only.
  - `detect`: the impure probe.
- **`macbox vphone check | create | boot`** (CLI parse test in `cli.rs`).
- **A "vphone: run / create" section in `macbox doctor`.** It is informational and does not change
  doctor's exit code.

Still missing (needs Apple files or more engineering):

- The vsock transport for E2B (§3). This is the critical path.
- Any measurement of a real iOS boot, its timings or interaction. All of §5.2 stays an estimate
  until `scripts/first-iphone-test.sh` runs with the user's IPSWs.
- Embedding reims-vgpu's window in the Simulator window (§9, step 6).
- A time re-sync after a snapshot resume (§10).
- KVM: nothing new beyond research/kvm-port.

## 14. Test plan for the day the IPSWs arrive

`scripts/first-iphone-test.sh` prints one `TIMING` or `RESULT` line per step.

1. **`create IOS CLOUDOS`**, on a Linux host that can load modules:
   - `macbox vphone check`, then `macbox vphone create` (plan and validation);
   - run the generated plan section by section (never `create-vm.sh`, which downloads the cloudOS);
   - record the bundle's apparent and real size.
2. **`boot VM`**, after packing and uploading privately, in E2B on the `macbox-vphone` template:
   - remount `/dev/shm`, set `max_map_count`, create the `Disk.qcow2` overlay, run with lavapipe
     26.0.8;
   - record QEMU start → first non-black QMP frame (this works without vsock) → vphoned health →
     unlocked;
   - in E2B, expect the vphoned stages to time out until §3 is fixed, and record that as the result;
   - repeat on a host with `/dev/vhost-vsock` (any cloud VM) with `VSOCK=vhost` for the full path.
3. **`drive VM`**:
   - `macbox status`, `screenshot`, `tap`, `button`, `launch` and `swipe`;
   - `macbox view`, checking `/frame` and `/embed`;
   - `macbox bench --scenario launch --scenario tap-latency`.
4. **Snapshot:**
   - `createSnapshot` of the booted sandbox, then `Sandbox.create` from it;
   - time resume → first frame, and resume → vphoned health;
   - check the guest's time after the resume.
5. **Compare** the results with §8's thresholds, and replace §5.2's estimates with the
   measurements.

## 15. Files

- `research/real-iphone/REPORT.md` (this file).
- `research/real-iphone/scripts/build-vphone-qemu.sh`, `deps-ubuntu.txt`, `build-lavapipe.sh`.
- `research/real-iphone/scripts/tcg-bench.py`, `guest/init.c`, `guest/make-guest.sh`.
- `research/real-iphone/scripts/vsock-user-test.py`, `sbx-phase2.sh`, `sbx-phase3.sh` (the E2B
  runs).
- `research/real-iphone/scripts/first-iphone-test.sh`.
- `crates/macbox-vphone/src/prep.rs`, `crates/macbox-vphone/src/lib.rs`,
  `crates/macbox-cli/src/cli.rs`, `crates/macbox-cli/src/commands.rs`.

The E2B drivers (API key handling, sandbox lifecycle) are private and not in the repo.
