//! HTTP/WebSocket surface: `GET /`, `/embed`, `/frame`, `/mjpeg`, `/ws`.

use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{RawQuery, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};

use crate::embed::{fps_gap, query_param, Access, EmbedConfig, EmbedOrigins, RateLimiter};
use crate::hub::{Frame, StreamHealth, StreamHub};
use crate::input::{InputEvent, InputReply};

/// Multipart boundary used by `GET /mjpeg`.
pub const MJPEG_BOUNDARY: &str = "macboxframe";
/// Largest WebSocket message accepted from a viewer (input events are tiny JSON).
pub const MAX_WS_MESSAGE: usize = 64 * 1024;
/// Server ping interval on `/ws`.
pub const WS_PING_INTERVAL: Duration = Duration::from_secs(15);
/// Close `/ws` when nothing (pong or other message) was received for this long and no input is
/// in flight.
pub const WS_IDLE_TIMEOUT: Duration = Duration::from_secs(45);
/// Bound on every WebSocket send.
pub const WS_SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Bound on every input call forwarded to the backend.
pub const INPUT_TIMEOUT: Duration = Duration::from_secs(30);
/// Pending input events per connection before the reader stops reading (backpressure).
const INPUT_QUEUE: usize = 8;
/// WebSocket close codes (RFC 6455 §7.4.1).
const CLOSE_GOING_AWAY: u16 = 1001;
const CLOSE_INTERNAL_ERROR: u16 = 1011;

static VIEWER_HTML: &str = include_str!("viewer.html");
static EMBED_HTML: &str = include_str!("embed.html");

/// CSP shared by both HTML pages (no external resources; frames over `/ws`).
const PAGE_CSP: &str =
    "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; \
     img-src blob: data:; connect-src 'self' ws: wss:; base-uri 'none'; form-action 'none'";

/// Per-router settings shared by the handlers.
#[derive(Clone)]
struct AppState {
    hub: Arc<StreamHub>,
    /// Full `Content-Security-Policy` for `/embed`, including `frame-ancestors`.
    embed_csp: HeaderValue,
    input_rate: f64,
    input_burst: f64,
}

fn build(hub: Arc<StreamHub>, cfg: &EmbedConfig) -> Router {
    let csp = format!(
        "{PAGE_CSP}; frame-ancestors {}",
        cfg.origins.frame_ancestors()
    );
    let state = AppState {
        hub,
        // Origins are validated by EmbedOrigins::parse, so this cannot fail for parsed input.
        embed_csp: HeaderValue::from_str(&csp)
            .unwrap_or_else(|_| HeaderValue::from_static("frame-ancestors 'none'")),
        input_rate: cfg.input_rate,
        input_burst: cfg.input_burst,
    };
    Router::new()
        .route("/", get(viewer))
        .route("/embed", get(embed))
        .route("/frame", get(frame))
        .route("/mjpeg", get(mjpeg))
        .route("/ws", get(ws))
        .with_state(state)
}

