//! macbox-wda: an async client for [appium/WebDriverAgent] (WDA).
//!
//! WDA is an XCUITest bundle that serves a W3C-WebDriver-style JSON API (default port 8100).
//! Every reply is the envelope `{"sessionId": <id|null>, "value": ...}`; errors use a non-2xx
//! HTTP status with `value = {"error", "message", "traceback"}`. See
//! `docs/research/webdriveragent.md` and `docs/research/critic.md` for the protocol notes this
//! client is built from.
//!
//! Routes used (session routes are prefixed with `/session/{sid}`):
//!
//! | operation      | route                                         | session |
//! |----------------|-----------------------------------------------|---------|
//! | status         | `GET /status`                                 | no      |
//! | screenshot     | `GET /screenshot` (base64 PNG in `value`)      | no      |
//! | ui_tree        | `GET /source?format=json`                     | no      |
//! | tap            | `POST /wda/tap` `{x,y}`                        | yes     |
//! | swipe          | `POST /actions` (W3C pointer actions)          | yes     |
//! | type_text      | `POST /wda/keys` `{"value":[text]}`            | yes     |
//! | press_button   | `POST /wda/pressButton` `{"name"}`             | yes     |
//! | power          | `GET /wda/locked`, `POST /wda/lock`/`unlock`   | no      |
//! | launch_app     | `POST /wda/apps/launch` `{"bundleId"}`         | yes     |
//! | terminate_app  | `POST /wda/apps/terminate` `{"bundleId"}`      | yes     |
//!
//! Every request with a body is sent with a `Content-Length` (WDA rejects chunked bodies with
//! "Transfer-Encoding is not supported"). Requests never go through an HTTP proxy.
//!
//! [appium/WebDriverAgent]: https://github.com/appium/WebDriverAgent

mod button;
mod source;

use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use macbox_core::{Error, Point, Result, Screenshot, Swipe, UiNode};
use reqwest::Method;
use serde_json::{json, Value};
use tokio::sync::Mutex;

pub use button::{map_button, WdaButton};
pub use source::parse_source;

/// Default per-request timeout.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// Default timeout for `POST /session`. Session creation can be silent for minutes on a slow
/// guest (vphone-ios-runner allows 600 s: tests/testapp.mjs:97).
pub const DEFAULT_SESSION_TIMEOUT: Duration = Duration::from_secs(600);
/// WDA's error string for an unknown session id (HTTP 404, FBCommandStatus.m:76).
const INVALID_SESSION: &str = "invalid session id";
/// Interval between `GET /status` polls in [`WdaClient::wait_ready`].
const READY_POLL: Duration = Duration::from_millis(250);

/// Async WebDriverAgent HTTP client.
///
/// Cheap to clone; clones share the HTTP connection pool and the cached session id.
#[derive(Debug, Clone)]
pub struct WdaClient {
    base: String,
    http: reqwest::Client,
    timeout: Duration,
    session_timeout: Duration,
    session: Arc<Mutex<Option<String>>>,
}

/// A failed request: either a WDA error envelope or a transport/decoding error.
#[derive(Debug)]
enum Fault {
    Wda {
        status: u16,
        error: String,
        message: String,
    },
    Other(Error),
}

impl Fault {
    fn is_invalid_session(&self) -> bool {
        matches!(self, Fault::Wda { error, .. } if error == INVALID_SESSION)
    }

    /// For an "invalid session id" fault: could the request have run anyway? WDA answers
    /// "Session does not exist" only when it rejected the request before running it
    /// (admission, FBHTTPServer.m:740-746, or routing, FBRoute.m:155-173). Anything else,
    /// notably "Session X was deleted while this request was still pending"
    /// (FBWebServer.m:180-195), is also sent to requests whose route block was already
    /// executing (FBHTTPServer.m:705-712,775-785), so the action may have happened.
    fn may_have_executed(&self) -> bool {
        match self {
            Fault::Wda { message, .. } => !message
                .to_ascii_lowercase()
                .contains("session does not exist"),
            Fault::Other(_) => true,
        }
    }

    fn into_error(self, method: &Method, path: &str) -> Error {
        match self {
            Fault::Wda {
                status,
                error,
                message,
            } => Error::Protocol(format!(
                "WDA {method} {path}: HTTP {status} {error}: {message}"
            )),
            Fault::Other(e) => e,
        }
    }
}

