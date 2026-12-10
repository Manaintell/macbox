//! Host capability detection, KVM acceleration resolution and a resource budget for one
//! vphone VM.
//!
//! [`detect`] gathers facts (architecture, page size, CPUs, memory, `/dev/shm`, `/dev/kvm`,
//! `/dev/vhost-vsock`, free disk next to the VM). The interpreting functions
//! ([`parse_meminfo`], [`classify_kvm`], [`resolve_accel`], [`recommend`]) are pure, so they are
//! tested with fabricated facts on any OS.
//!
//! # The vphone KVM capability check
//!
//! vphone-linux's KVM mode needs the `linux-aurora-kvm` kernel patch
//! (`kvm/linux-aurora-kvm/0001-kvm-arm64-userspace-exits-for-apple-guests.patch`). It adds six
//! capabilities (patch lines 1471-1476):
//!
//! | cap | name                                 | `KVM_CHECK_EXTENSION` returns |
//! |-----|--------------------------------------|-------------------------------|
//! | 253 | `KVM_CAP_ARM_HVC_TO_USER`            | 1 (patch lines 405-409)       |
//! | 254 | `KVM_CAP_ARM_IMPDEF_SYSREG_TO_USER`  | 1                             |
//! | 255 | `KVM_CAP_ARM_FAULT_TO_USER`          | 1                             |
//! | 256 | `KVM_CAP_ARM_TIMER_TO_USER`          | 1                             |
//! | 257 | `KVM_CAP_ARM_GIC_SYSREG_TO_USER`     | 1                             |
//! | 258 | `KVM_CAP_ARM_APPLE_FAST`             | the fast-path layout version, `KVM_ARM_APPLE_FAST_VERSION` = 2 (patch lines 104, 417-418) |
//!
//! QEMU refuses a kernel whose layout version differs from the one it was built for
//! ("the host kernel's fast-path layout is version 0, this QEMU needs 2", docs/KVM.md:60-66),
//! so [`KvmStatus::VphoneReady`] requires cap 258 == 2.
//!
//! `KVM_CHECK_EXTENSION` is `_IO(KVMIO, 0x03)` with `KVMIO` = 0xAE, i.e. request `0xAE03`
//! (Linux `include/uapi/linux/kvm.h`). It is issued on the `/dev/kvm` system fd, as
//! `kvm/kvm-exits-test.c:77-101` does.
//!
//! # Numbers are estimates
//!
//! The memory and CPU figures in [`recommend`] come from the vphone-linux docs and the
//! vphone-ios-runner reports (cited per constant). They are **estimates pending macbox's own
//! benchmarks** (docs/research/kvm-bench-design.md); every [`Recommendation`] says so in its
//! warnings.

use std::path::{Path, PathBuf};

use macbox_core::{Accel, Error, Result, VphoneConfig};
use serde::Serialize;

/// `KVM_CAP_ARM_HVC_TO_USER` (patch line 1471). Caps 253..=257 return 1 when patched.
pub const KVM_CAP_ARM_HVC_TO_USER: u32 = 253;
/// `KVM_CAP_ARM_GIC_SYSREG_TO_USER` (patch line 1475), the last boolean vphone cap.
pub const KVM_CAP_ARM_GIC_SYSREG_TO_USER: u32 = 257;
/// `KVM_CAP_ARM_APPLE_FAST` (patch line 1476): returns the fast-path layout version.
pub const KVM_CAP_ARM_APPLE_FAST: u32 = 258;
/// The fast-path layout version this macbox (and vphone-linux's QEMU) expects
/// (`KVM_ARM_APPLE_FAST_VERSION`, patch line 104).
pub const APPLE_FAST_VERSION_REQUIRED: u32 = 2;
/// `KVM_CHECK_EXTENSION` = `_IO(KVMIO /* 0xAE */, 0x03)`.
pub const KVM_CHECK_EXTENSION: u64 = 0xAE03;
/// The host counter frequency iOS's SEP insists on: sepOS `timer.c:19` panics unless
/// `CNTFRQ_EL0` is 24 MHz, and under KVM the guest reads the host's counter
/// (vphone-ios-runner docs/04-measurements.md:282-290, seen on a 1 GHz Axion host).
pub const APPLE_TIMEBASE_HZ: u64 = 24_000_000;
/// Host page size of the only host KVM mode has run on (16 KiB, docs/KVM.md:3; the kernel
/// config sets CONFIG_ARM64_16K_PAGES). On 4 KiB hosts QEMU needs
/// `VPHONE_TARGET_PAGE_BITS=12` and iOS was never shown to boot (04-measurements.md:281-286).
pub const KVM_PROVEN_PAGE_SIZE: u64 = 16384;

/// Minimum guest RAM in MiB: iOS 26 runs on 4 GiB devices (macbox-core `VphoneConfig`
/// docs); vphone-ios-runner's experiments go no lower than `MEM=4G`
/// (perf/criu/vsock-detach-test.sh:48).
pub const GUEST_MIN_MB: u64 = 4096;
/// Guest RAM vphone-linux's KVM docs and bench scripts use (`MEM=6G`, docs/KVM.md:15,111).
pub const KVM_GUEST_MB: u64 = 6144;
/// vCPUs for KVM: `SMP=6` of an M1 Pro's 8 cores, leaving 2 for QEMU threads and the GPU
/// (docs/KVM.md:114).
pub const KVM_SMP: u32 = 6;
/// Host RAM the GPU stack needs beyond guest RAM, "about 4 GB" (docs/KVM.md:15-16). The
/// TCG/lavapipe figure is unmeasured; the same value is used. Estimate.
pub const GPU_STACK_MB: u64 = 4096;
/// TCG translation cache run-vphone.sh defaults to (`TB_SIZE` 2048, run-vphone.sh:41-43,49).
pub const TCG_TB_DEFAULT_MB: u32 = 2048;
/// Smaller TCG cache when RAM is short. The script notes 1 GiB fills every ~3.5 minutes and
/// each flush retranslates (run-vphone.sh:41-43): slower, but it works.
pub const TCG_TB_SMALL_MB: u32 = 1024;
/// vCPU ceiling under TCG: vphone-ios-runner measured SMP=12 slower than SMP=8 on a 16-vCPU
/// host (docs/research/vphone-ios-runner.md:17).
pub const TCG_SMP_MAX: u32 = 8;
/// Host threads vphone-linux lists as the minimum for x86 TCG (docs/research/vphone-linux.md:59).
pub const TCG_MIN_HOST_THREADS: u32 = 8;
/// RAM kept for the host OS, QEMU's own heap and vphoned traffic. A macbox estimate, not a
/// measurement.
pub const HOST_RESERVE_MB: u64 = 1024;

const MIB: u64 = 1024 * 1024;

