//! [`ElectronBackend`]: run the **Linux** build of an Electron app inside the sandbox and drive
//! it over the Chrome DevTools Protocol.
//!
//! - `boot`: make sure there is an X display. Use [`DisplayMode`]; by default an existing
//!   `$DISPLAY`, else (on Linux) a private `Xvfb :<n> -screen 0 1280x800x24 -nolisten tcp` on
//!   the first free display number. Electron "requires a display driver to function"
//!   (electronjs.org testing-on-headless-ci).
//! - `install`: remember the app executable (a `linux*-unpacked` directory or the binary).
//! - `launch`: start it with `--remote-debugging-port=0 --user-data-dir=<tmp>`, plus
//!   `--no-sandbox` by default on Linux (as Playwright does, docs/research/electron.md:33) and
//!   as root anywhere: Chromium's sandbox needs a setuid-root `chrome-sandbox` or unprivileged
//!   user namespaces, which non-root containers (Docker's default seccomp profile,
//!   `no-new-privileges`) usually lack; the macbox sandbox is the isolation boundary. See
//!   [`ElectronBackendConfig::no_sandbox`]. Read `<tmp>/DevToolsActivePort` (or the
//!   `DevTools listening on` stderr line), pick the page target from `/json/list` and connect
//!   CDP to it.
//! - `swipe`: scrolls by default ([`SwipeMode::Scroll`], `mouseWheel` events), matching what a
//!   swipe does on the iOS backends; [`SwipeMode::Drag`] does a left-button drag instead.
//!
//! Coordinates: Electron has no device points. [`Point`]s are **CSS pixels** of the page
//! viewport, which is what `Input.dispatchMouseEvent` takes and `DOM.getBoxModel` returns.
//! Screenshots are device pixels; under Xvfb the device scale factor is 1, so they match.
//!
//! The `bundle_id` given to `launch`/`terminate` is ignored: one app is installed at a time.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine;
use futures_util::StreamExt;
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, LogLine, LogQuery, Platform, Point, Result,
    Screenshot, Swipe, UiNode,
};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{broadcast, Mutex};
use tokio::task::JoinHandle;

use crate::ax::{apply_box_model, build_ui_tree, rect_from_box_model};
use crate::cdp::{CdpClient, CdpOptions};
use crate::devtools::{
    list_targets, parse_devtools_active_port, parse_devtools_listening_line, pick_page_target,
    CdpTarget, DevToolsActivePort, DEVTOOLS_ACTIVE_PORT,
};
use crate::logs::{log_line_from_event, LogBuffer, PROCESS_MAIN};

const BACKEND: &str = "electron";

/// How [`ElectronBackend::boot`] gets an X display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayMode {
    /// `$DISPLAY` if set; else spawn Xvfb on Linux; else (macOS dev hosts) no display.
    Auto,
    /// Use this display (e.g. `":1"`), never spawn Xvfb.
    Existing(String),
    /// Always spawn a private Xvfb.
    Xvfb,
    /// Do not set `DISPLAY` (non-X hosts).
    None,
}

/// What [`ElectronBackend`]'s `swipe` does. A desktop Chromium page does not scroll when the
/// mouse is dragged (a left-button drag selects text or starts drag-and-drop), so a swipe
/// cannot be both a scroll and a drag.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SwipeMode {
    /// Scroll the content under the start point, like a touch swipe on a phone: swiping
    /// upward (to a smaller y) scrolls down. Sent as `Input.dispatchMouseEvent` `mouseWheel`
    /// events at `from` with `deltaX = from.x - to.x`, `deltaY = from.y - to.y` (CSS px),
    /// spread over the duration.
    #[default]
    Scroll,
    /// Press the left button at `from`, move to `to` over the duration, release: drags
    /// sliders, selects text, starts HTML drag-and-drop. Does not scroll.
    Drag,
}

/// Configuration for [`ElectronBackend`]. [`Default`] suits a Linux sandbox.
#[derive(Debug, Clone)]
pub struct ElectronBackendConfig {
    pub display: DisplayMode,
    /// Xvfb program (looked up on PATH unless absolute).
    pub xvfb_program: PathBuf,
    /// `-screen 0 <WxHxD>`.
    pub xvfb_screen: String,
    /// First display number tried.
    pub xvfb_first_display: u32,
    /// How many display numbers to try.
    pub xvfb_max_tries: u32,
    /// Where X servers create their sockets (`X<n>`).
    pub x11_socket_dir: PathBuf,
    /// Where X servers create lock files (`.X<n>-lock`).
    pub x11_lock_dir: PathBuf,
    /// Wait for one Xvfb to create its socket.
    pub xvfb_start_timeout: Duration,
    /// Pass `--no-sandbox`. `None` = on Linux, or as root (euid 0) anywhere; see
    /// [`resolve_no_sandbox`]. `Some(false)` keeps Chromium's sandbox, which needs a
    /// setuid-root `chrome-sandbox` or unprivileged user namespaces.
    pub no_sandbox: Option<bool>,
    /// What `swipe` does (default: scroll).
    pub swipe_mode: SwipeMode,
    /// Extra app arguments, e.g. `--ozone-platform=x11` if Electron 38+ picks Wayland.
    pub extra_args: Vec<String>,
    /// From spawn to a connected CDP page target.
    pub launch_timeout: Duration,
    /// Per CDP request.
    pub request_timeout: Duration,
    /// Log ring-buffer size (lines).
    pub log_capacity: usize,
    /// Most UI nodes returned by `ui_tree`.
    pub max_ui_nodes: usize,
    /// Most nodes whose frames are fetched (one `DOM.getBoxModel` each).
    pub max_frames: usize,
    /// Overall deadline for fetching frames; nodes not reached keep a zero frame.
    pub frames_timeout: Duration,
    /// SIGTERM-to-SIGKILL grace when stopping the app.
    pub kill_grace: Duration,
}

