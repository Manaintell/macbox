//! Router-level tests: the real router and middleware over fake devices and build runners.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::body::{Body, Bytes};
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt as _;
use macbox_build::BuildRequest;
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, LogLine, LogQuery, MacboxConfig, Platform,
    Point, Result, Screenshot, Swipe, UiNode,
};
use macbox_server::auth::{hash_token, to_hex};
use macbox_server::{
    App, BackendFactory, BackendKind, BuildRunner, ServerConfig, StreamMountFactory, TokenStore,
};
use serde_json::{json, Value};
use tower::ServiceExt as _;

const ALICE: &str = "alice-token-0123456789";
const BOB: &str = "bob-token-0123456789ab";

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    v.extend_from_slice(&w.to_be_bytes());
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&[8, 6, 0, 0, 0]);
    v
}

fn jpeg() -> Vec<u8> {
    let mut j = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08];
    j.extend_from_slice(&20u16.to_be_bytes());
    j.extend_from_slice(&10u16.to_be_bytes());
    j.extend_from_slice(&[0u8; 12]);
    j
}

/// Records calls; `launch` bundle ids of the form `err:<kind>` fail with that error kind.
/// Devices whose simulator name starts with `gate-boot` / `gate-shutdown` block in
/// `boot` / `shutdown` until the factory's gate gets a permit.
#[derive(Default)]
struct FakeDevice {
    jpeg: bool,
    calls: Mutex<Vec<String>>,
    shutdowns: Arc<AtomicUsize>,
    mode: String,
    gate: Option<Arc<tokio::sync::Semaphore>>,
    events: Arc<Mutex<Vec<String>>>,
}

impl FakeDevice {
    fn log(&self, s: String) {
        self.calls.lock().unwrap().push(s);
    }
    fn event(&self, e: &str) {
        self.events.lock().unwrap().push(e.to_string());
    }
    async fn wait_gate(&self) {
        if let Some(g) = &self.gate {
            g.acquire().await.unwrap().forget();
        }
    }
}

/// Pushes `boot-end` when the boot future finishes or is dropped (cancelled).
struct BootEnd(Arc<Mutex<Vec<String>>>);

impl Drop for BootEnd {
    fn drop(&mut self) {
        self.0.lock().unwrap().push("boot-end".into());
    }
}

#[async_trait]
impl DeviceBackend for FakeDevice {
    fn name(&self) -> &str {
        "fake"
    }
    async fn boot(&self) -> Result<()> {
        self.log("boot".into());
        if self.mode.starts_with("gate-boot") {
            self.event("boot-start");
            let _end = BootEnd(self.events.clone());
            self.wait_gate().await;
        }
        Ok(())
    }
    async fn status(&self) -> Result<BackendStatus> {
        Ok(BackendStatus {
            backend: "fake".into(),
            platform: Platform::Ios,
            ready: true,
            detail: "up".into(),
        })
    }
    async fn install(&self, a: &Artifact) -> Result<()> {
        if !a.path.exists() {
            return Err(Error::NotFound(a.path.display().to_string()));
        }
        self.log(format!(
            "install {}",
            a.path.file_name().unwrap().to_string_lossy()
        ));
        Ok(())
    }
    async fn launch(&self, id: &str) -> Result<()> {
        match id {
            "err:unsupported" => Err(Error::unsupported("fake", "launch")),
            "err:notfound" => Err(Error::NotFound("app".into())),
            "err:config" => Err(Error::Config("bad".into())),
            "err:tool" => Err(Error::tool_missing("xcrun", "install Xcode")),
            "err:timeout" => Err(Error::Timeout(Duration::from_secs(1), "x".into())),
            "err:protocol" => Err(Error::protocol("garbage")),
            "err:process" => Err(Error::Process {
                command: "c".into(),
                code: Some(1),
                stderr: "boom".into(),
            }),
            "slow" => {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                Ok(())
            }
            _ => {
                self.log(format!("launch {id}"));
                Ok(())
            }
        }
    }
    async fn terminate(&self, id: &str) -> Result<()> {
        self.log(format!("terminate {id}"));
        Ok(())
    }
    async fn screenshot(&self) -> Result<Screenshot> {
        Ok(Screenshot::from_bytes(if self.jpeg {
            jpeg()
        } else {
            png(30, 60)
        }))
    }
    async fn tap(&self, at: Point) -> Result<()> {
        self.log(format!("tap {} {}", at.x, at.y));
        Ok(())
    }
    async fn swipe(&self, s: Swipe) -> Result<()> {
        self.log(format!(
            "swipe {} {} {} {} {}",
            s.from.x, s.from.y, s.to.x, s.to.y, s.duration
        ));
        Ok(())
    }
    async fn type_text(&self, t: &str) -> Result<()> {
        self.log(format!("type {t}"));
        Ok(())
    }
    async fn press_button(&self, b: &str) -> Result<()> {
        self.log(format!("button {b}"));
        Ok(())
    }
    async fn ui_tree(&self) -> Result<UiNode> {
        Ok(UiNode {
            role: "Window".into(),
            children: vec![UiNode {
                role: "Button".into(),
                label: Some("Go".into()),
                frame: macbox_core::Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 10.0,
                    height: 10.0,
                },
                ..Default::default()
            }],
            ..Default::default()
        })
    }
    async fn logs(&self, q: &LogQuery) -> Result<Vec<LogLine>> {
        Ok((0..10)
            .map(|i| LogLine {
                timestamp: None,
                level: None,
                process: q.process.clone(),
                message: format!("line {i}"),
            })
            .collect())
    }
    async fn shutdown(&self) -> Result<()> {
        if self.mode.starts_with("gate-shutdown") {
            self.event("shutdown-start");
            self.wait_gate().await;
        }
        self.event("shutdown");
        self.shutdowns.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct FakeFactory {
    devices: Mutex<Vec<Arc<FakeDevice>>>,
    shutdowns: Arc<AtomicUsize>,
    /// Releases gated `boot` / `shutdown` calls (starts with no permits).
    gate: Arc<tokio::sync::Semaphore>,
    /// Ordered `boot-start` / `boot-end` / `shutdown-start` / `shutdown` events of all devices.
    events: Arc<Mutex<Vec<String>>>,
}

impl Default for FakeFactory {
    fn default() -> Self {
        FakeFactory {
            devices: Mutex::default(),
            shutdowns: Arc::default(),
            gate: Arc::new(tokio::sync::Semaphore::new(0)),
            events: Arc::default(),
        }
    }
}

#[async_trait]
impl BackendFactory for FakeFactory {
    async fn create(
        &self,
        kind: BackendKind,
        cfg: &MacboxConfig,
        dir: &Path,
    ) -> Result<Arc<dyn DeviceBackend>> {
        assert!(dir.join("uploads").is_dir());
        if kind == BackendKind::Electron {
            return Err(Error::unsupported("electron", "not wired"));
        }
        let mode = cfg.remote.simulator.clone().unwrap_or_default();
        let d = Arc::new(FakeDevice {
            jpeg: mode == "jpeg",
            shutdowns: self.shutdowns.clone(),
            gate: Some(self.gate.clone()),
            events: self.events.clone(),
            mode,
            ..Default::default()
        });
        self.devices.lock().unwrap().push(d.clone());
        Ok(d)
    }
}

impl FakeFactory {
    fn last(&self) -> Arc<FakeDevice> {
        self.devices.lock().unwrap().last().unwrap().clone()
    }
}

struct FakeRunner;

#[async_trait]
impl BuildRunner for FakeRunner {
    async fn build(&self, _cfg: &MacboxConfig, req: &BuildRequest) -> Result<Artifact> {
        if req.project_dir.ends_with("broken") {
            return Err(Error::Process {
                command: "xtool dev build".into(),
                code: Some(1),
                stderr: "error: x".into(),
            });
        }
        let app = req.project_dir.join("Out.app");
        std::fs::create_dir_all(&app)?;
        Ok(Artifact {
            path: app,
            platform: Platform::Ios,
            bundle_id: Some("com.example.out".into()),
            signed: false,
        })
    }
}

struct Harness {
    app: App,
    router: Router,
    factory: Arc<FakeFactory>,
    tmp: tempfile::TempDir,
}

fn tokens() -> TokenStore {
    let file = format!(
        "{} alice\n{} bob\n",
        to_hex(&hash_token(ALICE)),
        to_hex(&hash_token(BOB))
    );
    TokenStore::parse_file_contents(&file).unwrap()
}

fn harness_with(
    f: impl FnOnce(&mut ServerConfig, &Path),
    stream: Option<StreamMountFactory>,
) -> Harness {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = ServerConfig {
        data_dir: tmp.path().join("data"),
        ..Default::default()
    };
    std::fs::create_dir_all(tmp.path().join("roots/app")).unwrap();
    std::fs::create_dir_all(tmp.path().join("roots/broken")).unwrap();
    std::fs::create_dir_all(tmp.path().join("roots-evil")).unwrap();
    cfg.allowed_build_roots = vec![tmp.path().join("roots")];
    f(&mut cfg, tmp.path());
    let factory = Arc::new(FakeFactory::default());
    let app = App::builder(cfg, tokens())
        .backend_factory(factory.clone())
        .build_runner(Arc::new(FakeRunner))
        .stream_factory(stream)
        .build()
        .unwrap();
    let router = app.router();
    Harness {
        app,
        router,
        factory,
        tmp,
    }
}

fn harness() -> Harness {
    harness_with(|_, _| {}, None)
}

struct Resp {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

impl Resp {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {:?}", self.body))
    }
}

async fn send(router: &Router, req: Request<Body>) -> Resp {
    let r = router.clone().oneshot(req).await.unwrap();
    let status = r.status();
    let headers = r.headers().clone();
    let body = r.into_body().collect().await.unwrap().to_bytes();
    Resp {
        status,
        headers,
        body,
    }
}

async fn call(
    router: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Resp {
    let mut b = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let req = match body {
        Some(v) => b
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))
            .unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    send(router, req).await
}

fn uuid_like() -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    format!("sim-{}", N.fetch_add(1, Ordering::SeqCst))
}

