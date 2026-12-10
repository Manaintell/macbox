//! `AppReadySession`: launch an app once, checkpoint it, and restore it in about a
//! second as many times as needed.
//!
//! The session is a handle; the sandbox behind it changes on every restore (E2B
//! restores a snapshot into a *new* sandbox ID). Never cache [`AppReadySession::sandbox_id`]
//! across a restore.
//!
//! See `docs/CLOUD.md` and `research/snapshot/RESULTS.md` for measured numbers.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::api::{E2bClient, ListSandboxes, Metadata, NewSandbox, SandboxHandle};
use crate::envd::{CommandOptions, CommandOutput, EnvdClient};
use crate::error::{E2bError, Result};
use crate::mcp::{McpSession, ToolResult, DEFAULT_MCP_CMD};
use crate::names::{self, ProjectTag};
use crate::tar::TarBuilder;

/// Sandbox metadata keys written on every sandbox this module creates.
pub const META_MACBOX: &str = "macbox";
pub const META_TAG: &str = "macbox-tag";
pub const META_APP: &str = "macbox-app";
pub const META_CHECKPOINT: &str = "macbox-checkpoint";
pub const META_CREATED: &str = "macbox-created";

/// Written into the sandbox before each snapshot, so the metadata travels with it.
pub const CHECKPOINT_FILE: &str = "/home/user/.macbox/checkpoint.json";

/// Quote a string for `/bin/sh`.
pub fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-:=+@%,".contains(&b))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A local tree to copy into the sandbox.
#[derive(Debug, Clone)]
pub struct Upload {
    /// Local file or directory.
    pub local: PathBuf,
    /// Destination path in the sandbox (the file or directory itself, not its parent).
    pub remote: String,
    /// Leave out entries whose path relative to `local` has a component in this list.
    pub skip_names: Vec<String>,
}

impl Upload {
    pub fn new(local: impl Into<PathBuf>, remote: impl Into<String>) -> Self {
        Upload {
            local: local.into(),
            remote: remote.into(),
            skip_names: Vec::new(),
        }
    }

    /// Skip any entry with a path component equal to `name` (e.g. `screenshots`).
    pub fn skip(mut self, name: &str) -> Self {
        self.skip_names.push(name.into());
        self
    }
}

/// What [`AppReadySession::prepare`] does, in order: create a sandbox from
/// `template`, upload `uploads` and `app_bundle`, run each `setup` command, run
/// `launch_cmd`, then `ready_cmd` (if any) and wait `settle`.
#[derive(Debug, Clone)]
pub struct PrepareSpec {
    pub template: String,
    /// A local `.app` directory, uploaded to `<remote_dir>/<bundle name>`.
    pub app_bundle: Option<PathBuf>,
    /// Label for metadata; defaults to the bundle's file name.
    pub app_name: Option<String>,
    /// Where `app_bundle` goes. Default `/home/user/mb`.
    pub remote_dir: String,
    pub uploads: Vec<Upload>,
    /// Commands before launch (provisioning, an in-sandbox build, ...). Each must exit 0.
    pub setup: Vec<String>,
    /// Starts the app and returns once its window is up (exit 0). It must not leave
    /// a background process attached to its stdout/stderr, or the command never ends:
    /// redirect daemons' fds (`</dev/null >log 2>&1`).
    pub launch_cmd: String,
    /// Proves the app is ready (e.g. `xdotool search --onlyvisible --name ...`).
    /// Run before every checkpoint and after every restore.
    pub ready_cmd: Option<String>,
    /// Wait after launch so the first frame settles before a checkpoint.
    pub settle: Duration,
    /// Deadline per setup/launch command.
    pub step_timeout: Duration,
}

impl PrepareSpec {
    /// The three things every prepare needs.
    pub fn new(
        template: impl Into<String>,
        app_bundle: Option<PathBuf>,
        launch_cmd: impl Into<String>,
    ) -> Self {
        PrepareSpec {
            template: template.into(),
            app_bundle,
            app_name: None,
            remote_dir: "/home/user/mb".into(),
            uploads: Vec::new(),
            setup: Vec::new(),
            launch_cmd: launch_cmd.into(),
            ready_cmd: None,
            settle: Duration::from_millis(1500),
            step_timeout: Duration::from_secs(600),
        }
    }