impl Default for ElectronBackendConfig {
    fn default() -> Self {
        ElectronBackendConfig {
            display: DisplayMode::Auto,
            xvfb_program: PathBuf::from("Xvfb"),
            xvfb_screen: "1280x800x24".into(),
            xvfb_first_display: 99,
            xvfb_max_tries: 50,
            x11_socket_dir: PathBuf::from("/tmp/.X11-unix"),
            x11_lock_dir: PathBuf::from("/tmp"),
            xvfb_start_timeout: Duration::from_secs(10),
            no_sandbox: None,
            swipe_mode: SwipeMode::Scroll,
            extra_args: Vec::new(),
            launch_timeout: Duration::from_secs(60),
            request_timeout: Duration::from_secs(15),
            log_capacity: 5000,
            max_ui_nodes: 3000,
            max_frames: 500,
            frames_timeout: Duration::from_secs(20),
            kill_grace: Duration::from_secs(5),
        }
    }
}

struct ActiveDisplay {
    /// `None` => no DISPLAY needed (DisplayMode::None / non-Linux Auto).
    name: Option<String>,
    /// Our Xvfb, if we spawned it (killed on drop).
    xvfb: Option<Child>,
}

struct RunningApp {
    child: Child,
    pid: Option<i32>,
    cdp: Arc<CdpClient>,
    target: CdpTarget,
    port: u16,
    tasks: Vec<JoinHandle<()>>,
    _profile: tempfile::TempDir,
}

impl Drop for RunningApp {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            if let Some(pid) = self.pid {
                kill_group(pid, libc::SIGKILL);
            }
        }
    }
}

#[derive(Default)]
struct State {
    display: Option<ActiveDisplay>,
    exe: Option<PathBuf>,
    app: Option<RunningApp>,
}

/// A [`DeviceBackend`] for Linux Electron builds, driven through CDP.
pub struct ElectronBackend {
    cfg: ElectronBackendConfig,
    state: Mutex<State>,
    logs: Arc<LogBuffer>,
    http: reqwest::Client,
}

impl std::fmt::Debug for ElectronBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ElectronBackend")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

/// Send `sig` to the process group led by `pid` (Electron's zygote, GPU and renderer
/// processes are in it), falling back to `pid` alone if the group cannot be signalled.
fn kill_group(pid: i32, sig: libc::c_int) {
    if pid <= 0 {
        return;
    }
    // SAFETY: kill(2) only takes integers; a negative pid signals a process group.
    let rc = unsafe { libc::kill(-pid, sig) };
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        tracing::debug!(pid, sig, error = %err, "killpg failed; signalling the process only");
        // SAFETY: as above.
        unsafe {
            libc::kill(pid, sig);
        }
    }
}

fn is_root() -> bool {
    // SAFETY: geteuid(2) has no preconditions and cannot fail.
    unsafe { libc::geteuid() == 0 }
}

/// Whether to pass `--no-sandbox`: the explicit setting if any; otherwise yes on Linux (the
/// Playwright default; non-root containers usually cannot run Chromium's sandbox) and as root
/// (Chromium refuses to run as root with its sandbox on); otherwise no.
pub fn resolve_no_sandbox(configured: Option<bool>, linux: bool, root: bool) -> bool {
    configured.unwrap_or(linux || root)
}

/// True when a dead app's stderr shows Chromium failing to set up its sandbox.
fn sandbox_failure(stderr: &str) -> bool {
    let s = stderr.to_ascii_lowercase();
    s.contains("sandbox")
        && (s.contains("fatal")
            || s.contains("not configured")
            || s.contains("no usable sandbox")
            || s.contains("namespace"))
}