async fn new_session(h: &Harness, token: &str, backend: &str) -> String {
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(token),
        // A distinct simulator per session: two sessions may not share one device.
        Some(json!({"backend": backend, "config": {"remote": {"simulator": uuid_like()}}})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.json()["id"].as_str().unwrap().to_string()
}

fn assert_envelope(r: &Resp, status: StatusCode, kind: &str) {
    assert_eq!(r.status, status, "{:?}", r.body);
    let v = r.json();
    assert_eq!(v["error"]["kind"], kind, "{v}");
    assert!(v["error"]["message"].is_string());
    let rid = r.headers.get("x-request-id").unwrap().to_str().unwrap();
    assert_eq!(v["request_id"], rid);
}

#[tokio::test]
async fn auth_missing_wrong_right() {
    let h = harness();
    let r = call(&h.router, Method::GET, "/v1/sessions", None, None).await;
    assert_envelope(&r, StatusCode::UNAUTHORIZED, "unauthorized");
    assert_eq!(r.headers.get(header::WWW_AUTHENTICATE).unwrap(), "Bearer");
    let r = call(
        &h.router,
        Method::GET,
        "/v1/sessions",
        Some("wrong-token-xxxxxxxx"),
        None,
    )
    .await;
    assert_envelope(&r, StatusCode::UNAUTHORIZED, "unauthorized");
    let req = Request::get("/v1/sessions")
        .header(header::AUTHORIZATION, format!("Basic {ALICE}"))
        .body(Body::empty());
    assert_eq!(
        send(&h.router, req.unwrap()).await.status,
        StatusCode::UNAUTHORIZED
    );
    let r = call(&h.router, Method::GET, "/v1/sessions", Some(ALICE), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["sessions"], json!([]));
    // Liveness / readiness need no token; metrics does by default.
    assert_eq!(
        call(&h.router, Method::GET, "/healthz", None, None)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        call(&h.router, Method::GET, "/readyz", None, None)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        call(&h.router, Method::GET, "/metrics", None, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&h.router, Method::GET, "/metrics", Some(BOB), None)
            .await
            .status,
        StatusCode::OK
    );
    // Query tokens are only honoured on stream routes.
    let r = call(
        &h.router,
        Method::GET,
        &format!("/v1/sessions?access_token={ALICE}"),
        None,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn refuses_to_start_without_tokens() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = ServerConfig {
        data_dir: tmp.path().to_path_buf(),
        ..Default::default()
    };
    let e = App::builder(cfg.clone(), TokenStore::new())
        .build()
        .unwrap_err();
    assert!(e.to_string().contains("MACBOXD_TOKEN"), "{e}");
    let app = App::builder(cfg, TokenStore::new())
        .insecure_dev(true)
        .build()
        .unwrap();
    let r = call(&app.router(), Method::GET, "/v1/sessions", None, None).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn session_lifecycle() {
    let h = harness();
    let id = new_session(&h, ALICE, "sim").await;
    let dir = h.tmp.path().join("data/sessions").join(&id);
    assert!(dir.is_dir());
    let base = format!("/v1/sessions/{id}");
    let r = call(&h.router, Method::GET, &base, Some(ALICE), None).await;
    assert_eq!(r.json()["backend"], "sim");
    assert_eq!(r.json()["owner"], "alice");
    let list = call(&h.router, Method::GET, "/v1/sessions", Some(ALICE), None)
        .await
        .json();
    assert_eq!(list["sessions"].as_array().unwrap().len(), 1);

    let r = call(
        &h.router,
        Method::POST,
        &format!("{base}/boot"),
        Some(ALICE),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.json()["status"]["ready"], true);
    let r = call(
        &h.router,
        Method::GET,
        &format!("{base}/status"),
        Some(ALICE),
        None,
    )
    .await;
    assert_eq!(r.json()["platform"], "ios");
    let ok = |r: Resp| assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    ok(call(
        &h.router,
        Method::POST,
        &format!("{base}/launch"),
        Some(ALICE),
        Some(json!({"bundle_id": "com.x"})),
    )
    .await);
    ok(call(
        &h.router,
        Method::POST,
        &format!("{base}/terminate"),
        Some(ALICE),
        Some(json!({"bundle_id": "com.x"})),
    )
    .await);
    ok(call(
        &h.router,
        Method::POST,
        &format!("{base}/tap"),
        Some(ALICE),
        Some(json!({"x": 10, "y": 20.5})),
    )
    .await);
    ok(call(
        &h.router,
        Method::POST,
        &format!("{base}/swipe"),
        Some(ALICE),
        Some(json!({"x1": 1, "y1": 2, "x2": 3, "y2": 4})),
    )
    .await);
    ok(call(
        &h.router,
        Method::POST,
        &format!("{base}/type"),
        Some(ALICE),
        Some(json!({"text": "hi"})),
    )
    .await);
    ok(call(
        &h.router,
        Method::POST,
        &format!("{base}/button"),
        Some(ALICE),
        Some(json!({"name": "home"})),
    )
    .await);
    let calls = h.factory.last().calls.lock().unwrap().clone();
    assert_eq!(
        calls,
        vec![
            "boot",
            "launch com.x",
            "terminate com.x",
            "tap 10 20.5",
            "swipe 1 2 3 4 0.3",
            "type hi",
            "button home"
        ]
    );

    // Validation happens before the device is touched.
    let r = call(
        &h.router,
        Method::POST,
        &format!("{base}/tap"),
        Some(ALICE),
        Some(json!({"x": -1, "y": 2})),
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "config");
    let r = call(
        &h.router,
        Method::POST,
        &format!("{base}/launch"),
        Some(ALICE),
        Some(json!({"bundle_id": " "})),
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "config");
    let r = call(
        &h.router,
        Method::POST,
        &format!("{base}/swipe"),
        Some(ALICE),
        Some(json!({"x1": 1, "y1": 2, "x2": 3, "y2": 4, "duration": 0})),
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "config");

    let r = call(
        &h.router,
        Method::GET,
        &format!("{base}/ui-tree?depth=5"),
        Some(ALICE),
        None,
    )
    .await;
    let v = r.json();
    assert_eq!(v["total"], 2);
    assert_eq!(v["depth"], 5);
    assert!(v["tree"].to_string().contains("Go"));
    let v = call(
        &h.router,
        Method::GET,
        &format!("{base}/ui-tree?raw=true"),
        Some(ALICE),
        None,
    )
    .await
    .json();
    assert_eq!(v["tree"]["children"][0]["label"], "Go");
    let v = call(
        &h.router,
        Method::GET,
        &format!("{base}/logs?process=App&limit=3&seconds=2"),
        Some(ALICE),
        None,
    )
    .await
    .json();
    assert_eq!(v["count"], 3);
    assert_eq!(v["lines"][2]["message"], "line 9");
    assert_eq!(v["lines"][0]["process"], "App");
    let r = call(
        &h.router,
        Method::GET,
        &format!("{base}/logs?seconds=-1"),
        Some(ALICE),
        None,
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "config");
    let r = call(
        &h.router,
        Method::GET,
        &format!("{base}/logs?bogus=1"),
        Some(ALICE),
        None,
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "bad_request");

    // Delete: backend shut down, directory removed, session gone.
    let r = call(&h.router, Method::DELETE, &base, Some(ALICE), None).await;
    assert_eq!(r.json()["shutdown"]["ok"], true);
    assert_eq!(h.factory.shutdowns.load(Ordering::SeqCst), 1);
    assert!(!dir.exists());
    let r = call(&h.router, Method::GET, &base, Some(ALICE), None).await;
    assert_envelope(&r, StatusCode::NOT_FOUND, "not_found");
    let r = call(&h.router, Method::DELETE, &base, Some(ALICE), None).await;
    assert_envelope(&r, StatusCode::NOT_FOUND, "not_found");
}

#[tokio::test]
async fn owner_isolation() {
    let h = harness();
    let id = new_session(&h, ALICE, "sim").await;
    for (m, p) in [
        (Method::GET, ""),
        (Method::GET, "/status"),
        (Method::DELETE, ""),
        (Method::GET, "/screenshot"),
    ] {
        let r = call(
            &h.router,
            m,
            &format!("/v1/sessions/{id}{p}"),
            Some(BOB),
            None,
        )
        .await;
        assert_envelope(&r, StatusCode::NOT_FOUND, "not_found");
    }
    let list = call(&h.router, Method::GET, "/v1/sessions", Some(BOB), None)
        .await
        .json();
    assert_eq!(list["sessions"], json!([]));
    assert_eq!(h.factory.shutdowns.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn screenshot_content_types() {
    let h = harness();
    let id = new_session(&h, ALICE, "sim").await;
    let r = call(
        &h.router,
        Method::GET,
        &format!("/v1/sessions/{id}/screenshot"),
        Some(ALICE),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(r.headers["x-image-width"], "30");
    assert_eq!(r.headers["x-image-height"], "60");
    assert_eq!(&r.body[..], &png(30, 60)[..]);

    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(BOB),
        Some(json!({"backend": "sim", "config": {"remote": {"simulator": "jpeg"}}})),
    )
    .await;
    let id = r.json()["id"].as_str().unwrap().to_string();
    let r = call(
        &h.router,
        Method::GET,
        &format!("/v1/sessions/{id}/screenshot"),
        Some(BOB),
        None,
    )
    .await;
    assert_eq!(r.headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(r.headers["x-image-width"], "10");
}

#[tokio::test]
async fn error_mapping() {
    let h = harness();
    let id = new_session(&h, ALICE, "sim").await;
    let cases = [
        (
            "err:unsupported",
            StatusCode::NOT_IMPLEMENTED,
            "unsupported",
        ),
        ("err:notfound", StatusCode::NOT_FOUND, "not_found"),
        ("err:config", StatusCode::BAD_REQUEST, "config"),
        ("err:tool", StatusCode::SERVICE_UNAVAILABLE, "tool_missing"),
        ("err:timeout", StatusCode::GATEWAY_TIMEOUT, "timeout"),
        ("err:protocol", StatusCode::BAD_GATEWAY, "protocol"),
        ("err:process", StatusCode::BAD_GATEWAY, "process"),
    ];
    for (bid, status, kind) in cases {
        let r = call(
            &h.router,
            Method::POST,
            &format!("/v1/sessions/{id}/launch"),
            Some(ALICE),
            Some(json!({"bundle_id": bid})),
        )
        .await;
        assert_envelope(&r, status, kind);
        assert!(r.json()["error"]["hint"].is_string());
    }
    // Electron goes through the factory and surfaces as 501.
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(ALICE),
        Some(json!({"backend": "electron"})),
    )
    .await;
    assert_envelope(&r, StatusCode::NOT_IMPLEMENTED, "unsupported");
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(ALICE),
        Some(json!({"backend": "android"})),
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "config");
    // Disallowed config override.
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(ALICE),
        Some(json!({"backend": "vphone", "config": {"vphone": {"extra_qemu_args": ["-x"]}}})),
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "config");
    // Malformed JSON, unknown fields, unknown route, wrong method: all JSON envelopes.
    let req = Request::post("/v1/sessions")
        .header(header::AUTHORIZATION, format!("Bearer {ALICE}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-request-id", "client-rid-1")
        .body(Body::from("{not json"))
        .unwrap();
    let r = send(&h.router, req).await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "bad_request");
    assert_eq!(r.json()["request_id"], "client-rid-1");
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(ALICE),
        Some(json!({"backend": "sim", "x": 1})),
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "bad_request");
    let r = call(&h.router, Method::GET, "/v1/nope", Some(ALICE), None).await;
    assert_envelope(&r, StatusCode::NOT_FOUND, "not_found");
    let r = call(&h.router, Method::PUT, "/v1/sessions", Some(ALICE), None).await;
    assert_envelope(&r, StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed");
    // A generated request id is a UUID.
    let r = call(&h.router, Method::GET, "/healthz", None, None).await;
    assert_eq!(r.headers["x-request-id"].len(), 36);
}

#[tokio::test(start_paused = true)]
async fn request_timeout_is_504() {
    let h = harness_with(|c, _| c.limits.request_timeout_secs = 2, None);
    let id = new_session(&h, ALICE, "sim").await;
    let r = call(
        &h.router,
        Method::POST,
        &format!("/v1/sessions/{id}/launch"),
        Some(ALICE),
        Some(json!({"bundle_id": "slow"})),
    )
    .await;
    assert_envelope(&r, StatusCode::GATEWAY_TIMEOUT, "timeout");
}

#[tokio::test]
async fn limits() {
    let h = harness_with(
        |c, _| {
            c.limits.max_sessions = 3;
            c.limits.max_sessions_per_owner = 2;
        },
        None,
    );
    new_session(&h, ALICE, "sim").await;
    new_session(&h, ALICE, "sim").await;
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(ALICE),
        Some(json!({"backend": "sim"})),
    )
    .await;
    assert_envelope(&r, StatusCode::TOO_MANY_REQUESTS, "limit_exceeded");
    assert!(r.json()["error"]["message"]
        .as_str()
        .unwrap()
        .contains("per-owner"));
    // vphone defaults to one session server-wide.
    new_session(&h, BOB, "vphone").await;
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(BOB),
        Some(json!({"backend": "vphone"})),
    )
    .await;
    assert_envelope(&r, StatusCode::TOO_MANY_REQUESTS, "limit_exceeded");
    // Global cap.
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(BOB),
        Some(json!({"backend": "sim"})),
    )
    .await;
    assert!(r.json()["error"]["message"]
        .as_str()
        .unwrap()
        .contains("server session limit"));
    // A failed creation does not leak a reserved slot.
    let h = harness_with(|c, _| c.limits.max_sessions = 1, None);
    for _ in 0..3 {
        let r = call(
            &h.router,
            Method::POST,
            "/v1/sessions",
            Some(ALICE),
            Some(json!({"backend": "electron"})),
        )
        .await;
        assert_eq!(r.status, StatusCode::NOT_IMPLEMENTED);
    }
    new_session(&h, ALICE, "sim").await;
    let leftovers = std::fs::read_dir(h.tmp.path().join("data/sessions"))
        .unwrap()
        .count();
    assert_eq!(
        leftovers, 1,
        "failed creations must remove their directories"
    );
}

