//! envd client: run commands and move files inside a sandbox.
//!
//! envd is the daemon on port 49983 in every E2B sandbox. The JS SDK (e2b 2.67.1)
//! talks to it in two ways, and this module does the same:
//!
//! - **Commands** over Connect-RPC, JSON codec (`createConnectTransport({useBinaryFormat:
//!   false})` in the `Sandbox` constructor, `node_modules/e2b/dist/index.js`). Service
//!   `process.Process`, method `Start` (server streaming), schema in the embedded
//!   descriptor for `process/process.proto` (same file, `file_process_process`). The
//!   request is `StartRequest{process:{cmd:"/bin/bash", args:["-l","-c",<cmd>], envs,
//!   cwd}, stdin:false}` (`Commands.start`, `DEFAULT_SHELL`). The response is a stream of
//!   `StartResponse{event: ProcessEvent{start{pid} | data{stdout|stderr: bytes} |
//!   end{exitCode, exited, status, error} | keepalive{}}}`.
//! - **Files** over plain HTTP (`EnvdApiClient`, OpenAPI `paths["/files"]` in
//!   `index.d.ts`): `GET /files?path=&username=` returns the bytes; `POST /files?path=&username=`
//!   with a `multipart/form-data` body, field `file` (the SDK's default, non-octet-stream
//!   path in `Filesystem.write`).
//!
//! Headers on every envd request (`Sandbox` constructor, `rpcFetch`, `EnvdApiClient`):
//! `X-Access-Token: <envdAccessToken>`, `E2b-Sandbox-Id`, `E2b-Sandbox-Port: 49983`.
//! RPCs add `Authorization: Basic base64("<user>:")` (`authenticationHeader`) and
//! `Keepalive-Ping-Interval: 50` (seconds). Connect streaming framing: each message is
//! `[flags u8][len u32 BE][JSON]`; flag `0x02` marks the end-of-stream message
//! `{"error"?:{code,message},"metadata"?:{}}` (`@connectrpc/connect`
//! `protocol-connect/end-stream.js`). Headers per `protocol-connect/request-header.js`:
//! `Content-Type: application/connect+json`, `Connect-Protocol-Version: 1`,
//! `Connect-Timeout-Ms`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::Deserialize;
use serde_json::Value;

use crate::api::SandboxHandle;
use crate::auth::Secret;
use crate::config::{ConnectionConfig, ENVD_PORT};
use crate::error::{E2bError, Result};

/// The SDK's default user for commands and files.
pub const DEFAULT_USER: &str = "user";

/// Connect end-of-stream flag.
pub const END_STREAM_FLAG: u8 = 0b0000_0010;
/// Connect compressed-message flag (we never ask for compression).
pub const COMPRESSED_FLAG: u8 = 0b0000_0001;

