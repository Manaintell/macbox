//! Device sessions: one [`DeviceBackend`] per session, created through a [`BackendFactory`],
//! owned by the token label that created it, and reaped after an idle timeout.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::http::StatusCode;
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, LogLine, LogQuery, MacboxConfig, Point, Result,
    Screenshot, Swipe, UiNode,
};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::config::{apply_overrides, ServerConfig};
use crate::error::{ApiError, ApiResult};
use crate::metrics::Metrics;

/// Bound on a backend's `shutdown` during delete / reap / daemon shutdown.
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(120);

/// Which kind of device a session drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BackendKind {
    /// iOS under QEMU (vphone-linux), [`macbox_vphone::VphoneBackend`].
    #[serde(rename = "vphone")]
    Vphone,
    /// The iOS Simulator on this Mac (`xcrun simctl`).
    #[serde(rename = "sim")]
    Sim,
    /// The iOS Simulator on a remote Mac over SSH (`[remote]` config).
    #[serde(rename = "sim-ssh")]
    SimSsh,
    /// A Linux Electron build driven over CDP (macbox-electron). Needs the `electron` feature
    /// (default); without it creation returns 501.
    #[serde(rename = "electron")]
    Electron,
}

impl BackendKind {
    /// The wire name (`vphone`, `sim`, `sim-ssh`, `electron`).
    pub fn as_str(&self) -> &'static str {
        match self {
            BackendKind::Vphone => "vphone",
            BackendKind::Sim => "sim",
            BackendKind::SimSsh => "sim-ssh",
            BackendKind::Electron => "electron",
        }
    }
}

impl std::str::FromStr for BackendKind {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "vphone" => Ok(BackendKind::Vphone),
            "sim" => Ok(BackendKind::Sim),
            "sim-ssh" => Ok(BackendKind::SimSsh),
            "electron" => Ok(BackendKind::Electron),
            other => Err(Error::Config(format!(
                "unknown backend '{other}' (expected vphone|sim|sim-ssh|electron)"
            ))),
        }
    }
}

/// Creates device backends for new sessions. Tests inject fakes; production uses
/// [`RealBackendFactory`].
#[async_trait]
pub trait BackendFactory: Send + Sync {
    /// Build (but do not boot) a backend of `kind` from the merged session config.
    /// `session_dir` is a private, empty working directory that is deleted with the session.
    async fn create(
        &self,
        kind: BackendKind,
        cfg: &MacboxConfig,
        session_dir: &Path,
    ) -> Result<Arc<dyn DeviceBackend>>;
}

/// The production factory: vphone, local simctl, simctl over SSH and electron.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealBackendFactory;

#[async_trait]
impl BackendFactory for RealBackendFactory {
    async fn create(
        &self,
        kind: BackendKind,
        cfg: &MacboxConfig,
        _session_dir: &Path,
    ) -> Result<Arc<dyn DeviceBackend>> {
        Ok(match kind {
            #[cfg(feature = "vphone")]
            BackendKind::Vphone => Arc::new(macbox_vphone::VphoneBackend::new(cfg.vphone.clone())),
            #[cfg(not(feature = "vphone"))]
            BackendKind::Vphone => {
                return Err(Error::unsupported(
                    "vphone",
                    "macboxd was built without the `vphone` feature",
                ))
            }
            BackendKind::Sim => Arc::new(macbox_remote::SimctlBackend::local(
                cfg.remote.simulator.clone(),
            )),
            BackendKind::SimSsh => Arc::new(macbox_remote::SimctlBackend::ssh(cfg.remote.clone())?),
            // One app (and, without $DISPLAY, one private Xvfb) per session. The backend keeps
            // its Chromium profile in a temp dir of its own; `session_dir` is not needed.
            #[cfg(feature = "electron")]
            BackendKind::Electron => Arc::new(macbox_electron::ElectronBackend::new(
                macbox_electron::ElectronBackendConfig::default(),
            )),
            #[cfg(not(feature = "electron"))]
            BackendKind::Electron => {
                return Err(Error::unsupported(
                    "electron",
                    "macboxd was built without the `electron` feature",
                ))
            }
        })
    }
}

