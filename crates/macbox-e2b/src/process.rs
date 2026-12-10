//! Long-lived processes inside a sandbox: start with stdin open, stream their output,
//! write to stdin, re-attach after a snapshot restore, kill.
//!
//! Wire shapes, from the e2b JS SDK 2.67.1 (`node_modules/e2b/dist/index.js`) and the
//! embedded `process/process.proto` descriptor:
//!
//! - `process.Process/Start` (server streaming) with `stdin: true` (`Commands.start`
//!   with `opts.stdin`). Without `Connect-Timeout-Ms` the stream has no deadline; the
//!   `Keepalive-Ping-Interval: 50` header makes envd send `keepalive` events.
//! - `process.Process/Connect` (server streaming) `{"process":{"pid":N}}`
//!   (`Commands.connect`): a new output stream for a running process. Used after a
//!   restore, because connections drop across a snapshot but the process (and envd's
//!   process table) come back from memory.
//! - `process.Process/SendInput` (unary) `{"process":{"pid":N},"input":{"stdin":<base64>}}`
//!   (`Commands.sendStdin`). Connect unary JSON: `Content-Type: application/json`, body
//!   not enveloped.
//! - `process.Process/StreamInput` (client streaming; `CommandInputHandle`): one request
//!   whose body is a stream of frames `{"start":{"process":{"pid":N}}}`, then
//!   `{"data":{"input":{"stdin":<base64>}}}` per write, and `{"keepalive":{}}` every 50 s
//!   while idle (the `event` oneof's fields sit at the top level in proto3 JSON); envd
//!   answers once, at the end.
//! - `process.Process/SendSignal` (unary) `{"process":{"pid":N},"signal":"SIGNAL_SIGKILL"}`
//!   (`Commands.kill`).

use std::time::Duration;

use base64::Engine as _;
use reqwest::header::HeaderValue;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::envd::{
    b64, envd_http_error, envelope, CommandOptions, EndStreamWire, EnvdClient, EnvelopeDecoder,
    StartResponseWire, COMPRESSED_FLAG, END_STREAM_FLAG,
};
use crate::error::{E2bError, Result};

/// An event from a streamed process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    /// The process exited.
    Exit {
        code: i32,
        error: Option<String>,
    },
    /// The output stream ended without an exit (connection dropped, e.g. across a
    /// snapshot). The process may still be running; [`EnvdClient::attach`] again.
    Detached(Option<String>),
}

/// A running process's output stream. Dropping it stops reading (the process keeps
/// running).
#[derive(Debug)]
pub struct ProcessStream {
    pub pid: u32,
    pub events: mpsc::UnboundedReceiver<ProcessEvent>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ProcessStream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl EnvdClient {
    async fn open_stream(
        &self,
        method: &str,
        msg: &Value,
        user: Option<&str>,
        wait: Duration,
    ) -> Result<ProcessStream> {
        let op = format!("process.Process/{method}");
        let mut headers = self.common_headers()?;
        headers.insert(
            "content-type",
            HeaderValue::from_static("application/connect+json"),
        );
        headers.insert("connect-protocol-version", HeaderValue::from_static("1"));
        headers.insert("keepalive-ping-interval", HeaderValue::from_static("50"));
        if let Some(u) = user {
            headers.insert("authorization", Self::basic_auth(u)?);
        }
        let body = envelope(
            0,
            &serde_json::to_vec(msg).map_err(|e| E2bError::Invalid(e.to_string()))?,
        );
        let send = self
            .http
            .post(format!("{}/{op}", self.base))
            .headers(headers)
            .body(body)
            .send();
        let mut resp = tokio::time::timeout(wait, send)
            .await
            .map_err(|_| E2bError::Timeout {
                after: wait,
                what: format!("{op} in sandbox {}", self.sandbox_id()),
            })?
            .map_err(|e| E2bError::http(op.clone(), e))?;
        if !resp.status().is_success() {
            return Err(envd_http_error(&op, resp).await);
        }

        // Read until the start event to learn the pid, then hand the rest to a task.
        let mut dec = EnvelopeDecoder::default();
        let mut early: Vec<ProcessEvent> = Vec::new();
        let deadline = tokio::time::Instant::now() + wait;
        let pid = 'outer: loop {
            let chunk = tokio::time::timeout_at(deadline, resp.chunk())
                .await
                .map_err(|_| E2bError::Timeout {
                    after: wait,
                    what: format!("{op}: start event"),
                })?
                .map_err(|e| E2bError::http(op.clone(), e))?;
            let Some(chunk) = chunk else {
                return Err(E2bError::Envd {
                    op,
                    status: None,
                    code: None,
                    message: "stream closed before the start event".into(),
                });
            };
            dec.push(&chunk);
            while let Some((flags, payload)) = dec.next_frame() {
                match decode(flags, &payload)? {
                    Frame::Start(pid) => break 'outer pid,
                    Frame::Event(e) => early.push(e),
                    Frame::Keepalive => {}
                    Frame::End(Some(err)) => {
                        return Err(E2bError::Envd {
                            op,
                            status: None,
                            code: Some(err.0),
                            message: err.1,
                        })
                    }
                    Frame::End(None) => {
                        return Err(E2bError::Envd {
                            op,
                            status: None,
                            code: None,
                            message: "stream ended before the start event".into(),
                        })
                    }
                }
            }
        };

        let (tx, rx) = mpsc::unbounded_channel();
        for e in early {
            let _ = tx.send(e);
        }
        let task = tokio::spawn(async move {
            let reason = loop {
                // Drain whatever is buffered first.
                while let Some((flags, payload)) = dec.next_frame() {
                    match decode(flags, &payload) {
                        Ok(Frame::Event(e)) => {
                            let exit = matches!(e, ProcessEvent::Exit { .. });
                            if tx.send(e).is_err() || exit {
                                return;
                            }
                        }
                        Ok(Frame::Start(_)) | Ok(Frame::Keepalive) => {}
                        Ok(Frame::End(err)) => {
                            let _ = tx.send(ProcessEvent::Detached(
                                err.map(|e| format!("{}: {}", e.0, e.1)),
                            ));
                            return;
                        }
                        Err(e) => {
                            let _ = tx.send(ProcessEvent::Detached(Some(e.to_string())));
                            return;
                        }
                    }
                }
                match resp.chunk().await {
                    Ok(Some(c)) => dec.push(&c),
                    Ok(None) => break None,
                    Err(e) => break Some(e.to_string()),
                }
            };
            let _ = tx.send(ProcessEvent::Detached(reason));
        });
        Ok(ProcessStream {
            pid,
            events: rx,
            task,
        })
    }

