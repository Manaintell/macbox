//! Asynchronous build jobs (`POST /v1/builds`), bounded by a concurrency semaphore.

use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::http::StatusCode;
use macbox_build::{BuildRequest, ProjectKind};
use macbox_core::{Artifact, Error, MacboxConfig, Platform, Result};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::error::{ApiError, ApiResult};

/// Runs one build. Tests inject fakes; production uses [`RealBuildRunner`].
#[async_trait]
pub trait BuildRunner: Send + Sync {
    async fn build(&self, cfg: &MacboxConfig, req: &BuildRequest) -> Result<Artifact>;
}

/// `macbox_build::build`, bounded by [`macbox_build::BUILD_TIMEOUT`] plus a minute.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealBuildRunner;

#[async_trait]
impl BuildRunner for RealBuildRunner {
    async fn build(&self, cfg: &MacboxConfig, req: &BuildRequest) -> Result<Artifact> {
        let limit = macbox_build::BUILD_TIMEOUT + Duration::from_secs(60);
        match tokio::time::timeout(limit, macbox_build::build(cfg, req)).await {
            Ok(r) => r,
            Err(_) => Err(Error::Timeout(limit, "build".into())),
        }
    }
}

/// Lifecycle of a build job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildState {
    Queued,
    Running,
    Succeeded,
    Failed,
}

impl BuildState {
    pub fn as_str(&self) -> &'static str {
        match self {
            BuildState::Queued => "queued",
            BuildState::Running => "running",
            BuildState::Succeeded => "succeeded",
            BuildState::Failed => "failed",
        }
    }

    fn finished(&self) -> bool {
        matches!(self, BuildState::Succeeded | BuildState::Failed)
    }
}

/// `POST /v1/builds` body.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildSubmit {
    /// Absolute project directory under one of `allowed_build_roots`.
    pub project_dir: String,
    #[serde(default)]
    pub release: bool,
    #[serde(default)]
    pub ipa: bool,
    /// Force a project kind (`xtool-ios`, `swiftpm-macos`, `cargo-macos`, `electron`).
    #[serde(default)]
    pub kind: Option<String>,
    /// Build for this platform (`ios`, `macos`, `linux`). Only Electron projects can build
    /// for more than one: `linux` (default, for `electron` sessions) or `macos` (an unsigned
    /// `.app`). Refused with 400 when the project cannot build for it.
    #[serde(default)]
    pub platform: Option<String>,
}

/// The target triple a build of `kind` (detected in `dir` when `None`) needs to produce
/// `platform`; `Ok(None)` for the kind's default.
///
/// # Errors
///
/// [`Error::Config`] for an unknown platform or one the project cannot build for;
/// detection errors.
pub fn triple_for(
    kind: Option<ProjectKind>,
    dir: &Path,
    platform: Option<&str>,
) -> Result<Option<String>> {
    let Some(p) = platform.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let want: Platform = p.parse()?;
    let kind = match kind {
        Some(k) => k,
        None => macbox_build::detect(dir)?,
    };
    if !kind.platforms().contains(&want) {
        let can: Vec<String> = kind.platforms().iter().map(|p| p.to_string()).collect();
        return Err(Error::Config(format!(
            "platform '{want}' requested but {} is a {kind} project, which builds for {}",
            dir.display(),
            can.join(" or ")
        )));
    }
    Ok(kind.triple_for_platform(want).map(str::to_string))
}

/// A build job as reported by `GET /v1/builds/{id}`.
#[derive(Debug, Clone, Serialize)]
pub struct BuildJob {
    pub id: String,
    pub owner: String,
    pub state: BuildState,
    pub project_dir: PathBuf,
    pub release: bool,
    pub ipa: bool,
    /// Unix seconds.
    pub created_at: u64,
    pub started_at: Option<u64>,
    pub finished_at: Option<u64>,
    pub artifact: Option<Artifact>,
    /// `{kind, message}` when failed.
    pub error: Option<serde_json::Value>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Default)]
struct Jobs {
    by_id: HashMap<String, BuildJob>,
    order: VecDeque<String>,
    tasks: HashMap<String, tokio::task::AbortHandle>,
}

/// Owns build jobs.
pub struct BuildManager {
    jobs: Arc<Mutex<Jobs>>,
    sem: Arc<Semaphore>,
    roots: Vec<PathBuf>,
    retain: usize,
    cfg: Arc<MacboxConfig>,
    runner: Arc<dyn BuildRunner>,
}

impl std::fmt::Debug for BuildManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuildManager")
            .field("roots", &self.roots)
            .finish_non_exhaustive()
    }
}

