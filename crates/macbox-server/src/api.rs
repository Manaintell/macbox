//! The HTTP API: application state, router, middleware and handlers.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path as FsPath, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{
    DefaultBodyLimit, FromRequest, MatchedPath, Multipart, Path, Query, Request, State,
};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Extension, Json, Router};
use futures_util::StreamExt as _;
use macbox_core::{Artifact, Error, LogQuery, Platform, Point, Swipe};
use macbox_mcp::format::{check_coord, infer_platform, non_empty, prune_tree};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt as _;
use tower::ServiceExt as _;

use crate::auth::{bearer, Principal, TokenStore};
use crate::builds::{BuildManager, BuildRunner, BuildState, BuildSubmit, RealBuildRunner};
use crate::config::ServerConfig;
use crate::error::{ApiError, ApiResult, Enveloped, REQUEST_ID};
use crate::metrics::Metrics;
use crate::session::{
    ActivityGuard, BackendFactory, BackendKind, RealBackendFactory, Session, SessionManager,
    StreamMountFactory,
};

/// Upper bound for quick device operations (mirrors macbox-mcp).
pub const OP_TIMEOUT: Duration = macbox_mcp::OP_TIMEOUT;
/// Upper bound for `install` (mirrors macbox-mcp).
pub const INSTALL_TIMEOUT: Duration = macbox_mcp::INSTALL_TIMEOUT;
/// Default `ui-tree` depth.
pub const DEFAULT_UI_DEPTH: u32 = macbox_mcp::DEFAULT_UI_DEPTH;
/// Largest accepted `ui-tree` depth.
pub const MAX_UI_DEPTH: u32 = 500;
/// Default and maximum log lines.
pub const DEFAULT_LOG_LIMIT: u32 = macbox_mcp::DEFAULT_LOG_LIMIT;
pub const MAX_LOG_LIMIT: u32 = macbox_mcp::MAX_LOG_LIMIT;
/// Longest text accepted by `type`.
pub const MAX_TYPE_CHARS: usize = 10_000;
/// Cookie used to authenticate browser stream viewers (set after a `?access_token=` visit).
pub const STREAM_COOKIE: &str = "macboxd_token";

/// Shared state behind every handler.
pub struct Shared {
    pub cfg: Arc<ServerConfig>,
    pub tokens: TokenStore,
    pub insecure_dev: bool,
    pub sessions: Arc<SessionManager>,
    pub builds: BuildManager,
    pub metrics: Arc<Metrics>,
    pub shutting_down: AtomicBool,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("sessions", &self.sessions)
            .finish_non_exhaustive()
    }
}

/// Cheap-to-clone handle passed to axum as router state.
pub type AppState = Arc<Shared>;

/// The daemon: state plus background tasks.
pub struct App {
    state: AppState,
    reaper_stop: tokio::sync::watch::Sender<bool>,
    reaper: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// Configures an [`App`]; defaults are the production factory, runner and stream mount.
pub struct AppBuilder {
    cfg: ServerConfig,
    tokens: TokenStore,
    insecure_dev: bool,
    factory: Arc<dyn BackendFactory>,
    runner: Arc<dyn BuildRunner>,
    stream: Option<StreamMountFactory>,
}

impl AppBuilder {
    /// Allow running with no tokens (every request is the owner `insecure-dev`). Never use
    /// this on a reachable address.
    pub fn insecure_dev(mut self, yes: bool) -> Self {
        self.insecure_dev = yes;
        self
    }

    /// Replace the backend factory (tests inject fakes).
    pub fn backend_factory(mut self, f: Arc<dyn BackendFactory>) -> Self {
        self.factory = f;
        self
    }

    /// Replace the build runner (tests inject fakes).
    pub fn build_runner(mut self, r: Arc<dyn BuildRunner>) -> Self {
        self.runner = r;
        self
    }

    /// Replace (or with `None`, disable) the per-session stream mount.
    pub fn stream_factory(mut self, s: Option<StreamMountFactory>) -> Self {
        self.stream = s;
        self
    }