/// Frame one Connect streaming message.
pub fn envelope(flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(flags);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// Incremental decoder for Connect streaming frames: HTTP chunks can split frames
/// anywhere, so bytes are buffered until a whole frame is present.
#[derive(Debug, Default)]
pub struct EnvelopeDecoder {
    buf: Vec<u8>,
}

impl EnvelopeDecoder {
    /// Append bytes from the wire.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Next complete `(flags, payload)` frame, if buffered.
    pub fn next_frame(&mut self) -> Option<(u8, Vec<u8>)> {
        if self.buf.len() < 5 {
            return None;
        }
        let len = u32::from_be_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
        if self.buf.len() < 5 + len {
            return None;
        }
        let flags = self.buf[0];
        let payload = self.buf[5..5 + len].to_vec();
        self.buf.drain(..5 + len);
        Some((flags, payload))
    }

    /// Bytes left over that do not form a whole frame.
    pub fn pending(&self) -> usize {
        self.buf.len()
    }
}

/// Options for [`EnvdClient::run`].
#[derive(Debug, Clone)]
pub struct CommandOptions {
    /// Run as this user (`Authorization: Basic base64("<user>:")`). Default `user`.
    pub user: String,
    pub cwd: Option<String>,
    pub envs: BTreeMap<String, String>,
    /// Client deadline for the whole command; also sent as `Connect-Timeout-Ms`.
    pub timeout: Duration,
    /// Interpreter and flags before the command string. Default `/bin/bash -l -c`.
    pub shell: Vec<String>,
}

impl Default for CommandOptions {
    fn default() -> Self {
        CommandOptions {
            user: DEFAULT_USER.into(),
            cwd: None,
            envs: BTreeMap::new(),
            // Same default as the SDK's defaultProcessConnectionTimeout.
            timeout: Duration::from_secs(60),
            shell: vec!["/bin/bash".into(), "-l".into(), "-c".into()],
        }
    }
}

impl CommandOptions {
    /// Default options with a different deadline.
    pub fn with_timeout(timeout: Duration) -> Self {
        CommandOptions {
            timeout,
            ..Default::default()
        }
    }

    /// Same options as another user.
    pub fn as_user(mut self, user: &str) -> Self {
        self.user = user.into();
        self
    }
}

/// Result of a finished command. A non-zero exit is not an error here; see
/// [`CommandOutput::check`].
#[derive(Debug, Clone, Default)]
pub struct CommandOutput {
    pub pid: u32,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    /// envd's `status` string, e.g. `exit status 1`.
    pub status: Option<String>,
    /// envd's `error` string when the process could not run.
    pub error: Option<String>,
    /// Wall time on the client.
    pub elapsed: Duration,
}

impl CommandOutput {
    /// Stdout then stderr.
    pub fn combined(&self) -> String {
        let mut s = self.stdout.clone();
        s.push_str(&self.stderr);
        s
    }

    /// The last `n` characters of the combined output.
    pub fn tail(&self, n: usize) -> String {
        let c = self.combined();
        let chars: Vec<char> = c.chars().collect();
        chars[chars.len().saturating_sub(n)..].iter().collect()
    }

    /// `Err(CommandFailed)` unless the exit code is 0.
    pub fn check(self, sandbox_id: &str, cmd: &str) -> Result<Self> {
        if self.exit_code == 0 && self.error.is_none() {
            Ok(self)
        } else {
            Err(E2bError::CommandFailed {
                sandbox_id: sandbox_id.into(),
                cmd: cmd.chars().take(300).collect(),
                exit_code: self.exit_code,
                tail: format!("{}{}", self.tail(3000), self.error.as_deref().unwrap_or("")),
            })
        }
    }
}

/// A piece of output as it arrives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputChunk {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
}

