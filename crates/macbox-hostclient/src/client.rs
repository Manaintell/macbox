//! Typed HTTP client for every route in hosts/macbox-host/API.md.
//!
//! Wire rules (API.md "Conventions"), enforced here and checked by the mock-server tests:
//! - `Authorization: Bearer <token>` on every route except `GET /healthz`;
//! - `Content-Type: application/json` on every non-empty JSON body (`application/x-tar`
//!   for uploads) and no `Content-Type` on empty bodies;
//! - bodies are sent with `Content-Length` (never chunked, which the host refuses with 411);
//! - never an `Origin` or `Sec-Fetch-Site` header (the host refuses those with 403);
//! - a fresh `X-Request-Id` per call, which the host echoes in errors and logs;
//! - the host closes every connection after one response, so connections are not pooled.

use std::fmt;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::{HostError, Result};
use crate::types::*;
use macbox_core::{Rect, UiNode};

/// Default per-request timeout: a little above the host's 300 s handler deadline.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(330);

#[derive(Clone)]
pub struct HostClient {
    base: String,
    token: String,
    http: reqwest::Client,
    timeout: Duration,
}

impl fmt::Debug for HostClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostClient")
            .field("base", &self.base)
            .field("token", &"<redacted>")
            .finish()
    }
}

enum Body {
    Empty,
    Json(Vec<u8>),
    Tar(Vec<u8>),
}

#[derive(Deserialize)]
struct Envelope {
    error: EnvelopeBody,
}

#[derive(Deserialize)]
struct EnvelopeBody {
    code: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    request_id: Option<String>,
}

#[derive(Deserialize)]
struct Ok_ {
    #[allow(dead_code)]
    ok: bool,
}

fn seg(s: &str) -> String {
    urlencoding::encode(s).into_owned()
}

