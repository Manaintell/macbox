//! [`VphoneBackend`]: [`DeviceBackend`] for an iOS guest under vphone-linux QEMU.
//!
//! - boot: if vphoned already answers, just unlock. Otherwise spawn `run-vphone.sh`
//!   (detached into its own process group, output to `vm_dir/serial.log`), poll
//!   `/v1/health` until `boot_timeout_secs`, failing fast if QEMU exits, then unlock.
//! - install / launch / terminate / screenshot / tap / swipe / buttons / logs / shutdown go
//!   through vphoned; screenshot falls back to a QMP `screendump` if vphoned fails.
//! - ui_tree / type_text need WebDriverAgent (vphoned has no RPC for either), reached
//!   through the `-nic ... hostfwd` port forward when `wda_port` is set. With `wda_port` set,
//!   boot also brings WDA up in the guest ([`crate::wda::bring_up`]: install, generated
//!   `.xctestconfiguration`, FrontBoard launch, wait for `/status`), unless
//!   `MACBOX_VPHONE_WDA=0`. Options come from `MACBOX_VPHONE_WDA_*` ([`WdaOptions`]).
//! - [`VphoneBackend::save_snapshot`] is unsupported: vphone's raw writable drives make
//!   QEMU internal snapshots impossible (see [`crate::launcher`]). Process-level snapshots go
//!   through CRIU instead: [`VphoneBackend::checkpoint`] / [`VphoneBackend::restore`]
//!   (requirements in [`crate::criu`]).
//! - The accelerator is resolved per boot from the host's capabilities
//!   ([`crate::caps::resolve_accel`]); the launch mode comes from
//!   `MACBOX_VPHONE_LAUNCH` / `MACBOX_VPHONE_MEMFD` ([`crate::launcher::LaunchOptions`]).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, LogLine, LogQuery, Platform, Point, Result,
    Screenshot, Swipe, UiNode, VphoneConfig,
};
use macbox_wda::WdaClient;
use tokio::process::Child;
use tokio::sync::Mutex;

use crate::caps;
use crate::criu::{self, CheckpointMeta, CriuSupport};
use crate::launcher::{self, LaunchMode, LaunchOptions};
use crate::qmp::{validate_snapshot_name, QmpClient, ScreendumpFormat};
use crate::vphoned::VphonedClient;
use crate::wda::{self as wda_up, WdaBringUp, WdaOptions};

const NAME: &str = "vphone";
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const UNLOCK_TRIES: u32 = 3;
const SWIPE_STEPS: u32 = 20;
const DEFAULT_SWIPE_SECONDS: f64 = 0.3;
/// Buttons vphoned's `input.button` accepts (docs/research/vphone-linux.md).
pub const BUTTONS: &[&str] = &["home", "power", "wake", "volume-up", "volume-down"];

/// iOS under vphone-linux QEMU.
pub struct VphoneBackend {
    cfg: VphoneConfig,
    vphoned: VphonedClient,
    wda: Option<WdaClient>,
    child: Mutex<Option<Child>>,
    /// pid of a QEMU restored by [`VphoneBackend::restore`] (not our child).
    restored_pid: Mutex<Option<u32>>,
    launch_opts: std::result::Result<LaunchOptions, String>,
    wda_opts: std::result::Result<WdaOptions, String>,
    wda_bring_up: Mutex<Option<WdaBringUp>>,
    boot_lock: Mutex<()>,
    qmp_lock: Mutex<()>,
    shutdown_grace: Duration,
    poll_interval: Duration,
}

impl std::fmt::Debug for VphoneBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VphoneBackend")
            .field("vm_dir", &self.cfg.vm_dir)
            .field("vphoned", &self.vphoned)
            .finish()
    }
}

impl VphoneBackend {
    /// Backend for the VM described by `cfg`. Nothing is started until [`DeviceBackend::boot`].
    pub fn new(cfg: VphoneConfig) -> Self {
        let vphoned = VphonedClient::from_config(&cfg);
        Self::with_client(cfg, vphoned)
    }

    /// Backend with an explicit vphoned client (custom transport, tests).
    pub fn with_client(cfg: VphoneConfig, vphoned: VphonedClient) -> Self {
        let wda = cfg
            .wda_port
            .map(|p| WdaClient::new(format!("http://127.0.0.1:{p}")));
        VphoneBackend {
            cfg,
            vphoned,
            wda,
            child: Mutex::new(None),
            restored_pid: Mutex::new(None),
            launch_opts: LaunchOptions::from_env().map_err(|e| e.to_string()),
            wda_opts: WdaOptions::from_env(),
            wda_bring_up: Mutex::new(None),
            boot_lock: Mutex::new(()),
            qmp_lock: Mutex::new(()),
            shutdown_grace: Duration::from_secs(120),
            poll_interval: POLL_INTERVAL,
        }
    }

    /// Override the launch options read from the environment at construction.
    pub fn set_launch_options(&mut self, opts: LaunchOptions) {
        self.launch_opts = Ok(opts);
    }

    /// Override the WebDriverAgent bring-up options read from the environment.
    pub fn set_wda_options(&mut self, opts: WdaOptions) {
        self.wda_opts = Ok(opts);
    }

    /// What the last boot's WebDriverAgent bring-up did, if it ran and succeeded.
    pub async fn wda_bring_up(&self) -> Option<WdaBringUp> {
        self.wda_bring_up.lock().await.clone()
    }

    /// Bring WebDriverAgent up when `wda_port` is set and the bring-up is enabled. Failure is
    /// an error: setting `wda_port` asks for WDA (`MACBOX_VPHONE_WDA=0` opts out).
    async fn ensure_wda(&self) -> Result<()> {
        let Some(client) = self.wda.as_ref() else {
            return Ok(());
        };
        let opts = self.wda_opts.clone().map_err(Error::Config)?;
        if !opts.enabled {
            return Ok(());
        }
        let r = wda_up::bring_up(&self.vphoned, client, &opts).await?;
        tracing::info!(?r, "WebDriverAgent up");
        *self.wda_bring_up.lock().await = Some(r);
        Ok(())
    }