/// Resolve `requested` to a canonical directory inside one of `roots`.
///
/// Rejects relative paths and any `..` component outright, then canonicalizes (resolving
/// symlinks) both sides and compares by path components, so `/srv/roots-evil` is not inside
/// `/srv/roots` and a symlink pointing out of a root is refused. No roots means nothing is
/// allowed.
pub fn resolve_project_dir(roots: &[PathBuf], requested: &str) -> ApiResult<PathBuf> {
    let forbidden = |m: String| {
        ApiError::new(StatusCode::FORBIDDEN, "forbidden", m)
            .with_hint("project_dir must be inside one of the server's allowed_build_roots")
    };
    if roots.is_empty() {
        return Err(forbidden(
            "builds are disabled: no allowed_build_roots configured".into(),
        ));
    }
    if requested.trim().is_empty() || requested.contains('\0') {
        return Err(ApiError::bad_request(
            "`project_dir` must be a non-empty absolute path",
        ));
    }
    let p = Path::new(requested);
    if !p.is_absolute() {
        return Err(ApiError::bad_request(
            "`project_dir` must be an absolute path",
        ));
    }
    if p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(forbidden("`project_dir` must not contain '..'".into()));
    }
    let canon = match p.canonicalize() {
        Ok(c) => c,
        // Do not reveal whether paths outside the roots exist.
        Err(_) => {
            let lexically_inside = roots.iter().any(|r| p.starts_with(r));
            return Err(if lexically_inside {
                ApiError::not_found("project_dir does not exist")
            } else {
                forbidden("project_dir is outside the allowed build roots".into())
            });
        }
    };
    let inside = roots
        .iter()
        .filter_map(|r| r.canonicalize().ok())
        .any(|r| canon.starts_with(&r));
    if !inside {
        return Err(forbidden(
            "project_dir is outside the allowed build roots".into(),
        ));
    }
    if !canon.is_dir() {
        return Err(ApiError::bad_request("project_dir is not a directory"));
    }
    Ok(canon)
}

impl BuildManager {
    /// Create a manager. `cfg` is the server's embedded [`MacboxConfig`].
    pub fn new(
        cfg: Arc<MacboxConfig>,
        roots: Vec<PathBuf>,
        max_concurrent: usize,
        retain: usize,
        runner: Arc<dyn BuildRunner>,
    ) -> Self {
        BuildManager {
            jobs: Arc::new(Mutex::new(Jobs::default())),
            sem: Arc::new(Semaphore::new(max_concurrent.max(1))),
            roots,
            retain: retain.max(1),
            cfg,
            runner,
        }
    }