#[tokio::test(start_paused = true)]
async fn reaper_removes_idle_sessions() {
    let h = harness_with(
        |c, _| {
            c.limits.session_idle_timeout_secs = 60;
            c.limits.reaper_interval_secs = 5;
        },
        None,
    );
    let idle = new_session(&h, ALICE, "sim").await;
    let busy = new_session(&h, BOB, "sim").await;
    // `acquire` marks the session busy under the table lock, as request handlers do.
    let (_busy_session, guard) = h.app.state().sessions.acquire(&busy, "bob").unwrap();
    assert!(h.app.state().sessions.reap_once().await.is_empty());
    tokio::time::advance(Duration::from_secs(61)).await;
    let reaped = h.app.state().sessions.reap_once().await;
    assert_eq!(reaped, vec![idle.clone()]);
    assert!(!h.tmp.path().join("data/sessions").join(&idle).exists());
    assert_eq!(h.factory.shutdowns.load(Ordering::SeqCst), 1);
    // The in-flight session survives; once released, its clock restarts.
    drop(guard);
    tokio::time::advance(Duration::from_secs(30)).await;
    assert!(h.app.state().sessions.reap_once().await.is_empty());

    // The background reaper does the same on its own.
    h.app.start_reaper();
    tokio::time::sleep(Duration::from_secs(40)).await;
    assert!(h.app.state().sessions.is_empty());
    let m = call(&h.router, Method::GET, "/metrics", Some(ALICE), None).await;
    assert!(String::from_utf8_lossy(&m.body).contains("macboxd_sessions_reaped_total 2"));
    h.app.shutdown().await;
}