    /// The configuration this backend was built from.
    pub fn config(&self) -> &VphoneConfig {
        &self.cfg
    }

    /// The vphoned client (for RPCs the trait does not cover).
    pub fn vphoned(&self) -> &VphonedClient {
        &self.vphoned
    }

    /// Save a QEMU internal snapshot. Always [`Error::Unsupported`] (after validating the
    /// name): QEMU's `savevm` needs every writable drive to support snapshots, and
    /// run-vphone.sh attaches nvram.bin (pflash and `aux-pci`) and SEPStorage as raw writable
    /// drives (run-vphone.sh:67,76,82), so `savevm` always fails.
    // TODO: support this once the launcher can put nvram/SEPStorage/aux behind qcow2
    // overlays (needs run-vphone.sh changes). Until then reset with a fresh Disk.qcow2 per
    // session or QEMU `-snapshot` (docs/research/vphone-linux.md:92).
    pub async fn save_snapshot(&self, name: &str) -> Result<()> {
        validate_snapshot_name(name)?;
        Err(Error::unsupported(
            NAME,
            "snapshot save: run-vphone.sh attaches nvram.bin and SEPStorage as raw writable \
             drives, which QEMU internal snapshots (savevm/loadvm) cannot handle; reset with a \
             fresh Disk.qcow2 overlay or `-snapshot` in extra_qemu_args instead",
        ))
    }

    /// Checkpoint the running QEMU process into `dir` with CRIU, following vphone-ios-runner's
    /// recipe (see [`crate::criu`] for the exact commands and every requirement). QEMU is
    /// **gone** afterwards; bring it back with [`VphoneBackend::restore`].
    ///
    /// Refused ([`Error::Unsupported`] / [`Error::ToolMissing`] / [`Error::Config`]) unless:
    /// Linux, `criu` present, running as root, TCG (not KVM), a `Disk.qcow2` overlay, a QEMU
    /// this backend started or restored, `dir` empty or absent, and no `/dev/vhost-vsock` fd
    /// left after QMP `stop` (vhost needs the `VPHONE_VSOCK_DETACH` QEMU patch). If the dump
    /// fails the VM is resumed with QMP `cont`.
    pub async fn checkpoint(&self, dir: &Path) -> Result<()> {
        let _g = self.boot_lock.lock().await;
        let criu_bin = CriuSupport::detect().check()?;
        let host = caps::detect(&self.cfg);
        let (accel, _) = caps::resolve_accel(&self.cfg, &host);
        criu::check_vm(accel, &self.cfg.vm_dir)?;
        let pid = self.qemu_pid().await.ok_or_else(|| {
            Error::unsupported(
                NAME,
                "checkpoint: no QEMU started or restored by this backend (its pid is needed)",
            )
        })?;
        if dir.exists() && std::fs::read_dir(dir)?.next().is_some() {
            return Err(Error::Config(format!(
                "checkpoint directory {} is not empty",
                dir.display()
            )));
        }
        std::fs::create_dir_all(dir)?;
        let dir = std::fs::canonicalize(dir)?;

        if self.cfg.gfx
            && std::env::var("GFX_ISOLATION").map_or(true, |v| v.is_empty() || v != "off")
        {
            tracing::warn!(
                "checkpoint with GPU process isolation on: upstream CRIU runs used \
                 GFX_ISOLATION=off (vphone-ios-runner perf/gcp/criu-try.sh:37); untested"
            );
        }
        let t0 = Instant::now();
        self.qmp_simple("stop").await?; // criu-try.sh:49
        match criu::vhost_vsock_fds(pid) {
            Ok(0) => {}
            Ok(n) => {
                self.qmp_cont_logged().await;
                return Err(Error::unsupported(
                    NAME,
                    format!(
                        "checkpoint: QEMU still holds {n} /dev/vhost-vsock fd(s) while stopped,                          which CRIU cannot dump. Use a QEMU with vphone-ios-runner's                          VPHONE_VSOCK_DETACH patches (ci/qemu-patches/0004, 0006) and export                          VPHONE_VSOCK_DETACH=1 before boot, or vsock = \"uds\""
                    ),
                ));
            }
            Err(e) => {
                self.qmp_cont_logged().await;
                return Err(Error::Config(format!(
                    "checkpoint: cannot inspect /proc/{pid}/fd: {e}"
                )));
            }
        }
        let dump = criu::run_logged(
            &criu_bin,
            &criu::dump_args(pid, &dir),
            criu::DUMP_TIMEOUT,
            Some(&dir.join("dump.log")),
        )
        .await;
        if let Err(e) = dump {
            // CRIU resumes the tasks it froze when a dump fails; the guest is still QMP-stopped.
            self.qmp_cont_logged().await;
            return Err(e);
        }
        tracing::info!(pid, elapsed = ?t0.elapsed(), "criu dump done; QEMU exited");
        self.forget_qemu(pid).await;
        // criu-try.sh:55-56: the overlay and serial log as of the dump.
        cp_sparse(&self.cfg.vm_dir.join("Disk.qcow2"), &dir.join("Disk.qcow2")).await?;
        let serial = self.serial_log();
        if serial.is_file() {
            std::fs::copy(&serial, dir.join("serial.log"))?;
        }
        CheckpointMeta::new(pid, accel, self.cfg.vsock, self.cfg.cid, &self.cfg.vm_dir)
            .write(&dir)?;
        tracing::info!(dir = %dir.display(), elapsed = ?t0.elapsed(), "vphone checkpoint saved");
        Ok(())
    }