/// Send `sig` to one process (not a group). No-op for pid <= 0.
fn signal(pid: i32, sig: libc::c_int) -> std::io::Result<()> {
    if pid <= 0 {
        return Ok(());
    }
    // SAFETY: kill(2) only takes integers; pid > 0 addresses exactly one process.
    if unsafe { libc::kill(pid, sig) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// What an X lock file (`.X<n>-lock`) says about its display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XLock {
    /// No lock file.
    Free,
    /// The lock names a process that no longer exists (e.g. an X server killed with SIGKILL,
    /// which cannot clean up): the display can be reclaimed.
    Stale(i32),
    /// Held by a live process, or unreadable / unparsable: leave it alone.
    Busy,
}

/// Inspect an X lock file. X servers write their pid as ASCII (`%10d\n`); a pid that
/// `kill(pid, 0)` reports as nonexistent (ESRCH) makes the lock stale. Anything else
/// (live pid, EPERM, pid <= 0, garbage, read errors) counts as busy.
pub fn inspect_x_lock(lock: &Path) -> XLock {
    let text = match std::fs::read_to_string(lock) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return XLock::Free,
        Err(_) => return XLock::Busy,
    };
    let Ok(pid) = text.trim().parse::<i32>() else {
        return XLock::Busy;
    };
    if pid <= 0 {
        return XLock::Busy;
    }
    match signal(pid, 0) {
        Err(e) if e.raw_os_error() == Some(libc::ESRCH) => XLock::Stale(pid),
        _ => XLock::Busy,
    }
}

/// Arguments [`ElectronBackend`] launches the app with.
pub fn launch_args(user_data_dir: &Path, no_sandbox: bool, extra: &[String]) -> Vec<String> {
    let mut v = vec![
        "--remote-debugging-port=0".to_string(),
        format!("--user-data-dir={}", user_data_dir.display()),
    ];
    if no_sandbox {
        v.push("--no-sandbox".into());
    }
    v.extend(extra.iter().cloned());
    v
}

/// Find the Electron executable for an artifact path: the path itself if it is an executable
/// file, else the largest executable ELF file directly in the directory, excluding Chromium
/// helpers (`chrome-sandbox`, `chrome_crashpad_handler`) and shared libraries.
///
/// # Errors
///
/// [`Error::NotFound`] if nothing suitable exists.
pub fn find_app_executable(path: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let is_exec =
        |p: &Path| std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if path.is_file() {
        return if is_exec(path).unwrap_or(false) {
            Ok(path.to_path_buf())
        } else {
            Err(Error::NotFound(format!(
                "{} is not executable",
                path.display()
            )))
        };
    }
    let rd =
        std::fs::read_dir(path).map_err(|e| Error::NotFound(format!("{}: {e}", path.display())))?;
    let mut best: Option<(u64, PathBuf)> = None;
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if matches!(name.as_str(), "chrome-sandbox" | "chrome_crashpad_handler")
            || name.contains(".so")
        {
            continue;
        }
        if !is_exec(&p).unwrap_or(false) || !is_elf(&p) {
            continue;
        }
        let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        if best.as_ref().is_none_or(|(l, _)| len > *l) {
            best = Some((len, p));
        }
    }
    best.map(|(_, p)| p).ok_or_else(|| {
        Error::NotFound(format!(
            "no Electron executable (ELF) found in {}",
            path.display()
        ))
    })
}

fn is_elf(p: &Path) -> bool {
    use std::io::Read;
    let mut buf = [0u8; 4];
    std::fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut buf))
        .is_ok()
        && &buf == b"\x7fELF"
}

/// Number of intermediate `mouseMoved` steps for a swipe of `duration` seconds.
pub fn swipe_steps(duration: f64) -> usize {
    let d = if duration.is_finite() {
        duration.clamp(0.0, 10.0)
    } else {
        0.0
    };
    ((d * 60.0).round() as usize).clamp(5, 120)
}

fn check_point(p: Point) -> Result<()> {
    if p.x.is_finite() && p.y.is_finite() {
        Ok(())
    } else {
        Err(Error::Config(format!(
            "invalid coordinates ({}, {})",
            p.x, p.y
        )))
    }
}

impl ElectronBackend {
    /// A backend with `cfg`. Nothing starts until [`DeviceBackend::boot`] / `launch`.
    pub fn new(cfg: ElectronBackendConfig) -> Self {
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap_or_default();
        let logs = Arc::new(LogBuffer::new(cfg.log_capacity));
        ElectronBackend {
            cfg,
            state: Mutex::new(State::default()),
            logs,
            http,
        }
    }

    /// The configuration.
    pub fn config(&self) -> &ElectronBackendConfig {
        &self.cfg
    }

    /// The DevTools HTTP port of the running app, if any.
    pub async fn devtools_port(&self) -> Option<u16> {
        self.state.lock().await.app.as_ref().map(|a| a.port)
    }

    /// The DISPLAY the app gets (`None` before boot or without X).
    pub async fn display(&self) -> Option<String> {
        self.state
            .lock()
            .await
            .display
            .as_ref()
            .and_then(|d| d.name.clone())
    }