/// What `/dev/kvm` offers vphone.
///
/// Serialized as `{"state": "absent" | "not_accessible" | "present_unpatched" | "vphone_ready"}`
/// plus `reason` (not_accessible) or `fast_version` (vphone_ready). Hand-written: serde's
/// internally tagged derive cannot serialize the `NotAccessible(String)` newtype variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KvmStatus {
    /// No `/dev/kvm` (not Linux, no KVM module, or a VM without nested virtualization).
    Absent,
    /// `/dev/kvm` exists but cannot be opened read/write; the string says why.
    NotAccessible(String),
    /// KVM works but the kernel lacks the vphone patch, or its fast-path layout version is
    /// not [`APPLE_FAST_VERSION_REQUIRED`] (see [`HostCaps::notes`] for which).
    PresentUnpatched,
    /// Caps 253..=257 are present and cap 258 reports `fast_version` (always
    /// [`APPLE_FAST_VERSION_REQUIRED`]).
    VphoneReady {
        /// `KVM_CHECK_EXTENSION(KVM_CAP_ARM_APPLE_FAST)`.
        fast_version: u32,
    },
}

impl Serialize for KvmStatus {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = serializer.serialize_map(None)?;
        match self {
            KvmStatus::Absent => m.serialize_entry("state", "absent")?,
            KvmStatus::NotAccessible(reason) => {
                m.serialize_entry("state", "not_accessible")?;
                m.serialize_entry("reason", reason)?;
            }
            KvmStatus::PresentUnpatched => m.serialize_entry("state", "present_unpatched")?,
            KvmStatus::VphoneReady { fast_version } => {
                m.serialize_entry("state", "vphone_ready")?;
                m.serialize_entry("fast_version", fast_version)?;
            }
        }
        m.end()
    }
}

/// Facts about the host relevant to running a vphone VM.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HostCaps {
    /// `std::env::consts::OS` (vphone-linux is Linux-only).
    pub os: String,
    /// `std::env::consts::ARCH` (`x86_64`, `aarch64`, ...).
    pub arch: String,
    /// Host page size in bytes (`sysconf(_SC_PAGESIZE)`; 4096 when unknown).
    pub page_size: u64,
    /// CPUs this process may use (`available_parallelism`, honours affinity and cgroups).
    pub cpus: u32,
    /// `MemTotal` from `/proc/meminfo`, MiB, capped by this process's cgroup memory limit
    /// (containers see the whole machine in `/proc/meminfo`; see [`cgroup_memory_at`]).
    pub mem_total_mb: Option<u64>,
    /// `MemAvailable` from `/proc/meminfo`, MiB, capped by the cgroup's headroom (limit minus
    /// working set) when a cgroup memory limit applies.
    pub mem_available_mb: Option<u64>,
    /// Free space on `/dev/shm` (`f_bavail * f_frsize`, as run-vphone.sh:123 computes), MiB.
    pub shm_free_mb: Option<u64>,
    /// `/dev/kvm` status.
    pub dev_kvm: KvmStatus,
    /// `/dev/vhost-vsock` is readable and writable (needed for `vsock = "vhost"`).
    pub vhost_vsock: bool,
    /// Free space on the filesystem holding `vm_dir` (or its nearest existing ancestor), MiB.
    pub disk_free_mb_vm_dir: Option<u64>,
    /// `CNTFRQ_EL0` on aarch64 hosts (see [`APPLE_TIMEBASE_HZ`]).
    pub counter_hz: Option<u64>,
    /// Human-readable details gathered while probing (e.g. a fast-path version mismatch).
    pub notes: Vec<String>,
}

/// Probe the host. Never fails: anything that cannot be read is `None` or
/// [`KvmStatus::Absent`].
pub fn detect(cfg: &VphoneConfig) -> HostCaps {
    let mut notes = Vec::new();
    let meminfo = match std::fs::read_to_string("/proc/meminfo") {
        Ok(text) => parse_meminfo(&text),
        Err(_) => (None, None),
    };
    // A container (`docker run --memory`, a Kubernetes limit, a systemd slice) limits memory
    // through its cgroup, which /proc/meminfo does not reflect.
    #[cfg(target_os = "linux")]
    let (mem_total_mb, mem_available_mb) = {
        let self_cgroup = std::fs::read_to_string("/proc/self/cgroup").ok();
        match cgroup_memory_at(Path::new("/sys/fs/cgroup"), self_cgroup.as_deref()) {
            Some(cg) => {
                let (total, avail, note) = apply_cgroup_memory(meminfo.0, meminfo.1, &cg);
                notes.extend(note);
                (total, avail)
            }
            None => meminfo,
        }
    };
    #[cfg(not(target_os = "linux"))]
    let (mem_total_mb, mem_available_mb) = meminfo;
    let arch = std::env::consts::ARCH.to_string();
    let dev_kvm = probe_kvm(&mut notes);
    let caps = HostCaps {
        os: std::env::consts::OS.to_string(),
        page_size: page_size(),
        cpus: std::thread::available_parallelism()
            .map(|n| u32::try_from(n.get()).unwrap_or(u32::MAX))
            .unwrap_or(1),
        mem_total_mb,
        mem_available_mb,
        shm_free_mb: free_bytes(Path::new("/dev/shm")).map(|b| b / MIB),
        dev_kvm,
        vhost_vsock: rw_accessible(Path::new("/dev/vhost-vsock")),
        disk_free_mb_vm_dir: existing_ancestor(&cfg.vm_dir)
            .and_then(|p| free_bytes(&p))
            .map(|b| b / MIB),
        counter_hz: counter_hz(),
        arch,
        notes,
    };
    tracing::debug!(?caps, "vphone host capabilities");
    caps
}

/// Parse `MemTotal` and `MemAvailable` (kB) out of `/proc/meminfo` text, as MiB.
pub fn parse_meminfo(text: &str) -> (Option<u64>, Option<u64>) {
    let mut total = None;
    let mut avail = None;
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let Some(Ok(value)) = parts.next().map(str::parse::<u64>) else {
            continue;
        };
        // /proc/meminfo reports kB (KiB) when a unit is present.
        let kib = match parts.next() {
            None | Some("kB") => value,
            Some(_) => continue,
        };
        match key.trim() {
            "MemTotal" => total = Some(kib / 1024),
            "MemAvailable" => avail = Some(kib / 1024),
            _ => {}
        }
    }
    (total, avail)
}

/// Limits at or above this many bytes mean "no limit": cgroup v1 reports an unlimited
/// `memory.limit_in_bytes` as `PAGE_COUNTER_MAX * PAGE_SIZE` (e.g. 9223372036854771712).
const CGROUP_UNLIMITED_BYTES: u64 = 1 << 62;

/// A cgroup memory limit, as found by [`cgroup_memory_at`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CgroupMemory {
    /// The tightest memory limit on the path from this process's cgroup to the root, bytes.
    pub limit_bytes: u64,
    /// Memory the limiting cgroup holds that the kernel cannot simply drop: usage minus
    /// inactive file cache (the "working set" `docker stats` and the kubelet use), bytes.
    /// `None` when the usage files are unreadable.
    pub working_set_bytes: Option<u64>,
    /// The limit file that set `limit_bytes` (for notes and logs).
    pub source: PathBuf,
}