    /// Restore a checkpoint made by [`VphoneBackend::checkpoint`]: put its `Disk.qcow2` and
    /// `serial.log` back into `vm_dir`, `criu restore -d`, QMP `cont`, then wait for vphoned
    /// (up to `boot_timeout_secs`) and unlock. Refused while any VM is running (it overwrites
    /// `Disk.qcow2`), or when the checkpoint belongs to another `vm_dir`/CID.
    pub async fn restore(&self, dir: &Path) -> Result<()> {
        let _g = self.boot_lock.lock().await;
        let criu_bin = CriuSupport::detect().check()?;
        let meta = CheckpointMeta::read(dir)?;
        if meta.vm_dir != self.cfg.vm_dir || meta.cid != self.cfg.cid {
            return Err(Error::Config(format!(
                "checkpoint {} is for vm_dir {} CID {}, this backend has {} CID {}",
                dir.display(),
                meta.vm_dir.display(),
                meta.cid,
                self.cfg.vm_dir.display(),
                self.cfg.cid
            )));
        }
        if meta.accel != "tcg" {
            return Err(Error::unsupported(NAME, "restore of a non-TCG checkpoint"));
        }
        if self.child_running().await? || self.qmp_alive().await || self.restored_alive().await {
            return Err(Error::Config(
                "a vphone VM is running; shut it down before restoring (restore overwrites \
                 Disk.qcow2)"
                    .into(),
            ));
        }
        if pid_alive(meta.pid) {
            return Err(Error::Config(format!(
                "pid {} is in use; CRIU restores QEMU under its original pid",
                meta.pid
            )));
        }
        let dir = std::fs::canonicalize(dir)?;
        let t0 = Instant::now();
        // criu-try.sh:61-62: every restore starts from the dump's disk and log.
        cp_sparse(&dir.join("Disk.qcow2"), &self.cfg.vm_dir.join("Disk.qcow2")).await?;
        if dir.join("serial.log").is_file() {
            std::fs::copy(dir.join("serial.log"), self.serial_log())?;
        }
        criu::run_logged(
            &criu_bin,
            &criu::restore_args(&dir),
            criu::RESTORE_TIMEOUT,
            Some(&dir.join("restore.log")),
        )
        .await?;
        *self.restored_pid.lock().await = Some(meta.pid);
        // criu-try.sh:65: resume the guest. The QMP socket comes back with the process.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match self.qmp_simple("cont").await {
                Ok(()) => break,
                Err(e) if Instant::now() >= deadline => return Err(e),
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
        tracing::info!(pid = meta.pid, elapsed = ?t0.elapsed(), "criu restore done; guest resumed");
        let timeout = boot_wait(self.cfg.boot_timeout_secs);
        let deadline = Instant::now() + timeout;
        while !self.probe().await? {
            if !pid_alive(meta.pid) {
                *self.restored_pid.lock().await = None;
                return Err(Error::Process {
                    command: "criu restore".into(),
                    code: None,
                    stderr: format!(
                        "restored QEMU exited; serial.log tail:\n{}",
                        self.serial_tail().await
                    ),
                });
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout(
                    timeout,
                    "waiting for vphoned after criu restore".into(),
                ));
            }
            tokio::time::sleep(self.poll_interval).await;
        }
        self.unlock().await
    }

    /// pid of the QEMU we started or restored.
    async fn qemu_pid(&self) -> Option<u32> {
        if let Some(c) = self.child.lock().await.as_ref() {
            if let Some(pid) = c.id() {
                return Some(pid);
            }
        }
        *self.restored_pid.lock().await
    }

    /// After a dump: reap our child (CRIU killed it) and forget the pid.
    async fn forget_qemu(&self, pid: u32) {
        let mut guard = self.child.lock().await;
        if let Some(c) = guard.as_mut() {
            if c.id() == Some(pid) {
                match tokio::time::timeout(Duration::from_secs(30), c.wait()).await {
                    Ok(_) => {}
                    Err(_) => tracing::warn!(pid, "QEMU still running 30 s after criu dump"),
                }
                *guard = None;
            }
        }
        drop(guard);
        let mut r = self.restored_pid.lock().await;
        if *r == Some(pid) {
            *r = None;
        }
    }

    async fn restored_alive(&self) -> bool {
        let mut r = self.restored_pid.lock().await;
        match *r {
            Some(pid) if pid_alive(pid) => true,
            Some(_) => {
                *r = None;
                false
            }
            None => false,
        }
    }

    /// Run a QMP command without arguments (`stop`, `cont`).
    async fn qmp_simple(&self, command: &str) -> Result<()> {
        let _g = self.qmp_lock.lock().await;
        let mut q = QmpClient::connect(&self.cfg.qmp_socket).await?;
        q.execute(command, None).await.map(drop)
    }

    async fn qmp_cont_logged(&self) {
        if let Err(e) = self.qmp_simple("cont").await {
            tracing::error!(error = %e, "QMP cont failed; the guest stays paused");
        }
    }

    /// Screenshot through QMP `screendump` (PNG), bypassing vphoned.
    pub async fn qmp_screenshot(&self) -> Result<Screenshot> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path =
            std::env::temp_dir().join(format!("macbox-vphone-{}-{nanos}.png", std::process::id()));
        let _g = self.qmp_lock.lock().await;
        let mut q = QmpClient::connect(&self.cfg.qmp_socket).await?;
        q.screendump(&path, ScreendumpFormat::Png).await?;
        drop(q);
        let data = tokio::fs::read(&path).await;
        let _ = tokio::fs::remove_file(&path).await;
        Ok(Screenshot::from_bytes(data?))
    }

    /// Is vphoned answering? Any HTTP reply to `/v1/health` counts: vphoned can report
    /// `health_check_timed_out` while its RPCs work (vphone-ios-runner docs/05-pitfalls.md:40).
    /// Transport errors mean "not up", except [`Error::Unsupported`] (e.g. kernel vsock off
    /// Linux), which is returned so boot does not wait out its timeout.
    async fn probe(&self) -> Result<bool> {
        match self
            .vphoned
            .request("GET", "/v1/health", None, PROBE_TIMEOUT)
            .await
        {
            Ok(_) => Ok(true),
            Err(e @ Error::Unsupported { .. }) => Err(e),
            Err(e) => {
                tracing::debug!(error = %e, "vphoned not answering");
                Ok(false)
            }
        }
    }

    /// Is a QEMU (possibly started by another process) serving our QMP socket?
    async fn qmp_alive(&self) -> bool {
        let connect = tokio::net::UnixStream::connect(&self.cfg.qmp_socket);
        matches!(
            tokio::time::timeout(PROBE_TIMEOUT, connect).await,
            Ok(Ok(_))
        )
    }

    async fn unlock(&self) -> Result<()> {
        for attempt in 1..=UNLOCK_TRIES {
            match self.vphoned.unlock().await {
                Ok(true) => return Ok(()),
                Ok(false) => tracing::warn!(attempt, "screen.unlock did not report locked:false"),
                Err(e) if attempt == UNLOCK_TRIES => return Err(e),
                Err(e) => tracing::warn!(attempt, error = %e, "screen.unlock failed"),
            }
        }
        tracing::warn!("device may still be locked after {UNLOCK_TRIES} unlock attempts");
        Ok(())
    }

    fn serial_log(&self) -> PathBuf {
        self.cfg.vm_dir.join("serial.log")
    }

    /// Is the QEMU child we spawned still running? Reaps it if it exited.
    async fn child_running(&self) -> Result<bool> {
        let mut guard = self.child.lock().await;
        match guard.as_mut() {
            None => Ok(false),
            Some(c) => match c.try_wait()? {
                None => Ok(true),
                Some(_) => {
                    *guard = None;
                    Ok(false)
                }
            },
        }
    }

    async fn spawn_vm(&self) -> Result<String> {
        let opts = self.launch_opts.clone().map_err(Error::Config)?;
        if opts.mode == LaunchMode::Script {
            let script = launcher::script_path(&self.cfg);
            if !script.is_file() {
                return Err(Error::tool_missing(
                    script.display().to_string(),
                    "set [vphone].vphone_dir to a built vphone-linux checkout (contains run-vphone.sh)",
                ));
            }
        }
        if !self.cfg.vm_dir.is_dir() {
            return Err(Error::Config(format!(
                "vphone vm_dir {} does not exist",
                self.cfg.vm_dir.display()
            )));
        }
        if self.cfg.qmp_socket.exists() {
            // Not accepting connections (checked by the caller): a stale socket from a
            // previous run, which would make QEMU's bind fail.
            let _ = std::fs::remove_file(&self.cfg.qmp_socket);
        }
        if let Some(snap) = self.cfg.snapshot.as_deref().filter(|s| !s.is_empty()) {
            tracing::info!(
                "snapshot {snap:?} ignored: vphone cannot restore QEMU internal snapshots \
                 (raw nvram/SEPStorage drives); cold booting"
            );
        }
        let host = caps::detect(&self.cfg);
        let plan = launcher::plan(&self.cfg, &opts, &host)?;
        if let Some(qemu) = plan.qemu.as_ref().filter(|q| q.is_absolute()) {
            if !qemu.is_file() {
                return Err(Error::tool_missing(
                    qemu.display().to_string(),
                    "MACBOX_VPHONE_LAUNCH=direct execs vphone-linux's QEMU: build it (./build.sh) \
                     or set QEMU to its path",
                ));
            }
        }
        plan.prepare()?;
        let log_path = self.serial_log();
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| Error::Config(format!("cannot open {}: {e}", log_path.display())))?;
        let mut cmd = plan.command();
        cmd.stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));
        cmd.kill_on_drop(false);
        // Own session (and so own process group), like vphone-ios-runner's `setsid
        // run-vphone.sh` (perf/gcp/criu-try.sh:39): Ctrl-C in our terminal does not reach
        // QEMU, and CRIU can dump the tree without `--shell-job`.
        #[cfg(unix)]
        // SAFETY: setsid is async-signal-safe and the closure allocates nothing.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let desc = macbox_core::process::describe(&cmd);
        tracing::info!(
            command = %desc,
            log = %log_path.display(),
            accel = ?plan.accel,
            accel_reason = %plan.accel_reason,
            mode = ?plan.mode,
            "starting vphone VM"
        );
        let child = cmd.spawn().map_err(|e| Error::Process {
            command: desc.clone(),
            code: None,
            stderr: e.to_string(),
        })?;
        *self.child.lock().await = Some(child);
        Ok(desc)
    }

    async fn serial_tail(&self) -> String {
        tail_file(&self.serial_log(), 4000).await
    }

    /// Start the VM if needed and wait for vphoned, then unlock. Caller holds `boot_lock`.
    async fn boot_vm(&self) -> Result<()> {
        if self.probe().await? {
            return self.unlock().await;
        }
        let desc = if self.child_running().await? {
            "run-vphone.sh (already running)".to_string()
        } else if self.qmp_alive().await {
            // Launched detached by an earlier process and still booting. Never start a second
            // QEMU on the same disk: Disk.img uses file.locking=off and APFS would be corrupted.
            tracing::info!(qmp = %self.cfg.qmp_socket.display(), "QEMU already running; waiting for vphoned");
            "run-vphone.sh (started elsewhere)".to_string()
        } else {
            self.spawn_vm().await?
        };
        let timeout = boot_wait(self.cfg.boot_timeout_secs);
        let deadline = Instant::now() + timeout;
        loop {
            if self.probe().await? {
                break;
            }
            {
                let mut guard = self.child.lock().await;
                if let Some(c) = guard.as_mut() {
                    if let Some(status) = c.try_wait()? {
                        *guard = None;
                        drop(guard);
                        return Err(Error::Process {
                            command: desc,
                            code: status.code(),
                            stderr: format!(
                                "QEMU exited during boot; serial.log tail:\n{}",
                                self.serial_tail().await
                            ),
                        });
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout(
                    timeout,
                    format!(
                        "waiting for vphoned /v1/health at {}; serial.log tail:\n{}",
                        self.vphoned.endpoint(),
                        self.serial_tail().await
                    ),
                ));
            }
            tokio::time::sleep(self.poll_interval).await;
        }
        self.unlock().await
    }

    fn wda(&self, operation: &str) -> Result<&WdaClient> {
        self.wda.as_ref().ok_or_else(|| {
            Error::unsupported(
                NAME,
                format!(
                    "{operation} needs WebDriverAgent: vphoned has no UI-tree or text-input RPC. Build WDA \
                     on macOS once (docs/VPHONE-WDA.md), set [vphone].wda_port and MACBOX_VPHONE_WDA_APP"
                ),
            )
        })
    }
}