/// Build the streaming router (state-free; mount or nest it anywhere).
///
/// - `GET /`: self-contained HTML viewer (no external resources). Query `?scale=N` sets the
///   pixel-to-point divisor used for click-to-tap (e.g. 3 for a 3x iPhone screenshot).
///   Not frameable (`frame-ancestors 'none'`, `X-Frame-Options: DENY`).
/// - `GET /embed`: minimal full-bleed viewer for `<iframe>`s (see docs/EMBED.md). Query:
///   `token`, `interactive=1|0`, `fps`, `fit=contain|cover`, `scale`. Frameable by the origins
///   in [`EmbedConfig::origins`] (`frame-ancestors 'self'` with [`router`]).
/// - `GET /frame`: latest image with its own mime type (`image/png` or `image/jpeg`), headers
///   `X-Frame-Seq`, `X-Frame-Width`, `X-Frame-Height`, `X-Frame-Age-Ms`; 503 + JSON `{"error"}` if no frame.
///   May wait up to the hub's screenshot timeout when the poller was idle (vphoned: ~60 s).
/// - `GET /mjpeg`: `multipart/x-mixed-replace; boundary=macboxframe`. Each part carries the
///   frame's real type: JPEG frames are classic MJPEG; PNG frames are sent as `image/png` parts
///   (no transcoding). Browsers are only known to render `image/jpeg` parts of a
///   multipart/x-mixed-replace `<img>`; support for PNG parts varies and is untested here, so
///   prefer `/` or `/ws` for PNG backends (WDA, simctl).
/// - `GET /ws`: binary frame messages (a 16-byte header `seq u64 BE, width u32 BE, height u32 BE`
///   followed by the image bytes); accepts JSON input events, replying `{"ok":bool,"error"?}`
///   in order.
///   Closed with 1011 when the stream becomes fatal (see [`crate::FAILURES_BEFORE_FATAL`]).
///   Query `fps=N` caps the frames sent on this connection (1..=60). Input is rate-limited per
///   connection ([`crate::DEFAULT_INPUT_RATE`]/s, burst [`crate::DEFAULT_INPUT_BURST`]);
///   over-limit events get `{"ok":false,"error":"rate limited..."}` and are not forwarded.
///
/// `/mjpeg` and `/ws` are long-lived: do not wrap them in a request timeout layer.
pub fn router(hub: Arc<StreamHub>) -> Router {
    build(hub, &EmbedConfig::default())
}

/// Browser-facing protections for a viewer served without authentication in front of it
/// (`macbox view`). See [`guarded_router`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewerGuard {
    /// Refuse requests whose `Host` header is not a loopback name (`localhost`, `127.0.0.0/8`,
    /// `[::1]`, with or without a port). This defeats DNS rebinding, where a hostile site makes
    /// its own name resolve to 127.0.0.1 and then reads `/frame` "same-origin". Enable it
    /// whenever the server listens on a loopback address.
    pub loopback_host_only: bool,
}

/// [`router`] plus checks for running without authentication on a machine with a browser:
///
/// - **Origin**: a request that carries an `Origin` header (browsers always send one on
///   WebSocket handshakes and cross-origin fetches) is refused with 403 unless the origin's
///   `host[:port]` equals the request's `Host`. Browsers do not apply CORS to WebSocket
///   handshakes, so without this any web page could open `ws://127.0.0.1:<port>/ws` and send
///   taps and text to the device (cross-site WebSocket hijacking). `Origin: null` is refused.
///   Requests without `Origin` (curl, scripts, the viewer's own `<img>` loads) pass.
/// - **Host** (with [`ViewerGuard::loopback_host_only`]): see that field.
///
/// Rejections are logged at warn level. A server that authenticates requests itself and may
/// sit behind a reverse proxy that rewrites `Host` (macboxd) should mount [`router`] instead.
pub fn guarded_router(hub: Arc<StreamHub>, guard: ViewerGuard) -> Router {
    secure(hub, guard, Arc::new(EmbedConfig::default()))
}

/// [`guarded_router`] plus tokens, embedding origins and input limits, for serving the viewer
/// and `/embed` directly to the internet (`macbox view --token`, see docs/EMBED.md):
///
/// - **Token** (when [`EmbedConfig::token`] or [`EmbedConfig::view_token`] is set): every route
///   needs `?token=` or `Authorization: Bearer <token>`, compared in constant time; otherwise
///   401. The token is never logged (rejections log the path only). The view-only token gets
///   frames, but the server refuses its input events.
/// - **Origin**: as in [`guarded_router`], but an `Origin` listed in [`EmbedConfig::origins`]
///   (or any, with `*`) is accepted too.
/// - **Framing**: `/embed` carries `Content-Security-Policy: frame-ancestors` for the same
///   origins and no `X-Frame-Options`; `/` is never frameable.
///
/// Fails if the configuration does not validate ([`EmbedConfig::validate`]).
pub fn secured_router(
    hub: Arc<StreamHub>,
    guard: ViewerGuard,
    cfg: EmbedConfig,
) -> std::result::Result<Router, String> {
    cfg.validate()?;
    Ok(secure(hub, guard, Arc::new(cfg)))
}

