//! Client for vphoned, vphone-cli's guest daemon: HTTP/1.1 on guest vsock port 1339.
//!
//! Protocol rules (docs/research/vphone-linux.md, critic.md; vphone-linux tools/vphoned.sh,
//! vphone-ios-runner ci/vphoned.js):
//!
//! - Every request carries `Host: localhost` (vphoned refuses other hosts) and
//!   `Connection: close`. `Content-Type` / `Content-Length` are sent only with a body.
//! - The write half is never shut down: vphoned drops half-closed connections unanswered.
//! - The response is read up to `Content-Length` (or a chunked terminator) without waiting
//!   for EOF: vphoned keeps the socket open for ~30 s after replying.
//! - One request at a time: vphoned queues parallel requests until they time out.
//!
//! Transports ([`Connector`]): the hybrid-vsock unix socket of QEMU's
//! `virtio-vsock-uds-pci` ([`UdsConnector`]) or kernel AF_VSOCK ([`VsockConnector`], Linux).

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use macbox_core::{Error, LogLine, Result, Screenshot, VphoneConfig, VsockMode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

/// Guest vsock port vphoned listens on.
pub const VPHONED_PORT: u32 = 1339;

/// Send-buffer size for kernel vsock sockets (4 MiB, vphone-linux tools/vphoned.sh:20-23).
pub const VSOCK_BUFFER_BYTES: u64 = 4 << 20;

/// Guest directory `install_ipa` uploads to (vphone-linux tools/install-ipa.py:71).
pub const GUEST_IPA_DIR: &str = "/var/root/Library/Caches";

const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(60);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(10);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(600);
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(60);
/// `screen.unlock` waits up to `timeout_ms` in the guest; the default 10 s is too short
/// (vphone-ios-runner docs/05-pitfalls.md:41).
const UNLOCK_GUEST_TIMEOUT_MS: u64 = 60_000;
const UNLOCK_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_HEADER_BYTES: usize = 64 * 1024;
/// Cap on one reply body. Replies are JSON (screenshots are a few MB of base64), so this is
/// generous; memory grows only as bytes actually arrive (see [`read_exact_body`]).
const MAX_BODY_BYTES: usize = 256 << 20;

/// A bidirectional byte stream to vphoned.
pub trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}

/// A boxed [`AsyncStream`].
pub type BoxStream = Box<dyn AsyncStream>;

/// Opens a fresh connection to vphoned (one per HTTP request).
#[async_trait]
pub trait Connector: Send + Sync + fmt::Debug {
    /// Connect and complete any transport handshake; the returned stream speaks HTTP.
    async fn connect(&self) -> Result<BoxStream>;
    /// Human-readable endpoint for errors and logs.
    fn describe(&self) -> String;
}

/// Hybrid vsock over a unix socket (QEMU `virtio-vsock-uds-pci`, Firecracker style):
/// connect to `<vsock_dir>/<cid>.sock`, send `CONNECT <port>\n`, read `OK <n>\n`.
#[derive(Debug, Clone)]
pub struct UdsConnector {
    /// The unix socket QEMU listens on.
    pub path: PathBuf,
    /// Guest vsock port.
    pub port: u32,
}

impl UdsConnector {
    /// Connector for vphoned on `<vsock_dir>/<cid>.sock`.
    pub fn new(vsock_dir: &Path, cid: u32) -> Self {
        UdsConnector {
            path: vsock_dir.join(format!("{cid}.sock")),
            port: VPHONED_PORT,
        }
    }
}

/// Perform the hybrid-vsock `CONNECT` handshake on `stream`.
///
/// The `OK` line is read one byte at a time so no byte of the following HTTP reply is
/// consumed (vphone-linux tools/guest-get.py:7-13 does the same).
pub async fn uds_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    port: u32,
) -> Result<()> {
    stream
        .write_all(format!("CONNECT {port}\n").as_bytes())
        .await?;
    stream.flush().await?;
    let mut line = Vec::with_capacity(16);
    loop {
        let mut b = [0u8; 1];
        let n = stream.read(&mut b).await?;
        if n == 0 {
            return Err(Error::protocol(format!(
                "hybrid vsock closed during CONNECT {port} (is vphoned up? got {:?})",
                String::from_utf8_lossy(&line)
            )));
        }
        if b[0] == b'\n' {
            break;
        }
        line.push(b[0]);
        if line.len() > 256 {
            return Err(Error::protocol("hybrid vsock CONNECT reply line too long"));
        }
    }
    let text = String::from_utf8_lossy(&line);
    let text = text.trim_end_matches('\r');
    if text == "OK" || text.starts_with("OK ") {
        Ok(())
    } else {
        Err(Error::protocol(format!(
            "hybrid vsock CONNECT {port} refused: {text:?}"
        )))
    }
}

#[async_trait]
impl Connector for UdsConnector {
    async fn connect(&self) -> Result<BoxStream> {
        let mut s = tokio::net::UnixStream::connect(&self.path)
            .await
            .map_err(|e| {
                Error::protocol(format!(
                    "cannot connect to hybrid vsock socket {}: {e}",
                    self.path.display()
                ))
            })?;
        uds_handshake(&mut s, self.port).await?;
        Ok(Box::new(s))
    }

    fn describe(&self) -> String {
        format!("uds:{}:{}", self.path.display(), self.port)
    }
}

/// Kernel AF_VSOCK (`vhost-vsock-pci`). Linux only; elsewhere `connect` is unsupported.
#[derive(Debug, Clone)]
pub struct VsockConnector {
    /// Guest context ID.
    pub cid: u32,
    /// Guest vsock port.
    pub port: u32,
    /// Socket send buffer (SO_VM_SOCKETS_BUFFER_MAX_SIZE / _SIZE) in bytes.
    pub buffer_bytes: u64,
}