#[derive(Debug, Deserialize)]
pub(crate) struct StartResponseWire {
    #[serde(default)]
    pub(crate) event: Option<ProcessEventWire>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ProcessEventWire {
    #[serde(default)]
    pub(crate) start: Option<StartEventWire>,
    #[serde(default)]
    pub(crate) data: Option<DataEventWire>,
    #[serde(default)]
    pub(crate) end: Option<EndEventWire>,
    #[serde(default)]
    pub(crate) keepalive: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StartEventWire {
    #[serde(default)]
    pub(crate) pid: u32,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DataEventWire {
    #[serde(default)]
    pub(crate) stdout: Option<String>,
    #[serde(default)]
    pub(crate) stderr: Option<String>,
    #[serde(default)]
    pub(crate) pty: Option<String>,
}

// proto3 JSON leaves out zero values: a clean exit has no exitCode at all.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EndEventWire {
    #[serde(default)]
    pub(crate) exit_code: i32,
    #[serde(default)]
    #[allow(dead_code)]
    pub(crate) exited: bool,
    #[serde(default)]
    pub(crate) status: Option<String>,
    #[serde(default)]
    pub(crate) error: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct EndStreamWire {
    #[serde(default)]
    pub(crate) error: Option<ConnectErrorWire>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ConnectErrorWire {
    #[serde(default)]
    pub(crate) code: String,
    #[serde(default)]
    pub(crate) message: Option<String>,
}

pub(crate) fn b64(s: &str) -> Result<Vec<u8>> {
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    STANDARD
        .decode(s)
        .or_else(|_| STANDARD_NO_PAD.decode(s))
        .or_else(|_| URL_SAFE.decode(s))
        .or_else(|_| URL_SAFE_NO_PAD.decode(s))
        .map_err(|e| E2bError::Protocol(format!("bad base64 in process output: {e}")))
}

/// Client for one sandbox's envd. Cheap to clone.
#[derive(Clone)]
pub struct EnvdClient {
    pub(crate) http: reqwest::Client,
    pub(crate) base: String,
    sandbox_id: String,
    token: Option<Secret>,
    envd_version: String,
    pub(crate) request_timeout: Duration,
}

impl std::fmt::Debug for EnvdClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnvdClient")
            .field("base", &self.base)
            .field("sandbox_id", &self.sandbox_id)
            .field("envd_version", &self.envd_version)
            .finish_non_exhaustive()
    }
}

impl EnvdClient {
    pub(crate) fn new(
        http: reqwest::Client,
        cfg: Arc<ConnectionConfig>,
        sb: &SandboxHandle,
    ) -> Self {
        EnvdClient {
            http,
            base: cfg.envd_url(&sb.sandbox_id, sb.domain.as_deref()),
            sandbox_id: sb.sandbox_id.clone(),
            token: sb.envd_access_token.clone(),
            envd_version: sb.envd_version.clone(),
            request_timeout: cfg.request_timeout,
        }
    }

    /// The sandbox this client talks to.
    pub fn sandbox_id(&self) -> &str {
        &self.sandbox_id
    }

    /// envd base URL in use.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub(crate) fn common_headers(&self) -> Result<HeaderMap> {
        let mut h = HeaderMap::new();
        h.insert(
            HeaderName::from_static("e2b-sandbox-id"),
            HeaderValue::from_str(&self.sandbox_id)
                .map_err(|_| E2bError::Invalid("sandbox id".into()))?,
        );
        h.insert(
            HeaderName::from_static("e2b-sandbox-port"),
            HeaderValue::from(ENVD_PORT),
        );
        if let Some(t) = &self.token {
            h.insert(HeaderName::from_static("x-access-token"), t.header_value()?);
        }
        Ok(h)
    }

    pub(crate) fn basic_auth(user: &str) -> Result<HeaderValue> {
        let enc = base64::engine::general_purpose::STANDARD.encode(format!("{user}:"));
        HeaderValue::from_str(&format!("Basic {enc}"))
            .map_err(|_| E2bError::Invalid(format!("user name {user:?}")))
    }

    /// `GET /health`: true when envd answers 2xx.
    pub async fn health(&self) -> Result<bool> {
        let resp = self
            .http
            .get(format!("{}/health", self.base))
            .headers(self.common_headers()?)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| E2bError::http("envd health", e))?;
        Ok(resp.status().is_success())
    }