    /// Send a raw CDP command to the running app's page (escape hatch for callers).
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if no app is running, else as [`CdpClient::call`].
    pub async fn cdp_call(&self, method: &str, params: Value) -> Result<Value> {
        self.cdp().await?.call(method, params).await
    }

    async fn cdp(&self) -> Result<Arc<CdpClient>> {
        let st = self.state.lock().await;
        st.app
            .as_ref()
            .map(|a| a.cdp.clone())
            .ok_or_else(|| Error::NotFound("no Electron app is running; call launch first".into()))
    }

    async fn boot_locked(&self, st: &mut State) -> Result<()> {
        if st.display.is_some() {
            return Ok(());
        }
        let env_display = std::env::var("DISPLAY")
            .ok()
            .filter(|d| !d.trim().is_empty());
        let disp = match &self.cfg.display {
            DisplayMode::Existing(d) => ActiveDisplay {
                name: Some(d.clone()),
                xvfb: None,
            },
            DisplayMode::None => ActiveDisplay {
                name: None,
                xvfb: None,
            },
            DisplayMode::Xvfb => self.spawn_xvfb().await?,
            DisplayMode::Auto => match env_display {
                Some(d) => ActiveDisplay {
                    name: Some(d),
                    xvfb: None,
                },
                None if cfg!(target_os = "linux") => self.spawn_xvfb().await?,
                None => ActiveDisplay {
                    name: None,
                    xvfb: None,
                },
            },
        };
        tracing::info!(display = ?disp.name, spawned_xvfb = disp.xvfb.is_some(), "electron backend booted");
        st.display = Some(disp);
        Ok(())
    }

