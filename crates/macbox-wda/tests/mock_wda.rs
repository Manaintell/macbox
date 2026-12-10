//! Integration tests against a tiny in-process HTTP/1.1 mock of WebDriverAgent.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use macbox_core::{Error, ImageFormat, Point, Swipe};
use macbox_wda::WdaClient;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone)]
struct Req {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Option<Value>,
}

type Handler = Arc<dyn Fn(&Req, &MockState) -> (u16, String) + Send + Sync>;

#[derive(Default)]
struct MockState {
    /// Number of sessions created so far.
    sessions: Mutex<u32>,
    /// Currently valid session id.
    valid: Mutex<Option<String>>,
}

struct Mock {
    url: String,
    log: Arc<Mutex<Vec<Req>>>,
}

impl Mock {
    async fn start(handler: Handler) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("addr"));
        let log = Arc::new(Mutex::new(Vec::new()));
        let state = Arc::new(MockState::default());
        let log2 = log.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else {
                    break;
                };
                let (log, state, handler) = (log2.clone(), state.clone(), handler.clone());
                tokio::spawn(async move {
                    let _ = serve(sock, log, state, handler).await;
                });
            }
        });
        Mock { url, log }
    }

    fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }

    fn routes(&self) -> Vec<String> {
        self.requests()
            .iter()
            .map(|r| format!("{} {}", r.method, r.path))
            .collect()
    }
}

async fn serve(
    mut sock: TcpStream,
    log: Arc<Mutex<Vec<Req>>>,
    state: Arc<MockState>,
    handler: Handler,
) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let method = first.next().unwrap_or("").to_string();
    let path = first.next().unwrap_or("").to_string();
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    let body = if len > 0 {
        serde_json::from_slice(&body[..len]).ok()
    } else {
        None
    };
    let req = Req {
        method,
        path,
        headers,
        body,
    };
    log.lock().unwrap().push(req.clone());
    let (status, text) = handler(&req, &state);
    let resp = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json;charset=UTF-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
    sock.write_all(resp.as_bytes()).await?;
    sock.shutdown().await
}

fn ok(sid: Option<&str>, value: Value) -> (u16, String) {
    (200, json!({"sessionId": sid, "value": value}).to_string())
}

fn err(status: u16, error: &str, message: &str) -> (u16, String) {
    (
        status,
        json!({"sessionId": null, "value": {"error": error, "message": message, "traceback": ""}})
            .to_string(),
    )
}

/// A WDA-like handler: POST /session creates "S1", "S2", ...; session routes with a stale id
/// get 404 "invalid session id"; everything else returns `value: null`.
fn wda_like(extra: impl Fn(&Req) -> Option<(u16, String)> + Send + Sync + 'static) -> Handler {
    Arc::new(move |req, st| {
        if req.method == "POST" && req.path == "/session" {
            let mut n = st.sessions.lock().unwrap();
            *n += 1;
            let sid = format!("S{n}");
            *st.valid.lock().unwrap() = Some(sid.clone());
            return ok(
                Some(&sid),
                json!({"sessionId": sid, "capabilities": {"device": "iphone"}}),
            );
        }
        if let Some(rest) = req.path.strip_prefix("/session/") {
            let sid = rest.split('/').next().unwrap_or("");
            if st.valid.lock().unwrap().as_deref() != Some(sid) {
                return err(404, "invalid session id", "Session does not exist");
            }
        }
        if let Some(r) = extra(req) {
            return r;
        }
        ok(None, Value::Null)
    })
}

fn fake_png(w: u32, h: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&w.to_be_bytes());
    png.extend_from_slice(&h.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png
}

fn client(m: &Mock) -> WdaClient {
    WdaClient::new(m.url.clone()).with_timeout(Duration::from_secs(5))
}

#[tokio::test]
async fn status_and_screenshot_and_source_need_no_session() {
    let png = fake_png(1170, 2532);
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
    let m = Mock::start(wda_like(move |r| match r.path.as_str() {
        "/status" => Some(ok(None, json!({"ready": true, "message": "WebDriverAgent is ready to accept commands"}))),
        "/screenshot" => Some(ok(None, json!(b64))),
        "/source?format=json" => Some(ok(
            None,
            json!({"type": "Application", "label": "Demo", "rect": {"x":0,"y":0,"width":390,"height":844},
                   "isEnabled": "1", "isVisible": "1",
                   "children": [{"type": "Button", "label": "Go", "rect": {"x":1,"y":2,"width":3,"height":4}, "isEnabled": "1", "isVisible": "1"}]}),
        )),
        _ => None,
    }))
    .await;
    let c = client(&m);

    let st = c.status().await.unwrap();
    assert_eq!(st["ready"], true);

    let shot = c.screenshot().await.unwrap();
    assert_eq!(shot.format, ImageFormat::Png);
    assert_eq!((shot.width, shot.height), (1170, 2532));
    assert_eq!(shot.data, png);

    let tree = c.ui_tree().await.unwrap();
    assert_eq!(tree.role, "Application");
    assert_eq!(tree.find("Go").unwrap().role, "Button");

    assert_eq!(
        m.routes(),
        vec!["GET /status", "GET /screenshot", "GET /source?format=json"]
    );
    assert!(c.cached_session().await.is_none());
}

