//! Integration tests: real axum server on 127.0.0.1:0, real HTTP / WebSocket clients, fake backend.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, ImageFormat, LogLine, LogQuery, Platform, Point,
    Result, Screenshot, Swipe, UiNode,
};
use macbox_stream::{
    router, secured_router, EmbedConfig, EmbedOrigins, InputReply, StreamConfig, StreamHub,
    ViewerGuard,
};
use tokio_tungstenite::tungstenite::Message;

const TEST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// A different PNG every call.
    ChangingPng,
    /// A different JPEG every call.
    ChangingJpeg,
    /// The same PNG every call.
    Static,
    /// Every screenshot fails with a protocol error.
    Fail,
    /// Every screenshot fails as unsupported.
    Unsupported,
    /// Screenshots never complete.
    Hang,
}

#[derive(Debug, Clone, PartialEq)]
enum Call {
    Tap(Point),
    Swipe(Swipe),
    Text(String),
    Button(String),
}

struct Fake {
    mode: Mutex<Mode>,
    shots: AtomicU64,
    calls: Mutex<Vec<Call>>,
}

impl Fake {
    fn new(mode: Mode) -> Arc<Self> {
        Arc::new(Fake {
            mode: Mutex::new(mode),
            shots: AtomicU64::new(0),
            calls: Mutex::new(Vec::new()),
        })
    }
    fn set_mode(&self, m: Mode) {
        *self.mode.lock().unwrap() = m;
    }
    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

fn png(n: u64) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    v.extend_from_slice(&390u32.to_be_bytes());
    v.extend_from_slice(&844u32.to_be_bytes());
    v.extend_from_slice(&[8, 6, 0, 0, 0]);
    v.extend_from_slice(&n.to_be_bytes());
    v
}

fn jpeg(n: u64) -> Vec<u8> {
    let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    j.extend_from_slice(&[0u8; 14]);
    j.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    j.extend_from_slice(&2796u16.to_be_bytes());
    j.extend_from_slice(&1290u16.to_be_bytes());
    j.extend_from_slice(&[0u8; 10]);
    j.extend_from_slice(&n.to_be_bytes());
    j
}

fn unsupported(op: &str) -> Error {
    Error::unsupported("fake", op)
}

#[async_trait]
impl DeviceBackend for Fake {
    fn name(&self) -> &str {
        "fake"
    }
    async fn boot(&self) -> Result<()> {
        Ok(())
    }
    async fn status(&self) -> Result<BackendStatus> {
        Ok(BackendStatus {
            backend: "fake".into(),
            platform: Platform::Ios,
            ready: true,
            detail: String::new(),
        })
    }
    async fn install(&self, _: &Artifact) -> Result<()> {
        Err(unsupported("install"))
    }
    async fn launch(&self, _: &str) -> Result<()> {
        Err(unsupported("launch"))
    }
    async fn terminate(&self, _: &str) -> Result<()> {
        Err(unsupported("terminate"))
    }
    async fn screenshot(&self) -> Result<Screenshot> {
        let n = self.shots.fetch_add(1, Ordering::SeqCst) + 1;
        let mode = *self.mode.lock().unwrap();
        match mode {
            Mode::ChangingPng => Ok(Screenshot::from_bytes(png(n))),
            Mode::ChangingJpeg => Ok(Screenshot::from_bytes(jpeg(n))),
            Mode::Static => Ok(Screenshot::from_bytes(png(0))),
            Mode::Fail => Err(Error::protocol("device went away")),
            Mode::Unsupported => Err(unsupported("screenshot")),
            Mode::Hang => {
                std::future::pending::<()>().await;
                unreachable!()
            }
        }
    }
    async fn tap(&self, at: Point) -> Result<()> {
        self.calls.lock().unwrap().push(Call::Tap(at));
        Ok(())
    }
    async fn swipe(&self, swipe: Swipe) -> Result<()> {
        self.calls.lock().unwrap().push(Call::Swipe(swipe));
        Ok(())
    }
    async fn type_text(&self, text: &str) -> Result<()> {
        self.calls.lock().unwrap().push(Call::Text(text.into()));
        Ok(())
    }
    async fn press_button(&self, button: &str) -> Result<()> {
        if button != "home" {
            return Err(unsupported(&format!("button '{button}'")));
        }
        self.calls.lock().unwrap().push(Call::Button(button.into()));
        Ok(())
    }
    async fn ui_tree(&self) -> Result<UiNode> {
        Err(unsupported("ui_tree"))
    }
    async fn logs(&self, _: &LogQuery) -> Result<Vec<LogLine>> {
        Ok(vec![])
    }
    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }
}