    async fn spawn_xvfb(&self) -> Result<ActiveDisplay> {
        let c = &self.cfg;
        let program = if c.xvfb_program.is_absolute() {
            c.xvfb_program.clone()
        } else {
            which::which(&c.xvfb_program).map_err(|_| {
                Error::tool_missing(
                    c.xvfb_program.to_string_lossy(),
                    "install Xvfb (Debian/Ubuntu: apt-get install xvfb) or set DISPLAY",
                )
            })?
        };
        let mut n = c.xvfb_first_display;
        for _ in 0..c.xvfb_max_tries.max(1) {
            let sock = c.x11_socket_dir.join(format!("X{n}"));
            let lock = c.x11_lock_dir.join(format!(".X{n}-lock"));
            match inspect_x_lock(&lock) {
                XLock::Free if sock.exists() => {
                    // A socket without a lock: not ours to judge; skip it.
                    n += 1;
                    continue;
                }
                XLock::Free => {}
                XLock::Stale(pid) => {
                    // Left behind by an X server that died without cleaning up (SIGKILL).
                    tracing::info!(display = n, pid, "reclaiming stale X lock");
                    let _ = std::fs::remove_file(&lock);
                    let _ = std::fs::remove_file(&sock);
                    if lock.exists() {
                        n += 1;
                        continue;
                    }
                }
                XLock::Busy => {
                    n += 1;
                    continue;
                }
            }
            let disp_name = format!(":{n}");
            let mut cmd = Command::new(&program);
            cmd.args([
                disp_name.as_str(),
                "-screen",
                "0",
                c.xvfb_screen.as_str(),
                "-nolisten",
                "tcp",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
            let mut child = macbox_core::process::spawn(&mut cmd).await?;
            let deadline = Instant::now() + c.xvfb_start_timeout;
            loop {
                if sock.exists() {
                    tracing::info!(display = %disp_name, "Xvfb started");
                    return Ok(ActiveDisplay {
                        name: Some(disp_name),
                        xvfb: Some(child),
                    });
                }
                if let Some(status) = child.try_wait()? {
                    tracing::debug!(display = %disp_name, status = %status, "Xvfb exited early; trying next display");
                    break;
                }
                if Instant::now() >= deadline {
                    stop_xvfb(&mut child, c.kill_grace).await;
                    return Err(Error::Timeout(
                        c.xvfb_start_timeout,
                        format!("Xvfb {disp_name} did not create {}", sock.display()),
                    ));
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            n += 1;
        }
        Err(Error::Config(format!(
            "no free X display in :{}..:{}",
            c.xvfb_first_display,
            c.xvfb_first_display + c.xvfb_max_tries
        )))
    }

    async fn stop_app(&self, mut app: RunningApp) {
        app.cdp.close().await;
        if matches!(app.child.try_wait(), Ok(None)) {
            if let Some(pid) = app.pid {
                kill_group(pid, libc::SIGTERM);
            }
            if tokio::time::timeout(self.cfg.kill_grace, app.child.wait())
                .await
                .is_err()
            {
                if let Some(pid) = app.pid {
                    kill_group(pid, libc::SIGKILL);
                }
                let _ = app.child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(5), app.child.wait()).await;
            }
        }
        tracing::info!(pid = ?app.pid, "electron app stopped");
        // Drop aborts the reader/collector tasks and removes the profile dir.
    }

    async fn start_app(&self, exe: &Path, display: Option<&str>) -> Result<RunningApp> {
        let c = &self.cfg;
        let profile = tempfile::Builder::new()
            .prefix("macbox-electron-")
            .tempdir()?;
        let no_sandbox = resolve_no_sandbox(c.no_sandbox, cfg!(target_os = "linux"), is_root());
        let args = launch_args(profile.path(), no_sandbox, &c.extra_args);
        let mut cmd = Command::new(exe);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        if let Some(d) = display {
            cmd.env("DISPLAY", d);
        }
        let desc = macbox_core::process::describe(&cmd);
        tracing::info!(command = %desc, "launching electron app");
        let mut child = macbox_core::process::spawn(&mut cmd).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::NotFound(format!("app executable {}: {e}", exe.display()))
            } else {
                Error::Io(e)
            }
        })?;
        let pid = child.id().and_then(|p| i32::try_from(p).ok());
        let announced: Arc<StdMutex<Option<DevToolsActivePort>>> = Arc::new(StdMutex::new(None));
        let mut tasks = Vec::new();
        if let Some(out) = child.stdout.take() {
            tasks.push(spawn_line_reader(out, "stdout", self.logs.clone(), None));
        }
        if let Some(err) = child.stderr.take() {
            tasks.push(spawn_line_reader(
                err,
                "stderr",
                self.logs.clone(),
                Some(announced.clone()),
            ));
        }
        // From here on, dropping `guard` kills the process group.
        let mut guard = PartialApp {
            child: Some(child),
            pid,
            tasks,
        };

        let deadline = Instant::now() + c.launch_timeout;
        let port_file = profile.path().join(DEVTOOLS_ACTIVE_PORT);
        let endpoint = loop {
            guard.check_alive(&self.logs, &desc, no_sandbox).await?;
            if let Ok(text) = std::fs::read_to_string(&port_file) {
                if let Ok(p) = parse_devtools_active_port(&text) {
                    break p;
                }
            }
            if let Some(p) = announced.lock().unwrap_or_else(|p| p.into_inner()).clone() {
                break p;
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout(
                    c.launch_timeout,
                    format!("waiting for {} from `{desc}`", port_file.display()),
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        tracing::debug!(port = endpoint.port, "DevTools endpoint found");

        let target = loop {
            guard.check_alive(&self.logs, &desc, no_sandbox).await?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            match list_targets(
                &self.http,
                endpoint.port,
                remaining.min(Duration::from_secs(5)),
            )
            .await
            {
                Ok(ts) => {
                    if let Some(t) = pick_page_target(&ts) {
                        break t.clone();
                    }
                }
                Err(e) => tracing::debug!(error = %e, "listing CDP targets"),
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout(
                    c.launch_timeout,
                    "waiting for an Electron window (CDP page target)".into(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        };
        let ws = target.web_socket_debugger_url.clone().unwrap_or_default();
        let cdp = Arc::new(CdpClient::new(
            &ws,
            CdpOptions {
                request_timeout: c.request_timeout,
                init_commands: vec![
                    ("Runtime.enable".into(), json!({})),
                    ("Log.enable".into(), json!({})),
                ],
                ..CdpOptions::default()
            },
        ));
        let rx = cdp.subscribe();
        guard
            .tasks
            .push(spawn_event_collector(rx, self.logs.clone()));
        cdp.connect_now().await?;
        tracing::info!(target = %target.id, title = %target.title, url = %target.url, "CDP connected");
        let (child, tasks) = guard.disarm()?;
        Ok(RunningApp {
            child,
            pid,
            cdp,
            target,
            port: endpoint.port,
            tasks,
            _profile: profile,
        })
    }
}

/// Stop an Xvfb we spawned: SIGTERM (its handler removes `/tmp/.X<n>-lock` and the socket),
/// wait up to `grace`, then SIGKILL. A server killed with SIGKILL leaves its lock behind,
/// which [`inspect_x_lock`] later recognises as stale.
async fn stop_xvfb(child: &mut Child, grace: Duration) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    if let Some(pid) = child.id().and_then(|p| i32::try_from(p).ok()) {
        if let Err(e) = signal(pid, libc::SIGTERM) {
            tracing::debug!(pid, error = %e, "SIGTERM to Xvfb failed");
        }
        if tokio::time::timeout(grace, child.wait()).await.is_ok() {
            return;
        }
        tracing::warn!(pid, "Xvfb ignored SIGTERM; killing it");
    }
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
}

/// An app process being started: killed (whole group) if dropped before [`Self::disarm`].
struct PartialApp {
    child: Option<Child>,
    pid: Option<i32>,
    tasks: Vec<JoinHandle<()>>,
}

impl PartialApp {
    async fn check_alive(&mut self, logs: &LogBuffer, desc: &str, no_sandbox: bool) -> Result<()> {
        if let Some(child) = self.child.as_mut() {
            if let Some(status) = child.try_wait()? {
                // Let the stdout/stderr readers drain the pipes (they end at EOF) so the error
                // carries the process's last words.
                let _ = tokio::time::timeout(
                    Duration::from_secs(1),
                    futures_util::future::join_all(self.tasks.iter_mut()),
                )
                .await;
                let stderr = logs.tail(PROCESS_MAIN, 20).join("\n");
                if !no_sandbox && sandbox_failure(&stderr) {
                    return Err(Error::Config(format!(
                        "the app exited because Chromium's sandbox is not available here \
                         (no setuid-root chrome-sandbox / no unprivileged user namespaces). \
                         Set ElectronBackendConfig::no_sandbox = Some(true) (or leave it None on \
                         Linux) to pass --no-sandbox. `{desc}` exited with {status}; stderr:\n{stderr}"
                    )));
                }
                return Err(Error::Process {
                    command: desc.to_string(),
                    code: status.code(),
                    stderr,
                });
            }
        }
        Ok(())
    }

    /// Hand the process and tasks over; dropping `self` afterwards does nothing.
    fn disarm(mut self) -> Result<(Child, Vec<JoinHandle<()>>)> {
        let child = self
            .child
            .take()
            .ok_or_else(|| Error::protocol("app process already taken"))?;
        Ok((child, std::mem::take(&mut self.tasks)))
    }
}

impl Drop for PartialApp {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        if let Some(child) = self.child.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                if let Some(pid) = self.pid {
                    kill_group(pid, libc::SIGKILL);
                }
            }
        }
    }
}

fn spawn_line_reader<R: AsyncRead + Unpin + Send + 'static>(
    r: R,
    stream: &'static str,
    logs: Arc<LogBuffer>,
    announce: Option<Arc<StdMutex<Option<DevToolsActivePort>>>>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut reader = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf);
                    let line = line.trim_end_matches(['\n', '\r']);
                    if let Some(a) = &announce {
                        if let Some(p) = parse_devtools_listening_line(line) {
                            *a.lock().unwrap_or_else(|p| p.into_inner()) = Some(p);
                        }
                    }
                    logs.push(LogLine {
                        timestamp: None,
                        level: Some(stream.into()),
                        process: Some(PROCESS_MAIN.into()),
                        message: line.to_string(),
                    });
                }
            }
        }
    })
}

