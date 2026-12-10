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
//! - **Input/screenshots** go through the X server, in-process over one cached connection
//!   ([`crate::xserver`]): `GetImage` on the root window + PNG encoding, and XTEST events that
//!   mirror what `xdotool` sends ([`crate::keymap`]). `import` / `xdotool` remain the fallback
//!   ([`XMode`]). Coordinates are X screen pixels; Xvfb is a 1x display, so points == pixels.
//! - **Terminate** signals the app's host process directly when it can be found (`NSpid` in
//!   `/proc`), else `darling shell /bin/kill`.
//! - **ui_tree** comes from `libmacbox_inspector.dylib` (`runtime/inspector`) when
//!   [`DarlingConfig::inspector_dylib`] is set: every launch injects it with
//!   `DYLD_INSERT_LIBRARIES` and a per-launch socket, and `ui_tree` asks the app for its view tree
//!   (frames in X11 root pixels, the space of `tap`). Direct actions are in
//!   [`crate::inspector::ElementActions`]. Without the dylib, `ui_tree` is unsupported (Darling's
//!   AppKit has no accessibility bridge) and everything else stays pixel input.
//! - **Asset catalogs**: `install` converts every `Assets.car` in the installed copy with
//!   `car-extract` ([`crate::assets`]), and `launch` injects the assets shim
//!   ([`DarlingConfig::assets_shim`]) with `MACBOX_APPEARANCE`.
//! - **AppKit theme and fixes**: `boot` and `launch` copy `MacboxTheme.backend`
//!   ([`DarlingConfig::appkit_theme`], `runtime/fidelity`) into the prefix ([`crate::theme`]).
//! - **Terminate** sends SIGKILL by default: an app that dies from a catchable signal under
//!   Darling is left as a zombie `mldr` (see [`DarlingConfig::graceful_terminate`]).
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
use crate::assets;
use crate::bundle::{self, AppInfo};
use crate::config::{DarlingConfig, XMode};
use crate::frame::{Frame, Rect};
use crate::inspector::{
    self, ActionPath, ElementActions, ElementHit, ElementTarget, LaunchInjection,
};
use crate::keymap::{self, InputEvent, KeyMap};
use crate::logs::LogBuffer;
use crate::runner::{CommandOutput, ProcessRunner, RunningProcess, SpawnSpec, SystemRunner};
use crate::session::{self, SessionApp, SessionState};
use crate::xserver::{Backoff, WindowInfo, X11Connector, XConnector, XServer};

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
    /// Linux path of its inspector socket, when launched with the inspector.
    inspector_socket: Option<PathBuf>,
    launched: Instant,
}

/// One app that may answer inspector requests.
#[derive(Debug, Clone)]
struct InspectorApp {
    bundle_id: String,
    socket: PathBuf,
    /// Keep retrying a missing socket until then.
    ready_by: Instant,
}

#[derive(Default)]
struct State {
    display: Option<ActiveDisplay>,
    /// `start-desktop.sh` ran on `display`.
    desktop: bool,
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
    /// In-process X access (`None` => always the external tools).
    x: Option<Arc<dyn XConnector>>,
    x_mode: XMode,
    /// The cached X connection (blocking I/O; only touched from `spawn_blocking`).
    xcache: Arc<std::sync::Mutex<Option<XCached>>>,
}

struct XCached {
    display: String,
    server: Box<dyn XServer>,
}

/// Why the in-process X path did not complete.
enum XFail {
    /// Nothing was sent (no connection, no XTEST, unmappable text): the tools can do it instead.
    Unavailable(Error),
    /// Failed part-way (events may have been sent): report, do not repeat.
    Failed(Error),
}

impl XFail {
    fn into_error(self) -> Error {
        match self {
            XFail::Unavailable(e) | XFail::Failed(e) => e,
        }
    }
}