    /// Validate the configuration, prepare `data_dir` and build the app.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when no tokens are configured and `insecure_dev` is off, or when the
    /// config is invalid; [`Error::Io`] when `data_dir` cannot be prepared.
    pub fn build(self) -> macbox_core::Result<App> {
        self.cfg.validate()?;
        if self.tokens.is_empty() && !self.insecure_dev {
            return Err(Error::Config(
                "no API tokens configured: set MACBOXD_TOKENS_FILE or MACBOXD_TOKEN (or pass --insecure-dev for local testing)"
                    .into(),
            ));
        }
        let sessions_dir = self.cfg.data_dir.join("sessions");
        // Sessions do not survive a restart: clear directories left by a previous process.
        if sessions_dir.is_dir() {
            for entry in std::fs::read_dir(&sessions_dir)?.flatten() {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
        std::fs::create_dir_all(&sessions_dir)?;
        let cfg = Arc::new(self.cfg);
        let metrics = Arc::new(Metrics::default());
        let sessions = Arc::new(SessionManager::new(
            cfg.clone(),
            self.factory,
            self.stream,
            metrics.clone(),
        ));
        let builds = BuildManager::new(
            Arc::new(cfg.macbox.clone()),
            cfg.allowed_build_roots.clone(),
            cfg.limits.max_concurrent_builds,
            cfg.limits.max_retained_builds,
            self.runner,
        );
        let state = Arc::new(Shared {
            cfg,
            tokens: self.tokens,
            insecure_dev: self.insecure_dev,
            sessions,
            builds,
            metrics,
            shutting_down: AtomicBool::new(false),
        });
        let (reaper_stop, _) = tokio::sync::watch::channel(false);
        Ok(App {
            state,
            reaper_stop,
            reaper: Mutex::new(None),
        })
    }
}

impl App {
    /// Start configuring an app.
    pub fn builder(cfg: ServerConfig, tokens: TokenStore) -> AppBuilder {
        AppBuilder {
            cfg,
            tokens,
            insecure_dev: false,
            factory: Arc::new(RealBackendFactory),
            runner: Arc::new(RealBuildRunner),
            stream: crate::stream::default_stream_factory(),
        }
    }

    /// The shared state.
    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// The axum router serving the whole API.
    pub fn router(&self) -> Router {
        router(self.state.clone())
    }

    /// Start the idle-session reaper (no-op if already running or disabled).
    pub fn start_reaper(&self) {
        if self.state.cfg.limits.idle_timeout().is_none() {
            return;
        }
        if let Ok(mut slot) = self.reaper.lock() {
            if slot.is_none() {
                *slot = Some(
                    self.state
                        .sessions
                        .spawn_reaper(self.reaper_stop.subscribe()),
                );
            }
        }
    }

    /// Mark the daemon as shutting down (`/readyz` turns 503).
    pub fn begin_shutdown(&self) {
        self.state.shutting_down.store(true, Ordering::SeqCst);
    }

    /// Stop the reaper, abort builds and shut every session down.
    pub async fn shutdown(&self) {
        self.begin_shutdown();
        let _ = self.reaper_stop.send(true);
        let handle = self.reaper.lock().ok().and_then(|mut s| s.take());
        if let Some(h) = handle {
            if tokio::time::timeout(Duration::from_secs(5), h)
                .await
                .is_err()
            {
                tracing::warn!("reaper did not stop in time");
            }
        }
        self.state.builds.abort_all();
        self.state.sessions.shutdown_all().await;
    }
}

/// Build the router for `state`.
pub fn router(state: AppState) -> Router {
    let limits = &state.cfg.limits;
    let upload_limit = usize::try_from(limits.max_upload_bytes).unwrap_or(usize::MAX);
    let auth_layer = from_fn_with_state(state.clone(), auth);

    let v1 = Router::new()
        .route("/v1/sessions", post(create_session).get(list_sessions))
        .route("/v1/sessions/{id}", get(get_session).delete(delete_session))
        .route("/v1/sessions/{id}/boot", post(boot))
        .route("/v1/sessions/{id}/shutdown", post(shutdown_device))
        .route("/v1/sessions/{id}/status", get(status))
        .route(
            "/v1/sessions/{id}/install",
            post(install).layer(DefaultBodyLimit::max(upload_limit)),
        )
        .route("/v1/sessions/{id}/launch", post(launch))
        .route("/v1/sessions/{id}/terminate", post(terminate))
        .route("/v1/sessions/{id}/screenshot", get(screenshot))
        .route("/v1/sessions/{id}/tap", post(tap))
        .route("/v1/sessions/{id}/swipe", post(swipe))
        .route("/v1/sessions/{id}/type", post(type_text))
        .route("/v1/sessions/{id}/button", post(button))
        .route("/v1/sessions/{id}/ui-tree", get(ui_tree))
        .route("/v1/sessions/{id}/logs", get(logs))
        .route("/v1/sessions/{id}/stream", any(stream_proxy))
        .route("/v1/sessions/{id}/stream/", any(stream_proxy))
        .route("/v1/sessions/{id}/stream/{*rest}", any(stream_proxy))
        .route("/v1/builds", post(submit_build).get(list_builds))
        .route("/v1/builds/{id}", get(get_build))
        .route_layer(auth_layer.clone());

    let mut metrics = Router::new().route("/metrics", get(metrics_handler));
    if !state.cfg.public_metrics {
        metrics = metrics.route_layer(auth_layer);
    }

    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .merge(metrics)
        .merge(v1)
        .fallback(fallback)
        .layer(DefaultBodyLimit::max(limits.max_json_bytes))
        .layer(from_fn_with_state(state.clone(), observe))
        .with_state(state)
}

// ------------------------------------------------------------------------------------ middleware

fn valid_request_id(v: &HeaderValue) -> Option<String> {
    let s = v.to_str().ok()?;
    (!s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c)))
    .then(|| s.to_string())
}

fn is_stream_route(route: &str) -> bool {
    route.starts_with("/v1/sessions/{id}/stream")
}

fn timeout_for(cfg: &ServerConfig, method: &Method, route: &str) -> Option<Duration> {
    if is_stream_route(route) {
        return None;
    }
    let long = matches!(
        (method.as_str(), route),
        ("POST", "/v1/sessions")
            | ("DELETE", "/v1/sessions/{id}")
            | ("POST", "/v1/sessions/{id}/boot")
            | ("POST", "/v1/sessions/{id}/install")
            | ("POST", "/v1/sessions/{id}/shutdown")
    );
    Some(Duration::from_secs(if long {
        cfg.limits.long_request_timeout_secs
    } else {
        cfg.limits.request_timeout_secs
    }))
}

/// Request id, task-local id scope, per-class timeout, JSON error envelope, access log and
/// metrics. Logs the path only: query strings may carry `access_token`.
async fn observe(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let start = tokio::time::Instant::now();
    let rid = req
        .headers()
        .get("x-request-id")
        .and_then(valid_request_id)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    if let Ok(v) = HeaderValue::from_str(&rid) {
        req.headers_mut().insert("x-request-id", v);
    }
    let method = req.method().clone();
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(|m| m.as_str().to_string());
    let route_label = route.clone().unwrap_or_else(|| "unmatched".to_string());
    let path = req.uri().path().to_string();
    let limit = timeout_for(&st.cfg, &method, &route_label);

    let mut resp = REQUEST_ID
        .scope(rid.clone(), async move {
            let resp = match limit {
                Some(t) => match tokio::time::timeout(t, next.run(req)).await {
                    Ok(r) => r,
                    Err(_) => ApiError::timeout("the request").into_response(),
                },
                None => next.run(req).await,
            };
            envelope(resp).await
        })
        .await;
    if let Ok(v) = HeaderValue::from_str(&rid) {
        resp.headers_mut().insert("x-request-id", v);
    }
    let status = resp.status().as_u16();
    let elapsed = start.elapsed();
    st.metrics
        .observe_request(method.as_str(), &route_label, status, elapsed);
    let owner = resp
        .extensions()
        .get::<Principal>()
        .map(|p| p.owner.clone())
        .unwrap_or_default();
    let latency_ms = elapsed.as_secs_f64() * 1000.0;
    if status >= 500 {
        tracing::warn!(request_id = %rid, %method, route = %route_label, %path, status, latency_ms, owner, "request");
    } else {
        tracing::info!(request_id = %rid, %method, route = %route_label, %path, status, latency_ms, owner, "request");
    }
    resp
}

fn kind_for_status(s: StatusCode) -> &'static str {
    match s.as_u16() {
        400 => "bad_request",
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not_found",
        405 => "method_not_allowed",
        408 => "timeout",
        409 => "conflict",
        413 => "payload_too_large",
        415 => "unsupported_media_type",
        422 => "bad_request",
        429 => "limit_exceeded",
        501 => "unsupported",
        503 => "unavailable",
        504 => "timeout",
        _ if s.is_server_error() => "internal",
        _ => "http_error",
    }
}

