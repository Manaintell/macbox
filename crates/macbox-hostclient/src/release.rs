//! Release flow: upload a project to a Mac host, archive + export it with xcodebuild there,
//! stream the build log, and download the signed artifact (`.ipa` / `.pkg` / zipped `.app`).
//!
//! Nothing here runs xcodebuild locally; the host does. This crate has only ever been
//! exercised against a mock host and against a real macbox-host **without Xcode** (where
//! the build job fails with `xcodebuild_unavailable`), see docs/RELEASE.md.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use macbox_core::{Artifact, Platform};

use crate::client::HostClient;
use crate::error::{HostError, Result};
use crate::sync::{self, LocalFile};
use crate::types::{ArtifactRecord, AuthenticationKey, BuildRequest, JobRecord, WorkspaceRecord};

/// `exportOptions.plist` method (user-facing names; the host maps them to the names the
/// installed Xcode expects).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportMethod {
    AppStore,
    AdHoc,
    Development,
    Enterprise,
    DeveloperId,
    MacApplication,
}

impl ExportMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            ExportMethod::AppStore => "app-store",
            ExportMethod::AdHoc => "ad-hoc",
            ExportMethod::Development => "development",
            ExportMethod::Enterprise => "enterprise",
            ExportMethod::DeveloperId => "developer-id",
            ExportMethod::MacApplication => "mac-application",
        }
    }
}

impl std::str::FromStr for ExportMethod {
    type Err = HostError;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s {
            "app-store" | "app-store-connect" => ExportMethod::AppStore,
            "ad-hoc" | "release-testing" => ExportMethod::AdHoc,
            "development" | "debugging" => ExportMethod::Development,
            "enterprise" => ExportMethod::Enterprise,
            "developer-id" => ExportMethod::DeveloperId,
            "mac-application" => ExportMethod::MacApplication,
            other => {
                return Err(HostError::invalid(format!(
                    "unknown export method {other} (app-store|ad-hoc|development|enterprise|developer-id|mac-application)"
                )))
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigningStyle {
    Automatic,
    Manual,
}

pub type LogSink = Arc<dyn Fn(&str) + Send + Sync>;

/// Everything `release` needs. Build with [`ReleaseOptions::new`] and adjust fields.
#[derive(Clone)]
pub struct ReleaseOptions {
    pub host: HostClient,
    /// Local project root; everything under it (minus `excludes`) is synced.
    pub project_dir: PathBuf,
    /// `.xcodeproj` or `.xcworkspace`, relative to `project_dir`. Auto-detected when None:
    /// a single top-level `.xcworkspace`, else a single top-level `.xcodeproj`.
    pub project: Option<String>,
    pub scheme: String,
    /// Default `Release`.
    pub configuration: Option<String>,
    pub platform: Platform,
    pub export_method: ExportMethod,
    pub team_id: Option<String>,
    pub signing_style: Option<SigningStyle>,
    pub allow_provisioning_updates: bool,
    /// App Store Connect API key **already on the host**.
    pub authentication_key: Option<AuthenticationKey>,
    pub provisioning_profiles: BTreeMap<String, String>,
    pub build_settings: BTreeMap<String, String>,
    pub upload_symbols: Option<bool>,
    /// Whole build-job deadline on the host (60 s - 4 h).
    pub timeout: Duration,
    /// Reuse this workspace (incremental upload + warm DerivedData). Created when None or
    /// when the host no longer has it.
    pub workspace_id: Option<String>,
    pub workspace_name: Option<String>,
    /// Names / `*suffix` patterns skipped while collecting files.
    pub excludes: Vec<String>,
    /// Delete host files that no longer exist locally (default true).
    pub delete_stale: bool,
    /// Where the artifact is written (default `<project_dir>/build/macbox-release`).
    pub output_dir: Option<PathBuf>,
    /// Fail fast when `/v1/info` says xcodebuild is unavailable (default true).
    pub require_xcode: bool,
    /// Receives build-log text as it streams in.
    pub on_log: Option<LogSink>,
    /// Download range size (default 16 MiB).
    pub download_chunk: u64,
}

impl std::fmt::Debug for ReleaseOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReleaseOptions")
            .field("host", &self.host)
            .field("project_dir", &self.project_dir)
            .field("project", &self.project)
            .field("scheme", &self.scheme)
            .field("platform", &self.platform)
            .field("export_method", &self.export_method)
            .field("workspace_id", &self.workspace_id)
            .finish_non_exhaustive()
    }
}

impl ReleaseOptions {
    pub fn new(
        host: HostClient,
        project_dir: impl Into<PathBuf>,
        scheme: impl Into<String>,
    ) -> Self {
        ReleaseOptions {
            host,
            project_dir: project_dir.into(),
            project: None,
            scheme: scheme.into(),
            configuration: None,
            platform: Platform::Ios,
            export_method: ExportMethod::AppStore,
            team_id: None,
            signing_style: None,
            allow_provisioning_updates: false,
            authentication_key: None,
            provisioning_profiles: BTreeMap::new(),
            build_settings: BTreeMap::new(),
            upload_symbols: None,
            timeout: Duration::from_secs(3600),
            workspace_id: None,
            workspace_name: None,
            excludes: sync::DEFAULT_EXCLUDES
                .iter()
                .map(|s| s.to_string())
                .collect(),
            delete_stale: true,
            output_dir: None,
            require_xcode: true,
            on_log: None,
            download_chunk: 16 << 20,
        }
    }

