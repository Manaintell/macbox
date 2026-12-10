//! E2B control-plane client (`https://api.<domain>`).
//!
//! Every call here mirrors one call in the e2b JS SDK, e2b 2.67.1:
//! request shapes come from `node_modules/e2b/dist/index.js` (class `SandboxApi`,
//! `src/sandbox/sandboxApi.ts` region), schemas from the bundled OpenAPI types in
//! `node_modules/e2b/dist/index.d.ts` (`interface paths`, `components.schemas`).
//!
//! | Method | HTTP | SDK |
//! |---|---|---|
//! | [`E2bClient::create_sandbox`] | `POST /v2/sandboxes` (`NewSandboxV2`) | `Sandbox.create(template \| snapshotId)` |
//! | [`E2bClient::get_sandbox`] | `GET /sandboxes/{id}` (`SandboxDetail`) | `Sandbox.getInfo` |
//! | [`E2bClient::list_sandboxes`] | `GET /v2/sandboxes?metadata=&state=&limit=&nextToken=` | `Sandbox.list` |
//! | [`E2bClient::kill_sandbox`] | `DELETE /sandboxes/{id}` (204; 404 = false) | `Sandbox.kill` |
//! | [`E2bClient::set_timeout`] | `POST /sandboxes/{id}/timeout` `{timeout}` | `Sandbox.setTimeout` |
//! | [`E2bClient::pause_sandbox`] | `POST /sandboxes/{id}/pause` `{}` (409 = already paused) | `Sandbox.pause` |
//! | [`E2bClient::connect_sandbox`] | `POST /v2/sandboxes/{id}/connect` `{timeout}` (200 running, 201 resumed) | `Sandbox.connect` |
//! | [`E2bClient::create_snapshot`] | `POST /sandboxes/{id}/snapshots` `{name}` (`SnapshotInfo`) | `sandbox.createSnapshot` |
//! | [`E2bClient::list_snapshots`] | `GET /snapshots?sandboxID=&name=&limit=&nextToken=` | `Sandbox.listSnapshots` |
//! | [`E2bClient::delete_snapshot`] | `DELETE /templates/{snapshotId}` (404 = false) | `Sandbox.deleteSnapshot` |
//! | [`E2bClient::fork_sandbox`] | `POST /sandboxes/{id}/fork` `{count, timeout}` | `sandbox.fork` |
//!
//! Auth is the `X-API-KEY` header (`ApiClient` constructor). Paging uses the
//! `x-next-token` response header (`Paginator.updatePagination`). Timeouts are sent in
//! whole seconds, rounded up (`timeoutToSeconds`). Path parameters are
//! percent-encoded like openapi-fetch does, so snapshot IDs of the form
//! `<team>/<name>:<tag>` survive as one segment.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::Secret;
use crate::config::ConnectionConfig;
use crate::envd::EnvdClient;
use crate::error::{E2bError, Result};

/// Sandbox metadata: string keys and values (`SandboxMetadata`).
pub type Metadata = BTreeMap<String, String>;

/// Body of `POST /v2/sandboxes` (subset of `NewSandboxV2`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct NewSandbox {
    /// Template ID/alias, or a snapshot ID from [`E2bClient::create_snapshot`].
    #[serde(rename = "templateID")]
    pub template_id: String,
    /// Sandbox time to live in seconds (API default 300).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Metadata>,
    #[serde(rename = "envVars", skip_serializing_if = "Option::is_none")]
    pub env_vars: Option<BTreeMap<String, String>>,
    /// `autoPause`: pause instead of kill when the timeout hits.
    #[serde(rename = "autoPause", skip_serializing_if = "Option::is_none")]
    pub auto_pause: Option<bool>,
    #[serde(
        rename = "allow_internet_access",
        skip_serializing_if = "Option::is_none"
    )]
    pub allow_internet_access: Option<bool>,
}

impl NewSandbox {
    /// From a template or snapshot ID, with a time to live.
    pub fn new(template_or_snapshot: impl Into<String>, ttl: Duration) -> Self {
        NewSandbox {
            template_id: template_or_snapshot.into(),
            timeout: Some(timeout_secs(ttl)),
            ..Default::default()
        }
    }

    /// Attach metadata.
    pub fn with_metadata(mut self, md: Metadata) -> Self {
        self.metadata = Some(md);
        self
    }
}