impl VsockConnector {
    /// Connector for vphoned on `cid:1339` with a 4 MiB send buffer.
    pub fn new(cid: u32) -> Self {
        VsockConnector {
            cid,
            port: VPHONED_PORT,
            buffer_bytes: VSOCK_BUFFER_BYTES,
        }
    }
}

#[async_trait]
impl Connector for VsockConnector {
    #[cfg(target_os = "linux")]
    async fn connect(&self) -> Result<BoxStream> {
        let s = crate::sock::vsock::connect(self.cid, self.port, self.buffer_bytes).await.map_err(|e| {
            Error::protocol(format!(
                "cannot connect to vsock {}:{} ({e}); is /dev/vhost-vsock available and the VM running?",
                self.cid, self.port
            ))
        })?;
        Ok(Box::new(s))
    }

    #[cfg(not(target_os = "linux"))]
    async fn connect(&self) -> Result<BoxStream> {
        Err(Error::unsupported(
            "vphone",
            format!(
                "kernel AF_VSOCK to {}:{} needs a Linux host; use vsock = \"uds\" elsewhere",
                self.cid, self.port
            ),
        ))
    }

    fn describe(&self) -> String {
        format!("vsock:{}:{}", self.cid, self.port)
    }
}

/// A parsed HTTP response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// Status code, e.g. 200.
    pub status: u16,
    /// Header (name, value) pairs in order; names as received.
    pub headers: Vec<(String, String)>,
    /// Body bytes (chunked encoding already decoded).
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// First header value with this name (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Is the status 2xx?
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    fn body_snippet(&self) -> String {
        let s = String::from_utf8_lossy(&self.body);
        s.chars().take(300).collect()
    }
}

/// Encode an HTTP/1.1 request exactly as vphoned expects.
///
/// `body` is `(content_type, bytes)`; without it no Content-Type / Content-Length is sent.
pub fn encode_request(method: &str, path: &str, body: Option<(&str, &[u8])>) -> Vec<u8> {
    let mut out = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n")
        .into_bytes();
    if let Some((ctype, bytes)) = body {
        out.extend_from_slice(
            format!(
                "Content-Type: {ctype}\r\nContent-Length: {}\r\n",
                bytes.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(bytes);
    } else {
        out.extend_from_slice(b"\r\n");
    }
    out
}

async fn read_line<R: AsyncRead + Unpin>(
    r: &mut BufReader<R>,
    budget: &mut usize,
) -> Result<String> {
    let mut line = Vec::new();
    let n = (&mut *r)
        .take(*budget as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    if n == 0 {
        return Err(Error::protocol(
            "vphoned closed the connection before replying",
        ));
    }
    if n > *budget {
        return Err(Error::protocol("HTTP response headers too large"));
    }
    *budget -= n;
    if line.last() != Some(&b'\n') {
        return Err(Error::protocol(
            "connection closed in the middle of the HTTP headers",
        ));
    }
    while matches!(line.last(), Some(b'\n' | b'\r')) {
        line.pop();
    }
    String::from_utf8(line).map_err(|_| Error::protocol("non-UTF-8 HTTP header line"))
}

/// Read one HTTP/1.x response: headers, then exactly `Content-Length` bytes (or a chunked
/// body). Only reads to EOF when neither is present. Never waits for EOF otherwise.
pub async fn read_response<R: AsyncRead + Unpin>(reader: R) -> Result<HttpResponse> {
    let mut r = BufReader::new(reader);
    let mut budget = MAX_HEADER_BYTES;
    let status_line = read_line(&mut r, &mut budget).await?;
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") {
        return Err(Error::protocol(format!(
            "not an HTTP/1.x status line: {status_line:?}"
        )));
    }
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::protocol(format!("bad HTTP status line: {status_line:?}")))?;
    let mut headers = Vec::new();
    loop {
        let line = read_line(&mut r, &mut budget).await?;
        if line.is_empty() {
            break;
        }
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| Error::protocol(format!("malformed HTTP header: {line:?}")))?;
        headers.push((k.trim().to_string(), v.trim().to_string()));
    }
    let mut resp = HttpResponse {
        status,
        headers,
        body: Vec::new(),
    };

    let chunked = resp
        .header("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    if chunked {
        loop {
            let mut budget = 1024;
            let size_line = read_line(&mut r, &mut budget).await?;
            let hex = size_line.split(';').next().unwrap_or_default().trim();
            let size = usize::from_str_radix(hex, 16)
                .map_err(|_| Error::protocol(format!("bad chunk size line: {size_line:?}")))?;
            if size == 0 {
                // Trailers until the empty line.
                let mut budget = MAX_HEADER_BYTES;
                while !read_line(&mut r, &mut budget).await?.is_empty() {}
                break;
            }
            // Checked: a hostile size like FFFFFFFFFFFFFFFF must not wrap past the cap.
            resp.body
                .len()
                .checked_add(size)
                .filter(|n| *n <= MAX_BODY_BYTES)
                .ok_or_else(|| Error::protocol("HTTP body too large"))?;
            read_exact_body(&mut r, &mut resp.body, size).await?;
            let mut crlf = [0u8; 2];
            r.read_exact(&mut crlf).await?;
            if &crlf != b"\r\n" {
                return Err(Error::protocol("chunk not terminated by CRLF"));
            }
        }
    } else if let Some(len) = resp.header("content-length") {
        let len: usize = len
            .parse()
            .map_err(|_| Error::protocol(format!("bad Content-Length: {len:?}")))?;
        if len > MAX_BODY_BYTES {
            return Err(Error::protocol(format!("HTTP body too large: {len} bytes")));
        }
        read_exact_body(&mut r, &mut resp.body, len).await?;
    } else {
        (&mut r)
            .take(MAX_BODY_BYTES as u64)
            .read_to_end(&mut resp.body)
            .await?;
    }
    Ok(resp)
}

