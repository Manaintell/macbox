//! Process-level checkpoint/restore of the whole QEMU process with [CRIU](https://criu.org),
//! the snapshot mechanism vphone-ios-runner uses in its CI (restore in 2.7 s with WDA ready,
//! docs/04-measurements.md:182-197) because QEMU's own `savevm` cannot work with vphone
//! (raw writable nvram/SEPStorage drives; reims-vgpu state blocks migration,
//! docs/07-limits-and-next-steps.md:24-26).
//!
//! The recipe is vphone-ios-runner `perf/gcp/criu-try.sh` (cited as `criu-try.sh:<line>`):
//!
//! - **dump** (`:46-56`): QMP `stop`, check no `/dev/vhost-vsock` fd is left (`:50`), then
//!   `criu dump -t <pid> -D <img> -o dump.log -v2 --tcp-established --ext-unix-sk
//!   --file-locks --link-remap --ghost-limit 16G` (`:51-52`). QEMU is gone afterwards. Copy
//!   `Disk.qcow2` (`cp --sparse=always`, `:55`: "QEMU's qcow2 caches were in the dumped memory,
//!   the file must match them") and `serial.log` (`:56`: "CRIU checks the size of every file
//!   the process has open") into the image directory.
//! - **restore** (`:58-66`): copy both files back (`:61-62`), then `criu restore -D <img>
//!   -o restore.log -v2 -d --tcp-established --ext-unix-sk --file-locks --link-remap` (`:63`),
//!   then QMP `cont` (`:65`).
//!
//! # Requirements (checked by [`CriuSupport::check`] and the backend)
//!
//! - Linux, a `criu` binary (`$MACBOX_VPHONE_CRIU` or `criu` on `PATH`), and **root**: the
//!   runner always runs `sudo criu` (`:51,63`). CRIU's unprivileged mode
//!   (`CAP_CHECKPOINT_RESTORE`) is not exercised by any upstream script, so it is reported
//!   ([`CriuSupport::cap_checkpoint_restore`]) but not relied on.
//! - **TCG only.** The runner's checkpoints are of TCG + lavapipe QEMUs ("TCG and lavapipe keep
//!   all state in memory", 04-measurements.md:184); a KVM QEMU holds `/dev/kvm` VM and vCPU
//!   fds whose kernel state CRIU does not dump. macbox refuses KVM checkpoints.
//! - **vsock:** `vhost` mode needs a QEMU with the `VPHONE_VSOCK_DETACH` patch
//!   (vphone-ios-runner `ci/qemu-patches/0004-*.patch`, `0006-*.patch`) started with
//!   `VPHONE_VSOCK_DETACH=1` in its environment (criu-try.sh:36): QMP `stop` then closes
//!   `/dev/vhost-vsock`. macbox's QEMU inherits the macbox process environment, so export it
//!   there. Without it the fd stays open after `stop` and the checkpoint is refused.
//!   `uds` vsock and `CID=0` were never checkpointed upstream (criu-try.sh:3-5 names only
//!   CID=0 and the detach patch); with uds macbox tries, relying on `--ext-unix-sk`.
//! - **GPU process isolation off** (untested otherwise): the upstream CRIU launches set
//!   `GFX_ISOLATION=off` (criu-try.sh:37), so reims-vgpu runs inside QEMU instead of per-task
//!   processes. With isolation on (run-vphone.sh's default) those processes are part of the
//!   dumped tree; no upstream script exercised that, and macbox logs a warning. Export
//!   `GFX_ISOLATION=off` before boot to match the recipe. The CI path (ci/vphone-snapshot.sh)
//!   checkpoints through podman instead and puts `ghost-limit 16G`, `link-remap` and
//!   `tcp-close` in `/etc/criu/*.conf` (vphone-snapshot.sh:117-119); macbox passes the
//!   criu-try.sh flags on the command line.
//! - A `Disk.qcow2` overlay in `vm_dir`: a raw `Disk.img` would keep changing after the dump.
//!   `nvram.bin` and `SEPStorage` are not copied, as in the runner.
//! - QEMU started by this backend (or restored by it): its pid must be known. The backend
//!   starts QEMU with `setsid` like criu-try.sh:39, so the dumped tree owns its session.
//! - Guest RAM in an unlinked `/dev/shm` file needs `--ghost-limit 16G` (docs/05-pitfalls.md:119).
//!   A memfd backend (16 KiB hosts or `MACBOX_VPHONE_MEMFD=1`) was never checkpointed upstream.
//! - Restore reuses the original pids (CRIU), so the pid must be free; the image holds the
//!   whole guest RAM (about 11 GB for an 8 GiB guest, 04-measurements.md:191).
//!
//! Verified upstream on x86 GCP/laptop hosts only; macbox's implementation of this recipe has
//! not been run against a real VM.