/// What create/connect/fork return (`Sandbox` schema): enough to talk to envd.
#[derive(Clone, Deserialize)]
pub struct SandboxHandle {
    #[serde(rename = "sandboxID")]
    pub sandbox_id: String,
    #[serde(rename = "templateID", default)]
    pub template_id: String,
    #[serde(default)]
    pub alias: Option<String>,
    /// Base domain for sandbox traffic; `None` means the client's domain.
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(rename = "envdVersion", default)]
    pub envd_version: String,
    #[serde(rename = "envdAccessToken", default, deserialize_with = "de_secret")]
    pub envd_access_token: Option<Secret>,
    #[serde(rename = "trafficAccessToken", default, deserialize_with = "de_secret")]
    pub traffic_access_token: Option<Secret>,
}

impl std::fmt::Debug for SandboxHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SandboxHandle")
            .field("sandbox_id", &self.sandbox_id)
            .field("template_id", &self.template_id)
            .field("domain", &self.domain)
            .field("envd_version", &self.envd_version)
            .field(
                "envd_access_token",
                &self.envd_access_token.as_ref().map(|_| "***"),
            )
            .finish()
    }
}

fn de_secret<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Secret>, D::Error> {
    Ok(Option::<String>::deserialize(d)?
        .filter(|s| !s.is_empty())
        .map(Secret::new))
}

/// One row of `GET /v2/sandboxes` (`ListedSandbox`) or `GET /sandboxes/{id}`
/// (`SandboxDetail`; the extra fields are ignored).
#[derive(Debug, Clone, Deserialize)]
pub struct SandboxInfo {
    #[serde(rename = "sandboxID")]
    pub sandbox_id: String,
    #[serde(rename = "templateID", default)]
    pub template_id: String,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub metadata: Option<Metadata>,
    /// `running` or `paused`.
    #[serde(default)]
    pub state: String,
    /// RFC 3339.
    #[serde(rename = "startedAt", default)]
    pub started_at: String,
    /// RFC 3339.
    #[serde(rename = "endAt", default)]
    pub end_at: String,
    #[serde(rename = "cpuCount", default)]
    pub cpu_count: u32,
    #[serde(rename = "memoryMB", default)]
    pub memory_mb: u32,
    #[serde(rename = "envdVersion", default)]
    pub envd_version: String,
}

/// `SnapshotInfo`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct SnapshotInfo {
    /// Use this with [`NewSandbox::new`] to restore. Contains the team namespace.
    #[serde(rename = "snapshotID")]
    pub snapshot_id: String,
    /// Full names, e.g. `<team>/<name>:default`.
    #[serde(default)]
    pub names: Vec<String>,
}

/// Filter for [`E2bClient::list_sandboxes`].
#[derive(Debug, Clone, Default)]
pub struct ListSandboxes {
    /// Every pair must match.
    pub metadata: Metadata,
    /// `running`, `paused`; empty means the API default.
    pub states: Vec<String>,
    /// Page size.
    pub limit: Option<u32>,
}

/// The `Error` schema.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ApiErrorBody {
    #[serde(default)]
    pub code: i64,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub message: String,
}

/// One entry of the fork response (`SandboxForkResult`).
#[derive(Debug, Clone, Deserialize)]
struct ForkResultWire {
    #[serde(default)]
    error: Option<ApiErrorBody>,
    #[serde(default)]
    sandbox: Option<SandboxHandle>,
}

/// Seconds for the API, rounded up like `timeoutToSeconds` (`Math.ceil(ms / 1000)`).
pub fn timeout_secs(d: Duration) -> u32 {
    let ms = d.as_millis();
    u32::try_from(ms.div_ceil(1000)).unwrap_or(u32::MAX)
}

