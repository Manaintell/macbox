//! [`DarlingBackend`]: a [`DeviceBackend`] that runs macOS `.app`s under Darling on Linux.
//!
//! - **Display**: `DarlingConfig::display`, else a private `Xvfb :N ... -extension MIT-SHM` on
//!   the first free `:N` (socket `/tmp/.X11-unix/XN`). MIT-SHM is disabled because Darling
//!   runs apps in their own IPC namespace (verified: `/proc/<app>/ns/ipc` differs from Xvfb's),
//!   so Mesa's SysV-shm presentation fails ("MESA: error: Failed to attach to x11 shm") and
//!   windows stay black; without MIT-SHM, AppKit windows render.
//! - **Boot** warms Darling with `darling shell /bin/sh -c true` (the first call initialises the
//!   prefix and starts darlingserver; 2.6 s measured on a 2-vCPU E2B sandbox).
//! - **Install** copies the `.app` into `<prefix><app_dir_in_prefix>` (default
//!   `~/.darling/Applications`), visible inside Darling as `/Applications/X.app`.
//! - **Launch** runs `darling shell /bin/sh -c 'echo MACBOX_PID_<token>=$$; exec "$0"' <exe>`
//!   so the app's pid *inside* Darling is known. The `darling` client is setuid root, so the
//!   host cannot signal it; `terminate` instead runs `darling shell /bin/kill -TERM <pid>`
//!   (then `-KILL`), which also makes the client exit.
//! - **Input/screenshots** go through the X server: `xdotool` and ImageMagick `import`.
//!   Coordinates are X screen pixels; Xvfb is a 1x display, so points == pixels.
//! - **ui_tree** is unsupported (no accessibility bridge from Darling's AppKit is known).
//! - **Detached sessions** (`DarlingConfig::state_dir`, used by the `macbox` CLI where every
//!   command is its own process): Xvfb and apps are started detached and recorded in
//!   `<state_dir>/state.json`; app output goes to `<state_dir>/apps/<bundle id>.log`. See
//!   [`crate::session`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, LogLine, LogQuery, Platform, Point, Result,
    Screenshot, Swipe, UiNode,
};
use tokio::sync::Mutex;

use crate::argv;
use crate::bundle::{self, AppInfo};
use crate::config::DarlingConfig;
use crate::logs::LogBuffer;
use crate::runner::{CommandOutput, ProcessRunner, RunningProcess, SpawnSpec, SystemRunner};
use crate::session::{self, SessionApp, SessionState};

/// `DeviceBackend::name()`.
pub const BACKEND: &str = "darling";
/// Process name used for the backend's own log lines.
pub const PROCESS_MACBOX: &str = "macbox";
/// Marker printed by the launch wrapper: `MACBOX_PID_<token>=<pid inside Darling>`.
pub const PID_MARKER: &str = "MACBOX_PID_";

struct ActiveDisplay {
    name: String,
    /// Our Xvfb, if we spawned it.
    xvfb: Option<Box<dyn RunningProcess>>,
}

struct RunningApp {
    info: AppInfo,
    proc: Box<dyn RunningProcess>,
    token: String,
    /// The app's pid inside Darling, once the wrapper reported it.
    inner_pid: Option<u32>,
}

#[derive(Default)]
struct State {
    display: Option<ActiveDisplay>,
    warmed: bool,
    installed: HashMap<String, (PathBuf, AppInfo)>,
    running: HashMap<String, RunningApp>,
}

/// Runs macOS apps under Darling, shown on an X display, driven by xdotool.
pub struct DarlingBackend {
    cfg: DarlingConfig,
    runner: Arc<dyn ProcessRunner>,
    state: Mutex<State>,
    logs: Arc<LogBuffer>,
    seq: AtomicU64,
    /// True when using [`SystemRunner`] (enables the Drop clean-up).
    real_processes: bool,
}

impl std::fmt::Debug for DarlingBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DarlingBackend")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

impl Drop for DarlingBackend {
    /// Best effort: apps still running inside Darling would outlive us (the host cannot signal
    /// them), so fire-and-forget `darling shell /bin/kill -KILL <pid>` for each. Our Xvfb is
    /// killed by its own handle. Only for the real runner.
    fn drop(&mut self) {
        if !self.real_processes || self.cfg.state_dir.is_some() {
            return;
        }
        let Ok(st) = self.state.try_lock() else {
            return;
        };
        for app in st.running.values() {
            if let Some(pid) = app.inner_pid {
                let argv = kill_argv(&self.cfg.darling_bin, "KILL", pid);
                let _ = std::process::Command::new(&argv[0])
                    .args(&argv[1..])
                    .envs(self.darling_env())
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
        }
    }
}

/// The `darling shell` wrapper script that reports the pid then `exec`s the app.
pub fn launch_script(token: &str) -> String {
    format!("echo {PID_MARKER}{token}=$$; exec \"$0\" \"$@\"")
}

/// Full launch argv: `darling shell /bin/sh -c '<launch_script>' <exe> [args...]`.
pub fn launch_argv(
    darling: &Path,
    token: &str,
    exe_in_darling: &str,
    args: &[String],
) -> Vec<String> {
    let mut v = argv::darling_sh(darling, &launch_script(token));
    v.push(exe_in_darling.to_string());
    v.extend(args.iter().cloned());
    v
}

/// `darling shell /bin/kill -<SIG> <pid>` (Darling's userland has `/bin/kill`; there is no
/// `pkill`).
pub fn kill_argv(darling: &Path, signal: &str, pid: u32) -> Vec<String> {
    vec![
        darling.to_string_lossy().into_owned(),
        "shell".into(),
        "/bin/kill".into(),
        format!("-{signal}"),
        pid.to_string(),
    ]
}

/// Parse `MACBOX_PID_<token>=<n>` out of a log line.
pub fn parse_pid_marker(line: &str, token: &str) -> Option<u32> {
    let want = format!("{PID_MARKER}{token}=");
    line.trim().strip_prefix(&want)?.trim().parse().ok()
}

/// `<prefix>/<app_dir_in_prefix>`, rejecting `..` and empty components.
pub fn app_root(prefix: &Path, app_dir_in_prefix: &str) -> Result<PathBuf> {
    let rel = app_dir_in_prefix.trim_matches('/');
    if rel.is_empty() {
        return Err(Error::Config(
            "app_dir_in_prefix must name a directory, e.g. /Applications".into(),
        ));
    }
    let mut p = prefix.to_path_buf();
    for c in rel.split('/') {
        bundle::validate_component(c)?;
        p.push(c);
    }
    Ok(p)
}

impl DarlingBackend {
    /// A backend running real processes.
    pub fn new(cfg: DarlingConfig) -> Self {
        let mut b = Self::with_runner(cfg, Arc::new(SystemRunner));
        b.real_processes = true;
        b
    }

    /// A backend with a custom [`ProcessRunner`] (tests use [`crate::runner::FakeRunner`]).
    pub fn with_runner(cfg: DarlingConfig, runner: Arc<dyn ProcessRunner>) -> Self {
        let logs = Arc::new(LogBuffer::new(cfg.log_capacity));
        DarlingBackend {
            cfg,
            runner,
            state: Mutex::new(State::default()),
            logs,
            seq: AtomicU64::new(0),
            real_processes: false,
        }
    }

    pub fn config(&self) -> &DarlingConfig {
        &self.cfg
    }

    /// The X display in use (e.g. `":90"`), once booted.
    pub async fn display(&self) -> Option<String> {
        self.state
            .lock()
            .await
            .display
            .as_ref()
            .map(|d| d.name.clone())
    }

    /// The app's pid inside Darling, if it is running and reported it.
    pub async fn app_pid(&self, bundle_id: &str) -> Option<u32> {
        self.state
            .lock()
            .await
            .running
            .get(bundle_id)
            .and_then(|a| a.inner_pid)
    }