    /// Start a long-lived process (`bash -l -c CMD`) and stream its output. With
    /// `stdin`, write to it with [`EnvdClient::send_stdin`]. `opts.timeout` bounds only
    /// the wait for the start event; the stream itself has no deadline.
    pub async fn spawn(
        &self,
        cmd: &str,
        opts: &CommandOptions,
        stdin: bool,
    ) -> Result<ProcessStream> {
        let (shell, shell_args) = opts
            .shell
            .split_first()
            .ok_or_else(|| E2bError::Invalid("shell must name an executable".into()))?;
        let mut args: Vec<&str> = shell_args.iter().map(String::as_str).collect();
        args.push(cmd);
        let mut process = json!({ "cmd": shell, "args": args, "envs": opts.envs });
        if let Some(cwd) = &opts.cwd {
            process["cwd"] = cwd.clone().into();
        }
        let msg = json!({ "process": process, "stdin": stdin });
        self.open_stream("Start", &msg, Some(&opts.user), opts.timeout)
            .await
    }

    /// A new output stream for a running process (`process.Process/Connect`).
    pub async fn attach(&self, pid: u32, wait: Duration) -> Result<ProcessStream> {
        self.open_stream("Connect", &json!({ "process": { "pid": pid } }), None, wait)
            .await
    }