use std::path::{Path, PathBuf};
use std::time::Duration;

use macbox_core::{Accel, Error, Result, VsockMode};
use serde::{Deserialize, Serialize};

/// Overrides the `criu` binary (absolute path or a name on `PATH`).
pub const ENV_CRIU: &str = "MACBOX_VPHONE_CRIU";
/// Linux capability number of `CAP_CHECKPOINT_RESTORE` (`include/uapi/linux/capability.h`).
pub const CAP_CHECKPOINT_RESTORE: u32 = 40;
/// Metadata file macbox writes next to the CRIU images.
pub const META_FILE: &str = "macbox-checkpoint.json";
/// `criu dump` limit. The runner measured 8-10 s for an 11 GB image
/// (04-measurements.md:191); this leaves room for slow disks.
pub const DUMP_TIMEOUT: Duration = Duration::from_secs(600);
/// `criu restore` limit (2.7-20 s measured, 04-measurements.md:192,196 and vphone-ios-runner.md).
pub const RESTORE_TIMEOUT: Duration = Duration::from_secs(300);
/// `cp --sparse=always` of a Disk.qcow2 overlay.
pub const COPY_TIMEOUT: Duration = Duration::from_secs(600);

/// `criu dump` arguments (criu-try.sh:51-52).
pub fn dump_args(pid: u32, dir: &Path) -> Vec<String> {
    let mut a = vec![
        "dump".to_string(),
        "-t".into(),
        pid.to_string(),
        "-D".into(),
        dir.to_string_lossy().into_owned(),
    ];
    a.extend(
        [
            "-o",
            "dump.log",
            "-v2",
            "--tcp-established",
            "--ext-unix-sk",
            "--file-locks",
            "--link-remap",
            "--ghost-limit",
            "16G",
        ]
        .map(String::from),
    );
    a
}

/// `criu restore` arguments (criu-try.sh:63).
pub fn restore_args(dir: &Path) -> Vec<String> {
    let mut a = vec![
        "restore".to_string(),
        "-D".into(),
        dir.to_string_lossy().into_owned(),
    ];
    a.extend(
        [
            "-o",
            "restore.log",
            "-v2",
            "-d",
            "--tcp-established",
            "--ext-unix-sk",
            "--file-locks",
            "--link-remap",
        ]
        .map(String::from),
    );
    a
}

/// What this host offers for CRIU.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CriuSupport {
    /// Running on Linux.
    pub linux: bool,
    /// The resolved `criu` binary.
    pub criu: Option<PathBuf>,
    /// Effective uid is 0.
    pub root: bool,
    /// `CAP_CHECKPOINT_RESTORE` is in this process's effective set (informational).
    pub cap_checkpoint_restore: bool,
}