/// Parse a cgroup memory limit file (v2 `memory.max`, v1 `memory.limit_in_bytes`) in bytes.
/// `None` for `max`, the v1 "unlimited" sentinel, or anything unparseable.
pub fn parse_cgroup_limit(text: &str) -> Option<u64> {
    let v: u64 = text.trim().parse().ok()?;
    (v < CGROUP_UNLIMITED_BYTES).then_some(v)
}

/// The value of `key` in a cgroup `memory.stat` file (`key value` per line).
pub fn parse_memory_stat(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        (parts.next() == Some(key))
            .then(|| parts.next()?.parse().ok())
            .flatten()
    })
}

/// The cgroup path of this process for cgroup v2 (`0::<path>`) or, when `controller` is
/// given, for that cgroup v1 controller (`<id>:<controllers,...>:<path>`), from
/// `/proc/self/cgroup` text.
fn self_cgroup_path<'a>(self_cgroup: &'a str, controller: Option<&str>) -> Option<&'a str> {
    self_cgroup.lines().find_map(|line| {
        let mut f = line.splitn(3, ':');
        let (_id, ctrls, path) = (f.next()?, f.next()?, f.next()?);
        let hit = match controller {
            None => ctrls.is_empty(),
            Some(c) => ctrls.split(',').any(|x| x == c),
        };
        hit.then_some(path)
    })
}

/// Find the memory limit of the cgroup this process runs in, under the cgroup filesystem
/// mounted at `root` (normally `/sys/fs/cgroup`), given `/proc/self/cgroup` text.
///
/// cgroup v2 (`<root>/cgroup.controllers` exists): walks from this process's cgroup up to
/// `root` and takes the smallest `memory.max`; the working set is that cgroup's
/// `memory.current` minus `inactive_file` from its `memory.stat`. Inside a container with its
/// own cgroup namespace, `/proc/self/cgroup` says `0::/` and `root` is the container's cgroup.
///
/// cgroup v1: the same walk under `<root>/memory` with `memory.limit_in_bytes`,
/// `memory.usage_in_bytes` and `total_inactive_file`.
///
/// `None` when no limit applies or nothing is readable (behaviour is then unchanged).
pub fn cgroup_memory_at(root: &Path, self_cgroup: Option<&str>) -> Option<CgroupMemory> {
    let (base, rel, limit_file, usage_file, inactive_key) =
        if root.join("cgroup.controllers").exists() {
            let rel = self_cgroup.and_then(|s| self_cgroup_path(s, None));
            (
                root.to_path_buf(),
                rel,
                "memory.max",
                "memory.current",
                "inactive_file",
            )
        } else {
            let rel = self_cgroup.and_then(|s| self_cgroup_path(s, Some("memory")));
            (
                root.join("memory"),
                rel,
                "memory.limit_in_bytes",
                "memory.usage_in_bytes",
                "total_inactive_file",
            )
        };
    // The process's own cgroup directory; fall back to the mount root when the path is not
    // visible (no cgroup namespace, or a path outside the namespace such as `/../..`).
    let leaf = rel
        .filter(|r| !r.split('/').any(|c| c == ".."))
        .map(|r| base.join(r.trim_start_matches('/')))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| base.clone());
    let mut best: Option<(u64, PathBuf)> = None;
    for dir in leaf.ancestors().take_while(|d| d.starts_with(&base)) {
        let file = dir.join(limit_file);
        if let Some(limit) = std::fs::read_to_string(&file)
            .ok()
            .as_deref()
            .and_then(parse_cgroup_limit)
        {
            let tighter = match &best {
                Some((b, _)) => limit < *b,
                None => true,
            };
            if tighter {
                best = Some((limit, file));
            }
        }
    }
    let (limit_bytes, source) = best?;
    let dir = source.parent().unwrap_or(&base);
    let working_set_bytes = std::fs::read_to_string(dir.join(usage_file))
        .ok()
        .and_then(|t| t.trim().parse::<u64>().ok())
        .map(|usage| {
            let inactive = std::fs::read_to_string(dir.join("memory.stat"))
                .ok()
                .and_then(|s| parse_memory_stat(&s, inactive_key))
                .unwrap_or(0);
            usage.saturating_sub(inactive)
        });
    Some(CgroupMemory {
        limit_bytes,
        working_set_bytes,
        source,
    })
}

/// Cap `/proc/meminfo` totals (MiB) by a cgroup limit. Returns the new total, the new
/// available figure and a note when the cgroup is the tighter bound.
pub fn apply_cgroup_memory(
    mem_total_mb: Option<u64>,
    mem_available_mb: Option<u64>,
    cg: &CgroupMemory,
) -> (Option<u64>, Option<u64>, Option<String>) {
    let limit_mb = cg.limit_bytes / MIB;
    let headroom_mb = cg
        .working_set_bytes
        .map_or(limit_mb, |ws| cg.limit_bytes.saturating_sub(ws) / MIB);
    let total = Some(mem_total_mb.map_or(limit_mb, |t| t.min(limit_mb)));
    let avail = Some(mem_available_mb.map_or(headroom_mb, |a| a.min(headroom_mb)));
    let caps_meminfo = match mem_total_mb {
        Some(t) => limit_mb < t,
        None => true,
    };
    let note = caps_meminfo.then(|| {
        format!(
            "memory limited to {limit_mb} MiB by cgroup ({}); /proc/meminfo shows {} for the \
             whole machine",
            cg.source.display(),
            mem_total_mb.map_or_else(|| "nothing".to_string(), |t| format!("{t} MiB"))
        )
    });
    (total, avail, note)
}

/// Interpret `KVM_CHECK_EXTENSION` results for caps 253..=258 (in order). Returns the status
/// and, when the kernel is patched but its layout version is wrong, an explanatory note.
pub fn classify_kvm(results: [i64; 6]) -> (KvmStatus, Option<String>) {
    let bool_caps_ok = results[..5].iter().all(|&r| r == 1);
    let fast = results[5];
    if !bool_caps_ok {
        return (KvmStatus::PresentUnpatched, None);
    }
    if fast == i64::from(APPLE_FAST_VERSION_REQUIRED) {
        return (
            KvmStatus::VphoneReady {
                fast_version: APPLE_FAST_VERSION_REQUIRED,
            },
            None,
        );
    }
    (
        KvmStatus::PresentUnpatched,
        Some(format!(
            "kernel has the vphone KVM exits (caps 253-257) but its fast-path layout is version \
             {fast}, QEMU needs {APPLE_FAST_VERSION_REQUIRED}: rebuild linux-aurora-kvm and \
             vphone-linux's QEMU together (vphone-linux docs/KVM.md:60-70)"
        )),
    )
}