/// Build the `metadata` query value like `SandboxPaginator.nextItems`:
/// `new URLSearchParams({encodeURIComponent(k): encodeURIComponent(v)}).toString()`.
/// The result is then URL-encoded once more as a query parameter by the HTTP client.
pub fn metadata_query(md: &Metadata) -> String {
    md.iter()
        .map(|(k, v)| {
            let k1 = urlencoding::encode(k);
            let v1 = urlencoding::encode(v);
            format!("{}={}", urlencoding::encode(&k1), urlencoding::encode(&v1))
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// Client for the E2B control plane. Cheap to clone.
#[derive(Clone)]
pub struct E2bClient {
    pub(crate) http: reqwest::Client,
    key: Secret,
    pub(crate) cfg: Arc<ConnectionConfig>,
}

impl std::fmt::Debug for E2bClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("E2bClient")
            .field("api_url", &self.cfg.api_url)
            .field("key", &self.key)
            .finish()
    }
}

impl E2bClient {
    /// Client with an explicit key and config.
    pub fn new(key: Secret, cfg: ConnectionConfig) -> Result<Self> {
        // No client-wide total timeout: envd command streams may run for minutes.
        // Unary calls set a per-request timeout instead.
        let http = reqwest::Client::builder()
            .user_agent(cfg.user_agent.clone())
            .connect_timeout(Duration::from_secs(20))
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .map_err(|e| E2bError::http("build HTTP client", e))?;
        Ok(E2bClient {
            http,
            key,
            cfg: Arc::new(cfg),
        })
    }

    /// Key from `E2B_API_KEY` or `~/.e2b/config.json`; endpoints from `E2B_*` env.
    pub fn from_env() -> Result<Self> {
        Self::new(
            crate::auth::api_key_from_env()?,
            ConnectionConfig::from_env(),
        )
    }

    /// The connection config in use.
    pub fn config(&self) -> &ConnectionConfig {
        &self.cfg
    }

    /// envd client for a sandbox returned by create/connect/fork.
    pub fn envd(&self, sb: &SandboxHandle) -> EnvdClient {
        EnvdClient::new(self.http.clone(), self.cfg.clone(), sb)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.cfg.api_url, path)
    }

    async fn send(
        &self,
        op: &'static str,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
    ) -> Result<reqwest::Response> {
        let mut req = self
            .http
            .request(method, self.url(path))
            .header("X-API-KEY", self.key.header_value()?)
            .timeout(self.cfg.request_timeout);
        if !query.is_empty() {
            req = req.query(query);
        }
        if let Some(b) = body {
            req = req.json(b);
        }
        tracing::debug!(op, path, "e2b api request");
        req.send().await.map_err(|e| E2bError::http(op, e))
    }

    async fn error_from(op: &'static str, resp: reqwest::Response) -> E2bError {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let parsed: Option<ApiErrorBody> = serde_json::from_str(&text).ok();
        let message = match &parsed {
            Some(b) if !b.message.is_empty() => b.message.clone(),
            _ if !text.trim().is_empty() => text.trim().chars().take(500).collect(),
            _ => status.canonical_reason().unwrap_or("").to_string(),
        };
        if status == StatusCode::NOT_FOUND {
            return E2bError::NotFound(format!("{op}: {message}"));
        }
        E2bError::Api {
            op,
            status: status.as_u16(),
            code: parsed.and_then(|b| b.error_code),
            message,
        }
    }

    async fn json<T: serde::de::DeserializeOwned>(
        op: &'static str,
        resp: reqwest::Response,
    ) -> Result<T> {
        if !resp.status().is_success() {
            return Err(Self::error_from(op, resp).await);
        }
        let bytes = resp.bytes().await.map_err(|e| E2bError::http(op, e))?;
        serde_json::from_slice(&bytes)
            .map_err(|e| E2bError::Protocol(format!("{op}: unexpected response body: {e}")))
    }

    /// `POST /v2/sandboxes`. Works with a template ID/alias or a snapshot ID.
    pub async fn create_sandbox(&self, req: &NewSandbox) -> Result<SandboxHandle> {
        let body = serde_json::to_value(req).map_err(|e| E2bError::Invalid(e.to_string()))?;
        let resp = self
            .send(
                "create sandbox",
                Method::POST,
                "/v2/sandboxes",
                &[],
                Some(&body),
            )
            .await?;
        Self::json("create sandbox", resp).await
    }

    /// `GET /sandboxes/{id}`.
    pub async fn get_sandbox(&self, sandbox_id: &str) -> Result<SandboxInfo> {
        let resp = self
            .send(
                "get sandbox",
                Method::GET,
                &format!("/sandboxes/{}", seg(sandbox_id)),
                &[],
                None,
            )
            .await?;
        Self::json("get sandbox", resp).await
    }

    /// `GET /v2/sandboxes`, following `x-next-token` until done.
    pub async fn list_sandboxes(&self, q: &ListSandboxes) -> Result<Vec<SandboxInfo>> {
        let mut out = Vec::new();
        let mut next: Option<String> = None;
        loop {
            let mut query: Vec<(&str, String)> = Vec::new();
            if !q.metadata.is_empty() {
                query.push(("metadata", metadata_query(&q.metadata)));
            }
            if !q.states.is_empty() {
                // openapi-fetch querySerializer: array style=form, explode=false.
                query.push(("state", q.states.join(",")));
            }
            if let Some(l) = q.limit {
                query.push(("limit", l.to_string()));
            }
            if let Some(t) = &next {
                query.push(("nextToken", t.clone()));
            }
            let resp = self
                .send("list sandboxes", Method::GET, "/v2/sandboxes", &query, None)
                .await?;
            next = next_token(&resp);
            let page: Vec<SandboxInfo> = Self::json("list sandboxes", resp).await?;
            let empty = page.is_empty();
            out.extend(page);
            if next.is_none() || empty {
                return Ok(out);
            }
        }
    }

    /// `DELETE /sandboxes/{id}`. `Ok(false)` if it did not exist.
    pub async fn kill_sandbox(&self, sandbox_id: &str) -> Result<bool> {
        let resp = self
            .send(
                "kill sandbox",
                Method::DELETE,
                &format!("/sandboxes/{}", seg(sandbox_id)),
                &[],
                None,
            )
            .await?;
        match resp.status() {
            s if s.is_success() => Ok(true),
            StatusCode::NOT_FOUND => Ok(false),
            _ => Err(Self::error_from("kill sandbox", resp).await),
        }
    }

    /// `POST /sandboxes/{id}/timeout`: the sandbox now expires `ttl` from now.
    pub async fn set_timeout(&self, sandbox_id: &str, ttl: Duration) -> Result<()> {
        let body = serde_json::json!({ "timeout": timeout_secs(ttl) });
        let resp = self
            .send(
                "set timeout",
                Method::POST,
                &format!("/sandboxes/{}/timeout", seg(sandbox_id)),
                &[],
                Some(&body),
            )
            .await?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(Self::error_from("set timeout", resp).await)
        }
    }

    /// `POST /sandboxes/{id}/pause`. `Ok(false)` if it was already paused (409).
    pub async fn pause_sandbox(&self, sandbox_id: &str) -> Result<bool> {
        let body = serde_json::json!({});
        let resp = self
            .send(
                "pause sandbox",
                Method::POST,
                &format!("/sandboxes/{}/pause", seg(sandbox_id)),
                &[],
                Some(&body),
            )
            .await?;
        match resp.status() {
            s if s.is_success() => Ok(true),
            StatusCode::CONFLICT => Ok(false),
            _ => Err(Self::error_from("pause sandbox", resp).await),
        }
    }

    /// `POST /v2/sandboxes/{id}/connect`: resume a paused sandbox (or just get
    /// connection details of a running one). The TTL is only ever extended.
    pub async fn connect_sandbox(
        &self,
        sandbox_id: &str,
        ttl: Option<Duration>,
    ) -> Result<SandboxHandle> {
        let mut body = serde_json::Map::new();
        if let Some(t) = ttl {
            body.insert("timeout".into(), timeout_secs(t).into());
        }
        let resp = self
            .send(
                "connect sandbox",
                Method::POST,
                &format!("/v2/sandboxes/{}/connect", seg(sandbox_id)),
                &[],
                Some(&Value::Object(body)),
            )
            .await?;
        Self::json("connect sandbox", resp).await
    }

    /// `POST /sandboxes/{id}/snapshots`: full memory + filesystem snapshot. The
    /// sandbox is paused while it is taken and keeps running afterwards. A name that
    /// already exists gets a new build under the same template.
    pub async fn create_snapshot(
        &self,
        sandbox_id: &str,
        name: Option<&str>,
    ) -> Result<SnapshotInfo> {
        let mut body = serde_json::Map::new();
        if let Some(n) = name {
            body.insert("name".into(), n.into());
        }
        let resp = self
            .send(
                "create snapshot",
                Method::POST,
                &format!("/sandboxes/{}/snapshots", seg(sandbox_id)),
                &[],
                Some(&Value::Object(body)),
            )
            .await?;
        Self::json("create snapshot", resp).await
    }

    /// `GET /snapshots`, all pages. `name` filters by name or ID (exact, optionally
    /// tag-qualified); `sandbox_id` by source sandbox.
    pub async fn list_snapshots(
        &self,
        sandbox_id: Option<&str>,
        name: Option<&str>,
    ) -> Result<Vec<SnapshotInfo>> {
        let mut out = Vec::new();
        let mut next: Option<String> = None;
        loop {
            let mut query: Vec<(&str, String)> = Vec::new();
            if let Some(s) = sandbox_id {
                query.push(("sandboxID", s.to_string()));
            }
            if let Some(n) = name {
                query.push(("name", n.to_string()));
            }
            query.push(("limit", "100".into()));
            if let Some(t) = &next {
                query.push(("nextToken", t.clone()));
            }
            let resp = self
                .send("list snapshots", Method::GET, "/snapshots", &query, None)
                .await?;
            next = next_token(&resp);
            let page: Vec<SnapshotInfo> = Self::json("list snapshots", resp).await?;
            let empty = page.is_empty();
            out.extend(page);
            if next.is_none() || empty {
                return Ok(out);
            }
        }
    }

    /// `DELETE /templates/{snapshotId}`. `Ok(false)` if it did not exist.
    pub async fn delete_snapshot(&self, snapshot_id: &str) -> Result<bool> {
        let resp = self
            .send(
                "delete snapshot",
                Method::DELETE,
                &format!("/templates/{}", seg(snapshot_id)),
                &[],
                None,
            )
            .await?;
        match resp.status() {
            s if s.is_success() => Ok(true),
            StatusCode::NOT_FOUND => Ok(false),
            _ => Err(Self::error_from("delete snapshot", resp).await),
        }
    }

    /// `POST /sandboxes/{id}/fork`: snapshot the running sandbox once and start
    /// `count` copies. Each entry is that copy's sandbox or the error that stopped it.
    pub async fn fork_sandbox(
        &self,
        sandbox_id: &str,
        count: u32,
        ttl: Option<Duration>,
    ) -> Result<Vec<std::result::Result<SandboxHandle, ApiErrorBody>>> {
        if count == 0 {
            return Err(E2bError::Invalid("fork count must be at least 1".into()));
        }
        let mut body = serde_json::Map::new();
        body.insert("count".into(), count.into());
        if let Some(t) = ttl {
            body.insert("timeout".into(), timeout_secs(t).into());
        }
        let resp = self
            .send(
                "fork sandbox",
                Method::POST,
                &format!("/sandboxes/{}/fork", seg(sandbox_id)),
                &[],
                Some(&Value::Object(body)),
            )
            .await?;
        let rows: Vec<ForkResultWire> = Self::json("fork sandbox", resp).await?;
        Ok(rows
            .into_iter()
            .map(|r| match (r.sandbox, r.error) {
                (Some(sb), None) => Ok(sb),
                (_, Some(e)) => Err(e),
                (None, None) => Err(ApiErrorBody {
                    code: 0,
                    error_code: None,
                    message: "failed to start forked sandbox".into(),
                }),
            })
            .collect())
    }
}