impl CriuSupport {
    /// Probe this process and host.
    pub fn detect() -> Self {
        let linux = cfg!(target_os = "linux");
        let criu = match std::env::var(ENV_CRIU) {
            Ok(v) if !v.is_empty() => {
                let p = PathBuf::from(&v);
                if p.is_absolute() {
                    p.is_file().then_some(p)
                } else {
                    find_in_path(&v)
                }
            }
            _ => find_in_path("criu"),
        };
        #[cfg(unix)]
        // SAFETY: geteuid has no preconditions.
        let root = unsafe { libc::geteuid() } == 0;
        #[cfg(not(unix))]
        let root = false;
        let cap_checkpoint_restore = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| parse_cap_eff(&s))
            .is_some_and(|m| has_cap(m, CAP_CHECKPOINT_RESTORE));
        CriuSupport {
            linux,
            criu,
            root,
            cap_checkpoint_restore,
        }
    }

    /// The `criu` binary if every requirement holds, else why not.
    pub fn check(&self) -> Result<PathBuf> {
        if !self.linux {
            return Err(Error::unsupported(
                "vphone",
                "CRIU checkpoint/restore needs a Linux host",
            ));
        }
        let Some(criu) = self.criu.clone() else {
            return Err(Error::tool_missing(
                "criu",
                format!(
                    "install CRIU (https://criu.org) or set {ENV_CRIU} to its path; \
                     vphone-ios-runner checkpoints QEMU with it (perf/gcp/criu-try.sh)"
                ),
            ));
        };
        if !self.root {
            return Err(Error::unsupported(
                "vphone",
                format!(
                    "CRIU checkpoint/restore must run as root: vphone-ios-runner runs `sudo criu` \
                     (perf/gcp/criu-try.sh:51,63); CRIU's unprivileged mode with \
                     CAP_CHECKPOINT_RESTORE (present here: {}) is not exercised upstream",
                    self.cap_checkpoint_restore
                ),
            ));
        }
        Ok(criu)
    }
}

/// Refuse configurations the recipe does not cover.
pub fn check_vm(accel: Accel, vm_dir: &Path) -> Result<()> {
    if accel == Accel::Kvm {
        return Err(Error::unsupported(
            "vphone",
            "CRIU checkpoint of a KVM QEMU: upstream only checkpointed TCG QEMUs \
             (vphone-ios-runner docs/04-measurements.md:184); /dev/kvm VM and vCPU state is \
             kernel state CRIU does not dump",
        ));
    }
    if !vm_dir.join("Disk.qcow2").is_file() {
        return Err(Error::unsupported(
            "vphone",
            format!(
                "CRIU checkpoint needs a Disk.qcow2 overlay in {} (qemu-img create -f qcow2 -F \
                 raw -b Disk.img Disk.qcow2): the dumped memory holds qcow2 caches that must \
                 match the saved overlay (criu-try.sh:54-55)",
                vm_dir.display()
            ),
        ));
    }
    Ok(())
}

/// The `CapEff:` mask from `/proc/<pid>/status` text.
pub fn parse_cap_eff(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("CapEff:"))
        .and_then(|v| u64::from_str_radix(v.trim(), 16).ok())
}

/// Whether capability `cap` is set in `mask`.
pub fn has_cap(mask: u64, cap: u32) -> bool {
    cap < 64 && mask & (1u64 << cap) != 0
}

/// Count fds of `pid` that point at `/dev/vhost-vsock` (criu-try.sh:50 does
/// `ls -la /proc/<pid>/fd | grep -c vhost-vsock`).
pub fn vhost_vsock_fds(pid: u32) -> std::io::Result<usize> {
    count_fds_matching(Path::new(&format!("/proc/{pid}/fd")), "vhost-vsock")
}

/// Count entries of an fd directory whose link target contains `needle`.
pub fn count_fds_matching(fd_dir: &Path, needle: &str) -> std::io::Result<usize> {
    let mut n = 0;
    for entry in std::fs::read_dir(fd_dir)? {
        let Ok(entry) = entry else { continue };
        if let Ok(target) = std::fs::read_link(entry.path()) {
            if target.to_string_lossy().contains(needle) {
                n += 1;
            }
        }
    }
    Ok(n)
}