    fn app_label(&self) -> String {
        self.app_name
            .clone()
            .or_else(|| {
                self.app_bundle
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "app".into())
    }
}

/// Session-wide settings.
#[derive(Debug, Clone)]
pub struct SessionOptions {
    /// Scope for every sandbox and snapshot this session creates or touches.
    pub tag: ProjectTag,
    /// Sandbox time to live (E2B kills it after this unless extended). A backstop
    /// against leaks if the host process dies.
    pub sandbox_ttl: Duration,
    /// Keep the previous sandbox running after a restore (default: kill it).
    pub keep_previous: bool,
    /// How long a restored sandbox may take to answer its first command.
    pub ready_timeout: Duration,
    /// Persistent MCP channel: this command is started once (after launch) and kept
    /// as one envd stream; tool calls go over it ([`AppReadySession::tool`]). Default
    /// [`DEFAULT_MCP_CMD`]; `None` disables it.
    pub mcp_cmd: Option<String>,
    /// Fail `prepare` if the MCP channel cannot start (default false: the session
    /// works without it and the reports carry the error).
    pub mcp_required: bool,
}

impl SessionOptions {
    pub fn new(tag: ProjectTag) -> Self {
        SessionOptions {
            tag,
            sandbox_ttl: Duration::from_secs(30 * 60),
            keep_previous: false,
            ready_timeout: Duration::from_secs(60),
            mcp_cmd: Some(DEFAULT_MCP_CMD.into()),
            mcp_required: false,
        }
    }
}

/// Timings of [`AppReadySession::prepare`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct PrepareReport {
    pub sandbox_id: String,
    pub create_ms: u128,
    pub first_command_ms: u128,
    pub upload_ms: u128,
    pub setup_ms: Vec<u128>,
    pub launch_ms: u128,
    pub ready_ms: Option<u128>,
    pub total_ms: u128,
    pub launch_output_tail: String,
    /// MCP server start + `initialize`, if enabled.
    pub mcp_start_ms: Option<u128>,
    pub mcp_error: Option<String>,
}

/// A checkpoint taken by [`AppReadySession::checkpoint`] or found by name.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Checkpoint {
    pub name: String,
    pub tag: String,
    pub snapshot_id: String,
    /// `macbox-<tag>-<created>-<name>`.
    pub snapshot_name: String,
    pub created_unix: u64,
    pub app: Option<String>,
    pub source_sandbox: Option<String>,
    /// `createSnapshot` API time (the source sandbox is paused for this long).
    pub snapshot_ms: Option<u128>,
}

/// What `checkpoint.json` inside the sandbox holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointFile {
    pub macbox: String,
    pub app: String,
    pub created: u64,
    pub tag: String,
    pub name: String,
    pub source_sandbox: String,
    /// pid of the session's `macbox mcp`, so a restore can re-attach to it.
    #[serde(default)]
    pub mcp_pid: Option<u32>,
}

/// Timings and outcome of a restore.
#[derive(Debug, Clone, Serialize)]
pub struct RestoreReport {
    pub checkpoint: String,
    pub snapshot_id: String,
    pub sandbox_id: String,
    pub previous_sandbox_id: String,
    /// `POST /v2/sandboxes` from the snapshot.
    pub create_ms: u128,
    /// From the create call until the first command in the new sandbox returned.
    pub first_command_ms: u128,
    /// `ready_cmd` result, if one is set.
    pub verified: Option<bool>,
    pub verify_ms: Option<u128>,
    /// From the create call until verified (or first command, without `ready_cmd`).
    pub total_ms: u128,
    pub previous_killed: bool,
    /// Re-attaching the MCP channel to the restored sandbox (`Connect` + `ping`).
    pub mcp_reattach_ms: Option<u128>,
    /// True if the checkpointed `macbox mcp` process was re-attached; false if a fresh
    /// one had to be started.
    pub mcp_reattached: Option<bool>,
    pub mcp_error: Option<String>,
}

/// What [`AppReadySession::cleanup`] removed.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CleanupReport {
    pub sandboxes_killed: Vec<String>,
    pub snapshots_deleted: Vec<String>,
    pub kept_sandboxes: usize,
    pub kept_snapshots: usize,
    pub errors: Vec<String>,
}

/// A macbox session on E2B whose app state can be checkpointed and restored.
#[derive(Debug)]
pub struct AppReadySession {
    client: E2bClient,
    opts: SessionOptions,
    app: String,
    sandbox: SandboxHandle,
    envd: EnvdClient,
    ready_cmd: Option<String>,
    checkpoints: Vec<Checkpoint>,
    mcp: Option<McpSession>,
    mcp_error: Option<String>,
}