    /// Where apps are installed on the Linux side.
    pub fn app_root(&self) -> Result<PathBuf> {
        let prefix = self.prefix()?;
        app_root(&prefix, &self.cfg.app_dir_in_prefix)
    }

    fn prefix(&self) -> Result<PathBuf> {
        self.cfg.resolved_prefix().ok_or_else(|| {
            Error::Config(
                "cannot determine the Darling prefix: set DarlingConfig::prefix or HOME".into(),
            )
        })
    }

    fn darling_env(&self) -> Vec<(String, String)> {
        match &self.cfg.prefix {
            Some(p) => vec![("DPREFIX".into(), p.to_string_lossy().into_owned())],
            None => Vec::new(),
        }
    }

    fn note(&self, msg: &str) {
        tracing::info!("{msg}");
        self.logs.push_line(PROCESS_MACBOX, "info", msg);
    }

    async fn run_checked(
        &self,
        argv: Vec<String>,
        env: Vec<(String, String)>,
        timeout: Duration,
    ) -> Result<CommandOutput> {
        self.runner.run(&argv, &env, timeout).await?.check(&argv)
    }

    async fn x_env(&self) -> Result<Vec<(String, String)>> {
        if let Some(dir) = self.cfg.state_dir.as_deref() {
            return Ok(vec![("DISPLAY".into(), self.s_display(dir)?)]);
        }
        let st = self.state.lock().await;
        let d = st.display.as_ref().ok_or_else(|| {
            Error::Config("darling backend is not booted (no X display); call boot() first".into())
        })?;
        Ok(vec![("DISPLAY".into(), d.name.clone())])
    }

    async fn ensure_display(&self, st: &mut State) -> Result<()> {
        if let Some(d) = st.display.as_mut() {
            let alive = d.xvfb.as_mut().is_none_or(|x| x.try_exit().is_none());
            if alive {
                return Ok(());
            }
            tracing::warn!(display = %d.name, "our Xvfb exited; starting a new one");
            st.display = None;
        }
        if let Some(name) = self.cfg.display.clone().filter(|d| !d.trim().is_empty()) {
            st.display = Some(ActiveDisplay { name, xvfb: None });
            return Ok(());
        }
        st.display = Some(self.spawn_xvfb().await?);
        Ok(())
    }