fn secure(hub: Arc<StreamHub>, guard: ViewerGuard, cfg: Arc<EmbedConfig>) -> Router {
    build(hub, &cfg).layer(axum::middleware::from_fn(
        move |mut req: axum::extract::Request, next: axum::middleware::Next| {
            let cfg = Arc::clone(&cfg);
            async move {
                let presented = presented_token(&req);
                let Some(access) = cfg.access_for(presented.as_deref()) else {
                    // Path only: the query may hold a (wrong, or someone else's) token.
                    warn!(path = %req.uri().path(), "macbox-stream: request refused (missing or wrong token)");
                    return (
                        StatusCode::UNAUTHORIZED,
                        [
                            (header::CACHE_CONTROL, "no-store"),
                            (header::WWW_AUTHENTICATE, "Bearer"),
                        ],
                        Json(serde_json::json!({ "error": "missing or invalid token" })),
                    )
                        .into_response();
                };
                match check_browser_request(req.headers(), guard, &cfg.origins) {
                    Ok(()) => {
                        req.extensions_mut().insert(access);
                        next.run(req).await
                    }
                    Err(why) => {
                        warn!(path = %req.uri().path(), reason = %why, "macbox-stream: request refused");
                        (
                            StatusCode::FORBIDDEN,
                            [(header::CACHE_CONTROL, "no-store")],
                            Json(serde_json::json!({ "error": why })),
                        )
                            .into_response()
                    }
                }
            }
        },
    ))
}

/// `?token=` (first occurrence) or `Authorization: Bearer <token>`; the query wins.
fn presented_token(req: &axum::extract::Request) -> Option<String> {
    if let Some(t) = query_param(req.uri().query(), "token") {
        return Some(t);
    }
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .trim();
    let (scheme, rest) = auth.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| rest.trim().to_string())
}

/// The `Host` header value (`host[:port]`), lower-cased.
fn host_header(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
}

/// True for `localhost`, `127.x.y.z` and `[::1]`, each with an optional `:port`.
pub(crate) fn is_loopback_host(authority: &str) -> bool {
    let host = if let Some(rest) = authority.strip_prefix('[') {
        match rest.split_once(']') {
            Some((h, tail)) if tail.is_empty() || tail.starts_with(':') => h,
            _ => return false,
        }
    } else {
        match authority.rsplit_once(':') {
            Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) => h,
            Some(_) => return false,
            None => authority,
        }
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// Apply [`guarded_router`]'s rules to request headers. `Err` carries the reason.
pub(crate) fn check_browser_request(
    headers: &axum::http::HeaderMap,
    guard: ViewerGuard,
    origins: &EmbedOrigins,
) -> std::result::Result<(), String> {
    let host = host_header(headers);
    if guard.loopback_host_only {
        match host.as_deref() {
            Some(h) if is_loopback_host(h) => {}
            Some(h) => return Err(format!("Host '{h}' is not a loopback address")),
            None => return Err("missing Host header".into()),
        }
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin = origin
            .to_str()
            .map_err(|_| "Origin header is not valid text".to_string())?
            .trim()
            .to_ascii_lowercase();
        if origins.allows(&origin) {
            return Ok(());
        }
        let authority = origin
            .split_once("://")
            .map(|(_, rest)| rest.trim_end_matches('/'))
            .filter(|a| !a.is_empty() && !a.contains('/'))
            .ok_or_else(|| format!("cross-origin request refused (Origin '{origin}')"))?;
        if host.as_deref() != Some(authority) {
            return Err(format!(
                "cross-origin request refused (Origin '{origin}', Host '{}')",
                host.unwrap_or_default()
            ));
        }
    }
    Ok(())
}

async fn viewer() -> Response {
    let csp = format!("{PAGE_CSP}; frame-ancestors 'none'");
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            ),
            (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_str(&csp)
                    .unwrap_or_else(|_| HeaderValue::from_static("frame-ancestors 'none'")),
            ),
        ],
        VIEWER_HTML,
    )
        .into_response()
}