#[tokio::test]
async fn session_routes_and_bodies() {
    let m = Mock::start(wda_like(|r| {
        if r.path.ends_with("/wda/apps/terminate") {
            Some(ok(None, json!(false)))
        } else {
            None
        }
    }))
    .await;
    let c = client(&m);

    c.tap(Point { x: 10.5, y: 20.0 }).await.unwrap();
    c.swipe(Swipe {
        from: Point { x: 100.0, y: 600.0 },
        to: Point { x: 100.0, y: 200.0 },
        duration: 0.5,
    })
    .await
    .unwrap();
    c.type_text("hello\n").await.unwrap();
    c.press_button("volume-up").await.unwrap();
    c.press_button("home").await.unwrap();
    c.launch_app("com.example.app").await.unwrap();
    c.terminate_app("com.example.app").await.unwrap();

    let reqs = m.requests();
    let routes: Vec<String> = reqs
        .iter()
        .map(|r| format!("{} {}", r.method, r.path))
        .collect();
    assert_eq!(
        routes,
        vec![
            "POST /session",
            "POST /session/S1/wda/tap",
            "POST /session/S1/actions",
            "POST /session/S1/wda/keys",
            "POST /session/S1/wda/pressButton",
            "POST /session/S1/wda/pressButton",
            "POST /session/S1/wda/apps/launch",
            "POST /session/S1/wda/apps/terminate",
        ]
    );
    let body = |i: usize| reqs[i].body.clone().unwrap();
    assert_eq!(body(0), json!({"capabilities": {"alwaysMatch": {}}}));
    assert_eq!(body(1), json!({"x": 10.5, "y": 20.0}));
    let acts = &body(2)["actions"][0]["actions"];
    assert_eq!(
        acts[0],
        json!({"type": "pointerMove", "duration": 0, "x": 100.0, "y": 600.0})
    );
    assert_eq!(
        acts[2],
        json!({"type": "pointerMove", "duration": 500, "x": 100.0, "y": 200.0})
    );
    assert_eq!(body(3), json!({"value": ["hello\n"]}));
    assert_eq!(body(4), json!({"name": "volumeup"}));
    assert_eq!(body(5), json!({"name": "home"}));
    assert_eq!(body(6), json!({"bundleId": "com.example.app"}));
    assert_eq!(body(7), json!({"bundleId": "com.example.app"}));

    // Every request with a body carries Content-Length and is never chunked.
    for r in &reqs {
        assert!(
            r.headers.contains_key("content-length"),
            "{} {} missing content-length",
            r.method,
            r.path
        );
        assert!(
            !r.headers.contains_key("transfer-encoding"),
            "{} {} is chunked",
            r.method,
            r.path
        );
        assert_eq!(
            r.headers.get("content-type").map(String::as_str),
            Some("application/json")
        );
    }
    assert_eq!(c.cached_session().await.as_deref(), Some("S1"));
}

#[tokio::test]
async fn power_toggles_lock_without_session() {
    let locked = Arc::new(Mutex::new(false));
    let l2 = locked.clone();
    let m = Mock::start(wda_like(move |r| {
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/wda/locked") => Some(ok(None, json!(*l2.lock().unwrap()))),
            ("POST", "/wda/lock") => {
                *l2.lock().unwrap() = true;
                Some(ok(None, Value::Null))
            }
            ("POST", "/wda/unlock") => {
                *l2.lock().unwrap() = false;
                Some(ok(None, Value::Null))
            }
            _ => None,
        }
    }))
    .await;
    let c = client(&m);
    c.press_button("power").await.unwrap();
    assert!(*locked.lock().unwrap());
    c.press_button("power").await.unwrap();
    assert!(!*locked.lock().unwrap());
    assert_eq!(
        m.routes(),
        vec![
            "GET /wda/locked",
            "POST /wda/lock",
            "GET /wda/locked",
            "POST /wda/unlock"
        ]
    );
    assert_eq!(m.requests()[1].body, Some(json!({})));
}