fn ms(d: Duration) -> u128 {
    d.as_millis()
}

impl AppReadySession {
    fn base_metadata(opts: &SessionOptions, app: Option<&str>) -> Metadata {
        let mut md = Metadata::new();
        md.insert(META_MACBOX.into(), env!("CARGO_PKG_VERSION").into());
        md.insert(META_TAG.into(), opts.tag.as_str().into());
        md.insert(META_CREATED.into(), names::now_unix().to_string());
        if let Some(a) = app {
            md.insert(META_APP.into(), a.into());
        }
        md
    }

    /// Create a sandbox, upload, set up, launch and wait for the app.
    /// On failure the sandbox is killed before the error is returned.
    pub async fn prepare(
        client: E2bClient,
        opts: SessionOptions,
        spec: PrepareSpec,
    ) -> Result<(Self, PrepareReport)> {
        let t0 = Instant::now();
        let app = spec.app_label();
        let req = NewSandbox::new(spec.template.clone(), opts.sandbox_ttl)
            .with_metadata(Self::base_metadata(&opts, Some(&app)));
        let sandbox = client.create_sandbox(&req).await?;
        let mut report = PrepareReport {
            sandbox_id: sandbox.sandbox_id.clone(),
            create_ms: ms(t0.elapsed()),
            ..Default::default()
        };
        tracing::info!(sandbox = %sandbox.sandbox_id, template = %spec.template, "sandbox created");
        let envd = client.envd(&sandbox);
        let mut s = AppReadySession {
            client,
            opts,
            app,
            sandbox,
            envd,
            ready_cmd: spec.ready_cmd.clone(),
            checkpoints: Vec::new(),
            mcp: None,
            mcp_error: None,
        };
        match s.provision(&spec, &mut report).await {
            Ok(()) => {
                report.total_ms = ms(t0.elapsed());
                Ok((s, report))
            }
            Err(e) => {
                let id = s.sandbox.sandbox_id.clone();
                if let Err(k) = s.client.kill_sandbox(&id).await {
                    tracing::warn!(sandbox = %id, error = %k, "kill after failed prepare");
                }
                Err(e)
            }
        }
    }

    async fn provision(&mut self, spec: &PrepareSpec, report: &mut PrepareReport) -> Result<()> {
        report.first_command_ms = ms(self.envd.wait_ready(self.opts.ready_timeout).await?);
        let step = CommandOptions::with_timeout(spec.step_timeout);

        let tu = Instant::now();
        for u in &spec.uploads {
            self.upload(&u.local, &u.remote, &u.skip_names, &step)
                .await?;
        }
        if let Some(bundle) = &spec.app_bundle {
            let name = bundle
                .file_name()
                .ok_or_else(|| E2bError::Invalid(format!("app bundle path {}", bundle.display())))?
                .to_string_lossy()
                .into_owned();
            let remote = format!("{}/{}", spec.remote_dir.trim_end_matches('/'), name);
            self.upload(bundle, &remote, &[], &step).await?;
        }
        report.upload_ms = ms(tu.elapsed());

        for cmd in &spec.setup {
            let o = self.envd.run_ok(cmd, &step).await?;
            tracing::info!(ms = o.elapsed.as_millis() as u64, "setup step done");
            report.setup_ms.push(ms(o.elapsed));
        }
        let o = self.envd.run_ok(&spec.launch_cmd, &step).await?;
        report.launch_ms = ms(o.elapsed);
        report.launch_output_tail = o.tail(600);
        if let Some(r) = &spec.ready_cmd {
            let o = self
                .envd
                .run_ok(r, &CommandOptions::with_timeout(Duration::from_secs(60)))
                .await?;
            report.ready_ms = Some(ms(o.elapsed));
        }
        if let Some(cmd) = self.opts.mcp_cmd.clone() {
            let t = Instant::now();
            match McpSession::start(self.envd.clone(), &cmd).await {
                Ok(m) => {
                    report.mcp_start_ms = Some(ms(t.elapsed()));
                    self.mcp = Some(m);
                }
                Err(e) if self.opts.mcp_required => return Err(e),
                Err(e) => {
                    tracing::warn!(error = %e, "MCP channel not available");
                    report.mcp_error = Some(e.to_string());
                    self.mcp_error = Some(e.to_string());
                }
            }
        }
        tokio::time::sleep(spec.settle).await;
        Ok(())
    }

