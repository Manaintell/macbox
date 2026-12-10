//! Environment capture: which backend, on what host, with which versions.
//!
//! Host facts are best effort and never fail: a fact that cannot be read is `None`.
//! - Linux: `/proc/cpuinfo` (`model name`, else `Hardware`/`Processor`), `/proc/meminfo`
//!   (`MemTotal`), `/proc/sys/kernel/osrelease`.
//! - macOS: `sysctl -n machdep.cpu.brand_string`, `hw.memsize`, `kern.osrelease` (spawned with
//!   a 5 s timeout each).
//! - CPU count: `std::thread::available_parallelism` everywhere.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Timeout for each host probe subprocess (`sysctl`, `qemu --version`).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// What was benchmarked and where.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EnvInfo {
    /// Backend name as given by the caller (e.g. `vphone-tcg`, `local-sim`).
    pub backend: String,
    pub host: HostInfo,
    pub versions: Versions,
    /// Free-form notes (instance type, power source, "other VMs running", ...).
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Host machine facts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInfo {
    /// `std::env::consts::OS`, e.g. `linux`, `macos`.
    pub os: String,
    /// `std::env::consts::ARCH`, e.g. `x86_64`, `aarch64`.
    pub arch: String,
    pub cpu_model: Option<String>,
    /// Logical CPUs available to this process.
    pub cpus: Option<u32>,
    /// Total physical memory in MiB.
    pub mem_mb: Option<u64>,
    /// Kernel release (`uname -r` equivalent).
    pub kernel: Option<String>,
}

/// Software versions relevant to the numbers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// `CARGO_PKG_VERSION` of macbox-bench.
    pub macbox: String,
    /// macbox git revision embedded at build time (`MACBOX_GIT_SHA`), when known.
    pub macbox_git_sha: Option<String>,
    /// First line of `qemu-system-aarch64 --version`, when known.
    pub qemu: Option<String>,
}

impl Versions {
    /// Versions of this build; `qemu` left `None`.
    pub fn current() -> Versions {
        Versions {
            macbox: env!("CARGO_PKG_VERSION").to_string(),
            macbox_git_sha: option_env!("MACBOX_GIT_SHA").map(str::to_string),
            qemu: None,
        }
    }
}

impl HostInfo {
    /// Probe the current host (never fails; unknown facts are `None`).
    pub async fn detect() -> HostInfo {
        let cpus = std::thread::available_parallelism()
            .ok()
            .and_then(|n| u32::try_from(n.get()).ok());
        let mut h = HostInfo {
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            cpu_model: None,
            cpus,
            mem_mb: None,
            kernel: None,
        };
        if cfg!(target_os = "linux") {
            if let Ok(s) = tokio::fs::read_to_string("/proc/cpuinfo").await {
                h.cpu_model = parse_cpuinfo_model(&s);
            }
            if let Ok(s) = tokio::fs::read_to_string("/proc/meminfo").await {
                h.mem_mb = parse_meminfo_total_kb(&s).map(|kb| kb / 1024);
            }
            if let Ok(s) = tokio::fs::read_to_string("/proc/sys/kernel/osrelease").await {
                h.kernel = non_empty(s.trim());
            }
        } else if cfg!(target_os = "macos") {
            h.cpu_model = sysctl("machdep.cpu.brand_string").await;
            h.mem_mb = sysctl("hw.memsize")
                .await
                .and_then(|s| s.parse::<u64>().ok())
                .map(|b| b / (1024 * 1024));
            h.kernel = sysctl("kern.osrelease").await;
        }
        h
    }
}

impl EnvInfo {
    /// Capture the environment for `backend`: probes the host, fills [`Versions::current`].
    pub async fn detect(backend: impl Into<String>) -> EnvInfo {
        EnvInfo {
            backend: backend.into(),
            host: HostInfo::detect().await,
            versions: Versions::current(),
            notes: Vec::new(),
        }
    }

    /// A stable string identifying the host hardware/OS, used by
    /// [`crate::compare_markdown`] to decide whether ratios are meaningful.
    pub fn host_fingerprint(&self) -> String {
        let h = &self.host;
        format!(
            "{}/{}/{}/{}cpu/{}MiB/{}",
            h.os,
            h.arch,
            h.cpu_model.as_deref().unwrap_or("?"),
            h.cpus.map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
            h.mem_mb
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".into()),
            h.kernel.as_deref().unwrap_or("?"),
        )
    }
}

fn non_empty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