/// Re-wrap error responses that axum produced itself (rejections, 405, ...) as JSON
/// envelopes. Responses that are already JSON are left alone.
async fn envelope(resp: Response) -> Response {
    let status = resp.status();
    if status.as_u16() < 400 || resp.extensions().get::<Enveloped>().is_some() {
        return resp;
    }
    let is_json = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("application/json"));
    if is_json {
        return resp;
    }
    let (parts, body) = resp.into_parts();
    let text = axum::body::to_bytes(body, 4096)
        .await
        .map(|b| String::from_utf8_lossy(&b).trim().to_string())
        .unwrap_or_default();
    let message = if text.is_empty() {
        status.canonical_reason().unwrap_or("error").to_string()
    } else {
        text
    };
    let mut out = ApiError::new(status, kind_for_status(status), message).into_response();
    for name in [header::ALLOW, header::RETRY_AFTER, header::WWW_AUTHENTICATE] {
        if let Some(v) = parts.headers.get(&name) {
            out.headers_mut().insert(name, v.clone());
        }
    }
    out
}

/// `["v1","sessions",id,"stream",...]` => Some(id).
fn stream_session_id(path: &str) -> Option<&str> {
    let mut it = path.trim_start_matches('/').split('/');
    match (it.next(), it.next(), it.next(), it.next()) {
        (Some("v1"), Some("sessions"), Some(id), Some("stream")) if !id.is_empty() => Some(id),
        _ => None,
    }
}

fn query_param<'a>(uri: &'a Uri, name: &str) -> Option<&'a str> {
    uri.query()?.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (k == name && !v.is_empty()).then_some(v)
    })
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|line| {
            line.split(';').find_map(|kv| {
                let (k, v) = kv.trim().split_once('=')?;
                (k == name && !v.is_empty()).then_some(v)
            })
        })
}

fn cookie_safe(token: &str) -> bool {
    token
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_.~+/=".contains(c))
}

