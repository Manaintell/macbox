# Design: ARM64 KVM in macbox-vphone, plus macbox-bench / `macbox bench`

Status: implementation-ready design. No files were modified.

Path abbreviations used in citations:
- `S` = `/private/tmp/claude-501/s/289008262194/scratchpad/src`
- `VL` = `S/YahiaAngelo_vphone-linux`
- `VR` = `S/sarut0bi_vphone-ios-runner`
- `P` = `VL/kvm/linux-aurora-kvm/0001-kvm-arm64-userspace-exits-for-apple-guests.patch`
- `R` = `/Users/krishnabenna/mac-template`

Assumptions that are not verified are marked **[UNVERIFIED]**.

---

## 0. Facts this design depends on (re-checked in this session)

**What macbox has today**
- `Accel { Tcg, Kvm }` and `VphoneConfig { memory_mb: u32, cpus: u32, accel, tb_size_mb, vsock: VsockMode (default Uds), snapshot: Some("macbox-ready"), ... }`, with defaults of 4096 MB, 4 CPUs and Tcg (`R/crates/macbox-core/src/config.rs:68-76, 78-138`).
- `launch_env` maps `accel` to `ACCEL=tcg|kvm` and always sets `TB_SIZE` (`R/crates/macbox-vphone/src/launcher.rs:43-66`). Tests that assert this: `launcher.rs:133, 142-147` and `backend.rs:503-513`.
- `macbox doctor` calls only `macbox_build::doctor` (`R/crates/macbox-cli/src/commands.rs:230-259`). `Check { name, ok, detail, hint }` has private constructors (`R/crates/macbox-build/src/doctor.rs:18-48`).
- CLI backends are `Vphone | Sim | SimSsh` (`R/crates/macbox-cli/src/cli.rs:31-40`). The simctl backend names itself `local-sim` or `remote-sim` (`R/crates/macbox-remote/src/backend.rs:88-92`). **There is no "mac-host" backend.** §2 defines it as a bench-only host executor.
- `VphonedClient` has `health`, `rpc`, `upload`, `install_ipa`, `launch`, `screenshot`, `unlock` and `shutdown`. `Qmp` has `execute`, `savevm`, `loadvm`, `screendump`, `tap_px` and `home` (`R/crates/macbox-vphone/src/vphoned.rs:498-689`, `qmp.rs:152-290`).
- macbox's own docs say `savevm`/`loadvm` is unverified and expected to fail on vphone (`R/docs/ARCHITECTURE.md:131-140`, `R/docs/ROADMAP.md:14-20`).

**KVM kernel interface**
- The patch adds capabilities 253-258 (`P:1472-1477`). Capabilities 253-257 return 1 from `kvm_vm_ioctl_check_extension` (`P:433-451`). `KVM_CAP_ARM_APPLE_FAST` returns `KVM_ARM_APPLE_FAST_VERSION`, which is 2 (`P:100-104, 417-419`). The ioctl is `KVM_ARM_SET_WRITE_PROTECT _IOW(KVMIO,0xd6,…)` (`P:1485`).
- kvm-exits-test opens `/dev/kvm` O_RDWR, runs `KVM_CREATE_VM`, then runs `KVM_CHECK_EXTENSION` **on the VM fd** for 253-257. On a miss it prints "this kernel lacks the vphone KVM patch; boot linux-aurora-kvm". It reads `sysconf(_SC_PAGESIZE)` (`VL/kvm/kvm-exits-test.c:72-101`).
- QEMU refuses a fast-path version mismatch with "KVM: the host kernel's fast-path layout is version 0, this QEMU needs 2: rebuild linux-aurora-kvm ...". `VR_NO_FAST=1` overrides this and is for debugging only (`VL/docs/KVM.md:60-70`).

**run-vphone.sh behaviour**
- `ACCEL=kvm` gives `-accel kvm,kernel-irqchip=off`. Otherwise it uses `tcg,tb-size=${TB_SIZE:-2048}`. The defaults are SMP=8 and MEM=8G, and `-smp SMP,maxcpus=SMP+1` (`VL/run-vphone.sh:27-28, 44-50, 63`).
- When `getconf PAGESIZE` ≥ 16384, guest RAM is a sealed memfd. Otherwise it is a `/dev/shm` file with a free-space check (`VL/run-vphone.sh:113-128`).
- The script exports **`VPHONE_TARGET_PAGE_BITS=${…:-14}` unconditionally** (`VL/run-vphone.sh:164-167`).

**Hosts KVM has run on**
- Apple M1 Pro (16 KiB pages, 16 GB) is the only host shown working. The recommended setting is `ACCEL=kvm SMP=6 MEM=6G … VSOCK=vhost`, with SMP=6 out of 8 cores and at least 16 GB of host RAM (`VL/docs/KVM.md:3-16, 110-116`).
- Google Axion (Neoverse V2, 4 KiB pages) was also tried:
  - The patch applied and booted, and kvm-exits-test passed 26/27; the one failure assumes 16 KiB pages.
  - QEMU needs `VPHONE_TARGET_PAGE_BITS=12` on a 4 KiB host, otherwise `kvm_init` asserts.
  - iOS reached launchd, then hit a SEP panic because `CNTFRQ_EL0` is 1 GHz, not 24 MHz.
  - The fix is a local, unpushed QEMU branch, and "KVM itself stays untested past launchd".
  - Sources: `VR/docs/04-measurements.md:276-287, 304-306, 314`.