    /// Copy a local file or tree to `remote` (tar upload, modes kept).
    pub async fn upload(
        &self,
        local: &Path,
        remote: &str,
        skip_names: &[String],
        opts: &CommandOptions,
    ) -> Result<()> {
        let remote = remote.trim_end_matches('/');
        let (parent, leaf) = match remote.rsplit_once('/') {
            Some((p, l)) if !l.is_empty() => (if p.is_empty() { "/" } else { p }, l),
            _ => return Err(E2bError::Invalid(format!("remote path {remote:?}"))),
        };
        let mut tar = TarBuilder::new();
        let skip = |p: &Path| {
            p.components()
                .any(|c| skip_names.iter().any(|s| c.as_os_str() == s.as_str()))
        };
        tar.add_path(local, leaf, &skip)?;
        let n = tar.len();
        let bytes = tar.finish();
        tracing::info!(
            entries = n,
            bytes = bytes.len(),
            dest = remote,
            "uploading tree"
        );
        self.envd.upload_tar(&bytes, parent, opts).await?;
        Ok(())
    }

    /// The sandbox currently behind this session. Changes on every restore.
    pub fn sandbox_id(&self) -> &str {
        &self.sandbox.sandbox_id
    }

    /// The current sandbox's connection details.
    pub fn sandbox(&self) -> &SandboxHandle {
        &self.sandbox
    }

    /// envd of the current sandbox (commands, files).
    pub fn envd(&self) -> &EnvdClient {
        &self.envd
    }

    /// The control-plane client.
    pub fn client(&self) -> &E2bClient {
        &self.client
    }

    /// Checkpoints taken in this session, oldest first.
    pub fn checkpoints(&self) -> &[Checkpoint] {
        &self.checkpoints
    }

    /// Run a command in the current sandbox.
    pub async fn run(&self, cmd: &str, timeout: Duration) -> Result<CommandOutput> {
        self.envd
            .run(cmd, &CommandOptions::with_timeout(timeout))
            .await
    }

    async fn verify(&self) -> Result<Option<(bool, Duration)>> {
        Self::verify_on(&self.envd, self.ready_cmd.as_deref()).await
    }

    async fn verify_on(
        envd: &EnvdClient,
        ready_cmd: Option<&str>,
    ) -> Result<Option<(bool, Duration)>> {
        let Some(r) = ready_cmd else {
            return Ok(None);
        };
        let o = envd
            .run(r, &CommandOptions::with_timeout(Duration::from_secs(60)))
            .await?;
        Ok(Some((o.exit_code == 0, o.elapsed)))
    }

    /// Snapshot the current sandbox as `name` (memory + disk). Runs `ready_cmd`
    /// first and refuses if the app is not ready. The sandbox is paused for about a
    /// second and keeps running afterwards.
    pub async fn checkpoint(&mut self, name: &str) -> Result<Checkpoint> {
        names::validate_checkpoint_name(name)?;
        if let Some((ok, _)) = self.verify().await? {
            if !ok {
                return Err(E2bError::Invalid(format!(
                    "refusing to checkpoint {name}: ready check failed in sandbox {}",
                    self.sandbox_id()
                )));
            }
        }
        let created = names::now_unix();
        let snap_name = names::snapshot_name(&self.opts.tag, created, name)?;
        let meta = CheckpointFile {
            macbox: env!("CARGO_PKG_VERSION").into(),
            app: self.app.clone(),
            created,
            tag: self.opts.tag.as_str().into(),
            name: name.into(),
            source_sandbox: self.sandbox.sandbox_id.clone(),
            mcp_pid: self.mcp.as_ref().map(|m| m.pid()),
        };
        let json =
            serde_json::to_vec_pretty(&meta).map_err(|e| E2bError::Invalid(e.to_string()))?;
        self.envd.write_file(CHECKPOINT_FILE, &json, None).await?;

        let t = Instant::now();
        let info = self
            .client
            .create_snapshot(&self.sandbox.sandbox_id, Some(&snap_name))
            .await?;
        let cp = Checkpoint {
            name: name.into(),
            tag: self.opts.tag.as_str().into(),
            snapshot_id: info.snapshot_id,
            snapshot_name: snap_name,
            created_unix: created,
            app: Some(self.app.clone()),
            source_sandbox: Some(self.sandbox.sandbox_id.clone()),
            snapshot_ms: Some(ms(t.elapsed())),
        };
        tracing::info!(checkpoint = name, snapshot_ms = ?cp.snapshot_ms, "checkpoint taken");
        // The snapshot pauses the sandbox and drops its connections: re-open the stream.
        if let Some(m) = self.mcp.as_mut() {
            if let Err(e) = m.reattach(self.envd.clone()).await {
                tracing::warn!(error = %e, "MCP reattach after checkpoint");
                self.mcp_error = Some(e.to_string());
                self.mcp = None;
            }
        }
        self.checkpoints.push(cp.clone());
        Ok(cp)
    }