    /// The build request this release sends (after project detection).
    pub fn build_request(&self, project: &str) -> Result<BuildRequest> {
        let platform = match self.platform {
            Platform::Ios => "ios",
            Platform::Macos => "macos",
            Platform::Linux => {
                return Err(HostError::invalid("macbox-host builds only ios and macos"))
            }
        };
        let mut b = BuildRequest {
            action: Some("archive".into()),
            scheme: self.scheme.clone(),
            configuration: self.configuration.clone(),
            platform: Some(platform.into()),
            export_method: Some(self.export_method.as_str().into()),
            team_id: self.team_id.clone(),
            signing_style: self.signing_style.map(|s| match s {
                SigningStyle::Automatic => "automatic".into(),
                SigningStyle::Manual => "manual".into(),
            }),
            allow_provisioning_updates: self.allow_provisioning_updates.then_some(true),
            authentication_key: self.authentication_key.clone(),
            provisioning_profiles: self.provisioning_profiles.clone(),
            build_settings: self.build_settings.clone(),
            upload_symbols: self.upload_symbols,
            timeout_seconds: Some(self.timeout.as_secs().clamp(60, 14_400) as u32),
            ..Default::default()
        };
        if project.ends_with(".xcworkspace") {
            b.workspace = Some(project.into());
        } else if project.ends_with(".xcodeproj") {
            b.project = Some(project.into());
        } else {
            return Err(HostError::invalid(format!(
                "project must be a .xcodeproj or .xcworkspace, got {project}"
            )));
        }
        Ok(b)
    }
}

/// What an upload did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub files_total: usize,
    pub files_uploaded: usize,
    pub bytes_uploaded: u64,
    pub unchanged: u64,
    pub deleted: u64,
    pub batches: usize,
}

/// Everything about a finished release.
#[derive(Debug, Clone)]
pub struct ReleaseReport {
    pub artifact: Artifact,
    pub workspace: WorkspaceRecord,
    pub job: JobRecord,
    /// All artifacts the job produced (only `downloaded` is fetched).
    pub artifacts: Vec<ArtifactRecord>,
    pub downloaded: ArtifactRecord,
    pub sync: SyncReport,
    pub project: String,
}

/// Uploads `files` to workspace `ws`: manifest first, then only the missing files, in
/// tar batches below `max_upload_bytes`.
pub async fn sync_files(
    host: &HostClient,
    ws: &str,
    files: &[LocalFile],
    delete_stale: bool,
    max_upload_bytes: u64,
) -> Result<SyncReport> {
    let m = host
        .workspace_manifest(ws, &sync::manifest(files, delete_stale))
        .await?;
    let missing: std::collections::HashSet<&str> = m.missing.iter().map(String::as_str).collect();
    let todo: Vec<&LocalFile> = files
        .iter()
        .filter(|f| missing.contains(f.rel.as_str()))
        .collect();
    let groups = sync::batches(&todo, max_upload_bytes)?;
    let mut report = SyncReport {
        files_total: files.len(),
        unchanged: m.unchanged,
        deleted: m.deleted,
        batches: groups.len(),
        ..Default::default()
    };
    for g in &groups {
        let tar = sync::archive(g)?;
        let r = host.upload_tar(ws, tar).await?;
        report.files_uploaded += r.files_written as usize;
        report.bytes_uploaded += r.bytes_written;
    }
    Ok(report)
}