/// Why KVM cannot be used on this host, or `Ok` when every proven condition holds:
/// Linux, aarch64, [`KvmStatus::VphoneReady`], 16 KiB pages and a 24 MHz counter.
pub fn kvm_suitability(caps: &HostCaps) -> std::result::Result<(), String> {
    if caps.os != "linux" || caps.arch != "aarch64" {
        return Err(format!(
            "vphone KVM needs an arm64 Linux host (this is {}/{})",
            caps.os, caps.arch
        ));
    }
    match &caps.dev_kvm {
        KvmStatus::VphoneReady { .. } => {}
        KvmStatus::Absent => return Err("no /dev/kvm".into()),
        KvmStatus::NotAccessible(why) => return Err(format!("/dev/kvm not accessible: {why}")),
        KvmStatus::PresentUnpatched => {
            let detail = caps
                .notes
                .iter()
                .find(|n| n.contains("fast-path"))
                .cloned()
                .unwrap_or_else(|| {
                    "the kernel lacks the vphone KVM patch (caps 253-258); boot linux-aurora-kvm \
                     (vphone-linux docs/KVM.md:22-51)"
                        .into()
                });
            return Err(detail);
        }
    }
    if caps.page_size < KVM_PROVEN_PAGE_SIZE {
        return Err(format!(
            "host page size is {} bytes; vphone KVM has only booted iOS on 16 KiB-page hosts \
             (vphone-linux docs/KVM.md:3; vphone-ios-runner docs/04-measurements.md:281-286)",
            caps.page_size
        ));
    }
    match caps.counter_hz {
        Some(APPLE_TIMEBASE_HZ) => Ok(()),
        Some(hz) => Err(format!(
            "host counter is {hz} Hz; sepOS panics unless it is 24 MHz under KVM \
             (vphone-ios-runner docs/04-measurements.md:282-290)"
        )),
        None => Err("could not read the host counter frequency (CNTFRQ_EL0)".into()),
    }
}

/// Resolve `cfg.accel` to a concrete [`Accel::Tcg`] or [`Accel::Kvm`] with a reason.
///
/// - `tcg` / `kvm` are returned as configured. An explicit `kvm` on an unsuitable host keeps
///   `Kvm` and says what is wrong (see [`require_accel`] for the checked variant).
/// - `auto` picks `Kvm` only when [`kvm_suitability`] passes, otherwise `Tcg`.
pub fn resolve_accel(cfg: &VphoneConfig, caps: &HostCaps) -> (Accel, String) {
    match cfg.accel {
        Accel::Tcg => (Accel::Tcg, "accel = \"tcg\" (configured)".into()),
        Accel::Kvm => match kvm_suitability(caps) {
            Ok(()) => (
                Accel::Kvm,
                "accel = \"kvm\" (configured; host passes the vphone KVM checks)".into(),
            ),
            Err(why) => (
                Accel::Kvm,
                format!("accel = \"kvm\" (configured) but this host may not run it: {why}"),
            ),
        },
        Accel::Auto => match kvm_suitability(caps) {
            Ok(()) => (
                Accel::Kvm,
                format!(
                    "accel = \"auto\": KVM (vphone fast-path v{APPLE_FAST_VERSION_REQUIRED}, \
                     16 KiB pages, 24 MHz counter)"
                ),
            ),
            Err(why) => (Accel::Tcg, format!("accel = \"auto\": TCG because {why}")),
        },
    }
}

/// [`resolve_accel`], but an explicit `kvm` on a host whose `/dev/kvm` is not
/// [`KvmStatus::VphoneReady`] is an [`Error::Config`]: QEMU would refuse to start anyway, and
/// `kvm` never falls back silently. Page-size and counter problems stay warnings (they are
/// R&D territory, not a hard QEMU refusal).
pub fn require_accel(cfg: &VphoneConfig, caps: &HostCaps) -> Result<(Accel, String)> {
    let (accel, reason) = resolve_accel(cfg, caps);
    if cfg.accel == Accel::Kvm {
        let ready = caps.os == "linux" && matches!(caps.dev_kvm, KvmStatus::VphoneReady { .. });
        if !ready {
            return Err(Error::Config(format!(
                "{reason}. Use accel = \"auto\" or \"tcg\", or set up the patched kernel \
                 (vphone-linux docs/KVM.md)"
            )));
        }
        if let Err(why) = kvm_suitability(caps) {
            tracing::warn!("accel = kvm on an unproven host: {why}");
        }
    }
    Ok((accel, reason))
}

/// A resource budget for one VM on this host.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recommendation {
    /// Whether the host can plausibly run one VM with the values below.
    pub feasible: bool,
    /// The accelerator the budget assumes (what `accel = "auto"` would pick).
    pub accel: Accel,
    /// Guest RAM (`memory_mb`, `MEM`).
    pub memory_mb: u32,
    /// Guest vCPUs (`cpus`, `SMP`).
    pub cpus: u32,
    /// TCG translation cache (`tb_size_mb`, `TB_SIZE`); 0 under KVM, where it is unused.
    pub tb_size_mb: u32,
    /// Attach the paravirtual GPU (`gfx`, `GFX=1`).
    pub gfx: bool,
    /// Estimated host RAM the VM uses: guest + TB cache + GPU stack + host reserve, MiB.
    pub estimated_host_mb: u64,
    /// Caveats, including that every number is an estimate.
    pub warnings: Vec<String>,
}