#[tokio::test]
async fn install_uploads() {
    let h = harness_with(
        |c, _| {
            c.limits.max_upload_bytes = 1024;
            // Uploads use their own limit, not the (tiny) JSON one.
            c.limits.max_json_bytes = 64;
        },
        None,
    );
    let id = new_session(&h, ALICE, "sim").await;
    let uploads = h.tmp.path().join("data/sessions").join(&id).join("uploads");
    let url = format!("/v1/sessions/{id}/install");

    // Raw body with a hostile filename.
    let req = Request::post(&url)
        .header(header::AUTHORIZATION, format!("Bearer {ALICE}"))
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header("x-filename", "../../../etc/My App.ipa")
        .body(Body::from(vec![7u8; 100]))
        .unwrap();
    let r = send(&h.router, req).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let v = r.json();
    assert_eq!(v["installed"]["file"], "My_App.ipa");
    assert_eq!(v["installed"]["bytes"], 100);
    assert_eq!(v["installed"]["platform"], "ios");
    assert_eq!(
        std::fs::read(uploads.join("My_App.ipa")).unwrap().len(),
        100
    );

    // Multipart.
    let boundary = "XBOUNDARY";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"Hello.ipa\"\r\nContent-Type: application/octet-stream\r\n\r\nIPADATA\r\n--{boundary}--\r\n"
    );
    let req = Request::post(&url)
        .header(header::AUTHORIZATION, format!("Bearer {ALICE}"))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let r = send(&h.router, req).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.json()["installed"]["file"], "Hello.ipa");
    assert_eq!(
        std::fs::read(uploads.join("Hello.ipa")).unwrap(),
        b"IPADATA"
    );

    // Too large: 413, nothing left behind.
    let req = Request::post(format!("{url}?filename=big.ipa"))
        .header(header::AUTHORIZATION, format!("Bearer {ALICE}"))
        .body(Body::from(vec![0u8; 2048]))
        .unwrap();
    let r = send(&h.router, req).await;
    assert_envelope(&r, StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large");
    // Streaming body without Content-Length is cut off by the byte counter too.
    let chunks = futures_util::stream::iter(
        (0..8).map(|_| Ok::<_, std::io::Error>(Bytes::from(vec![1u8; 512]))),
    );
    let req = Request::post(format!("{url}?filename=stream.ipa"))
        .header(header::AUTHORIZATION, format!("Bearer {ALICE}"))
        .body(Body::from_stream(chunks))
        .unwrap();
    let r = send(&h.router, req).await;
    assert_envelope(&r, StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large");
    let mut names: Vec<String> = std::fs::read_dir(&uploads)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["Hello.ipa", "My_App.ipa"]);
    // Empty upload.
    let req = Request::post(&url)
        .header(header::AUTHORIZATION, format!("Bearer {ALICE}"))
        .body(Body::empty())
        .unwrap();
    assert_envelope(
        &send(&h.router, req).await,
        StatusCode::BAD_REQUEST,
        "bad_request",
    );
    let calls = h.factory.last().calls.lock().unwrap().clone();
    assert_eq!(calls, vec!["install My_App.ipa", "install Hello.ipa"]);
}