#[tokio::test]
async fn unknown_button_makes_no_request() {
    let m = Mock::start(wda_like(|_| None)).await;
    let c = client(&m);
    assert!(matches!(
        c.press_button("siri").await,
        Err(Error::Unsupported { .. })
    ));
    assert!(m.routes().is_empty());
}

#[tokio::test]
async fn recreates_session_and_retries_once_on_invalid_session() {
    // The first session dies after it is created: the first tap on S1 gets "invalid session id".
    let m = Mock::start(Arc::new(|req: &Req, st: &MockState| {
        if req.method == "POST" && req.path == "/session" {
            let mut n = st.sessions.lock().unwrap();
            *n += 1;
            let sid = format!("S{n}");
            // S1 is immediately invalid (simulates WDA restart); S2 sticks.
            *st.valid.lock().unwrap() = if *n == 1 { None } else { Some(sid.clone()) };
            return ok(Some(&sid), json!({"sessionId": sid}));
        }
        if let Some(rest) = req.path.strip_prefix("/session/") {
            let sid = rest.split('/').next().unwrap_or("");
            if st.valid.lock().unwrap().as_deref() != Some(sid) {
                return err(404, "invalid session id", "Session does not exist");
            }
        }
        ok(None, Value::Null)
    }))
    .await;
    let c = client(&m);
    c.tap(Point { x: 1.0, y: 2.0 }).await.unwrap();
    assert_eq!(
        m.routes(),
        vec![
            "POST /session",
            "POST /session/S1/wda/tap",
            "POST /session",
            "POST /session/S2/wda/tap"
        ]
    );
    assert_eq!(c.cached_session().await.as_deref(), Some("S2"));
}