    /// Run `true` until envd answers, or fail after `timeout`. Returns the time taken.
    pub async fn wait_ready(&self, timeout: Duration) -> Result<Duration> {
        let t0 = Instant::now();
        let mut last = String::new();
        while t0.elapsed() < timeout {
            match self
                .run(
                    "true",
                    &CommandOptions::with_timeout(Duration::from_secs(15)),
                )
                .await
            {
                Ok(o) if o.exit_code == 0 => return Ok(t0.elapsed()),
                Ok(o) => last = format!("exit {}", o.exit_code),
                Err(e) => last = e.to_string(),
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Err(E2bError::Timeout {
            after: timeout,
            what: format!("envd in sandbox {} not ready: {last}", self.sandbox_id),
        })
    }

    /// Run a shell command and collect its output (`commands.run`).
    pub async fn run(&self, cmd: &str, opts: &CommandOptions) -> Result<CommandOutput> {
        self.run_streaming(cmd, opts, |_| {}).await
    }

    /// Run a shell command, calling `on_output` for each piece of output as it
    /// arrives, and return the collected result.
    pub async fn run_streaming<F>(
        &self,
        cmd: &str,
        opts: &CommandOptions,
        mut on_output: F,
    ) -> Result<CommandOutput>
    where
        F: FnMut(OutputChunk),
    {
        let t0 = Instant::now();
        let deadline = tokio::time::Instant::now() + opts.timeout;
        let (shell, shell_args) = opts
            .shell
            .split_first()
            .ok_or_else(|| E2bError::Invalid("shell must name an executable".into()))?;
        let mut args: Vec<&str> = shell_args.iter().map(String::as_str).collect();
        args.push(cmd);
        let mut process = serde_json::json!({ "cmd": shell, "args": args, "envs": opts.envs });
        if let Some(cwd) = &opts.cwd {
            process["cwd"] = cwd.clone().into();
        }
        let msg = serde_json::json!({ "process": process, "stdin": false });
        let body = envelope(
            0,
            &serde_json::to_vec(&msg).map_err(|e| E2bError::Invalid(e.to_string()))?,
        );

        let op = format!(
            "process.Process/Start ({})",
            cmd.chars().take(60).collect::<String>()
        );
        let mut headers = self.common_headers()?;
        headers.insert(
            "content-type",
            HeaderValue::from_static("application/connect+json"),
        );
        headers.insert("connect-protocol-version", HeaderValue::from_static("1"));
        headers.insert(
            "connect-timeout-ms",
            HeaderValue::from(opts.timeout.as_millis() as u64),
        );
        headers.insert("keepalive-ping-interval", HeaderValue::from_static("50"));
        headers.insert("authorization", Self::basic_auth(&opts.user)?);

        let send = self
            .http
            .post(format!("{}/process.Process/Start", self.base))
            .headers(headers)
            .body(body)
            .send();
        let mut resp = match tokio::time::timeout_at(deadline, send).await {
            Err(_) => return Err(self.timeout_err(opts.timeout, cmd)),
            Ok(r) => r.map_err(|e| E2bError::http(op.clone(), e))?,
        };
        if !resp.status().is_success() {
            return Err(envd_http_error(&op, resp).await);
        }

        let mut out = CommandOutput::default();
        let (mut so, mut se) = (Vec::new(), Vec::new());
        let mut dec = EnvelopeDecoder::default();
        let mut ended = false;
        let mut stream_done = false;
        while !stream_done {
            let chunk = match tokio::time::timeout_at(deadline, resp.chunk()).await {
                Err(_) => return Err(self.timeout_err(opts.timeout, cmd)),
                Ok(c) => c.map_err(|e| E2bError::http(op.clone(), e))?,
            };
            let Some(chunk) = chunk else { break };
            dec.push(&chunk);
            while let Some((flags, payload)) = dec.next_frame() {
                if flags & COMPRESSED_FLAG != 0 {
                    return Err(E2bError::Protocol(
                        "compressed Connect frame (not requested)".into(),
                    ));
                }
                if flags & END_STREAM_FLAG != 0 {
                    let end: EndStreamWire = serde_json::from_slice(&payload).unwrap_or_default();
                    if let Some(e) = end.error {
                        return Err(E2bError::Envd {
                            op,
                            status: None,
                            message: e.message.unwrap_or_else(|| e.code.clone()),
                            code: Some(e.code),
                        });
                    }
                    stream_done = true;
                    break;
                }
                let m: StartResponseWire = serde_json::from_slice(&payload)
                    .map_err(|e| E2bError::Protocol(format!("{op}: bad event JSON: {e}")))?;
                let Some(ev) = m.event else { continue };
                if let Some(s) = ev.start {
                    out.pid = s.pid;
                } else if let Some(d) = ev.data {
                    if let Some(b) = d.stdout.as_deref() {
                        let bytes = b64(b)?;
                        on_output(OutputChunk::Stdout(bytes.clone()));
                        so.extend(bytes);
                    } else if let Some(b) = d.stderr.as_deref() {
                        let bytes = b64(b)?;
                        on_output(OutputChunk::Stderr(bytes.clone()));
                        se.extend(bytes);
                    } else if let Some(b) = d.pty.as_deref() {
                        so.extend(b64(b)?);
                    }
                } else if let Some(e) = ev.end {
                    out.exit_code = e.exit_code;
                    out.status = e.status.filter(|s| !s.is_empty());
                    out.error = e.error.filter(|s| !s.is_empty());
                    ended = true;
                } else if ev.keepalive.is_some() {
                    // ignore
                }
            }
        }
        if !ended {
            return Err(E2bError::Envd {
                op,
                status: None,
                code: None,
                message: "stream closed before the process end event".into(),
            });
        }
        out.stdout = String::from_utf8_lossy(&so).into_owned();
        out.stderr = String::from_utf8_lossy(&se).into_owned();
        out.elapsed = t0.elapsed();
        Ok(out)
    }

    fn timeout_err(&self, after: Duration, cmd: &str) -> E2bError {
        E2bError::Timeout {
            after,
            what: format!(
                "command in sandbox {}: {}",
                self.sandbox_id,
                cmd.chars().take(120).collect::<String>()
            ),
        }
    }

    /// Run and require exit 0.
    pub async fn run_ok(&self, cmd: &str, opts: &CommandOptions) -> Result<CommandOutput> {
        self.run(cmd, opts).await?.check(&self.sandbox_id, cmd)
    }

    /// `GET /files?path=&username=`: whole file as bytes.
    pub async fn read_file(&self, path: &str, user: Option<&str>) -> Result<Vec<u8>> {
        let op = format!("read {path}");
        let mut req = self
            .http
            .get(format!("{}/files", self.base))
            .headers(self.common_headers()?)
            .query(&[("path", path), ("username", user.unwrap_or(DEFAULT_USER))])
            .timeout(self.request_timeout);
        req = req.header("accept", "application/octet-stream");
        let resp = req
            .send()
            .await
            .map_err(|e| E2bError::http(op.clone(), e))?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(E2bError::NotFound(format!(
                "{path} in sandbox {}",
                self.sandbox_id
            )));
        }
        if !resp.status().is_success() {
            return Err(envd_http_error(&op, resp).await);
        }
        Ok(resp
            .bytes()
            .await
            .map_err(|e| E2bError::http(op, e))?
            .to_vec())
    }

    /// `POST /files?path=&username=` with one multipart `file` part. Parent
    /// directories are created; an existing file is replaced. Returns envd's
    /// `EntryInfo` list as JSON.
    pub async fn write_file(&self, path: &str, data: &[u8], user: Option<&str>) -> Result<Value> {
        let op = format!("write {path}");
        let boundary = format!("macbox-{}", uuid::Uuid::new_v4().simple());
        let body = multipart_body(&boundary, path, data);
        let resp = self
            .http
            .post(format!("{}/files", self.base))
            .headers(self.common_headers()?)
            .query(&[("path", path), ("username", user.unwrap_or(DEFAULT_USER))])
            .header(
                "content-type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body)
            .timeout(self.request_timeout.max(Duration::from_secs(300)))
            .send()
            .await
            .map_err(|e| E2bError::http(op.clone(), e))?;
        if !resp.status().is_success() {
            return Err(envd_http_error(&op, resp).await);
        }
        let bytes = resp.bytes().await.map_err(|e| E2bError::http(op, e))?;
        Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// Upload a tar archive and unpack it under `dest` (created if missing). Much
    /// faster than one request per file, and keeps file modes.
    pub async fn upload_tar(
        &self,
        tar: &[u8],
        dest: &str,
        opts: &CommandOptions,
    ) -> Result<CommandOutput> {
        let tmp = format!("/tmp/macbox-upload-{}.tar", uuid::Uuid::new_v4().simple());
        self.write_file(&tmp, tar, Some(&opts.user)).await?;
        let q = crate::session::shell_quote;
        let cmd = format!(
            "mkdir -p {d} && tar -xf {t} -C {d} --no-same-owner; rc=$?; rm -f {t}; exit $rc",
            d = q(dest),
            t = q(&tmp)
        );
        self.run_ok(&cmd, opts).await
    }
}

/// Build the multipart body the SDK's `FormData` path sends.
pub fn multipart_body(boundary: &str, filename: &str, data: &[u8]) -> Vec<u8> {
    let safe_name: String = filename
        .chars()
        .map(|c| match c {
            '"' => "%22".to_string(),
            '\r' | '\n' => " ".to_string(),
            c => c.to_string(),
        })
        .collect();
    let mut b = Vec::with_capacity(data.len() + 256);
    b.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    b.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"file\"; filename=\"{safe_name}\"\r\n")
            .as_bytes(),
    );
    b.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    b.extend_from_slice(data);
    b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    b
}

pub(crate) async fn envd_http_error(op: &str, resp: reqwest::Response) -> E2bError {
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    // Connect unary/stream error: {"code":"...","message":"..."}; envd REST: {"code":N,"message":"..."}.
    let v: Option<Value> = serde_json::from_str(&text).ok();
    let message = v
        .as_ref()
        .and_then(|v| v.get("message"))
        .and_then(|m| m.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if status == 502 {
                "sandbox not reachable (E2B proxy answered 502: sandbox gone or envd port closed)"
                    .into()
            } else {
                text.trim().chars().take(500).collect()
            }
        });
    let code = v
        .as_ref()
        .and_then(|v| v.get("code"))
        .and_then(|c| c.as_str())
        .map(str::to_string);
    E2bError::Envd {
        op: op.to_string(),
        status: Some(status),
        code,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_roundtrip_across_split_chunks() {
        let a = envelope(0, br#"{"event":{"start":{"pid":7}}}"#);
        let b = envelope(END_STREAM_FLAG, b"{}");
        let all = [a.clone(), b.clone()].concat();
        let mut d = EnvelopeDecoder::default();
        for byte in &all[..3] {
            d.push(std::slice::from_ref(byte));
        }
        assert!(d.next_frame().is_none());
        d.push(&all[3..a.len() + 2]);
        let (f, p) = d.next_frame().unwrap();
        assert_eq!(f, 0);
        assert_eq!(p, br#"{"event":{"start":{"pid":7}}}"#);
        assert!(d.next_frame().is_none());
        d.push(&all[a.len() + 2..]);
        let (f, p) = d.next_frame().unwrap();
        assert_eq!(f, END_STREAM_FLAG);
        assert_eq!(p, b"{}");
        assert_eq!(d.pending(), 0);
    }

    #[test]
    fn end_event_defaults_zero_exit() {
        let m: StartResponseWire =
            serde_json::from_str(r#"{"event":{"end":{"exited":true,"status":"exit status 0"}}}"#)
                .unwrap();
        assert_eq!(m.event.unwrap().end.unwrap().exit_code, 0);
        let m: StartResponseWire =
            serde_json::from_str(r#"{"event":{"end":{"exitCode":3}}}"#).unwrap();
        assert_eq!(m.event.unwrap().end.unwrap().exit_code, 3);
    }

    #[test]
    fn multipart_shape() {
        let b = multipart_body("B", "/tmp/a\"b", b"xyz");
        let s = String::from_utf8(b).unwrap();
        assert_eq!(
            s,
            "--B\r\nContent-Disposition: form-data; name=\"file\"; filename=\"/tmp/a%22b\"\r\nContent-Type: application/octet-stream\r\n\r\nxyz\r\n--B--\r\n"
        );
    }

    #[test]
    fn output_check_and_tail() {
        let o = CommandOutput {
            stdout: "hello ".into(),
            stderr: "world".into(),
            exit_code: 2,
            ..Default::default()
        };
        assert_eq!(o.tail(5), "world");
        assert!(matches!(
            o.check("s", "c"),
            Err(E2bError::CommandFailed { exit_code: 2, .. })
        ));
    }
}