    /// Validate and enqueue a build; returns the job id immediately.
    pub fn submit(&self, owner: &str, req: BuildSubmit) -> ApiResult<BuildJob> {
        let dir = resolve_project_dir(&self.roots, &req.project_dir)?;
        let kind = match req.kind.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(k) => Some(k.parse::<ProjectKind>()?),
            None => None,
        };
        let triple = triple_for(kind, &dir, req.platform.as_deref())?;
        let job = BuildJob {
            id: uuid::Uuid::new_v4().to_string(),
            owner: owner.to_string(),
            state: BuildState::Queued,
            project_dir: dir.clone(),
            release: req.release,
            ipa: req.ipa,
            created_at: now_secs(),
            started_at: None,
            finished_at: None,
            artifact: None,
            error: None,
        };
        let breq = BuildRequest {
            project_dir: dir,
            kind,
            release: req.release,
            ipa: req.ipa,
            triple,
        };
        {
            let mut jobs = self
                .jobs
                .lock()
                .map_err(|_| ApiError::internal("build table lock poisoned"))?;
            jobs.by_id.insert(job.id.clone(), job.clone());
            jobs.order.push_back(job.id.clone());
            Self::prune(&mut jobs, self.retain);
        }
        let (jobs, sem, cfg, runner, id) = (
            self.jobs.clone(),
            self.sem.clone(),
            self.cfg.clone(),
            self.runner.clone(),
            job.id.clone(),
        );
        let handle = tokio::spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            Self::update(&jobs, &id, |j| {
                j.state = BuildState::Running;
                j.started_at = Some(now_secs());
            });
            tracing::info!(build = %id, dir = %breq.project_dir.display(), "build started");
            let r = runner.build(&cfg, &breq).await;
            Self::update(&jobs, &id, |j| {
                j.finished_at = Some(now_secs());
                match r {
                    Ok(a) => {
                        j.state = BuildState::Succeeded;
                        j.artifact = Some(a);
                    }
                    Err(e) => {
                        let api = ApiError::from(e);
                        j.state = BuildState::Failed;
                        j.error =
                            Some(serde_json::json!({"kind": api.kind, "message": api.message}));
                    }
                }
            });
            if let Ok(mut j) = jobs.lock() {
                j.tasks.remove(&id);
            }
            tracing::info!(build = %id, "build finished");
        });
        if let Ok(mut jobs) = self.jobs.lock() {
            if !handle.is_finished() {
                jobs.tasks.insert(job.id.clone(), handle.abort_handle());
            }
        }
        Ok(job)
    }

    fn update(jobs: &Mutex<Jobs>, id: &str, f: impl FnOnce(&mut BuildJob)) {
        if let Ok(mut j) = jobs.lock() {
            if let Some(job) = j.by_id.get_mut(id) {
                f(job);
            }
        }
    }

    /// Forget the oldest finished jobs beyond `retain`.
    fn prune(jobs: &mut Jobs, retain: usize) {
        while jobs.order.len() > retain {
            let Some(pos) = jobs
                .order
                .iter()
                .position(|id| jobs.by_id.get(id).is_none_or(|j| j.state.finished()))
            else {
                break;
            };
            if let Some(id) = jobs.order.remove(pos) {
                jobs.by_id.remove(&id);
            }
        }
    }

    /// A job owned by `owner`.
    pub fn get(&self, id: &str, owner: &str) -> Option<BuildJob> {
        let jobs = self.jobs.lock().ok()?;
        jobs.by_id.get(id).filter(|j| j.owner == owner).cloned()
    }

    /// Jobs owned by `owner`, oldest first.
    pub fn list(&self, owner: &str) -> Vec<BuildJob> {
        let Ok(jobs) = self.jobs.lock() else {
            return Vec::new();
        };
        jobs.order
            .iter()
            .filter_map(|id| jobs.by_id.get(id))
            .filter(|j| j.owner == owner)
            .cloned()
            .collect()
    }

    /// Retained job counts by state (all states listed).
    pub fn counts(&self) -> Vec<(&'static str, usize)> {
        let states = [
            BuildState::Queued,
            BuildState::Running,
            BuildState::Succeeded,
            BuildState::Failed,
        ];
        let jobs = self.jobs.lock();
        states
            .iter()
            .map(|s| {
                (
                    s.as_str(),
                    jobs.as_ref()
                        .map(|j| j.by_id.values().filter(|b| b.state == *s).count())
                        .unwrap_or(0),
                )
            })
            .collect()
    }

    /// Abort queued and running builds (their child processes are killed on drop).
    pub fn abort_all(&self) {
        if let Ok(mut jobs) = self.jobs.lock() {
            let tasks: Vec<_> = jobs.tasks.drain().collect();
            for (id, h) in tasks {
                h.abort();
                if let Some(j) = jobs.by_id.get_mut(&id) {
                    if !j.state.finished() {
                        j.state = BuildState::Failed;
                        j.finished_at = Some(now_secs());
                        j.error = Some(
                            serde_json::json!({"kind": "aborted", "message": "server shut down"}),
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_to_triple() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(triple_for(None, d.path(), None).unwrap(), None);
        // Nothing to detect in an empty dir.
        assert!(triple_for(None, d.path(), Some("macos")).is_err());
        std::fs::write(
            d.path().join("package.json"),
            r#"{"name":"e","devDependencies":{"electron":"^38.0.0"}}"#,
        )
        .unwrap();
        assert_eq!(
            triple_for(None, d.path(), Some("macos"))
                .unwrap()
                .as_deref(),
            Some("aarch64-apple-darwin")
        );
        assert_eq!(triple_for(None, d.path(), Some("linux")).unwrap(), None);
        assert!(matches!(
            triple_for(None, d.path(), Some("ios")),
            Err(Error::Config(_))
        ));
        assert!(triple_for(Some(ProjectKind::CargoMacos), d.path(), Some("linux")).is_err());
        assert!(triple_for(None, d.path(), Some("beos")).is_err());
    }

    #[test]
    fn traversal_and_prefix() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("roots");
        let evil = tmp.path().join("roots-evil");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::create_dir_all(&evil).unwrap();
        let roots = vec![root.clone()];
        let s = |p: &Path| p.to_str().unwrap().to_string();

        assert!(resolve_project_dir(&roots, &s(&root.join("app"))).is_ok());
        assert_eq!(
            resolve_project_dir(&roots, &s(&evil)).unwrap_err().status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            resolve_project_dir(&roots, &format!("{}/app/../../roots-evil", s(&root)))
                .unwrap_err()
                .status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            resolve_project_dir(&roots, "relative/dir")
                .unwrap_err()
                .status,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            resolve_project_dir(&roots, &s(&root.join("missing")))
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            resolve_project_dir(&roots, "/definitely/not/here")
                .unwrap_err()
                .status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            resolve_project_dir(&[], &s(&root)).unwrap_err().status,
            StatusCode::FORBIDDEN
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&evil, root.join("link")).unwrap();
            assert_eq!(
                resolve_project_dir(&roots, &s(&root.join("link")))
                    .unwrap_err()
                    .status,
                StatusCode::FORBIDDEN
            );
        }
    }

    #[test]
    fn prune_keeps_unfinished() {
        let mut jobs = Jobs::default();
        for (i, st) in [
            BuildState::Running,
            BuildState::Succeeded,
            BuildState::Failed,
        ]
        .iter()
        .enumerate()
        {
            let id = format!("j{i}");
            jobs.by_id.insert(
                id.clone(),
                BuildJob {
                    id: id.clone(),
                    owner: "o".into(),
                    state: *st,
                    project_dir: PathBuf::new(),
                    release: false,
                    ipa: false,
                    created_at: 0,
                    started_at: None,
                    finished_at: None,
                    artifact: None,
                    error: None,
                },
            );
            jobs.order.push_back(id);
        }
        BuildManager::prune(&mut jobs, 1);
        assert!(jobs.by_id.contains_key("j0"));
        assert_eq!(jobs.by_id.len(), 1);
    }
}