#[tokio::test]
async fn second_invalid_session_is_surfaced() {
    // Every session is invalid: exactly one retry, then a Protocol error.
    let m = Mock::start(Arc::new(|req: &Req, st: &MockState| {
        if req.method == "POST" && req.path == "/session" {
            let mut n = st.sessions.lock().unwrap();
            *n += 1;
            return ok(None, json!({"sessionId": format!("S{n}")}));
        }
        err(404, "invalid session id", "Session does not exist")
    }))
    .await;
    let c = client(&m);
    let e = c.type_text("x").await.unwrap_err();
    match e {
        Error::Protocol(msg) => assert!(msg.contains("invalid session id"), "{msg}"),
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(m.routes().len(), 4);
}

#[tokio::test]
async fn in_flight_kill_is_not_replayed_for_gestures() {
    // Regression: WDA answers requests that were running when the session was killed with
    // "invalid session id" + "...was deleted while this request was still pending". The tap
    // may already have happened, so it must not be sent again.
    let m = Mock::start(Arc::new(|req: &Req, st: &MockState| {
        if req.method == "POST" && req.path == "/session" {
            let mut n = st.sessions.lock().unwrap();
            *n += 1;
            return ok(None, json!({"sessionId": format!("S{n}")}));
        }
        if req.path.starts_with("/session/S1/") {
            return err(
                404,
                "invalid session id",
                "Session S1 was deleted while this request was still pending",
            );
        }
        ok(None, Value::Null)
    }))
    .await;
    let c = client(&m);
    let e = c.tap(Point { x: 1.0, y: 2.0 }).await.unwrap_err();
    assert!(e.to_string().contains("not replayed"), "{e}");
    assert_eq!(
        m.routes(),
        vec!["POST /session", "POST /session/S1/wda/tap"]
    );
    assert_eq!(c.cached_session().await, None);
    // The next call gets a fresh session.
    c.type_text("hi").await.unwrap();
    assert_eq!(
        m.routes()[2..],
        ["POST /session", "POST /session/S2/wda/keys"]
    );
    // Idempotent calls are still retried after an in-flight kill.
    let m = Mock::start(Arc::new(|req: &Req, st: &MockState| {
        if req.method == "POST" && req.path == "/session" {
            let mut n = st.sessions.lock().unwrap();
            *n += 1;
            return ok(None, json!({"sessionId": format!("S{n}")}));
        }
        if req.path.starts_with("/session/S1/") {
            return err(
                404,
                "invalid session id",
                "Session S1 was deleted while this request was still pending",
            );
        }
        ok(None, Value::Null)
    }))
    .await;
    let c = client(&m);
    c.launch_app("com.example.App").await.unwrap();
    assert_eq!(
        m.routes(),
        vec![
            "POST /session",
            "POST /session/S1/wda/apps/launch",
            "POST /session",
            "POST /session/S2/wda/apps/launch"
        ]
    );
}

#[tokio::test]
async fn other_404_is_not_retried() {
    let m = Mock::start(wda_like(|r| {
        r.path
            .ends_with("/wda/tap")
            .then(|| err(404, "unknown command", "Unhandled endpoint"))
    }))
    .await;
    let c = client(&m);
    let e = c.tap(Point { x: 1.0, y: 1.0 }).await.unwrap_err();
    assert!(
        matches!(&e, Error::Protocol(m) if m.contains("unknown command") && m.contains("404")),
        "{e}"
    );
    assert_eq!(
        m.routes(),
        vec!["POST /session", "POST /session/S1/wda/tap"]
    );
}

#[tokio::test]
async fn ensure_session_validates_and_recreates() {
    let m = Mock::start(wda_like(|_| None)).await;
    let c = client(&m);
    assert_eq!(c.ensure_session().await.unwrap(), "S1");
    assert_eq!(c.ensure_session().await.unwrap(), "S1");
    // Another client creates a session, which kills S1 (WDA keeps only one).
    let other = client(&m);
    assert_eq!(other.ensure_session().await.unwrap(), "S2");
    assert_eq!(c.ensure_session().await.unwrap(), "S3");
    assert_eq!(
        m.routes(),
        vec![
            "POST /session",
            "GET /session/S1",
            "POST /session",
            "GET /session/S1",
            "POST /session"
        ]
    );
}

#[tokio::test]
async fn session_id_from_envelope_fallback() {
    let m = Mock::start(Arc::new(|req: &Req, _st: &MockState| {
        if req.path == "/session" {
            return ok(Some("TOP"), json!({"capabilities": {}}));
        }
        ok(None, Value::Null)
    }))
    .await;
    let c = client(&m);
    c.launch_app("com.x").await.unwrap();
    assert_eq!(
        m.routes(),
        vec!["POST /session", "POST /session/TOP/wda/apps/launch"]
    );
}

#[tokio::test]
async fn error_bodies_map_to_protocol() {
    let m = Mock::start(Arc::new(|req: &Req, _st: &MockState| {
        match req.path.as_str() {
            "/screenshot" => err(500, "unable to capture screen", "boom"),
            "/source?format=json" => (502, "<html>bad gateway</html>".to_string()),
            "/status" => (200, "not json".to_string()),
            _ => ok(None, Value::Null),
        }
    }))
    .await;
    let c = client(&m);
    match c.screenshot().await {
        Err(Error::Protocol(msg)) => {
            assert!(
                msg.contains("500")
                    && msg.contains("unable to capture screen")
                    && msg.contains("boom"),
                "{msg}"
            )
        }
        other => panic!("unexpected {other:?}"),
    }
    match c.ui_tree().await {
        Err(Error::Protocol(msg)) => {
            assert!(msg.contains("502") && msg.contains("bad gateway"), "{msg}")
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(matches!(c.status().await, Err(Error::Protocol(_))));
}

#[tokio::test]
async fn wait_ready_polls_until_ready() {
    let calls = Arc::new(Mutex::new(0u32));
    let c2 = calls.clone();
    let m = Mock::start(Arc::new(move |_req: &Req, _st: &MockState| {
        let mut n = c2.lock().unwrap();
        *n += 1;
        if *n < 3 {
            err(500, "unknown error", "starting")
        } else {
            ok(None, json!({"ready": true}))
        }
    }))
    .await;
    client(&m)
        .wait_ready(Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(*calls.lock().unwrap(), 3);
}

#[tokio::test]
async fn wait_ready_times_out() {
    let m = Mock::start(Arc::new(|_req: &Req, _st: &MockState| {
        ok(None, json!({"ready": false}))
    }))
    .await;
    let start = std::time::Instant::now();
    let e = client(&m)
        .wait_ready(Duration::from_millis(700))
        .await
        .unwrap_err();
    assert!(matches!(e, Error::Timeout(..)), "{e}");
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn wait_ready_times_out_when_nothing_listens() {
    // Bind then drop to get a port with (very likely) nothing listening.
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap().port()
    };
    let c =
        WdaClient::new(format!("http://127.0.0.1:{port}")).with_timeout(Duration::from_millis(200));
    let e = c.wait_ready(Duration::from_millis(600)).await.unwrap_err();
    assert!(matches!(e, Error::Timeout(..)), "{e}");
}

#[tokio::test]
async fn request_timeout_maps_to_timeout() {
    // A server that accepts but never answers.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((s, _)) = listener.accept().await {
            held.push(s);
        }
    });
    let c = WdaClient::new(url).with_timeout(Duration::from_millis(300));
    assert!(matches!(c.status().await, Err(Error::Timeout(..))));
}