async fn tail_file(path: &Path, max: usize) -> String {
    match tokio::fs::read(path).await {
        Ok(data) => {
            let start = data.len().saturating_sub(max);
            String::from_utf8_lossy(&data[start..]).trim().to_string()
        }
        Err(e) => format!("(no {}: {e})", path.display()),
    }
}

/// `cp --sparse=always src dst` (criu-try.sh:55,61), with a timeout.
async fn cp_sparse(src: &Path, dst: &Path) -> Result<()> {
    criu::run_logged(
        Path::new("cp"),
        &[
            "--sparse=always".into(),
            src.to_string_lossy().into_owned(),
            dst.to_string_lossy().into_owned(),
        ],
        criu::COPY_TIMEOUT,
        None,
    )
    .await
}

/// Does process `pid` exist?
fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        // SAFETY: signal 0 only checks for existence/permission.
        if unsafe { libc::kill(pid, 0) } == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// Normalize a [`DeviceBackend::press_button`] name to vphoned's `input.button` names.
pub fn normalize_button(name: &str) -> Result<&'static str> {
    let n = name.trim().to_ascii_lowercase().replace(['_', ' '], "-");
    let n = match n.as_str() {
        "volumeup" => "volume-up".to_string(),
        "volumedown" => "volume-down".to_string(),
        "lock" | "sleep" => "power".to_string(),
        _ => n,
    };
    BUTTONS.iter().copied().find(|b| *b == n).ok_or_else(|| {
        Error::unsupported(
            NAME,
            format!("button '{name}' (expected one of {})", BUTTONS.join(", ")),
        )
    })
}