/// Recommend memory, CPUs, TCG cache and GPU for one VM on a host with `caps`.
///
/// Budget (all MiB, all estimates):
/// - guest RAM: TCG [`GUEST_MIN_MB`]; KVM [`KVM_GUEST_MB`] (dropping to the minimum if needed);
/// - TCG cache: [`TCG_TB_DEFAULT_MB`], or [`TCG_TB_SMALL_MB`] when short;
/// - GPU: [`GPU_STACK_MB`] when `gfx`;
/// - host: [`HOST_RESERVE_MB`].
///
/// It is compared with `MemAvailable` (or `MemTotal` when unavailable).
pub fn recommend(caps: &HostCaps) -> Recommendation {
    let mut warnings = vec![
        "memory/CPU figures are estimates from vphone-linux and vphone-ios-runner docs, pending \
         macbox benchmarks (docs/research/kvm-bench-design.md)"
            .to_string(),
    ];
    let accel = if kvm_suitability(caps).is_ok() {
        Accel::Kvm
    } else {
        Accel::Tcg
    };
    if caps.os != "linux" {
        warnings.push(format!(
            "vphone-linux runs on Linux hosts only (this is {})",
            caps.os
        ));
    }
    let budget = caps.mem_available_mb.or(caps.mem_total_mb);
    if budget.is_none() {
        warnings.push("host memory unknown (no /proc/meminfo)".into());
    }
    let fits = |need: u64| budget.is_some_and(|b| b >= need);

    let (memory_mb, cpus, tb_size_mb, gfx, need) = match accel {
        Accel::Kvm => {
            let cpus = KVM_SMP.min(caps.cpus.saturating_sub(2)).max(1);
            let mut chosen = None;
            for (mem, gfx) in [
                (KVM_GUEST_MB, true),
                (GUEST_MIN_MB, true),
                (GUEST_MIN_MB, false),
            ] {
                let need = mem + if gfx { GPU_STACK_MB } else { 0 } + HOST_RESERVE_MB;
                if fits(need) {
                    chosen = Some((mem, gfx, need));
                    break;
                }
            }
            let (mem, gfx, need) = chosen.unwrap_or((
                KVM_GUEST_MB,
                true,
                KVM_GUEST_MB + GPU_STACK_MB + HOST_RESERVE_MB,
            ));
            (mem, cpus, 0, gfx, need)
        }
        _ => {
            let cpus = caps.cpus.saturating_sub(2).clamp(1, TCG_SMP_MAX);
            if caps.cpus < TCG_MIN_HOST_THREADS {
                warnings.push(format!(
                    "{} host CPUs; vphone-linux lists {TCG_MIN_HOST_THREADS} threads as the TCG \
                     minimum (12+ recommended); expect slow boots",
                    caps.cpus
                ));
            }
            let mut chosen = None;
            for (tb, gfx) in [
                (TCG_TB_DEFAULT_MB, true),
                (TCG_TB_SMALL_MB, true),
                (TCG_TB_SMALL_MB, false),
            ] {
                let need = GUEST_MIN_MB
                    + u64::from(tb)
                    + if gfx { GPU_STACK_MB } else { 0 }
                    + HOST_RESERVE_MB;
                if fits(need) {
                    chosen = Some((tb, gfx, need));
                    break;
                }
            }
            let (tb, gfx, need) = chosen.unwrap_or((
                TCG_TB_SMALL_MB,
                true,
                GUEST_MIN_MB + u64::from(TCG_TB_SMALL_MB) + GPU_STACK_MB + HOST_RESERVE_MB,
            ));
            if tb < TCG_TB_DEFAULT_MB {
                warnings.push(format!(
                    "TCG cache reduced to {tb} MiB: more cache flushes and retranslation \
                     (run-vphone.sh:41-43)"
                ));
            }
            (GUEST_MIN_MB, cpus, tb, gfx, need)
        }
    };
    if !gfx {
        warnings.push(
            "not enough RAM for the GPU stack: gfx disabled; vphone-ios-runner always runs GFX=1 \
             and a headless guest without GPU is not exercised there"
                .into(),
        );
    }
    let feasible = caps.os == "linux" && fits(need) && cpus >= 1;
    if let Some(b) = budget {
        if !fits(need) {
            warnings.push(format!(
                "host has {b} MiB available, an estimated {need} MiB is needed"
            ));
        }
    }
    // /dev/shm holds guest RAM when GFX is on and pages are 4 KiB (run-vphone.sh:113-130).
    if gfx && caps.page_size < KVM_PROVEN_PAGE_SIZE {
        match caps.shm_free_mb {
            Some(shm) if shm >= memory_mb => {}
            Some(shm) => warnings.push(format!(
                "/dev/shm has {shm} MiB free but guest RAM needs {memory_mb} MiB \
                 (run-vphone.sh:121-127; containers default to 64 MB): enlarge it \
                 (--shm-size) or use MACBOX_VPHONE_LAUNCH=direct MACBOX_VPHONE_MEMFD=1"
            )),
            None => warnings.push("/dev/shm free space unknown".into()),
        }
    }
    if !caps.vhost_vsock {
        warnings.push(
            "/dev/vhost-vsock not usable: use vsock = \"uds\" (needs vphone-linux's vsock-uds \
             QEMU) or `modprobe vhost_vsock` and grant access"
                .into(),
        );
    }
    if let Some(disk) = caps.disk_free_mb_vm_dir {
        if disk < 20 * 1024 {
            warnings.push(format!(
                "{disk} MiB free next to vm_dir; the Disk.qcow2 overlay grows as the guest \
                 writes (vphone-linux lists 100 GB for a full setup)"
            ));
        }
    }
    if accel == Accel::Kvm {
        warnings.push(
            "KVM: no guest reboot (restart QEMU instead) and vphoned stopped answering on ~1 boot \
             in 15-20 before 2026-11-15 (vphone-linux docs/KVM.md:129-141)"
                .into(),
        );
    }
    Recommendation {
        feasible,
        accel,
        memory_mb: u32::try_from(memory_mb).unwrap_or(u32::MAX),
        cpus,
        tb_size_mb,
        gfx,
        estimated_host_mb: need,
        warnings,
    }
}

/// Free bytes (`f_bavail * f_frsize`) on the filesystem holding `path`.
#[cfg(unix)]
pub fn free_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `statvfs` is plain old data; zeroed is a valid initial value.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `s` a valid out-pointer.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    #[allow(clippy::useless_conversion)] // the field widths differ between platforms
    let (avail, frsize) = (u64::from(s.f_bavail), u64::from(s.f_frsize));
    Some(avail.saturating_mul(frsize))
}

/// Free bytes on the filesystem holding `path` (unsupported off Unix).
#[cfg(not(unix))]
pub fn free_bytes(_path: &Path) -> Option<u64> {
    None
}

/// `path` or its closest existing ancestor.
fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.exists())
        .map(Path::to_path_buf)
}

/// Host page size in bytes (4096 if `sysconf` fails).
pub fn page_size() -> u64 {
    #[cfg(unix)]
    {
        // SAFETY: sysconf has no preconditions.
        let n = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if n > 0 {
            return n as u64;
        }
    }
    4096
}