#[tokio::test]
async fn builds_and_install_from_build() {
    let h = harness();
    let roots = h.tmp.path().join("roots");
    let s = |p: &Path| p.to_str().unwrap().to_string();
    // Traversal and out-of-root paths are refused.
    for bad in [
        format!("{}/app/../../roots-evil", s(&roots)),
        s(&h.tmp.path().join("roots-evil")),
        "/etc".to_string(),
    ] {
        let r = call(
            &h.router,
            Method::POST,
            "/v1/builds",
            Some(ALICE),
            Some(json!({"project_dir": bad})),
        )
        .await;
        assert_envelope(&r, StatusCode::FORBIDDEN, "forbidden");
    }
    let r = call(
        &h.router,
        Method::POST,
        "/v1/builds",
        Some(ALICE),
        Some(json!({"project_dir": "rel/app"})),
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "bad_request");
    let r = call(
        &h.router,
        Method::POST,
        "/v1/builds",
        Some(ALICE),
        Some(json!({"project_dir": s(&roots.join("app")), "kind": "nope"})),
    )
    .await;
    assert_envelope(&r, StatusCode::BAD_REQUEST, "config");

    let r = call(
        &h.router,
        Method::POST,
        "/v1/builds",
        Some(ALICE),
        Some(json!({"project_dir": s(&roots.join("app")), "ipa": true})),
    )
    .await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{:?}", r.body);
    let bid = r.json()["id"].as_str().unwrap().to_string();
    let job = poll_build(&h, &bid, ALICE).await;
    assert_eq!(job["state"], "succeeded");
    assert_eq!(job["artifact"]["bundle_id"], "com.example.out");
    assert!(job["ipa"].as_bool().unwrap());
    // Other owners cannot see it.
    assert_envelope(
        &call(
            &h.router,
            Method::GET,
            &format!("/v1/builds/{bid}"),
            Some(BOB),
            None,
        )
        .await,
        StatusCode::NOT_FOUND,
        "not_found",
    );

    let r = call(
        &h.router,
        Method::POST,
        "/v1/builds",
        Some(ALICE),
        Some(json!({"project_dir": s(&roots.join("broken"))})),
    )
    .await;
    let fid = r.json()["id"].as_str().unwrap().to_string();
    let job = poll_build(&h, &fid, ALICE).await;
    assert_eq!(job["state"], "failed");
    assert_eq!(job["error"]["kind"], "process");

    let list = call(&h.router, Method::GET, "/v1/builds", Some(ALICE), None)
        .await
        .json();
    assert_eq!(list["builds"].as_array().unwrap().len(), 2);

    // Install a finished build into a session.
    let sid = new_session(&h, ALICE, "sim").await;
    let url = format!("/v1/sessions/{sid}/install");
    let r = call(
        &h.router,
        Method::POST,
        &url,
        Some(ALICE),
        Some(json!({"build_id": bid})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.json()["installed"]["bundle_id"], "com.example.out");
    let r = call(
        &h.router,
        Method::POST,
        &url,
        Some(ALICE),
        Some(json!({"build_id": fid})),
    )
    .await;
    assert_envelope(&r, StatusCode::CONFLICT, "conflict");

    let m = String::from_utf8_lossy(
        &call(&h.router, Method::GET, "/metrics", Some(ALICE), None)
            .await
            .body,
    )
    .into_owned();
    assert!(m.contains("macboxd_builds{state=\"succeeded\"} 1"), "{m}");
    assert!(m.contains("macboxd_builds{state=\"failed\"} 1"), "{m}");
}

async fn poll_build(h: &Harness, id: &str, token: &str) -> Value {
    for _ in 0..200 {
        let v = call(
            &h.router,
            Method::GET,
            &format!("/v1/builds/{id}"),
            Some(token),
            None,
        )
        .await
        .json();
        if v["state"] == "succeeded" || v["state"] == "failed" {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("build {id} did not finish");
}

#[tokio::test]
async fn builds_disabled_without_roots() {
    let h = harness_with(|c, _| c.allowed_build_roots.clear(), None);
    let r = call(
        &h.router,
        Method::POST,
        "/v1/builds",
        Some(ALICE),
        Some(json!({"project_dir": "/tmp"})),
    )
    .await;
    assert_envelope(&r, StatusCode::FORBIDDEN, "forbidden");
}

#[tokio::test]
async fn metrics_output() {
    let h = harness();
    let id = new_session(&h, ALICE, "sim").await;
    call(
        &h.router,
        Method::POST,
        &format!("/v1/sessions/{id}/tap"),
        Some(ALICE),
        Some(json!({"x": 1, "y": 1})),
    )
    .await;
    call(&h.router, Method::GET, "/v1/nope", Some(ALICE), None).await;
    let r = call(&h.router, Method::GET, "/metrics", Some(ALICE), None).await;
    assert_eq!(
        r.headers[header::CONTENT_TYPE],
        "text/plain; version=0.0.4; charset=utf-8"
    );
    let m = String::from_utf8_lossy(&r.body).into_owned();
    assert!(m.contains("macboxd_http_requests_total{method=\"POST\",route=\"/v1/sessions/{id}/tap\",status=\"200\"} 1"), "{m}");
    assert!(m.contains("route=\"unmatched\",status=\"404\""), "{m}");
    assert!(!m.contains(&id), "raw ids must not become labels");
    assert!(m.contains("macboxd_http_request_duration_seconds_bucket{route=\"/v1/sessions/{id}/tap\",le=\"+Inf\"} 1"));
    assert!(m.contains(
        "macboxd_http_request_duration_seconds_count{route=\"/v1/sessions/{id}/tap\"} 1"
    ));
    assert!(m.contains("macboxd_sessions_active{backend=\"sim\"} 1"));
    assert!(m.contains("macboxd_sessions_active{backend=\"vphone\"} 0"));
    assert!(m.contains("macboxd_sessions_created_total 1"));
    // Cumulative buckets never decrease.
    let mut last = 0u64;
    for line in m.lines().filter(|l| {
        l.starts_with(
            "macboxd_http_request_duration_seconds_bucket{route=\"/v1/sessions/{id}/tap\"",
        )
    }) {
        let n: u64 = line.rsplit(' ').next().unwrap().parse().unwrap();
        assert!(n >= last);
        last = n;
    }
    // Public metrics option.
    let h = harness_with(|c, _| c.public_metrics = true, None);
    assert_eq!(
        call(&h.router, Method::GET, "/metrics", None, None)
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn shutdown_stops_everything() {
    let h = harness();
    new_session(&h, ALICE, "sim").await;
    new_session(&h, BOB, "sim").await;
    h.app.shutdown().await;
    assert_eq!(h.factory.shutdowns.load(Ordering::SeqCst), 2);
    assert!(h.app.state().sessions.is_empty());
    let r = call(&h.router, Method::GET, "/readyz", None, None).await;
    assert_envelope(&r, StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(ALICE),
        Some(json!({"backend": "sim"})),
    )
    .await;
    assert_envelope(&r, StatusCode::SERVICE_UNAVAILABLE, "unavailable");
}

fn stub_stream() -> StreamMountFactory {
    use axum::routing::get;
    Arc::new(|backend: Arc<dyn DeviceBackend>| {
        let name = backend.name().to_string();
        Router::new()
            .route(
                "/",
                get(move || async move { format!("viewer for {name}") }),
            )
            .route(
                "/echo",
                get(|uri: axum::http::Uri| async move { uri.to_string() }),
            )
    })
}

#[tokio::test]
async fn stream_mount_and_browser_auth() {
    let h = harness_with(|_, _| {}, Some(stub_stream()));
    let id = new_session(&h, ALICE, "sim").await;
    let base = format!("/v1/sessions/{id}/stream");
    let created = call(
        &h.router,
        Method::GET,
        &format!("/v1/sessions/{id}"),
        Some(ALICE),
        None,
    )
    .await
    .json();
    assert_eq!(created["stream"], format!("{base}/"));

    // No slash: redirect so the viewer's relative URLs resolve.
    let r = call(
        &h.router,
        Method::GET,
        &format!("{base}?scale=3"),
        Some(ALICE),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(r.headers[header::LOCATION], format!("{base}/?scale=3"));
    let r = call(
        &h.router,
        Method::GET,
        &format!("{base}/"),
        Some(ALICE),
        None,
    )
    .await;
    assert_eq!(&r.body[..], b"viewer for fake");
    // Other owners cannot watch.
    assert_eq!(
        call(&h.router, Method::GET, &format!("{base}/"), Some(BOB), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // Unauthenticated: refused.
    assert_eq!(
        call(&h.router, Method::GET, &format!("{base}/"), None, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );

    // Browser flow: ?access_token= sets a path-scoped cookie and is stripped before forwarding.
    let r = call(
        &h.router,
        Method::GET,
        &format!("{base}/echo?access_token={ALICE}&scale=3"),
        None,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(&r.body[..], b"/echo?scale=3");
    let set = r.headers[header::SET_COOKIE].to_str().unwrap().to_string();
    assert!(
        set.contains(&format!("Path={base}")) && set.contains("HttpOnly"),
        "{set}"
    );
    let cookie = set.split(';').next().unwrap().to_string();
    let req = Request::get(format!("{base}/echo"))
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    let r = send(&h.router, req).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = call(
        &h.router,
        Method::GET,
        &format!("{base}/echo?access_token=wrong-token-0000000"),
        None,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert!(r.headers.get(header::SET_COOKIE).is_none());

    // Disabled streaming => 501.
    let h = harness();
    let id = new_session(&h, ALICE, "sim").await;
    let r = call(
        &h.router,
        Method::GET,
        &format!("/v1/sessions/{id}/stream/"),
        Some(ALICE),
        None,
    )
    .await;
    assert_envelope(&r, StatusCode::NOT_IMPLEMENTED, "unsupported");
}

/// The real macbox-stream mount over a real TCP socket: `/frame` and a WebSocket frame.
#[tokio::test]
async fn real_stream_over_tcp() {
    use futures_util::StreamExt as _;
    let Some(factory) = macbox_server::default_stream_factory() else {
        eprintln!("built without the `stream` feature; skipping");
        return;
    };
    let h = harness_with(|_, _| {}, Some(factory));
    let id = new_session(&h, ALICE, "sim").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = h.router.clone();
    let server = tokio::spawn(async move { axum::serve(listener, router).await });

    // Plain HTTP GET /frame over the socket.
    let frame = tokio::time::timeout(Duration::from_secs(20), async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "GET /v1/sessions/{id}/stream/frame HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {ALICE}\r\nConnection: close\r\n\r\n"
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf).into_owned()
    })
    .await
    .unwrap();
    assert!(frame.starts_with("HTTP/1.1 200"), "{frame}");
    assert!(
        frame
            .to_ascii_lowercase()
            .contains("content-type: image/png"),
        "{frame}"
    );

    // WebSocket with the token in the query string (as a browser would).
    let url = format!("ws://{addr}/v1/sessions/{id}/stream/ws?access_token={ALICE}");
    let (mut ws, _) = tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::connect_async(url),
    )
    .await
    .unwrap()
    .unwrap();
    let msg = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match ws.next().await {
                Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(b))) => return b,
                Some(Ok(_)) => continue,
                other => panic!("unexpected {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    assert!(msg.len() > 16);
    assert_eq!(u32::from_be_bytes(msg[8..12].try_into().unwrap()), 30);
    assert_eq!(u32::from_be_bytes(msg[12..16].try_into().unwrap()), 60);
    assert_eq!(&msg[16..], &png(30, 60)[..]);
    // Input over the socket reaches the backend.
    use futures_util::SinkExt as _;
    ws.send(tokio_tungstenite::tungstenite::Message::Text(
        r#"{"type":"tap","x":5,"y":6}"#.into(),
    ))
    .await
    .unwrap();
    let reply = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(Ok(tokio_tungstenite::tungstenite::Message::Text(t))) = ws.next().await {
                return t.to_string();
            }
        }
    })
    .await
    .unwrap();
    assert!(reply.contains("\"ok\":true"), "{reply}");
    assert!(h
        .factory
        .last()
        .calls
        .lock()
        .unwrap()
        .contains(&"tap 5 6".to_string()));

    // Delete the session while the viewer is still connected: the viewer must lose access.
    let r = call(
        &h.router,
        Method::DELETE,
        &format!("/v1/sessions/{id}"),
        Some(ALICE),
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let sent = ws
        .send(tokio_tungstenite::tungstenite::Message::Text(
            r#"{"type":"tap","x":7,"y":8}"#.into(),
        ))
        .await;
    if sent.is_ok() {
        let reply = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match ws.next().await {
                    Some(Ok(tokio_tungstenite::tungstenite::Message::Text(t))) => {
                        return Some(t.to_string())
                    }
                    Some(Ok(_)) => continue,
                    _ => return None,
                }
            }
        })
        .await
        .unwrap();
        if let Some(reply) = reply {
            assert!(reply.contains("\"ok\":false"), "{reply}");
        }
    }
    let calls = h.factory.last().calls.lock().unwrap().clone();
    assert!(!calls.contains(&"tap 7 8".to_string()), "{calls:?}");
    server.abort();
}

#[tokio::test]
async fn one_session_per_device() {
    let h = harness();
    let body = json!({"backend": "sim", "config": {"remote": {"simulator": "iPhone 17"}}});
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(ALICE),
        Some(body.clone()),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let id = r.json()["id"].as_str().unwrap().to_string();
    // Same device, even for another owner: 409.
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(BOB),
        Some(body.clone()),
    )
    .await;
    assert_envelope(&r, StatusCode::CONFLICT, "conflict");
    // Freed once the first session is gone.
    call(
        &h.router,
        Method::DELETE,
        &format!("/v1/sessions/{id}"),
        Some(ALICE),
        None,
    )
    .await;
    let r = call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(BOB),
        Some(body),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
}

// ------------------------------------------------------------------------------ teardown races

/// Poll `cond` every 10 ms for up to 10 s.
async fn wait_until(what: &str, cond: impl Fn() -> bool) {
    for _ in 0..1000 {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

fn has_event(h: &Harness, e: &str) -> bool {
    h.factory.events.lock().unwrap().iter().any(|x| x == e)
}

fn spawn_call(
    h: &Harness,
    method: Method,
    uri: String,
    body: Option<Value>,
) -> tokio::task::JoinHandle<Resp> {
    let router = h.router.clone();
    tokio::spawn(async move { call(&router, method, &uri, Some(ALICE), body).await })
}

async fn create_on(h: &Harness, token: &str, sim: &str) -> Resp {
    call(
        &h.router,
        Method::POST,
        "/v1/sessions",
        Some(token),
        Some(json!({"backend": "sim", "config": {"remote": {"simulator": sim}}})),
    )
    .await
}

#[tokio::test]
async fn device_stays_reserved_until_shutdown_finishes() {
    let h = harness();
    let r = create_on(&h, ALICE, "gate-shutdown-a").await;
    assert_eq!(r.status, StatusCode::CREATED);
    let id = r.json()["id"].as_str().unwrap().to_string();
    let del = spawn_call(&h, Method::DELETE, format!("/v1/sessions/{id}"), None);
    wait_until("shutdown to start", || has_event(&h, "shutdown-start")).await;
    // The session is gone from the API at once, and cannot be used any more ...
    let r = call(
        &h.router,
        Method::GET,
        &format!("/v1/sessions/{id}"),
        Some(ALICE),
        None,
    )
    .await;
    assert_envelope(&r, StatusCode::NOT_FOUND, "not_found");
    let r = call(
        &h.router,
        Method::POST,
        &format!("/v1/sessions/{id}/tap"),
        Some(ALICE),
        Some(json!({"x": 1, "y": 1})),
    )
    .await;
    assert_envelope(&r, StatusCode::NOT_FOUND, "not_found");
    assert!(h.app.state().sessions.acquire(&id, "alice").is_none());
    // ... but its device stays reserved while the old shutdown is still running.
    let r = create_on(&h, BOB, "gate-shutdown-a").await;
    assert_envelope(&r, StatusCode::CONFLICT, "conflict");
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("still shutting down"),
        "{:?}",
        r.body
    );
    h.factory.gate.add_permits(1);
    let r = del.await.unwrap();
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(r.json()["shutdown"]["ok"], true);
    // Released once the teardown is complete.
    let r = create_on(&h, BOB, "gate-shutdown-a").await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
}

#[tokio::test]
async fn dropped_delete_still_completes_teardown() {
    let h = harness();
    let r = create_on(&h, ALICE, "gate-shutdown-b").await;
    let id = r.json()["id"].as_str().unwrap().to_string();
    let dir = h.tmp.path().join("data/sessions").join(&id);
    assert!(dir.is_dir());
    let del = spawn_call(&h, Method::DELETE, format!("/v1/sessions/{id}"), None);
    wait_until("shutdown to start", || has_event(&h, "shutdown-start")).await;
    // The client goes away: the handler future is dropped mid-teardown.
    del.abort();
    assert!(matches!(del.await, Err(e) if e.is_cancelled()));
    let r = create_on(&h, BOB, "gate-shutdown-b").await;
    assert_envelope(&r, StatusCode::CONFLICT, "conflict");
    // The detached teardown still finishes: device shut down, directory removed, slot freed.
    h.factory.gate.add_permits(1);
    wait_until("teardown to finish", || {
        !dir.exists() && h.factory.shutdowns.load(Ordering::SeqCst) == 1
    })
    .await;
    wait_until("device to be released", || {
        h.app.state().sessions.is_empty()
    })
    .await;
    let mut created = false;
    for _ in 0..100 {
        if create_on(&h, BOB, "gate-shutdown-b").await.status == StatusCode::CREATED {
            created = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(created, "device never released after the detached teardown");
}

#[tokio::test]
async fn delete_during_boot_cancels_boot_before_shutdown() {
    let h = harness();
    let r = create_on(&h, ALICE, "gate-boot-a").await;
    let id = r.json()["id"].as_str().unwrap().to_string();
    let boot = spawn_call(&h, Method::POST, format!("/v1/sessions/{id}/boot"), None);
    wait_until("boot to start", || has_event(&h, "boot-start")).await;
    // DELETE does not wait for the (gated, endless) boot: closing cancels it.
    let r = tokio::time::timeout(
        Duration::from_secs(10),
        call(
            &h.router,
            Method::DELETE,
            &format!("/v1/sessions/{id}"),
            Some(ALICE),
            None,
        ),
    )
    .await
    .expect("DELETE hung behind the in-flight boot");
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let b = boot.await.unwrap();
    assert_envelope(&b, StatusCode::CONFLICT, "conflict");
    // The boot was over before the device was shut down, so nothing is left running.
    let ev = h.factory.events.lock().unwrap().clone();
    let pos = |e: &str| ev.iter().position(|x| x == e).unwrap();
    assert!(pos("boot-end") < pos("shutdown"), "{ev:?}");
}

#[tokio::test]
async fn shutdown_waits_for_detached_teardowns() {
    let h = harness();
    let r = create_on(&h, ALICE, "gate-shutdown-c").await;
    let id = r.json()["id"].as_str().unwrap().to_string();
    let del = spawn_call(&h, Method::DELETE, format!("/v1/sessions/{id}"), None);
    wait_until("shutdown to start", || has_event(&h, "shutdown-start")).await;
    del.abort();
    let app = Arc::new(h.app);
    let a = app.clone();
    let stop = tokio::spawn(async move { a.shutdown().await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !stop.is_finished(),
        "daemon shutdown did not wait for the teardown"
    );
    h.factory.gate.add_permits(1);
    tokio::time::timeout(Duration::from_secs(10), stop)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(h.factory.shutdowns.load(Ordering::SeqCst), 1);
}

// ------------------------------------------------------------------------------ input limits

#[tokio::test]
async fn extension_methods_do_not_grow_metrics() {
    let h = harness();
    for i in 0..20 {
        let req = Request::builder()
            .method(Method::from_bytes(format!("FOO{i}").as_bytes()).unwrap())
            .uri("/x")
            .body(Body::empty())
            .unwrap();
        let r = send(&h.router, req).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    let m = call(&h.router, Method::GET, "/metrics", Some(ALICE), None).await;
    let text = String::from_utf8_lossy(&m.body);
    assert!(!text.contains("FOO"), "{text}");
    assert!(
        text.contains(
            "macboxd_http_requests_total{method=\"other\",route=\"unmatched\",status=\"404\"} 20"
        ),
        "{text}"
    );
}

#[tokio::test]
async fn install_json_body_uses_the_json_limit() {
    let h = harness_with(
        |c, _| {
            c.limits.max_upload_bytes = 1 << 20;
            c.limits.max_json_bytes = 64;
        },
        None,
    );
    let id = new_session(&h, ALICE, "sim").await;
    let big = json!({"build_id": "x".repeat(500)}).to_string();
    // With Content-Length: refused before reading.
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/v1/sessions/{id}/install"))
        .header(header::AUTHORIZATION, format!("Bearer {ALICE}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_LENGTH, big.len())
        .body(Body::from(big.clone()))
        .unwrap();
    assert_envelope(
        &send(&h.router, req).await,
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
    );
    // Streamed without Content-Length: cut off once past the limit.
    let chunks: Vec<std::result::Result<Bytes, std::io::Error>> = big
        .as_bytes()
        .chunks(16)
        .map(|c| Ok(Bytes::copy_from_slice(c)))
        .collect();
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/v1/sessions/{id}/install"))
        .header(header::AUTHORIZATION, format!("Bearer {ALICE}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from_stream(futures_util::stream::iter(chunks)))
        .unwrap();
    assert_envelope(
        &send(&h.router, req).await,
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
    );
    // A small JSON body still works (unknown build => 404).
    let r = call(
        &h.router,
        Method::POST,
        &format!("/v1/sessions/{id}/install"),
        Some(ALICE),
        Some(json!({"build_id": "nope"})),
    )
    .await;
    assert_envelope(&r, StatusCode::NOT_FOUND, "not_found");
}

#[tokio::test]
async fn huge_boot_timeout_override_is_refused() {
    let h = harness();
    for v in [json!(u64::MAX), json!(0)] {
        let r = call(
            &h.router,
            Method::POST,
            "/v1/sessions",
            Some(ALICE),
            Some(json!({"backend": "vphone", "config": {"vphone": {"boot_timeout_secs": v}}})),
        )
        .await;
        assert_envelope(&r, StatusCode::BAD_REQUEST, "config");
    }
    assert!(h.app.state().sessions.is_empty());
}