#[async_trait]
impl DeviceBackend for VphoneBackend {
    fn name(&self) -> &str {
        NAME
    }

    async fn boot(&self) -> Result<()> {
        let _g = self.boot_lock.lock().await;
        self.boot_vm().await?;
        self.ensure_wda().await
    }

    async fn status(&self) -> Result<BackendStatus> {
        let endpoint = self.vphoned.endpoint();
        let (ready, detail) = match self
            .vphoned
            .request("GET", "/v1/health", None, PROBE_TIMEOUT)
            .await
        {
            Ok(resp) => {
                let detail = match serde_json::from_slice::<crate::vphoned::Health>(&resp.body) {
                    Ok(h) => format!(
                        "vphoned {} at {endpoint} (capabilities: {})",
                        h.status.as_deref().unwrap_or("answering"),
                        h.capabilities.join(",")
                    ),
                    Err(_) => format!("vphoned answering at {endpoint} (HTTP {})", resp.status),
                };
                (true, detail)
            }
            Err(e) => {
                let qemu = if self.child_running().await.unwrap_or(false) || self.qmp_alive().await
                {
                    "QEMU running"
                } else {
                    "QEMU not running"
                };
                (
                    false,
                    format!("vphoned unreachable at {endpoint} ({e}); {qemu}"),
                )
            }
        };
        Ok(BackendStatus {
            backend: NAME.into(),
            platform: Platform::Ios,
            ready,
            detail,
        })
    }

    async fn install(&self, artifact: &Artifact) -> Result<()> {
        if artifact.platform != Platform::Ios {
            return Err(Error::unsupported(
                NAME,
                format!("installing a {} artifact on iOS", artifact.platform),
            ));
        }
        let is_ipa = artifact
            .path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ipa"));
        if !is_ipa {
            return Err(Error::unsupported(
                NAME,
                format!(
                    "install of {}: vphoned installs .ipa archives only (build with `xtool dev build --ipa`)",
                    artifact.path.display()
                ),
            ));
        }
        let result = self.vphoned.install_ipa(&artifact.path).await?;
        tracing::info!(result = %result, "installed {}", artifact.path.display());
        Ok(())
    }

    async fn launch(&self, bundle_id: &str) -> Result<()> {
        self.vphoned.launch(bundle_id).await.map(drop)
    }

    async fn terminate(&self, bundle_id: &str) -> Result<()> {
        self.vphoned.terminate(bundle_id).await.map(drop)
    }

    async fn screenshot(&self) -> Result<Screenshot> {
        match self.vphoned.screenshot().await {
            Ok(s) => Ok(s),
            Err(e) if self.cfg.qmp_socket.exists() => {
                tracing::warn!(error = %e, "vphoned screenshot failed; trying QMP screendump");
                self.qmp_screenshot()
                    .await
                    .map_err(|qe| Error::protocol(format!("{e}; QMP fallback: {qe}")))
            }
            Err(e) => Err(e),
        }
    }