async fn embed(State(st): State<AppState>) -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            ),
            (header::CONTENT_SECURITY_POLICY, st.embed_csp.clone()),
        ],
        EMBED_HTML,
    )
        .into_response()
}

fn num_header(v: impl ToString) -> HeaderValue {
    HeaderValue::from_str(&v.to_string()).unwrap_or_else(|_| HeaderValue::from_static("0"))
}

async fn frame(State(st): State<AppState>) -> Response {
    let hub = st.hub;
    match hub.latest().await {
        Some(f) => {
            let shot = &f.screenshot;
            (
                [
                    (
                        header::CONTENT_TYPE,
                        HeaderValue::from_static(shot.format.mime()),
                    ),
                    (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
                    (
                        header::HeaderName::from_static("x-frame-seq"),
                        num_header(f.seq),
                    ),
                    (
                        header::HeaderName::from_static("x-frame-width"),
                        num_header(shot.width),
                    ),
                    (
                        header::HeaderName::from_static("x-frame-height"),
                        num_header(shot.height),
                    ),
                    (
                        header::HeaderName::from_static("x-frame-age-ms"),
                        num_header(f.captured_at.elapsed().map(|d| d.as_millis()).unwrap_or(0)),
                    ),
                ],
                Bytes::from(shot.data.clone()),
            )
                .into_response()
        }
        None => {
            let h = hub.health();
            let msg = h
                .last_error
                .unwrap_or_else(|| "no frame captured yet".into());
            (
                StatusCode::SERVICE_UNAVAILABLE,
                [
                    (header::RETRY_AFTER, "1"),
                    (header::CACHE_CONTROL, "no-store"),
                ],
                Json(serde_json::json!({ "error": msg })),
            )
                .into_response()
        }
    }
}

/// One multipart part: boundary line, headers, image bytes, trailing CRLF.
pub(crate) fn mjpeg_part(f: &Frame) -> Bytes {
    let shot = &f.screenshot;
    let head = format!(
        "--{MJPEG_BOUNDARY}\r\nContent-Type: {}\r\nContent-Length: {}\r\nX-Frame-Seq: {}\r\n\r\n",
        shot.format.mime(),
        shot.data.len(),
        f.seq
    );
    let mut out = Vec::with_capacity(head.len() + shot.data.len() + 2);
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(&shot.data);
    out.extend_from_slice(b"\r\n");
    Bytes::from(out)
}

async fn mjpeg(State(st): State<AppState>) -> Response {
    let hub = st.hub;
    let rx = hub.subscribe();
    info!(
        backend = hub.backend().name(),
        "macbox-stream: mjpeg viewer connected"
    );
    // Latest-only: if the client reads slowly, intermediate frames are skipped, never buffered.
    let stream = futures_util::stream::unfold((rx, true), |(mut rx, first)| async move {
        if first {
            let current = rx.borrow_and_update().clone();
            if let Some(f) = current {
                return Some((Ok::<_, Infallible>(mjpeg_part(&f)), (rx, false)));
            }
        }
        loop {
            rx.changed().await.ok()?;
            let current = rx.borrow_and_update().clone();
            if let Some(f) = current {
                return Some((Ok(mjpeg_part(&f)), (rx, false)));
            }
        }
    });
    let ctype = format!("multipart/x-mixed-replace; boundary={MJPEG_BOUNDARY}");
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_str(&ctype)
                    .unwrap_or_else(|_| HeaderValue::from_static("multipart/x-mixed-replace")),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                header::HeaderName::from_static("x-accel-buffering"),
                HeaderValue::from_static("no"),
            ),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}

/// Per-connection `/ws` settings.
struct WsOpts {
    /// Minimum gap between frame sends (`fps=`).
    frame_gap: Option<Duration>,
    /// `false` for the view-only token: input events are refused.
    input_allowed: bool,
    input_rate: f64,
    input_burst: f64,
}