/// Append exactly `len` bytes from `r` to `body`, growing the buffer only as data arrives
/// (a bogus length header must not trigger a huge up-front allocation).
async fn read_exact_body<R: AsyncRead + Unpin>(
    r: &mut R,
    body: &mut Vec<u8>,
    len: usize,
) -> Result<()> {
    let start = body.len();
    let got = (&mut *r).take(len as u64).read_to_end(body).await?;
    if got != len {
        body.truncate(start);
        return Err(Error::protocol(format!(
            "connection closed before the {len}-byte body was read ({got} bytes received)"
        )));
    }
    Ok(())
}

/// `GET /v1/health` reply: `{"name":"vphoned","status":"ok","capabilities":[...]}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

impl Health {
    /// vphoned is answering. Any reply with a `status` counts: vphoned can report
    /// `health_check_timed_out` while its RPCs work (vphone-ios-runner docs/05-pitfalls.md:40).
    pub fn is_up(&self) -> bool {
        self.status.is_some()
    }

    /// `status == "ok"`.
    pub fn is_ok(&self) -> bool {
        self.status.as_deref() == Some("ok")
    }
}

/// `device.screen` reply, in points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenSize {
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub scale: Option<f64>,
}

#[derive(Serialize)]
struct RpcEnvelope<'a> {
    method: &'a str,
    params: &'a Value,
    id: u64,
}

/// Client for vphoned. Requests are serialized: at most one is in flight.
pub struct VphonedClient {
    connector: Arc<dyn Connector>,
    lock: Mutex<()>,
    next_id: AtomicU64,
    connect_timeout: Duration,
    rpc_timeout: Duration,
}

impl fmt::Debug for VphonedClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VphonedClient")
            .field("endpoint", &self.connector.describe())
            .finish()
    }
}

impl VphonedClient {
    /// Client over an arbitrary transport.
    pub fn new(connector: impl Connector + 'static) -> Self {
        Self::from_arc(Arc::new(connector))
    }

    /// Client over a shared transport.
    pub fn from_arc(connector: Arc<dyn Connector>) -> Self {
        VphonedClient {
            connector,
            lock: Mutex::new(()),
            next_id: AtomicU64::new(1),
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            rpc_timeout: DEFAULT_RPC_TIMEOUT,
        }
    }

    /// Client for the VM described by `cfg` (its `vsock` mode, `vsock_dir` and `cid`).
    pub fn from_config(cfg: &VphoneConfig) -> Self {
        match cfg.vsock {
            VsockMode::Uds => Self::new(UdsConnector::new(&cfg.vsock_dir, cfg.cid)),
            VsockMode::Vhost => Self::new(VsockConnector::new(cfg.cid)),
        }
    }

    /// Override the connect timeout (default 10 s).
    pub fn with_connect_timeout(mut self, t: Duration) -> Self {
        self.connect_timeout = t;
        self
    }

    /// Override the default RPC timeout (default 60 s).
    pub fn with_rpc_timeout(mut self, t: Duration) -> Self {
        self.rpc_timeout = t;
        self
    }

    /// Endpoint description, e.g. `uds:/tmp/vphone-vsock/3.sock:1339`.
    pub fn endpoint(&self) -> String {
        self.connector.describe()
    }