impl HostClient {
    /// `base_url` like `http://127.0.0.1:7420` (an SSH tunnel or TLS proxy in front of a
    /// remote host). `token` is the host's bearer token (>= 32 chars on the host side).
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Result<Self> {
        let base = base_url.into().trim_end_matches('/').to_string();
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            return Err(HostError::invalid(format!(
                "base_url must start with http:// or https://, got {base}"
            )));
        }
        let http = reqwest::Client::builder()
            .pool_max_idle_per_host(0)
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map_err(HostError::from)?;
        Ok(HostClient {
            base,
            token: token.into(),
            http,
            timeout: DEFAULT_TIMEOUT,
        })
    }

    /// Reads `MACBOX_HOST_URL` and `MACBOX_HOST_TOKEN`.
    pub fn from_env() -> Result<Self> {
        let url = std::env::var("MACBOX_HOST_URL")
            .map_err(|_| HostError::invalid("MACBOX_HOST_URL is not set"))?;
        let token = std::env::var("MACBOX_HOST_TOKEN")
            .map_err(|_| HostError::invalid("MACBOX_HOST_TOKEN is not set"))?;
        Self::new(url, token)
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub(crate) fn new_request_id() -> String {
        format!("mbx-{}", uuid::Uuid::new_v4().simple())
    }

    async fn send(
        &self,
        method: Method,
        path_and_query: &str,
        body: Body,
        auth: bool,
    ) -> Result<reqwest::Response> {
        let rid = Self::new_request_id();
        let mut headers = HeaderMap::new();
        headers.insert(
            "X-Request-Id",
            HeaderValue::from_str(&rid).expect("ascii id"),
        );
        if auth {
            let v = HeaderValue::from_str(&format!("Bearer {}", self.token)).map_err(|_| {
                HostError::invalid("token contains characters not allowed in a header")
            })?;
            headers.insert(AUTHORIZATION, v);
        }
        let mut req = self
            .http
            .request(method, format!("{}{}", self.base, path_and_query))
            .timeout(self.timeout);
        match body {
            Body::Empty => {}
            Body::Json(b) => {
                headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
                req = req.body(b);
            }
            Body::Tar(b) => {
                headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/x-tar"));
                req = req.body(b);
            }
        }
        tracing::debug!(request_id = %rid, path = path_and_query, "macbox-host request");
        let resp = req.headers(headers).send().await?;
        if resp.status().is_success() {
            return Ok(resp);
        }
        Err(Self::api_error(resp).await)
    }

    async fn api_error(resp: reqwest::Response) -> HostError {
        let status = resp.status();
        let header_rid = resp
            .headers()
            .get("X-Request-Id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let bytes = resp.bytes().await.unwrap_or_default();
        match serde_json::from_slice::<Envelope>(&bytes) {
            Ok(e) => HostError::Api {
                status: status.as_u16(),
                code: e.error.code,
                message: e.error.message,
                request_id: e.error.request_id.or(header_rid),
            },
            Err(_) => HostError::Api {
                status: status.as_u16(),
                code: format!("http_{}", status.as_u16()),
                message: String::from_utf8_lossy(&bytes[..bytes.len().min(2000)]).into_owned(),
                request_id: header_rid,
            },
        }
    }

    async fn json<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<T> {
        let b = match body {
            Some(v) => {
                Body::Json(serde_json::to_vec(&v).map_err(|e| HostError::Decode(e.to_string()))?)
            }
            None => Body::Empty,
        };
        let resp = self.send(method, path, b, true).await?;
        let bytes = resp.bytes().await?;
        serde_json::from_slice(&bytes).map_err(|e| HostError::Decode(format!("{path}: {e}")))
    }

    async fn json_body<T: DeserializeOwned, B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let v = serde_json::to_value(body).map_err(|e| HostError::Decode(e.to_string()))?;
        self.json(method, path, Some(v)).await
    }

    async fn no_content(&self, method: Method, path: &str) -> Result<()> {
        let resp = self.send(method, path, Body::Empty, true).await?;
        if resp.status() != StatusCode::NO_CONTENT && !resp.status().is_success() {
            return Err(HostError::Decode(format!(
                "{path}: unexpected status {}",
                resp.status()
            )));
        }
        Ok(())
    }

    async fn bytes(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<(Vec<u8>, HeaderMap)> {
        let b = match body {
            Some(v) => {
                Body::Json(serde_json::to_vec(&v).map_err(|e| HostError::Decode(e.to_string()))?)
            }
            None => Body::Empty,
        };
        let resp = self.send(method, path, b, true).await?;
        let headers = resp.headers().clone();
        Ok((resp.bytes().await?.to_vec(), headers))
    }

    // ------------------------------------------------------------ health & info

    /// `GET /healthz` (no auth).
    pub async fn healthz(&self) -> Result<Health> {
        let resp = self
            .send(Method::GET, "/healthz", Body::Empty, false)
            .await?;
        let b = resp.bytes().await?;
        serde_json::from_slice(&b).map_err(|e| HostError::Decode(e.to_string()))
    }

    pub async fn info(&self) -> Result<HostInfo> {
        self.json(Method::GET, "/v1/info", None).await
    }

    // ------------------------------------------------------------ images

    pub async fn list_images(&self) -> Result<Vec<ImageRecord>> {
        #[derive(Deserialize)]
        struct L {
            images: Vec<ImageRecord>,
        }
        Ok(self
            .json::<L>(Method::GET, "/v1/images", None)
            .await?
            .images)
    }

    pub async fn register_image(&self, req: &RegisterImage) -> Result<ImageRecord> {
        self.json_body(Method::POST, "/v1/images", req).await
    }

    /// Starts an install job (`202`); poll it with [`HostClient::get_job`].
    pub async fn install_image(&self, req: &InstallImage) -> Result<JobRecord> {
        self.json_body(Method::POST, "/v1/images/install", req)
            .await
    }

    pub async fn latest_restore_image(&self) -> Result<RestoreImageInfo> {
        self.json(Method::GET, "/v1/images/latest-restore-image", None)
            .await
    }

    pub async fn get_image(&self, id: &str) -> Result<ImageRecord> {
        self.json(Method::GET, &format!("/v1/images/{}", seg(id)), None)
            .await
    }

    pub async fn delete_image(&self, id: &str) -> Result<()> {
        self.no_content(Method::DELETE, &format!("/v1/images/{}", seg(id)))
            .await
    }

    // ------------------------------------------------------------ jobs

    pub async fn list_jobs(&self) -> Result<Vec<JobRecord>> {
        #[derive(Deserialize)]
        struct L {
            jobs: Vec<JobRecord>,
        }
        Ok(self.json::<L>(Method::GET, "/v1/jobs", None).await?.jobs)
    }

    pub async fn get_job(&self, id: &str) -> Result<JobRecord> {
        self.json(Method::GET, &format!("/v1/jobs/{}", seg(id)), None)
            .await
    }

    /// One page of a build job's log. With `wait_ms > 0` the host long-polls (max 25 s)
    /// until new bytes arrive or the job finishes.
    pub async fn job_log(
        &self,
        id: &str,
        offset: u64,
        limit: u32,
        wait_ms: u32,
    ) -> Result<LogChunk> {
        let path = format!(
            "/v1/jobs/{}/log?offset={offset}&limit={limit}&wait_ms={}",
            seg(id),
            wait_ms.min(25_000)
        );
        let (data, h) = self.bytes(Method::GET, &path, None).await?;
        let num = |name: &str| -> Result<u64> {
            h.get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| HostError::Decode(format!("missing or invalid {name} header")))
        };
        Ok(LogChunk {
            offset: num("X-Macbox-Log-Offset")?,
            next_offset: num("X-Macbox-Next-Offset")?,
            size: num("X-Macbox-Log-Size")?,
            job_status: h
                .get("X-Macbox-Job-Status")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_string(),
            data,
        })
    }

    pub async fn cancel_job(&self, id: &str) -> Result<JobRecord> {
        self.json(Method::POST, &format!("/v1/jobs/{}/cancel", seg(id)), None)
            .await
    }

    // ------------------------------------------------------------ sessions

    pub async fn list_sessions(&self) -> Result<Vec<SessionRecord>> {
        #[derive(Deserialize)]
        struct L {
            sessions: Vec<SessionRecord>,
        }
        Ok(self
            .json::<L>(Method::GET, "/v1/sessions", None)
            .await?
            .sessions)
    }

    pub async fn create_session(&self, req: &CreateSession) -> Result<SessionRecord> {
        self.json_body(Method::POST, "/v1/sessions", req).await
    }

    pub async fn get_session(&self, id: &str) -> Result<SessionRecord> {
        self.json(Method::GET, &format!("/v1/sessions/{}", seg(id)), None)
            .await
    }

    /// `force` powers off a running or paused session first.
    pub async fn delete_session(&self, id: &str, force: bool) -> Result<()> {
        let q = if force { "?force=true" } else { "" };
        self.no_content(Method::DELETE, &format!("/v1/sessions/{}{q}", seg(id)))
            .await
    }

    pub async fn start_session(&self, id: &str) -> Result<SessionRecord> {
        self.json(
            Method::POST,
            &format!("/v1/sessions/{}/start", seg(id)),
            None,
        )
        .await
    }

    pub async fn stop_session(&self, id: &str, force: bool) -> Result<SessionRecord> {
        self.json(
            Method::POST,
            &format!("/v1/sessions/{}/stop", seg(id)),
            Some(json!({ "force": force })),
        )
        .await
    }

    pub async fn pause_session(&self, id: &str) -> Result<SessionRecord> {
        self.json(
            Method::POST,
            &format!("/v1/sessions/{}/pause", seg(id)),
            None,
        )
        .await
    }

    pub async fn resume_session(&self, id: &str) -> Result<SessionRecord> {
        self.json(
            Method::POST,
            &format!("/v1/sessions/{}/resume", seg(id)),
            None,
        )
        .await
    }

    /// Saves VM memory state (the session must be `paused`). `stop_after` = suspend.
    pub async fn save_session_state(&self, id: &str, stop_after: bool) -> Result<SessionRecord> {
        self.json(
            Method::POST,
            &format!("/v1/sessions/{}/save-state", seg(id)),
            Some(json!({ "stop_after": stop_after })),
        )
        .await
    }

    pub async fn restore_session_state(&self, id: &str, resume: bool) -> Result<SessionRecord> {
        self.json(
            Method::POST,
            &format!("/v1/sessions/{}/restore-state", seg(id)),
            Some(json!({ "resume": resume })),
        )
        .await
    }

    // ------------------------------------------------------------ simulator

    pub async fn list_devices(&self) -> Result<Vec<SimDevice>> {
        #[derive(Deserialize)]
        struct L {
            devices: Vec<SimDevice>,
        }
        Ok(self
            .json::<L>(Method::GET, "/v1/simulator/devices", None)
            .await?
            .devices)
    }

    /// Idempotent. `udid` is a device UUID or `booted`.
    pub async fn boot_device(&self, udid: &str) -> Result<()> {
        self.json::<Ok_>(
            Method::POST,
            &format!("/v1/simulator/devices/{}/boot", seg(udid)),
            None,
        )
        .await
        .map(|_| ())
    }

    pub async fn shutdown_device(&self, udid: &str) -> Result<()> {
        self.json::<Ok_>(
            Method::POST,
            &format!("/v1/simulator/devices/{}/shutdown", seg(udid)),
            None,
        )
        .await
        .map(|_| ())
    }

    /// `app_path` is a path **on the host** to a simulator-built `.app`.
    pub async fn install_app(&self, udid: &str, app_path: &str) -> Result<()> {
        self.json::<Ok_>(
            Method::POST,
            &format!("/v1/simulator/devices/{}/install", seg(udid)),
            Some(json!({ "app_path": app_path })),
        )
        .await
        .map(|_| ())
    }

    pub async fn launch_app(
        &self,
        udid: &str,
        bundle_id: &str,
        opts: &LaunchOptions,
    ) -> Result<LaunchResult> {
        let mut body = serde_json::to_value(opts).map_err(|e| HostError::Decode(e.to_string()))?;
        body["bundle_id"] = json!(bundle_id);
        self.json(
            Method::POST,
            &format!("/v1/simulator/devices/{}/launch", seg(udid)),
            Some(body),
        )
        .await
    }

    pub async fn terminate_app(&self, udid: &str, bundle_id: &str) -> Result<()> {
        self.json::<Ok_>(
            Method::POST,
            &format!("/v1/simulator/devices/{}/terminate", seg(udid)),
            Some(json!({ "bundle_id": bundle_id })),
        )
        .await
        .map(|_| ())
    }

    /// PNG of the device framebuffer (`simctl io screenshot`).
    pub async fn device_screenshot(&self, udid: &str) -> Result<Vec<u8>> {
        Ok(self
            .bytes(
                Method::GET,
                &format!("/v1/simulator/devices/{}/screenshot", seg(udid)),
                None,
            )
            .await?
            .0)
    }

    // ------------------------------------------------------------ UI automation

    pub async fn ui_tree(
        &self,
        target: &UiTarget,
        max_depth: Option<u32>,
        max_nodes: Option<u32>,
    ) -> Result<UiTreeResponse> {
        let mut body = json!({ "target": target });
        if let Some(d) = max_depth {
            body["max_depth"] = json!(d);
        }
        if let Some(n) = max_nodes {
            body["max_nodes"] = json!(n);
        }
        self.json(Method::POST, "/v1/ui/tree", Some(body)).await
    }

    pub async fn ui_query(&self, query: &UiQuery) -> Result<UiQueryResponse> {
        if query.role.is_none() && query.name.is_none() && query.identifier.is_none() {
            return Err(HostError::invalid(
                "ui_query needs at least one of role, name, identifier",
            ));
        }
        self.json_body(Method::POST, "/v1/ui/query", query).await
    }

    /// Performs an AX action (`press`, `show_menu`, `raise`, `confirm`, `cancel`,
    /// `increment`, `decrement`, `pick`, `focus`) on an element ref from `ui_query`.
    pub async fn ui_act(
        &self,
        element_ref: &str,
        action: &str,
        fallback_click: bool,
    ) -> Result<ActResponse> {
        self.json(
            Method::POST,
            "/v1/ui/act",
            Some(json!({ "ref": element_ref, "action": action, "fallback_click": fallback_click })),
        )
        .await
    }

    pub async fn ui_tap(&self, req: &TapRequest) -> Result<ScreenPoint> {
        self.json_body(Method::POST, "/v1/ui/tap", req).await
    }

    pub async fn ui_type(&self, target: &UiTarget, text: &str) -> Result<()> {
        self.json::<Ok_>(
            Method::POST,
            "/v1/ui/type",
            Some(json!({ "target": target, "text": text })),
        )
        .await
        .map(|_| ())
    }

    /// `key` per API.md (`return`, `tab`, `escape`, arrows, `a`, `c`, `v`, `h`, `l`, ...);
    /// `modifiers` from `cmd`, `shift`, `alt`/`option`, `ctrl`/`control`, `fn`.
    pub async fn ui_key(&self, target: &UiTarget, key: &str, modifiers: &[&str]) -> Result<()> {
        self.json::<Ok_>(
            Method::POST,
            "/v1/ui/key",
            Some(json!({ "target": target, "key": key, "modifiers": modifiers })),
        )
        .await
        .map(|_| ())
    }

    pub async fn ui_windows(&self, target: &UiTarget) -> Result<Vec<WindowInfo>> {
        #[derive(Deserialize)]
        struct L {
            windows: Vec<WindowInfo>,
        }
        Ok(self
            .json::<L>(
                Method::POST,
                "/v1/ui/windows",
                Some(json!({ "target": target })),
            )
            .await?
            .windows)
    }

    /// Heuristic on-screen rect of the simulated device screen, in screen points.
    pub async fn ui_device_frame(&self, target: &UiTarget) -> Result<Rect> {
        #[derive(Deserialize)]
        struct F {
            screen_frame: Rect,
        }
        Ok(self
            .json::<F>(
                Method::POST,
                "/v1/ui/device-frame",
                Some(json!({ "target": target })),
            )
            .await?
            .screen_frame)
    }

    /// Window screenshot (ScreenCaptureKit) plus the window id and frame headers.
    pub async fn ui_screenshot(&self, target: &UiTarget) -> Result<WindowScreenshot> {
        let (png, h) = self
            .bytes(
                Method::POST,
                "/v1/ui/screenshot",
                Some(json!({ "target": target })),
            )
            .await?;
        let window_id = h
            .get("X-Macbox-Window-Id")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        let frame = h
            .get("X-Macbox-Window-Frame")
            .and_then(|v| v.to_str().ok())
            .and_then(parse_frame);
        Ok(WindowScreenshot {
            png,
            window_id,
            frame,
        })
    }

    // ------------------------------------------------------------ workspaces & builds

    pub async fn create_workspace(&self, name: Option<&str>) -> Result<WorkspaceRecord> {
        let body = name.map(|n| json!({ "name": n }));
        self.json(Method::POST, "/v1/workspaces", body).await
    }

    pub async fn list_workspaces(&self) -> Result<Vec<WorkspaceRecord>> {
        #[derive(Deserialize)]
        struct L {
            workspaces: Vec<WorkspaceRecord>,
        }
        Ok(self
            .json::<L>(Method::GET, "/v1/workspaces", None)
            .await?
            .workspaces)
    }

    pub async fn get_workspace(&self, id: &str) -> Result<WorkspaceRecord> {
        self.json(Method::GET, &format!("/v1/workspaces/{}", seg(id)), None)
            .await
    }

    pub async fn delete_workspace(&self, id: &str) -> Result<()> {
        self.no_content(Method::DELETE, &format!("/v1/workspaces/{}", seg(id)))
            .await
    }

    pub async fn workspace_manifest(
        &self,
        id: &str,
        req: &ManifestRequest,
    ) -> Result<ManifestResponse> {
        self.json_body(
            Method::POST,
            &format!("/v1/workspaces/{}/manifest", seg(id)),
            req,
        )
        .await
    }

    /// Uploads one plain tar archive (see [`crate::sync`]) into the workspace's `src/`.
    pub async fn upload_tar(&self, id: &str, tar: Vec<u8>) -> Result<UploadResult> {
        let path = format!("/v1/workspaces/{}/files", seg(id));
        let resp = self.send(Method::PUT, &path, Body::Tar(tar), true).await?;
        let b = resp.bytes().await?;
        serde_json::from_slice(&b).map_err(|e| HostError::Decode(format!("{path}: {e}")))
    }

    /// Starts a build job (`202`). Follow it with `job_log` / `get_job`.
    pub async fn start_build(&self, id: &str, req: &BuildRequest) -> Result<JobRecord> {
        self.json_body(
            Method::POST,
            &format!("/v1/workspaces/{}/build", seg(id)),
            req,
        )
        .await
    }

    pub async fn list_artifacts(&self, id: &str) -> Result<Vec<ArtifactRecord>> {
        #[derive(Deserialize)]
        struct L {
            artifacts: Vec<ArtifactRecord>,
        }
        Ok(self
            .json::<L>(
                Method::GET,
                &format!("/v1/workspaces/{}/artifacts", seg(id)),
                None,
            )
            .await?
            .artifacts)
    }

    /// One byte range of an artifact (`length` max 64 MiB on the host).
    pub async fn artifact_chunk(
        &self,
        id: &str,
        name: &str,
        offset: u64,
        length: u64,
    ) -> Result<ArtifactChunk> {
        let path = format!(
            "/v1/workspaces/{}/artifacts/{}?offset={offset}&length={length}",
            seg(id),
            seg(name)
        );
        let (data, h) = self.bytes(Method::GET, &path, None).await?;
        let hv = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
        Ok(ArtifactChunk {
            offset: hv("X-Macbox-Offset")
                .and_then(|v| v.parse().ok())
                .unwrap_or(offset),
            total_size: hv("X-Macbox-Total-Size")
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| HostError::Decode("missing X-Macbox-Total-Size".into()))?,
            sha256: hv("X-Macbox-Sha256").unwrap_or_default(),
            data,
        })
    }

    /// Downloads a whole artifact in `chunk` sized ranges to `dest`, verifying its size
    /// and SHA-256 against the host's record. Writes `dest.part` first, then renames.
    pub async fn download_artifact(
        &self,
        workspace_id: &str,
        artifact: &ArtifactRecord,
        dest: &std::path::Path,
        chunk: u64,
    ) -> Result<()> {
        use sha2::{Digest, Sha256};
        use tokio::io::AsyncWriteExt;
        let chunk = chunk.clamp(64 * 1024, 64 << 20);
        let part = dest.with_extension(format!(
            "{}part",
            dest.extension()
                .map(|e| format!("{}.", e.to_string_lossy()))
                .unwrap_or_default()
        ));
        let mut f = tokio::fs::File::create(&part).await?;
        let mut hasher = Sha256::new();
        let mut offset = 0u64;
        while offset < artifact.size_bytes {
            let c = self
                .artifact_chunk(workspace_id, &artifact.name, offset, chunk)
                .await?;
            if c.data.is_empty() {
                return Err(HostError::Decode(format!(
                    "artifact {} ended early at {offset}",
                    artifact.name
                )));
            }
            hasher.update(&c.data);
            f.write_all(&c.data).await?;
            offset += c.data.len() as u64;
        }
        f.flush().await?;
        drop(f);
        let got = crate::sync::hex(&hasher.finalize());
        if offset != artifact.size_bytes || got != artifact.sha256 {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(HostError::Decode(format!(
                "artifact {} failed verification: {offset} bytes sha256 {got}, expected {} bytes sha256 {}",
                artifact.name, artifact.size_bytes, artifact.sha256
            )));
        }
        tokio::fs::rename(&part, dest).await?;
        Ok(())
    }
}