/// Picks the build container from the collected (relative) file paths.
pub fn detect_project(files: &[LocalFile]) -> Result<String> {
    let mut workspaces = std::collections::BTreeSet::new();
    let mut projects = std::collections::BTreeSet::new();
    for f in files {
        if let Some(top) = f.rel.split('/').next() {
            if top.ends_with(".xcworkspace") {
                workspaces.insert(top.to_string());
            } else if top.ends_with(".xcodeproj") {
                projects.insert(top.to_string());
            }
        }
    }
    let pick = |set: &std::collections::BTreeSet<String>, what: &str| -> Result<Option<String>> {
        match set.len() {
            0 => Ok(None),
            1 => Ok(set.iter().next().cloned()),
            _ => Err(HostError::invalid(format!(
                "several top-level {what} found ({}); set ReleaseOptions::project",
                set.iter().cloned().collect::<Vec<_>>().join(", ")
            ))),
        }
    };
    if let Some(w) = pick(&workspaces, ".xcworkspace")? {
        return Ok(w);
    }
    pick(&projects, ".xcodeproj")?.ok_or_else(|| {
        HostError::invalid("no top-level .xcworkspace or .xcodeproj; set ReleaseOptions::project")
    })
}

/// Follows a build job's log until it finishes; returns the final job record and the log
/// tail (last ~4 KiB) for error messages.
pub async fn follow_job(
    host: &HostClient,
    job_id: &str,
    on_log: Option<&LogSink>,
) -> Result<(JobRecord, String)> {
    let mut offset = 0u64;
    let mut tail: Vec<u8> = Vec::new();
    let started = Instant::now();
    loop {
        let c = host.job_log(job_id, offset, 1 << 20, 10_000).await?;
        if !c.data.is_empty() {
            if let Some(cb) = on_log {
                cb(&String::from_utf8_lossy(&c.data));
            }
            tail.extend_from_slice(&c.data);
            if tail.len() > 4096 {
                tail.drain(..tail.len() - 4096);
            }
        }
        offset = c.next_offset;
        if c.is_complete() {
            break;
        }
        if c.data.is_empty() && started.elapsed() > Duration::from_secs(5 * 3600) {
            return Err(HostError::Transport(format!(
                "gave up following job {job_id} after 5 h"
            )));
        }
    }
    let job = host.get_job(job_id).await?;
    Ok((job, String::from_utf8_lossy(&tail).into_owned()))
}

fn preferred(platform: Platform, artifacts: &[ArtifactRecord]) -> Option<&ArtifactRecord> {
    let order: &[&str] = match platform {
        Platform::Macos => &["pkg", "app_zip", "dmg", "zip", "ipa"],
        _ => &["ipa", "app_zip", "pkg", "zip", "dmg"],
    };
    order
        .iter()
        .find_map(|k| artifacts.iter().find(|a| a.kind == *k))
}

/// Archive + export on the host and download the result. Returns the local artifact.
pub async fn release(opts: ReleaseOptions) -> Result<Artifact> {
    Ok(release_with_report(opts).await?.artifact)
}