    async fn tap(&self, at: Point) -> Result<()> {
        self.vphoned.tap(at.x, at.y).await
    }

    async fn swipe(&self, swipe: Swipe) -> Result<()> {
        let seconds = if swipe.duration.is_finite() && swipe.duration > 0.0 {
            swipe.duration
        } else {
            DEFAULT_SWIPE_SECONDS
        };
        self.vphoned
            .swipe(
                swipe.from.x,
                swipe.from.y,
                swipe.to.x,
                swipe.to.y,
                seconds,
                SWIPE_STEPS,
            )
            .await
    }

    async fn type_text(&self, text: &str) -> Result<()> {
        self.wda("type_text")?.type_text(text).await
    }

    async fn press_button(&self, button: &str) -> Result<()> {
        self.vphoned.button(normalize_button(button)?).await
    }

    async fn ui_tree(&self) -> Result<UiNode> {
        self.wda("ui_tree")?.ui_tree().await
    }

    async fn logs(&self, query: &LogQuery) -> Result<Vec<LogLine>> {
        let mut lines = self
            .vphoned
            .syslog(query.seconds, query.process.as_deref(), query.limit)
            .await?;
        if lines.len() > query.limit {
            lines.drain(..lines.len() - query.limit);
        }
        Ok(lines)
    }

    async fn shutdown(&self) -> Result<()> {
        let _g = self.boot_lock.lock().await;
        if self.probe().await.unwrap_or(false) {
            // The guest may drop the connection before answering; that still means "going down".
            if let Err(e) = self.vphoned.shutdown(true).await {
                tracing::warn!(error = %e, "system.shutdown did not reply cleanly");
            }
        }
        let mut guard = self.child.lock().await;
        if let Some(child) = guard.as_mut() {
            match tokio::time::timeout(self.shutdown_grace, child.wait()).await {
                Ok(r) => {
                    r?;
                }
                Err(_) => {
                    tracing::warn!(
                        "QEMU still running {:?} after shutdown; killing it",
                        self.shutdown_grace
                    );
                    child.kill().await?;
                }
            }
            *guard = None;
        }
        drop(guard);
        let restored = self.restored_pid.lock().await.take();
        if let Some(pid) = restored {
            // A CRIU-restored QEMU is not our child: poll for its exit, then SIGKILL.
            let deadline = Instant::now() + self.shutdown_grace;
            while pid_alive(pid) && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            if pid_alive(pid) {
                tracing::warn!(
                    pid,
                    "restored QEMU still running after shutdown; killing it"
                );
                #[cfg(unix)]
                if let Ok(p) = libc::pid_t::try_from(pid) {
                    // SAFETY: plain kill(2) on a pid we restored.
                    unsafe { libc::kill(p, libc::SIGKILL) };
                }
            }
        }
        Ok(())
    }
}