/// A string identifying the physical device a session of `kind` with `cfg` would drive. Two
/// live sessions with the same key would fight over one device (and one's shutdown would stop
/// the other's), so creation refuses a duplicate with 409.
///
/// - vphone: the VM directory (all vphone sessions also share the QMP socket and CID; see
///   `limits.max_sessions_per_backend`).
/// - sim / sim-ssh: host and simulator name/UDID (`None` means "first booted", one shared device).
/// - electron: unique per session.
pub fn device_key(kind: BackendKind, cfg: &MacboxConfig) -> String {
    let sim = cfg.remote.simulator.as_deref().unwrap_or("<default>");
    match kind {
        BackendKind::Vphone => format!("vphone:{}", cfg.vphone.vm_dir.display()),
        BackendKind::Sim => format!("sim:{sim}"),
        BackendKind::SimSsh => format!(
            "sim-ssh:{}:{}:{sim}",
            cfg.remote.host.as_deref().unwrap_or(""),
            cfg.remote.port
        ),
        BackendKind::Electron => format!("electron:{}", uuid::Uuid::new_v4()),
    }
}

/// Wraps a backend so it can be cut off: after [`revoke`](Self::revoke) every call fails with
/// [`Error::NotFound`]. The stream router gets this wrapper, so viewers that are still
/// connected when a session is deleted or reaped can neither capture nor send input.
pub struct RevocableBackend {
    inner: Arc<dyn DeviceBackend>,
    revoked: AtomicBool,
}

impl RevocableBackend {
    /// Wrap `inner`.
    pub fn new(inner: Arc<dyn DeviceBackend>) -> Self {
        RevocableBackend {
            inner,
            revoked: AtomicBool::new(false),
        }
    }

    /// Cut the backend off permanently.
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::SeqCst);
    }

    /// True once revoked.
    pub fn is_revoked(&self) -> bool {
        self.revoked.load(Ordering::SeqCst)
    }

    fn check(&self) -> Result<&dyn DeviceBackend> {
        if self.is_revoked() {
            Err(Error::NotFound("the session was closed".into()))
        } else {
            Ok(self.inner.as_ref())
        }
    }
}

#[async_trait]
impl DeviceBackend for RevocableBackend {
    fn name(&self) -> &str {
        self.inner.name()
    }
    async fn boot(&self) -> Result<()> {
        self.check()?.boot().await
    }
    async fn status(&self) -> Result<BackendStatus> {
        self.check()?.status().await
    }
    async fn install(&self, artifact: &Artifact) -> Result<()> {
        self.check()?.install(artifact).await
    }
    async fn launch(&self, bundle_id: &str) -> Result<()> {
        self.check()?.launch(bundle_id).await
    }
    async fn terminate(&self, bundle_id: &str) -> Result<()> {
        self.check()?.terminate(bundle_id).await
    }
    async fn screenshot(&self) -> Result<Screenshot> {
        self.check()?.screenshot().await
    }
    async fn tap(&self, at: Point) -> Result<()> {
        self.check()?.tap(at).await
    }
    async fn swipe(&self, swipe: Swipe) -> Result<()> {
        self.check()?.swipe(swipe).await
    }
    async fn type_text(&self, text: &str) -> Result<()> {
        self.check()?.type_text(text).await
    }
    async fn press_button(&self, button: &str) -> Result<()> {
        self.check()?.press_button(button).await
    }
    async fn ui_tree(&self) -> Result<UiNode> {
        self.check()?.ui_tree().await
    }
    async fn logs(&self, query: &LogQuery) -> Result<Vec<LogLine>> {
        self.check()?.logs(query).await
    }
    async fn shutdown(&self) -> Result<()> {
        self.check()?.shutdown().await
    }
}

/// Builds the per-session live-stream router (see `crate::stream`).
pub type StreamMountFactory = Arc<dyn Fn(Arc<dyn DeviceBackend>) -> axum::Router + Send + Sync>;