async fn run_probe(program: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(PROBE_TIMEOUT, cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

async fn sysctl(key: &str) -> Option<String> {
    let bin = if Path::new("/usr/sbin/sysctl").exists() {
        "/usr/sbin/sysctl"
    } else {
        "sysctl"
    };
    run_probe(Path::new(bin), &["-n", key]).await
}

/// First line of `<qemu_binary> --version` (5 s timeout), e.g.
/// `QEMU emulator version 9.2.0`. `None` if it cannot be run.
pub async fn qemu_version(qemu_binary: &Path) -> Option<String> {
    run_probe(qemu_binary, &["--version"]).await
}

/// CPU model from `/proc/cpuinfo` text: `model name` (x86, some arm64), else `Hardware`,
/// else `Processor`. arm64 kernels often expose none of these; then `None`.
pub fn parse_cpuinfo_model(cpuinfo: &str) -> Option<String> {
    for key in ["model name", "Hardware", "Processor"] {
        for line in cpuinfo.lines() {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim() == key {
                    if let Some(v) = non_empty(v.trim()) {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

/// `MemTotal` in kB from `/proc/meminfo` text.
pub fn parse_meminfo_total_kb(meminfo: &str) -> Option<u64> {
    parse_kb_field(meminfo, "MemTotal")
}

/// `VmRSS` in kB from `/proc/<pid>/status` text (`VmRSS:   123456 kB`).
pub fn parse_vm_rss_kb(status: &str) -> Option<u64> {
    parse_kb_field(status, "VmRSS")
}

fn parse_kb_field(text: &str, field: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.trim() != field {
            return None;
        }
        let mut parts = v.split_whitespace();
        let n = parts.next()?.parse::<u64>().ok()?;
        match parts.next() {
            None | Some("kB") => Some(n),
            Some(_) => None,
        }
    })
}

/// Resident set size of process `pid` in kB, from `VmRSS` in `/proc/<pid>/status`.
///
/// Linux only; returns `None` on other OSes, for a missing process, or when the kernel does
/// not report `VmRSS` (kernel threads). VmRSS = RssAnon + RssFile + RssShmem
/// (docs.kernel.org/filesystems/proc.html, Table 1-2); guest RAM in memfd/shm counts in
/// RssShmem. This is a blocking read of a small procfs file.
pub fn process_rss_kb(pid: u32) -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_vm_rss_kb(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vm_rss_parsing() {
        let status =
            "Name:\tqemu-system-aar\nVmPeak:\t 9000000 kB\nVmRSS:\t 4123456 kB\nRssAnon:\t 1 kB\n";
        assert_eq!(parse_vm_rss_kb(status), Some(4_123_456));
        assert_eq!(parse_vm_rss_kb("Name:\tkthreadd\n"), None);
        assert_eq!(parse_vm_rss_kb("VmRSS:\tlots kB\n"), None);
        assert_eq!(parse_vm_rss_kb("VmRSS:\t12 MB\n"), None);
        assert_eq!(parse_vm_rss_kb(""), None);
    }

    #[test]
    fn meminfo_and_cpuinfo() {
        assert_eq!(
            parse_meminfo_total_kb("MemTotal:       16318480 kB\nMemFree: 1 kB\n"),
            Some(16_318_480)
        );
        let x86 = "processor\t: 0\nmodel name\t: AMD EPYC 9B45\nflags\t: x\n";
        assert_eq!(parse_cpuinfo_model(x86).as_deref(), Some("AMD EPYC 9B45"));
        let arm = "processor\t: 0\nBogoMIPS\t: 48.00\nCPU part\t: 0xd4f\n";
        assert_eq!(parse_cpuinfo_model(arm), None);
        assert_eq!(
            parse_cpuinfo_model("Hardware\t: BCM2835\n").as_deref(),
            Some("BCM2835")
        );
        assert_eq!(parse_cpuinfo_model("model name\t:   \n"), None);
    }

    #[test]
    fn rss_of_self() {
        let rss = process_rss_kb(std::process::id());
        if cfg!(target_os = "linux") {
            assert!(rss.unwrap_or(0) > 0);
        } else {
            assert_eq!(rss, None);
        }
        assert_eq!(process_rss_kb(u32::MAX), None);
    }

    #[tokio::test]
    async fn detect_host_is_best_effort() {
        let e = EnvInfo::detect("fake").await;
        assert_eq!(e.backend, "fake");
        assert_eq!(e.host.os, std::env::consts::OS);
        assert!(e.host.cpus.unwrap_or(1) >= 1);
        assert_eq!(e.versions.macbox, env!("CARGO_PKG_VERSION"));
        assert!(e.host_fingerprint().starts_with(std::env::consts::OS));
        assert_eq!(qemu_version(Path::new("/nonexistent/qemu")).await, None);
    }
}