    /// Find the newest checkpoint `name` for `tag` on E2B (for a fresh process that
    /// did not take it).
    pub async fn find_checkpoint(
        client: &E2bClient,
        tag: &ProjectTag,
        name: &str,
    ) -> Result<Checkpoint> {
        names::validate_checkpoint_name(name)?;
        let all = client.list_snapshots(None, None).await?;
        all.into_iter()
            .filter_map(|s| {
                let parsed = std::iter::once(s.snapshot_id.as_str())
                    .chain(s.names.iter().map(String::as_str))
                    .find_map(names::parse_snapshot_name)?;
                (parsed.tag == tag.as_str() && parsed.checkpoint == name).then(|| Checkpoint {
                    name: name.into(),
                    tag: parsed.tag.clone(),
                    snapshot_name: names::snapshot_name(tag, parsed.created_unix, name)
                        .unwrap_or_default(),
                    snapshot_id: s.snapshot_id.clone(),
                    created_unix: parsed.created_unix,
                    app: None,
                    source_sandbox: None,
                    snapshot_ms: None,
                })
            })
            .max_by_key(|c| c.created_unix)
            .ok_or_else(|| E2bError::NotFound(format!("checkpoint {name} for tag {tag}")))
    }

    /// Start a new sandbox from checkpoint `name` and point this session at it.
    /// The previous sandbox is killed unless `keep_previous` is set.
    pub async fn restore(&mut self, name: &str) -> Result<RestoreReport> {
        let cp = match self.checkpoints.iter().rev().find(|c| c.name == name) {
            Some(c) => c.clone(),
            None => Self::find_checkpoint(&self.client, &self.opts.tag, name).await?,
        };
        let (sandbox, envd, mut report) =
            Self::start_from(&self.client, &self.opts, &cp, Some(&self.app)).await?;

        // Verify on the new sandbox before touching the session: on a transport error
        // the new sandbox is killed and the session keeps its current one.
        let tv = Instant::now();
        match Self::verify_on(&envd, self.ready_cmd.as_deref()).await {
            Ok(Some((ok, took))) => {
                report.verified = Some(ok);
                report.verify_ms = Some(ms(took));
            }
            Ok(None) => {}
            Err(e) => {
                let _ = self.client.kill_sandbox(&sandbox.sandbox_id).await;
                return Err(e);
            }
        }
        report.total_ms = report.first_command_ms + ms(tv.elapsed());

        let previous = std::mem::replace(&mut self.sandbox, sandbox);
        self.envd = envd;
        report.previous_sandbox_id = previous.sandbox_id.clone();
        self.reattach_mcp(&mut report).await;
        if !self.opts.keep_previous {
            match self.client.kill_sandbox(&previous.sandbox_id).await {
                Ok(k) => report.previous_killed = k,
                Err(e) => {
                    tracing::warn!(sandbox = %previous.sandbox_id, error = %e, "kill previous sandbox")
                }
            }
        }
        Ok(report)
    }

    async fn reattach_mcp(&mut self, report: &mut RestoreReport) {
        let t = Instant::now();
        let res = match self.mcp.as_mut() {
            Some(m) => m.reattach(self.envd.clone()).await,
            // Unavailable since prepare (e.g. no macbox in the template): do not pay
            // another failed start on every restore.
            None if self.mcp_error.is_some() => return,
            None => match self.opts.mcp_cmd.clone() {
                Some(cmd) => McpSession::start(self.envd.clone(), &cmd).await.map(|m| {
                    self.mcp = Some(m);
                    false
                }),
                None => return,
            },
        };
        match res {
            Ok(re) => {
                report.mcp_reattached = Some(re);
                report.mcp_reattach_ms = Some(ms(t.elapsed()));
                self.mcp_error = None;
            }
            Err(e) => {
                tracing::warn!(error = %e, "MCP channel after restore");
                report.mcp_error = Some(e.to_string());
                self.mcp_error = Some(e.to_string());
                self.mcp = None;
            }
        }
    }