/// Authenticate the request (`Authorization: Bearer`, or for stream routes only an
/// `access_token` query parameter / `macboxd_token` cookie so browsers can open the viewer).
async fn auth(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let mut set_cookie = None;
    let principal = if st.tokens.is_empty() && st.insecure_dev {
        Some(Principal {
            owner: "insecure-dev".into(),
        })
    } else if let Some(h) = req.headers().get(header::AUTHORIZATION) {
        h.to_str()
            .ok()
            .and_then(bearer)
            .and_then(|t| st.tokens.verify(t))
    } else if let Some(id) = stream_session_id(req.uri().path()) {
        if let Some(tok) = query_param(req.uri(), "access_token") {
            let p = st.tokens.verify(tok);
            if p.is_some() && cookie_safe(tok) {
                set_cookie = HeaderValue::from_str(&format!(
                    "{STREAM_COOKIE}={tok}; Path=/v1/sessions/{id}/stream; HttpOnly; SameSite=Strict"
                ))
                .ok();
            }
            p
        } else {
            cookie(req.headers(), STREAM_COOKIE).and_then(|t| st.tokens.verify(t))
        }
    } else {
        None
    };
    let Some(principal) = principal else {
        return ApiError::unauthorized().into_response();
    };
    req.extensions_mut().insert(principal.clone());
    let mut resp = next.run(req).await;
    if let Some(c) = set_cookie {
        resp.headers_mut().append(header::SET_COOKIE, c);
    }
    resp.extensions_mut().insert(principal);
    resp
}

// ------------------------------------------------------------------------------------ helpers

/// A JSON body extractor whose failures use the API error envelope. An empty body is read as
/// `{}` so endpoints whose fields are all optional accept no body.
pub struct JsonBody<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for JsonBody<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, ApiError> {
        let bytes = Bytes::from_request(req, state).await.map_err(|e| {
            if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                ApiError::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "payload_too_large",
                    e.body_text(),
                )
            } else {
                ApiError::bad_request(e.body_text())
            }
        })?;
        parse_json_body(&bytes).map(JsonBody)
    }
}

/// Parse a JSON request body; an empty (all-whitespace) body is read as `{}`.
fn parse_json_body<T: DeserializeOwned>(bytes: &[u8]) -> ApiResult<T> {
    let slice: &[u8] = if bytes.iter().all(u8::is_ascii_whitespace) {
        b"{}"
    } else {
        bytes
    };
    serde_json::from_slice(slice)
        .map_err(|e| ApiError::bad_request(format!("invalid JSON body: {e}")))
}

/// Read a whole request body, failing with 413 as soon as it exceeds `limit` bytes (checked
/// against `Content-Length` first, then while streaming, so nothing larger is buffered).
async fn read_capped(req: Request, limit: usize) -> ApiResult<Bytes> {
    let too_large = || ApiError::payload_too_large(limit as u64);
    if let Some(len) = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
    {
        if len > limit as u64 {
            return Err(too_large());
        }
    }
    let mut stream = req.into_body().into_data_stream();
    let mut buf = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| ApiError::bad_request(format!("body interrupted: {e}")))?;
        if buf.len() + chunk.len() > limit {
            return Err(too_large());
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(Bytes::from(buf))
}

/// Run a device operation of session `s` with a time limit. The operation is cancelled (and
/// 409 returned) if the session starts closing meanwhile, so teardown never races it.
async fn bounded<T>(
    s: &Session,
    what: &str,
    limit: Duration,
    fut: impl Future<Output = macbox_core::Result<T>>,
) -> ApiResult<T> {
    match s.until_closed(tokio::time::timeout(limit, fut)).await? {
        Ok(r) => r.map_err(|e| {
            tracing::warn!(op = what, error = %e, "device operation failed");
            ApiError::from(e)
        }),
        Err(_) => Err(ApiError::from(Error::Timeout(limit, what.to_string()))),
    }
}

/// Look up `id` for `p` and mark it busy for the rest of the request (atomically; see
/// [`SessionManager::acquire`]).
fn session(st: &AppState, p: &Principal, id: &str) -> ApiResult<(Arc<Session>, ActivityGuard)> {
    st.sessions
        .acquire(id, &p.owner)
        .ok_or_else(|| ApiError::not_found(format!("no session '{id}'")))
}

/// Time allowed for `POST .../boot`: the configured vphone boot timeout (at least 60 s) plus
/// two minutes for QEMU start and restore. Saturates instead of overflowing.
pub fn boot_request_limit(boot_timeout_secs: u64) -> Duration {
    Duration::from_secs(boot_timeout_secs.max(60).saturating_add(120))
}

fn ok() -> Json<Value> {
    Json(json!({ "ok": true }))
}

// ------------------------------------------------------------------------------------ ops