async fn ws(
    State(st): State<AppState>,
    access: Option<Extension<Access>>,
    RawQuery(query): RawQuery,
    upgrade: WebSocketUpgrade,
) -> Response {
    let opts = WsOpts {
        frame_gap: fps_gap(query_param(query.as_deref(), "fps").as_deref()),
        // Plain `router` (no middleware) has no Access extension: its mount authenticates.
        input_allowed: !matches!(access, Some(Extension(Access::ViewOnly))),
        input_rate: st.input_rate,
        input_burst: st.input_burst,
    };
    let hub = st.hub;
    upgrade
        .max_message_size(MAX_WS_MESSAGE)
        .max_frame_size(MAX_WS_MESSAGE)
        .on_upgrade(move |socket| run_ws(hub, socket, opts))
}

/// Connection liveness shared between the WS tasks.
struct Liveness {
    last_seen: Mutex<Instant>,
    input_in_flight: AtomicBool,
}

impl Liveness {
    fn touch(&self) {
        *self.last_seen.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }
    fn idle_for(&self) -> Duration {
        self.last_seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .elapsed()
    }
}

async fn run_ws(hub: Arc<StreamHub>, socket: WebSocket, opts: WsOpts) {
    let backend = hub.backend().name().to_string();
    info!(backend = %backend, "macbox-stream: ws viewer connected");
    let (sink, stream) = socket.split();
    let frames = hub.subscribe();
    let health = hub.subscribe_health();
    let live = Arc::new(Liveness {
        last_seen: Mutex::new(Instant::now()),
        input_in_flight: AtomicBool::new(false),
    });
    let (job_tx, job_rx) = mpsc::channel::<Result<InputEvent, String>>(INPUT_QUEUE);
    let (reply_tx, reply_rx) = mpsc::channel::<String>(INPUT_QUEUE);

    let mut writer = tokio::spawn(ws_writer(
        sink,
        frames,
        health,
        reply_rx,
        Arc::clone(&live),
        opts.frame_gap,
    ));
    let gate = InputGate {
        allowed: opts.input_allowed,
        limiter: RateLimiter::new(opts.input_rate, opts.input_burst),
    };
    let mut reader = tokio::spawn(ws_reader(stream, job_tx, Arc::clone(&live), gate));
    let worker = tokio::spawn(input_worker(Arc::clone(&hub), job_rx, reply_tx, live));

    tokio::select! {
        _ = &mut writer => { reader.abort(); }
        _ = &mut reader => { writer.abort(); }
    }
    worker.abort();
    info!(backend = %backend, "macbox-stream: ws viewer disconnected");
}

fn close_msg(code: u16, reason: &str) -> Message {
    // Close reasons are limited to 123 bytes; cut on a char boundary.
    let mut end = reason.len().min(123);
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    Message::Close(Some(CloseFrame {
        code,
        reason: reason[..end].to_string().into(),
    }))
}

fn frame_msg(f: &Frame) -> Message {
    let data = &f.screenshot.data;
    let mut buf = Vec::with_capacity(crate::hub::WS_HEADER_LEN + data.len());
    buf.extend_from_slice(&f.ws_header());
    buf.extend_from_slice(data);
    Message::Binary(Bytes::from(buf))
}

async fn send(sink: &mut SplitSink<WebSocket, Message>, msg: Message) -> bool {
    match tokio::time::timeout(WS_SEND_TIMEOUT, sink.send(msg)).await {
        Ok(Ok(())) => true,
        Ok(Err(e)) => {
            debug!(error = %e, "macbox-stream: ws send failed");
            false
        }
        Err(_) => {
            warn!("macbox-stream: ws send timed out after {WS_SEND_TIMEOUT:?}");
            false
        }
    }
}

fn fatal_reason(h: &StreamHealth) -> String {
    format!(
        "screen capture failed: {}",
        h.last_error.as_deref().unwrap_or("unknown error")
    )
}