**Known KVM limitations**
- No guest reboot (QEMU must restart), gdb watchpoints don't fire, and vphoned stops answering on about 1 boot in 15-20 (`VL/docs/KVM.md:129-141`).
- Benchmarks should run on AC power; on battery the Mac is about 40% slower (`VL/docs/KVM.md:223-235`).

---

## 1. ARM64 KVM support in macbox-vphone

### 1.1 What "usable" means

Having the capabilities is **not enough**: Axion passed the capability checks and still panicked (`VR/docs/04-measurements.md:281-287`). Detection therefore yields three tiers:

| Tier | Condition (all must hold) | `auto` picks | `accel="kvm"` |
|---|---|---|---|
| `Supported` | Linux + aarch64; `/dev/kvm` opens O_RDWR; `KVM_CREATE_VM` succeeds; caps 253-257 > 0 on the VM fd; cap 258 == 2; page size == 16384; host counter == 24 MHz **or** Apple CPU (MIDR implementer 0x61) | KVM | runs |
| `Experimental` | As above, but page size ≠ 16384 and/or counter ≠ 24 MHz (the Axion/Graviton/Ampere class) | TCG, and logs why | hard error unless `kvm_experimental = true` |
| `Unavailable` | Anything else: not aarch64, no `/dev/kvm`, EACCES, stock kernel, cap 258 ≠ 2 | TCG, and logs why | hard error |

Two rules follow from the table:
- `accel = "kvm"` never falls back silently. Only `auto` falls back.
- Supported currently means "M1-class Apple Silicon on Asahi/Omarchy-M with linux-aurora-kvm" (`VL/docs/KVM.md:13-14`). The tier is derived from facts and never from a hard-coded model list.

### 1.2 Types (`macbox-core/src/config.rs`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Accel {
    /// KVM when the host probe says Supported, else TCG (reason logged + in `status`).
    #[default] Auto,
    Tcg,
    /// Require KVM. Error if the probe is not Supported (or Experimental with kvm_experimental=true).
    Kvm,
}