/// One live device session.
pub struct Session {
    /// Opaque id (UUID v4).
    pub id: String,
    /// Token label that created the session; only it can see or use the session.
    pub owner: String,
    pub kind: BackendKind,
    pub backend: Arc<dyn DeviceBackend>,
    /// Private working dir (uploads live under `uploads/`). Deleted with the session.
    pub dir: PathBuf,
    /// The merged configuration the backend was built from.
    pub config: MacboxConfig,
    pub created_at: SystemTime,
    /// Live-stream router (`GET /`, `/frame`, `/mjpeg`, `/ws`), when streaming is enabled.
    pub stream: Option<axum::Router>,
    /// The handle given to the stream router; revoked at teardown so open viewers stop
    /// capturing and cannot send input to a device the session no longer owns.
    stream_backend: Option<Arc<RevocableBackend>>,
    /// Identifies the physical device; two live sessions may not share one.
    device_key: String,
    last_used: Mutex<Instant>,
    in_flight: AtomicUsize,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.id)
            .field("owner", &self.owner)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// Marks a session busy while alive; refreshes its idle clock on creation and drop, so a long
/// boot or install is never reaped mid-flight.
#[derive(Debug)]
pub struct ActivityGuard(Arc<Session>);

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        self.0.touch();
        self.0.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Session {
    /// Refresh the idle clock.
    pub fn touch(&self) {
        if let Ok(mut t) = self.last_used.lock() {
            *t = Instant::now();
        }
    }

    /// Mark the session busy until the guard is dropped.
    pub fn activity(self: &Arc<Self>) -> ActivityGuard {
        self.in_flight.fetch_add(1, Ordering::AcqRel);
        self.touch();
        ActivityGuard(self.clone())
    }

    /// Time since the last activity.
    pub fn idle_for(&self) -> Duration {
        self.last_used
            .lock()
            .map(|t| t.elapsed())
            .unwrap_or_default()
    }

    /// Number of requests currently using the session.
    pub fn in_flight(&self) -> usize {
        self.in_flight.load(Ordering::Acquire)
    }

    /// Public JSON view.
    pub fn view(&self) -> serde_json::Value {
        let created = self
            .created_at
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        serde_json::json!({
            "id": self.id,
            "backend": self.kind.as_str(),
            "backend_name": self.backend.name(),
            "owner": self.owner,
            "created_at": created,
            "idle_secs": self.idle_for().as_secs(),
            "in_flight": self.in_flight(),
            "stream": self.stream.as_ref().map(|_| format!("/v1/sessions/{}/stream/", self.id)),
        })
    }
}

struct Pending {
    id: u64,
    owner: String,
    kind: BackendKind,
    device_key: String,
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<String, Arc<Session>>,
    /// Slots reserved by creations in progress: (owner, kind).
    pending: Vec<Pending>,
    next_reservation: u64,
    closed: bool,
}

/// Owns every session; enforces limits; runs the idle reaper.
pub struct SessionManager {
    inner: Mutex<Inner>,
    cfg: Arc<ServerConfig>,
    factory: Arc<dyn BackendFactory>,
    stream: Option<StreamMountFactory>,
    metrics: Arc<Metrics>,
}

impl std::fmt::Debug for SessionManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionManager")
            .field("sessions", &self.len())
            .finish_non_exhaustive()
    }
}

/// Releases a reserved slot if creation fails or is cancelled.
struct Reservation<'a> {
    mgr: &'a SessionManager,
    id: u64,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.mgr.inner.lock() {
            inner.pending.retain(|p| p.id != self.id);
        }
    }
}

/// Removes a session directory unless disarmed.
struct DirGuard(Option<PathBuf>);