async fn healthz() -> Json<Value> {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

async fn readyz(State(st): State<AppState>) -> Response {
    if st.shutting_down.load(Ordering::SeqCst) {
        return ApiError::unavailable("shutting down").into_response();
    }
    if !st.cfg.data_dir.join("sessions").is_dir() {
        return ApiError::unavailable("data_dir is not available").into_response();
    }
    Json(json!({ "status": "ready", "sessions": st.sessions.len() })).into_response()
}

async fn metrics_handler(State(st): State<AppState>) -> Response {
    let body = st
        .metrics
        .render(&st.sessions.counts_by_backend(), &st.builds.counts());
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
        .into_response()
}

async fn fallback(method: Method, uri: Uri) -> ApiError {
    ApiError::not_found(format!("no route for {method} {}", uri.path()))
}

// ------------------------------------------------------------------------------------ sessions

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateSession {
    backend: String,
    #[serde(default)]
    config: Value,
}

async fn create_session(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    JsonBody(body): JsonBody<CreateSession>,
) -> ApiResult<Response> {
    let kind: BackendKind = body.backend.parse()?;
    let s = st.sessions.create(&p.owner, kind, &body.config).await?;
    Ok((StatusCode::CREATED, Json(s.view())).into_response())
}

async fn list_sessions(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
) -> Json<Value> {
    let list: Vec<Value> = st
        .sessions
        .list(&p.owner)
        .iter()
        .map(|s| s.view())
        .collect();
    Json(json!({ "sessions": list }))
}

async fn get_session(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let s = st
        .sessions
        .get(&id, &p.owner)
        .ok_or_else(|| ApiError::not_found(format!("no session '{id}'")))?;
    Ok(Json(s.view()))
}

async fn delete_session(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let r = st.sessions.remove(&id, &p.owner).await?;
    let shutdown = match r {
        Ok(()) => json!({ "ok": true }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    };
    Ok(Json(
        json!({ "id": id, "deleted": true, "shutdown": shutdown }),
    ))
}

// ------------------------------------------------------------------------------------ device

async fn boot(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let limit = boot_request_limit(s.config.vphone.boot_timeout_secs);
    bounded(&s, "boot", limit, s.backend.boot()).await?;
    let status = bounded(&s, "status", OP_TIMEOUT, s.backend.status()).await?;
    Ok(Json(json!({ "ok": true, "status": status })))
}

async fn shutdown_device(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    bounded(&s, "shutdown", OP_TIMEOUT, s.backend.shutdown()).await?;
    Ok(ok())
}

async fn status(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let status = bounded(&s, "status", OP_TIMEOUT, s.backend.status()).await?;
    Ok(Json(
        serde_json::to_value(status).map_err(|e| ApiError::internal(e.to_string()))?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BundleBody {
    bundle_id: String,
}

async fn launch(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    JsonBody(b): JsonBody<BundleBody>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let bid = non_empty("bundle_id", &b.bundle_id)?;
    bounded(&s, "launch", OP_TIMEOUT, s.backend.launch(bid)).await?;
    Ok(Json(json!({ "ok": true, "bundle_id": bid })))
}

async fn terminate(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    JsonBody(b): JsonBody<BundleBody>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let bid = non_empty("bundle_id", &b.bundle_id)?;
    bounded(&s, "terminate", OP_TIMEOUT, s.backend.terminate(bid)).await?;
    Ok(Json(json!({ "ok": true, "bundle_id": bid })))
}

async fn screenshot(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let (s, _g) = session(&st, &p, &id)?;
    let shot = bounded(&s, "screenshot", OP_TIMEOUT, s.backend.screenshot()).await?;
    if shot.data.is_empty() {
        return Err(ApiError::from(Error::protocol(
            "backend returned an empty screenshot",
        )));
    }
    let num = |n: u32| HeaderValue::from(n);
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(shot.format.mime()),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                header::HeaderName::from_static("x-image-width"),
                num(shot.width),
            ),
            (
                header::HeaderName::from_static("x-image-height"),
                num(shot.height),
            ),
        ],
        shot.data,
    )
        .into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TapBody {
    x: f64,
    y: f64,
}

async fn tap(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    JsonBody(b): JsonBody<TapBody>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let at = Point {
        x: check_coord("x", b.x)?,
        y: check_coord("y", b.y)?,
    };
    bounded(&s, "tap", OP_TIMEOUT, s.backend.tap(at)).await?;
    Ok(ok())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SwipeBody {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    #[serde(default)]
    duration: Option<f64>,
}

async fn swipe(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    JsonBody(b): JsonBody<SwipeBody>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let from = Point {
        x: check_coord("x1", b.x1)?,
        y: check_coord("y1", b.y1)?,
    };
    let to = Point {
        x: check_coord("x2", b.x2)?,
        y: check_coord("y2", b.y2)?,
    };
    let duration = b.duration.unwrap_or(macbox_mcp::DEFAULT_SWIPE_SECONDS);
    if !duration.is_finite() || duration <= 0.0 || duration > 60.0 {
        return Err(ApiError::from(Error::Config(format!(
            "duration must be between 0 and 60 seconds (got {duration})"
        ))));
    }
    let limit = OP_TIMEOUT + Duration::from_secs_f64(duration);
    bounded(
        &s,
        "swipe",
        limit,
        s.backend.swipe(Swipe { from, to, duration }),
    )
    .await?;
    Ok(ok())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TypeBody {
    text: String,
}

async fn type_text(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    JsonBody(b): JsonBody<TypeBody>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    if b.text.is_empty() {
        return Err(ApiError::from(Error::Config(
            "`text` must not be empty".into(),
        )));
    }
    if b.text.chars().count() > MAX_TYPE_CHARS {
        return Err(ApiError::from(Error::Config(format!(
            "`text` exceeds {MAX_TYPE_CHARS} characters"
        ))));
    }
    bounded(&s, "type_text", OP_TIMEOUT, s.backend.type_text(&b.text)).await?;
    Ok(Json(json!({ "ok": true, "chars": b.text.chars().count() })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ButtonBody {
    name: String,
}

async fn button(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    JsonBody(b): JsonBody<ButtonBody>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let name = non_empty("name", &b.name)?;
    bounded(&s, "press_button", OP_TIMEOUT, s.backend.press_button(name)).await?;
    Ok(ok())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiTreeQuery {
    depth: Option<u32>,
    raw: Option<bool>,
}

async fn ui_tree(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    Query(q): Query<UiTreeQuery>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let tree = bounded(&s, "ui_tree", OP_TIMEOUT, s.backend.ui_tree()).await?;
    if q.raw.unwrap_or(false) {
        return Ok(Json(json!({ "total": tree.count(), "tree": tree })));
    }
    let depth = q.depth.unwrap_or(DEFAULT_UI_DEPTH).min(MAX_UI_DEPTH) as usize;
    let (pruned, stats) = prune_tree(&tree, depth);
    Ok(Json(json!({
        "total": tree.count(),
        "shown": stats.shown,
        "truncated": stats.truncated,
        "hidden": stats.hidden,
        "depth": depth,
        "tree": pruned,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LogsQuery {
    process: Option<String>,
    seconds: Option<f64>,
    limit: Option<u32>,
}

async fn logs(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    Query(q): Query<LogsQuery>,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let seconds = q.seconds.unwrap_or(LogQuery::default().seconds);
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err(ApiError::from(Error::Config(format!(
            "seconds must be a positive number (got {seconds})"
        ))));
    }
    let seconds = seconds.min(60.0);
    let limit = q.limit.unwrap_or(DEFAULT_LOG_LIMIT).clamp(1, MAX_LOG_LIMIT) as usize;
    let process = q
        .process
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let query = LogQuery {
        process,
        seconds,
        limit,
    };
    let lines = bounded(
        &s,
        "logs",
        OP_TIMEOUT + Duration::from_secs_f64(seconds),
        s.backend.logs(&query),
    )
    .await?;
    let start = lines.len().saturating_sub(limit);
    let lines = &lines[start..];
    Ok(Json(
        json!({ "count": lines.len(), "seconds": seconds, "lines": lines }),
    ))
}

// ------------------------------------------------------------------------------------ install

/// Reduce an uploaded file name to a safe basename: path components are dropped, characters
/// outside `[A-Za-z0-9._-]` become `_`, leading dots are stripped and the length is capped.
pub fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_start_matches('.');
    let mut out: String = trimmed.chars().take(128).collect();
    if out.is_empty() || out.chars().all(|c| c == '_') {
        out = "upload.ipa".to_string();
    }
    out
}

/// Streams an upload to `<dir>/.<uuid>.part`, enforcing `limit`, then renames it into place.
/// The temp file is deleted if the upload does not complete.
struct Upload {
    file: Option<tokio::fs::File>,
    tmp: PathBuf,
    written: u64,
    limit: u64,
}

impl Upload {
    async fn create(dir: &FsPath, limit: u64) -> ApiResult<Self> {
        let tmp = dir.join(format!(".{}.part", uuid::Uuid::new_v4()));
        let file = tokio::fs::File::create(&tmp)
            .await
            .map_err(|e| ApiError::internal(format!("cannot create upload file: {e}")))?;
        Ok(Upload {
            file: Some(file),
            tmp,
            written: 0,
            limit,
        })
    }

    async fn write(&mut self, chunk: &[u8]) -> ApiResult<()> {
        self.written += chunk.len() as u64;
        if self.written > self.limit {
            return Err(ApiError::payload_too_large(self.limit));
        }
        let f = self
            .file
            .as_mut()
            .ok_or_else(|| ApiError::internal("upload already finished"))?;
        f.write_all(chunk)
            .await
            .map_err(|e| ApiError::internal(format!("upload write failed: {e}")))
    }

    async fn finish(mut self, dest: &FsPath) -> ApiResult<u64> {
        if self.written == 0 {
            return Err(ApiError::bad_request("the uploaded file is empty"));
        }
        let mut f = self
            .file
            .take()
            .ok_or_else(|| ApiError::internal("upload already finished"))?;
        f.flush()
            .await
            .map_err(|e| ApiError::internal(format!("upload flush failed: {e}")))?;
        drop(f);
        tokio::fs::rename(&self.tmp, dest)
            .await
            .map_err(|e| ApiError::internal(format!("cannot store upload: {e}")))?;
        self.tmp = PathBuf::new();
        Ok(self.written)
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        if !self.tmp.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.tmp);
        }
    }
}

fn multipart_err(e: axum::extract::multipart::MultipartError, limit: u64) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::payload_too_large(limit)
    } else {
        ApiError::bad_request(format!("invalid multipart body: {}", e.body_text()))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallJson {
    build_id: String,
}

#[derive(Deserialize)]
struct InstallQuery {
    filename: Option<String>,
}

/// Receive the artifact (multipart, raw body or a finished build id) and return it.
async fn receive_artifact(
    st: &AppState,
    p: &Principal,
    s: &Session,
    req: Request,
) -> ApiResult<(Artifact, Value)> {
    let limit = st.cfg.limits.max_upload_bytes;
    let ct = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ct.starts_with("application/json") {
        // The route's body limit is the (large) upload limit; a JSON body only names a build,
        // so it is read under the JSON limit instead.
        let bytes = read_capped(req, st.cfg.limits.max_json_bytes).await?;
        let b: InstallJson = parse_json_body(&bytes)?;
        let job = st
            .builds
            .get(&b.build_id, &p.owner)
            .ok_or_else(|| ApiError::not_found(format!("no build '{}'", b.build_id)))?;
        let artifact = match (job.state, job.artifact) {
            (BuildState::Succeeded, Some(a)) => a,
            (state, _) => {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "conflict",
                    format!("build is {}, not succeeded", state.as_str()),
                ))
            }
        };
        let info = json!({ "source": "build", "build_id": b.build_id });
        return Ok((artifact, info));
    }
    if let Some(len) = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
    {
        if len > limit {
            return Err(ApiError::payload_too_large(limit));
        }
    }
    let uploads = s.dir.join("uploads");
    let (name, bytes) = if ct.starts_with("multipart/form-data") {
        let mut mp = Multipart::from_request(req, &())
            .await
            .map_err(|e| ApiError::bad_request(e.body_text()))?;
        let mut stored = None;
        while let Some(mut field) = mp.next_field().await.map_err(|e| multipart_err(e, limit))? {
            if field.file_name().is_none() && field.name() != Some("file") {
                continue;
            }
            let name = sanitize_filename(field.file_name().unwrap_or("upload.ipa"));
            let mut up = Upload::create(&uploads, limit).await?;
            while let Some(chunk) = field.chunk().await.map_err(|e| multipart_err(e, limit))? {
                up.write(&chunk).await?;
            }
            let n = up.finish(&uploads.join(&name)).await?;
            stored = Some((name, n));
            break;
        }
        stored.ok_or_else(|| {
            ApiError::bad_request("multipart body has no file field (use name=\"file\")")
        })?
    } else {
        let q: Option<String> = Query::<InstallQuery>::try_from_uri(req.uri())
            .ok()
            .and_then(|q| q.0.filename);
        let h = req
            .headers()
            .get("x-filename")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let name = sanitize_filename(q.or(h).as_deref().unwrap_or("upload.ipa"));
        let mut up = Upload::create(&uploads, limit).await?;
        let mut stream = req.into_body().into_data_stream();
        while let Some(chunk) = stream.next().await {
            let chunk =
                chunk.map_err(|e| ApiError::bad_request(format!("upload interrupted: {e}")))?;
            up.write(&chunk).await?;
        }
        let n = up.finish(&uploads.join(&name)).await?;
        (name, n)
    };
    let path = uploads.join(&name);
    let platform = match infer_platform(&path) {
        Some(p) => p,
        None => bounded(s, "status", OP_TIMEOUT, s.backend.status())
            .await
            .map(|st| st.platform)
            .unwrap_or(Platform::Ios),
    };
    let artifact = Artifact {
        path,
        platform,
        bundle_id: None,
        signed: false,
    };
    Ok((
        artifact,
        json!({ "source": "upload", "file": name, "bytes": bytes }),
    ))
}

async fn install(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    req: Request,
) -> ApiResult<Json<Value>> {
    let (s, _g) = session(&st, &p, &id)?;
    let (artifact, mut info) = s.until_closed(receive_artifact(&st, &p, &s, req)).await??;
    bounded(&s, "install", INSTALL_TIMEOUT, s.backend.install(&artifact)).await?;
    info["platform"] = json!(artifact.platform);
    info["bundle_id"] = json!(artifact.bundle_id);
    Ok(Json(json!({ "ok": true, "installed": info })))
}

// ------------------------------------------------------------------------------------ stream

fn strip_access_token(query: Option<&str>) -> String {
    let kept: Vec<&str> = query
        .unwrap_or("")
        .split('&')
        .filter(|kv| !kv.is_empty() && kv.split('=').next() != Some("access_token"))
        .collect();
    if kept.is_empty() {
        String::new()
    } else {
        format!("?{}", kept.join("&"))
    }
}

async fn stream_proxy(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(params): Path<HashMap<String, String>>,
    mut req: Request,
) -> ApiResult<Response> {
    let id = params.get("id").cloned().unwrap_or_default();
    let s = st
        .sessions
        .get(&id, &p.owner)
        .ok_or_else(|| ApiError::not_found(format!("no session '{id}'")))?;
    s.touch();
    let Some(router) = s.stream.clone() else {
        return Err(ApiError::new(
            StatusCode::NOT_IMPLEMENTED,
            "unsupported",
            "streaming is not enabled in this build",
        ));
    };
    let prefix = format!("/v1/sessions/{id}/stream");
    let path = req.uri().path().to_string();
    let rest = path.strip_prefix(&prefix).unwrap_or("/");
    let query = strip_access_token(req.uri().query());
    if rest.is_empty() {
        // The viewer resolves `ws` / `frame` relative to its own URL: it needs the slash.
        let to = format!("{prefix}/{query}");
        let loc =
            HeaderValue::from_str(&to).map_err(|_| ApiError::bad_request("bad stream path"))?;
        return Ok((StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, loc)]).into_response());
    }
    let uri: Uri = format!("{rest}{query}")
        .parse()
        .map_err(|_| ApiError::bad_request("bad stream path"))?;
    *req.uri_mut() = uri;
    let resp = match router.oneshot(req).await {
        Ok(r) => r,
        Err(never) => match never {},
    };
    Ok(resp)
}

// ------------------------------------------------------------------------------------ builds

async fn submit_build(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    JsonBody(b): JsonBody<BuildSubmit>,
) -> ApiResult<Response> {
    let job = st.builds.submit(&p.owner, b)?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "id": job.id, "state": job.state })),
    )
        .into_response())
}

async fn get_build(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let job = st
        .builds
        .get(&id, &p.owner)
        .ok_or_else(|| ApiError::not_found(format!("no build '{id}'")))?;
    Ok(Json(
        serde_json::to_value(job).map_err(|e| ApiError::internal(e.to_string()))?,
    ))
}

async fn list_builds(
    State(st): State<AppState>,
    Extension(p): Extension<Principal>,
) -> ApiResult<Json<Value>> {
    let jobs = serde_json::to_value(st.builds.list(&p.owner))
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(json!({ "builds": jobs })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("C:\\x\\My App.ipa"), "My_App.ipa");
        assert_eq!(sanitize_filename("..."), "upload.ipa");
        assert_eq!(sanitize_filename(".hidden.ipa"), "hidden.ipa");
        assert_eq!(sanitize_filename(""), "upload.ipa");
        assert_eq!(sanitize_filename("a/"), "upload.ipa");
        assert_eq!(sanitize_filename(&"x".repeat(500)).len(), 128);
        assert_eq!(sanitize_filename("ü.ipa"), "_.ipa");
    }

    #[test]
    fn stream_helpers() {
        assert_eq!(stream_session_id("/v1/sessions/abc/stream/ws"), Some("abc"));
        assert_eq!(stream_session_id("/v1/sessions/abc/stream"), Some("abc"));
        assert_eq!(stream_session_id("/v1/sessions/abc/tap"), None);
        assert_eq!(
            strip_access_token(Some("access_token=x&scale=3")),
            "?scale=3"
        );
        assert_eq!(strip_access_token(Some("access_token=x")), "");
        assert_eq!(strip_access_token(None), "");
        let uri: Uri = "/x?a=1&access_token=tok".parse().unwrap();
        assert_eq!(query_param(&uri, "access_token"), Some("tok"));
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("a=b; macboxd_token=tt"),
        );
        assert_eq!(cookie(&h, STREAM_COOKIE), Some("tt"));
        assert!(valid_request_id(&HeaderValue::from_static("abc-123")).is_some());
        assert!(valid_request_id(&HeaderValue::from_static("a b")).is_none());
    }

    #[test]
    fn boot_limit_saturates() {
        assert_eq!(boot_request_limit(0), Duration::from_secs(180));
        assert_eq!(boot_request_limit(1800), Duration::from_secs(1920));
        assert_eq!(boot_request_limit(u64::MAX), Duration::from_secs(u64::MAX));
    }

    #[test]
    fn timeouts() {
        let cfg = ServerConfig::default();
        assert_eq!(
            timeout_for(&cfg, &Method::GET, "/v1/sessions/{id}/stream/{*rest}"),
            None
        );
        assert_eq!(
            timeout_for(&cfg, &Method::POST, "/v1/sessions/{id}/boot"),
            Some(Duration::from_secs(cfg.limits.long_request_timeout_secs))
        );
        assert_eq!(
            timeout_for(&cfg, &Method::POST, "/v1/sessions/{id}/tap"),
            Some(Duration::from_secs(cfg.limits.request_timeout_secs))
        );
    }
}