async fn ws_writer(
    mut sink: SplitSink<WebSocket, Message>,
    mut frames: watch::Receiver<Option<Frame>>,
    mut health: watch::Receiver<StreamHealth>,
    mut replies: mpsc::Receiver<String>,
    live: Arc<Liveness>,
    frame_gap: Option<Duration>,
) {
    let initial = health.borrow_and_update().clone();
    if initial.fatal {
        let _ = send(
            &mut sink,
            close_msg(CLOSE_INTERNAL_ERROR, &fatal_reason(&initial)),
        )
        .await;
        return;
    }
    let current = frames.borrow_and_update().clone();
    let mut last_sent: Option<tokio::time::Instant> = None;
    if let Some(f) = current {
        if !send(&mut sink, frame_msg(&f)).await {
            return;
        }
        last_sent = Some(tokio::time::Instant::now());
    }
    // With `fps=`, a frame that arrives too early is held (latest only) until the gap is over.
    let mut held: Option<Frame> = None;
    let far = tokio::time::Instant::now() + Duration::from_secs(86_400 * 365);
    let mut ping = tokio::time::interval_at(
        tokio::time::Instant::now() + WS_PING_INTERVAL,
        WS_PING_INTERVAL,
    );
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            r = frames.changed() => {
                if r.is_err() {
                    let _ = send(&mut sink, close_msg(CLOSE_GOING_AWAY, "stream stopped")).await;
                    return;
                }
                let current = frames.borrow_and_update().clone();
                if let Some(f) = current {
                    let due = match (frame_gap, last_sent) {
                        (Some(gap), Some(t)) => t + gap,
                        _ => tokio::time::Instant::now(),
                    };
                    if due > tokio::time::Instant::now() {
                        held = Some(f);
                        continue;
                    }
                    if !send(&mut sink, frame_msg(&f)).await {
                        return;
                    }
                    last_sent = Some(tokio::time::Instant::now());
                }
            }
            _ = tokio::time::sleep_until(
                match (held.is_some(), frame_gap, last_sent) {
                    (true, Some(gap), Some(t)) => t + gap,
                    _ => far,
                }
            ), if held.is_some() => {
                if let Some(f) = held.take() {
                    if !send(&mut sink, frame_msg(&f)).await {
                        return;
                    }
                    last_sent = Some(tokio::time::Instant::now());
                }
            }
            r = health.changed() => {
                if r.is_err() {
                    let _ = send(&mut sink, close_msg(CLOSE_GOING_AWAY, "stream stopped")).await;
                    return;
                }
                let h = health.borrow_and_update().clone();
                if h.fatal {
                    warn!(error = ?h.last_error, "macbox-stream: closing ws viewer on capture failure");
                    let _ = send(&mut sink, close_msg(CLOSE_INTERNAL_ERROR, &fatal_reason(&h))).await;
                    return;
                }
            }
            Some(reply) = replies.recv() => {
                if !send(&mut sink, Message::Text(reply.into())).await {
                    return;
                }
            }
            _ = ping.tick() => {
                if !live.input_in_flight.load(Ordering::Relaxed) && live.idle_for() > WS_IDLE_TIMEOUT {
                    warn!("macbox-stream: ws viewer unresponsive; closing");
                    let _ = send(&mut sink, close_msg(CLOSE_GOING_AWAY, "ping timeout")).await;
                    return;
                }
                if !send(&mut sink, Message::Ping(Bytes::from_static(b"macbox"))).await {
                    return;
                }
            }
        }
    }
}

/// Per-connection input admission: view-only refusal and the rate limit.
struct InputGate {
    allowed: bool,
    limiter: RateLimiter,
}

impl InputGate {
    fn admit(&mut self, job: Result<InputEvent, String>) -> Result<InputEvent, String> {
        let ev = job?;
        if !self.allowed {
            return Err("view-only access: input events are not accepted".into());
        }
        if !self.limiter.allow() {
            return Err("rate limited: too many input events; slow down".into());
        }
        Ok(ev)
    }
}