    async fn spawn_xvfb(&self) -> Result<ActiveDisplay> {
        let c = &self.cfg;
        let deadline = Instant::now() + c.boot_timeout;
        let mut n = c.first_display;
        for _ in 0..c.display_tries.max(1) {
            let sock = c.x11_socket_dir.join(format!("X{n}"));
            let lock = c
                .x11_socket_dir
                .parent()
                .unwrap_or(Path::new("/tmp"))
                .join(format!(".X{n}-lock"));
            if sock.exists() || lock.exists() {
                n += 1;
                continue;
            }
            let mut proc = self.runner.spawn(SpawnSpec {
                argv: argv::xvfb(&c.xvfb_bin, n, c.screen, c.xvfb_disable_shm),
                env: Vec::new(),
                logs: None,
            })?;
            loop {
                if sock.exists() {
                    self.note(&format!(
                        "Xvfb :{n} started ({}x{}x{})",
                        c.screen.0, c.screen.1, c.screen.2
                    ));
                    return Ok(ActiveDisplay {
                        name: format!(":{n}"),
                        xvfb: Some(proc),
                    });
                }
                if proc.try_exit().is_some() {
                    tracing::debug!(display = n, "Xvfb exited early; trying the next display");
                    break;
                }
                if Instant::now() >= deadline {
                    proc.terminate(Duration::from_secs(1)).await;
                    return Err(Error::Timeout(
                        c.boot_timeout,
                        format!("Xvfb :{n} did not create {}", sock.display()),
                    ));
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            n += 1;
        }
        Err(Error::Config(format!(
            "no free X display in :{}..:{}",
            c.first_display,
            c.first_display + c.display_tries
        )))
    }

    /// `darling shell /bin/sh -c true` with stdin/stdout/stderr = /dev/null, waiting for the exit
    /// status. Null stdio on purpose: when no container runs, this call starts darlingserver,
    /// which inherits the launcher's stdio (Darling forks it without `dup2`/`setsid`; see the
    /// [`crate::runner`] module docs). With null stdio the daemon holds `/dev/null`, not a pipe of
    /// ours or of whoever runs `macbox` (verified in E2B: `/proc/<darlingserver>/fd/{0,1,2}` were
    /// `/dev/null` after a cold `macbox boot` through `/usr/bin/darling`).
    async fn warm(&self) -> Result<()> {
        let argv = argv::darling_warm(&self.cfg.darling_bin);
        let t = Instant::now();
        let mut proc = self.runner.spawn(SpawnSpec {
            argv: argv.clone(),
            env: self.darling_env(),
            logs: None,
        })?;
        let deadline = t + self.cfg.boot_timeout;
        let code = loop {
            if let Some(code) = proc.try_exit() {
                break code;
            }
            if Instant::now() >= deadline {
                proc.terminate(Duration::from_secs(1)).await;
                return Err(Error::Timeout(
                    self.cfg.boot_timeout,
                    format!(
                        "{} (the first run initialises the Darling prefix and starts darlingserver, normally in a few \
                         seconds; a second prefix while another prefix's darlingserver runs was seen to hang)",
                        argv.join(" ")
                    ),
                ));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        if code != Some(0) {
            return Err(Error::Process {
                command: argv.join(" "),
                code,
                stderr: "darling shell failed; run the same command by hand to see its output"
                    .into(),
            });
        }
        self.note(&format!(
            "darling warm in {:.1}s",
            t.elapsed().as_secs_f64()
        ));
        Ok(())
    }

    fn find_installed(&self, st: &State, bundle_id: &str) -> Result<(PathBuf, AppInfo)> {
        if let Some((p, info)) = st.installed.get(bundle_id) {
            if p.join(&info.executable).is_file() {
                return Ok((p.clone(), info.clone()));
            }
        }
        let root = self.app_root()?;
        bundle::scan_apps(&root)
            .into_iter()
            .find(|(_, i)| i.bundle_id == bundle_id)
            .ok_or_else(|| {
                Error::NotFound(format!(
                    "no app with bundle id '{bundle_id}' installed in {}",
                    root.display()
                ))
            })
    }

    async fn stop_app(&self, mut app: RunningApp) {
        let name = app.info.executable_name.clone();
        if app.proc.try_exit().is_none() {
            let pid = match app.inner_pid {
                Some(p) => Some(p),
                None => self.pid_from_logs(&app.token),
            };
            if let Some(pid) = pid {
                for sig in ["TERM", "KILL"] {
                    let argv = kill_argv(&self.cfg.darling_bin, sig, pid);
                    if let Err(e) = self
                        .runner
                        .run(&argv, &self.darling_env(), self.cfg.command_timeout)
                        .await
                    {
                        tracing::warn!(error = %e, "darling kill failed");
                    }
                    let deadline = Instant::now() + Duration::from_secs(3);
                    while Instant::now() < deadline && app.proc.try_exit().is_none() {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    if app.proc.try_exit().is_some() {
                        break;
                    }
                }
            }
        }
        // Best effort on the host side too (no-op if the setuid client already exited).
        app.proc.terminate(Duration::from_millis(500)).await;
        self.note(&format!("stopped {name}"));
    }

    fn pid_from_logs(&self, token: &str) -> Option<u32> {
        let q = LogQuery {
            process: None,
            seconds: 0.0,
            limit: usize::MAX,
        };
        self.logs
            .query(&q)
            .iter()
            .rev()
            .find_map(|l| parse_pid_marker(&l.message, token))
    }

    fn install_blocking(
        cfg_app_root: PathBuf,
        path: PathBuf,
        bundle_hint: Option<String>,
        unzip_dir: Option<PathBuf>,
    ) -> Result<(PathBuf, AppInfo)> {
        std::fs::create_dir_all(&cfg_app_root)?;
        let staging_parent = tempfile::Builder::new()
            .prefix(".macbox-staging-")
            .tempdir_in(&cfg_app_root)?;
        let (src_app, name) = if let Some(extracted) = unzip_dir.as_deref() {
            let app = bundle::find_app_dir(extracted)?;
            let name = app
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            (app, name)
        } else if path.is_dir() {
            let base = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = if base.ends_with(".app") {
                base
            } else {
                format!("{base}.app")
            };
            (path.clone(), name)
        } else {
            // Bare Mach-O: wrap it into a minimal bundle.
            let exe = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            bundle::validate_component(&exe)?;
            let id = bundle_hint
                .clone()
                .unwrap_or_else(|| bundle::default_bundle_id(&exe));
            let wrapped = staging_parent
                .path()
                .join("wrap")
                .join(format!("{exe}.app"));
            bundle::wrap_executable(&path, &wrapped, &exe, &id)?;
            (wrapped, format!("{exe}.app"))
        };
        bundle::validate_component(&name)?;
        let info = bundle::read_app_info(&src_app)?;
        if let Some(h) = bundle_hint.as_deref() {
            if h != info.bundle_id {
                tracing::warn!(artifact = h, plist = %info.bundle_id, "artifact bundle_id differs from Info.plist; using Info.plist");
            }
        }
        let staged = staging_parent.path().join(&name);
        bundle::copy_tree_safe(&src_app, &staged)?;
        // Remove other copies of the same bundle id, then the destination, then move in.
        for (p, i) in bundle::scan_apps(&cfg_app_root) {
            if i.bundle_id == info.bundle_id {
                std::fs::remove_dir_all(&p)?;
            }
        }
        let dest = cfg_app_root.join(&name);
        if std::fs::symlink_metadata(&dest).is_ok() {
            if dest.is_dir() && !std::fs::symlink_metadata(&dest)?.file_type().is_symlink() {
                std::fs::remove_dir_all(&dest)?;
            } else {
                std::fs::remove_file(&dest)?;
            }
        }
        std::fs::rename(&staged, &dest)?;
        Ok((dest, info))
    }
}

#[async_trait]
impl DeviceBackend for DarlingBackend {
    fn name(&self) -> &str {
        BACKEND
    }

    async fn boot(&self) -> Result<()> {
        if let Some(dir) = self.cfg.state_dir.clone() {
            return self.s_boot(&dir).await;
        }
        let mut st = self.state.lock().await;
        self.ensure_display(&mut st).await?;
        if !st.warmed {
            self.warm().await?;
            st.warmed = true;
        }
        Ok(())
    }

    async fn status(&self) -> Result<BackendStatus> {
        if let Some(dir) = self.cfg.state_dir.clone() {
            return Ok(self.s_status(&dir));
        }
        let mut st = self.state.lock().await;
        let display = match st.display.as_mut() {
            Some(d) => {
                let alive = d.xvfb.as_mut().is_none_or(|x| x.try_exit().is_none());
                Some((d.name.clone(), d.xvfb.is_some(), alive))
            }
            None => None,
        };
        let running: Vec<String> = st
            .running
            .iter_mut()
            .filter_map(|(id, a)| a.proc.try_exit().is_none().then(|| id.clone()))
            .collect();
        let ready = st.warmed && display.as_ref().is_some_and(|d| d.2);
        let prefix = self
            .cfg
            .resolved_prefix()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "?".into());
        let detail = match &display {
            Some((name, ours, alive)) => format!(
                "display {name}{}{}; darling {}; prefix {prefix}; {} installed (this session); running: [{}]",
                if *ours { " (Xvfb, ours)" } else { " (external)" },
                if *alive { "" } else { " DEAD" },
                if st.warmed { "warm" } else { "not started" },
                st.installed.len(),
                running.join(", ")
            ),
            None => format!("not booted; prefix {prefix}"),
        };
        Ok(BackendStatus {
            backend: BACKEND.into(),
            platform: Platform::Macos,
            ready,
            detail,
        })
    }

    async fn install(&self, artifact: &Artifact) -> Result<()> {
        if artifact.platform != Platform::Macos {
            return Err(Error::unsupported(
                BACKEND,
                format!(
                    "install of a {} artifact: Darling runs macOS (x86_64) apps only",
                    artifact.platform
                ),
            ));
        }
        let path = artifact.path.clone();
        let meta = std::fs::metadata(&path)
            .map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
        let prefix = self.prefix()?;
        if !prefix.is_dir() {
            return Err(Error::Config(format!(
                "Darling prefix {} does not exist yet; call boot() first (the first `darling shell` creates it)",
                prefix.display()
            )));
        }
        let root = app_root(&prefix, &self.cfg.app_dir_in_prefix)?;
        std::fs::create_dir_all(&root)?;
        if let Some(id) = &artifact.bundle_id {
            bundle::validate_bundle_id(id)?;
        }

        // Classify.
        let mut unzip_tmp: Option<tempfile::TempDir> = None;
        if meta.is_file() {
            let head = bundle::read_head(&path)?;
            let is_zip_name = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
            if bundle::is_zip(&head) || is_zip_name {
                let listing = self
                    .run_checked(
                        argv::unzip_list(&self.cfg.unzip_bin, &path),
                        vec![],
                        self.cfg.command_timeout,
                    )
                    .await?;
                bundle::validate_zip_entries(&String::from_utf8_lossy(&listing.stdout))?;
                let tmp = tempfile::Builder::new()
                    .prefix(".macbox-unzip-")
                    .tempdir_in(&root)?;
                self.run_checked(
                    argv::unzip_extract(&self.cfg.unzip_bin, &path, tmp.path()),
                    vec![],
                    self.cfg.boot_timeout,
                )
                .await?;
                unzip_tmp = Some(tmp);
            } else if !bundle::is_macho(&head) {
                return Err(Error::Config(format!(
                    "{} is neither an .app directory, a .zip of one, nor a Mach-O executable",
                    path.display()
                )));
            }
        } else if !meta.is_dir() {
            return Err(Error::Config(format!(
                "{} is not a file or directory",
                path.display()
            )));
        }

        // Peek the bundle id so a running instance can be stopped before replacing it.
        let peek = if let Some(t) = &unzip_tmp {
            bundle::find_app_dir(t.path())
                .and_then(|a| bundle::read_app_info(&a))
                .ok()
        } else if meta.is_dir() {
            Some(bundle::read_app_info(&path)?)
        } else {
            None
        };
        let peek_id = peek
            .map(|i| i.bundle_id)
            .or_else(|| artifact.bundle_id.clone());
        let mut st = self.state.lock().await;
        if let Some(id) = &peek_id {
            if let Some(app) = st.running.remove(id) {
                self.stop_app(app).await;
            }
            if let Some(dir) = self.cfg.state_dir.as_deref() {
                let mut s = SessionState::load(dir);
                if let Some(app) = s.apps.remove(id) {
                    self.s_stop_app(&app).await;
                    s.save(dir)?;
                }
            }
        }
        let hint = artifact.bundle_id.clone();
        let unzip_dir = unzip_tmp.as_ref().map(|t| t.path().to_path_buf());
        let root2 = root.clone();
        let (dest, info) = tokio::task::spawn_blocking(move || {
            Self::install_blocking(root2, path, hint, unzip_dir)
        })
        .await
        .map_err(|e| Error::Config(format!("install task failed: {e}")))??;
        drop(unzip_tmp);
        self.note(&format!(
            "installed {} at {} (in Darling: {})",
            info.bundle_id,
            dest.display(),
            bundle::darling_path(&prefix, &dest)
        ));
        st.installed.insert(info.bundle_id.clone(), (dest, info));
        Ok(())
    }

    async fn launch(&self, bundle_id: &str) -> Result<()> {
        bundle::validate_bundle_id(bundle_id)?;
        if let Some(dir) = self.cfg.state_dir.clone() {
            return self.s_launch(&dir, bundle_id).await;
        }
        let mut st = self.state.lock().await;
        let display = st.display.as_ref().map(|d| d.name.clone()).ok_or_else(|| {
            Error::Config("darling backend is not booted; call boot() first".into())
        })?;
        if let Some(app) = st.running.get_mut(bundle_id) {
            if app.proc.try_exit().is_none() {
                tracing::info!(bundle_id, "already running");
                return Ok(());
            }
            st.running.remove(bundle_id);
        }
        let (app_path, info) = self.find_installed(&st, bundle_id)?;
        let prefix = self.prefix()?;
        let exe_in_darling = bundle::darling_path(&prefix, &app_path.join(&info.executable));
        let token = format!(
            "{}_{}",
            std::process::id(),
            self.seq.fetch_add(1, Ordering::Relaxed)
        );
        let mut env = self.darling_env();
        env.push(("DISPLAY".into(), display));
        env.extend(self.cfg.app_env.iter().cloned());
        let argv = launch_argv(&self.cfg.darling_bin, &token, &exe_in_darling, &[]);
        self.note(&format!("launching {bundle_id}: {exe_in_darling}"));
        let mut proc = self.runner.spawn(SpawnSpec {
            argv,
            env,
            logs: Some((self.logs.clone(), info.executable_name.clone())),
        })?;
        // Wait for the pid marker (normally < 1 s) or an early exit.
        let deadline = Instant::now() + self.cfg.command_timeout.min(Duration::from_secs(30));
        let mut inner_pid = None;
        loop {
            if let Some(p) = self.pid_from_logs(&token) {
                inner_pid = Some(p);
                break;
            }
            if let Some(code) = proc.try_exit() {
                let tail: Vec<String> = self
                    .logs
                    .query(&LogQuery {
                        process: Some(info.executable_name.clone()),
                        seconds: 0.0,
                        limit: 20,
                    })
                    .into_iter()
                    .map(|l| l.message)
                    .collect();
                return Err(Error::Process {
                    command: format!("darling shell {exe_in_darling}"),
                    code,
                    stderr: tail.join("\n"),
                });
            }
            if Instant::now() >= deadline {
                tracing::warn!(
                    bundle_id,
                    "launch wrapper did not report a pid; terminate will be best-effort"
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        st.running.insert(
            bundle_id.to_string(),
            RunningApp {
                info,
                proc,
                token,
                inner_pid,
            },
        );
        Ok(())
    }

    async fn terminate(&self, bundle_id: &str) -> Result<()> {
        if let Some(dir) = self.cfg.state_dir.clone() {
            let mut s = SessionState::load(&dir);
            let Some(app) = s.apps.remove(bundle_id) else {
                return Err(Error::NotFound(format!(
                    "app '{bundle_id}' is not running (not launched in session {})",
                    dir.display()
                )));
            };
            self.s_stop_app(&app).await;
            s.save(&dir)?;
            return Ok(());
        }
        let app = self.state.lock().await.running.remove(bundle_id);
        match app {
            Some(app) => {
                self.stop_app(app).await;
                Ok(())
            }
            None => Err(Error::NotFound(format!(
                "app '{bundle_id}' is not running (not launched by this backend)"
            ))),
        }
    }

    async fn screenshot(&self) -> Result<Screenshot> {
        let env = self.x_env().await?;
        let out = self
            .run_checked(
                argv::screenshot(&self.cfg.import_bin),
                env,
                self.cfg.command_timeout,
            )
            .await?;
        let shot = Screenshot::from_bytes(out.stdout);
        if Screenshot::png_dimensions(&shot.data).is_none() {
            return Err(Error::protocol("import did not produce a PNG"));
        }
        Ok(shot)
    }

    async fn tap(&self, at: Point) -> Result<()> {
        let argv = argv::tap(&self.cfg.xdotool_bin, at)?;
        let env = self.x_env().await?;
        self.run_checked(argv, env, self.cfg.command_timeout)
            .await?;
        Ok(())
    }

    async fn swipe(&self, swipe: Swipe) -> Result<()> {
        let argv = argv::swipe(&self.cfg.xdotool_bin, swipe.from, swipe.to, swipe.duration)?;
        let env = self.x_env().await?;
        self.run_checked(
            argv,
            env,
            self.cfg.command_timeout + Duration::from_secs(10),
        )
        .await?;
        Ok(())
    }

    async fn type_text(&self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let env = self.x_env().await?;
        let per_char = Duration::from_millis(u64::from(self.cfg.type_delay_ms) + 5);
        let timeout = self.cfg.command_timeout + per_char * text.chars().count() as u32;
        self.run_checked(
            argv::type_text(&self.cfg.xdotool_bin, text, self.cfg.type_delay_ms),
            env,
            timeout,
        )
        .await?;
        Ok(())
    }

    async fn press_button(&self, button: &str) -> Result<()> {
        let key = argv::button_keysym(button).ok_or_else(|| {
            Error::unsupported(
                BACKEND,
                format!(
                    "press_button('{button}'): a Mac has no home/power/volume buttons; use a key name \
                     (return, escape, tab, backspace, delete, space, up/down/left/right) or an X keysym chord like 'ctrl+a'"
                ),
            )
        })?;
        let env = self.x_env().await?;
        self.run_checked(
            argv::key(&self.cfg.xdotool_bin, &key),
            env,
            self.cfg.command_timeout,
        )
        .await?;
        Ok(())
    }

    async fn ui_tree(&self) -> Result<UiNode> {
        Err(Error::unsupported(
            BACKEND,
            "ui_tree: no accessibility bridge from Darling's AppKit to the host is known \
             (no AT-SPI export, and macOS AX APIs are not wired up); use screenshot + tap by pixel",
        ))
    }

    async fn logs(&self, query: &LogQuery) -> Result<Vec<LogLine>> {
        if let Some(dir) = self.cfg.state_dir.as_deref() {
            return Ok(self.s_logs(dir, query));
        }
        Ok(self.logs.query(query))
    }

    async fn shutdown(&self) -> Result<()> {
        if let Some(dir) = self.cfg.state_dir.clone() {
            self.s_shutdown(&dir).await?;
        }
        let mut st = self.state.lock().await;
        let apps: Vec<RunningApp> = st.running.drain().map(|(_, a)| a).collect();
        for app in apps {
            self.stop_app(app).await;
        }
        if let Some(mut d) = st.display.take() {
            if let Some(x) = d.xvfb.as_mut() {
                x.terminate(Duration::from_secs(2)).await;
                self.note(&format!("Xvfb {} stopped", d.name));
            }
        }
        st.warmed = false;
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Detached sessions (`DarlingConfig::state_dir`): one process per command.

impl DarlingBackend {
    fn s_display_alive(&self, s: &SessionState) -> bool {
        match (&s.display, s.xvfb_pid) {
            (Some(_), Some(pid)) => self.runner.is_alive(pid, "Xvfb"),
            // External display: trust the configuration.
            (Some(d), None) => self.cfg.display.as_deref() == Some(d.as_str()),
            _ => false,
        }
    }

    fn s_display(&self, dir: &Path) -> Result<String> {
        let s = SessionState::load(dir);
        match s.display.clone() {
            Some(d) if self.s_display_alive(&s) => Ok(d),
            _ => Err(Error::Config(format!(
                "darling backend is not booted (no live X display recorded in {}); run `macbox --backend darling boot` first",
                dir.join(session::STATE_FILE).display()
            ))),
        }
    }

    /// Is the app's `darling shell` client still the process we launched? Identity is
    /// `(host_pid, start time)`: the start time survives `exec` (the `/usr/local/bin/darling`
    /// shim execs `/usr/bin/darling`) but not pid reuse. Without a recorded start time the app
    /// counts as gone, so a stale pid is never signalled.
    fn s_app_alive(&self, a: &SessionApp) -> bool {
        match (a.host_pid, a.host_start) {
            (Some(p), Some(t)) => {
                self.runner.is_alive(p, "") && self.runner.start_time(p) == Some(t)
            }
            _ => false,
        }
    }

    async fn s_spawn_xvfb(&self, dir: &Path) -> Result<(String, u32)> {
        let c = &self.cfg;
        let deadline = Instant::now() + c.boot_timeout;
        let mut n = c.first_display;
        let log = dir.join("xvfb.log");
        for _ in 0..c.display_tries.max(1) {
            let sock = c.x11_socket_dir.join(format!("X{n}"));
            let lock = c
                .x11_socket_dir
                .parent()
                .unwrap_or(Path::new("/tmp"))
                .join(format!(".X{n}-lock"));
            if sock.exists() || lock.exists() {
                n += 1;
                continue;
            }
            let pid = self.runner.spawn_detached(
                &argv::xvfb(&c.xvfb_bin, n, c.screen, c.xvfb_disable_shm),
                &[],
                Some(&log),
            )?;
            loop {
                if sock.exists() {
                    self.note(&format!(
                        "Xvfb :{n} started detached, pid {pid} ({}x{}x{})",
                        c.screen.0, c.screen.1, c.screen.2
                    ));
                    return Ok((format!(":{n}"), pid));
                }
                if !self.runner.is_alive(pid, "Xvfb") {
                    tracing::debug!(display = n, "Xvfb exited early; trying the next display");
                    break;
                }
                if Instant::now() >= deadline {
                    self.runner.signal(pid, libc::SIGKILL);
                    return Err(Error::Timeout(
                        c.boot_timeout,
                        format!("Xvfb :{n} did not create {}", sock.display()),
                    ));
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            n += 1;
        }
        Err(Error::Config(format!(
            "no free X display in :{}..:{}",
            c.first_display,
            c.first_display + c.display_tries
        )))
    }

    async fn s_boot(&self, dir: &Path) -> Result<()> {
        session::ensure_dir(dir)?;
        let mut s = SessionState::load(dir);
        if !self.s_display_alive(&s) {
            match self.cfg.display.clone().filter(|d| !d.trim().is_empty()) {
                Some(name) => {
                    s.display = Some(name);
                    s.xvfb_pid = None;
                }
                None => {
                    let (name, pid) = self.s_spawn_xvfb(dir).await?;
                    s.display = Some(name);
                    s.xvfb_pid = Some(pid);
                }
            }
            s.apps.retain(|_, a| self.s_app_alive(a));
            s.warmed = false;
            s.save(dir)?;
        }
        // Cheap when darlingserver already runs (~0.4 s); also restarts it after a crash.
        self.warm().await?;
        s.warmed = true;
        s.save(dir)?;
        Ok(())
    }

    fn s_status(&self, dir: &Path) -> BackendStatus {
        let s = SessionState::load(dir);
        let alive = self.s_display_alive(&s);
        let running: Vec<String> = s
            .apps
            .iter()
            .filter(|(_, a)| self.s_app_alive(a))
            .map(|(id, _)| id.clone())
            .collect();
        let prefix = self
            .cfg
            .resolved_prefix()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "?".into());
        let detail = match &s.display {
            Some(name) => format!(
                "display {name}{}{}; darling {}; prefix {prefix}; session {}; running: [{}]",
                match s.xvfb_pid {
                    Some(p) => format!(" (Xvfb pid {p}, detached)"),
                    None => " (external)".into(),
                },
                if alive { "" } else { " DEAD" },
                if s.warmed { "warm" } else { "not started" },
                dir.display(),
                running.join(", ")
            ),
            None => format!("not booted; prefix {prefix}; session {}", dir.display()),
        };
        BackendStatus {
            backend: BACKEND.into(),
            platform: Platform::Macos,
            ready: alive && s.warmed,
            detail,
        }
    }

    async fn s_launch(&self, dir: &Path, bundle_id: &str) -> Result<()> {
        let display = self.s_display(dir)?;
        if let Some(a) = SessionState::load(dir).apps.get(bundle_id) {
            if self.s_app_alive(a) {
                tracing::info!(bundle_id, "already running");
                return Ok(());
            }
        }
        let (app_path, info) = {
            let st = self.state.lock().await;
            self.find_installed(&st, bundle_id)?
        };
        let prefix = self.prefix()?;
        let exe_in_darling = bundle::darling_path(&prefix, &app_path.join(&info.executable));
        let token = format!(
            "{}_{}",
            std::process::id(),
            self.seq.fetch_add(1, Ordering::Relaxed)
        );
        let mut env = self.darling_env();
        env.push(("DISPLAY".into(), display));
        env.extend(self.cfg.app_env.iter().cloned());
        let argv = launch_argv(&self.cfg.darling_bin, &token, &exe_in_darling, &[]);
        let log = session::app_log_path(dir, bundle_id);
        if let Some(parent) = log.parent() {
            session::ensure_dir(parent)?;
        }
        std::fs::write(&log, b"")?;
        self.note(&format!(
            "launching {bundle_id} (detached): {exe_in_darling}"
        ));
        let host_pid = self.runner.spawn_detached(&argv, &env, Some(&log))?;
        let host_start = self.runner.start_time(host_pid);
        if host_start.is_none() {
            tracing::warn!(
                bundle_id,
                host_pid,
                "cannot read the client's start time; later commands will not track or stop it"
            );
        }
        let deadline = Instant::now() + self.cfg.command_timeout.min(Duration::from_secs(30));
        let marker = |log: &Path| {
            std::fs::read_to_string(log)
                .ok()
                .and_then(|t| t.lines().find_map(|l| parse_pid_marker(l, &token)))
        };
        let mut inner_pid = None;
        loop {
            if let Some(p) = marker(&log) {
                inner_pid = Some(p);
                break;
            }
            if !self.runner.is_alive(host_pid, "") {
                let tail: Vec<String> = session::read_log_lines(&log, &info.executable_name, 20)
                    .into_iter()
                    .map(|l| l.message)
                    .collect();
                return Err(Error::Process {
                    command: format!("darling shell {exe_in_darling}"),
                    code: None,
                    stderr: tail.join("\n"),
                });
            }
            if Instant::now() >= deadline {
                tracing::warn!(
                    bundle_id,
                    "launch wrapper did not report a pid; terminate will be best-effort"
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let mut s = SessionState::load(dir);
        s.apps.insert(
            bundle_id.to_string(),
            SessionApp {
                executable_name: info.executable_name.clone(),
                host_pid: Some(host_pid),
                host_start,
                inner_pid,
                log,
            },
        );
        s.save(dir)
    }

    async fn s_stop_app(&self, app: &SessionApp) {
        if self.s_app_alive(app) {
            if let Some(pid) = app.inner_pid {
                for sig in ["TERM", "KILL"] {
                    let argv = kill_argv(&self.cfg.darling_bin, sig, pid);
                    if let Err(e) = self
                        .runner
                        .run(&argv, &self.darling_env(), self.cfg.command_timeout)
                        .await
                    {
                        tracing::warn!(error = %e, "darling kill failed");
                    }
                    let deadline = Instant::now() + Duration::from_secs(3);
                    while Instant::now() < deadline && self.s_app_alive(app) {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    if !self.s_app_alive(app) {
                        break;
                    }
                }
            }
            // Best effort on the host side (EPERM for the setuid client is harmless).
            if let Some(p) = app.host_pid.filter(|_| self.s_app_alive(app)) {
                self.runner.signal(p, libc::SIGKILL);
            }
        }
        self.note(&format!("stopped {}", app.executable_name));
    }

    fn s_logs(&self, dir: &Path, query: &LogQuery) -> Vec<LogLine> {
        let s = SessionState::load(dir);
        let want = query
            .process
            .as_deref()
            .map(str::to_lowercase)
            .filter(|w| !w.is_empty());
        let mut out = Vec::new();
        for a in s.apps.values() {
            if want
                .as_deref()
                .is_some_and(|w| !a.executable_name.to_lowercase().contains(w))
            {
                continue;
            }
            out.extend(session::read_log_lines(
                &a.log,
                &a.executable_name,
                query.limit,
            ));
        }
        let start = out.len().saturating_sub(query.limit);
        out.split_off(start)
    }

    async fn s_shutdown(&self, dir: &Path) -> Result<()> {
        let s = SessionState::load(dir);
        for app in s.apps.values() {
            self.s_stop_app(app).await;
        }
        if let Some(pid) = s.xvfb_pid.filter(|p| self.runner.is_alive(*p, "Xvfb")) {
            self.runner.signal(pid, libc::SIGTERM);
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline && self.runner.is_alive(pid, "Xvfb") {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            if self.runner.is_alive(pid, "Xvfb") {
                self.runner.signal(pid, libc::SIGKILL);
            }
            self.note(&format!(
                "Xvfb {} stopped",
                s.display.as_deref().unwrap_or("?")
            ));
        }
        SessionState::clear(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::FakeRunner;

    fn sv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn launch_and_kill_argv() {
        let v = launch_argv(
            Path::new("darling"),
            "7_1",
            "/Applications/A B.app/Contents/MacOS/A",
            &[],
        );
        assert_eq!(
            v,
            sv(&[
                "darling",
                "shell",
                "/bin/sh",
                "-c",
                "echo MACBOX_PID_7_1=$$; exec \"$0\" \"$@\"",
                "/Applications/A B.app/Contents/MacOS/A"
            ])
        );
        assert_eq!(
            kill_argv(Path::new("darling"), "TERM", 30),
            sv(&["darling", "shell", "/bin/kill", "-TERM", "30"])
        );
        assert_eq!(parse_pid_marker("MACBOX_PID_7_1=30", "7_1"), Some(30));
        assert_eq!(parse_pid_marker("MACBOX_PID_7_2=30", "7_1"), None);
        assert_eq!(parse_pid_marker("MACBOX_PID_7_1=x", "7_1"), None);
    }

    #[test]
    fn app_root_validation() {
        let p = Path::new("/home/u/.darling");
        assert_eq!(
            app_root(p, "/Applications").unwrap(),
            PathBuf::from("/home/u/.darling/Applications")
        );
        assert_eq!(
            app_root(p, "Users/me/Apps/").unwrap(),
            PathBuf::from("/home/u/.darling/Users/me/Apps")
        );
        assert!(app_root(p, "/../etc").is_err());
        assert!(app_root(p, "/").is_err());
        assert!(app_root(p, "a//b").is_err());
    }

    struct Fixture {
        _t: tempfile::TempDir,
        prefix: PathBuf,
        cfg: DarlingConfig,
        work: PathBuf,
    }

    fn fixture() -> Fixture {
        let t = tempfile::tempdir().unwrap();
        let prefix = t.path().join("prefix");
        std::fs::create_dir_all(&prefix).unwrap();
        let x11 = t.path().join("x11");
        std::fs::create_dir_all(&x11).unwrap();
        let work = t.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        let cfg = DarlingConfig {
            prefix: Some(prefix.clone()),
            x11_socket_dir: x11,
            first_display: 4242,
            boot_timeout: Duration::from_secs(5),
            ..Default::default()
        };
        Fixture {
            _t: t,
            prefix,
            cfg,
            work,
        }
    }

    /// Fake runner: Xvfb spawn creates the socket; darling launch reports pid 30 into the logs.
    /// The warm-up `darling shell /bin/sh -c true` exits at once with `code`.
    fn warm_exits(code: i32) -> impl Fn(&SpawnSpec) -> Option<i32> + Send + Sync + 'static {
        move |spec| {
            (spec.logs.is_none() && spec.argv.last().map(String::as_str) == Some("true"))
                .then_some(code)
        }
    }

    fn fake(x11: PathBuf) -> FakeRunner {
        FakeRunner::new()
            .exits_with(warm_exits(0))
            .on_spawn(move |spec| {
                if spec.argv[0].ends_with("Xvfb") {
                    let n = spec.argv[1].trim_start_matches(':');
                    std::fs::write(x11.join(format!("X{n}")), b"").unwrap();
                }
                if let Some((logs, name)) = &spec.logs {
                    let script = &spec.argv[4];
                    let token = script
                        .trim_start_matches("echo MACBOX_PID_")
                        .split('=')
                        .next()
                        .unwrap();
                    logs.push_line(name, "stdout", &format!("MACBOX_PID_{token}=30"));
                    logs.push_line(name, "stdout", "hello from app");
                }
            })
            .respond("import -window", CommandOutput::ok(png_1x1()))
    }

    fn png_1x1() -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&1280u32.to_be_bytes());
        png.extend_from_slice(&800u32.to_be_bytes());
        png
    }

    fn make_app(dir: &Path, name: &str, id: &str) -> PathBuf {
        let app = dir.join(name);
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            bundle::info_plist_xml(id, "Hello"),
        )
        .unwrap();
        std::fs::write(app.join("Contents/MacOS/Hello"), [0xcf, 0xfa, 0xed, 0xfe]).unwrap();
        app
    }

    fn artifact(path: PathBuf, id: Option<&str>) -> Artifact {
        Artifact {
            path,
            platform: Platform::Macos,
            bundle_id: id.map(String::from),
            signed: false,
        }
    }

    /// Each step uses a *new* backend (as the CLI does, one process per command); the
    /// session state dir carries the display, pids and logs between them.
    #[tokio::test]
    async fn detached_session_across_backends() {
        let f = fixture();
        let state = f.work.join("state");
        let x11 = f.cfg.x11_socket_dir.clone();
        let st2 = state.clone();
        let runner = Arc::new(
            FakeRunner::new()
                .exits_with(warm_exits(0))
                .on_spawn(move |spec| {
                    if spec.argv[0].ends_with("Xvfb") {
                        let n = spec.argv[1].trim_start_matches(':');
                        std::fs::write(x11.join(format!("X{n}")), b"").unwrap();
                    }
                    if let Some(script) = spec.argv.get(4).filter(|a| a.starts_with("echo ")) {
                        let token = script
                            .trim_start_matches("echo MACBOX_PID_")
                            .split('=')
                            .next()
                            .unwrap();
                        std::fs::write(
                            session::app_log_path(&st2, "dev.macbox.hello"),
                            format!("MACBOX_PID_{token}=30\nwindow shown\nbutton clicked\n"),
                        )
                        .unwrap();
                    }
                })
                .respond("import -window", CommandOutput::ok(png_1x1())),
        );
        let cfg = DarlingConfig {
            state_dir: Some(state.clone()),
            ..f.cfg.clone()
        };
        let new = || DarlingBackend::with_runner(cfg.clone(), runner.clone());

        // Not booted yet: input commands explain what to do.
        let e = new().tap(Point { x: 1.0, y: 1.0 }).await.unwrap_err();
        assert!(e.to_string().contains("boot"), "{e}");

        new().boot().await.unwrap();
        let saved = SessionState::load(&state);
        assert_eq!(saved.display.as_deref(), Some(":4242"));
        assert_eq!(saved.xvfb_pid, Some(10_001));
        assert!(saved.warmed);
        // Booting again reuses the live Xvfb (only one Xvfb spawn) and re-warms.
        new().boot().await.unwrap();
        let xvfbs = runner
            .argvs()
            .iter()
            .filter(|a| a[0].ends_with("Xvfb"))
            .count();
        assert_eq!(xvfbs, 1);

        let app = make_app(&f.work, "Hello.app", "dev.macbox.hello");
        new().install(&artifact(app, None)).await.unwrap();
        new().launch("dev.macbox.hello").await.unwrap();
        let s = SessionState::load(&state);
        let a = &s.apps["dev.macbox.hello"];
        assert_eq!(
            (a.inner_pid, a.executable_name.as_str()),
            (Some(30), "Hello")
        );

        let b = new();
        assert!(Screenshot::png_dimensions(&b.screenshot().await.unwrap().data).is_some());
        b.tap(Point { x: 5.0, y: 6.0 }).await.unwrap();
        let calls = runner.calls.lock().unwrap().clone();
        let tap = calls.iter().rev().find(|c| c.argv[0] == "xdotool").unwrap();
        assert!(tap.env.contains(&("DISPLAY".into(), ":4242".into())));
        let st = b.status().await.unwrap();
        assert!(st.ready, "{}", st.detail);
        assert!(st.detail.contains("dev.macbox.hello"), "{}", st.detail);
        let q = |p: Option<&str>| LogQuery {
            process: p.map(String::from),
            seconds: 5.0,
            limit: 100,
        };
        let lines = b.logs(&q(Some("hello"))).await.unwrap();
        assert!(lines.iter().any(|l| l.message == "button clicked"));
        assert!(b.logs(&q(Some("other"))).await.unwrap().is_empty());
        drop(b);

        // terminate: `darling shell /bin/kill -TERM 30`; the fake client "exits" once it sees it.
        let r2 = runner.clone();
        let flip = tokio::spawn(async move {
            loop {
                if r2
                    .argvs()
                    .iter()
                    .any(|a| a.get(2).is_some_and(|x| x == "/bin/kill"))
                {
                    let alive = r2.alive.lock().unwrap();
                    for a in alive.iter() {
                        *a.lock().unwrap() = false;
                    }
                    // Keep Xvfb (the first spawn) alive.
                    *alive[0].lock().unwrap() = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        new().terminate("dev.macbox.hello").await.unwrap();
        flip.await.unwrap();
        assert!(runner
            .argvs()
            .contains(&sv(&["darling", "shell", "/bin/kill", "-TERM", "30"])));
        assert!(SessionState::load(&state).apps.is_empty());
        assert!(new().terminate("dev.macbox.hello").await.is_err());

        new().shutdown().await.unwrap();
        assert!(!state.join(session::STATE_FILE).exists());
        assert!(!runner.is_alive(10_001, "Xvfb"));
        assert!(!new().status().await.unwrap().ready);
    }

    /// The app's client died and an unrelated process got its pid: later commands must not
    /// report it as running nor signal it (neither `darling shell /bin/kill` nor a host kill).
    #[tokio::test]
    async fn detached_session_ignores_reused_pid() {
        let f = fixture();
        let state = f.work.join("state");
        let x11 = f.cfg.x11_socket_dir.clone();
        let st2 = state.clone();
        let runner = Arc::new(
            FakeRunner::new()
                .exits_with(warm_exits(0))
                .on_spawn(move |spec| {
                    if spec.argv[0].ends_with("Xvfb") {
                        let n = spec.argv[1].trim_start_matches(':');
                        std::fs::write(x11.join(format!("X{n}")), b"").unwrap();
                    }
                    if let Some(script) = spec.argv.get(4).filter(|a| a.starts_with("echo ")) {
                        let token = script
                            .trim_start_matches("echo MACBOX_PID_")
                            .split('=')
                            .next()
                            .unwrap();
                        std::fs::write(
                            session::app_log_path(&st2, "dev.macbox.hello"),
                            format!("MACBOX_PID_{token}=30\n"),
                        )
                        .unwrap();
                    }
                }),
        );
        let cfg = DarlingConfig {
            state_dir: Some(state.clone()),
            ..f.cfg.clone()
        };
        let new = || DarlingBackend::with_runner(cfg.clone(), runner.clone());
        new().boot().await.unwrap();
        let app = make_app(&f.work, "Hello.app", "dev.macbox.hello");
        new().install(&artifact(app, None)).await.unwrap();
        new().launch("dev.macbox.hello").await.unwrap();
        let a = SessionState::load(&state).apps["dev.macbox.hello"].clone();
        let host = a.host_pid.unwrap();
        assert_eq!(a.host_start, Some(1));
        assert!(new()
            .status()
            .await
            .unwrap()
            .detail
            .contains("running: [dev.macbox.hello]"));

        // Client exits; the pid comes back as someone else's process.
        runner.signal(host, libc::SIGKILL);
        runner.signals.lock().unwrap().clear();
        runner.reuse_pid(host);
        assert!(runner.is_alive(host, ""));

        let st = new().status().await.unwrap();
        assert!(st.detail.contains("running: []"), "{}", st.detail);
        new().terminate("dev.macbox.hello").await.unwrap();
        new().shutdown().await.unwrap();
        assert!(
            !runner
                .argvs()
                .iter()
                .any(|a| a.get(2).is_some_and(|x| x == "/bin/kill")),
            "no darling kill for a reused pid"
        );
        assert!(
            !runner
                .signals
                .lock()
                .unwrap()
                .iter()
                .any(|(p, _)| *p == host),
            "no host signal for a reused pid: {:?}",
            runner.signals.lock().unwrap()
        );
        assert!(runner.is_alive(host, ""), "the unrelated process survives");
    }

    /// State written by an older macbox has no `host_start`: the app is not tracked or killed.
    #[tokio::test]
    async fn detached_session_without_start_time_is_not_signalled() {
        let f = fixture();
        let state = f.work.join("state");
        let runner = Arc::new(FakeRunner::new());
        let host = runner
            .spawn_detached(&sv(&["darling", "shell"]), &[], None)
            .unwrap();
        let mut s = SessionState::default();
        s.apps.insert(
            "dev.old".into(),
            SessionApp {
                executable_name: "Old".into(),
                host_pid: Some(host),
                host_start: None,
                inner_pid: Some(30),
                log: session::app_log_path(&state, "dev.old"),
            },
        );
        s.save(&state).unwrap();
        let cfg = DarlingConfig {
            state_dir: Some(state.clone()),
            ..f.cfg.clone()
        };
        let b = DarlingBackend::with_runner(cfg, runner.clone());
        b.terminate("dev.old").await.unwrap();
        assert!(!runner
            .argvs()
            .iter()
            .any(|a| a.get(2).is_some_and(|x| x == "/bin/kill")));
        assert!(runner.signals.lock().unwrap().is_empty());
        assert!(runner.is_alive(host, ""));
    }

    #[tokio::test]
    async fn full_flow_with_fake_runner() {
        let f = fixture();
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()));
        let b = DarlingBackend::with_runner(f.cfg.clone(), runner.clone());

        // Calls that need a display fail before boot.
        assert!(b.tap(Point { x: 1.0, y: 1.0 }).await.is_err());
        assert!(b.launch("dev.macbox.hello").await.is_err());
        assert!(!b.status().await.unwrap().ready);

        b.boot().await.unwrap();
        b.boot().await.unwrap(); // idempotent
        assert_eq!(b.display().await.as_deref(), Some(":4242"));
        let st = b.status().await.unwrap();
        assert!(st.ready, "{st:?}");
        assert!(st.detail.contains("Xvfb, ours"));

        let app = make_app(&f.work, "Hello.app", "dev.macbox.hello");
        b.install(&artifact(app, None)).await.unwrap();
        assert!(f
            .prefix
            .join("Applications/Hello.app/Contents/MacOS/Hello")
            .is_file());

        b.launch("dev.macbox.hello").await.unwrap();
        assert_eq!(b.app_pid("dev.macbox.hello").await, Some(30));
        b.tap(Point { x: 640.0, y: 436.0 }).await.unwrap();
        b.swipe(Swipe {
            from: Point { x: 0.0, y: 0.0 },
            to: Point { x: 10.0, y: 10.0 },
            duration: 0.1,
        })
        .await
        .unwrap();
        b.type_text("hi").await.unwrap();
        b.press_button("enter").await.unwrap();
        assert!(matches!(
            b.press_button("home").await,
            Err(Error::Unsupported { .. })
        ));
        assert!(matches!(b.ui_tree().await, Err(Error::Unsupported { .. })));
        let shot = b.screenshot().await.unwrap();
        assert_eq!((shot.width, shot.height), (1280, 800));

        let logs = b
            .logs(&LogQuery {
                process: Some("hello".into()),
                seconds: 60.0,
                limit: 10,
            })
            .await
            .unwrap();
        assert!(logs.iter().any(|l| l.message == "hello from app"));

        b.terminate("dev.macbox.hello").await.unwrap();
        assert!(b.terminate("dev.macbox.hello").await.is_err());
        b.shutdown().await.unwrap();
        assert!(b.display().await.is_none());

        let calls = runner.calls.lock().unwrap().clone();
        let argvs: Vec<Vec<String>> = calls.iter().map(|c| c.argv.clone()).collect();
        let prefix_s = f.prefix.to_string_lossy().into_owned();
        // Xvfb spawned with MIT-SHM disabled.
        assert!(argvs.iter().any(|a| a[0] == "Xvfb"
            && a[1] == ":4242"
            && a.ends_with(&sv(&["-extension", "MIT-SHM"]))));
        // Warm-up with DPREFIX.
        let warm = calls
            .iter()
            .find(|c| c.argv == argv::darling_warm(Path::new("darling")))
            .unwrap();
        assert!(warm.env.contains(&("DPREFIX".into(), prefix_s.clone())));
        // Launch path inside Darling, with DISPLAY.
        let launch = calls
            .iter()
            .find(|c| c.spawned && c.argv[0] == "darling" && c.argv.last().unwrap() != "true")
            .unwrap();
        assert_eq!(
            launch.argv.last().unwrap(),
            "/Applications/Hello.app/Contents/MacOS/Hello"
        );
        assert!(launch.env.contains(&("DISPLAY".into(), ":4242".into())));
        // Input commands carry DISPLAY.
        let tap = calls
            .iter()
            .find(|c| c.argv.get(1).map(String::as_str) == Some("mousemove"))
            .unwrap();
        assert_eq!(
            tap.argv,
            sv(&["xdotool", "mousemove", "640", "436", "click", "1"])
        );
        assert!(tap.env.contains(&("DISPLAY".into(), ":4242".into())));
        assert!(argvs.contains(&sv(&["xdotool", "key", "Return"])));
        assert!(argvs.contains(&sv(&["xdotool", "type", "--delay", "12", "--", "hi"])));
        // Terminate went through darling's /bin/kill with the reported pid.
        assert!(argvs.contains(&sv(&["darling", "shell", "/bin/kill", "-TERM", "30"])));
    }

    #[tokio::test]
    async fn install_validations() {
        let f = fixture();
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()));
        let b = DarlingBackend::with_runner(f.cfg.clone(), runner.clone());

        // iOS artifacts are rejected.
        let app = make_app(&f.work, "Hello.app", "dev.macbox.hello");
        let mut a = artifact(app.clone(), None);
        a.platform = Platform::Ios;
        assert!(matches!(
            b.install(&a).await,
            Err(Error::Unsupported { .. })
        ));
        // Missing path, garbage file.
        assert!(b
            .install(&artifact(f.work.join("nope"), None))
            .await
            .is_err());
        std::fs::write(f.work.join("junk.bin"), b"hello").unwrap();
        assert!(b
            .install(&artifact(f.work.join("junk.bin"), None))
            .await
            .is_err());

        // Bare Mach-O gets wrapped with the given bundle id; reinstall replaces it.
        std::fs::write(f.work.join("tool"), [0xcf, 0xfa, 0xed, 0xfe, 0, 0]).unwrap();
        b.install(&artifact(f.work.join("tool"), Some("dev.macbox.tool")))
            .await
            .unwrap();
        b.install(&artifact(f.work.join("tool"), Some("dev.macbox.tool")))
            .await
            .unwrap();
        let info = bundle::read_app_info(&f.prefix.join("Applications/tool.app")).unwrap();
        assert_eq!(info.bundle_id, "dev.macbox.tool");

        // Installing the same bundle id under another name removes the old copy.
        let renamed = make_app(&f.work, "Renamed.app", "dev.macbox.tool");
        b.install(&artifact(renamed, None)).await.unwrap();
        assert!(!f.prefix.join("Applications/tool.app").exists());
        assert!(f.prefix.join("Applications/Renamed.app").exists());

        // Zip with a traversal entry is rejected before extraction.
        std::fs::write(f.work.join("evil.zip"), b"PK\x03\x04junk").unwrap();
        let evil = DarlingBackend::with_runner(
            f.cfg.clone(),
            Arc::new(
                FakeRunner::new().respond("unzip -Z1", CommandOutput::ok("A.app/\n../../etc/x\n")),
            ),
        );
        let e = evil
            .install(&artifact(f.work.join("evil.zip"), None))
            .await
            .unwrap_err();
        assert!(e.to_string().contains("escapes"), "{e}");

        // Prefix must exist (no silent creation before Darling initialised it).
        let mut cfg = f.cfg.clone();
        cfg.prefix = Some(f.work.join("no-prefix"));
        let b2 = DarlingBackend::with_runner(cfg, runner);
        assert!(b2
            .install(&artifact(app, None))
            .await
            .unwrap_err()
            .to_string()
            .contains("boot()"));
        // No leftovers from staging.
        let leftovers: Vec<_> = std::fs::read_dir(f.prefix.join("Applications"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".macbox"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[tokio::test]
    async fn launch_failure_reports_app_output() {
        let f = fixture();
        let x11 = f.cfg.x11_socket_dir.clone();
        let runner = FakeRunner::new()
            .exits_with(warm_exits(0))
            .on_spawn(move |spec| {
                if spec.argv[0].ends_with("Xvfb") {
                    std::fs::write(
                        x11.join(format!("X{}", spec.argv[1].trim_start_matches(':'))),
                        b"",
                    )
                    .unwrap();
                }
                if let Some((logs, name)) = &spec.logs {
                    logs.push_line(name, "stderr", "dyld: Library not loaded");
                }
            });
        let runner = Arc::new(runner);
        let b = DarlingBackend::with_runner(f.cfg.clone(), runner.clone());
        b.boot().await.unwrap();
        b.install(&artifact(
            make_app(&f.work, "Hello.app", "dev.macbox.hello"),
            None,
        ))
        .await
        .unwrap();
        // Mark the next spawned process as already exited.
        let b_launch = async {
            let r = b.launch("dev.macbox.hello");
            tokio::pin!(r);
            loop {
                tokio::select! {
                    res = &mut r => break res,
                    _ = tokio::time::sleep(Duration::from_millis(10)) => {
                        for a in runner.alive.lock().unwrap().iter().skip(1) {
                            *a.lock().unwrap() = false;
                        }
                    }
                }
            }
        };
        let e = b_launch.await.unwrap_err();
        assert!(e.to_string().contains("Library not loaded"), "{e}");
        assert!(matches!(
            b.launch("dev.unknown").await,
            Err(Error::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn boot_reports_failed_warmup() {
        let f = fixture();
        let x11 = f.cfg.x11_socket_dir.clone();
        let runner = FakeRunner::new()
            .exits_with(warm_exits(127))
            .on_spawn(move |spec| {
                if spec.argv[0].ends_with("Xvfb") {
                    std::fs::write(
                        x11.join(format!("X{}", spec.argv[1].trim_start_matches(':'))),
                        b"",
                    )
                    .unwrap();
                }
            });
        let b = DarlingBackend::with_runner(f.cfg.clone(), Arc::new(runner));
        match b.boot().await {
            Err(Error::Process { code, .. }) => assert_eq!(code, Some(127)),
            other => panic!("unexpected {other:?}"),
        }
        assert!(!b.status().await.unwrap().ready);
    }
}