/// `X-Macbox-Window-Frame: <x>,<y>,<width>,<height>`.
fn parse_frame(s: &str) -> Option<Rect> {
    let v: Vec<f64> = s
        .split(',')
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    match v.as_slice() {
        [x, y, w, h] => Some(Rect {
            x: *x,
            y: *y,
            width: *w,
            height: *h,
        }),
        _ => None,
    }
}

/// Maps a UI tree from global screen points into device points, given the on-screen
/// device rect and (optionally) the device's size in points. Without `device_size` the
/// mapping is 1:1, the same assumption the host makes for `space: "device"` taps.
pub fn screen_to_device(node: &mut UiNode, screen_frame: Rect, device_size: Option<Size>) {
    let (sx, sy) = match device_size {
        Some(d) if screen_frame.width > 0.0 && screen_frame.height > 0.0 => {
            (d.width / screen_frame.width, d.height / screen_frame.height)
        }
        _ => (1.0, 1.0),
    };
    fn walk(n: &mut UiNode, f: Rect, sx: f64, sy: f64) {
        n.frame = Rect {
            x: (n.frame.x - f.x) * sx,
            y: (n.frame.y - f.y) * sy,
            width: n.frame.width * sx,
            height: n.frame.height * sy,
        };
        for c in &mut n.children {
            walk(c, f, sx, sy);
        }
    }
    walk(node, screen_frame, sx, sy);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_token() {
        let c = HostClient::new("http://127.0.0.1:1/", "secret-token-value").unwrap();
        let d = format!("{c:?}");
        assert!(!d.contains("secret-token-value"));
        assert!(d.contains("redacted"));
        assert_eq!(c.base_url(), "http://127.0.0.1:1");
        assert!(HostClient::new("127.0.0.1:7420", "t").is_err());
    }

    #[test]
    fn request_ids_match_host_charset() {
        let id = HostClient::new_request_id();
        assert!((1..=128).contains(&id.len()));
        assert!(id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c)));
    }

    #[test]
    fn frame_header() {
        assert_eq!(
            parse_frame("1,2.5,300,600"),
            Some(Rect {
                x: 1.0,
                y: 2.5,
                width: 300.0,
                height: 600.0
            })
        );
        assert_eq!(parse_frame("1,2"), None);
    }

    #[test]
    fn maps_screen_points_to_device_points() {
        let mut n = UiNode {
            role: "Window".into(),
            frame: Rect {
                x: 100.0,
                y: 150.0,
                width: 393.0,
                height: 852.0,
            },
            children: vec![UiNode {
                role: "Button".into(),
                frame: Rect {
                    x: 110.0,
                    y: 160.0,
                    width: 40.0,
                    height: 20.0,
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        let f = Rect {
            x: 100.0,
            y: 150.0,
            width: 196.5,
            height: 426.0,
        };
        screen_to_device(
            &mut n,
            f,
            Some(Size {
                width: 393.0,
                height: 852.0,
            }),
        );
        assert_eq!(
            n.frame,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 786.0,
                height: 1704.0
            }
        );
        assert_eq!(
            n.children[0].frame,
            Rect {
                x: 20.0,
                y: 20.0,
                width: 80.0,
                height: 40.0
            }
        );
    }
}