fn fast_cfg() -> StreamConfig {
    StreamConfig {
        min_interval: Duration::from_millis(20),
        max_interval: Duration::from_millis(200),
        idle_stop_after: Duration::from_millis(300),
    }
}

async fn serve(hub: Arc<StreamHub>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(hub)).await.unwrap();
    });
    addr
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

fn hub_with(fake: &Arc<Fake>, cfg: StreamConfig) -> Arc<StreamHub> {
    Arc::new(StreamHub::new(fake.clone() as Arc<dyn DeviceBackend>, cfg))
}

async fn within<F: std::future::Future>(f: F) -> F::Output {
    tokio::time::timeout(TEST_TIMEOUT, f)
        .await
        .expect("test timed out")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frame_serves_png_with_mime_and_bytes() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        let resp = client()
            .get(format!("http://{addr}/frame"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["content-type"], "image/png");
        assert_eq!(resp.headers()["x-frame-width"], "390");
        assert_eq!(resp.headers()["x-frame-height"], "844");
        let seq: u64 = resp.headers()["x-frame-seq"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(seq >= 1);
        let body = resp.bytes().await.unwrap();
        assert!(body.starts_with(b"\x89PNG\r\n\x1a\n"));
        let n = u64::from_be_bytes(body[body.len() - 8..].try_into().unwrap());
        assert!(n >= 1 && n <= fake.shots.load(Ordering::SeqCst));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frame_static_screen_is_prompt_cold_and_after_idle() {
    within(async {
        let fake = Fake::new(Mode::Static);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        for _ in 0..2 {
            let t = std::time::Instant::now();
            let resp = client()
                .get(format!("http://{addr}/frame"))
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), 200);
            assert!(resp.headers().contains_key("x-frame-age-ms"));
            assert!(
                t.elapsed() < Duration::from_secs(2),
                "took {:?}",
                t.elapsed()
            );
            // Let the poller go idle so the second request is a cold restart.
            tokio::time::sleep(Duration::from_millis(900)).await;
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frame_after_idle_with_failing_backend_is_503_not_stale() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let hub = hub_with(&fake, fast_cfg());
        let addr = serve(hub.clone()).await;
        let resp = client()
            .get(format!("http://{addr}/frame"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(!hub.is_polling());
        fake.set_mode(Mode::Fail);
        let resp = client()
            .get(format!("http://{addr}/frame"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 503);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frame_serves_jpeg_mime() {
    within(async {
        let fake = Fake::new(Mode::ChangingJpeg);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        let resp = client()
            .get(format!("http://{addr}/frame"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["content-type"], "image/jpeg");
        assert_eq!(resp.headers()["x-frame-width"], "1290");
        let body = resp.bytes().await.unwrap();
        assert!(body.starts_with(&[0xFF, 0xD8, 0xFF]));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frame_503_when_backend_fails() {
    within(async {
        let fake = Fake::new(Mode::Fail);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        let resp = client()
            .get(format!("http://{addr}/frame"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 503);
        let v: serde_json::Value = resp.json().await.unwrap();
        assert!(
            v["error"].as_str().unwrap().contains("device went away"),
            "{v}"
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frame_bounded_when_backend_hangs() {
    within(async {
        let fake = Fake::new(Mode::Hang);
        let hub = Arc::new(StreamHub::with_screenshot_timeout(
            fake.clone() as Arc<dyn DeviceBackend>,
            fast_cfg(),
            Duration::from_millis(200),
        ));
        let addr = serve(hub.clone()).await;
        let t = std::time::Instant::now();
        let resp = client()
            .get(format!("http://{addr}/frame"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 503);
        assert!(t.elapsed() < Duration::from_secs(3));
        assert!(hub.health().last_error.unwrap().contains("timed out"));
    })
    .await;
}

/// Find `needle` in `hay`.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Parse one multipart part from the front of `buf`; returns (headers, body, consumed).
fn parse_part(buf: &[u8]) -> Option<(String, Vec<u8>, usize)> {
    let head_end = find(buf, b"\r\n\r\n")?;
    let head = std::str::from_utf8(&buf[..head_end]).unwrap().to_string();
    let len: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .expect("Content-Length header")
        .parse()
        .unwrap();
    let start = head_end + 4;
    if buf.len() < start + len + 2 {
        return None;
    }
    assert_eq!(
        &buf[start + len..start + len + 2],
        b"\r\n",
        "part must end with CRLF"
    );
    Some((head, buf[start..start + len].to_vec(), start + len + 2))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mjpeg_emits_two_boundary_delimited_parts() {
    within(async {
        let fake = Fake::new(Mode::ChangingJpeg);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        let mut resp = client()
            .get(format!("http://{addr}/mjpeg"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(
            resp.headers()["content-type"],
            "multipart/x-mixed-replace; boundary=macboxframe"
        );
        let mut buf = Vec::new();
        let mut parts = Vec::new();
        while parts.len() < 2 {
            let chunk = resp.chunk().await.unwrap().expect("stream ended early");
            buf.extend_from_slice(&chunk);
            while let Some((head, body, used)) = parse_part(&buf) {
                buf.drain(..used);
                parts.push((head, body));
            }
        }
        let mut seqs = Vec::new();
        for (head, body) in &parts {
            assert!(head.starts_with("--macboxframe\r\n"), "{head}");
            assert!(head.contains("Content-Type: image/jpeg"), "{head}");
            assert!(body.starts_with(&[0xFF, 0xD8, 0xFF]));
            seqs.push(
                head.lines()
                    .find_map(|l| l.strip_prefix("X-Frame-Seq: "))
                    .unwrap()
                    .parse::<u64>()
                    .unwrap(),
            );
        }
        assert!(seqs[1] > seqs[0], "{seqs:?}");
        assert_ne!(parts[0].1, parts[1].1);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mjpeg_png_frames_use_png_part_type() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        let mut resp = client()
            .get(format!("http://{addr}/mjpeg"))
            .send()
            .await
            .unwrap();
        let mut buf = Vec::new();
        loop {
            buf.extend_from_slice(&resp.chunk().await.unwrap().unwrap());
            if let Some((head, body, _)) = parse_part(&buf) {
                assert!(head.contains("Content-Type: image/png"));
                assert!(body.starts_with(b"\x89PNG"));
                break;
            }
        }
    })
    .await;
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn ws_connect(addr: SocketAddr) -> Ws {
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    ws
}

/// Next binary frame, skipping pings.
async fn next_binary(ws: &mut Ws) -> Vec<u8> {
    loop {
        match ws.next().await.expect("ws ended").unwrap() {
            Message::Binary(b) => return b.to_vec(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
}

/// Next text reply, skipping frames and pings.
async fn next_reply(ws: &mut Ws) -> InputReply {
    loop {
        match ws.next().await.expect("ws ended").unwrap() {
            Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
            Message::Binary(_) | Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_sends_header_and_bytes_and_forwards_input() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let hub = hub_with(&fake, fast_cfg());
        let addr = serve(hub.clone()).await;
        let mut ws = ws_connect(addr).await;

        let msg = next_binary(&mut ws).await;
        assert!(msg.len() > 16);
        let seq = u64::from_be_bytes(msg[0..8].try_into().unwrap());
        let w = u32::from_be_bytes(msg[8..12].try_into().unwrap());
        let h = u32::from_be_bytes(msg[12..16].try_into().unwrap());
        assert!(seq >= 1);
        assert_eq!((w, h), (390, 844));
        assert!(msg[16..].starts_with(b"\x89PNG\r\n\x1a\n"));
        let n = u64::from_be_bytes(msg[msg.len() - 8..].try_into().unwrap());
        assert!(n >= 1);

        // A second frame carries a higher seq.
        let msg2 = next_binary(&mut ws).await;
        assert!(u64::from_be_bytes(msg2[0..8].try_into().unwrap()) > seq);

        ws.send(Message::Text(r#"{"type":"tap","x":12.5,"y":40}"#.into()))
            .await
            .unwrap();
        assert_eq!(next_reply(&mut ws).await, InputReply::ok());
        assert_eq!(fake.calls(), vec![Call::Tap(Point { x: 12.5, y: 40.0 })]);

        ws.send(Message::Text(
            r#"{"type":"swipe","x1":1,"y1":2,"x2":3,"y2":400,"duration":0.5}"#.into(),
        ))
        .await
        .unwrap();
        ws.send(Message::Text(r#"{"type":"text","text":"héllo"}"#.into()))
            .await
            .unwrap();
        ws.send(Message::Text(r#"{"type":"button","name":"home"}"#.into()))
            .await
            .unwrap();
        // Replies arrive in request order.
        for _ in 0..3 {
            assert_eq!(next_reply(&mut ws).await, InputReply::ok());
        }
        let calls = fake.calls();
        assert_eq!(calls.len(), 4);
        assert_eq!(
            calls[1],
            Call::Swipe(Swipe {
                from: Point { x: 1.0, y: 2.0 },
                to: Point { x: 3.0, y: 400.0 },
                duration: 0.5
            })
        );
        assert_eq!(calls[2], Call::Text("héllo".into()));
        assert_eq!(calls[3], Call::Button("home".into()));
        ws.close(None).await.ok();
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_rejects_invalid_input_and_reports_backend_errors() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        let mut ws = ws_connect(addr).await;
        let long = format!(r#"{{"type":"text","text":"{}"}}"#, "a".repeat(4097));
        let cases = [
            r#"{"type":"tap","x":-1,"y":5}"#.to_string(),
            r#"{"type":"tap","x":1e999,"y":5}"#.to_string(),
            r#"{"type":"zoom"}"#.to_string(),
            "garbage".to_string(),
            long,
        ];
        for c in &cases {
            ws.send(Message::Text(c.as_str().into())).await.unwrap();
            let r = next_reply(&mut ws).await;
            assert!(!r.ok, "accepted {c}");
            assert!(r.error.is_some());
        }
        ws.send(Message::Binary(vec![1, 2, 3].into()))
            .await
            .unwrap();
        assert!(!next_reply(&mut ws).await.ok);
        // Valid but unsupported by the backend: reply error, socket stays open.
        ws.send(Message::Text(r#"{"type":"button","name":"siri"}"#.into()))
            .await
            .unwrap();
        let r = next_reply(&mut ws).await;
        assert!(!r.ok);
        assert!(r.error.unwrap().contains("siri"));
        ws.send(Message::Text(r#"{"type":"tap","x":0,"y":0}"#.into()))
            .await
            .unwrap();
        assert!(next_reply(&mut ws).await.ok);
        assert_eq!(fake.calls(), vec![Call::Tap(Point { x: 0.0, y: 0.0 })]);
    })
    .await;
}

/// Wait for a close frame (skipping data); returns its code.
async fn expect_close(ws: &mut Ws) -> (u16, String) {
    loop {
        match ws.next().await {
            Some(Ok(Message::Close(Some(cf)))) => {
                return (u16::from(cf.code), cf.reason.to_string())
            }
            Some(Ok(Message::Close(None))) | None => panic!("closed without close frame"),
            Some(Ok(_)) => {}
            Some(Err(e)) => panic!("ws error {e}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_closes_on_backend_failure() {
    within(async {
        let fake = Fake::new(Mode::Fail);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        let mut ws = ws_connect(addr).await;
        let (code, reason) = expect_close(&mut ws).await;
        assert_eq!(code, 1011);
        assert!(reason.contains("device went away"), "{reason}");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_closes_immediately_on_unsupported_screenshot() {
    within(async {
        let fake = Fake::new(Mode::Unsupported);
        let hub = hub_with(&fake, fast_cfg());
        let addr = serve(hub.clone()).await;
        let mut ws = ws_connect(addr).await;
        let (code, reason) = expect_close(&mut ws).await;
        assert_eq!(code, 1011);
        assert!(reason.contains("unsupported"), "{reason}");
        assert!(hub.health().fatal);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn poller_stops_without_subscribers_and_restarts() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let hub = hub_with(&fake, fast_cfg());
        assert!(!hub.is_polling());
        assert_eq!(hub.captures(), 0);

        let mut rx = hub.subscribe();
        assert!(hub.is_polling());
        rx.changed().await.unwrap();
        rx.changed().await.unwrap();
        // Still running past idle_stop_after while a receiver is alive.
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(hub.is_polling());
        drop(rx);

        // idle_stop_after = 300ms; allow for an in-flight sleep of up to max_interval.
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert!(!hub.is_polling());
        let shots = fake.shots.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(
            fake.shots.load(Ordering::SeqCst),
            shots,
            "poller kept capturing with no viewers"
        );

        // On-demand restart yields a fresh frame with a higher seq.
        let before = hub.latest().await.unwrap().seq;
        assert!(hub.is_polling());
        assert!(fake.shots.load(Ordering::SeqCst) > shots);
        let _ = before;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn latest_after_idle_returns_fresh_frame_even_if_unchanged() {
    within(async {
        let fake = Fake::new(Mode::Static);
        let hub = hub_with(&fake, fast_cfg());
        let first = hub.latest().await.unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(!hub.is_polling());
        let t = std::time::Instant::now();
        let second = hub.latest().await.unwrap();
        assert!(t.elapsed() < Duration::from_secs(2));
        assert!(second.seq > first.seq);
        assert!(second.captured_at > first.captured_at);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unchanged_frames_back_off_and_input_speeds_up() {
    within(async {
        let fake = Fake::new(Mode::Static);
        let cfg = StreamConfig {
            min_interval: Duration::from_millis(10),
            max_interval: Duration::from_secs(5),
            idle_stop_after: Duration::from_secs(30),
        };
        let hub = hub_with(&fake, cfg);
        let mut rx = hub.subscribe();
        rx.changed().await.unwrap();
        let seq = rx.borrow().as_ref().unwrap().seq;
        // Back-off: 10,20,40,...,1280ms is ~2.5s of intervals for 8 captures. Without back-off a
        // 10ms poller would make ~250 captures in that time.
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let n = fake.shots.load(Ordering::SeqCst);
        assert!(
            n <= 12,
            "expected backed-off polling, got {n} captures in 2.5s"
        );
        // Unchanged frames are not republished.
        assert_eq!(rx.borrow().as_ref().unwrap().seq, seq);
        assert!(!rx.has_changed().unwrap());

        // Input wakes the poller right away; a changed screen is published promptly.
        fake.set_mode(Mode::ChangingPng);
        let before = fake.shots.load(Ordering::SeqCst);
        hub.notify_input();
        tokio::time::timeout(Duration::from_millis(1500), rx.changed())
            .await
            .expect("no prompt frame")
            .unwrap();
        assert!(fake.shots.load(Ordering::SeqCst) > before);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn poller_recovers_after_failures() {
    within(async {
        let fake = Fake::new(Mode::Fail);
        let hub = hub_with(&fake, fast_cfg());
        let mut rx = hub.subscribe();
        let mut health = hub.subscribe_health();
        health.wait_for(|h| h.fatal).await.unwrap();
        fake.set_mode(Mode::ChangingPng);
        rx.changed().await.unwrap();
        assert!(rx.borrow().is_some());
        health
            .wait_for(|h| !h.fatal && h.consecutive_failures == 0)
            .await
            .unwrap();
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_hub_stops_poller() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let hub = hub_with(&fake, fast_cfg());
        let mut rx = hub.subscribe();
        rx.changed().await.unwrap();
        drop(hub);
        // The watch sender goes away once the poller exits.
        while rx.changed().await.is_ok() {}
        let shots = fake.shots.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(fake.shots.load(Ordering::SeqCst), shots);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn viewer_page_is_served() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        let resp = client()
            .get(format!("http://{addr}/"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert!(resp.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html"));
        assert!(resp.headers().contains_key("content-security-policy"));
        let body = resp.text().await.unwrap();
        assert!(body.contains("<canvas"));
        assert!(body.contains("'ws'"));
        // Serving the viewer does not by itself start capture.
        assert_eq!(fake.shots.load(Ordering::SeqCst), 0);
    })
    .await;
}

#[test]
fn subscribe_outside_runtime_does_not_panic() {
    let fake = Fake::new(Mode::ChangingPng);
    let hub = StreamHub::new(
        fake.clone() as Arc<dyn DeviceBackend>,
        StreamConfig::default(),
    );
    let rx = hub.subscribe();
    assert!(rx.borrow().is_none());
    assert!(!hub.is_polling());
    let _ = ImageFormat::Png;
}

// ------------------------------------------------------------------------- guarded_router

async fn serve_guarded(hub: Arc<StreamHub>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = macbox_stream::guarded_router(
        hub,
        macbox_stream::ViewerGuard {
            loopback_host_only: true,
        },
    );
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    addr
}

async fn ws_connect_with_origin(
    addr: SocketAddr,
    origin: &str,
) -> std::result::Result<Ws, tokio_tungstenite::tungstenite::Error> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut req = format!("ws://{addr}/ws").into_client_request().unwrap();
    req.headers_mut().insert("origin", origin.parse().unwrap());
    tokio_tungstenite::connect_async(req)
        .await
        .map(|(ws, _)| ws)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guarded_viewer_refuses_cross_site_ws_and_rebound_host() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve_guarded(hub_with(&fake, fast_cfg())).await;
        // Cross-site WebSocket hijacking: a foreign page's handshake is refused before upgrade.
        match ws_connect_with_origin(addr, "https://evil.example").await {
            Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
                assert_eq!(resp.status(), 403)
            }
            Err(e) => panic!("unexpected error {e}"),
            Ok(_) => panic!("cross-origin WebSocket was accepted"),
        }
        assert!(ws_connect_with_origin(addr, "null").await.is_err());
        // The viewer's own page (same origin) and non-browser clients (no Origin) work.
        let mut ws = ws_connect_with_origin(addr, &format!("http://{addr}"))
            .await
            .expect("same-origin WebSocket refused");
        assert!(!next_binary(&mut ws).await.is_empty());
        let mut ws = ws_connect(addr).await;
        assert!(!next_binary(&mut ws).await.is_empty());
        // DNS rebinding: Host names the attacker's domain.
        let c = client();
        let r = c
            .get(format!("http://{addr}/frame"))
            .header("host", format!("rebind.evil.example:{}", addr.port()))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);
        let r = c.get(format!("http://{addr}/frame")).send().await.unwrap();
        assert_eq!(r.status(), 200);
        let r = c
            .get(format!("http://localhost:{}/", addr.port()))
            .header("host", format!("localhost:{}", addr.port()))
            .send()
            .await;
        // `localhost` may resolve to ::1 first where nothing listens; only check when reachable.
        if let Ok(r) = r {
            assert_eq!(r.status(), 200);
        }
        assert!(
            fake.calls().is_empty(),
            "a refused request reached the device"
        );
    })
    .await;
}

// ------------------------------------------------------------------------- secured_router (embed)

const TOKEN: &str = "full-token-0123456789abcdef";
const VIEW_TOKEN: &str = "view-token-0123456789abcdef";

async fn serve_secured(hub: Arc<StreamHub>, cfg: EmbedConfig) -> SocketAddr {
    let app = secured_router(
        hub,
        ViewerGuard {
            loopback_host_only: true,
        },
        cfg,
    )
    .expect("valid config");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    addr
}

fn embed_cfg() -> EmbedConfig {
    EmbedConfig {
        token: Some(TOKEN.into()),
        view_token: Some(VIEW_TOKEN.into()),
        origins: EmbedOrigins::parse("https://parent.example, http://localhost:3000").unwrap(),
        ..Default::default()
    }
}

async fn ws_connect_req(
    url: &str,
    headers: &[(&str, &str)],
) -> std::result::Result<Ws, tokio_tungstenite::tungstenite::Error> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut req = url.into_client_request().unwrap();
    for (k, v) in headers {
        req.headers_mut().insert(
            tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
            v.parse().unwrap(),
        );
    }
    tokio_tungstenite::connect_async(req)
        .await
        .map(|(ws, _)| ws)
}

fn ws_status(r: std::result::Result<Ws, tokio_tungstenite::tungstenite::Error>) -> u16 {
    match r {
        Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => resp.status().as_u16(),
        Err(e) => panic!("unexpected error {e}"),
        Ok(_) => 101,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn embed_page_headers_allow_only_configured_ancestors() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve_secured(hub_with(&fake, fast_cfg()), embed_cfg()).await;
        let c = client();
        let r = c
            .get(format!("http://{addr}/embed?token={TOKEN}&interactive=0"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let h = r.headers().clone();
        let csp = h["content-security-policy"].to_str().unwrap().to_string();
        assert!(
            csp.ends_with("frame-ancestors 'self' https://parent.example http://localhost:3000"),
            "{csp}"
        );
        assert!(
            h.get("x-frame-options").is_none(),
            "/embed must be frameable"
        );
        assert_eq!(h["referrer-policy"], "no-referrer");
        assert_eq!(h["cache-control"], "no-store");
        let body = r.text().await.unwrap();
        assert!(body.contains("<canvas") && body.contains("macbox:ready"));

        // The full viewer is never frameable.
        let r = c
            .get(format!("http://{addr}/"))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["x-frame-options"], "DENY");
        assert!(r.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_router_embed_is_same_origin_framing_only() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve(hub_with(&fake, fast_cfg())).await;
        let r = client()
            .get(format!("http://{addr}/embed"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert!(r.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .ends_with("frame-ancestors 'self'"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn token_required_on_every_route() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve_secured(hub_with(&fake, fast_cfg()), embed_cfg()).await;
        let c = client();
        for path in ["/", "/embed", "/frame", "/mjpeg", "/ws"] {
            for suffix in [
                String::new(),
                "?token=wrong-token-0123456789abcdef".to_string(),
                format!("?token={}", &TOKEN[..TOKEN.len() - 1]),
                "?token=".to_string(),
            ] {
                let r = c
                    .get(format!("http://{addr}{path}{suffix}"))
                    .send()
                    .await
                    .unwrap();
                assert_eq!(r.status(), 401, "{path}{suffix}");
                assert_eq!(r.headers()["www-authenticate"], "Bearer");
                let body = r.text().await.unwrap();
                assert!(!body.contains(TOKEN));
            }
            let r = c
                .get(format!("http://{addr}{path}"))
                .header("authorization", "Bearer nope-nope-nope-nope-nope")
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), 401, "{path} bad bearer");
        }
        // Query token and bearer header both work.
        let r = c
            .get(format!("http://{addr}/frame?token={TOKEN}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let r = c
            .get(format!("http://{addr}/frame"))
            .bearer_auth(VIEW_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(
            ws_status(ws_connect_req(&format!("ws://{addr}/ws"), &[]).await),
            401
        );
        assert_eq!(
            ws_status(ws_connect_req(&format!("ws://{addr}/ws?token=x"), &[]).await),
            401
        );
        let mut ws = ws_connect_req(&format!("ws://{addr}/ws?token={TOKEN}"), &[])
            .await
            .unwrap();
        assert!(!next_binary(&mut ws).await.is_empty());
        let auth = format!("Bearer {TOKEN}");
        let mut ws = ws_connect_req(&format!("ws://{addr}/ws"), &[("authorization", &auth)])
            .await
            .unwrap();
        assert!(!next_binary(&mut ws).await.is_empty());
        assert!(fake.calls().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_origin_accepts_self_and_embed_origins_only() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve_secured(hub_with(&fake, fast_cfg()), embed_cfg()).await;
        let url = format!("ws://{addr}/ws?token={TOKEN}");
        let own = format!("http://{addr}");
        for ok in [
            own.as_str(),
            "https://parent.example",
            "http://localhost:3000",
        ] {
            let mut ws = ws_connect_req(&url, &[("origin", ok)])
                .await
                .unwrap_or_else(|e| panic!("{ok} refused: {e}"));
            assert!(!next_binary(&mut ws).await.is_empty());
        }
        for bad in [
            "https://evil.example",
            "http://parent.example",
            "https://parent.example.evil",
            "null",
        ] {
            assert_eq!(
                ws_status(ws_connect_req(&url, &[("origin", bad)]).await),
                403,
                "{bad}"
            );
        }
        // With '*', any origin may connect (the token still applies).
        let any = EmbedConfig {
            token: Some(TOKEN.into()),
            origins: EmbedOrigins::Any,
            ..Default::default()
        };
        let addr2 = serve_secured(hub_with(&fake, fast_cfg()), any).await;
        let mut ws = ws_connect_req(
            &format!("ws://{addr2}/ws?token={TOKEN}"),
            &[("origin", "https://evil.example")],
        )
        .await
        .unwrap();
        assert!(!next_binary(&mut ws).await.is_empty());
        assert_eq!(
            ws_status(
                ws_connect_req(
                    &format!("ws://{addr2}/ws"),
                    &[("origin", "https://evil.example")]
                )
                .await
            ),
            401
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_only_token_gets_frames_but_no_input() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let addr = serve_secured(hub_with(&fake, fast_cfg()), embed_cfg()).await;
        let mut ws = ws_connect_req(&format!("ws://{addr}/ws?token={VIEW_TOKEN}"), &[])
            .await
            .unwrap();
        assert!(!next_binary(&mut ws).await.is_empty());
        for ev in [
            r#"{"type":"tap","x":1,"y":2}"#,
            r#"{"type":"text","text":"x"}"#,
        ] {
            ws.send(Message::Text(ev.into())).await.unwrap();
            let r = next_reply(&mut ws).await;
            assert!(!r.ok);
            assert!(r.error.unwrap().contains("view-only"));
        }
        assert!(fake.calls().is_empty());
        // The full token on the same server can tap.
        let mut ws = ws_connect_req(&format!("ws://{addr}/ws?token={TOKEN}"), &[])
            .await
            .unwrap();
        ws.send(Message::Text(r#"{"type":"tap","x":1,"y":2}"#.into()))
            .await
            .unwrap();
        assert!(next_reply(&mut ws).await.ok);
        assert_eq!(fake.calls(), vec![Call::Tap(Point { x: 1.0, y: 2.0 })]);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn input_is_rate_limited_per_connection() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let cfg = EmbedConfig {
            token: Some(TOKEN.into()),
            input_rate: 0.5,
            input_burst: 3.0,
            ..Default::default()
        };
        let addr = serve_secured(hub_with(&fake, fast_cfg()), cfg).await;
        let mut ws = ws_connect_req(&format!("ws://{addr}/ws?token={TOKEN}"), &[])
            .await
            .unwrap();
        for _ in 0..6 {
            ws.send(Message::Text(r#"{"type":"tap","x":1,"y":2}"#.into()))
                .await
                .unwrap();
        }
        let mut oks = 0;
        let mut limited = 0;
        for _ in 0..6 {
            let r = next_reply(&mut ws).await;
            if r.ok {
                oks += 1;
            } else {
                assert!(r.error.unwrap().contains("rate limited"));
                limited += 1;
            }
        }
        assert_eq!((oks, limited), (3, 3));
        assert_eq!(fake.calls().len(), 3);
        // A new connection has its own bucket.
        let mut ws2 = ws_connect_req(&format!("ws://{addr}/ws?token={TOKEN}"), &[])
            .await
            .unwrap();
        ws2.send(Message::Text(r#"{"type":"tap","x":1,"y":2}"#.into()))
            .await
            .unwrap();
        assert!(next_reply(&mut ws2).await.ok);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_fps_cap_limits_frame_rate() {
    within(async {
        let fake = Fake::new(Mode::ChangingPng);
        let cfg = StreamConfig {
            min_interval: Duration::from_millis(10),
            max_interval: Duration::from_millis(10),
            idle_stop_after: Duration::from_secs(5),
        };
        let addr = serve(hub_with(&fake, cfg)).await;
        let count = |url: String| async move {
            let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
            let start = tokio::time::Instant::now();
            let mut n = 0u32;
            while start.elapsed() < Duration::from_millis(1500) {
                match tokio::time::timeout(Duration::from_millis(200), ws.next()).await {
                    Ok(Some(Ok(Message::Binary(_)))) => n += 1,
                    Ok(Some(Ok(_))) | Err(_) => {}
                    Ok(other) => panic!("unexpected {other:?}"),
                }
            }
            n
        };
        let capped = count(format!("ws://{addr}/ws?fps=4")).await;
        let free = count(format!("ws://{addr}/ws")).await;
        assert!(
            (3..=8).contains(&capped),
            "fps=4 sent {capped} frames in 1.5 s"
        );
        assert!(free > capped * 2, "uncapped {free} vs capped {capped}");
    })
    .await;
}

#[test]
fn secured_router_rejects_bad_config() {
    let fake = Fake::new(Mode::Static);
    let hub = hub_with(&fake, fast_cfg());
    let bad = EmbedConfig {
        token: Some("short".into()),
        ..Default::default()
    };
    assert!(secured_router(hub, ViewerGuard::default(), bad).is_err());
}