/// What macbox records about a checkpoint (`<dir>/macbox-checkpoint.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointMeta {
    /// QEMU's pid; CRIU restores the same pid.
    pub pid: u32,
    /// `tcg` (KVM is refused).
    pub accel: String,
    /// `uds` or `vhost`.
    pub vsock: String,
    /// Guest CID at dump time.
    pub cid: u32,
    /// The VM directory whose Disk.qcow2 / serial.log were saved.
    pub vm_dir: PathBuf,
    /// Seconds since the Unix epoch.
    pub created_unix: u64,
}

impl CheckpointMeta {
    /// Metadata for a dump of `pid`.
    pub fn new(pid: u32, accel: Accel, vsock: VsockMode, cid: u32, vm_dir: &Path) -> Self {
        CheckpointMeta {
            pid,
            accel: match accel {
                Accel::Kvm => "kvm",
                _ => "tcg",
            }
            .into(),
            vsock: match vsock {
                VsockMode::Uds => "uds",
                VsockMode::Vhost => "vhost",
            }
            .into(),
            cid,
            vm_dir: vm_dir.to_path_buf(),
            created_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        }
    }

    /// Read `<dir>/macbox-checkpoint.json`.
    pub fn read(dir: &Path) -> Result<Self> {
        let p = dir.join(META_FILE);
        let data = std::fs::read(&p).map_err(|e| {
            Error::NotFound(format!(
                "{}: {e} (not a macbox checkpoint directory)",
                p.display()
            ))
        })?;
        Ok(serde_json::from_slice(&data)?)
    }