impl Drop for DirGuard {
    fn drop(&mut self) {
        if let Some(d) = self.0.take() {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

impl SessionManager {
    /// Create a manager.
    pub fn new(
        cfg: Arc<ServerConfig>,
        factory: Arc<dyn BackendFactory>,
        stream: Option<StreamMountFactory>,
        metrics: Arc<Metrics>,
    ) -> Self {
        SessionManager {
            inner: Mutex::new(Inner::default()),
            cfg,
            factory,
            stream,
            metrics,
        }
    }

    fn lock(&self) -> ApiResult<std::sync::MutexGuard<'_, Inner>> {
        self.inner
            .lock()
            .map_err(|_| ApiError::internal("session table lock poisoned"))
    }

    /// Number of live sessions.
    pub fn len(&self) -> usize {
        self.inner.lock().map(|i| i.sessions.len()).unwrap_or(0)
    }

    /// True when there are no live sessions.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Live session count per backend kind (all kinds listed, for stable metrics).
    pub fn counts_by_backend(&self) -> Vec<(String, usize)> {
        let kinds = [
            BackendKind::Vphone,
            BackendKind::Sim,
            BackendKind::SimSsh,
            BackendKind::Electron,
        ];
        let inner = self.inner.lock();
        kinds
            .iter()
            .map(|k| {
                let n = inner
                    .as_ref()
                    .map(|i| i.sessions.values().filter(|s| s.kind == *k).count())
                    .unwrap_or(0);
                (k.as_str().to_string(), n)
            })
            .collect()
    }

    fn sessions_root(&self) -> PathBuf {
        self.cfg.data_dir.join("sessions")
    }

    /// Create a session for `owner`. Limits are checked and a slot reserved before the
    /// (possibly slow) factory runs, so concurrent creations cannot exceed them.
    pub async fn create(
        &self,
        owner: &str,
        kind: BackendKind,
        overrides: &serde_json::Value,
    ) -> ApiResult<Arc<Session>> {
        let config = apply_overrides(
            &self.cfg.macbox,
            overrides,
            &self.cfg.allowed_config_overrides,
        )?;
        let device_key = device_key(kind, &config);
        let limits = &self.cfg.limits;
        let reservation = {
            let mut inner = self.lock()?;
            if inner.closed {
                return Err(ApiError::unavailable("server is shutting down"));
            }
            let total = inner.sessions.len() + inner.pending.len();
            if total >= limits.max_sessions {
                return Err(ApiError::limit(format!(
                    "server session limit reached ({})",
                    limits.max_sessions
                )));
            }
            let mine = inner.sessions.values().filter(|s| s.owner == owner).count()
                + inner.pending.iter().filter(|p| p.owner == owner).count();
            if mine >= limits.max_sessions_per_owner {
                return Err(ApiError::limit(format!(
                    "per-owner session limit reached ({})",
                    limits.max_sessions_per_owner
                )));
            }
            if let Some(&cap) = limits.max_sessions_per_backend.get(kind.as_str()) {
                let same = inner.sessions.values().filter(|s| s.kind == kind).count()
                    + inner.pending.iter().filter(|p| p.kind == kind).count();
                if same >= cap {
                    return Err(ApiError::limit(format!(
                        "'{}' session limit reached ({cap}); these sessions share one device",
                        kind.as_str()
                    )));
                }
            }
            let busy = inner.sessions.values().any(|s| s.device_key == device_key)
                || inner.pending.iter().any(|p| p.device_key == device_key);
            if busy {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "conflict",
                    format!("another session already drives this device ({device_key})"),
                )
                .with_hint(
                    "use a different simulator / VM via `config`, or delete the other session",
                ));
            }
            inner.next_reservation += 1;
            let id = inner.next_reservation;
            inner.pending.push(Pending {
                id,
                owner: owner.to_string(),
                kind,
                device_key: device_key.clone(),
            });
            Reservation { mgr: self, id }
        };

        let id = uuid::Uuid::new_v4().to_string();
        let dir = self.sessions_root().join(&id);
        tokio::fs::create_dir_all(dir.join("uploads"))
            .await
            .map_err(|e| ApiError::internal(format!("cannot create session dir: {e}")))?;
        let mut dir_guard = DirGuard(Some(dir.clone()));
        let backend = self.factory.create(kind, &config, &dir).await?;
        let stream_backend = self
            .stream
            .as_ref()
            .map(|_| Arc::new(RevocableBackend::new(backend.clone())));
        let stream = match (&self.stream, &stream_backend) {
            (Some(f), Some(b)) => Some(f(b.clone() as Arc<dyn DeviceBackend>)),
            _ => None,
        };
        let session = Arc::new(Session {
            id: id.clone(),
            owner: owner.to_string(),
            kind,
            backend,
            dir,
            config,
            created_at: SystemTime::now(),
            stream,
            stream_backend,
            device_key,
            last_used: Mutex::new(Instant::now()),
            in_flight: AtomicUsize::new(0),
        });
        {
            let mut inner = self.lock()?;
            if inner.closed {
                return Err(ApiError::unavailable("server is shutting down"));
            }
            inner.sessions.insert(id.clone(), session.clone());
        }
        dir_guard.0 = None;
        drop(reservation);
        self.metrics
            .sessions_created
            .fetch_add(1, Ordering::Relaxed);
        tracing::info!(session = %id, owner, backend = kind.as_str(), "session created");
        Ok(session)
    }