    /// Send one HTTP request on a fresh connection and read the response.
    ///
    /// `timeout` bounds the whole exchange (connect, write, read).
    pub async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
        timeout: Duration,
    ) -> Result<HttpResponse> {
        let _guard = self.lock.lock().await;
        let req = encode_request(method, path, body);
        let what = format!("vphoned {method} {path} via {}", self.connector.describe());
        tracing::debug!(%what, bytes = req.len(), "vphoned request");
        let exchange = async {
            let mut stream = tokio::time::timeout(self.connect_timeout, self.connector.connect())
                .await
                .map_err(|_| {
                    Error::Timeout(self.connect_timeout, format!("connecting for {what}"))
                })??;
            stream.write_all(&req).await?;
            stream.flush().await?;
            // Keep the write half open (no shutdown) until the reply is read.
            let resp = read_response(&mut stream).await?;
            drop(stream);
            Ok::<_, Error>(resp)
        };
        tokio::time::timeout(timeout, exchange)
            .await
            .map_err(|_| Error::Timeout(timeout, what))?
    }

    /// `GET /v1/health` with a 10 s timeout.
    pub async fn health(&self) -> Result<Health> {
        self.health_with_timeout(HEALTH_TIMEOUT).await
    }

    /// `GET /v1/health` with an explicit timeout.
    pub async fn health_with_timeout(&self, timeout: Duration) -> Result<Health> {
        let resp = self.request("GET", "/v1/health", None, timeout).await?;
        serde_json::from_slice(&resp.body).map_err(|e| {
            Error::protocol(format!(
                "bad /v1/health reply (HTTP {}): {e}: {}",
                resp.status,
                resp.body_snippet()
            ))
        })
    }

    /// `POST /v1/rpc` with the default timeout; returns `result`.
    pub async fn rpc(&self, method: &str, params: Value) -> Result<Value> {
        self.rpc_with_timeout(method, params, self.rpc_timeout)
            .await
    }

    /// `POST /v1/rpc` `{"method","params","id"}`. Returns `result` (or the whole reply when
    /// it has none). `error {code,message}` becomes [`Error::Protocol`], or
    /// [`Error::Unsupported`] for unknown methods.
    pub async fn rpc_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value> {
        let params = if params.is_null() { json!({}) } else { params };
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = serde_json::to_vec(&RpcEnvelope {
            method,
            params: &params,
            id,
        })?;
        let resp = self
            .request(
                "POST",
                "/v1/rpc",
                Some(("application/json", &body)),
                timeout,
            )
            .await?;
        parse_rpc_reply(method, &resp)
    }

    /// Upload `bytes` to `guest_path` (`PUT /v1/files/content?path=...`), 600 s timeout.
    pub async fn upload(&self, guest_path: &str, bytes: &[u8]) -> Result<()> {
        let path = format!("/v1/files/content?path={}", urlencoding::encode(guest_path));
        let resp = self
            .request(
                "PUT",
                &path,
                Some(("application/octet-stream", bytes)),
                UPLOAD_TIMEOUT,
            )
            .await?;
        if resp.status != 200 {
            return Err(Error::protocol(format!(
                "vphoned upload of {guest_path} failed: HTTP {}: {}",
                resp.status,
                resp.body_snippet()
            )));
        }
        Ok(())
    }

    /// Install a local `.ipa`: upload it to `/var/root/Library/Caches/<file name>`, then
    /// `apps.install {path}` (vphoned signs it in the guest). Returns the RPC result.
    pub async fn install_ipa(&self, local: &Path) -> Result<Value> {
        let is_ipa = local
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ipa"));
        if !is_ipa {
            return Err(Error::Config(format!("{} is not an .ipa", local.display())));
        }
        let name = local
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::Config(format!("bad .ipa file name: {}", local.display())))?;
        let guest = format!("{GUEST_IPA_DIR}/{name}");
        let data = tokio::fs::read(local)
            .await
            .map_err(|e| Error::NotFound(format!("cannot read {}: {e}", local.display())))?;
        self.upload(&guest, &data).await?;
        self.rpc_with_timeout("apps.install", json!({ "path": guest }), INSTALL_TIMEOUT)
            .await
    }

    /// `apps.launch {bundle_id}`.
    pub async fn launch(&self, bundle_id: &str) -> Result<Value> {
        self.rpc("apps.launch", json!({ "bundle_id": bundle_id }))
            .await
    }

    /// `apps.terminate {bundle_id}`.
    pub async fn terminate(&self, bundle_id: &str) -> Result<Value> {
        self.rpc("apps.terminate", json!({ "bundle_id": bundle_id }))
            .await
    }

    /// `screen.screenshot {}`: `result.data` is a base64 JPEG.
    pub async fn screenshot(&self) -> Result<Screenshot> {
        let result = self
            .rpc_with_timeout("screen.screenshot", json!({}), SCREENSHOT_TIMEOUT)
            .await?;
        let data = result
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::protocol("screen.screenshot reply has no result.data"))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .map_err(|e| Error::protocol(format!("screen.screenshot data is not base64: {e}")))?;
        Ok(Screenshot::from_bytes(bytes))
    }

    /// `input.tap {x, y}` in screen points.
    pub async fn tap(&self, x: f64, y: f64) -> Result<()> {
        self.rpc("input.tap", json!({ "x": x, "y": y }))
            .await
            .map(drop)
    }

    /// `input.swipe {x1, y1, x2, y2, seconds, steps}` in screen points.
    pub async fn swipe(
        &self,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        seconds: f64,
        steps: u32,
    ) -> Result<()> {
        let params =
            json!({ "x1": x1, "y1": y1, "x2": x2, "y2": y2, "seconds": seconds, "steps": steps });
        let timeout = self.rpc_timeout + Duration::from_secs_f64(seconds.clamp(0.0, 600.0));
        self.rpc_with_timeout("input.swipe", params, timeout)
            .await
            .map(drop)
    }

    /// `input.button {name}`: home | power | wake | volume-up | volume-down.
    pub async fn button(&self, name: &str) -> Result<()> {
        self.rpc("input.button", json!({ "name": name }))
            .await
            .map(drop)
    }

    /// `device.screen`: screen size in points.
    pub async fn screen_size(&self) -> Result<ScreenSize> {
        let result = self.rpc("device.screen", json!({})).await?;
        serde_json::from_value(result.clone())
            .map_err(|e| Error::protocol(format!("bad device.screen reply {result}: {e}")))
    }

    /// `screen.unlock {timeout_ms: 60000}`. Returns true when the reply says `locked: false`.
    pub async fn unlock(&self) -> Result<bool> {
        let result = self
            .rpc_with_timeout(
                "screen.unlock",
                json!({ "timeout_ms": UNLOCK_GUEST_TIMEOUT_MS }),
                UNLOCK_TIMEOUT,
            )
            .await?;
        Ok(result.get("locked").and_then(Value::as_bool) == Some(false))
    }

    /// `logs.syslog {seconds, process?, max_lines}`: blocks for `seconds` (clamped to the
    /// server's 0.1..=60) collecting the guest's syslog.
    pub async fn syslog(
        &self,
        seconds: f64,
        process: Option<&str>,
        max_lines: usize,
    ) -> Result<Vec<LogLine>> {
        let seconds = clamp_syslog_seconds(seconds);
        let mut params = json!({ "seconds": seconds, "max_lines": max_lines });
        if let Some(p) = process {
            params["process"] = json!(p);
        }
        let timeout = Duration::from_secs_f64(seconds + 60.0);
        let result = self
            .rpc_with_timeout("logs.syslog", params, timeout)
            .await?;
        Ok(syslog_entries(&result, process))
    }

    /// `system.shutdown {force}`.
    pub async fn shutdown(&self, force: bool) -> Result<Value> {
        self.rpc("system.shutdown", json!({ "force": force })).await
    }
}