    /// Write `<dir>/macbox-checkpoint.json`.
    pub fn write(&self, dir: &Path) -> Result<()> {
        std::fs::write(dir.join(META_FILE), serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
}

/// Run `program args` with a timeout. On failure the error carries the tail of
/// `<log_dir>/<log_name>` (CRIU writes its `-o` log into the `-D` directory).
pub async fn run_logged(
    program: &Path,
    args: &[String],
    timeout: Duration,
    log: Option<&Path>,
) -> Result<()> {
    let desc = format!("{} {}", program.display(), args.join(" "));
    tracing::info!(command = %desc, "running");
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = match tokio::time::timeout(timeout, cmd.output()).await {
        Err(_) => return Err(Error::Timeout(timeout, desc)),
        Ok(r) => r.map_err(|e| Error::Process {
            command: desc.clone(),
            code: None,
            stderr: e.to_string(),
        })?,
    };
    if out.status.success() {
        return Ok(());
    }
    let mut stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if let Some(log) = log {
        if let Ok(data) = std::fs::read(log) {
            let start = data.len().saturating_sub(3000);
            stderr.push_str(&format!(
                "\n{} tail:\n{}",
                log.display(),
                String::from_utf8_lossy(&data[start..]).trim()
            ));
        }
    }
    Err(Error::Process {
        command: desc,
        code: out.status.code(),
        stderr,
    })
}

/// Find an executable `name` on `PATH`.
pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dump_and_restore_flags_match_the_runner() {
        assert_eq!(
            dump_args(4242, Path::new("/img")),
            [
                "dump",
                "-t",
                "4242",
                "-D",
                "/img",
                "-o",
                "dump.log",
                "-v2",
                "--tcp-established",
                "--ext-unix-sk",
                "--file-locks",
                "--link-remap",
                "--ghost-limit",
                "16G"
            ]
        );
        assert_eq!(
            restore_args(Path::new("/img")),
            [
                "restore",
                "-D",
                "/img",
                "-o",
                "restore.log",
                "-v2",
                "-d",
                "--tcp-established",
                "--ext-unix-sk",
                "--file-locks",
                "--link-remap"
            ]
        );
    }

    #[test]
    fn capabilities_parse() {
        let status = "Name:\tqemu\nCapInh:\t0000000000000000\nCapEff:\t000001ffffffffff\n";
        let m = parse_cap_eff(status).unwrap();
        assert!(has_cap(m, CAP_CHECKPOINT_RESTORE));
        assert!(has_cap(m, 19)); // CAP_SYS_PTRACE
        let m = parse_cap_eff("CapEff:\t0000000000000000\n").unwrap();
        assert!(!has_cap(m, CAP_CHECKPOINT_RESTORE));
        assert_eq!(parse_cap_eff("CapEff:\tzz\n"), None);
        assert_eq!(parse_cap_eff(""), None);
        assert!(!has_cap(u64::MAX, 64));
    }

    #[test]
    fn support_check_order() {
        let mut s = CriuSupport {
            linux: false,
            criu: None,
            root: false,
            cap_checkpoint_restore: true,
        };
        assert!(matches!(s.check(), Err(Error::Unsupported { .. })));
        s.linux = true;
        assert!(matches!(s.check(), Err(Error::ToolMissing { .. })));
        s.criu = Some("/usr/sbin/criu".into());
        let e = s.check().unwrap_err();
        assert!(e.to_string().contains("sudo criu"), "{e}");
        s.root = true;
        assert_eq!(s.check().unwrap(), PathBuf::from("/usr/sbin/criu"));
        // This host: never panics.
        let _ = CriuSupport::detect();
    }

    #[test]
    fn vm_checks() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(
            check_vm(Accel::Kvm, d.path()),
            Err(Error::Unsupported { .. })
        ));
        assert!(check_vm(Accel::Tcg, d.path())
            .unwrap_err()
            .to_string()
            .contains("Disk.qcow2"));
        std::fs::write(d.path().join("Disk.qcow2"), b"").unwrap();
        check_vm(Accel::Tcg, d.path()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn fd_scan_counts_matching_links() {
        let d = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/dev/vhost-vsock", d.path().join("3")).unwrap();
        std::os::unix::fs::symlink("/dev/null", d.path().join("4")).unwrap();
        std::os::unix::fs::symlink("/dev/vhost-vsock", d.path().join("7")).unwrap();
        assert_eq!(count_fds_matching(d.path(), "vhost-vsock").unwrap(), 2);
        assert!(count_fds_matching(&d.path().join("nope"), "x").is_err());
    }

    #[test]
    fn meta_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(
            CheckpointMeta::read(d.path()),
            Err(Error::NotFound(_))
        ));
        let m = CheckpointMeta::new(77, Accel::Tcg, VsockMode::Vhost, 3, Path::new("/vm"));
        m.write(d.path()).unwrap();
        let r = CheckpointMeta::read(d.path()).unwrap();
        assert_eq!(r, m);
        assert_eq!((r.accel.as_str(), r.vsock.as_str()), ("tcg", "vhost"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_logged_reports_exit_and_log_tail() {
        let d = tempfile::tempdir().unwrap();
        let log = d.path().join("dump.log");
        std::fs::write(&log, "Error (criu/files-reg.c): bad size\n").unwrap();
        let sh = PathBuf::from("/bin/sh");
        let e = run_logged(
            &sh,
            &["-c".into(), "echo oops >&2; exit 4".into()],
            Duration::from_secs(10),
            Some(&log),
        )
        .await
        .unwrap_err();
        match e {
            Error::Process { code, stderr, .. } => {
                assert_eq!(code, Some(4));
                assert!(
                    stderr.contains("oops") && stderr.contains("bad size"),
                    "{stderr}"
                );
            }
            other => panic!("{other:?}"),
        }
        run_logged(
            &sh,
            &["-c".into(), "true".into()],
            Duration::from_secs(10),
            None,
        )
        .await
        .unwrap();
        assert!(matches!(
            run_logged(
                &sh,
                &["-c".into(), "sleep 5".into()],
                Duration::from_millis(200),
                None
            )
            .await,
            Err(Error::Timeout(..))
        ));
        assert!(find_in_path("sh").is_some());
        assert!(find_in_path("definitely-not-a-binary-xyz").is_none());
    }
}