    async fn unary(&self, method: &str, msg: &Value) -> Result<Value> {
        let op = format!("process.Process/{method}");
        let resp = self
            .http
            .post(format!("{}/{op}", self.base))
            .headers(self.common_headers()?)
            .header("content-type", "application/json")
            .header("connect-protocol-version", "1")
            .header(
                "connect-timeout-ms",
                self.request_timeout.as_millis().to_string(),
            )
            .body(serde_json::to_vec(msg).map_err(|e| E2bError::Invalid(e.to_string()))?)
            .timeout(self.request_timeout)
            .send()
            .await
            .map_err(|e| E2bError::http(op.clone(), e))?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            let e = envd_http_error(&op, resp).await;
            return Err(E2bError::NotFound(e.to_string()));
        }
        if !resp.status().is_success() {
            return Err(envd_http_error(&op, resp).await);
        }
        let b = resp.bytes().await.map_err(|e| E2bError::http(op, e))?;
        Ok(serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    /// Write bytes to a process's stdin (`process.Process/SendInput`).
    pub async fn send_stdin(&self, pid: u32, data: &[u8]) -> Result<()> {
        let enc = base64::engine::general_purpose::STANDARD.encode(data);
        self.unary(
            "SendInput",
            &json!({ "process": { "pid": pid }, "input": { "stdin": enc } }),
        )
        .await
        .map(|_| ())
    }

    /// SIGKILL a process (`process.Process/SendSignal`).
    pub async fn kill_process(&self, pid: u32) -> Result<()> {
        self.unary(
            "SendSignal",
            &json!({ "process": { "pid": pid }, "signal": "SIGNAL_SIGKILL" }),
        )
        .await
        .map(|_| ())
    }
}

enum Frame {
    Start(u32),
    Event(ProcessEvent),
    Keepalive,
    /// End of stream, with `(code, message)` if it carried an error.
    End(Option<(String, String)>),
}

fn decode(flags: u8, payload: &[u8]) -> Result<Frame> {
    if flags & COMPRESSED_FLAG != 0 {
        return Err(E2bError::Protocol(
            "compressed Connect frame (not requested)".into(),
        ));
    }
    if flags & END_STREAM_FLAG != 0 {
        let end: EndStreamWire = serde_json::from_slice(payload).unwrap_or_default();
        return Ok(Frame::End(end.error.map(|e| {
            let msg = e.message.unwrap_or_else(|| e.code.clone());
            (e.code, msg)
        })));
    }
    let m: StartResponseWire = serde_json::from_slice(payload)
        .map_err(|e| E2bError::Protocol(format!("bad process event JSON: {e}")))?;
    let Some(ev) = m.event else {
        return Ok(Frame::Keepalive);
    };
    if let Some(s) = ev.start {
        return Ok(Frame::Start(s.pid));
    }
    if let Some(d) = ev.data {
        if let Some(b) = d.stdout.as_deref() {
            return Ok(Frame::Event(ProcessEvent::Stdout(b64(b)?)));
        }
        if let Some(b) = d.stderr.as_deref() {
            return Ok(Frame::Event(ProcessEvent::Stderr(b64(b)?)));
        }
        if let Some(b) = d.pty.as_deref() {
            return Ok(Frame::Event(ProcessEvent::Stdout(b64(b)?)));
        }
        return Ok(Frame::Keepalive);
    }
    if let Some(e) = ev.end {
        return Ok(Frame::Event(ProcessEvent::Exit {
            code: e.exit_code,
            error: e.error.filter(|s| !s.is_empty()),
        }));
    }
    Ok(Frame::Keepalive)
}

/// An open `process.Process/StreamInput` request: ordered stdin writes without one
/// HTTP request per write.
#[derive(Debug)]
pub struct StdinStream {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    task: tokio::task::JoinHandle<Result<()>>,
    keepalive: tokio::task::JoinHandle<()>,
}

impl StdinStream {
    /// Queue bytes for the process's stdin (in order).
    pub fn send(&self, data: &[u8]) -> Result<()> {
        if self.task.is_finished() {
            return Err(E2bError::Envd {
                op: "process.Process/StreamInput".into(),
                status: None,
                code: Some("closed".into()),
                message: "stdin stream ended".into(),
            });
        }
        let enc = base64::engine::general_purpose::STANDARD.encode(data);
        let frame = envelope(
            0,
            json!({"data": {"input": {"stdin": enc}}})
                .to_string()
                .as_bytes(),
        );
        self.tx.send(frame).map_err(|_| E2bError::Envd {
            op: "process.Process/StreamInput".into(),
            status: None,
            code: Some("closed".into()),
            message: "stdin stream closed".into(),
        })
    }

    /// True while the request is still open.
    pub fn is_open(&self) -> bool {
        !self.task.is_finished()
    }

    /// End the stream and wait for envd's answer.
    pub async fn close(self) -> Result<()> {
        self.keepalive.abort();
        let StdinStream { tx, task, .. } = self;
        drop(tx);
        task.await
            .unwrap_or_else(|e| Err(E2bError::Protocol(format!("stdin task: {e}"))))
    }
}

impl EnvdClient {
    /// Open a `process.Process/StreamInput` request for `pid`.
    pub async fn stream_stdin(&self, pid: u32) -> Result<StdinStream> {
        let (tx, rx) = mpsc::unbounded_channel::<Vec<u8>>();
        tx.send(envelope(
            0,
            json!({"start": {"process": {"pid": pid}}})
                .to_string()
                .as_bytes(),
        ))
        .ok();
        let body_stream = futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv()
                .await
                .map(|b| (Ok::<Vec<u8>, std::io::Error>(b), rx))
        });
        let mut headers = self.common_headers()?;
        headers.insert(
            "content-type",
            HeaderValue::from_static("application/connect+json"),
        );
        headers.insert("connect-protocol-version", HeaderValue::from_static("1"));
        let req = self
            .http
            .post(format!("{}/process.Process/StreamInput", self.base))
            .headers(headers)
            .body(reqwest::Body::wrap_stream(body_stream));
        let task = tokio::spawn(async move {
            let op = "process.Process/StreamInput";
            let resp = req.send().await.map_err(|e| E2bError::http(op, e))?;
            tracing::debug!(version = ?resp.version(), status = %resp.status(), "StreamInput answered");
            if !resp.status().is_success() {
                return Err(envd_http_error(op, resp).await);
            }
            let bytes = resp.bytes().await.map_err(|e| E2bError::http(op, e))?;
            let mut dec = EnvelopeDecoder::default();
            dec.push(&bytes);
            while let Some((flags, payload)) = dec.next_frame() {
                if let Frame::End(Some((code, message))) = decode(flags, &payload)? {
                    return Err(E2bError::Envd {
                        op: op.into(),
                        status: None,
                        code: Some(code),
                        message,
                    });
                }
            }
            Ok(())
        });
        // Weak: dropping the StdinStream (its sender) ends the request body.
        let ktx = tx.downgrade();
        let keepalive = tokio::spawn(async move {
            let ka = envelope(0, br#"{"keepalive":{}}"#);
            loop {
                tokio::time::sleep(Duration::from_secs(50)).await;
                match ktx.upgrade() {
                    Some(t) if t.send(ka.clone()).is_ok() => {}
                    _ => return,
                }
            }
        });
        Ok(StdinStream {
            tx,
            task,
            keepalive,
        })
    }
}