/// Outcome of an in-process input attempt.
enum Sent {
    /// Sent up to the first pause; the remaining events (starting with a pause) follow.
    Done(Vec<InputEvent>),
    /// The keymap cannot express it (e.g. a character not on the keyboard): use xdotool.
    Unmappable,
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

/// `bash <register-app-fonts.sh> <Linux bundle path> [--state-dir <dir>]` (through `bash`, so
/// a script copied without its exec bit still runs).
pub fn fonts_register_argv(script: &Path, app: &Path, state: Option<&Path>) -> Vec<String> {
    let mut v = vec![
        "bash".to_string(),
        script.to_string_lossy().into_owned(),
        app.to_string_lossy().into_owned(),
    ];
    if let Some(d) = state {
        v.push("--state-dir".into());
        v.push(d.to_string_lossy().into_owned());
    }
    v
}

/// The path in register-app-fonts.sh's `export FONTCONFIG_FILE=<path>` line.
pub fn parse_fontconfig_export(stdout: &str) -> Option<PathBuf> {
    stdout
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("export FONTCONFIG_FILE="))
        .map(|p| PathBuf::from(p.trim().trim_matches(['"', '\''])))
        .filter(|p| p.is_absolute())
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
        let mut b = Self::with_runner(cfg.with_discovered_tools(), Arc::new(SystemRunner));
        b.real_processes = true;
        b.x = Some(Arc::new(X11Connector));
        if let Some(m) = std::env::var("MACBOX_DARLING_X")
            .ok()
            .and_then(|v| XMode::parse(&v))
        {
            b.x_mode = m;
        }
        b
    }

    /// Use `x` for in-process screenshots and input (tests pass a
    /// [`crate::xserver::FakeXServer`]). Without it ([`with_runner`](Self::with_runner)'s
    /// default) the backend always runs `import` / `xdotool`.
    pub fn with_x(mut self, x: Arc<dyn XConnector>) -> Self {
        self.x = Some(x);
        self
    }

    /// A backend with a custom [`ProcessRunner`] (tests use [`crate::runner::FakeRunner`]).
    pub fn with_runner(cfg: DarlingConfig, runner: Arc<dyn ProcessRunner>) -> Self {
        let logs = Arc::new(LogBuffer::new(cfg.log_capacity));
        let cfg_mode = cfg.x_mode;
        DarlingBackend {
            cfg,
            runner,
            state: Mutex::new(State::default()),
            logs,
            seq: AtomicU64::new(0),
            real_processes: false,
            x: None,
            x_mode: cfg_mode,
            xcache: Arc::new(std::sync::Mutex::new(None)),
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
            let mut bo = Backoff::new(Duration::from_millis(20));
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
                bo.wait().await;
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
        let mut bo = Backoff::new(Duration::from_millis(50));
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
            bo.wait().await;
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
                for sig in self.stop_signals() {
                    self.signal_inner(pid, &name, sig).await;
                    let deadline = Instant::now() + Duration::from_secs(3);
                    let mut bo = Backoff::new(Duration::from_millis(50));
                    while Instant::now() < deadline && app.proc.try_exit().is_none() {
                        bo.wait().await;
                    }
                    if app.proc.try_exit().is_some() {
                        break;
                    }
                }
            }
        }
        // Best effort on the host side too (no-op if the setuid client already exited).
        app.proc.terminate(Duration::from_millis(500)).await;
        if let Some(sock) = &app.inspector_socket {
            let _ = std::fs::remove_file(sock);
        }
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

    /// Copy [`DarlingConfig::appkit_theme`] into the prefix when it is missing or different.
    /// Never fails the caller: problems are logged.
    /// Bring up runtime/desktop on `display` (`start-desktop.sh start`, idempotent: ~0.2 s when
    /// it already runs). True when it reported `DESKTOP_READY=1`; failures only warn.
    async fn ensure_desktop(&self, display: &str) -> bool {
        let Some(script) = self.cfg.desktop_script.clone() else {
            return false;
        };
        let argv = desktop_argv(&script, "start");
        let (w, h, _) = self.cfg.screen;
        let env = vec![
            ("DISPLAY".to_string(), display.to_string()),
            ("MACBOX_DESKTOP".to_string(), "mac".to_string()),
            ("MACBOX_SCREEN".to_string(), format!("{w}x{h}")),
        ];
        let t = Instant::now();
        match self.runner.run(&argv, &env, DESKTOP_TIMEOUT).await {
            Ok(o)
                if o.success()
                    && String::from_utf8_lossy(&o.stdout).contains("DESKTOP_READY=1") =>
            {
                self.note(&format!(
                    "desktop up on {display} in {} ms",
                    t.elapsed().as_millis()
                ));
                true
            }
            Ok(o) => {
                let msg = format!(
                    "warning: desktop did not start on {display} (exit {:?}): {}",
                    o.code,
                    String::from_utf8_lossy(&o.stderr).trim()
                );
                tracing::warn!("{msg}");
                self.logs.push_line(PROCESS_MACBOX, "warn", &msg);
                false
            }
            Err(e) => {
                let msg = format!("warning: desktop did not start on {display}: {e}");
                tracing::warn!("{msg}");
                self.logs.push_line(PROCESS_MACBOX, "warn", &msg);
                false
            }
        }
    }

    /// `start-desktop.sh stop` on `display` (the Xvfb itself is stopped by the caller).
    async fn stop_desktop(&self, display: &str) {
        let Some(script) = self.cfg.desktop_script.clone() else {
            return;
        };
        let env = vec![("DISPLAY".to_string(), display.to_string())];
        if let Err(e) = self
            .runner
            .run(&desktop_argv(&script, "stop"), &env, DESKTOP_TIMEOUT)
            .await
        {
            tracing::warn!(error = %e, "stopping the desktop failed");
        }
    }

    async fn ensure_appkit_theme(&self) {
        let Some(src) = self.cfg.appkit_theme.clone() else {
            return;
        };
        let Ok(prefix) = self.prefix() else {
            return;
        };
        if !prefix.is_dir() {
            return;
        }
        let p2 = prefix.clone();
        let r = tokio::task::spawn_blocking(move || crate::theme::install(&src, &p2)).await;
        match r {
            Ok(Ok(true)) => self.note(&format!(
                "installed the AppKit theme/fixes bundle at {}",
                crate::theme::installed_path(&prefix).display()
            )),
            Ok(Ok(false)) => {}
            Ok(Err(e)) => {
                let msg = format!("warning: AppKit theme not installed: {e}");
                tracing::warn!("{msg}");
                self.logs.push_line(PROCESS_MACBOX, "warn", &msg);
            }
            Err(e) => tracing::warn!(error = %e, "theme install task failed"),
        }
    }

    /// Signals `terminate` sends, in order. SIGKILL alone by default: under Darling an app that
    /// dies from a catchable signal is left as a zombie under Darling's launchd (see
    /// [`DarlingConfig::graceful_terminate`]).
    fn stop_signals(&self) -> &'static [&'static str] {
        if self.cfg.graceful_terminate {
            &["TERM", "KILL"]
        } else {
            &["KILL"]
        }
    }

    /// What a launch with `token` injects (assets shim, inspector + socket, appearance).
    fn injection(&self, token: &str) -> LaunchInjection {
        let usable = |what: &str, p: &Option<PathBuf>| -> Option<PathBuf> {
            let p = p.as_ref()?;
            if !p.is_absolute() || !p.is_file() {
                tracing::warn!(path = %p.display(), "{what} not found (must be an absolute path to a file); launching without it");
                return None;
            }
            Some(p.clone())
        };
        let inspector = usable("inspector dylib", &self.cfg.inspector_dylib)
            .map(|d| (d, inspector::socket_path(token)));
        let libcxxfs_dir = self.cfg.libcxxfs_dir.clone().filter(|d| {
            let ok = d.is_absolute() && d.join("libc++.1.dylib").is_file();
            if !ok {
                tracing::warn!(dir = %d.display(), "libcxxfs dir has no libc++.1.dylib; launching without it");
            }
            ok
        });
        LaunchInjection {
            assets_shim: usable("assets shim", &self.cfg.assets_shim),
            fonts_shim: usable("fonts shim", &self.cfg.fonts_shim),
            compat2: usable("compat2 dylib", &self.cfg.compat2),
            libcxxfs_dir,
            fontconfig_file: None,
            inspector,
            appearance: self.cfg.appearance.map(|a| a.as_str().to_string()),
        }
    }

    /// `FONTCONFIG_FILE` for a bundle that declares its own fonts (`ATSApplicationFontsPath`,
    /// `UIAppFonts`), from `register-app-fonts.sh <Linux bundle path>`. `None` when the bundle
    /// declares none, the script is not configured, or it fails (logged).
    async fn app_fontconfig(&self, app_path: &Path) -> Option<PathBuf> {
        let script = self.cfg.register_app_fonts.as_ref()?;
        let plist = [
            app_path.join("Contents/Info.plist"),
            app_path.join("Info.plist"),
        ]
        .into_iter()
        .find_map(|p| std::fs::read(p).ok())?;
        let declares = |k: &[u8]| plist.windows(k.len()).any(|w| w == k);
        if !declares(b"ATSApplicationFontsPath") && !declares(b"UIAppFonts") {
            return None;
        }
        let argv = fonts_register_argv(
            script,
            app_path,
            self.cfg
                .state_dir
                .as_deref()
                .map(|d| d.join("fonts"))
                .as_deref(),
        );
        let warn = |msg: String| {
            tracing::warn!("{msg}");
            self.logs.push_line(PROCESS_MACBOX, "warn", &msg);
        };
        match self.runner.run(&argv, &[], self.cfg.command_timeout).await {
            Ok(out) if out.success() => {
                let fc = parse_fontconfig_export(&String::from_utf8_lossy(&out.stdout));
                if fc.is_none() {
                    warn("warning: register-app-fonts.sh printed no FONTCONFIG_FILE".into());
                }
                fc
            }
            Ok(out) => {
                warn(format!(
                    "warning: register-app-fonts.sh failed (exit {:?}): {}; launching without the app's fonts",
                    out.code,
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
                None
            }
            Err(e) => {
                warn(format!(
                    "warning: register-app-fonts.sh: {e}; launching without the app's fonts"
                ));
                None
            }
        }
    }

    /// The launch environment for `token` and the socket to remember (stale file removed).
    async fn app_env_for(
        &self,
        display: String,
        token: &str,
        exe_name: &str,
        app_path: &Path,
    ) -> (Vec<(String, String)>, Option<PathBuf>) {
        let mut inj = self.injection(token);
        inj.fontconfig_file = self.app_fontconfig(app_path).await;
        let socket = inj.inspector.as_ref().map(|(_, s)| s.clone());
        if let Some(s) = &socket {
            let _ = std::fs::remove_file(s);
        }
        let mut base = self.darling_env();
        base.push(("DISPLAY".into(), display));
        (
            inspector::launch_env(base, &self.cfg.app_env, &inj, exe_name),
            socket,
        )
    }

    /// Convert the asset catalogs of a staged (private) bundle copy with `car-extract`. Never
    /// fails the install: problems are logged.
    async fn convert_catalogs(&self, staged: &Path) {
        let cats = assets::find_catalogs(staged);
        if cats.is_empty() {
            return;
        }
        let Some(ce) = self.cfg.car_extract.clone() else {
            let msg = format!(
                "warning: {} has {} asset catalog(s) but car-extract is not configured (set MACBOX_CAR_EXTRACT); catalog images will not load",
                staged.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                cats.len()
            );
            tracing::warn!("{msg}");
            self.logs.push_line(PROCESS_MACBOX, "warn", &msg);
            return;
        };
        let idiom = assets::idiom_for(staged);
        for car in cats {
            let argv = assets::extract_argv(&ce, &car, idiom);
            let rel = car
                .strip_prefix(staged)
                .unwrap_or(&car)
                .display()
                .to_string();
            match self.runner.run(&argv, &[], self.cfg.boot_timeout).await {
                Ok(out) if out.success() => self.note(&format!(
                    "asset catalog {rel}: {}",
                    assets::summarize(&out.stdout)
                )),
                Ok(out) => {
                    let msg = format!(
                        "warning: car-extract failed on {rel} (exit {:?}): {}",
                        out.code,
                        String::from_utf8_lossy(&out.stderr).trim()
                    );
                    tracing::warn!("{msg}");
                    self.logs.push_line(PROCESS_MACBOX, "warn", &msg);
                }
                Err(e) => {
                    let msg = format!("warning: car-extract on {rel}: {e}");
                    tracing::warn!("{msg}");
                    self.logs.push_line(PROCESS_MACBOX, "warn", &msg);
                }
            }
        }
    }

    /// Signal the app that is `pid` inside Darling. When its host process can be identified
    /// (`NSpid` ends in `pid`, command line contains the executable name) it is signalled
    /// directly, which is what `darling shell /bin/kill` ends up doing but without starting a
    /// Darling shell (~0.5 s); otherwise, or if that fails, `darling shell /bin/kill`.
    async fn signal_inner(&self, pid: u32, exe_name: &str, sig: &str) {
        let signum = match sig {
            "KILL" => libc::SIGKILL,
            _ => libc::SIGTERM,
        };
        if let Some(host) = self.runner.host_pid_of_inner(pid, exe_name) {
            if self.runner.kill_pid(host, signum) {
                tracing::debug!(pid, host, sig, "signalled the app on the host");
                return;
            }
        }
        let argv = kill_argv(&self.cfg.darling_bin, sig, pid);
        if let Err(e) = self
            .runner
            .run(&argv, &self.darling_env(), self.cfg.command_timeout)
            .await
        {
            tracing::warn!(error = %e, "darling kill failed");
        }
    }

    /// Copy the artifact into a private staging directory inside `cfg_app_root`. Returns the
    /// staging dir (removed on drop), the staged bundle, its final name and its info.
    fn stage_blocking(
        cfg_app_root: PathBuf,
        path: PathBuf,
        bundle_hint: Option<String>,
        unzip_dir: Option<PathBuf>,
    ) -> Result<(tempfile::TempDir, PathBuf, String, AppInfo)> {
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
        Ok((staging_parent, staged, name, info))
    }

    /// Move a staged bundle into place, replacing other copies of the same bundle id.
    fn finalize_blocking(
        cfg_app_root: PathBuf,
        staged: PathBuf,
        name: String,
        info: AppInfo,
    ) -> Result<(PathBuf, AppInfo)> {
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

/// Bound on `start-desktop.sh` (0.5-0.9 s measured; its own readiness wait is 15 s).
const DESKTOP_TIMEOUT: Duration = Duration::from_secs(45);

/// `bash <start-desktop.sh> <cmd>`.
pub fn desktop_argv(script: &Path, cmd: &str) -> Vec<String> {
    vec![
        "bash".into(),
        script.to_string_lossy().into_owned(),
        cmd.into(),
    ]
}

#[async_trait]
impl DeviceBackend for DarlingBackend {
    fn name(&self) -> &str {
        BACKEND
    }

    /// Element actions need the inspector dylib (`DarlingConfig::inspector_dylib`).
    fn element_actions(&self) -> Option<&dyn ElementActions> {
        if self.inspector_enabled() {
            Some(self)
        } else {
            None
        }
    }

    async fn boot(&self) -> Result<()> {
        if let Some(dir) = self.cfg.state_dir.clone() {
            return self.s_boot(&dir).await;
        }
        let mut st = self.state.lock().await;
        let fresh = st.display.is_none();
        self.ensure_display(&mut st).await?;
        if fresh || st.display.is_none() {
            st.desktop = false;
        }
        if !st.desktop {
            if let Some(d) = st.display.as_ref().map(|d| d.name.clone()) {
                st.desktop = self.ensure_desktop(&d).await;
            }
        }
        if !st.warmed {
            self.warm().await?;
            st.warmed = true;
        }
        self.ensure_appkit_theme().await;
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
        let (staging, staged, name, info) =
            tokio::task::spawn_blocking(move || Self::stage_blocking(root2, path, hint, unzip_dir))
                .await
                .map_err(|e| Error::Config(format!("install task failed: {e}")))??;
        drop(unzip_tmp);
        // The staged copy is ours: convert its asset catalogs before it moves in.
        self.convert_catalogs(&staged).await;
        let root3 = root.clone();
        let (dest, info) =
            tokio::task::spawn_blocking(move || Self::finalize_blocking(root3, staged, name, info))
                .await
                .map_err(|e| Error::Config(format!("install task failed: {e}")))??;
        drop(staging);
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
        let token = launch_token();
        self.ensure_appkit_theme().await;
        let (env, inspector_socket) = self
            .app_env_for(display, &token, &info.executable_name, &app_path)
            .await;
        let argv = launch_argv(&self.cfg.darling_bin, &token, &exe_in_darling, &[]);
        self.note(&format!("launching {bundle_id}: {exe_in_darling}"));
        let launched = Instant::now();
        let mut proc = self.runner.spawn(SpawnSpec {
            argv,
            env,
            logs: Some((self.logs.clone(), info.executable_name.clone())),
        })?;
        // Wait for the pid marker (normally < 1 s) or an early exit.
        let deadline = Instant::now() + self.cfg.command_timeout.min(Duration::from_secs(30));
        let mut inner_pid = None;
        let mut bo = Backoff::new(Duration::from_millis(25));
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
            bo.wait().await;
        }
        st.running.insert(
            bundle_id.to_string(),
            RunningApp {
                info,
                proc,
                token,
                inner_pid,
                inspector_socket,
                launched,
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
        if self.x_enabled() {
            let display = self.display_name().await?;
            match self.x_capture(display, None).await {
                Ok(frame) => return encode_png(frame).await,
                Err(e) if self.x_mode == XMode::InProcess => return Err(e.into_error()),
                Err(e) => {
                    tracing::debug!(error = %e.into_error(), "in-process screenshot failed; using import")
                }
            }
        }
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
        let (x, y) = argv::pixel(at)?;
        if self
            .x_input(self.cfg.command_timeout, false, move |_| {
                keymap::tap_plan(x, y)
            })
            .await?
        {
            return Ok(());
        }
        let env = self.x_env().await?;
        self.run_checked(argv, env, self.cfg.command_timeout)
            .await?;
        Ok(())
    }

    async fn swipe(&self, swipe: Swipe) -> Result<()> {
        let argv = argv::swipe(&self.cfg.xdotool_bin, swipe.from, swipe.to, swipe.duration)?;
        let (from, to) = (argv::pixel(swipe.from)?, argv::pixel(swipe.to)?);
        let duration = swipe.duration;
        if self
            .x_input(
                self.cfg.command_timeout + Duration::from_secs(10),
                false,
                move |_| keymap::swipe_plan(from, to, duration),
            )
            .await?
        {
            return Ok(());
        }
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
        let per_char = Duration::from_millis(
            u64::from(self.cfg.type_delay_ms.max(self.cfg.x_type_delay_ms)) + 5,
        );
        let timeout = self.cfg.command_timeout + per_char * text.chars().count() as u32;
        let delay = Duration::from_millis(u64::from(self.cfg.x_type_delay_ms));
        let owned = text.to_string();
        if self
            .x_input(timeout, true, move |m| keymap::type_plan(m?, &owned, delay))
            .await?
        {
            return Ok(());
        }
        let env = self.x_env().await?;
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
        let chord = key.clone();
        if self
            .x_input(self.cfg.command_timeout, true, move |m| {
                keymap::chord_plan(m?, &chord)
            })
            .await?
        {
            return Ok(());
        }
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
        let apps = self.inspector_apps().await?;
        let mut trees = Vec::new();
        let mut first_err = None;
        for a in &apps {
            match self.inspector_tree_of(a).await {
                Ok(raw) => trees.push(inspector::to_ui_node(raw)?),
                Err(e) => {
                    tracing::warn!(bundle_id = %a.bundle_id, error = %e, "inspector tree failed");
                    first_err.get_or_insert(e);
                }
            }
        }
        match trees.len() {
            0 => Err(first_err.unwrap_or_else(|| Error::protocol("no inspector answered"))),
            1 => Ok(trees.remove(0)),
            _ => {
                let (w, h, _) = self.cfg.screen;
                Ok(UiNode {
                    role: "Screen".into(),
                    label: None,
                    identifier: None,
                    value: None,
                    frame: macbox_core::Rect {
                        x: 0.0,
                        y: 0.0,
                        width: f64::from(w),
                        height: f64::from(h),
                    },
                    enabled: true,
                    visible: true,
                    children: trees,
                })
            }
        }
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
            if st.desktop && d.xvfb.is_some() {
                self.stop_desktop(&d.name).await;
            }
            st.desktop = false;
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
// In-process X11 (screenshots, input, windows).

async fn encode_png(frame: Frame) -> Result<Screenshot> {
    let png = tokio::task::spawn_blocking(move || frame.to_png())
        .await
        .map_err(|e| Error::Config(format!("png task failed: {e}")))??;
    Ok(Screenshot::from_bytes(png))
}

impl DarlingBackend {
    /// Is the in-process X path on (a connector is set and the mode is not `Subprocess`)?
    pub fn x_enabled(&self) -> bool {
        self.x.is_some() && self.x_mode != XMode::Subprocess
    }

    /// The effective [`XMode`] (config, overridden by `MACBOX_DARLING_X` in [`Self::new`]).
    pub fn x_mode(&self) -> XMode {
        self.x_mode
    }

    async fn display_name(&self) -> Result<String> {
        let env = self.x_env().await?;
        Ok(env.into_iter().next().map(|(_, v)| v).unwrap_or_default())
    }

    /// Run `op` on the cached connection to `display` in a blocking task. A cached connection is
    /// checked with one round trip first and replaced if dead; any error drops it.
    async fn x_call<T, F>(
        &self,
        display: String,
        timeout: Duration,
        op: F,
    ) -> std::result::Result<T, XFail>
    where
        T: Send + 'static,
        F: FnOnce(&mut dyn XServer) -> std::result::Result<T, XFail> + Send + 'static,
    {
        let Some(conn) = self.x.clone() else {
            return Err(XFail::Unavailable(Error::Config(
                "in-process X is not configured".into(),
            )));
        };
        let cache = self.xcache.clone();
        let task = tokio::task::spawn_blocking(move || {
            let mut g = cache.lock().unwrap_or_else(|p| p.into_inner());
            match g.as_mut() {
                Some(c) if c.display == display => {
                    if c.server.sync().is_err() {
                        *g = None;
                    }
                }
                _ => *g = None,
            }
            if g.is_none() {
                let server = conn.connect(&display).map_err(XFail::Unavailable)?;
                *g = Some(XCached { display, server });
            }
            let Some(c) = g.as_mut() else {
                return Err(XFail::Unavailable(Error::protocol("X connection lost")));
            };
            let r = op(c.server.as_mut());
            if r.is_err() {
                *g = None;
            }
            r
        });
        match tokio::time::timeout(timeout, task).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => Err(XFail::Failed(Error::Config(format!("X task failed: {e}")))),
            Err(_) => Err(XFail::Failed(Error::Timeout(
                timeout,
                "in-process X11 call".into(),
            ))),
        }
    }

    async fn x_capture(
        &self,
        display: String,
        rect: Option<Rect>,
    ) -> std::result::Result<Frame, XFail> {
        self.x_call(display, self.cfg.command_timeout, move |x| {
            let (w, h) = x.screen_size();
            let r = rect.unwrap_or(Rect {
                x: 0,
                y: 0,
                width: w,
                height: h,
            });
            x.capture(r).map_err(XFail::Failed)
        })
        .await
    }

    /// Send the events `plan` returns (given the keymap if `needs_keymap`) in-process.
    /// `Ok(false)`: not done, run the external tool instead (in-process off or unavailable in
    /// `Auto` mode, or `plan` returned `None`). Nothing has been sent in that case.
    async fn x_input<P>(&self, timeout: Duration, needs_keymap: bool, plan: P) -> Result<bool>
    where
        P: FnOnce(Option<&KeyMap>) -> Option<Vec<InputEvent>> + Send + 'static,
    {
        if !self.x_enabled() {
            return Ok(false);
        }
        let display = self.display_name().await?;
        let deadline = Instant::now() + timeout;
        let focus = self.cfg.x_focus_on_input;
        let plan = move |m: Option<&KeyMap>| {
            plan(m).map(|mut ev| {
                if focus {
                    // After the first pointer motion (so the target is under the pointer), or
                    // first for keyboard input.
                    let at = ev
                        .iter()
                        .position(|e| matches!(e, InputEvent::Motion { .. }))
                        .map_or(0, |i| i + 1);
                    ev.insert(at, InputEvent::FocusUnderPointer);
                }
                ev
            })
        };
        // Events up to the first pause go out in the first call; the rest after async sleeps,
        // so the connection (and its lock) is not held while a swipe or a slow typing waits.
        let d2 = display.clone();
        let r = self
            .x_call(d2, timeout, move |x| {
                let map = if needs_keymap {
                    Some(x.keymap().map_err(XFail::Unavailable)?)
                } else {
                    None
                };
                let Some(mut events) = plan(map.as_ref()) else {
                    return Ok(Sent::Unmappable);
                };
                let cut = events
                    .iter()
                    .position(|e| matches!(e, InputEvent::Pause(_)))
                    .unwrap_or(events.len());
                let rest = events.split_off(cut);
                x.send(&events).map_err(XFail::Failed)?;
                Ok(Sent::Done(rest))
            })
            .await;
        let mut rest = match r {
            Ok(Sent::Done(rest)) => rest,
            Ok(Sent::Unmappable) if self.x_mode == XMode::InProcess => {
                return Err(Error::unsupported(
                    BACKEND,
                    "input not expressible with the X keyboard map in-process (x_mode = InProcess)",
                ))
            }
            Ok(Sent::Unmappable) => {
                tracing::debug!("input not on the keymap; using xdotool");
                return Ok(false);
            }
            Err(XFail::Unavailable(e)) if self.x_mode == XMode::Auto => {
                tracing::debug!(error = %e, "in-process X unavailable; using xdotool");
                return Ok(false);
            }
            Err(e) => return Err(e.into_error()),
        };
        while !rest.is_empty() {
            while let Some(InputEvent::Pause(d)) = rest.first().copied() {
                tokio::time::sleep(d).await;
                rest.remove(0);
            }
            let cut = rest
                .iter()
                .position(|e| matches!(e, InputEvent::Pause(_)))
                .unwrap_or(rest.len());
            let tail = rest.split_off(cut);
            let chunk = std::mem::replace(&mut rest, tail);
            if chunk.is_empty() {
                continue;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            self.x_call(
                display.clone(),
                left.max(Duration::from_secs(1)),
                move |x| x.send(&chunk).map_err(XFail::Failed),
            )
            .await
            .map_err(XFail::into_error)?;
        }
        Ok(true)
    }

    /// The screen (or `rect` of it) as an RGB frame, for callers that do not need PNG (e.g.
    /// streaming with [`crate::frame::changed_region`]). Falls back to `import` + decode.
    pub async fn capture_frame(&self, rect: Option<Rect>) -> Result<Frame> {
        if self.x_enabled() {
            let display = self.display_name().await?;
            match self.x_capture(display, rect).await {
                Ok(f) => return Ok(f),
                Err(e) if self.x_mode == XMode::InProcess => return Err(e.into_error()),
                Err(e) => {
                    tracing::debug!(error = %e.into_error(), "in-process capture failed; using import")
                }
            }
        }
        let png = self.screenshot().await?.data;
        let (width, height, rgba) =
            tokio::task::spawn_blocking(move || crate::frame::decode_png_rgba(&png))
                .await
                .map_err(|e| Error::Config(format!("png task failed: {e}")))??;
        let frame = Frame {
            width,
            height,
            rgb: rgba
                .chunks_exact(4)
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect(),
        };
        Ok(match rect {
            Some(r) => frame.crop(r),
            None => frame,
        })
    }

    /// Mapped top-level windows (bottom to top). In-process X only.
    pub async fn windows(&self) -> Result<Vec<WindowInfo>> {
        let display = self.display_name().await?;
        self.x_call(display, self.cfg.command_timeout, |x| {
            x.windows().map_err(XFail::Failed)
        })
        .await
        .map_err(XFail::into_error)
    }

    /// Wait until a mapped top-level window whose name contains `name` (any window if `None`)
    /// exists; polls with a short backoff (2 ms growing to 50 ms). In-process X only.
    pub async fn wait_for_window(
        &self,
        name: Option<&str>,
        timeout: Duration,
    ) -> Result<WindowInfo> {
        let deadline = Instant::now() + timeout;
        let mut bo = Backoff::new(Duration::from_millis(50));
        loop {
            if let Some(w) = self
                .windows()
                .await?
                .into_iter()
                .rev()
                .find(|w| name.is_none_or(|n| w.name.contains(n)))
            {
                return Ok(w);
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout(
                    timeout,
                    format!("window {}", name.unwrap_or("(any)")),
                ));
            }
            bo.wait().await;
        }
    }

    /// PNG of one top-level window: the screen pixels under its rectangle (identical to cropping
    /// a full screenshot). In-process X only.
    pub async fn screenshot_window(&self, window: u32) -> Result<Screenshot> {
        let w = self
            .windows()
            .await?
            .into_iter()
            .find(|w| w.id == window)
            .ok_or_else(|| Error::NotFound(format!("no mapped top-level window 0x{window:x}")))?;
        let display = self.display_name().await?;
        let frame = self
            .x_capture(display, Some(w.rect))
            .await
            .map_err(XFail::into_error)?;
        encode_png(frame).await
    }
}

// ---------------------------------------------------------------------------------------------
// Inspector (`runtime/inspector`): ui_tree and direct element actions.

/// Launch tokens are unique per process (not per backend): they name the per-launch
/// inspector socket, and a process may hold several backends.
static LAUNCH_SEQ: AtomicU64 = AtomicU64::new(0);

/// `<pid>_<n>`, unique within this host while the process lives.
fn launch_token() -> String {
    format!(
        "{}_{}",
        std::process::id(),
        LAUNCH_SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

/// Milliseconds since the Unix epoch.
fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl DarlingBackend {
    /// Running apps that were launched with the inspector, newest first. `Unsupported` (with
    /// the reason) when there are none, so callers fall back to pixels as before.
    async fn inspector_apps(&self) -> Result<Vec<InspectorApp>> {
        if self.cfg.inspector_dylib.is_none() {
            return Err(Error::unsupported(
                BACKEND,
                "ui_tree: the macbox inspector is not configured (set MACBOX_INSPECTOR_DYLIB or \
                 DarlingConfig::inspector_dylib to libmacbox_inspector.dylib, built by \
                 runtime/inspector/build.sh, then relaunch the app); Darling's AppKit has no \
                 accessibility bridge of its own, so use screenshot + tap by pixel",
            ));
        }
        let ready = self.cfg.inspector_ready_timeout;
        let now = Instant::now();
        let mut apps: Vec<(u128, InspectorApp)> = Vec::new();
        if let Some(dir) = self.cfg.state_dir.as_deref() {
            let now_ms = unix_ms();
            for (id, a) in SessionState::load(dir).apps {
                let Some(sock) = a.inspector_socket.clone() else {
                    continue;
                };
                if !self.s_app_alive(&a) {
                    continue;
                }
                let launched = a.launched_ms.unwrap_or(0);
                let age = Duration::from_millis(now_ms.saturating_sub(launched));
                apps.push((
                    u128::from(launched),
                    InspectorApp {
                        bundle_id: id,
                        socket: sock,
                        ready_by: now + ready.saturating_sub(age),
                    },
                ));
            }
        } else {
            let mut st = self.state.lock().await;
            for (id, a) in st.running.iter_mut() {
                let Some(sock) = a.inspector_socket.clone() else {
                    continue;
                };
                if a.proc.try_exit().is_some() {
                    continue;
                }
                apps.push((
                    u128::MAX - a.launched.elapsed().as_nanos(),
                    InspectorApp {
                        bundle_id: id.clone(),
                        socket: sock,
                        ready_by: a.launched + ready,
                    },
                ));
            }
        }
        if apps.is_empty() {
            return Err(Error::unsupported(
                BACKEND,
                "ui_tree: no running app was launched with the macbox inspector (launch or \
                 relaunch the app now that it is configured); use screenshot + tap by pixel",
            ));
        }
        apps.sort_by_key(|a| std::cmp::Reverse(a.0));
        Ok(apps.into_iter().map(|(_, a)| a).collect())
    }

    /// One request to `app`'s inspector. A socket that is not there yet is retried until the
    /// app's readiness deadline; every attempt is bounded by `inspector_timeout`.
    async fn inspector_request(
        &self,
        app: &InspectorApp,
        req: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let mut bo = Backoff::new(Duration::from_millis(100));
        loop {
            match inspector::call(&app.socket, req, self.cfg.inspector_timeout).await {
                Ok(v) => return Ok(v),
                Err(e) if inspector::not_ready(&e) && Instant::now() < app.ready_by => {
                    bo.wait().await;
                }
                Err(e) if inspector::not_ready(&e) => {
                    return Err(Error::protocol(format!(
                        "no macbox inspector is listening for {} ({e}); if its log shows \
                         \"dyld: warning: could not load inserted library\", the dylib path is wrong",
                        app.bundle_id
                    )))
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn next_id(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    async fn inspector_tree_of(&self, app: &InspectorApp) -> Result<serde_json::Value> {
        let req = serde_json::json!({"id": self.next_id(), "cmd": "tree"});
        let r = inspector::check(self.inspector_request(app, &req).await?)?;
        Ok(r["tree"].clone())
    }

    /// The inspector's own tree per app (newest first), as JSON. Unlike `ui_tree` it keeps the
    /// inspector's extra fields: `path` (an exact [`ElementTarget::path`]), `class`, `pid`.
    pub async fn inspector_raw_tree(&self) -> Result<Vec<(String, serde_json::Value)>> {
        let mut out = Vec::new();
        for a in self.inspector_apps().await? {
            out.push((a.bundle_id.clone(), self.inspector_tree_of(&a).await?));
        }
        Ok(out)
    }

    /// `cmd` on the first app (newest first) that has `target`.
    async fn element_action(
        &self,
        target: &ElementTarget,
        cmd: &str,
        text: Option<&str>,
    ) -> Result<ElementHit> {
        let apps = self.inspector_apps().await?;
        let mut missing = Vec::new();
        for a in &apps {
            let mut req = target.request(self.next_id(), cmd);
            if let Some(t) = text {
                req["text"] = serde_json::json!(t);
            }
            match self
                .inspector_request(a, &req)
                .await
                .and_then(inspector::check)
            {
                Ok(resp) => {
                    let (role, frame) = inspector::element_of(&resp);
                    return Ok(ElementHit {
                        bundle_id: a.bundle_id.clone(),
                        role,
                        frame,
                        via: ActionPath::Inspector,
                    });
                }
                Err(Error::NotFound(m)) => missing.push(format!("{}: {m}", a.bundle_id)),
                Err(e) if inspector::is_not_a_control(&e) => {
                    return self.pixel_action(a, target, text).await
                }
                Err(e) => return Err(e),
            }
        }
        Err(Error::NotFound(format!(
            "no element with {target} ({})",
            missing.join("; ")
        )))
    }

    /// Fallback for views that are not NSControls: tap the centre of the element's frame (from
    /// the inspector tree), then type `text` if given.
    async fn pixel_action(
        &self,
        app: &InspectorApp,
        target: &ElementTarget,
        text: Option<&str>,
    ) -> Result<ElementHit> {
        let tree = self.inspector_tree_of(app).await?;
        let node = target
            .find_in(&tree)
            .ok_or_else(|| Error::NotFound(format!("no element with {target}")))?;
        let frame: macbox_core::Rect = serde_json::from_value(node["frame"].clone())
            .map_err(|e| Error::protocol(format!("inspector node without frame: {e}")))?;
        if frame.width <= 0.0 || frame.height <= 0.0 {
            return Err(Error::NotFound(format!(
                "element with {target} has an empty frame; it cannot be tapped"
            )));
        }
        self.tap(frame.center()).await?;
        if let Some(t) = text {
            self.type_text(t).await?;
        }
        Ok(ElementHit {
            bundle_id: app.bundle_id.clone(),
            role: node["role"].as_str().unwrap_or("?").to_string(),
            frame,
            via: ActionPath::Pixel,
        })
    }
}

#[async_trait]
impl ElementActions for DarlingBackend {
    fn inspector_enabled(&self) -> bool {
        self.cfg.inspector_dylib.is_some()
    }

    async fn press_element(&self, target: &ElementTarget) -> Result<ElementHit> {
        self.element_action(target, "press", None).await
    }

    async fn set_text(&self, target: &ElementTarget, text: &str) -> Result<ElementHit> {
        self.element_action(target, "set_value", Some(text)).await
    }

    async fn inspector_raw_tree(&self) -> Result<Vec<(String, serde_json::Value)>> {
        DarlingBackend::inspector_raw_tree(self).await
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
            let mut bo = Backoff::new(Duration::from_millis(20));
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
                bo.wait().await;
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
            s.desktop = false;
            s.save(dir)?;
        }
        if !s.desktop {
            if let Some(d) = s.display.clone() {
                if self.ensure_desktop(&d).await {
                    s.desktop = true;
                    s.save(dir)?;
                }
            }
        }
        // Skip the warm-up (a `darling shell` round trip) when this session already warmed and
        // darlingserver for the prefix is still running; otherwise it starts or restarts it.
        let server_up = s.warmed
            && self
                .cfg
                .resolved_prefix()
                .is_some_and(|p| self.runner.darlingserver_alive(&p));
        if server_up {
            tracing::debug!("darlingserver running and session warm; skipping warm-up");
            self.ensure_appkit_theme().await;
            return Ok(());
        }
        self.warm().await?;
        s.warmed = true;
        s.save(dir)?;
        self.ensure_appkit_theme().await;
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
        let token = launch_token();
        self.ensure_appkit_theme().await;
        let (env, inspector_socket) = self
            .app_env_for(display, &token, &info.executable_name, &app_path)
            .await;
        let launched_ms = unix_ms();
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
        let mut bo = Backoff::new(Duration::from_millis(25));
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
            bo.wait().await;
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
                inspector_socket,
                launched_ms: Some(launched_ms),
            },
        );
        s.save(dir)
    }

    async fn s_stop_app(&self, app: &SessionApp) {
        if self.s_app_alive(app) {
            if let Some(pid) = app.inner_pid {
                for sig in self.stop_signals() {
                    self.signal_inner(pid, &app.executable_name, sig).await;
                    let deadline = Instant::now() + Duration::from_secs(3);
                    let mut bo = Backoff::new(Duration::from_millis(50));
                    while Instant::now() < deadline && self.s_app_alive(app) {
                        bo.wait().await;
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
        if let Some(sock) = &app.inspector_socket {
            let _ = std::fs::remove_file(sock);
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
            // Only on our own display: an external one (the template's :99) keeps its desktop.
            if s.desktop {
                if let Some(d) = s.display.as_deref() {
                    self.stop_desktop(d).await;
                }
            }
            self.runner.signal(pid, libc::SIGTERM);
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut bo = Backoff::new(Duration::from_millis(20));
            while Instant::now() < deadline && self.runner.is_alive(pid, "Xvfb") {
                bo.wait().await;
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

        // terminate: `darling shell /bin/kill -KILL 30 (SIGKILL only by default)`; the fake client "exits" once it sees it.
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
            .contains(&sv(&["darling", "shell", "/bin/kill", "-KILL", "30"])));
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
                inspector_socket: None,
                launched_ms: None,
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
        assert!(argvs.contains(&sv(&["darling", "shell", "/bin/kill", "-KILL", "30"])));
    }

    fn booted_with_x(
        f: &Fixture,
        mode: XMode,
    ) -> (DarlingBackend, Arc<FakeRunner>, crate::xserver::FakeXServer) {
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()));
        let x = crate::xserver::FakeXServer::new();
        let cfg = DarlingConfig {
            x_mode: mode,
            ..f.cfg.clone()
        };
        let b = DarlingBackend::with_runner(cfg, runner.clone()).with_x(Arc::new(x.clone()));
        (b, runner, x)
    }

    fn xdotool_calls(r: &FakeRunner) -> usize {
        r.argvs()
            .iter()
            .filter(|a| a[0] == "xdotool" || a[0] == "import")
            .count()
    }

    #[tokio::test]
    async fn in_process_x_input_and_screenshot() {
        use crate::keymap::InputEvent as E;
        let f = fixture();
        let (b, runner, x) = booted_with_x(&f, XMode::Auto);
        assert!(b.x_enabled());
        // Not booted: same error as before, nothing sent.
        assert!(b.tap(Point { x: 1.0, y: 1.0 }).await.is_err());
        b.boot().await.unwrap();

        b.tap(Point { x: 640.4, y: 435.6 }).await.unwrap();
        b.type_text("aA").await.unwrap();
        b.press_button("ctrl+a").await.unwrap();
        b.swipe(Swipe {
            from: Point { x: 0.0, y: 0.0 },
            to: Point { x: 100.0, y: 50.0 },
            duration: 0.0,
        })
        .await
        .unwrap();
        let key = |keycode, press| E::Key { keycode, press };
        // x_focus_on_input (default): focus the window under the pointer first.
        let focus = E::FocusUnderPointer;
        let btn = |press| E::Button { button: 1, press };
        // Default x_type_delay_ms = 0: no pauses.
        assert_eq!(
            x.events(),
            [
                E::Motion { x: 640, y: 436 },
                focus,
                btn(true),
                btn(false),
                focus,
                key(38, true),
                key(38, false),
                key(50, true),
                key(38, true),
                key(38, false),
                key(50, false),
                focus,
                key(37, true),
                key(38, true),
                key(38, false),
                key(37, false),
                E::Motion { x: 0, y: 0 },
                focus,
                btn(true),
                E::Motion { x: 50, y: 25 },
                E::Motion { x: 100, y: 50 },
                btn(false),
            ]
        );
        assert_eq!(xdotool_calls(&runner), 0, "{:?}", runner.argvs());

        let shot = b.screenshot().await.unwrap();
        assert_eq!((shot.width, shot.height), (1280, 800));
        let (w, h, rgba) = crate::frame::decode_png_rgba(&shot.data).unwrap();
        assert_eq!((w, h), (1280, 800));
        assert_eq!(rgba, x.image().to_rgba());
        let r = Rect {
            x: 5,
            y: 6,
            width: 7,
            height: 8,
        };
        assert_eq!(b.capture_frame(Some(r)).await.unwrap(), x.image().crop(r));
        assert_eq!(xdotool_calls(&runner), 0);
        // One connection, reused (with a liveness round trip) for every call.
        assert_eq!(x.log.lock().unwrap().connects, [":4242"]);

        // A character not on the keymap: the whole string goes to xdotool, nothing in-process.
        let before = x.events().len();
        b.type_text("a€").await.unwrap();
        assert_eq!(x.events().len(), before);
        assert!(runner
            .argvs()
            .contains(&sv(&["xdotool", "type", "--delay", "12", "--", "a€"])));
        // Unknown keysym name: xdotool.
        b.press_button("XF86AudioPlay").await.unwrap();
        assert!(runner
            .argvs()
            .contains(&sv(&["xdotool", "key", "XF86AudioPlay"])));

        // Dead cached connection: reconnect transparently.
        x.log.lock().unwrap().fail_next = 1;
        b.tap(Point { x: 1.0, y: 2.0 }).await.unwrap();
        assert_eq!(x.log.lock().unwrap().connects.len(), 2);
        assert_eq!(
            x.events().last(),
            Some(&E::Button {
                button: 1,
                press: false
            })
        );

        // X server unreachable: Auto falls back to the tools.
        x.log.lock().unwrap().refuse = true;
        x.log.lock().unwrap().fail_next = 1; // kill the cached connection too
        let n = xdotool_calls(&runner);
        b.tap(Point { x: 3.0, y: 4.0 }).await.unwrap();
        assert!(b.screenshot().await.is_ok());
        assert_eq!(xdotool_calls(&runner), n + 2);
        assert!(runner
            .argvs()
            .contains(&sv(&["xdotool", "mousemove", "3", "4", "click", "1"])));
    }

    /// Pauses (a timed swipe) are slept between X calls, not while holding the connection: a
    /// screenshot during a swipe does not wait for the swipe to finish.
    #[tokio::test]
    async fn timed_swipe_releases_connection_between_moves() {
        use crate::keymap::InputEvent as E;
        let f = fixture();
        let (b, _runner, x) = booted_with_x(&f, XMode::InProcess);
        let b = Arc::new(b);
        b.boot().await.unwrap();
        let b2 = b.clone();
        let t = Instant::now();
        let swipe = tokio::spawn(async move {
            b2.swipe(Swipe {
                from: Point { x: 0.0, y: 0.0 },
                to: Point { x: 60.0, y: 0.0 },
                duration: 1.0,
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        b.screenshot().await.unwrap();
        // The screenshot did not wait for the 1 s swipe to finish.
        assert!(!swipe.is_finished(), "screenshot waited {:?}", t.elapsed());
        swipe.await.unwrap().unwrap();
        assert!(t.elapsed() >= Duration::from_millis(950));
        let ev = x.events();
        assert!(!ev.iter().any(|e| matches!(e, E::Pause(_))));
        assert_eq!(
            ev.iter().filter(|e| matches!(e, E::Motion { .. })).count(),
            61
        );
        assert_eq!(
            ev.last(),
            Some(&E::Button {
                button: 1,
                press: false
            })
        );
    }

    #[tokio::test]
    async fn in_process_only_mode_reports_instead_of_falling_back() {
        let f = fixture();
        let (b, runner, x) = booted_with_x(&f, XMode::InProcess);
        b.boot().await.unwrap();
        x.log.lock().unwrap().refuse = true;
        assert!(b.tap(Point { x: 1.0, y: 1.0 }).await.is_err());
        assert!(b.screenshot().await.is_err());
        x.log.lock().unwrap().refuse = false;
        assert!(matches!(
            b.type_text("€").await,
            Err(Error::Unsupported { .. })
        ));
        assert_eq!(xdotool_calls(&runner), 0);
        // Subprocess mode never touches the X connector.
        let (b, runner, x) = booted_with_x(&f, XMode::Subprocess);
        b.boot().await.unwrap();
        b.tap(Point { x: 1.0, y: 1.0 }).await.unwrap();
        assert!(x.log.lock().unwrap().connects.is_empty());
        assert_eq!(xdotool_calls(&runner), 1);
    }

    #[tokio::test]
    async fn windows_wait_and_window_screenshot() {
        let f = fixture();
        let (b, _runner, x) = booted_with_x(&f, XMode::Auto);
        b.boot().await.unwrap();
        let e = b
            .wait_for_window(Some("Notes"), Duration::from_millis(30))
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Timeout(..)), "{e}");
        let win = WindowInfo {
            id: 0x20_0004,
            name: "macbox Notes".into(),
            rect: Rect {
                x: 80,
                y: 100,
                width: 560,
                height: 420,
            },
        };
        let x2 = x.clone();
        let w2 = win.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            x2.windows.lock().unwrap().push(w2);
        });
        let got = b
            .wait_for_window(Some("Notes"), Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(got, win);
        let shot = b.screenshot_window(win.id).await.unwrap();
        let (w, h, rgba) = crate::frame::decode_png_rgba(&shot.data).unwrap();
        assert_eq!((w, h), (560, 420));
        assert_eq!(rgba, x.image().crop(win.rect).to_rgba());
        assert!(matches!(
            b.screenshot_window(1).await,
            Err(Error::NotFound(_))
        ));
    }

    /// When the app's host process is known, terminate signals it directly: no
    /// `darling shell /bin/kill`.
    #[tokio::test]
    async fn terminate_signals_host_process_directly() {
        let f = fixture();
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()));
        runner.inner_hosts.lock().unwrap().insert(30, 4242);
        let b = DarlingBackend::with_runner(f.cfg.clone(), runner.clone());
        b.boot().await.unwrap();
        b.install(&artifact(
            make_app(&f.work, "Hello.app", "dev.macbox.hello"),
            None,
        ))
        .await
        .unwrap();
        b.launch("dev.macbox.hello").await.unwrap();
        // The fake client "exits" once the host signal arrives.
        let r2 = runner.clone();
        let flip = tokio::spawn(async move {
            loop {
                if r2.signals.lock().unwrap().contains(&(4242, libc::SIGKILL)) {
                    for a in r2.alive.lock().unwrap().iter().skip(1) {
                        *a.lock().unwrap() = false;
                    }
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        b.terminate("dev.macbox.hello").await.unwrap();
        flip.await.unwrap();
        assert!(!runner
            .argvs()
            .iter()
            .any(|a| a.get(2).is_some_and(|x| x == "/bin/kill")));
        // SIGKILL only: a catchable signal leaves a zombie `mldr` under Darling's launchd.
        assert_eq!(*runner.signals.lock().unwrap(), [(4242, libc::SIGKILL)]);
    }

    /// `graceful_terminate` restores SIGTERM first, then SIGKILL if the app is still there.
    #[tokio::test]
    async fn graceful_terminate_sends_term_first() {
        let f = fixture();
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()));
        runner.inner_hosts.lock().unwrap().insert(30, 4243);
        let cfg = DarlingConfig {
            graceful_terminate: true,
            ..f.cfg.clone()
        };
        let b = DarlingBackend::with_runner(cfg, runner.clone());
        b.boot().await.unwrap();
        b.install(&artifact(
            make_app(&f.work, "Hello.app", "dev.macbox.hello"),
            None,
        ))
        .await
        .unwrap();
        b.launch("dev.macbox.hello").await.unwrap();
        let r2 = runner.clone();
        let flip = tokio::spawn(async move {
            loop {
                if r2.signals.lock().unwrap().contains(&(4243, libc::SIGTERM)) {
                    for a in r2.alive.lock().unwrap().iter().skip(1) {
                        *a.lock().unwrap() = false;
                    }
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        b.terminate("dev.macbox.hello").await.unwrap();
        flip.await.unwrap();
        assert_eq!(runner.signals.lock().unwrap()[0], (4243, libc::SIGTERM));
    }

    // ---- inspector (fake socket server) ----------------------------------------------------

    type Handler = Arc<dyn Fn(&serde_json::Value) -> Option<serde_json::Value> + Send + Sync>;

    /// A fake `libmacbox_inspector.dylib` listener on `path` (a real unix socket), started after
    /// `delay`. `handler` answers each request line; `None` means "never answer".
    fn fake_inspector(
        path: PathBuf,
        delay: Duration,
        handler: Handler,
    ) -> Arc<std::sync::Mutex<Vec<serde_json::Value>>> {
        use std::io::{BufRead, Write};
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let _ = std::fs::remove_file(&path);
            let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
            for conn in l.incoming() {
                let Ok(mut c) = conn else { break };
                let seen = seen2.clone();
                let handler = handler.clone();
                std::thread::spawn(move || {
                    let mut r = std::io::BufReader::new(c.try_clone().unwrap());
                    let mut line = String::new();
                    while r.read_line(&mut line).unwrap_or(0) > 0 {
                        let req: serde_json::Value = serde_json::from_str(&line).unwrap();
                        seen.lock().unwrap().push(req.clone());
                        match handler(&req) {
                            Some(mut resp) => {
                                resp["id"] = req["id"].clone();
                                let mut out = serde_json::to_vec(&resp).unwrap();
                                out.push(b'\n');
                                c.write_all(&out).unwrap();
                            }
                            None => std::thread::sleep(Duration::from_secs(30)),
                        }
                        line.clear();
                    }
                });
            }
        });
        seen
    }

    /// NotesApp-like tree: a text field, an "Add note" button and a non-control banner.
    fn notes_tree(notes: usize) -> serde_json::Value {
        serde_json::json!({"role":"Application","label":"NotesApp","frame":{"x":0,"y":0,"width":1280,"height":800},
          "enabled":true,"visible":true,"pid":51,"children":[{"role":"Window","label":"macbox Notes","path":"0",
          "frame":{"x":80,"y":278,"width":560,"height":442},"enabled":true,"visible":true,"children":[
            {"role":"TextField","path":"0/0/0","frame":{"x":100,"y":382,"width":340,"height":28},"enabled":true,"visible":true,"value":""},
            {"role":"Button","label":"Add note","path":"0/0/1","frame":{"x":452,"y":380,"width":80,"height":32},"enabled":true,"visible":true},
            {"role":"Banner","label":"Banner","path":"0/0/2","frame":{"x":100,"y":300,"width":200,"height":40},"enabled":true,"visible":true},
            {"role":"StaticText","label":format!("Notes: {notes}"),"path":"0/0/3","frame":{"x":100,"y":340,"width":200,"height":20},"enabled":true,"visible":true}]}]})
    }

    /// Answers like the real dylib for [`notes_tree`]; counts presses of "Add note".
    fn notes_handler() -> Handler {
        let adds = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        Arc::new(move |req| {
            let el = |role: &str, x: i32, y: i32, w: i32, h: i32| serde_json::json!({"ok":true,"ms":3.0,"element":{"role":role,"frame":{"x":x,"y":y,"width":w,"height":h}}});
            Some(
                match (
                    req["cmd"].as_str(),
                    req["label"].as_str(),
                    req["path"].as_str(),
                ) {
                    (Some("tree"), _, _) => {
                        serde_json::json!({"ok":true,"count":7,"tree":notes_tree(adds.load(Ordering::SeqCst))})
                    }
                    (Some("press"), Some("Add note"), _) => {
                        adds.fetch_add(1, Ordering::SeqCst);
                        el("Button", 452, 380, 80, 32)
                    }
                    (Some("press"), Some("Banner"), _) => {
                        serde_json::json!({"ok":false,"ms":2.6,"error":"Banner is not an NSControl; cannot press"})
                    }
                    (Some("set_value"), _, Some("0/0/0")) => el("TextField", 100, 382, 340, 28),
                    (Some(_), Some(l), _) => {
                        serde_json::json!({"ok":false,"error":format!("no element with label == \"{l}\"")})
                    }
                    _ => serde_json::json!({"ok":false,"error":"bad request"}),
                },
            )
        })
    }

    /// The Linux socket path a launch passed to the app (from the recorded spawn env).
    fn launched_socket(runner: &FakeRunner) -> PathBuf {
        let calls = runner.calls.lock().unwrap();
        let env = &calls
            .iter()
            .rev()
            .find(|c| c.env.iter().any(|(k, _)| k == inspector::ENV_SOCKET))
            .expect("a launch with the inspector")
            .env;
        let v = &env
            .iter()
            .find(|(k, _)| k == inspector::ENV_SOCKET)
            .unwrap()
            .1;
        PathBuf::from(v.strip_prefix(inspector::SYSTEM_ROOT).unwrap())
    }

    fn inspector_cfg(f: &Fixture) -> DarlingConfig {
        let dylib = f.work.join("libmacbox_inspector.dylib");
        std::fs::write(&dylib, b"dylib").unwrap();
        DarlingConfig {
            inspector_dylib: Some(dylib),
            inspector_timeout: Duration::from_millis(500),
            inspector_ready_timeout: Duration::from_secs(3),
            ..f.cfg.clone()
        }
    }

    async fn launched_with(cfg: DarlingConfig, f: &Fixture) -> (DarlingBackend, Arc<FakeRunner>) {
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()));
        let b = DarlingBackend::with_runner(cfg, runner.clone());
        b.boot().await.unwrap();
        b.install(&artifact(
            make_app(&f.work, "Hello.app", "dev.macbox.hello"),
            None,
        ))
        .await
        .unwrap();
        b.launch("dev.macbox.hello").await.unwrap();
        (b, runner)
    }

    #[tokio::test]
    async fn inspector_injection_tree_and_actions() {
        let f = fixture();
        let cfg = DarlingConfig {
            app_env: vec![(
                "DYLD_INSERT_LIBRARIES".into(),
                "/Volumes/SystemRoot/opt/mine.dylib".into(),
            )],
            ..inspector_cfg(&f)
        };
        let dylib = cfg.inspector_dylib.clone().unwrap();
        let (b, runner) = launched_with(cfg, &f).await;
        assert!(b.inspector_enabled());
        let sock = launched_socket(&runner);
        assert!(sock.to_string_lossy().starts_with("/tmp/macbox-insp-"));
        {
            let calls = runner.calls.lock().unwrap();
            let env = &calls
                .iter()
                .rev()
                .find(|c| c.spawned && c.env.iter().any(|(k, _)| k == "DISPLAY"))
                .unwrap()
                .env;
            let dyld: Vec<_> = env
                .iter()
                .filter(|(k, _)| k == "DYLD_INSERT_LIBRARIES")
                .collect();
            assert_eq!(dyld.len(), 1, "{env:?}");
            assert_eq!(
                dyld[0].1,
                format!(
                    "/Volumes/SystemRoot{}:/Volumes/SystemRoot/opt/mine.dylib",
                    dylib.display()
                )
            );
            assert!(env.contains(&(inspector::ENV_TARGET.into(), "Hello".into())));
        }
        let seen = fake_inspector(sock.clone(), Duration::ZERO, notes_handler());

        let tree = b.ui_tree().await.unwrap();
        let add = tree.find("Add note").unwrap();
        assert_eq!(add.role, "Button");
        assert_eq!(add.frame.center(), Point { x: 492.0, y: 396.0 });
        assert!(tree.find("Notes: 0").is_some());

        // set_text by path, press by label: three notes, no pointer input.
        for i in 0..3 {
            let hit = b
                .set_text(&ElementTarget::path("0/0/0"), &format!("note {i}"))
                .await
                .unwrap();
            assert_eq!(
                (hit.role.as_str(), hit.via),
                ("TextField", ActionPath::Inspector)
            );
            let hit = b
                .press_element(&ElementTarget::label("Add note").with_role("Button"))
                .await
                .unwrap();
            assert_eq!(hit.bundle_id, "dev.macbox.hello");
            assert_eq!(hit.frame.center(), Point { x: 492.0, y: 396.0 });
        }
        assert!(b.ui_tree().await.unwrap().find("Notes: 3").is_some());
        let reqs = seen.lock().unwrap().clone();
        assert!(reqs.contains(&serde_json::json!({"id": reqs[1]["id"], "cmd":"set_value","path":"0/0/0","text":"note 0"})), "{reqs:?}");
        assert!(reqs
            .iter()
            .any(|r| r["cmd"] == "press" && r["role"] == "Button"));
        assert_eq!(xdotool_calls(&runner), 0, "no pixel input");

        // Unknown element: NotFound. Non-control: pixel tap at its centre (xdotool here).
        let e = b
            .press_element(&ElementTarget::label("Nope"))
            .await
            .unwrap_err();
        assert!(matches!(e, Error::NotFound(_)), "{e}");
        let hit = b
            .press_element(&ElementTarget::label("Banner"))
            .await
            .unwrap();
        assert_eq!(hit.via, ActionPath::Pixel);
        assert!(
            runner.argvs().iter().any(|a| a[0] == "xdotool"
                && a.contains(&"200".to_string())
                && a.contains(&"320".to_string())),
            "{:?}",
            runner.argvs()
        );

        // The raw tree keeps paths.
        let raw = b.inspector_raw_tree().await.unwrap();
        assert_eq!(raw[0].0, "dev.macbox.hello");
        assert_eq!(raw[0].1["children"][0]["children"][1]["path"], "0/0/1");

        b.terminate("dev.macbox.hello").await.unwrap();
        assert!(matches!(b.ui_tree().await, Err(Error::Unsupported { .. })));
    }

    /// The listener comes up after launch: `ui_tree` retries until the readiness deadline.
    #[tokio::test]
    async fn inspector_waits_for_listener_then_times_out() {
        let f = fixture();
        let (b, runner) = launched_with(inspector_cfg(&f), &f).await;
        let sock = launched_socket(&runner);
        let _seen = fake_inspector(sock.clone(), Duration::from_millis(400), notes_handler());
        let t = Instant::now();
        assert!(b.ui_tree().await.unwrap().find("Add note").is_some());
        assert!(t.elapsed() >= Duration::from_millis(300));

        // A listener that never answers: bounded by inspector_timeout.
        let f2 = fixture();
        let (b2, r2) = launched_with(inspector_cfg(&f2), &f2).await;
        let _s2 = fake_inspector(launched_socket(&r2), Duration::ZERO, Arc::new(|_| None));
        tokio::time::sleep(Duration::from_millis(100)).await;
        let t = Instant::now();
        let e = b2.ui_tree().await.unwrap_err();
        assert!(matches!(e, Error::Timeout(..)), "{e}");
        assert!(t.elapsed() < Duration::from_secs(3));

        // No listener at all, past the readiness window: a clear protocol error, fast.
        let f3 = fixture();
        let cfg = DarlingConfig {
            inspector_ready_timeout: Duration::from_millis(200),
            ..inspector_cfg(&f3)
        };
        let (b3, _r3) = launched_with(cfg, &f3).await;
        let e = b3.ui_tree().await.unwrap_err();
        assert!(
            e.to_string().contains("no macbox inspector is listening"),
            "{e}"
        );
    }

    /// Without the dylib nothing is injected and ui_tree stays Unsupported, with the reason.
    #[tokio::test]
    async fn no_inspector_keeps_pixel_behaviour() {
        let f = fixture();
        let (b, runner) = launched_with(f.cfg.clone(), &f).await;
        assert!(!b.inspector_enabled());
        let calls = runner.calls.lock().unwrap().clone();
        assert!(calls.iter().all(|c| c
            .env
            .iter()
            .all(|(k, _)| k != "DYLD_INSERT_LIBRARIES" && k != inspector::ENV_SOCKET)));
        match b.ui_tree().await {
            Err(Error::Unsupported { operation, .. }) => {
                assert!(operation.contains("MACBOX_INSPECTOR_DYLIB"), "{operation}")
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            b.press_element(&ElementTarget::label("x")).await,
            Err(Error::Unsupported { .. })
        ));
    }

    /// Detached sessions record the socket and launch time; a new backend finds them.
    #[tokio::test]
    async fn detached_session_remembers_inspector_socket() {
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
            ..inspector_cfg(&f)
        };
        let new = || DarlingBackend::with_runner(cfg.clone(), runner.clone());
        new().boot().await.unwrap();
        new()
            .install(&artifact(
                make_app(&f.work, "Hello.app", "dev.macbox.hello"),
                None,
            ))
            .await
            .unwrap();
        new().launch("dev.macbox.hello").await.unwrap();
        let app = SessionState::load(&state).apps["dev.macbox.hello"].clone();
        let sock = app.inspector_socket.clone().unwrap();
        assert!(app.launched_ms.is_some());
        assert_eq!(sock, launched_socket(&runner));
        let _seen = fake_inspector(sock, Duration::ZERO, notes_handler());
        let b = new();
        b.press_element(&ElementTarget::label("Add note"))
            .await
            .unwrap();
        assert!(b.ui_tree().await.unwrap().find("Notes: 1").is_some());
    }

    // ---- assets + theme --------------------------------------------------------------------

    fn make_catalog_app(dir: &Path) -> PathBuf {
        let app = make_app(dir, "Cat.app", "dev.macbox.cat");
        let res = app.join("Contents/Resources");
        std::fs::create_dir_all(&res).unwrap();
        std::fs::write(res.join("Assets.car"), b"BOMStore").unwrap();
        std::fs::write(res.join("Logo.png"), b"app-shipped").unwrap();
        app
    }

    #[tokio::test]
    async fn install_converts_catalogs_in_the_installed_copy() {
        let f = fixture();
        let shim = f.work.join("libmacbox_assets.dylib");
        std::fs::write(&shim, b"shim").unwrap();
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()).respond(
            "car-extract extract",
            CommandOutput::ok(&b"{\"renditions\":9,\"images\":4,\"colors\":3,\"failed\":0}\n"[..]),
        ));
        let cfg = DarlingConfig {
            car_extract: Some("/opt/macbox/bin/car-extract".into()),
            assets_shim: Some(shim.clone()),
            appearance: Some(crate::config::Appearance::Dark),
            ..f.cfg.clone()
        };
        let b = DarlingBackend::with_runner(cfg, runner.clone());
        b.boot().await.unwrap();
        let src = make_catalog_app(&f.work);
        b.install(&artifact(src.clone(), None)).await.unwrap();
        let ce: Vec<_> = runner
            .argvs()
            .into_iter()
            .filter(|a| a[0].ends_with("car-extract"))
            .collect();
        assert_eq!(ce.len(), 1);
        let a = &ce[0];
        assert_eq!(&a[1], "extract");
        assert!(a[2].ends_with("Cat.app/Contents/Resources/Assets.car"));
        assert!(
            a[2].contains(".macbox-staging-"),
            "runs on the private copy: {a:?}"
        );
        assert!(
            !a[2].starts_with(&*src.to_string_lossy()),
            "never the user's bundle"
        );
        assert_eq!(&a[4..], ["--primary-idiom", "mac"]);
        assert!(!a.iter().any(|x| x == "--overwrite"));
        let logs = b
            .logs(&LogQuery {
                process: None,
                seconds: 0.0,
                limit: 100,
            })
            .await
            .unwrap();
        assert!(
            logs.iter()
                .any(|l| l.message.contains("9 renditions, 4 images")),
            "{logs:?}"
        );
        assert!(f
            .prefix
            .join("Applications/Cat.app/Contents/Resources/Assets.car")
            .is_file());

        // Launch: shim injected, appearance passed.
        b.launch("dev.macbox.cat").await.unwrap();
        let calls = runner.calls.lock().unwrap().clone();
        let env = &calls
            .iter()
            .rev()
            .find(|c| c.spawned && c.env.iter().any(|(k, _)| k == "DISPLAY"))
            .unwrap()
            .env;
        assert!(
            env.contains(&(
                "DYLD_INSERT_LIBRARIES".into(),
                format!("/Volumes/SystemRoot{}", shim.display())
            )),
            "{env:?}"
        );
        assert!(env.contains(&("MACBOX_APPEARANCE".into(), "dark".into())));
    }

    #[tokio::test]
    async fn install_without_car_extract_warns_and_succeeds() {
        let f = fixture();
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()));
        let b = DarlingBackend::with_runner(f.cfg.clone(), runner.clone());
        b.boot().await.unwrap();
        b.install(&artifact(make_catalog_app(&f.work), None))
            .await
            .unwrap();
        let logs = b
            .logs(&LogQuery {
                process: None,
                seconds: 0.0,
                limit: 100,
            })
            .await
            .unwrap();
        assert!(logs
            .iter()
            .any(|l| l.message.contains("car-extract is not configured")));
        // A failing converter does not fail the install either.
        let runner2 = Arc::new(fake(f.cfg.x11_socket_dir.clone()).respond(
            "car-extract extract",
            CommandOutput::fail(1, "car-extract: bad magic"),
        ));
        let cfg = DarlingConfig {
            car_extract: Some("/opt/car-extract".into()),
            ..f.cfg.clone()
        };
        let b2 = DarlingBackend::with_runner(cfg, runner2);
        b2.boot().await.unwrap();
        b2.install(&artifact(make_catalog_app(&f.work.join("again")), None))
            .await
            .unwrap();
        let logs = b2
            .logs(&LogQuery {
                process: None,
                seconds: 0.0,
                limit: 100,
            })
            .await
            .unwrap();
        assert!(logs.iter().any(|l| l.message.contains("bad magic")));
    }

    #[test]
    fn fonts_register_helpers() {
        assert_eq!(
            fonts_register_argv(
                Path::new("/s/r.sh"),
                Path::new("/p/A.app"),
                Some(Path::new("/st/fonts"))
            ),
            ["bash", "/s/r.sh", "/p/A.app", "--state-dir", "/st/fonts"]
        );
        assert_eq!(
            parse_fontconfig_export("export FONTCONFIG_FILE=/st/fonts/dev.x/fonts.conf\n"),
            Some(PathBuf::from("/st/fonts/dev.x/fonts.conf"))
        );
        assert_eq!(parse_fontconfig_export("nothing"), None);
        assert_eq!(
            parse_fontconfig_export("export FONTCONFIG_FILE=relative"),
            None
        );
    }

    /// Fonts: the shim goes into DYLD_INSERT_LIBRARIES (after the assets shim, before the
    /// inspector); a bundle that declares fonts gets FONTCONFIG_FILE from register-app-fonts.sh,
    /// run on the installed (Linux) bundle path; one that declares none does not run it.
    #[tokio::test]
    async fn fonts_shim_and_app_fontconfig_at_launch() {
        let f = fixture();
        let fonts = f.work.join("libmacbox-fonts.dylib");
        std::fs::write(&fonts, b"fonts").unwrap();
        let shim = f.work.join("libmacbox_assets.dylib");
        std::fs::write(&shim, b"shim").unwrap();
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()).respond(
            "bash /opt/fonts/register-app-fonts.sh",
            CommandOutput::ok(&b"export FONTCONFIG_FILE=/tmp/fx/dev.macbox.fonty/fonts.conf\n"[..]),
        ));
        let cfg = DarlingConfig {
            fonts_shim: Some(fonts.clone()),
            assets_shim: Some(shim.clone()),
            register_app_fonts: Some("/opt/fonts/register-app-fonts.sh".into()),
            ..inspector_cfg(&f)
        };
        let dylib = cfg.inspector_dylib.clone().unwrap();
        let b = DarlingBackend::with_runner(cfg, runner.clone());
        b.boot().await.unwrap();
        // Plain app: no fonts declared, no script run, shim still injected.
        b.install(&artifact(
            make_app(&f.work, "Hello.app", "dev.macbox.hello"),
            None,
        ))
        .await
        .unwrap();
        b.launch("dev.macbox.hello").await.unwrap();
        assert!(!runner.argvs().iter().any(|a| a[0] == "bash"));
        // App with ATSApplicationFontsPath.
        let app = f.work.join("x/Fonty.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        let plist = bundle::info_plist_xml("dev.macbox.fonty", "Hello").replace(
            "</dict>",
            "<key>ATSApplicationFontsPath</key><string>Fonts</string></dict>",
        );
        std::fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        std::fs::write(app.join("Contents/MacOS/Hello"), [0xcf, 0xfa, 0xed, 0xfe]).unwrap();
        b.install(&artifact(app, None)).await.unwrap();
        b.launch("dev.macbox.fonty").await.unwrap();
        let reg: Vec<_> = runner
            .argvs()
            .into_iter()
            .filter(|a| a[0] == "bash")
            .collect();
        assert_eq!(reg.len(), 1);
        assert_eq!(
            PathBuf::from(&reg[0][2]),
            f.prefix.join("Applications/Fonty.app"),
            "Linux path of the installed copy"
        );
        let calls = runner.calls.lock().unwrap().clone();
        let env = &calls
            .iter()
            .rev()
            .find(|c| c.spawned && c.env.iter().any(|(k, _)| k == "DISPLAY"))
            .unwrap()
            .env;
        assert!(env.contains(&(
            "FONTCONFIG_FILE".into(),
            "/tmp/fx/dev.macbox.fonty/fonts.conf".into()
        )));
        let dyld = &env
            .iter()
            .find(|(k, _)| k == "DYLD_INSERT_LIBRARIES")
            .unwrap()
            .1;
        assert_eq!(
            dyld,
            &format!(
                "/Volumes/SystemRoot{}:/Volumes/SystemRoot{}:/Volumes/SystemRoot{}",
                shim.display(),
                fonts.display(),
                dylib.display()
            )
        );
    }

    /// A failing register script only logs; the launch goes on without FONTCONFIG_FILE.
    #[tokio::test]
    async fn fonts_register_failure_falls_back() {
        let f = fixture();
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()).respond(
            "bash /opt/r.sh",
            CommandOutput::fail(1, "register-app-fonts: no Info.plist"),
        ));
        let cfg = DarlingConfig {
            register_app_fonts: Some("/opt/r.sh".into()),
            fonts_shim: Some(f.work.join("missing.dylib")),
            ..f.cfg.clone()
        };
        let b = DarlingBackend::with_runner(cfg, runner.clone());
        b.boot().await.unwrap();
        let app = f.work.join("y/Fonty.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            bundle::info_plist_xml("dev.macbox.fonty", "Hello").replace(
                "</dict>",
                "<key>UIAppFonts</key><array><string>a.ttf</string></array></dict>",
            ),
        )
        .unwrap();
        std::fs::write(app.join("Contents/MacOS/Hello"), [0xcf, 0xfa, 0xed, 0xfe]).unwrap();
        b.install(&artifact(app, None)).await.unwrap();
        b.launch("dev.macbox.fonty").await.unwrap();
        let calls = runner.calls.lock().unwrap().clone();
        assert!(calls.iter().all(|c| c
            .env
            .iter()
            .all(|(k, _)| k != "FONTCONFIG_FILE" && k != "DYLD_INSERT_LIBRARIES")));
        let logs = b
            .logs(&LogQuery {
                process: None,
                seconds: 0.0,
                limit: 100,
            })
            .await
            .unwrap();
        assert!(logs.iter().any(|l| l.message.contains("no Info.plist")));
    }

    #[tokio::test]
    async fn boot_installs_appkit_theme_into_prefix() {
        let f = fixture();
        let src = f.work.join("out/MacboxTheme.backend");
        std::fs::create_dir_all(src.join("Contents/MacOS")).unwrap();
        std::fs::write(src.join("Contents/Info.plist"), b"<plist/>").unwrap();
        std::fs::write(src.join("Contents/MacOS/MacboxTheme"), b"theme").unwrap();
        let cfg = DarlingConfig {
            appkit_theme: Some(src),
            ..f.cfg.clone()
        };
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()));
        let b = DarlingBackend::with_runner(cfg, runner);
        b.boot().await.unwrap();
        let dest = crate::theme::installed_path(&f.prefix);
        assert_eq!(
            std::fs::read(dest.join("Contents/MacOS/MacboxTheme")).unwrap(),
            b"theme"
        );
    }

    /// A second `boot` of a warm detached session skips the `darling shell` warm-up while
    /// darlingserver runs, and warms again when it does not.
    #[tokio::test]
    async fn detached_boot_starts_and_stops_the_desktop() {
        let f = fixture();
        let state = f.work.join("state");
        let script = f.work.join("start-desktop.sh");
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()).with_hook(|argv| {
            (argv[0] == "bash" && argv[2] == "start")
                .then(|| CommandOutput::ok("DISPLAY=:4242\nDESKTOP_READY=1\n"))
        }));
        let cfg = DarlingConfig {
            state_dir: Some(state.clone()),
            desktop_script: Some(script.clone()),
            ..f.cfg.clone()
        };
        let new = || DarlingBackend::with_runner(cfg.clone(), runner.clone());
        let desk = |cmd: &str| {
            runner
                .calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.argv == desktop_argv(&script, cmd))
                .cloned()
                .collect::<Vec<_>>()
        };
        new().boot().await.unwrap();
        let starts = desk("start");
        assert_eq!(starts.len(), 1);
        assert!(starts[0].env.contains(&("DISPLAY".into(), ":4242".into())));
        assert!(starts[0]
            .env
            .contains(&("MACBOX_SCREEN".into(), "1280x800".into())));
        assert!(SessionState::load(&state).desktop);
        // Booting again does not restart it.
        new().boot().await.unwrap();
        assert_eq!(desk("start").len(), 1);
        new().shutdown().await.unwrap();
        assert_eq!(desk("stop").len(), 1);

        // An external display (e.g. the template's :99): started if needed, never stopped.
        let ext = DarlingConfig {
            display: Some(":99".into()),
            ..cfg.clone()
        };
        let b = || DarlingBackend::with_runner(ext.clone(), runner.clone());
        b().boot().await.unwrap();
        assert_eq!(desk("start").len(), 2);
        b().shutdown().await.unwrap();
        assert_eq!(desk("stop").len(), 1);
    }

    #[tokio::test]
    async fn detached_boot_skips_warmup_when_server_runs() {
        let f = fixture();
        let state = f.work.join("state");
        let runner = Arc::new(fake(f.cfg.x11_socket_dir.clone()));
        let cfg = DarlingConfig {
            state_dir: Some(state.clone()),
            ..f.cfg.clone()
        };
        let new = || DarlingBackend::with_runner(cfg.clone(), runner.clone());
        let warms = || {
            runner
                .argvs()
                .iter()
                .filter(|a| **a == argv::darling_warm(Path::new("darling")))
                .count()
        };
        new().boot().await.unwrap();
        assert_eq!(warms(), 1);
        *runner.server_alive.lock().unwrap() = true;
        new().boot().await.unwrap();
        assert_eq!(warms(), 1);
        assert!(new().status().await.unwrap().ready);
        *runner.server_alive.lock().unwrap() = false;
        new().boot().await.unwrap();
        assert_eq!(warms(), 2);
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