/// Clamp a syslog window to vphoned's accepted range (it rejects values outside 0.1–60).
pub fn clamp_syslog_seconds(seconds: f64) -> f64 {
    if seconds.is_nan() {
        return 0.1;
    }
    seconds.clamp(0.1, 60.0)
}

/// Map `logs.syslog`'s `{entries:[{date,level,subsystem,category,message}]}` to [`LogLine`]s.
pub fn syslog_entries(result: &Value, process: Option<&str>) -> Vec<LogLine> {
    let Some(entries) = result.get("entries").and_then(Value::as_array) else {
        return Vec::new();
    };
    let s = |e: &Value, k: &str| e.get(k).and_then(Value::as_str).map(str::to_string);
    entries
        .iter()
        .map(|e| LogLine {
            timestamp: s(e, "date"),
            level: s(e, "level"),
            process: s(e, "process").or_else(|| process.map(str::to_string)),
            message: s(e, "message").unwrap_or_else(|| e.to_string()),
        })
        .collect()
}

/// Interpret an RPC HTTP response. Errors arrive as HTTP 400 with a JSON body, so the body is
/// parsed before the status is judged.
pub fn parse_rpc_reply(method: &str, resp: &HttpResponse) -> Result<Value> {
    let reply: Value = match serde_json::from_slice(&resp.body) {
        Ok(v) => v,
        Err(e) => {
            return Err(Error::protocol(format!(
                "vphoned {method}: HTTP {} with non-JSON body ({e}): {}",
                resp.status,
                resp.body_snippet()
            )))
        }
    };
    if let Some(err) = reply.get("error").filter(|e| !e.is_null()) {
        let code = err.get("code").and_then(Value::as_str).unwrap_or("unknown");
        let message = err.get("message").and_then(Value::as_str).unwrap_or("");
        if code == "invalid_operation" && message.starts_with("Unknown method") {
            return Err(Error::unsupported(
                "vphone",
                format!("vphoned has no RPC '{method}': {message}"),
            ));
        }
        return Err(Error::protocol(format!(
            "vphoned {method} failed: {code}: {message}"
        )));
    }
    if !resp.is_success() {
        return Err(Error::protocol(format!(
            "vphoned {method}: HTTP {}: {}",
            resp.status,
            resp.body_snippet()
        )));
    }
    Ok(match reply.get("result") {
        Some(r) => r.clone(),
        None => reply,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;
    use tokio::net::UnixListener;

    #[test]
    fn encode_get_has_no_body_headers() {
        let req = encode_request("GET", "/v1/health", None);
        assert_eq!(
            req,
            b"GET /v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        );
    }

    #[test]
    fn encode_post_with_body() {
        let req = encode_request("POST", "/v1/rpc", Some(("application/json", b"{}")));
        assert_eq!(
            req,
            b"POST /v1/rpc HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
              Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{}"
        );
    }

    #[tokio::test]
    async fn response_content_length_does_not_wait_for_eof() {
        let (mut server, client) = tokio::io::duplex(4096);
        server
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nX-A: b\r\n\r\nhelloEXTRA")
            .await
            .unwrap();
        // `server` stays open: reading must stop at Content-Length.
        let resp = tokio::time::timeout(Duration::from_secs(2), read_response(client))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"hello");
        assert_eq!(resp.header("x-a"), Some("b"));
        drop(server);
    }

    #[tokio::test]
    async fn response_chunked() {
        let raw =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nWiki\r\n6;ext=1\r\npedia \r\n0\r\nT: x\r\n\r\n";
        let (mut server, client) = tokio::io::duplex(4096);
        server.write_all(raw).await.unwrap();
        let resp = tokio::time::timeout(Duration::from_secs(2), read_response(client))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resp.body, b"Wikipedia ");
        drop(server);
    }

    #[tokio::test]
    async fn response_eof_framed_and_errors() {
        let resp = read_response(&b"HTTP/1.0 404 Not Found\r\n\r\nnope"[..])
            .await
            .unwrap();
        assert_eq!((resp.status, resp.body.as_slice()), (404, &b"nope"[..]));
        assert!(read_response(&b""[..]).await.is_err());
        // Regression: a chunk size that overflows `len + size` must be rejected, not panic.
        let mut evil = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10\r\n".to_vec();
        evil.extend_from_slice(&[b'a'; 16]);
        evil.extend_from_slice(b"\r\nFFFFFFFFFFFFFFFF\r\n");
        let e = read_response(&evil[..]).await.unwrap_err();
        assert!(e.to_string().contains("too large"), "{e}");
        // A huge Content-Length within the cap but with a short body fails cleanly.
        let e = read_response(&b"HTTP/1.1 200 OK\r\nContent-Length: 200000000\r\n\r\nshort"[..])
            .await
            .unwrap_err();
        assert!(e.to_string().contains("connection closed"), "{e}");
        let e = read_response(&b"HTTP/1.1 200 OK\r\nContent-Length: 999999999999\r\n\r\n"[..])
            .await
            .unwrap_err();
        assert!(e.to_string().contains("too large"), "{e}");
        assert!(read_response(&b"SSH-2.0\r\n\r\n"[..]).await.is_err());
        assert!(
            read_response(&b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort"[..])
                .await
                .is_err()
        );
        assert!(read_response(&b"HTTP/1.1 200 OK\r\nbroken\r\n\r\n"[..])
            .await
            .is_err());
        assert!(read_response(&b"HTTP/1.1 200 OK\r\nContent-Le"[..])
            .await
            .is_err());
    }

    #[tokio::test]
    async fn handshake_keeps_following_bytes() {
        let (mut server, mut client) = tokio::io::duplex(4096);
        // OK line and the HTTP reply arrive in one write.
        server
            .write_all(b"OK 1073741824\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi")
            .await
            .unwrap();
        uds_handshake(&mut client, 1339).await.unwrap();
        let mut sent = [0u8; 13];
        server.read_exact(&mut sent).await.unwrap();
        assert_eq!(&sent, b"CONNECT 1339\n");
        let resp = read_response(&mut client).await.unwrap();
        assert_eq!(resp.body, b"hi");
    }

    #[tokio::test]
    async fn handshake_refused() {
        let (mut server, mut client) = tokio::io::duplex(4096);
        server.write_all(b"FAILURE\n").await.unwrap();
        assert!(uds_handshake(&mut client, 1339).await.is_err());
        drop(server);
        let (server, mut client) = tokio::io::duplex(4096);
        drop(server);
        assert!(uds_handshake(&mut client, 1339).await.is_err());
    }

    #[test]
    fn rpc_reply_mapping() {
        let ok = |s: u16, b: &str| HttpResponse {
            status: s,
            headers: vec![],
            body: b.as_bytes().to_vec(),
        };
        assert_eq!(
            parse_rpc_reply(
                "m",
                &ok(200, r#"{"type":"response","id":1,"result":{"a":1}}"#)
            )
            .unwrap(),
            json!({"a":1})
        );
        assert_eq!(
            parse_rpc_reply("m", &ok(200, r#"{"x":2}"#)).unwrap(),
            json!({"x":2})
        );
        let e = parse_rpc_reply(
            "m",
            &ok(400, r#"{"error":{"code":"unavailable","message":"busy"}}"#),
        )
        .unwrap_err();
        assert!(
            matches!(e, Error::Protocol(ref m) if m.contains("unavailable: busy")),
            "{e}"
        );
        let e = parse_rpc_reply(
            "x.y",
            &ok(
                400,
                r#"{"error":{"code":"invalid_operation","message":"Unknown method: x.y"}}"#,
            ),
        )
        .unwrap_err();
        assert!(matches!(e, Error::Unsupported { .. }), "{e}");
        assert!(parse_rpc_reply("m", &ok(500, "oops")).is_err());
        assert!(parse_rpc_reply("m", &ok(500, "{}")).is_err());
    }

    #[test]
    fn syslog_mapping_and_clamp() {
        assert_eq!(clamp_syslog_seconds(0.0), 0.1);
        assert_eq!(clamp_syslog_seconds(120.0), 60.0);
        assert_eq!(clamp_syslog_seconds(5.0), 5.0);
        assert_eq!(clamp_syslog_seconds(f64::NAN), 0.1);
        let r = json!({"entries":[
            {"date":"2026-01-01 10:00:00.000","level":"Error","subsystem":"s","category":"c","message":"boom"},
            {"message":"m2","process":"Other"},
            {"weird":true}
        ],"truncated":false});
        let lines = syslog_entries(&r, Some("App"));
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0].timestamp.as_deref(),
            Some("2026-01-01 10:00:00.000")
        );
        assert_eq!(lines[0].level.as_deref(), Some("Error"));
        assert_eq!(lines[0].process.as_deref(), Some("App"));
        assert_eq!(lines[0].message, "boom");
        assert_eq!(lines[1].process.as_deref(), Some("Other"));
        assert_eq!(lines[2].message, r#"{"weird":true}"#);
        assert!(syslog_entries(&json!({}), None).is_empty());
    }

    // ---- in-process fake vphoned over a hybrid-vsock unix socket ----

    /// One recorded raw request (everything the client sent after the CONNECT line).
    #[derive(Debug, Clone)]
    pub(crate) struct Recorded {
        pub connect_line: String,
        pub raw: Vec<u8>,
    }

    impl Recorded {
        pub fn head(&self) -> String {
            let end = find(&self.raw, b"\r\n\r\n")
                .map(|i| i + 4)
                .unwrap_or(self.raw.len());
            String::from_utf8_lossy(&self.raw[..end]).into_owned()
        }
        pub fn body(&self) -> &[u8] {
            let end = find(&self.raw, b"\r\n\r\n")
                .map(|i| i + 4)
                .unwrap_or(self.raw.len());
            &self.raw[end..]
        }
        pub fn json(&self) -> Value {
            serde_json::from_slice(self.body()).unwrap()
        }
    }

    fn find(h: &[u8], n: &[u8]) -> Option<usize> {
        h.windows(n.len()).position(|w| w == n)
    }

    pub(crate) type Handler = Arc<dyn Fn(&Recorded) -> (u16, Vec<u8>) + Send + Sync>;

    /// Fake vphoned: implements the CONNECT handshake and HTTP, records requests, and keeps
    /// each socket open after replying (like vphoned) so clients must not wait for EOF.
    /// Fails (panics in the server task, recorded as `eof_before_reply`) if a client
    /// half-closes before the reply.
    pub(crate) struct FakeVphoned {
        _dir: Option<tempfile::TempDir>,
        path: PathBuf,
        pub cid: u32,
        pub requests: Arc<StdMutex<Vec<Recorded>>>,
        pub eof_before_reply: Arc<StdMutex<u32>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for FakeVphoned {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    impl FakeVphoned {
        pub fn start(handler: Handler) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut fake = Self::start_in(dir.path().to_path_buf(), 7, handler);
            fake._dir = Some(dir);
            fake
        }

        /// Serve `<dir>/<cid>.sock` (the directory must outlive the fake).
        pub fn start_in(dir: PathBuf, cid: u32, handler: Handler) -> Self {
            let listener = UnixListener::bind(dir.join(format!("{cid}.sock"))).unwrap();
            let requests = Arc::new(StdMutex::new(Vec::new()));
            let eof = Arc::new(StdMutex::new(0));
            let (reqs, eof2) = (requests.clone(), eof.clone());
            let task = tokio::spawn(async move {
                loop {
                    let Ok((sock, _)) = listener.accept().await else {
                        return;
                    };
                    let (reqs, eof, handler) = (reqs.clone(), eof2.clone(), handler.clone());
                    tokio::spawn(async move { serve_one(sock, reqs, eof, handler).await });
                }
            });
            FakeVphoned {
                _dir: None,
                path: dir,
                cid,
                requests,
                eof_before_reply: eof,
                task,
            }
        }

        pub fn path(&self) -> &Path {
            &self.path
        }

        pub fn client(&self) -> VphonedClient {
            VphonedClient::new(UdsConnector::new(&self.path, self.cid))
        }

        pub fn recorded(&self) -> Vec<Recorded> {
            self.requests.lock().unwrap().clone()
        }

        pub fn json_handler(f: impl Fn(&str, &Value) -> Value + Send + Sync + 'static) -> Handler {
            Arc::new(move |r: &Recorded| {
                if r.head().starts_with("GET /v1/health") {
                    return (
                        200,
                        br#"{"name":"vphoned","status":"ok","capabilities":["clock"]}"#.to_vec(),
                    );
                }
                if r.head().starts_with("PUT ") {
                    return (200, br#"{"ok":true}"#.to_vec());
                }
                let req = r.json();
                let method = req["method"].as_str().unwrap_or_default().to_string();
                let result = f(&method, &req["params"]);
                let body = json!({"type":"response","id":req["id"],"result":result});
                (200, serde_json::to_vec(&body).unwrap())
            })
        }
    }

    async fn serve_one(
        mut sock: tokio::net::UnixStream,
        reqs: Arc<StdMutex<Vec<Recorded>>>,
        eof: Arc<StdMutex<u32>>,
        handler: Handler,
    ) {
        // CONNECT line.
        let mut line = Vec::new();
        loop {
            let mut b = [0u8; 1];
            if sock.read(&mut b).await.unwrap_or(0) == 0 {
                return;
            }
            if b[0] == b'\n' {
                break;
            }
            line.push(b[0]);
        }
        sock.write_all(b"OK 1073741824\n").await.unwrap();
        // Read headers + Content-Length body.
        let mut raw = Vec::new();
        let mut buf = [0u8; 65536];
        let mut need: Option<usize> = None;
        loop {
            if let Some(n) = need {
                if raw.len() >= n {
                    break;
                }
            } else if let Some(i) = find(&raw, b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&raw[..i]).to_ascii_lowercase();
                let cl = head
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                need = Some(i + 4 + cl);
                continue;
            }
            let n = sock.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                *eof.lock().unwrap() += 1;
                return;
            }
            raw.extend_from_slice(&buf[..n]);
        }
        // A client that half-closes after writing would make vphoned drop the request.
        if let Ok(Ok(0)) =
            tokio::time::timeout(Duration::from_millis(30), sock.read(&mut buf)).await
        {
            *eof.lock().unwrap() += 1;
            return;
        }
        let rec = Recorded {
            connect_line: String::from_utf8_lossy(&line).into_owned(),
            raw,
        };
        reqs.lock().unwrap().push(rec.clone());
        let (status, body) = handler(&rec);
        let reply = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let mut out = reply.into_bytes();
        out.extend_from_slice(&body);
        let _ = sock.write_all(&out).await;
        // Linger like vphoned (~30 s): never close first.
        tokio::time::sleep(Duration::from_secs(30)).await;
    }

    #[tokio::test]
    async fn health_and_rpc_exact_bytes() {
        let fake = FakeVphoned::start(FakeVphoned::json_handler(|m, _| json!({"method": m})));
        let c = fake.client();
        let h = tokio::time::timeout(Duration::from_secs(5), c.health())
            .await
            .unwrap()
            .unwrap();
        assert!(h.is_ok() && h.is_up());
        assert_eq!(h.capabilities, vec!["clock"]);
        let r = tokio::time::timeout(
            Duration::from_secs(5),
            c.rpc("apps.launch", json!({"bundle_id":"a.b"})),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(r, json!({"method":"apps.launch"}));

        let rec = fake.recorded();
        assert_eq!(rec.len(), 2);
        assert_eq!(rec[0].connect_line, "CONNECT 1339");
        assert_eq!(
            rec[0].raw,
            b"GET /v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        );
        let body = br#"{"method":"apps.launch","params":{"bundle_id":"a.b"},"id":1}"#;
        let mut expect = format!(
            "POST /v1/rpc HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        expect.extend_from_slice(body);
        assert_eq!(rec[1].raw, expect);
        assert_eq!(*fake.eof_before_reply.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn rpc_error_over_http_400() {
        let fake = FakeVphoned::start(Arc::new(|_r: &Recorded| {
            (
                400,
                br#"{"type":"response","id":1,"error":{"code":"unavailable","message":"later"}}"#
                    .to_vec(),
            )
        }));
        let e = fake
            .client()
            .rpc("screen.unlock", json!({}))
            .await
            .unwrap_err();
        assert!(e.to_string().contains("unavailable: later"), "{e}");
    }

    #[tokio::test]
    async fn upload_and_install_ipa() {
        let fake = FakeVphoned::start(FakeVphoned::json_handler(
            |_, p| json!({"msg":"installed", "echo": p}),
        ));
        let tmp = tempfile::tempdir().unwrap();
        let ipa = tmp.path().join("My App.ipa");
        let payload: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&ipa, &payload).unwrap();
        let c = fake.client();
        let r = tokio::time::timeout(Duration::from_secs(10), c.install_ipa(&ipa))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(r["echo"]["path"], "/var/root/Library/Caches/My App.ipa");
        let rec = fake.recorded();
        assert_eq!(rec.len(), 2);
        assert_eq!(
            rec[0].head(),
            format!(
                "PUT /v1/files/content?path=%2Fvar%2Froot%2FLibrary%2FCaches%2FMy%20App.ipa HTTP/1.1\r\n\
                 Host: localhost\r\nConnection: close\r\nContent-Type: application/octet-stream\r\n\
                 Content-Length: {}\r\n\r\n",
                payload.len()
            )
        );
        assert_eq!(rec[0].body(), payload.as_slice());
        assert_eq!(rec[1].json()["method"], "apps.install");
        assert_eq!(
            rec[1].json()["params"],
            json!({"path": "/var/root/Library/Caches/My App.ipa"})
        );
        // Request ids increase.
        assert_eq!(rec[1].json()["id"], 1);

        let not_ipa = tmp.path().join("App.app");
        std::fs::write(&not_ipa, b"x").unwrap();
        assert!(matches!(
            c.install_ipa(&not_ipa).await,
            Err(Error::Config(_))
        ));
    }

    #[tokio::test]
    async fn upload_non_200_fails() {
        let fake = FakeVphoned::start(Arc::new(|_r: &Recorded| (403, b"denied".to_vec())));
        let e = fake.client().upload("/x", b"abc").await.unwrap_err();
        assert!(e.to_string().contains("HTTP 403"), "{e}");
    }

    #[tokio::test]
    async fn typed_helpers_send_documented_params() {
        // 1x1 JPEG-ish header: SOI + SOF0 with 2796x1290.
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08];
        jpg.extend_from_slice(&2796u16.to_be_bytes());
        jpg.extend_from_slice(&1290u16.to_be_bytes());
        jpg.extend_from_slice(&[0u8; 10]);
        let b64 = base64::engine::general_purpose::STANDARD.encode(&jpg);
        let fake = FakeVphoned::start(FakeVphoned::json_handler(move |m, _| match m {
            "screen.screenshot" => json!({"data": b64}),
            "device.screen" => json!({"width":430,"height":932}),
            "screen.unlock" => json!({"locked": false}),
            "logs.syslog" => {
                json!({"entries":[{"date":"d","level":"Default","message":"hi"}],"truncated":false})
            }
            _ => json!({}),
        }));
        let c = fake.client();
        let shot = c.screenshot().await.unwrap();
        assert_eq!((shot.width, shot.height), (1290, 2796));
        assert_eq!(shot.format, macbox_core::ImageFormat::Jpeg);
        c.tap(10.0, 20.5).await.unwrap();
        c.swipe(1.0, 2.0, 3.0, 4.0, 0.7, 20).await.unwrap();
        c.button("home").await.unwrap();
        assert_eq!(
            c.screen_size().await.unwrap(),
            ScreenSize {
                width: 430.0,
                height: 932.0,
                scale: None
            }
        );
        assert!(c.unlock().await.unwrap());
        let logs = c.syslog(500.0, Some("App"), 10).await.unwrap();
        assert_eq!(logs[0].message, "hi");
        c.syslog(1.0, None, 5).await.unwrap();
        c.launch("a.b").await.unwrap();
        c.terminate("a.b").await.unwrap();
        c.shutdown(true).await.unwrap();

        let calls: Vec<(String, Value)> = fake
            .recorded()
            .iter()
            .map(|r| {
                (
                    r.json()["method"].as_str().unwrap().to_string(),
                    r.json()["params"].clone(),
                )
            })
            .collect();
        let expect = vec![
            ("screen.screenshot", json!({})),
            ("input.tap", json!({"x":10.0,"y":20.5})),
            (
                "input.swipe",
                json!({"x1":1.0,"y1":2.0,"x2":3.0,"y2":4.0,"seconds":0.7,"steps":20}),
            ),
            ("input.button", json!({"name":"home"})),
            ("device.screen", json!({})),
            ("screen.unlock", json!({"timeout_ms":60000})),
            (
                "logs.syslog",
                json!({"seconds":60.0,"process":"App","max_lines":10}),
            ),
            ("logs.syslog", json!({"seconds":1.0,"max_lines":5})),
            ("apps.launch", json!({"bundle_id":"a.b"})),
            ("apps.terminate", json!({"bundle_id":"a.b"})),
            ("system.shutdown", json!({"force":true})),
        ];
        let expect: Vec<(String, Value)> = expect
            .into_iter()
            .map(|(m, p)| (m.to_string(), p))
            .collect();
        assert_eq!(calls, expect);
    }

    #[tokio::test]
    async fn connect_failure_and_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let c = VphonedClient::new(UdsConnector::new(dir.path(), 3));
        assert!(c.health().await.is_err());

        // Server accepts and handshakes but never replies: the request must time out.
        let fake = FakeVphoned::start(Arc::new(|_r: &Recorded| (200, b"{}".to_vec())));
        let path = fake.path().join("9.sock");
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut b = [0u8; 13];
            s.read_exact(&mut b).await.unwrap();
            s.write_all(b"OK 1\n").await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let c = VphonedClient::new(UdsConnector::new(fake.path(), 9));
        let e = c
            .request("GET", "/v1/health", None, Duration::from_millis(300))
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Timeout(..)), "{e}");
    }

    #[cfg(not(target_os = "linux"))]
    #[tokio::test]
    async fn kernel_vsock_unsupported_off_linux() {
        let c = VphonedClient::new(VsockConnector::new(3));
        assert!(matches!(c.health().await, Err(Error::Unsupported { .. })));
    }
}