impl WdaClient {
    /// Create a client for a WDA server, e.g. `"http://127.0.0.1:8100"`. A trailing `/` is ignored.
    pub fn new(base_url: impl Into<String>) -> Self {
        let base = base_url.into().trim_end_matches('/').to_string();
        // Building only fails if the TLS backend cannot initialise; fall back to the default
        // client rather than panicking (WDA is plain HTTP in practice).
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap_or_default();
        WdaClient {
            base,
            http,
            timeout: DEFAULT_TIMEOUT,
            session_timeout: DEFAULT_SESSION_TIMEOUT,
            session: Arc::new(Mutex::new(None)),
        }
    }

    /// Set the per-request timeout (default [`DEFAULT_TIMEOUT`]). Does not affect session creation.
    pub fn with_timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }

    /// Set the timeout for `POST /session` (default [`DEFAULT_SESSION_TIMEOUT`]).
    pub fn with_session_timeout(mut self, t: Duration) -> Self {
        self.session_timeout = t;
        self
    }

    /// The base URL this client talks to (without trailing slash).
    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// The currently cached session id, if any (no network I/O).
    pub async fn cached_session(&self) -> Option<String> {
        self.session.lock().await.clone()
    }

    /// `GET /status`: returns the `value` object (`ready`, `message`, `os`, `ios`, `build`, ...).
    pub async fn status(&self) -> Result<Value> {
        self.call_with_timeout(Method::GET, "/status", None, self.timeout)
            .await
    }

    /// Poll `GET /status` until `value.ready == true` or `timeout` elapses.
    ///
    /// Connection errors and non-ready replies are retried; on deadline returns
    /// [`Error::Timeout`] carrying the last observed problem.
    pub async fn wait_ready(&self, timeout: Duration) -> Result<()> {
        let deadline = Instant::now() + timeout;
        let mut last = String::from("no reply yet");
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::Timeout(
                    timeout,
                    format!("waiting for WDA at {} ({last})", self.base),
                ));
            }
            let per_poll = remaining.min(self.timeout);
            match self
                .call_with_timeout(Method::GET, "/status", None, per_poll)
                .await
            {
                Ok(v) if v.get("ready").and_then(Value::as_bool) == Some(true) => return Ok(()),
                Ok(v) => last = format!("not ready: {v}"),
                Err(e) => last = e.to_string(),
            }
            tracing::trace!(base = %self.base, %last, "WDA not ready");
            let remaining = deadline.saturating_duration_since(Instant::now());
            tokio::time::sleep(READY_POLL.min(remaining)).await;
        }
    }

    /// Return a usable session id, creating one with `POST /session` if needed.
    ///
    /// A cached id is validated with `GET /session/{sid}`; if WDA reports
    /// "invalid session id" a fresh session is created and cached.
    pub async fn ensure_session(&self) -> Result<String> {
        let mut guard = self.session.lock().await;
        if let Some(sid) = guard.clone() {
            let path = format!("/session/{sid}");
            match self.send(Method::GET, &path, None, self.timeout).await {
                Ok(_) => return Ok(sid),
                Err(f) if f.is_invalid_session() => {
                    tracing::debug!(%sid, "cached WDA session is invalid; recreating");
                    *guard = None;
                }
                Err(f) => return Err(f.into_error(&Method::GET, &path)),
            }
        }
        let sid = self.create_session().await?;
        *guard = Some(sid.clone());
        Ok(sid)
    }

    /// Delete the cached session (`DELETE /session/{sid}`), if any. Errors from WDA are ignored
    /// for sessions that no longer exist.
    pub async fn delete_session(&self) -> Result<()> {
        let mut guard = self.session.lock().await;
        if let Some(sid) = guard.take() {
            let path = format!("/session/{sid}");
            match self.send(Method::DELETE, &path, None, self.timeout).await {
                Ok(_) => {}
                Err(f) if f.is_invalid_session() => {}
                Err(f) => return Err(f.into_error(&Method::DELETE, &path)),
            }
        }
        Ok(())
    }

    /// `GET /screenshot` (no session): base64 PNG in `value`, decoded to a [`Screenshot`].
    pub async fn screenshot(&self) -> Result<Screenshot> {
        let v = self.call(Method::GET, "/screenshot", None).await?;
        let b64 = v.as_str().ok_or_else(|| {
            Error::protocol(format!(
                "WDA GET /screenshot: value is not a string: {}",
                short(&v)
            ))
        })?;
        let cleaned: String = b64.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let data = base64::engine::general_purpose::STANDARD
            .decode(cleaned.as_bytes())
            .map_err(|e| Error::protocol(format!("WDA GET /screenshot: invalid base64: {e}")))?;
        if data.is_empty() {
            return Err(Error::protocol("WDA GET /screenshot: empty image"));
        }
        Ok(Screenshot::from_bytes(data))
    }

    /// Tap at a point (device points): `POST /session/{sid}/wda/tap` with `{"x","y"}`.
    pub async fn tap(&self, at: Point) -> Result<()> {
        check_point(at)?;
        self.session_call(
            Method::POST,
            "/wda/tap",
            json!({"x": at.x, "y": at.y}),
            false,
        )
        .await
        .map(drop)
    }

    /// Swipe from `s.from` to `s.to` over `s.duration` seconds.
    ///
    /// Uses W3C pointer actions (`POST /session/{sid}/actions`, FBTouchActionCommands.m) rather
    /// than `/wda/dragfromtoforduration`, because the latter's `duration` is a press-and-hold
    /// time *before* the drag (FBElementCommands.m:449-478), which turns slow swipes into
    /// long-press drags. Here the movement itself takes `duration` (converted to milliseconds).
    pub async fn swipe(&self, s: Swipe) -> Result<()> {
        check_point(s.from)?;
        check_point(s.to)?;
        self.session_call(Method::POST, "/actions", swipe_actions(&s), false)
            .await
            .map(drop)
    }

    /// Type text into the focused element: `POST /session/{sid}/wda/keys` with `{"value":[text]}`.
    /// An empty string is a no-op.
    pub async fn type_text(&self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        self.session_call(Method::POST, "/wda/keys", json!({"value": [text]}), false)
            .await
            .map(drop)
    }

    /// Press a hardware button by macbox name (`home`, `power`, `volume-up`, `volume-down`);
    /// see [`map_button`]. `power` toggles the lock state since WDA has no power button.
    pub async fn press_button(&self, name: &str) -> Result<()> {
        match map_button(name)? {
            WdaButton::Press(wda_name) => self
                .session_call(
                    Method::POST,
                    "/wda/pressButton",
                    json!({"name": wda_name}),
                    false,
                )
                .await
                .map(drop),
            WdaButton::PowerToggle => {
                let locked = self.call(Method::GET, "/wda/locked", None).await?;
                let path = if locked.as_bool() == Some(true) {
                    "/wda/unlock"
                } else {
                    "/wda/lock"
                };
                self.call(Method::POST, path, Some(&json!({})))
                    .await
                    .map(drop)
            }
        }
    }

    /// Launch (or relaunch) an installed app: `POST /session/{sid}/wda/apps/launch` `{"bundleId"}`.
    pub async fn launch_app(&self, bundle_id: &str) -> Result<()> {
        check_bundle(bundle_id)?;
        self.session_call(
            Method::POST,
            "/wda/apps/launch",
            json!({"bundleId": bundle_id}),
            true,
        )
        .await
        .map(drop)
    }

    /// Terminate an app: `POST /session/{sid}/wda/apps/terminate` `{"bundleId"}`.
    /// WDA returns `false` when the app was not running; that is treated as success.
    pub async fn terminate_app(&self, bundle_id: &str) -> Result<()> {
        check_bundle(bundle_id)?;
        self.session_call(
            Method::POST,
            "/wda/apps/terminate",
            json!({"bundleId": bundle_id}),
            true,
        )
        .await
        .map(drop)
    }

    /// The UI hierarchy of the active app: `GET /source?format=json` (no session), parsed with
    /// [`parse_source`].
    pub async fn ui_tree(&self) -> Result<UiNode> {
        let v = self.call(Method::GET, "/source?format=json", None).await?;
        match v {
            // Purely defensive: WDA returns an object here; accept a JSON-encoded string too.
            Value::String(s) => parse_source(&serde_json::from_str::<Value>(&s)?),
            other => parse_source(&other),
        }
    }

    // ---- internals ------------------------------------------------------------------------

    async fn call(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Value> {
        self.call_with_timeout(method, path, body, self.timeout)
            .await
    }

    async fn call_with_timeout(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        t: Duration,
    ) -> Result<Value> {
        match self.send(method.clone(), path, body, t).await {
            Ok(mut env) => Ok(take_value(&mut env)),
            Err(f) => Err(f.into_error(&method, path)),
        }
    }

    /// Call `/session/{sid}{subpath}`. On "invalid session id" the cached session is dropped
    /// and the request retried exactly once on a new session, if that is safe: always for
    /// `idempotent` calls (launch, terminate), otherwise only when WDA says it rejected the
    /// request before running it. A tap/swipe/keystroke that may already have been delivered
    /// is not replayed (that would tap twice or type the text twice); its error is returned
    /// and the next call creates a new session.
    async fn session_call(
        &self,
        method: Method,
        subpath: &str,
        body: Value,
        idempotent: bool,
    ) -> Result<Value> {
        let sid = self.session_id().await?;
        let path = format!("/session/{sid}{subpath}");
        match self
            .send(method.clone(), &path, Some(&body), self.timeout)
            .await
        {
            Ok(mut env) => Ok(take_value(&mut env)),
            Err(f) if f.is_invalid_session() && !idempotent && f.may_have_executed() => {
                self.invalidate(&sid).await;
                let detail = f.into_error(&method, &path);
                Err(Error::protocol(format!(
                    "{detail} (the WDA session was killed while this request was in flight, so it \
                     may already have been performed; not replayed. Check the screen, then retry: a \
                     new session is created on the next call)"
                )))
            }
            Err(f) if f.is_invalid_session() => {
                tracing::debug!(%sid, "WDA session invalid; recreating and retrying once");
                self.invalidate(&sid).await;
                let sid = self.session_id().await?;
                let path = format!("/session/{sid}{subpath}");
                match self
                    .send(method.clone(), &path, Some(&body), self.timeout)
                    .await
                {
                    Ok(mut env) => Ok(take_value(&mut env)),
                    Err(f) => Err(f.into_error(&method, &path)),
                }
            }
            Err(f) => Err(f.into_error(&method, &path)),
        }
    }

    /// Cached session id, or create one. The lock is held while creating so concurrent callers
    /// do not each create (and thereby kill) sessions.
    async fn session_id(&self) -> Result<String> {
        let mut guard = self.session.lock().await;
        if let Some(sid) = guard.as_ref() {
            return Ok(sid.clone());
        }
        let sid = self.create_session().await?;
        *guard = Some(sid.clone());
        Ok(sid)
    }

    /// Forget `sid` if it is still the cached session.
    async fn invalidate(&self, sid: &str) {
        let mut guard = self.session.lock().await;
        if guard.as_deref() == Some(sid) {
            *guard = None;
        }
    }

    /// `POST /session` with empty W3C capabilities (no app under test; an empty `alwaysMatch`
    /// merges to `{}` in FBParseCapabilities, FBProtocolHelpers.m:119-145). Reads
    /// `value.sessionId`, falling back to the envelope's top-level `sessionId`.
    async fn create_session(&self) -> Result<String> {
        let body = json!({"capabilities": {"alwaysMatch": {}}});
        let env = self
            .send(Method::POST, "/session", Some(&body), self.session_timeout)
            .await
            .map_err(|f| f.into_error(&Method::POST, "/session"))?;
        let sid = env
            .pointer("/value/sessionId")
            .and_then(Value::as_str)
            .or_else(|| env.get("sessionId").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                Error::protocol(format!(
                    "WDA POST /session: no sessionId in reply: {}",
                    short(&env)
                ))
            })?;
        tracing::debug!(%sid, base = %self.base, "created WDA session");
        Ok(sid.to_string())
    }

    /// Perform one request and return the parsed JSON envelope.
    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        t: Duration,
    ) -> Result<Value, Fault> {
        let url = format!("{}{}", self.base, path);
        tracing::debug!(%method, %url, "WDA request");
        let mut req = self.http.request(method.clone(), &url).timeout(t);
        if let Some(b) = body {
            // Serialise to bytes ourselves so reqwest always sends Content-Length (never chunked).
            let bytes = serde_json::to_vec(b).map_err(|e| Fault::Other(e.into()))?;
            req = req
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(bytes);
        }
        let what = || format!("WDA {method} {path}");
        let resp = req
            .send()
            .await
            .map_err(|e| Fault::Other(transport_error(e, t, &what())))?;
        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| Fault::Other(transport_error(e, t, &what())))?;
        let parsed: Option<Value> = serde_json::from_slice(&bytes).ok();

        if status.is_success() {
            return parsed.ok_or_else(|| {
                Fault::Other(Error::protocol(format!(
                    "{}: HTTP {status} non-JSON body: {}",
                    what(),
                    snippet(&bytes)
                )))
            });
        }
        if let Some(err) = parsed
            .as_ref()
            .and_then(|v| v.get("value"))
            .and_then(|v| v.get("error"))
        {
            let error = err
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| err.to_string());
            let message = parsed
                .as_ref()
                .and_then(|v| v.pointer("/value/message"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            return Err(Fault::Wda {
                status: status.as_u16(),
                error,
                message,
            });
        }
        Err(Fault::Other(Error::protocol(format!(
            "{}: HTTP {status}: {}",
            what(),
            snippet(&bytes)
        ))))
    }
}