pub struct VphoneConfig {
    // ...existing...
    /// None = per-accel recommendation (TCG: 4096 / 4; KVM: see 1.5).
    pub memory_mb: Option<u32>,
    pub cpus: Option<u32>,
    /// Allow accel="kvm" on Experimental hosts (4K pages / non-24MHz counter). Off by default.
    pub kvm_experimental: bool,
    /// Export VR_NO_FAST=1 (debug only, much slower; VL/docs/KVM.md:68-70). Off by default.
    pub kvm_no_fast: bool,
    // tb_size_mb stays; ignored (and not exported) under KVM.
}
```

**Compatibility.** Changing `memory_mb` and `cpus` from `u32` to `Option<u32>` keeps TOML compatible: a value that is present becomes `Some`. Code that reads the fields directly must change, and so must the tests at `launcher.rs:103-147` and `backend.rs:503-513`.

**Rule.** An explicit user value always wins. KVM recommendations apply only when the value is `None`.

**Default.** Change `accel` to `Auto`. This is safe because `Auto` resolves to TCG anywhere but a Supported host, and a Supported host requires a kernel the user deliberately installed. `scripts/vphone-setup.sh:238`, which prints `accel = "tcg"`, should print `accel = "auto"`.

### 1.3 Host probe (new module `macbox-vphone/src/kvm_probe.rs`)

```rust
pub const KVM_CAP_ARM_HVC_TO_USER: u64 = 253;          // P:1472
pub const KVM_CAP_ARM_IMPDEF_SYSREG_TO_USER: u64 = 254;
pub const KVM_CAP_ARM_FAULT_TO_USER: u64 = 255;
pub const KVM_CAP_ARM_TIMER_TO_USER: u64 = 256;
pub const KVM_CAP_ARM_GIC_SYSREG_TO_USER: u64 = 257;
pub const KVM_CAP_ARM_APPLE_FAST: u64 = 258;           // P:1477
pub const APPLE_FAST_VERSION_REQUIRED: i32 = 2;        // P:104
pub const APPLE_TIMEBASE_HZ: u64 = 24_000_000;         // VR/docs/04-measurements.md:285

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HostFacts {
    pub os: String,                    // std::env::consts::OS
    pub arch: String,                  // std::env::consts::ARCH
    pub kernel_release: Option<String>,// uname -r (expect "...-kvm-ARCH", VL/docs/KVM.md:50-51)
    pub page_size: Option<u64>,        // sysconf(_SC_PAGESIZE) (== `getconf PAGESIZE`)
    pub dev_kvm: DevKvm,
    pub caps: Option<KvmCaps>,         // None if VM could not be created
    pub cntfrq_hz: Option<u64>,        // see below
    pub midr_implementer: Option<u8>,  // 0x61 = Apple [UNVERIFIED path, see below]
    pub host_cpus: u32,
    pub host_mem_mb: u64,              // /proc/meminfo MemTotal
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum DevKvm { Missing, PermissionDenied, Openable, OtherError(String) }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KvmCaps { pub hvc: i32, pub impdef: i32, pub fault: i32, pub timer: i32, pub gic_sysreg: i32, pub apple_fast: i32 }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum KvmTier { Supported, Experimental(Vec<String>), Unavailable(Vec<String>) }

/// Gather facts. Never fails; non-Linux/non-aarch64 short-circuits to minimal facts.
pub fn probe_host() -> HostFacts;
/// Pure: classify facts (unit-testable with fabricated HostFacts, like doctor_in).
pub fn classify(f: &HostFacts) -> KvmTier;
```

**How the probe works.** It uses `libc`, which is already a dependency (`R/crates/macbox-vphone/Cargo.toml`), and is `#[cfg(all(target_os="linux", target_arch="aarch64"))]`. Other targets get a stub that returns `Unavailable(["not an arm64 Linux host"])`. That matters because the dev machine is darwin.
1. `open("/dev/kvm", O_RDWR|O_CLOEXEC)`. Map ENOENT to `Missing` and EACCES to `PermissionDenied`.
2. `ioctl(kvm, KVM_CREATE_VM, 0)`.
3. `ioctl(vm, KVM_CHECK_EXTENSION, cap)` for 253..=258.
4. Close both fds.
- This mirrors `kvm-exits-test.c:83-92`, but **does not** call `KVM_ENABLE_CAP`. It only reads, so a probe is side-effect free.
- Ioctl numbers come from upstream `include/uapi/linux/kvm.h`: `KVMIO=0xAE`, `KVM_CREATE_VM=_IO(KVMIO,0x01)`, `KVM_CHECK_EXTENSION=_IO(KVMIO,0x03)`. **[UNVERIFIED in this session: no header was read]**
- `page_size` comes from `sysconf(_SC_PAGESIZE)`, which is what `getconf PAGESIZE` reports. run-vphone.sh branches on the latter (`VL/run-vphone.sh:116`).

**Reading the counter frequency.** `cntfrq_hz` is read with `mrs x0, cntfrq_el0` in inline asm. **[UNVERIFIED that EL0 can read CNTFRQ_EL0 on every target kernel; Linux normally enables EL0 counter access.]** If it can't be read, the field stays `None` and `classify` uses MIDR.

**Reading MIDR.** `midr_implementer` comes from `/sys/devices/system/cpu/cpu0/regs/identification/midr_el1`, bits [31:24]. **[UNVERIFIED path and availability on Asahi.]**

**Classification rule.** If both the counter frequency and MIDR are unknown, the host counts as Experimental("cannot confirm 24 MHz timebase").

**The probe does not check that QEMU itself supports KVM.** That is a separate doctor check (§1.6).

### 1.4 Resolution (pure, testable)

```rust
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResolvedVphone {
    pub accel: ResolvedAccel,             // Tcg | Kvm (never Auto)
    pub memory_mb: u32, pub cpus: u32,
    pub target_page_bits: Option<u8>,     // Some(12) on <16K hosts under KVM
    pub reason: String,                   // e.g. "auto: kvm (Supported)" / "auto: tcg (caps missing: 253..258)"
    pub warnings: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)] pub enum ResolvedAccel { Tcg, Kvm }

pub fn resolve(cfg: &VphoneConfig, facts: &HostFacts) -> Result<ResolvedVphone, KvmError>;
```

- `launch_env(cfg)` becomes `launch_env(cfg: &VphoneConfig, r: &ResolvedVphone)` and stays pure.
- `VphoneBackend::boot` calls `probe_host()` once and caches the result in the backend (`OnceCell`). `status()` reports `reason`.

### 1.5 Launcher changes (`launcher.rs`)

| env | TCG (unchanged) | KVM |
|---|---|---|
| `ACCEL` | `tcg` | `kvm` (`VL/run-vphone.sh:44-47`) |
| `TB_SIZE` | `tb_size_mb` | **not exported**; it only matters for TCG |
| `MEM` | `memory_mb` or 4096 | `memory_mb` or **6144** (`VL/docs/KVM.md:110-116`) |
| `SMP` | `cpus` or 4 | `cpus` or **min(6, host_cpus − 2)**, floor 1. The doc's rationale is to leave 2 cores for QEMU and the GPU (`VL/docs/KVM.md:110-116`). The formula generalises that **[my extrapolation]**. |
| `VPHONE_TARGET_PAGE_BITS` | not set (script default 14) | `12` when `page_size < 16384` (Experimental only), because run-vphone.sh defaults to 14 and QEMU asserts on 4K hosts (`VL/run-vphone.sh:167`; `VR/docs/04-measurements.md:283`). Otherwise not set. |
| `VR_NO_FAST` | — | `1` only if `kvm_no_fast` |

**Pre-launch guards under KVM** (each is an error, worded in §1.7):
- Host RAM must be ≥ MEM + 4096 MB, for the guest plus about 4 GB of GPU stack (`VL/docs/KVM.md:15-16`). This is a warning when `gfx=false` **[the 4 GB figure is for GFX=1 per the doc]**.
- `vsock` mode must be one the KVM QEMU supports (doctor §1.6). The documented KVM command uses `VSOCK=vhost` (`VL/docs/KVM.md:110`). Whether the `vphone-kvm` QEMU branch also has `virtio-vsock-uds-pci` is unknown.
- **Snapshots.** Skip `-loadvm` when the snapshot was not made under the same accel and QEMU binary.
  - Record a sidecar `vm_dir/macbox-snapshots.json` of the form `{ "<name>": { "accel": "tcg|kvm", "qemu_sha256": "…", "created": "…" } }`, written by whatever creates snapshots.
  - If the sidecar is missing or does not match, boot cold and add a warning.
  - Whether loadvm works across accels, or under KVM at all, is unknown. `savevm` itself is unverified on vphone (`R/docs/ARCHITECTURE.md:131-140`).
- **No guest reboot under KVM** (`VL/docs/KVM.md:129-141`). Any "reboot" path must kill and respawn QEMU, which `boot` already does. Never send a guest restart RPC under KVM.

### 1.6 Doctor (new `macbox_vphone::doctor`)

**Plumbing**
- Make `Check::ok` and `Check::fail` `pub`, or move `Check` to `macbox-core` and re-export it from macbox-build.
- Add `pub async fn doctor_vphone(cfg: &VphoneConfig, facts: &HostFacts) -> Vec<Check>`.
- `commands.rs::doctor` concatenates `macbox_build::doctor` with `doctor_vphone(&cfg.vphone, &probe_host())`.
- Facts are injected, so tests run on darwin.

**Checks.** Each has a name, detail and hint. Checks named `(optional)` never fail, which keeps the existing convention (`doctor.rs:18-21`). KVM checks are optional unless `accel = "kvm"`.

| name | detail source | hint on fail |
|---|---|---|
| `kvm: host arch (optional)` | `arch`, `os` | "KVM needs an arm64 Linux host. On x86_64 macbox uses TCG. That is expected." |
| `kvm: /dev/kvm` | `DevKvm` | Missing: "No /dev/kvm. This host has no KVM, or this is a VM without nested virtualization. Graviton needs `.metal` instances. Hetzner Cloud has no nested virtualization." PermissionDenied: "Add your user to group `kvm` (or a uaccess ACL), then log in again (`VL/docs/KVM.md:50`)." |
| `kvm: vphone kernel patch` | caps 253-257 | "Stock kernel. Boot `linux-aurora-kvm`: `cd kvm/linux-aurora-kvm && makepkg -s && sudo pacman -U linux-aurora-kvm-7*.pkg.tar.*`, then pick it in Limine. Expect `uname -r` to be `7.2.11-16-1-kvm-ARCH` (`VL/docs/KVM.md:32-51`). Verify with `kvm-exits-test`." |
| `kvm: fast-path layout` | cap 258 value | "Kernel layout is version N, but this macbox and QEMU expect 2. Rebuild the kernel (`makepkg -ef`) and the QEMU `vphone-kvm` build together (`VL/docs/KVM.md:60-70`)." |
| `kvm: page size` | `page_size` | If 4096: "Only 16 KiB-page hosts are proven. On 4 KiB hosts macbox sets `VPHONE_TARGET_PAGE_BITS=12`, which is experimental (`VR/docs/04-measurements.md:283`)." |
| `kvm: timebase` | `cntfrq_hz`, MIDR | If ≠ 24 MHz: "The host counter is X Hz, and iOS's SEP checks for 24 MHz. It panics at launchd (seen on Axion). The fix is an unpushed QEMU branch `vphone-kvm-timebase` (`VR/docs/04-measurements.md:285-306`). Use TCG." |
| `kvm: tier` | `classify()` | Summary. For Experimental: "Set `kvm_experimental = true` only for R&D. No iOS boot past launchd has been shown on non-Apple arm64." |
| `qemu: accel kvm` | `<qemu> -accel help` contains `kvm` **[QEMU flag is standard; output format UNVERIFIED for this fork]** | "This QEMU was built without KVM. Build vphone-linux's `vphone-kvm` submodule branch (`VL/.gitmodules:5-7`)." |
| `qemu: vsock-uds device` | `<qemu> -device help` contains `virtio-vsock-uds-pci` | "Set `vsock = \"vhost\"` (the documented KVM setup) or use a QEMU that has the vsock-uds device." |
| `kvm: host RAM` | MemTotal vs MEM+4G | "Under KVM each VM needs MEM plus about 4 GB of GPU stack. On a 16 GB M1 Pro run one VM at MEM=6G (`VL/docs/KVM.md:15-16`)." |
| `kvm: udmabuf (optional)` | `/dev/udmabuf` rw | "Asahi GPU path: give the user rw access on `/dev/udmabuf` and raise udmabuf limits through `/etc/tmpfiles.d` (`VL/docs/KVM.md:72-103`)." |
| `kvm: power (optional)` | `/sys/class/power_supply/*/online` **[UNVERIFIED path]** | "On battery the guest runs about 40% slower (`VL/docs/KVM.md:223-235`)." |

**Which hosts the hints name** (taken from the arm64-kvm-hosts report; never presented as working):
- Supported: M1 (and "M2 in principle") Macs on Asahi/Omarchy-M with linux-aurora-kvm.
- Experimental R&D: a Graviton3+ `.metal` instance such as c7g.metal, which has PAuth in QEMU's V1 model.
- Hinted as not worth trying: Graviton2 and Ampere Altra (N1 has no PAuth in QEMU's model).
- Named as having no `/dev/kvm`: non-metal EC2 Graviton, Hetzner CAX, and Cloudflare Containers.

### 1.7 Errors (`macbox-core::Error::Config` or a new `Error::Kvm(KvmError)`)

```rust
#[derive(Debug, thiserror::Error)]
pub enum KvmError {
    #[error("accel = \"kvm\" but this host is not arm64 Linux ({os}/{arch}); use accel = \"auto\" or \"tcg\"")]
    WrongHost { os: String, arch: String },
    #[error("accel = \"kvm\" but /dev/kvm is {0:?}; run `macbox doctor`")]
    DevKvm(DevKvm),
    #[error("accel = \"kvm\" but the kernel lacks the vphone KVM patch (caps 253-257); boot linux-aurora-kvm")]
    NoPatch,
    #[error("kernel fast-path layout is version {got}, need {APPLE_FAST_VERSION_REQUIRED}; rebuild kernel and QEMU together")]
    FastVersion { got: i32 },
    #[error("accel = \"kvm\" on an experimental host ({0}); set kvm_experimental = true to try anyway")]
    Experimental(String),
    #[error("KVM guest needs {need_mb} MB host RAM (MEM + ~4 GB GPU), host has {have_mb} MB")]
    Memory { need_mb: u64, have_mb: u64 },
}
```

The CLI exit hints (`R/crates/macbox-cli/src/exit.rs`) map every `KvmError` to "run `macbox doctor`".

### 1.8 Tests

- **`classify` table tests** with fabricated `HostFacts`:
  - M1 tuple → Supported;
  - Axion tuple (4K, 1 GHz, caps ok) → Experimental;
  - x86 → Unavailable;
  - caps with `apple_fast = 0` → Unavailable naming "layout version 0".
- **`resolve` tests:**
  - explicit `cpus` wins;
  - KVM leaves `TB_SIZE` out;
  - `VPHONE_TARGET_PAGE_BITS=12` only on 4K + Experimental.
- **Existing tests to update:** `launcher.rs:133, 142-147` and `backend.rs:503-513`.
- **Real-host test** gated by `#[ignore]` and `MACBOX_KVM_HOST=1`: `probe_host()` returns Supported.

---

## 2. Crate `macbox-bench` and `macbox bench`

### 2.1 Targets

| Target id | Construction | Notes |
|---|---|---|
| `vphone-tcg` | `VphoneBackend` with `accel` forced to `Tcg` | |
| `vphone-kvm` | `VphoneBackend` with `accel` forced to `Kvm` | Fails fast with a `KvmError` unless the tier is Supported, or Experimental with `--kvm-experimental` |
| `simctl-local` | `SimctlBackend`, local runner (`local-sim`) | macOS host only |
| `simctl-ssh` | `SimctlBackend::ssh(cfg.remote)` (`remote-sim`) | Includes SSH transport cost; the `transport_rtt` scenario measures it |
| `mac-host` | **New bench-only `HostExecutor`**, not a `DeviceBackend` | Runs host-native scenarios (build, guestbench) on macOS, local or over SSH. Follows tart's `local` executor pattern (`S/tart/benchmark/README.md:16`; `internal/executor/initializer.go:18-50`). |

**A fair TCG-vs-KVM comparison** means running `vphone-tcg` and `vphone-kvm` on the **same Supported host** in the same session, with interleaved runs. No such comparison has been published (vphone-kvm report; TCG data is i7-14700K, KVM data is M1 Pro: `VL/README.md:103-118`, `VL/examples/PerfTest/README.md:42-66`).

### 2.2 Driver interface

`DeviceBackend` has no snapshot, host-pid, guest-exec or frame source, so the bench adds an extension trait:

```rust
#[async_trait]
pub trait BenchDriver: Send + Sync {
    fn target(&self) -> TargetId;
    fn device(&self) -> Option<&dyn macbox_core::DeviceBackend>;   // None for mac-host
    fn supports(&self, s: Scenario) -> Support;                    // static matrix + runtime gates
    /// Bring to a defined state before each measured run (hyperfine --prepare analogue).
    async fn prepare(&self, s: Scenario, state: PrepState) -> anyhow::Result<()>;
    async fn cold_boot(&self, marks: &mut PhaseMarks) -> anyhow::Result<()>;
    async fn restore(&self, marks: &mut PhaseMarks) -> anyhow::Result<()>;   // NotRunnable until a mechanism exists
    async fn grab_frame(&self) -> anyhow::Result<Frame>;           // fastest raw screen source
    async fn guest_exec(&self, bin: &Path, args: &[String]) -> anyhow::Result<String>;
    fn host_pid(&self) -> Option<u32>;                             // QEMU pid (vphone only)
    async fn shutdown(&self) -> anyhow::Result<()>;
}
pub enum Support { Yes, NotRunnable(String) }
pub enum PrepState { ColdBoot, WarmApp, ColdApp, CleanBuild, IncrementalBuild, None }
pub struct Frame { pub gray_129x280: Vec<u8>, pub source: FrameSource, pub capture_ms: f64 }
pub enum FrameSource { QmpPpm, VphonedJpeg, SimctlPng, WdaPng }
pub struct PhaseMarks(pub Vec<(String, std::time::Instant)>);
```

The vphone driver implements these as follows:
- `grab_frame` uses `Qmp::screendump` in PPM format. tap-latency picked PPM because PNG compression on QEMU's main thread stalls vCPUs (`VL/tools/tap-latency.py:2-6`).
- `guest_exec` uses `VphonedClient::upload` plus `rpc("services.load", …)`, following guestbench's launchd one-shot (`VL/tools/guestbench/run.py:74-129`).
- `host_pid` comes from the spawned child.

The simctl driver's `grab_frame` uses `DeviceBackend::screenshot` (simctl PNG). **[simctl screenshot latency has not been measured]**

### 2.3 Scenarios and how each is measured

All timers use `std::time::Instant` (monotonic, ns), never `date +%s`. Each sample stores `resolution_ms`: the poll interval plus the measured cost of one probe.

| Scenario | Start → stop | Method | Default W/N | Runnable on |
|---|---|---|---|---|
| `boot_cold` | spawn → `qemu_spawned`, `vphoned_health` (first `/v1/health` OK), `unlocked` (`unlock()` true), optional `wda_ready` (WDA `/status` 200) | Poll health every 250 ms with a 1 s connect timeout. Prepare: kill QEMU, recreate the `Disk.qcow2` overlay, fresh empty `HOME` for cold shader caches (`VR/perf/bench.sh:7-8, 24-26`). The phases mirror `timings.json` (`VR/ci/vphone-ci-run.sh:42-51`). | 0 / 5 (TCG boots take minutes: `VL/docs/PERFORMANCE.md:135-178`) | vphone-*. simctl: `simctl shutdown` then `boot` until `bootstatus` **[UNVERIFIED: no source read]** |
| `restore` | spawn/restore → `vphoned_health` → `unlocked` | Wall clock, following WSM's restore timing (`S/HemantKArya_WSM/src/suspend_resume.py:31-60`) | 1 / 10 | `NotRunnable("no verified snapshot mechanism")` until CRIU or loadvm lands (`R/docs/ROADMAP.md:14-20`) |
| `install` | `install()` call → return | `DeviceBackend::install` on a pinned fixture .ipa (`examples/hello-ios`) in ms. Prepare: uninstall. Mirrors jobapp's `install_s`, but in ms (`VR/perf/c48/jobapp.sh:17-23`). | 1 / 10 | all device targets |
| `launch_cold` / `launch_warm` | `launch()` sent → `first_change`, `settled` | Grab frames back to back. First change: sum of grayscale-diff histogram bins ≥20 > 2000 at 129×280. Settled: two frames 500 ms apart differ by < 300 (`VL/tools/tap-latency.py:43-91`; `switch-latency.sh:8-33`). Also record the RPC return time. Cold: first launch after `boot_cold`, so N=1 per boot and boots repeat. Warm: terminate, then relaunch. This mirrors Android TTID/TTFD. | cold 0/5, warm 1/10 | all device targets. Thresholds must be calibrated per `FrameSource` (§2.4). |
| `tap_to_photon` | `tap()` → `first_change` | Same diff. Tap a fixed point on the Home screen (e.g. an app icon), then Home and wait to settle between runs. | 2 / 20 | all device targets |
| `screenshot` | each `DeviceBackend::screenshot()` | K=30 back-to-back calls. Report the per-call distribution and captures/s. | 3 / 30 | all device targets |
| `guest_cpu` | guestbench per phase | guestbench.c with fixed seeds (`VL/tools/guestbench/guestbench.c:1-10`): one discarded warmup, N runs, per-phase values, `busy=` recorded (`run.py:131-147`). mac-host: native build **[the Simulator build of guestbench is UNVERIFIED]**. | 1 / 10 | vphone-*, mac-host; simctl via `simctl spawn` **[UNVERIFIED]** |
| `host_idle` | 30 s window after `unlocked` | CPU: diff `/proc/<pid>/task/*/stat` utime+stime over 30 s. A thread whose name contains `TCG` **or** `KVM` counts as vCPU; the original cpu-split counted `TCG` only (`VR/perf/cpu-split.py:54`; upstream KVM thread name "CPU %d/KVM"). This needs `-name vphone,debug-threads=on` in `extra_qemu_args`; run-vphone.sh does not set it (grep found none). Memory: `VmRSS`, `VmHWM`, `RssAnon`, `RssShmem` from `/proc/<pid>/status` and `Pss` from `smaps_rollup` (kernel proc docs). Under memfd/shm, guest RAM counts in RssShmem. | 0 / 5 | vphone-* only. simctl: NotRunnable("no RSS method researched") |
| `build_clean` / `build_incr` | command spawn → exit | The same pinned fixture. Linux: `xtool dev build -c debug`. Mac: `swift build` or xcodebuild **[command choice TBD]**. Prepare clean: `rm -rf .build xtool`. Incremental: touch one source file (`R/docs/research/xtool.md`; hyperfine `--prepare`). | 1 / 10 | Linux sandbox host, mac-host |
| `transport_rtt` | `ssh host true` | Baseline to subtract or interpret for `simctl-ssh` | 2 / 20 | simctl-ssh, mac-host over SSH |

Parallel throughput (par48-style jobs/h, `VR/perf/c48/par48.sh:6-10`) is out of v1 scope and is listed as a v2 scenario `throughput_n`.

### 2.4 Calibration

Before any latency scenario, take 20 frames of a static screen. Compute the noise floor as the max diff over those frames. If it exceeds 50% of the first-change threshold (2000), set `threshold = max(2000, 3 × floor)` and store it in the run record. JPEG sources and the Simulator may have a higher noise floor; this is an open item in the bench-methods report.

### 2.5 Statistics (`macbox_bench::stats`)

```rust
pub struct Summary {
    pub n: usize, pub mean: f64, pub stddev: f64 /* sample, n-1 */, pub median: f64,
    pub min: f64, pub max: f64, pub p95: Option<f64> /* nearest-rank, only if n >= 20 */,
    pub mad: f64, pub outliers: Vec<usize> /* indices */,
    pub median_ci95: Option<(f64, f64)>,  // percentile bootstrap, 2000 resamples, fixed seed; n >= 10
    pub max_resolution_ms: f64,
}
pub fn summarize(samples_ms: &[f64], resolutions_ms: &[f64]) -> Summary;
```

- **Outliers.** Use a robust z-score, `z = (x − median) / (1.4826 · MAD)`, and flag `|z| > 10`. This is meant to match hyperfine's modified-Z rule as the bench-methods report describes it (`hyperfine src/outlier_detection.rs:1-11`). **[Check the exact constant against that file when implementing.]** Outliers are flagged, never dropped.
- **Warnings**, emitted into the result:
  - more than 10% of runs are outliers;
  - `stddev/mean > 0.2`;
  - median < 3 × `max_resolution_ms` (the result is quantization-limited);
  - host loadavg(1m) at the start of a run > 0.5 × host_cpus.
- **p95 and the CI are my own additions**, not hyperfine's.
- **Ratios between targets** are computed only when `host.fingerprint_id` matches. Otherwise the cell is `"cross-host: not compared"`. The same-host ratio is median_a / median_b, with both medians' CIs shown. No significance test in v1.
- **Run order.** Interleave targets per iteration (A1 B1 A2 B2 …) to spread drift. On one host, vphone targets run sequentially, never concurrently.

### 2.6 Result JSON (`results.json`, `schema_version: 1`)

```rust
#[derive(Serialize, Deserialize)]
pub struct BenchResults {
    pub schema_version: u32,              // 1
    pub suite_id: String,                 // uuid
    pub started_at: String, pub finished_at: String,  // RFC 3339
    pub macbox: Versions,                 // macbox git sha/dirty, version
    pub host: HostFingerprint,
    pub options: RunOptions,              // CLI flags as given (N, W, seed, scenarios, targets)
    pub targets: Vec<TargetInfo>,
    pub results: Vec<ScenarioResult>,
}
pub struct HostFingerprint {
    pub fingerprint_id: String,           // sha256 of (cpu model, cores, mem, kernel, page size, hostname-hash)
    pub os: String, pub kernel_release: String, pub arch: String,
    pub cpu_model: String,                // /proc/cpuinfo or sysctl machdep.cpu.brand_string
    pub cpus: u32, pub mem_mb: u64, pub page_size: u64,
    pub cntfrq_hz: Option<u64>, pub kvm_tier: Option<KvmTier>,
    pub power: PowerSource,               // Ac | Battery | Unknown
    pub instance_type: Option<String>,    // user-supplied --instance-type (e.g. "c7g.metal")
    pub loadavg_start: [f64; 3],
}
pub struct TargetInfo {
    pub id: TargetId, pub support: BTreeMap<Scenario, Support>,
    pub config: serde_json::Value,        // ResolvedVphone / RemoteConfig minus secrets (no identity_file path)
    pub versions: BTreeMap<String, String>,  // qemu_sha256, vphone_dir git sha, ios_version, xcode/simruntime, kernel
}
pub struct ScenarioResult {
    pub scenario: Scenario, pub target: TargetId, pub metric: String, // e.g. "vphoned_health_ms"
    pub status: RunStatus,                // Ok | NotRunnable{reason} | Failed{error}
    pub warmup: usize,
    pub runs: Vec<RunRecord>,
    pub summary: Option<Summary>,
    pub warnings: Vec<String>,
}
pub struct RunRecord {
    pub i: usize, pub value_ms: f64, pub resolution_ms: f64,
    pub phases_ms: BTreeMap<String, f64>, // offsets from start
    pub cache_state: String,              // "cold" | "warm" | "n/a"
    pub host_loadavg_1m: f64, pub guest_busy: Option<f64>,
    pub extra: serde_json::Value,         // e.g. RSS fields, diff threshold, frame source
    pub exit_ok: bool,
}
```

A JSON Schema file at `crates/macbox-bench/schema/results.v1.json` is generated with `schemars` **[new dependency, optional]**. `--json` on stdout prints the same document.

### 2.7 Markdown report (`results.md`, rendered from JSON only)

The report has five parts:
1. A header: host fingerprint, power, versions, date, N/W, and the commit for each target.
2. Per scenario, a table with columns `target | n | median | p95 | mean ± sd | min–max | outliers | resolution`.
3. For same-host pairs only, a "Comparison" table: `scenario | A median | B median | ratio (A/B) | CI note`.
4. A "Not runnable" list with reasons.
5. A "Warnings" list.

Numbers are rounded to 3 significant figures and units are explicit.

### 2.8 CLI (`macbox-cli/src/cli.rs`, new `Bench` subcommand)

```
macbox bench list                                   # scenarios × targets support matrix (probes host)
macbox bench env [--json]                           # HostFingerprint + KVM tier
macbox bench run
    --targets vphone-tcg,vphone-kvm[,simctl-local,simctl-ssh,mac-host]
    --scenarios boot_cold,launch_warm,...|all       (default: all runnable)
    -n, --runs <N>          (override per-scenario default)
    -w, --warmup <W>
    --fixture <DIR>         (default examples/hello-ios)  --bundle-id <ID>
    --out <DIR>             (default bench/<UTC timestamp>/; writes results.json, results.md, logs/)
    --seed <u64>            (bootstrap + run interleaving)
    --instance-type <STR>   --allow-battery  --allow-load  --kvm-experimental
    --tap <X,Y>             (tap_to_photon point, device points)
    --timeout <SECS>        (per run; default 1800 for boot under TCG, 300 otherwise)
macbox bench report <results.json>... [-o results.md] [--compare]   # merge + re-render
```

**Guards**
- `run` refuses on battery unless `--allow-battery`.
- It refuses when loadavg(1m) > 0.5 × CPUs unless `--allow-load`.
- It refuses `vphone-kvm` unless the tier allows it (§1.1).

The global `--backend` flag is ignored by `bench`; `--targets` is authoritative.

**Crate layout**: `macbox-bench/src/{lib.rs, scenario.rs, driver/{vphone.rs, simctl.rs, host.rs}, measure/{frames.rs, procfs.rs, timer.rs}, stats.rs, schema.rs, report.rs}`. Dependencies: macbox-core, macbox-vphone, macbox-remote, tokio, serde, `image` for grayscale/downscale/diff **[new dependency]**, and `rand` for the bootstrap with a fixed seed **[new dependency]**.

### 2.9 Running the suite per backend

- **Same Apple Silicon Asahi host (the honest TCG vs KVM comparison)**:
  `macbox bench run --targets vphone-tcg,vphone-kvm --scenarios all -n 10`
  Run it on AC power, with one VM at a time and the same VM bundle. Each target gets a fresh overlay.
- **x86 TCG host**: run `--targets vphone-tcg` and label the host. Cross-host results are never ratioed.
- **Mac (local)**: `--targets simctl-local,mac-host`.
- **Mac over SSH**: `--targets simctl-ssh,mac-host` with `[remote]` set. Include `transport_rtt`.
- **Merging**: `macbox bench report a.json b.json --compare`. Comparison columns appear only for matching `fingerprint_id`; everything else is shown side by side with "different hosts".

### 2.10 `docs/BENCHMARKS.md` template

```markdown
# macbox benchmarks

> Numbers below are measurements on specific hardware, not guarantees. Ratios are shown only
> between targets measured on the same host in the same session.

## Method
- Tool: `macbox bench` <version/sha>, results schema v1. Raw `results.json` linked per run.
- Each metric: W warmup runs (discarded), N measured runs, targets interleaved.
- Reported: median, p95 (only N≥20), mean ± sd, min–max, outliers (robust z > 10, flagged not dropped),
  timer resolution. Latencies via screen-diff (threshold listed) have ± one poll interval of error.
- Cold = fresh overlay + empty shader cache; warm = second launch without reboot.

## Runs
| id | date | host (cpu, cores, RAM, page size) | instance type | OS / kernel | power | targets | N/W |
|----|------|-----------------------------------|---------------|-------------|-------|---------|-----|

## Versions
| run id | macbox | vphone-linux | QEMU (branch, sha) | kernel (linux-aurora-kvm rel) | iOS | Xcode / sim runtime |

## Results
<!-- paste the per-scenario tables from results.md -->

## Same-host comparisons
<!-- only rows where fingerprint_id matches -->

## Not runnable / caveats
- e.g. restore: no verified snapshot mechanism on vphone.
- e.g. vphone-kvm on non-Apple arm64: not runnable (SEP timebase), see docs.
- Known variance sources: shader caches, first launch after boot, host load, battery (~40% slower).

## Reproduce
    macbox bench run --targets ... --scenarios ... -n N -w W --seed S
```

---

## 3. Implementation order

1. Move `Check` to core or make its constructors pub. Add `kvm_probe.rs` (`HostFacts`, `classify`, `resolve`) with table tests.
2. Change the config types (`Accel::Auto`, `Option` mem/cpus, `kvm_*` flags). Update the launcher and its tests and `vphone-setup.sh:238`.
3. Write `doctor_vphone` and wire it into `macbox doctor`, with the JSON shape unchanged (`R/crates/macbox-cli/tests/cli.rs:44`).
4. Bench, in steps:
   1. `stats`, `schema` and `report`, which are pure and unit-tested;
   2. the vphone driver (`boot_cold`, `install`, `launch_*`, `tap_to_photon`, `screenshot`, `host_idle`, `guest_cpu`);
   3. the simctl drivers;
   4. the mac-host executor (builds, guestbench).
5. Wire up the CLI and add `docs/BENCHMARKS.md`.

## 4. Unknowns and unverified assumptions

- KVM ioctl numbers (`KVM_CREATE_VM`, `KVM_CHECK_EXTENSION`) were not read from a header this session.
- Whether EL0 can read `CNTFRQ_EL0`, and whether the `midr_el1` sysfs path exists on Asahi kernels.
- Whether caps 253-258 answer on the `/dev/kvm` system fd as well as the VM fd. The design uses the VM fd, following kvm-exits-test.
- Whether the `vphone-kvm` QEMU branch includes `virtio-vsock-uds-pci`; macbox defaults to `uds`. The submodule source was not inspected.
- Whether `-loadvm`/`savevm` works under KVM, or across accels. It is unverified even under TCG (`R/docs/ARCHITECTURE.md:131-140`).
- Whether M2/M3/M4 Macs are Supported. Only an M1 Pro has been tested (`VL/docs/KVM.md:13-14`).
- Whether any non-Apple arm64 host boots iOS past launchd under KVM. Axion did not; the fix is unpushed.
- The vCPU thread names in the vphone QEMU fork under KVM. Only upstream's "CPU %d/KVM" was checked.
- Simulator measurement methods: `simctl bootstatus`, `simctl spawn` for guestbench, screenshot latency, and Simulator RSS. No sources were read.
- Whether the 2000/300 diff thresholds hold for JPEG and Simulator frames. §2.4 calibrates for this.
- The exact hyperfine outlier constant (reported as a 1.4826×10 modified-Z), and the mac-host build command for the fixture.
- The recommended `SMP = min(6, cpus − 2)` generalises the doc's 6-of-8 choice. Only 6/6G on an M1 Pro is documented.
- The power-source sysfs path, and whether the 4 GB GPU headroom applies when `gfx = false`.