/// Longest wait for vphoned after boot/restore, whatever `boot_timeout_secs` says (7 days).
pub const MAX_BOOT_WAIT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// `boot_timeout_secs` as a wait duration, clamped to [`MAX_BOOT_WAIT`] so that
/// `Instant::now() + boot_wait(..)` can never overflow (which would panic).
pub fn boot_wait(boot_timeout_secs: u64) -> Duration {
    Duration::from_secs(boot_timeout_secs).min(MAX_BOOT_WAIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_wait_never_overflows_instant() {
        assert_eq!(boot_wait(30), Duration::from_secs(30));
        assert_eq!(boot_wait(u64::MAX), MAX_BOOT_WAIT);
        // Would panic with an unclamped Duration::from_secs(u64::MAX).
        let _ = Instant::now() + boot_wait(u64::MAX);
    }
    use crate::vphoned::tests::{FakeVphoned, Recorded};
    use macbox_core::{Accel, VsockMode};
    use serde_json::json;

    fn cfg(vsock_dir: &Path, cid: u32, root: &Path) -> VphoneConfig {
        VphoneConfig {
            vphone_dir: root.join("vphone-linux"),
            vm_dir: root.join("vm"),
            memory_mb: 4096,
            cpus: 4,
            accel: Accel::Tcg,
            tb_size_mb: 1024,
            gfx: false,
            cid,
            vsock: VsockMode::Uds,
            vsock_dir: vsock_dir.to_path_buf(),
            qmp_socket: root.join("qmp.sock"),
            snapshot: None,
            wda_port: None,
            extra_qemu_args: vec![],
            boot_timeout_secs: 20,
        }
    }

    fn handler() -> crate::vphoned::tests::Handler {
        FakeVphoned::json_handler(|m, _| match m {
            "screen.unlock" => json!({"locked": false}),
            "logs.syslog" => {
                json!({"entries": (0..5).map(|i| json!({"message": format!("l{i}")})).collect::<Vec<_>>()})
            }
            _ => json!({}),
        })
    }

    fn methods(fake: &FakeVphoned) -> Vec<String> {
        fake.recorded()
            .iter()
            .map(|r: &Recorded| {
                if r.head().starts_with("GET /v1/health") {
                    "health".to_string()
                } else if r.head().starts_with("PUT") {
                    "PUT".to_string()
                } else {
                    r.json()["method"].as_str().unwrap().to_string()
                }
            })
            .collect()
    }

    #[test]
    fn buttons() {
        assert_eq!(normalize_button("Home").unwrap(), "home");
        assert_eq!(normalize_button("volume_up").unwrap(), "volume-up");
        assert_eq!(normalize_button("volumeDown").unwrap(), "volume-down");
        assert_eq!(normalize_button("lock").unwrap(), "power");
        assert!(matches!(
            normalize_button("siri"),
            Err(Error::Unsupported { .. })
        ));
    }

    #[tokio::test]
    async fn boot_when_already_up_only_unlocks() {
        let fake = FakeVphoned::start(handler());
        let root = tempfile::tempdir().unwrap();
        let b = VphoneBackend::new(cfg(fake.path(), fake.cid, root.path()));
        b.boot().await.unwrap();
        assert_eq!(methods(&fake), vec!["health", "screen.unlock"]);
        let st = b.status().await.unwrap();
        assert!(st.ready, "{st:?}");
        assert_eq!(st.platform, Platform::Ios);
    }

    #[tokio::test]
    async fn device_operations_route_to_vphoned() {
        let fake = FakeVphoned::start(handler());
        let root = tempfile::tempdir().unwrap();
        let b = VphoneBackend::new(cfg(fake.path(), fake.cid, root.path()));
        let ipa = root.path().join("App.ipa");
        std::fs::write(&ipa, b"PK").unwrap();
        let art = |p: PathBuf, platform| Artifact {
            path: p,
            platform,
            bundle_id: None,
            signed: false,
        };
        b.install(&art(ipa.clone(), Platform::Ios)).await.unwrap();
        let e = b
            .install(&art(root.path().join("App.app"), Platform::Ios))
            .await
            .unwrap_err();
        assert!(
            matches!(e, Error::Unsupported { ref operation, .. } if operation.contains(".ipa")),
            "{e}"
        );
        assert!(b.install(&art(ipa, Platform::Macos)).await.is_err());
        b.launch("com.x").await.unwrap();
        b.terminate("com.x").await.unwrap();
        b.tap(Point { x: 1.0, y: 2.0 }).await.unwrap();
        b.swipe(Swipe {
            from: Point { x: 1.0, y: 2.0 },
            to: Point { x: 3.0, y: 4.0 },
            duration: 0.0,
        })
        .await
        .unwrap();
        b.press_button("home").await.unwrap();
        let logs = b
            .logs(&LogQuery {
                process: None,
                seconds: 1.0,
                limit: 2,
            })
            .await
            .unwrap();
        assert_eq!(
            logs.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            vec!["l3", "l4"]
        );
        assert!(matches!(b.ui_tree().await, Err(Error::Unsupported { .. })));
        assert!(matches!(
            b.type_text("hi").await,
            Err(Error::Unsupported { .. })
        ));
        b.shutdown().await.unwrap();
        assert_eq!(
            methods(&fake),
            vec![
                "PUT",
                "apps.install",
                "apps.launch",
                "apps.terminate",
                "input.tap",
                "input.swipe",
                "input.button",
                "logs.syslog",
                "health",
                "system.shutdown"
            ]
        );
        let swipe = fake
            .recorded()
            .into_iter()
            .find(|r| r.body().starts_with(br#"{"method":"input.swipe""#))
            .unwrap();
        assert_eq!(swipe.json()["params"]["seconds"], 0.3);
        assert_eq!(swipe.json()["params"]["steps"], 20);
    }

    #[tokio::test]
    async fn status_down_and_shutdown_idempotent() {
        let empty = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let b = VphoneBackend::new(cfg(empty.path(), 3, root.path()));
        let st = b.status().await.unwrap();
        assert!(!st.ready);
        b.shutdown().await.unwrap();
    }

    #[cfg(not(target_os = "linux"))]
    #[tokio::test]
    async fn boot_with_kernel_vsock_off_linux_is_unsupported() {
        let empty = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut c = cfg(empty.path(), 3, root.path());
        c.vsock = VsockMode::Vhost;
        let b = VphoneBackend::new(c);
        assert!(matches!(b.boot().await, Err(Error::Unsupported { .. })));
    }

    #[tokio::test]
    async fn boot_does_not_start_a_second_qemu() {
        // QMP answers (QEMU launched by someone else) but vphoned is not up yet: boot must
        // wait instead of spawning (there is no run-vphone.sh here, so a spawn would fail
        // with ToolMissing).
        let empty = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut c = cfg(empty.path(), 3, root.path());
        c.boot_timeout_secs = 1;
        let _qmp = tokio::net::UnixListener::bind(&c.qmp_socket).unwrap();
        let mut b = VphoneBackend::new(c);
        b.set_launch_options(LaunchOptions::default());
        b.poll_interval = Duration::from_millis(100);
        assert!(matches!(b.boot().await, Err(Error::Timeout(..))));
        assert!(b.status().await.unwrap().detail.contains("QEMU running"));
    }

    #[tokio::test]
    async fn boot_without_vphone_dir_is_tool_missing() {
        let empty = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut b = VphoneBackend::new(cfg(empty.path(), 3, root.path()));
        b.set_launch_options(LaunchOptions::default());
        assert!(matches!(b.boot().await, Err(Error::ToolMissing { .. })));
    }

    fn write_script(root: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let dir = root.join("vphone-linux");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(root.join("vm")).unwrap();
        let p = dir.join("run-vphone.sh");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[tokio::test]
    async fn boot_fails_fast_when_qemu_exits() {
        let empty = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        write_script(
            root.path(),
            "echo \"MEM=$MEM CID=$CID args=$*\"; echo 'qemu: snapshot not found' >&2; exit 3",
        );
        let mut c = cfg(empty.path(), 3, root.path());
        c.boot_timeout_secs = 60;
        let mut b = VphoneBackend::new(c);
        b.set_launch_options(LaunchOptions::default());
        b.poll_interval = Duration::from_millis(100);
        let t0 = Instant::now();
        let e = b.boot().await.unwrap_err();
        assert!(t0.elapsed() < Duration::from_secs(20));
        match e {
            Error::Process { code, stderr, .. } => {
                assert_eq!(code, Some(3));
                assert!(stderr.contains("snapshot not found"), "{stderr}");
                assert!(stderr.contains("MEM=4096M CID=3 args="), "{stderr}");
                assert!(stderr.contains("-qmp unix:"), "{stderr}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[tokio::test]
    async fn boot_spawns_waits_for_health_then_shutdown_kills() {
        let root = tempfile::tempdir().unwrap();
        write_script(root.path(), "exec sleep 30");
        let vs = tempfile::tempdir().unwrap();
        let vs_path = vs.path().to_path_buf();
        let mut b = VphoneBackend::new(cfg(&vs_path, 7, root.path()));
        b.set_launch_options(LaunchOptions::default());
        b.poll_interval = Duration::from_millis(200);
        b.shutdown_grace = Duration::from_millis(300);
        // vphoned "comes up" a little after QEMU starts.
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            let fake = FakeVphoned::start_in(vs_path, 7, handler());
            let _ = tx.send(fake);
        });
        b.boot().await.unwrap();
        let fake = rx.await.unwrap();
        assert!(b.child_running().await.unwrap());
        assert_eq!(
            &methods(&fake)[..2],
            &["health".to_string(), "screen.unlock".to_string()]
        );
        b.shutdown().await.unwrap();
        assert!(!b.child_running().await.unwrap());
        assert!(methods(&fake).contains(&"system.shutdown".to_string()));
        assert!(root.path().join("vm/serial.log").is_file());
        drop(vs);
    }

    #[tokio::test]
    async fn checkpoint_and_restore_refused_without_requirements() {
        let empty = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("vm")).unwrap();
        let b = VphoneBackend::new(cfg(empty.path(), 3, root.path()));
        let img = root.path().join("img");
        // Off Linux, without criu, or not root: refused before touching QEMU.
        let support = CriuSupport::detect();
        if support.check().is_err() {
            let e = b.checkpoint(&img).await.unwrap_err();
            assert!(
                matches!(e, Error::Unsupported { .. } | Error::ToolMissing { .. }),
                "{e:?}"
            );
            assert!(!img.exists());
            assert!(b.restore(&img).await.is_err());
        } else {
            // Root with criu: no Disk.qcow2 overlay, so still refused.
            assert!(matches!(
                b.checkpoint(&img).await,
                Err(Error::Unsupported { .. })
            ));
            assert!(matches!(b.restore(&img).await, Err(Error::NotFound(_))));
        }
    }

    #[tokio::test]
    async fn bad_launch_env_is_a_boot_config_error() {
        let empty = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        write_script(root.path(), "exit 0");
        let mut b = VphoneBackend::new(cfg(empty.path(), 3, root.path()));
        b.launch_opts = Err("MACBOX_VPHONE_LAUNCH=\"fast\": expected".into());
        assert!(matches!(b.boot().await, Err(Error::Config(_))));
        // Direct mode needs the VM bundle's ecid.
        b.set_launch_options(LaunchOptions {
            mode: LaunchMode::Direct,
            memfd: false,
        });
        let e = b.boot().await.unwrap_err();
        assert!(e.to_string().contains("ecid"), "{e}");
    }

    #[tokio::test]
    async fn save_snapshot_is_unsupported_even_with_qcow2() {
        // Regression: savevm always fails on vphone (raw writable nvram/SEPStorage drives),
        // so it must not be attempted.
        let empty = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("vm")).unwrap();
        std::fs::write(root.path().join("vm/Disk.qcow2"), b"").unwrap();
        let b = VphoneBackend::new(cfg(empty.path(), 3, root.path()));
        assert!(matches!(
            b.save_snapshot("bad name").await,
            Err(Error::Config(_))
        ));
        assert!(matches!(
            b.save_snapshot("ok").await,
            Err(Error::Unsupported { .. })
        ));
    }

    #[tokio::test]
    async fn wda_configured_routes_ui_tree_to_wda() {
        // Nothing listens on this port: the call must fail as a WDA connection error,
        // not as Unsupported.
        let empty = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut c = cfg(empty.path(), 3, root.path());
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        c.wda_port = Some(port);
        let b = VphoneBackend::new(c);
        let e = b.ui_tree().await.unwrap_err();
        assert!(!matches!(e, Error::Unsupported { .. }), "{e}");
    }

    #[tokio::test]
    async fn boot_brings_up_wda_when_port_configured() {
        use crate::wda::tests::{fast, guest, sequence, FakeWda};
        let wda = FakeWda::start(false).await;
        let root = tempfile::tempdir().unwrap();
        let fake = FakeVphoned::start(guest(wda.ready.clone(), true));
        let mut c = cfg(fake.path(), fake.cid, root.path());
        c.wda_port = Some(wda.port);
        let mut b = VphoneBackend::new(c);
        b.set_wda_options(fast(None));
        b.boot().await.unwrap();
        let seq = sequence(&fake);
        assert_eq!(
            seq[..4],
            [
                "GET /v1/health HTTP/1.1",
                "screen.unlock",
                "services.load",
                "apps.info"
            ],
            "{seq:?}"
        );
        assert!(seq.iter().any(|m| m == "script.eval"));
        let r = b.wda_bring_up().await.unwrap();
        assert_eq!(r.launches, 2);

        // Booting again: WDA already serves, so no WDA RPC is made.
        let before = fake.recorded().len();
        b.boot().await.unwrap();
        let again = &sequence(&fake)[before..];
        assert_eq!(again, ["GET /v1/health HTTP/1.1", "screen.unlock"]);
        assert!(b.wda_bring_up().await.unwrap().already_running);

        // Opted out: nothing beyond the unlock either way.
        wda.ready.store(false, std::sync::atomic::Ordering::SeqCst);
        let mut off = fast(None);
        off.enabled = false;
        b.set_wda_options(off);
        let before = fake.recorded().len();
        b.boot().await.unwrap();
        assert_eq!(
            sequence(&fake)[before..],
            ["GET /v1/health HTTP/1.1", "screen.unlock"]
        );
    }
}