pub async fn release_with_report(opts: ReleaseOptions) -> Result<ReleaseReport> {
    let host = &opts.host;
    let info = host.info().await?;
    let ws_info = info.workspaces.as_ref().ok_or_else(|| {
        HostError::invalid(format!(
            "macbox-host {} at {} has no workspace/build support; upgrade it",
            info.host_version,
            host.base_url()
        ))
    })?;
    if opts.require_xcode && !ws_info.xcodebuild_available {
        return Err(HostError::Api {
            status: 503,
            code: "xcodebuild_unavailable".into(),
            message: "the host reports xcodebuild_available=false: install Xcode there and run xcode-select -s".into(),
            request_id: None,
        });
    }

    // 1. Collect locally (before touching the host, so bad trees fail fast).
    let root = opts.project_dir.clone();
    let excludes = opts.excludes.clone();
    let files = tokio::task::spawn_blocking(move || sync::collect(&root, "", &excludes))
        .await
        .map_err(|e| HostError::invalid(format!("collect task failed: {e}")))??;
    let project = match &opts.project {
        Some(p) => p.trim_matches('/').to_string(),
        None => detect_project(&files)?,
    };
    let req = opts.build_request(&project)?;

    // 2. Workspace (reuse for incremental uploads).
    let ws = match &opts.workspace_id {
        Some(id) => match host.get_workspace(id).await {
            Ok(w) => w,
            Err(e) if e.status() == Some(404) => {
                host.create_workspace(opts.workspace_name.as_deref())
                    .await?
            }
            Err(e) => return Err(e),
        },
        None => {
            host.create_workspace(opts.workspace_name.as_deref())
                .await?
        }
    };

    // 3. Sync.
    let sync = sync_files(
        host,
        &ws.id,
        &files,
        opts.delete_stale,
        ws_info.max_upload_bytes,
    )
    .await?;
    if let Some(cb) = &opts.on_log {
        cb(&format!(
            "[macbox] workspace {}: {} files, {} uploaded ({} bytes in {} batch(es)), {} unchanged, {} deleted\n",
            ws.id, sync.files_total, sync.files_uploaded, sync.bytes_uploaded, sync.batches, sync.unchanged, sync.deleted
        ));
    }

    // 4. Build + follow the log.
    let job = host.start_build(&ws.id, &req).await?;
    let (job, tail) = follow_job(host, &job.id, opts.on_log.as_ref()).await?;
    if job.status != "succeeded" {
        return Err(HostError::BuildFailed {
            job_id: job.id.clone(),
            error: job.error.clone().unwrap_or_else(|| job.status.clone()),
            log_tail: tail,
        });
    }

    // 5. Download.
    let artifacts = host.list_artifacts(&ws.id).await?;
    let chosen = preferred(opts.platform, &artifacts)
        .cloned()
        .ok_or_else(|| HostError::Decode("the build succeeded but listed no artifacts".into()))?;
    let out_dir = opts
        .output_dir
        .clone()
        .unwrap_or_else(|| opts.project_dir.join("build/macbox-release"));
    tokio::fs::create_dir_all(&out_dir).await?;
    let dest = out_dir.join(&chosen.name);
    host.download_artifact(&ws.id, &chosen, &dest, opts.download_chunk)
        .await?;

    let artifact = Artifact {
        path: dest,
        platform: opts.platform,
        bundle_id: None,
        signed: true,
    };
    let ws = host.get_workspace(&ws.id).await.unwrap_or(ws);
    Ok(ReleaseReport {
        artifact,
        workspace: ws,
        job,
        artifacts,
        downloaded: chosen,
        sync,
        project,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lf(rel: &str) -> LocalFile {
        LocalFile {
            rel: rel.into(),
            source: PathBuf::new(),
            size: 0,
            sha256: String::new(),
            executable: false,
        }
    }

    #[test]
    fn detects_projects() {
        assert_eq!(
            detect_project(&[lf("A.xcodeproj/project.pbxproj"), lf("src/x")]).unwrap(),
            "A.xcodeproj"
        );
        assert_eq!(
            detect_project(&[
                lf("A.xcodeproj/project.pbxproj"),
                lf("A.xcworkspace/contents.xcworkspacedata")
            ])
            .unwrap(),
            "A.xcworkspace"
        );
        assert!(detect_project(&[lf("A.xcodeproj/p"), lf("B.xcodeproj/p")]).is_err());
        assert!(detect_project(&[lf("Sub/A.xcodeproj/p")]).is_err());
    }

    #[test]
    fn build_request_from_options() {
        let host = HostClient::new("http://127.0.0.1:1", "t").unwrap();
        let mut o = ReleaseOptions::new(host, "/tmp/p", "App");
        o.export_method = "release-testing".parse().unwrap();
        o.team_id = Some("ABCDE12345".into());
        o.signing_style = Some(SigningStyle::Automatic);
        o.allow_provisioning_updates = true;
        let b = o.build_request("App.xcworkspace").unwrap();
        assert_eq!(b.workspace.as_deref(), Some("App.xcworkspace"));
        assert_eq!(b.export_method.as_deref(), Some("ad-hoc"));
        assert_eq!(b.signing_style.as_deref(), Some("automatic"));
        assert_eq!(b.timeout_seconds, Some(3600));
        assert!(o.build_request("App").is_err());
        o.platform = Platform::Linux;
        assert!(o.build_request("App.xcodeproj").is_err());
    }

    #[test]
    fn prefers_ipa_for_ios_pkg_for_macos() {
        let a = |kind: &str| ArtifactRecord {
            name: format!("x.{kind}"),
            size_bytes: 1,
            kind: kind.into(),
            sha256: String::new(),
            job_id: "j".into(),
            host_path: String::new(),
            app_path: None,
        };
        let list = [a("app_zip"), a("pkg"), a("ipa")];
        assert_eq!(preferred(Platform::Ios, &list).unwrap().kind, "ipa");
        assert_eq!(preferred(Platform::Macos, &list).unwrap().kind, "pkg");
    }
}