    /// The persistent MCP channel, if it is up.
    pub fn mcp(&self) -> Option<&McpSession> {
        self.mcp.as_ref()
    }

    /// The persistent MCP channel, mutable (e.g. [`McpSession::use_stream_input`]).
    pub fn mcp_mut(&mut self) -> Option<&mut McpSession> {
        self.mcp.as_mut()
    }

    /// Why the MCP channel is down, if it is.
    pub fn mcp_error(&self) -> Option<&str> {
        self.mcp_error.as_deref()
    }

    /// Call a macbox MCP tool over the persistent channel. If the stream dropped
    /// (e.g. after a pause), it is re-attached once before the call.
    pub async fn tool(&mut self, name: &str, args: serde_json::Value) -> Result<ToolResult> {
        let envd = self.envd.clone();
        let m = self.mcp.as_mut().ok_or_else(|| {
            E2bError::Invalid(format!(
                "no MCP channel: {}",
                self.mcp_error
                    .as_deref()
                    .unwrap_or("disabled (SessionOptions::mcp_cmd is None)")
            ))
        })?;
        if !m.is_alive() {
            m.reattach(envd).await?;
        }
        m.call_tool(name, args).await
    }

    /// Restore the most recent checkpoint of this session.
    pub async fn rollback(&mut self) -> Result<RestoreReport> {
        let name = self
            .checkpoints
            .last()
            .map(|c| c.name.clone())
            .ok_or_else(|| {
                E2bError::Invalid("rollback: no checkpoint taken in this session".into())
            })?;
        self.restore(&name).await
    }