/// Build the W3C actions body for a single-finger swipe.
fn swipe_actions(s: &Swipe) -> Value {
    let ms = if s.duration.is_finite() && s.duration > 0.0 {
        (s.duration * 1000.0).round() as u64
    } else {
        0
    };
    json!({
        "actions": [{
            "type": "pointer",
            "id": "finger1",
            "parameters": {"pointerType": "touch"},
            "actions": [
                {"type": "pointerMove", "duration": 0, "x": s.from.x, "y": s.from.y},
                {"type": "pointerDown", "button": 0},
                {"type": "pointerMove", "duration": ms, "x": s.to.x, "y": s.to.y},
                {"type": "pointerUp", "button": 0}
            ]
        }]
    })
}

fn take_value(env: &mut Value) -> Value {
    env.get_mut("value").map(Value::take).unwrap_or(Value::Null)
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

fn check_bundle(bundle_id: &str) -> Result<()> {
    if bundle_id.trim().is_empty() {
        Err(Error::Config("bundle id must not be empty".into()))
    } else {
        Ok(())
    }
}

fn transport_error(e: reqwest::Error, t: Duration, what: &str) -> Error {
    if e.is_timeout() {
        Error::Timeout(t, what.to_string())
    } else if e.is_connect() {
        Error::protocol(format!("{what}: connection failed: {e}"))
    } else {
        Error::protocol(format!("{what}: {e}"))
    }
}

fn snippet(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    let s = s.trim();
    match s.char_indices().nth(300) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

fn short(v: &Value) -> String {
    snippet(v.to_string().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swipe_body_shape() {
        let s = Swipe {
            from: Point { x: 100.0, y: 600.0 },
            to: Point { x: 100.0, y: 200.0 },
            duration: 0.35,
        };
        let v = swipe_actions(&s);
        let acts = &v["actions"][0];
        assert_eq!(acts["type"], "pointer");
        assert_eq!(acts["parameters"]["pointerType"], "touch");
        let a = acts["actions"].as_array().unwrap();
        assert_eq!(a.len(), 4);
        assert_eq!(
            a[0],
            json!({"type": "pointerMove", "duration": 0, "x": 100.0, "y": 600.0})
        );
        assert_eq!(a[1], json!({"type": "pointerDown", "button": 0}));
        assert_eq!(
            a[2],
            json!({"type": "pointerMove", "duration": 350, "x": 100.0, "y": 200.0})
        );
        assert_eq!(a[3], json!({"type": "pointerUp", "button": 0}));

        let neg = Swipe {
            duration: -1.0,
            ..s
        };
        assert_eq!(
            swipe_actions(&neg)["actions"][0]["actions"][2]["duration"],
            0
        );
        let nan = Swipe {
            duration: f64::NAN,
            ..s
        };
        assert_eq!(
            swipe_actions(&nan)["actions"][0]["actions"][2]["duration"],
            0
        );
    }

    #[test]
    fn base_url_trimmed() {
        assert_eq!(
            WdaClient::new("http://127.0.0.1:8100/").base_url(),
            "http://127.0.0.1:8100"
        );
    }

    #[test]
    fn snippet_truncates() {
        let long = "x".repeat(1000);
        assert!(snippet(long.as_bytes()).chars().count() <= 301);
        assert_eq!(snippet(b"  hi \n"), "hi");
    }

    #[test]
    fn invalid_inputs_rejected() {
        assert!(check_point(Point {
            x: f64::NAN,
            y: 0.0
        })
        .is_err());
        assert!(check_bundle(" ").is_err());
        assert!(check_bundle("com.x.y").is_ok());
    }
}