    /// Look up a session owned by `owner`. Other owners' sessions are reported as absent.
    pub fn get(&self, id: &str, owner: &str) -> Option<Arc<Session>> {
        let inner = self.inner.lock().ok()?;
        inner.sessions.get(id).filter(|s| s.owner == owner).cloned()
    }

    /// Sessions owned by `owner`, oldest first.
    pub fn list(&self, owner: &str) -> Vec<Arc<Session>> {
        let mut v: Vec<_> = self
            .inner
            .lock()
            .map(|i| {
                i.sessions
                    .values()
                    .filter(|s| s.owner == owner)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by_key(|s| s.created_at);
        v
    }

    /// Remove a session, shut its backend down and delete its directory. The shutdown result
    /// is returned for reporting, but the session is gone either way.
    pub async fn remove(&self, id: &str, owner: &str) -> ApiResult<Result<()>> {
        let session = {
            let mut inner = self.lock()?;
            match inner.sessions.get(id) {
                Some(s) if s.owner == owner => inner.sessions.remove(id),
                _ => None,
            }
        };
        let Some(session) = session else {
            return Err(ApiError::not_found(format!("no session '{id}'")));
        };
        Ok(Self::teardown(session, "deleted").await)
    }

    async fn teardown(session: Arc<Session>, why: &str) -> Result<()> {
        if let Some(b) = &session.stream_backend {
            b.revoke();
        }
        let r = match tokio::time::timeout(SHUTDOWN_TIMEOUT, session.backend.shutdown()).await {
            Ok(r) => r,
            Err(_) => Err(Error::Timeout(SHUTDOWN_TIMEOUT, "backend shutdown".into())),
        };
        if let Err(e) = &r {
            tracing::warn!(session = %session.id, error = %e, "backend shutdown failed");
        }
        if let Err(e) = tokio::fs::remove_dir_all(&session.dir).await {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(session = %session.id, error = %e, "cannot delete session dir");
            }
        }
        tracing::info!(session = %session.id, owner = %session.owner, reason = why, "session removed");
        r
    }

    /// Remove every session idle for at least the configured timeout with no request in
    /// flight. Returns the reaped ids.
    pub async fn reap_once(&self) -> Vec<String> {
        let Some(timeout) = self.cfg.limits.idle_timeout() else {
            return Vec::new();
        };
        let victims: Vec<Arc<Session>> = match self.inner.lock() {
            Ok(mut inner) => {
                let ids: Vec<String> = inner
                    .sessions
                    .values()
                    .filter(|s| s.in_flight() == 0 && s.idle_for() >= timeout)
                    .map(|s| s.id.clone())
                    .collect();
                ids.iter()
                    .filter_map(|id| inner.sessions.remove(id))
                    .collect()
            }
            Err(_) => return Vec::new(),
        };
        let mut out = Vec::new();
        for s in victims {
            out.push(s.id.clone());
            self.metrics.sessions_reaped.fetch_add(1, Ordering::Relaxed);
            let _ = Self::teardown(s, "idle timeout").await;
        }
        out
    }

    /// Run [`reap_once`](Self::reap_once) every `reaper_interval_secs` until `stop` flips to true.
    pub fn spawn_reaper(
        self: &Arc<Self>,
        mut stop: tokio::sync::watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<()> {
        let mgr = self.clone();
        let every = Duration::from_secs(self.cfg.limits.reaper_interval_secs.max(1));
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = tick.tick() => {
                        let reaped = mgr.reap_once().await;
                        if !reaped.is_empty() {
                            tracing::info!(count = reaped.len(), "reaped idle sessions");
                        }
                    }
                    r = stop.changed() => {
                        if r.is_err() || *stop.borrow() {
                            break;
                        }
                    }
                }
            }
            tracing::debug!("session reaper stopped");
        })
    }

    /// Refuse new sessions and shut every existing one down (concurrently).
    pub async fn shutdown_all(&self) {
        let all: Vec<Arc<Session>> = match self.inner.lock() {
            Ok(mut inner) => {
                inner.closed = true;
                inner.sessions.drain().map(|(_, s)| s).collect()
            }
            Err(_) => return,
        };
        let n = all.len();
        futures_util::future::join_all(
            all.into_iter()
                .map(|s| Self::teardown(s, "server shutdown")),
        )
        .await;
        if n > 0 {
            tracing::info!(count = n, "all sessions shut down");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_parse() {
        for k in ["vphone", "sim", "sim-ssh", "electron"] {
            assert_eq!(k.parse::<BackendKind>().unwrap().as_str(), k);
        }
        assert!("android".parse::<BackendKind>().is_err());
        assert_eq!(
            serde_json::to_string(&BackendKind::SimSsh).unwrap(),
            "\"sim-ssh\""
        );
    }

    #[tokio::test]
    async fn real_factory_electron_and_ssh_needs_host() {
        let f = RealBackendFactory;
        let cfg = MacboxConfig::default();
        let dir = std::env::temp_dir();
        // Constructing an electron backend spawns nothing (Xvfb / the app start on boot/launch).
        #[cfg(feature = "electron")]
        {
            let b = f.create(BackendKind::Electron, &cfg, &dir).await.unwrap();
            assert_eq!(b.name(), "electron");
            let st = b.status().await.unwrap();
            assert!(!st.ready);
            assert_eq!(st.platform, macbox_core::Platform::Linux);
        }
        #[cfg(not(feature = "electron"))]
        {
            let e = f
                .create(BackendKind::Electron, &cfg, &dir)
                .await
                .err()
                .unwrap();
            assert!(matches!(e, Error::Unsupported { .. }));
        }
        // No [remote] host configured => config error, no ssh spawned.
        assert!(f.create(BackendKind::SimSsh, &cfg, &dir).await.is_err());
        let mut other = cfg.clone();
        other.remote.simulator = Some("iPhone 17".into());
        assert_ne!(
            device_key(BackendKind::Sim, &cfg),
            device_key(BackendKind::Sim, &other)
        );
        assert_eq!(device_key(BackendKind::Sim, &other), "sim:iPhone 17");
        assert_ne!(
            device_key(BackendKind::Electron, &cfg),
            device_key(BackendKind::Electron, &cfg)
        );
        // Constructors only: nothing is spawned.
        assert!(!f
            .create(BackendKind::Sim, &cfg, &dir)
            .await
            .unwrap()
            .name()
            .is_empty());
    }

    #[tokio::test]
    async fn revocable_backend_cuts_off() {
        // simctl's tap is a pure `Unsupported` that spawns nothing.
        let inner: Arc<dyn DeviceBackend> = Arc::new(macbox_remote::SimctlBackend::local(None));
        let r = RevocableBackend::new(inner);
        let at = Point { x: 1.0, y: 1.0 };
        assert!(matches!(r.tap(at).await, Err(Error::Unsupported { .. })));
        r.revoke();
        assert!(r.is_revoked());
        assert!(matches!(r.tap(at).await, Err(Error::NotFound(_))));
        assert!(matches!(r.screenshot().await, Err(Error::NotFound(_))));
        assert_eq!(r.name(), "local-sim");
    }
}