async fn ws_reader(
    mut stream: SplitStream<WebSocket>,
    jobs: mpsc::Sender<Result<InputEvent, String>>,
    live: Arc<Liveness>,
    mut gate: InputGate,
) {
    while let Some(msg) = stream.next().await {
        let msg = match msg {
            Ok(m) => m,
            Err(e) => {
                debug!(error = %e, "macbox-stream: ws read error");
                return;
            }
        };
        live.touch();
        let job = match msg {
            Message::Text(t) => InputEvent::parse(t.as_str()),
            Message::Binary(_) => {
                Err("binary messages are not accepted; send JSON text input events".into())
            }
            Message::Ping(_) | Message::Pong(_) => continue,
            Message::Close(_) => return,
        };
        let job = gate.admit(job);
        // Bounded: when the queue is full the reader waits (TCP backpressure to the client).
        if jobs.send(job).await.is_err() {
            return;
        }
    }
}

async fn input_worker(
    hub: Arc<StreamHub>,
    mut jobs: mpsc::Receiver<Result<InputEvent, String>>,
    replies: mpsc::Sender<String>,
    live: Arc<Liveness>,
) {
    while let Some(job) = jobs.recv().await {
        let reply = match job {
            Err(e) => {
                debug!(error = %e, "macbox-stream: rejected input event");
                InputReply::err(e)
            }
            Ok(ev) => {
                live.input_in_flight.store(true, Ordering::Relaxed);
                let started = Instant::now();
                let r = tokio::time::timeout(INPUT_TIMEOUT, ev.apply(hub.backend().as_ref())).await;
                live.input_in_flight.store(false, Ordering::Relaxed);
                live.touch();
                hub.notify_input();
                let took_ms = started.elapsed().as_millis() as u64;
                match r {
                    Ok(Ok(())) => {
                        debug!(kind = ev.kind(), took_ms, "macbox-stream: input forwarded");
                        InputReply::ok()
                    }
                    Ok(Err(e)) => {
                        warn!(kind = ev.kind(), took_ms, error = %e, "macbox-stream: input failed");
                        InputReply::err(e.to_string())
                    }
                    Err(_) => {
                        warn!(kind = ev.kind(), "macbox-stream: input timed out");
                        InputReply::err(format!("{} timed out after {INPUT_TIMEOUT:?}", ev.kind()))
                    }
                }
            }
        };
        if replies.send(reply.to_json()).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cbr(h: &axum::http::HeaderMap, g: ViewerGuard) -> std::result::Result<(), String> {
        check_browser_request(h, g, &EmbedOrigins::SelfOnly)
    }

    #[test]
    fn embed_origins_extend_the_origin_rule() {
        use axum::http::HeaderMap;
        let mut m = HeaderMap::new();
        m.insert(header::HOST, "127.0.0.1:9".parse().unwrap());
        m.insert(header::ORIGIN, "https://parent.example".parse().unwrap());
        let lo = ViewerGuard {
            loopback_host_only: true,
        };
        let list = EmbedOrigins::parse("https://parent.example").unwrap();
        assert!(check_browser_request(&m, lo, &EmbedOrigins::SelfOnly).is_err());
        assert!(check_browser_request(&m, lo, &list).is_ok());
        assert!(check_browser_request(&m, lo, &EmbedOrigins::Any).is_ok());
        // A listed origin does not bypass the DNS-rebinding Host rule.
        m.insert(header::HOST, "rebind.evil:9".parse().unwrap());
        assert!(check_browser_request(&m, lo, &EmbedOrigins::Any).is_err());
        // Other origins are still refused.
        m.insert(header::HOST, "box:9".parse().unwrap());
        m.insert(header::ORIGIN, "https://other.example".parse().unwrap());
        assert!(check_browser_request(&m, ViewerGuard::default(), &list).is_err());
    }

    #[test]
    fn loopback_hosts() {
        for h in [
            "localhost",
            "localhost:8080",
            "127.0.0.1",
            "127.0.0.1:7",
            "127.9.9.9:1",
            "[::1]",
            "[::1]:80",
        ] {
            assert!(is_loopback_host(h), "{h}");
        }
        for h in [
            "evil.com",
            "evil.com:80",
            "10.0.0.1:80",
            "[::2]:80",
            "127.0.0.1.evil.com",
            "localhost:x",
            "[::1]x",
            "",
        ] {
            assert!(!is_loopback_host(h), "{h}");
        }
    }

    #[test]
    fn browser_request_rules() {
        use axum::http::HeaderMap;
        let h = |pairs: &[(&str, &str)]| {
            let mut m = HeaderMap::new();
            for (k, v) in pairs {
                m.insert(
                    header::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                    v.parse().unwrap(),
                );
            }
            m
        };
        let lo = ViewerGuard {
            loopback_host_only: true,
        };
        let any = ViewerGuard::default();
        assert!(cbr(&h(&[("host", "127.0.0.1:9")]), lo).is_ok());
        assert!(cbr(
            &h(&[("host", "127.0.0.1:9"), ("origin", "http://127.0.0.1:9")]),
            lo
        )
        .is_ok());
        assert!(cbr(
            &h(&[("host", "LOCALHOST:9"), ("origin", "http://localhost:9")]),
            lo
        )
        .is_ok());
        // Cross-site WebSocket hijacking.
        assert!(cbr(
            &h(&[("host", "127.0.0.1:9"), ("origin", "https://evil.example")]),
            lo
        )
        .is_err());
        assert!(cbr(
            &h(&[("host", "127.0.0.1:9"), ("origin", "http://127.0.0.1:10")]),
            lo
        )
        .is_err());
        assert!(cbr(&h(&[("host", "127.0.0.1:9"), ("origin", "null")]), lo).is_err());
        // DNS rebinding: the page is "same-origin" but Host is the attacker's name.
        assert!(cbr(
            &h(&[
                ("host", "rebind.evil:9"),
                ("origin", "http://rebind.evil:9")
            ]),
            lo
        )
        .is_err());
        assert!(cbr(&h(&[("host", "rebind.evil:9")]), lo).is_err());
        assert!(cbr(&h(&[]), lo).is_err());
        // Remote mode: any Host, but Origin must still match it.
        assert!(cbr(
            &h(&[("host", "box.lan:9"), ("origin", "http://box.lan:9")]),
            any
        )
        .is_ok());
        assert!(cbr(
            &h(&[("host", "box.lan:9"), ("origin", "http://evil:9")]),
            any
        )
        .is_err());
    }
    use macbox_core::{ImageFormat, Screenshot};
    use std::time::SystemTime;

    #[test]
    fn mjpeg_part_layout() {
        let f = Frame {
            seq: 7,
            captured_at: SystemTime::now(),
            screenshot: Arc::new(Screenshot {
                data: vec![0xFF, 0xD8, 0xFF, 1],
                format: ImageFormat::Jpeg,
                width: 1,
                height: 1,
            }),
        };
        let p = mjpeg_part(&f);
        let expect_head = b"--macboxframe\r\nContent-Type: image/jpeg\r\nContent-Length: 4\r\nX-Frame-Seq: 7\r\n\r\n";
        assert!(p.starts_with(expect_head));
        assert_eq!(
            &p[expect_head.len()..],
            &[0xFF, 0xD8, 0xFF, 1, b'\r', b'\n']
        );
    }

    #[test]
    fn close_reason_truncated_on_char_boundary() {
        let long = "é".repeat(100);
        match close_msg(1011, &long) {
            Message::Close(Some(cf)) => {
                assert!(cf.reason.as_str().len() <= 123);
                assert_eq!(cf.code, 1011);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn viewer_is_self_contained() {
        for (name, html) in [("viewer", VIEWER_HTML), ("embed", EMBED_HTML)] {
            assert!(html.contains("<canvas"), "{name}");
            for needle in ["http://", "https://", "<link", "src=\""] {
                assert!(
                    !html.contains(needle),
                    "{name} references external resource via {needle}"
                );
            }
        }
    }
}