/// Percent-encode one path segment (`encodeURIComponent`).
fn seg(s: &str) -> String {
    urlencoding::encode(s).into_owned()
}

fn next_token(resp: &reqwest::Response) -> Option<String> {
    resp.headers()
        .get("x-next-token")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_rounds_up() {
        assert_eq!(timeout_secs(Duration::from_millis(1)), 1);
        assert_eq!(timeout_secs(Duration::from_millis(1000)), 1);
        assert_eq!(timeout_secs(Duration::from_millis(1001)), 2);
        assert_eq!(timeout_secs(Duration::ZERO), 0);
    }

    #[test]
    fn new_sandbox_wire_shape() {
        let mut md = Metadata::new();
        md.insert("macbox-tag".into(), "t1".into());
        let v = serde_json::to_value(
            NewSandbox::new("tmpl", Duration::from_secs(300)).with_metadata(md),
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"templateID": "tmpl", "timeout": 300, "metadata": {"macbox-tag": "t1"}})
        );
    }

    #[test]
    fn metadata_query_matches_sdk() {
        let mut md = Metadata::new();
        md.insert("macbox-tag".into(), "abc".into());
        md.insert("app".into(), "a b/c".into());
        // encodeURIComponent then URLSearchParams: '%' is encoded again.
        assert_eq!(metadata_query(&md), "app=a%2520b%252Fc&macbox-tag=abc");
    }

    #[test]
    fn path_segments_are_encoded() {
        assert_eq!(
            seg("team-x/macbox-a:default"),
            "team-x%2Fmacbox-a%3Adefault"
        );
    }

    #[test]
    fn handle_debug_hides_token() {
        let h: SandboxHandle = serde_json::from_value(serde_json::json!({
            "sandboxID": "s1", "templateID": "t", "envdVersion": "0.5.0",
            "envdAccessToken": "tok-SECRET", "clientID": "x"
        }))
        .unwrap();
        let dbg = format!("{h:?}");
        assert!(!dbg.contains("tok-SECRET"), "{dbg}");
        assert_eq!(h.envd_access_token.as_ref().unwrap().expose(), "tok-SECRET");
    }
}