#[cfg(unix)]
fn rw_accessible(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: valid NUL-terminated path.
    unsafe { libc::access(c.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
}

#[cfg(not(unix))]
fn rw_accessible(_path: &Path) -> bool {
    false
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
fn counter_hz() -> Option<u64> {
    let v: u64;
    // SAFETY: CNTFRQ_EL0 is readable from EL0 on Linux/arm64 (the kernel enables it for the
    // vDSO); the instruction has no side effects.
    unsafe { std::arch::asm!("mrs {}, cntfrq_el0", out(reg) v, options(nomem, nostack)) };
    (v != 0).then_some(v)
}

#[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
fn counter_hz() -> Option<u64> {
    None
}

#[cfg(target_os = "linux")]
fn probe_kvm(notes: &mut Vec<String>) -> KvmStatus {
    probe_kvm_at(c"/dev/kvm", notes)
}

/// Open `path` and query caps 253..=258. Compiled (and unit-tested on a missing path and a
/// regular file) on every Unix so the Linux code path is type-checked everywhere.
#[cfg(any(target_os = "linux", all(test, unix)))]
fn probe_kvm_at(path: &std::ffi::CStr, notes: &mut Vec<String>) -> KvmStatus {
    use std::os::fd::{AsRawFd, OwnedFd};
    // SAFETY: valid NUL-terminated path; flags are plain constants.
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        let err = std::io::Error::last_os_error();
        return match err.raw_os_error() {
            Some(libc::ENOENT) | Some(libc::ENODEV) | Some(libc::ENXIO) => KvmStatus::Absent,
            Some(libc::EACCES) | Some(libc::EPERM) => KvmStatus::NotAccessible(format!(
                "/dev/kvm: {err}; give your user read/write access (group kvm or a uaccess ACL, \
                 vphone-linux docs/KVM.md:50)"
            )),
            _ => KvmStatus::NotAccessible(format!("/dev/kvm: {err}")),
        };
    }
    // SAFETY: `fd` was just returned by open and is owned here.
    let fd = unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(fd) };
    let mut results = [0i64; 6];
    for (i, cap) in (KVM_CAP_ARM_HVC_TO_USER..=KVM_CAP_ARM_APPLE_FAST).enumerate() {
        // SAFETY: KVM_CHECK_EXTENSION takes an integer argument and does not write memory.
        let r = unsafe {
            libc::ioctl(
                fd.as_raw_fd(),
                KVM_CHECK_EXTENSION as _,
                libc::c_ulong::from(cap),
            )
        };
        results[i] = i64::from(r.max(0));
    }
    let (status, note) = classify_kvm(results);
    tracing::debug!(?results, ?status, "KVM_CHECK_EXTENSION 253..=258");
    notes.extend(note);
    status
}

#[cfg(not(target_os = "linux"))]
fn probe_kvm(_notes: &mut Vec<String>) -> KvmStatus {
    KvmStatus::Absent
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn kvm_status_serializes_every_variant() {
        let j = |k: KvmStatus| serde_json::to_value(k).expect("KvmStatus serializes");
        assert_eq!(j(KvmStatus::Absent), serde_json::json!({"state": "absent"}));
        assert_eq!(
            j(KvmStatus::NotAccessible("EACCES".into())),
            serde_json::json!({"state": "not_accessible", "reason": "EACCES"})
        );
        assert_eq!(
            j(KvmStatus::PresentUnpatched),
            serde_json::json!({"state": "present_unpatched"})
        );
        assert_eq!(
            j(KvmStatus::VphoneReady { fast_version: 2 }),
            serde_json::json!({"state": "vphone_ready", "fast_version": 2})
        );
        // The whole HostCaps too (doctor --json prints it), on a host without /dev/kvm access.
        let mut caps = m1();
        caps.dev_kvm = KvmStatus::NotAccessible("EACCES".into());
        serde_json::to_string(&caps).expect("HostCaps serializes");
    }

    const MEMINFO: &str = "MemTotal:       16318412 kB\n\
MemFree:         1234567 kB\n\
MemAvailable:   12582912 kB\n\
Buffers:          123456 kB\n\
HugePages_Total:       0\n\
Hugepagesize:       2048 kB\n";

    /// An M1 Pro on Omarchy-M with linux-aurora-kvm (docs/KVM.md:3).
    pub(crate) fn m1() -> HostCaps {
        HostCaps {
            os: "linux".into(),
            arch: "aarch64".into(),
            page_size: 16384,
            cpus: 8,
            mem_total_mb: Some(16 * 1024),
            mem_available_mb: Some(14 * 1024),
            shm_free_mb: Some(8 * 1024),
            dev_kvm: KvmStatus::VphoneReady { fast_version: 2 },
            vhost_vsock: true,
            disk_free_mb_vm_dir: Some(200 * 1024),
            counter_hz: Some(APPLE_TIMEBASE_HZ),
            notes: vec![],
        }
    }

    /// A 16-thread x86 TCG host with 32 GB (the runner's CI shape).
    pub(crate) fn x86() -> HostCaps {
        HostCaps {
            os: "linux".into(),
            arch: "x86_64".into(),
            page_size: 4096,
            cpus: 16,
            mem_total_mb: Some(32 * 1024),
            mem_available_mb: Some(30 * 1024),
            shm_free_mb: Some(16 * 1024),
            dev_kvm: KvmStatus::PresentUnpatched,
            vhost_vsock: true,
            disk_free_mb_vm_dir: Some(200 * 1024),
            counter_hz: None,
            notes: vec![],
        }
    }

    fn cfg(accel: Accel) -> VphoneConfig {
        VphoneConfig {
            accel,
            ..VphoneConfig::default()
        }
    }

    #[test]
    fn meminfo_fixture() {
        assert_eq!(parse_meminfo(MEMINFO), (Some(15935), Some(12288)));
        assert_eq!(parse_meminfo(""), (None, None));
        assert_eq!(
            parse_meminfo("MemTotal: garbage kB\nMemAvailable:\n"),
            (None, None)
        );
        // MemAvailable missing on very old kernels.
        assert_eq!(parse_meminfo("MemTotal: 2048 kB"), (Some(2), None));
    }

    fn write(dir: &Path, name: &str, text: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
    }

    #[test]
    fn cgroup_limit_and_stat_parsing() {
        assert_eq!(parse_cgroup_limit("6442450944\n"), Some(6 << 30));
        assert_eq!(parse_cgroup_limit("max\n"), None);
        assert_eq!(parse_cgroup_limit("9223372036854771712\n"), None); // v1 unlimited
        assert_eq!(parse_cgroup_limit(""), None);
        assert_eq!(parse_cgroup_limit("-1"), None);
        assert_eq!(parse_cgroup_limit("garbage"), None);
        let stat = "anon 100\nfile 900\ninactive_file 700\nactive_file 200\n";
        assert_eq!(parse_memory_stat(stat, "inactive_file"), Some(700));
        assert_eq!(parse_memory_stat(stat, "inactive"), None);
        assert_eq!(
            parse_memory_stat("inactive_file x\n", "inactive_file"),
            None
        );
        assert_eq!(parse_memory_stat("", "inactive_file"), None);
    }

    #[test]
    fn cgroup_v2_namespaced_container() {
        // `docker run --memory=6g` with a private cgroup namespace (Docker's default on v2).
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        write(r, "cgroup.controllers", "cpu memory\n");
        write(r, "memory.max", "6442450944\n");
        write(r, "memory.current", "1073741824\n");
        write(r, "memory.stat", "anon 1\ninactive_file 536870912\n");
        let cg = cgroup_memory_at(r, Some("0::/\n")).unwrap();
        assert_eq!(cg.limit_bytes, 6 << 30);
        assert_eq!(cg.working_set_bytes, Some(512 << 20));
        assert_eq!(cg.source, r.join("memory.max"));
        // Missing /proc/self/cgroup behaves like the namespace root.
        assert_eq!(cgroup_memory_at(r, None), Some(cg));
    }

    #[test]
    fn cgroup_v2_nested_takes_tightest_ancestor() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        write(r, "cgroup.controllers", "memory\n");
        write(r, "memory.max", "max\n");
        let slice = r.join("user.slice");
        write(&slice, "memory.max", "2147483648\n");
        write(&slice, "memory.current", "garbage\n");
        let leaf = slice.join("app.scope");
        write(&leaf, "memory.max", "max\n");
        let cg = cgroup_memory_at(r, Some("0::/user.slice/app.scope\n")).unwrap();
        assert_eq!(cg.limit_bytes, 2 << 30);
        assert_eq!(cg.working_set_bytes, None);
        assert_eq!(cg.source, slice.join("memory.max"));
        // A path outside the namespace (`/../..`) must not escape the mount: use the root.
        assert_eq!(cgroup_memory_at(r, Some("0::/../../x\n")), None);
    }

    #[test]
    fn cgroup_no_limit_or_unreadable() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        // Nothing mounted at all.
        assert_eq!(cgroup_memory_at(r, Some("0::/\n")), None);
        assert_eq!(cgroup_memory_at(&r.join("missing"), None), None);
        // v2 without a limit.
        write(r, "cgroup.controllers", "memory\n");
        write(r, "memory.max", "max\n");
        assert_eq!(cgroup_memory_at(r, Some("0::/\n")), None);
        // Garbage limit.
        write(r, "memory.max", "lots\n");
        assert_eq!(cgroup_memory_at(r, Some("garbage")), None);
    }

    #[test]
    fn cgroup_v1_limit_and_unlimited() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        let mem = r.join("memory");
        write(&mem, "memory.limit_in_bytes", "9223372036854771712\n");
        let docker = mem.join("docker").join("abc");
        write(&docker, "memory.limit_in_bytes", "3221225472\n");
        write(&docker, "memory.usage_in_bytes", "2147483648\n");
        write(
            &docker,
            "memory.stat",
            "cache 5\ntotal_inactive_file 1073741824\n",
        );
        let self_cg = "12:cpu,cpuacct:/docker/abc\n4:memory:/docker/abc\n0::/\n";
        let cg = cgroup_memory_at(r, Some(self_cg)).unwrap();
        assert_eq!(cg.limit_bytes, 3 << 30);
        assert_eq!(cg.working_set_bytes, Some(1 << 30));
        // Only the unlimited root visible: no limit.
        assert_eq!(cgroup_memory_at(r, Some("4:memory:/\n")), None);
    }

    #[test]
    fn apply_cgroup_caps_meminfo() {
        let cg = CgroupMemory {
            limit_bytes: 6 << 30,
            working_set_bytes: Some(1 << 30),
            source: PathBuf::from("/sys/fs/cgroup/memory.max"),
        };
        // A 64 GiB machine with a 6 GiB container limit.
        let (t, a, note) = apply_cgroup_memory(Some(64 * 1024), Some(60 * 1024), &cg);
        assert_eq!((t, a), (Some(6144), Some(5120)));
        let note = note.unwrap();
        assert!(
            note.contains("6144 MiB") && note.contains("65536 MiB"),
            "{note}"
        );
        // A limit above the machine's memory changes nothing and adds no note.
        let big = CgroupMemory {
            limit_bytes: 128 << 30,
            working_set_bytes: None,
            ..cg.clone()
        };
        assert_eq!(
            apply_cgroup_memory(Some(8192), Some(5000), &big),
            (Some(8192), Some(5000), None)
        );
        // MemAvailable already lower than the headroom stays.
        assert_eq!(
            apply_cgroup_memory(Some(64 * 1024), Some(3000), &cg).1,
            Some(3000)
        );
        // No /proc/meminfo: the cgroup is all we know.
        let (t, a, note) = apply_cgroup_memory(None, None, &cg);
        assert_eq!((t, a), (Some(6144), Some(5120)));
        assert!(note.is_some());
        // Working set above the limit (racy read): zero headroom, no underflow.
        let over = CgroupMemory {
            working_set_bytes: Some(7 << 30),
            ..cg
        };
        assert_eq!(
            apply_cgroup_memory(Some(8192), Some(5000), &over).1,
            Some(0)
        );
    }

    /// With a cgroup limit below the machine's RAM, `recommend` sees the limit.
    #[test]
    fn recommend_respects_cgroup_capped_memory() {
        let cap = |caps: &mut HostCaps, gib: u64| {
            let cg = CgroupMemory {
                limit_bytes: gib << 30,
                working_set_bytes: Some(0),
                source: PathBuf::from("memory.max"),
            };
            let (t, a, _) = apply_cgroup_memory(caps.mem_total_mb, caps.mem_available_mb, &cg);
            caps.mem_total_mb = t;
            caps.mem_available_mb = a;
        };
        // Uncapped 32 GB host: full TCG budget with the GPU.
        let full = recommend(&x86());
        assert!(full.feasible && full.gfx && full.tb_size_mb == TCG_TB_DEFAULT_MB);
        // The same host in a 6 GiB container: smaller cache and no GPU, just fits.
        let mut six = x86();
        cap(&mut six, 6);
        let r = recommend(&six);
        assert!(r.feasible && !r.gfx, "{r:?}");
        assert_eq!(r.tb_size_mb, TCG_TB_SMALL_MB);
        assert!(r.estimated_host_mb <= 6144);
        // In a 4 GiB container it does not fit at all.
        let mut four = x86();
        cap(&mut four, 4);
        let r = recommend(&four);
        assert!(!r.feasible, "{r:?}");
        assert!(r.warnings.iter().any(|w| w.contains("4096 MiB available")));
    }

    #[test]
    fn kvm_classification() {
        assert_eq!(classify_kvm([0; 6]), (KvmStatus::PresentUnpatched, None));
        assert_eq!(
            classify_kvm([1, 1, 1, 1, 1, 2]).0,
            KvmStatus::VphoneReady { fast_version: 2 }
        );
        let (s, note) = classify_kvm([1, 1, 1, 1, 1, 0]);
        assert_eq!(s, KvmStatus::PresentUnpatched);
        assert!(note.unwrap().contains("version 0"));
        let (s, note) = classify_kvm([1, 1, 1, 1, 0, 2]);
        assert_eq!(s, KvmStatus::PresentUnpatched);
        assert!(note.is_none());
        assert_eq!(
            classify_kvm([1, 1, 1, 1, 1, 3]).0,
            KvmStatus::PresentUnpatched
        );
    }

    #[test]
    fn resolve_accel_matrix() {
        let m1 = m1();
        let x86 = x86();
        let mut axion = m1.clone(); // Graviton/Axion class: 4K pages, 1 GHz counter
        axion.page_size = 4096;
        axion.counter_hz = Some(1_000_000_000);
        let mut slow_counter = m1.clone();
        slow_counter.counter_hz = Some(1_000_000_000);
        let mut stock = m1.clone();
        stock.dev_kvm = KvmStatus::PresentUnpatched;
        let mut wrong_ver = m1.clone();
        wrong_ver.dev_kvm = KvmStatus::PresentUnpatched;
        wrong_ver.notes = vec![classify_kvm([1, 1, 1, 1, 1, 0]).1.unwrap()];
        let mut no_access = m1.clone();
        no_access.dev_kvm = KvmStatus::NotAccessible("EACCES".into());
        let mut absent = m1.clone();
        absent.dev_kvm = KvmStatus::Absent;
        let mut mac = m1.clone();
        mac.os = "macos".into();

        // (host, Auto result, reason fragment)
        let cases: &[(&HostCaps, Accel, &str)] = &[
            (&m1, Accel::Kvm, "KVM"),
            (&x86, Accel::Tcg, "arm64 Linux"),
            (&axion, Accel::Tcg, "page size"),
            (&slow_counter, Accel::Tcg, "24 MHz"),
            (&stock, Accel::Tcg, "lacks the vphone KVM patch"),
            (&wrong_ver, Accel::Tcg, "version 0"),
            (&no_access, Accel::Tcg, "not accessible"),
            (&absent, Accel::Tcg, "no /dev/kvm"),
            (&mac, Accel::Tcg, "arm64 Linux"),
        ];
        for (host, want, frag) in cases {
            let (a, why) = resolve_accel(&cfg(Accel::Auto), host);
            assert_eq!(a, *want, "{why}");
            assert!(why.contains(frag), "{why} lacks {frag}");
            // Explicit values pass through unchanged.
            assert_eq!(resolve_accel(&cfg(Accel::Tcg), host).0, Accel::Tcg);
            assert_eq!(resolve_accel(&cfg(Accel::Kvm), host).0, Accel::Kvm);
        }
        assert!(resolve_accel(&cfg(Accel::Kvm), &x86)
            .1
            .contains("may not run"));
    }

    #[test]
    fn require_accel_refuses_explicit_kvm_without_patch() {
        assert!(matches!(
            require_accel(&cfg(Accel::Kvm), &x86()),
            Err(Error::Config(_))
        ));
        assert_eq!(
            require_accel(&cfg(Accel::Kvm), &m1()).unwrap().0,
            Accel::Kvm
        );
        // Experimental (4K) host with the patch: allowed, with a warning only.
        let mut axion = m1();
        axion.page_size = 4096;
        assert_eq!(
            require_accel(&cfg(Accel::Kvm), &axion).unwrap().0,
            Accel::Kvm
        );
        assert_eq!(
            require_accel(&cfg(Accel::Auto), &axion).unwrap().0,
            Accel::Tcg
        );
        assert_eq!(
            require_accel(&cfg(Accel::Tcg), &x86()).unwrap().0,
            Accel::Tcg
        );
    }

    #[test]
    fn recommend_kvm_m1() {
        let r = recommend(&m1());
        assert!(r.feasible, "{r:?}");
        assert_eq!(r.accel, Accel::Kvm);
        assert_eq!(
            (r.memory_mb, r.cpus, r.tb_size_mb, r.gfx),
            (6144, 6, 0, true)
        );
        assert_eq!(r.estimated_host_mb, 6144 + 4096 + 1024);
        assert!(r.warnings[0].contains("estimates"));
        // 4-core host: leave 2 for QEMU/GPU.
        let mut small = m1();
        small.cpus = 4;
        assert_eq!(recommend(&small).cpus, 2);
        // 10 GB available: drop guest RAM to the 4 GiB minimum, keep the GPU.
        small.mem_available_mb = Some(10 * 1024);
        let r = recommend(&small);
        assert_eq!((r.memory_mb, r.gfx, r.feasible), (4096, true, true));
    }

    #[test]
    fn recommend_tcg_budget() {
        let r = recommend(&x86());
        assert!(r.feasible);
        assert_eq!(r.accel, Accel::Tcg);
        assert_eq!(
            (r.memory_mb, r.cpus, r.tb_size_mb, r.gfx),
            (4096, 8, 2048, true)
        );
        assert_eq!(r.estimated_host_mb, 4096 + 2048 + 4096 + 1024);

        // 10 GB: smaller TCG cache.
        let mut h = x86();
        h.mem_available_mb = Some(10 * 1024);
        let r = recommend(&h);
        assert_eq!((r.tb_size_mb, r.gfx, r.feasible), (1024, true, true));
        assert!(r.warnings.iter().any(|w| w.contains("cache reduced")));

        // 6 GB: no room for the GPU stack.
        h.mem_available_mb = Some(6 * 1024);
        let r = recommend(&h);
        assert_eq!((r.tb_size_mb, r.gfx, r.feasible), (1024, false, true));

        // 4 GB: not feasible.
        h.mem_available_mb = Some(4 * 1024);
        let r = recommend(&h);
        assert!(!r.feasible);
        assert!(r.warnings.iter().any(|w| w.contains("needed")));

        // 4 threads: SMP 2 and a warning.
        let mut h = x86();
        h.cpus = 4;
        let r = recommend(&h);
        assert_eq!(r.cpus, 2);
        assert!(r.warnings.iter().any(|w| w.contains("minimum")));
    }

    #[test]
    fn recommend_flags_small_shm_and_non_linux() {
        let mut h = x86();
        h.shm_free_mb = Some(64);
        let r = recommend(&h);
        assert!(r
            .warnings
            .iter()
            .any(|w| w.contains("MACBOX_VPHONE_MEMFD=1")));
        // 16K hosts use a memfd, so /dev/shm does not matter.
        let mut m = m1();
        m.shm_free_mb = Some(64);
        assert!(!recommend(&m)
            .warnings
            .iter()
            .any(|w| w.contains("/dev/shm")));

        let mut mac = x86();
        mac.os = "macos".into();
        mac.mem_total_mb = None;
        mac.mem_available_mb = None;
        let r = recommend(&mac);
        assert!(!r.feasible);
        assert!(r.warnings.iter().any(|w| w.contains("Linux hosts only")));
    }

    #[test]
    fn detect_runs_on_this_host() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = VphoneConfig {
            vm_dir: dir.path().join("not/yet/created"),
            ..VphoneConfig::default()
        };
        let caps = detect(&cfg);
        assert_eq!(caps.arch, std::env::consts::ARCH);
        assert!(caps.page_size >= 4096);
        assert!(caps.cpus >= 1);
        // Real statvfs through the nearest existing ancestor.
        assert!(caps.disk_free_mb_vm_dir.is_some());
        if cfg!(not(target_os = "linux")) {
            assert_eq!(caps.dev_kvm, KvmStatus::Absent);
            assert_eq!(caps.mem_total_mb, None);
        }
    }

    #[test]
    fn kvm_probe_code_path_on_non_kvm_files() {
        let mut notes = vec![];
        assert_eq!(
            probe_kvm_at(c"/definitely/not/dev/kvm", &mut notes),
            KvmStatus::Absent
        );
        // A regular file opens, but KVM_CHECK_EXTENSION fails (ENOTTY): all caps read as 0.
        let f = tempfile::NamedTempFile::new().unwrap();
        let c = std::ffi::CString::new(f.path().to_str().unwrap()).unwrap();
        assert_eq!(probe_kvm_at(&c, &mut notes), KvmStatus::PresentUnpatched);
        assert!(notes.is_empty());
    }

    #[test]
    fn free_bytes_matches_statvfs_on_tempdir() {
        let dir = tempfile::tempdir().unwrap();
        assert!(free_bytes(dir.path()).unwrap() > 0);
        assert_eq!(free_bytes(Path::new("/definitely/not/here")), None);
    }
}