    /// Open a session on a new sandbox restored from checkpoint `name`, without a
    /// prepared session in this process (`macbox boot --from-snapshot`).
    pub async fn from_checkpoint(
        client: E2bClient,
        opts: SessionOptions,
        name: &str,
        ready_cmd: Option<String>,
    ) -> Result<(Self, RestoreReport)> {
        let cp = Self::find_checkpoint(&client, &opts.tag, name).await?;
        let (sandbox, envd, mut report) = Self::start_from(&client, &opts, &cp, None).await?;
        let meta = envd
            .read_file(CHECKPOINT_FILE, None)
            .await
            .ok()
            .and_then(|b| serde_json::from_slice::<CheckpointFile>(&b).ok());
        let tv = Instant::now();
        match Self::verify_on(&envd, ready_cmd.as_deref()).await {
            Ok(Some((ok, took))) => {
                report.verified = Some(ok);
                report.verify_ms = Some(ms(took));
            }
            Ok(None) => {}
            Err(e) => {
                let _ = client.kill_sandbox(&sandbox.sandbox_id).await;
                return Err(e);
            }
        }
        report.total_ms = report.first_command_ms + ms(tv.elapsed());
        let app = meta
            .as_ref()
            .map(|m| m.app.clone())
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| "app".into());
        let mcp_pid = meta.as_ref().and_then(|m| m.mcp_pid);
        let mut s = AppReadySession {
            client,
            opts,
            app,
            sandbox,
            envd,
            ready_cmd,
            checkpoints: vec![cp],
            mcp: None,
            mcp_error: None,
        };
        if let (Some(pid), Some(cmd)) = (mcp_pid, s.opts.mcp_cmd.clone()) {
            s.mcp = Some(McpSession::detached(s.envd.clone(), pid, &cmd));
        }
        s.reattach_mcp(&mut report).await;
        Ok((s, report))
    }

    async fn start_from(
        client: &E2bClient,
        opts: &SessionOptions,
        cp: &Checkpoint,
        app: Option<&str>,
    ) -> Result<(SandboxHandle, EnvdClient, RestoreReport)> {
        let mut md = Self::base_metadata(opts, app.or(cp.app.as_deref()));
        md.insert(META_CHECKPOINT.into(), cp.name.clone());
        let t0 = Instant::now();
        let sandbox = client
            .create_sandbox(
                &NewSandbox::new(cp.snapshot_id.clone(), opts.sandbox_ttl).with_metadata(md),
            )
            .await?;
        let create_ms = ms(t0.elapsed());
        let envd = client.envd(&sandbox);
        if let Err(e) = envd.wait_ready(opts.ready_timeout).await {
            let _ = client.kill_sandbox(&sandbox.sandbox_id).await;
            return Err(e);
        }
        let first_command_ms = ms(t0.elapsed());
        tracing::info!(sandbox = %sandbox.sandbox_id, create_ms, first_command_ms, "restored");
        let report = RestoreReport {
            checkpoint: cp.name.clone(),
            snapshot_id: cp.snapshot_id.clone(),
            sandbox_id: sandbox.sandbox_id.clone(),
            previous_sandbox_id: String::new(),
            create_ms,
            first_command_ms,
            verified: None,
            verify_ms: None,
            total_ms: first_command_ms,
            previous_killed: false,
            mcp_reattach_ms: None,
            mcp_reattached: None,
            mcp_error: None,
        };
        Ok((sandbox, envd, report))
    }

    /// Kill the current sandbox; with `delete_checkpoints`, also delete the
    /// snapshots this session took.
    pub async fn close(self, delete_checkpoints: bool) -> CleanupReport {
        let mut r = CleanupReport::default();
        match self.client.kill_sandbox(&self.sandbox.sandbox_id).await {
            Ok(true) => r.sandboxes_killed.push(self.sandbox.sandbox_id.clone()),
            Ok(false) => {}
            Err(e) => r
                .errors
                .push(format!("kill {}: {e}", self.sandbox.sandbox_id)),
        }
        if delete_checkpoints {
            for c in &self.checkpoints {
                match self.client.delete_snapshot(&c.snapshot_id).await {
                    Ok(true) => r.snapshots_deleted.push(c.snapshot_name.clone()),
                    Ok(false) => {}
                    Err(e) => r.errors.push(format!("delete {}: {e}", c.snapshot_name)),
                }
            }
        }
        r
    }

    /// Remove sandboxes and snapshots of `tag` older than `ttl` (`Duration::ZERO`
    /// removes all of them). Touches nothing outside the tag.
    pub async fn cleanup(
        client: &E2bClient,
        tag: &ProjectTag,
        ttl: Duration,
    ) -> Result<CleanupReport> {
        let now = names::now_unix();
        let old_enough = |created: u64| now.saturating_sub(created) >= ttl.as_secs();
        let mut r = CleanupReport::default();

        let mut md = Metadata::new();
        md.insert(META_TAG.into(), tag.as_str().into());
        let sbs = client
            .list_sandboxes(&ListSandboxes {
                metadata: md,
                states: vec!["running".into(), "paused".into()],
                limit: Some(100),
            })
            .await?;
        for sb in sbs {
            let meta = sb.metadata.unwrap_or_default();
            // Re-check the tag client-side: never kill on a filter we did not verify.
            if meta.get(META_TAG).map(String::as_str) != Some(tag.as_str()) {
                continue;
            }
            let created = meta
                .get(META_CREATED)
                .and_then(|c| c.parse().ok())
                .unwrap_or(0);
            if !old_enough(created) {
                r.kept_sandboxes += 1;
                continue;
            }
            match client.kill_sandbox(&sb.sandbox_id).await {
                Ok(true) => r.sandboxes_killed.push(sb.sandbox_id),
                Ok(false) => {}
                Err(e) => r.errors.push(format!("kill {}: {e}", sb.sandbox_id)),
            }
        }

        for s in client.list_snapshots(None, None).await? {
            let Some(p) = std::iter::once(s.snapshot_id.as_str())
                .chain(s.names.iter().map(String::as_str))
                .find_map(names::parse_snapshot_name)
            else {
                continue;
            };
            if p.tag != tag.as_str() {
                continue;
            }
            if !old_enough(p.created_unix) {
                r.kept_snapshots += 1;
                continue;
            }
            let label =
                names::snapshot_name(tag, p.created_unix, &p.checkpoint).unwrap_or_default();
            match client.delete_snapshot(&s.snapshot_id).await {
                Ok(true) => r.snapshots_deleted.push(label),
                Ok(false) => {}
                Err(e) => r.errors.push(format!("delete {label}: {e}")),
            }
        }
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("/home/user/mb"), "/home/user/mb");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn app_label_defaults() {
        let s = PrepareSpec::new("t", Some(PathBuf::from("/x/NotesApp.app")), "true");
        assert_eq!(s.app_label(), "NotesApp.app");
        let s = PrepareSpec::new("t", None, "true");
        assert_eq!(s.app_label(), "app");
    }
}