fn spawn_event_collector(
    mut rx: broadcast::Receiver<crate::cdp::CdpEvent>,
    logs: Arc<LogBuffer>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if let Some(l) = log_line_from_event(&ev.method, &ev.params) {
                        logs.push(l);
                    }
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(skipped = n, "CDP log events dropped (collector lagged)");
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

#[async_trait]
impl DeviceBackend for ElectronBackend {
    fn name(&self) -> &str {
        BACKEND
    }

    async fn boot(&self) -> Result<()> {
        let mut st = self.state.lock().await;
        self.boot_locked(&mut st).await
    }

    async fn status(&self) -> Result<BackendStatus> {
        let st = self.state.lock().await;
        let mut detail = match &st.display {
            None => "not booted".to_string(),
            Some(d) => format!(
                "display {}{}",
                d.name.as_deref().unwrap_or("(none)"),
                if d.xvfb.is_some() {
                    " (Xvfb, ours)"
                } else {
                    ""
                }
            ),
        };
        if let Some(exe) = &st.exe {
            detail.push_str(&format!("; app {}", exe.display()));
        }
        let mut connected = false;
        if let Some(a) = &st.app {
            connected = a.cdp.is_connected().await;
            detail.push_str(&format!(
                "; running (devtools port {}, page '{}', cdp {})",
                a.port,
                a.target.title,
                if connected {
                    "connected"
                } else {
                    "disconnected"
                }
            ));
        }
        Ok(BackendStatus {
            backend: BACKEND.into(),
            platform: Platform::Linux,
            ready: st.display.is_some() && (st.app.is_none() || connected),
            detail,
        })
    }

    async fn install(&self, artifact: &Artifact) -> Result<()> {
        if artifact.platform != Platform::Linux {
            return Err(Error::Config(format!(
                "the electron backend runs Linux builds (ElectronTarget::LinuxDir); got a {} artifact at {}",
                artifact.platform,
                artifact.path.display()
            )));
        }
        let exe = find_app_executable(&artifact.path)?;
        tracing::info!(exe = %exe.display(), "electron app installed");
        self.state.lock().await.exe = Some(exe);
        Ok(())
    }

    async fn launch(&self, _bundle_id: &str) -> Result<()> {
        let mut st = self.state.lock().await;
        self.boot_locked(&mut st).await?;
        let exe = st.exe.clone().ok_or_else(|| {
            Error::NotFound("no Electron app installed; call install first".into())
        })?;
        if let Some(old) = st.app.take() {
            self.stop_app(old).await;
        }
        let display = st.display.as_ref().and_then(|d| d.name.clone());
        let app = self.start_app(&exe, display.as_deref()).await?;
        st.app = Some(app);
        Ok(())
    }

    async fn terminate(&self, _bundle_id: &str) -> Result<()> {
        let app = self.state.lock().await.app.take();
        if let Some(app) = app {
            self.stop_app(app).await;
        }
        Ok(())
    }

    async fn screenshot(&self) -> Result<Screenshot> {
        let r = self
            .cdp()
            .await?
            .call("Page.captureScreenshot", json!({ "format": "png" }))
            .await?;
        let data = r
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::protocol("Page.captureScreenshot: no data in result"))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| Error::protocol(format!("Page.captureScreenshot: bad base64: {e}")))?;
        if bytes.is_empty() {
            return Err(Error::protocol("Page.captureScreenshot: empty image"));
        }
        Ok(Screenshot::from_bytes(bytes))
    }

    async fn tap(&self, at: Point) -> Result<()> {
        check_point(at)?;
        let cdp = self.cdp().await?;
        let ev = |kind: &str, buttons: u32| json!({"type": kind, "x": at.x, "y": at.y, "button": "left", "buttons": buttons, "clickCount": 1});
        cdp.call(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseMoved", "x": at.x, "y": at.y, "button": "none", "buttons": 0}),
        )
        .await?;
        cdp.call("Input.dispatchMouseEvent", ev("mousePressed", 1))
            .await?;
        cdp.call("Input.dispatchMouseEvent", ev("mouseReleased", 0))
            .await?;
        Ok(())
    }

    async fn swipe(&self, swipe: Swipe) -> Result<()> {
        check_point(swipe.from)?;
        check_point(swipe.to)?;
        let cdp = self.cdp().await?;
        let steps = swipe_steps(swipe.duration);
        let dur = if swipe.duration.is_finite() {
            swipe.duration.clamp(0.0, 10.0)
        } else {
            0.0
        };
        let pause = Duration::from_secs_f64(dur / steps as f64);
        let (a, b) = (swipe.from, swipe.to);
        cdp.call(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseMoved", "x": a.x, "y": a.y, "button": "none", "buttons": 0}),
        )
        .await?;
        if self.cfg.swipe_mode == SwipeMode::Scroll {
            // Finger moves up => content scrolls down => positive wheel deltaY.
            let (dx, dy) = ((a.x - b.x) / steps as f64, (a.y - b.y) / steps as f64);
            for _ in 0..steps {
                cdp.call(
                    "Input.dispatchMouseEvent",
                    json!({"type": "mouseWheel", "x": a.x, "y": a.y, "deltaX": dx, "deltaY": dy, "button": "none", "buttons": 0}),
                )
                .await?;
                tokio::time::sleep(pause).await;
            }
            return Ok(());
        }
        cdp.call(
            "Input.dispatchMouseEvent",
            json!({"type": "mousePressed", "x": a.x, "y": a.y, "button": "left", "buttons": 1, "clickCount": 1}),
        )
        .await?;
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            let (x, y) = (a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            tokio::time::sleep(pause).await;
            cdp.call(
                "Input.dispatchMouseEvent",
                json!({"type": "mouseMoved", "x": x, "y": y, "button": "left", "buttons": 1}),
            )
            .await?;
        }
        cdp.call(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseReleased", "x": b.x, "y": b.y, "button": "left", "buttons": 0, "clickCount": 1}),
        )
        .await?;
        Ok(())
    }

    async fn type_text(&self, text: &str) -> Result<()> {
        self.cdp()
            .await?
            .call("Input.insertText", json!({ "text": text }))
            .await?;
        Ok(())
    }

    async fn press_button(&self, button: &str) -> Result<()> {
        Err(Error::unsupported(
            BACKEND,
            format!("press_button('{button}'): an Electron window has no hardware buttons; use tap or type_text"),
        ))
    }

    async fn ui_tree(&self) -> Result<UiNode> {
        let cdp = self.cdp().await?;
        let r = cdp.call("Accessibility.getFullAXTree", json!({})).await?;
        let nodes = r
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::protocol("Accessibility.getFullAXTree: no nodes"))?;
        let mut tree = build_ui_tree(nodes, self.cfg.max_ui_nodes, self.cfg.max_frames);
        if tree.truncated {
            tracing::warn!(max = self.cfg.max_ui_nodes, "UI tree truncated");
        }
        let requests = std::mem::take(&mut tree.frame_requests);
        let mut boxes = futures_util::stream::iter(requests)
            .map(|fr| {
                let cdp = cdp.clone();
                async move {
                    let r = cdp
                        .call(
                            "DOM.getBoxModel",
                            json!({ "backendNodeId": fr.backend_node_id }),
                        )
                        .await;
                    (fr.path, r)
                }
            })
            .buffer_unordered(16);
        let deadline = tokio::time::Instant::now() + self.cfg.frames_timeout;
        loop {
            match tokio::time::timeout_at(deadline, boxes.next()).await {
                Ok(Some((path, Ok(res)))) => {
                    if let Some(rect) = rect_from_box_model(&res) {
                        apply_box_model(&mut tree.root, &path, rect);
                    }
                }
                // Nodes without layout (e.g. display:none) have no box model.
                Ok(Some((_, Err(e)))) => tracing::trace!(error = %e, "DOM.getBoxModel"),
                Ok(None) => break,
                Err(_) => {
                    tracing::warn!(
                        "UI tree frame lookup hit its deadline; remaining frames left empty"
                    );
                    break;
                }
            }
        }
        Ok(tree.root)
    }

    async fn logs(&self, query: &LogQuery) -> Result<Vec<LogLine>> {
        Ok(self.logs.query(query))
    }

    async fn shutdown(&self) -> Result<()> {
        let (app, display) = {
            let mut st = self.state.lock().await;
            (st.app.take(), st.display.take())
        };
        if let Some(app) = app {
            self.stop_app(app).await;
        }
        if let Some(ActiveDisplay {
            xvfb: Some(mut x),
            name,
        }) = display
        {
            stop_xvfb(&mut x, self.cfg.kill_grace).await;
            tracing::info!(display = ?name, "Xvfb stopped");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn make_exec(p: &Path, content: &[u8]) {
        std::fs::write(p, content).unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn args() {
        let a = launch_args(Path::new("/tmp/p"), false, &["--ozone-platform=x11".into()]);
        assert_eq!(
            a,
            [
                "--remote-debugging-port=0",
                "--user-data-dir=/tmp/p",
                "--ozone-platform=x11"
            ]
        );
        assert!(launch_args(Path::new("/x"), true, &[]).contains(&"--no-sandbox".to_string()));
    }

    #[test]
    fn finds_largest_elf_excluding_helpers() {
        let d = tempfile::tempdir().unwrap();
        let mut big = b"\x7fELF".to_vec();
        big.extend(vec![0u8; 4096]);
        make_exec(&d.path().join("my-app"), &big);
        make_exec(
            &d.path().join("chrome-sandbox"),
            &[big.clone(), big.clone()].concat(),
        );
        make_exec(
            &d.path().join("libffmpeg.so"),
            &[big.clone(), big.clone()].concat(),
        );
        make_exec(&d.path().join("small"), b"\x7fELF");
        make_exec(
            &d.path().join("script.sh"),
            &[b"#!/bin/sh\n".as_slice(), &[b' '; 9000]].concat(),
        );
        std::fs::write(d.path().join("noexec"), [big.clone(), big.clone()].concat()).unwrap();
        assert_eq!(
            find_app_executable(d.path()).unwrap(),
            d.path().join("my-app")
        );
        assert_eq!(
            find_app_executable(&d.path().join("script.sh")).unwrap(),
            d.path().join("script.sh")
        );
        assert!(find_app_executable(&d.path().join("noexec")).is_err());
        let empty = tempfile::tempdir().unwrap();
        assert!(matches!(
            find_app_executable(empty.path()),
            Err(Error::NotFound(_))
        ));
        assert!(find_app_executable(Path::new("/nonexistent/xyz")).is_err());
    }

    #[test]
    fn steps_bounded() {
        assert_eq!(swipe_steps(0.0), 5);
        assert_eq!(swipe_steps(0.5), 30);
        assert_eq!(swipe_steps(1000.0), 120);
        assert_eq!(swipe_steps(f64::NAN), 5);
    }

    #[tokio::test]
    async fn rejects_mac_artifact_and_unbooted_calls() {
        let b = ElectronBackend::new(ElectronBackendConfig {
            display: DisplayMode::None,
            ..Default::default()
        });
        let a = Artifact {
            path: "/x/My.app".into(),
            platform: Platform::Macos,
            bundle_id: None,
            signed: false,
        };
        assert!(matches!(b.install(&a).await, Err(Error::Config(_))));
        assert!(matches!(b.screenshot().await, Err(Error::NotFound(_))));
        assert!(matches!(b.launch("x").await, Err(Error::NotFound(_))));
        assert!(matches!(
            b.press_button("home").await,
            Err(Error::Unsupported { .. })
        ));
        assert!(matches!(
            b.tap(Point {
                x: f64::NAN,
                y: 0.0
            })
            .await,
            Err(Error::Config(_))
        ));
        let s = b.status().await.unwrap();
        assert_eq!(s.platform, Platform::Linux);
        assert!(s.ready, "booted by launch() with DisplayMode::None");
        b.shutdown().await.unwrap();
        b.terminate("x").await.unwrap();
    }
}
