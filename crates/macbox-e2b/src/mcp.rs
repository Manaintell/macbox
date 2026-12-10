//! `McpSession`: one long-lived `macbox mcp` inside the sandbox, driven over a single
//! envd process stream, so each tool call costs one `SendInput` request plus one
//! stdout event instead of a new `commands.run` (new process, login shell, new stream).
//!
//! Protocol: MCP over stdio, newline-delimited JSON-RPC 2.0 (`initialize`,
//! `notifications/initialized`, `tools/call`), as `macbox mcp` speaks it
//! (`crates/macbox-mcp`, driven the same way by `research/perf/harness/mcp_drive.py`).
//!
//! Snapshots: the `macbox mcp` process is part of the sandbox memory, so it is
//! checkpointed with the app. Connections drop across a snapshot; [`McpSession::reattach`]
//! opens a new output stream to the same pid (`process.Process/Connect`) in the source
//! or the restored sandbox, and falls back to starting a fresh server.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::oneshot;

use crate::envd::{CommandOptions, EnvdClient};
use crate::error::{E2bError, Result};
use crate::process::{ProcessEvent, ProcessStream, StdinStream};

/// Default server command (bash `exec`, so stdin goes straight to macbox).
pub const DEFAULT_MCP_CMD: &str = "exec macbox --backend darling mcp 2>>/tmp/macbox-mcp.log";

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

/// Result of `tools/call`.
#[derive(Debug, Clone)]
pub struct ToolResult {
    /// `result.content` blocks (`{"type":"text","text":..}`, `{"type":"image",..}`).
    pub content: Vec<Value>,
    pub is_error: bool,
    /// Bytes of the response line.
    pub response_bytes: usize,
    /// From writing the request until the response arrived.
    pub elapsed: Duration,
}

impl ToolResult {
    /// All text blocks joined with newlines.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|c| c.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// True if any block is an image.
    pub fn has_image(&self) -> bool {
        self.content
            .iter()
            .any(|c| c.get("type").and_then(|t| t.as_str()) == Some("image"))
    }
}

/// A persistent MCP channel into a sandbox.
#[derive(Debug)]
pub struct McpSession {
    envd: EnvdClient,
    cmd: String,
    pid: u32,
    pending: Pending,
    next_id: AtomicU64,
    alive: Arc<AtomicBool>,
    stderr_tail: Arc<Mutex<String>>,
    stdout_bytes: Arc<(AtomicU64,)>,
    reader: tokio::task::JoinHandle<()>,
    /// `Some` when requests go over one `StreamInput` request instead of one
    /// `SendInput` request each ([`McpSession::use_stream_input`]).
    stdin: Option<StdinStream>,
    /// Deadline per request.
    pub call_timeout: Duration,
}

impl Drop for McpSession {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

fn spawn_reader(
    mut stream: ProcessStream,
    pending: Pending,
    alive: Arc<AtomicBool>,
    stderr_tail: Arc<Mutex<String>>,
    stats: Arc<(AtomicU64,)>,
) -> tokio::task::JoinHandle<()> {
    alive.store(true, Ordering::SeqCst);
    tokio::spawn(async move {
        let mut buf: Vec<u8> = Vec::new();
        while let Some(ev) = stream.events.recv().await {
            match ev {
                ProcessEvent::Stdout(b) => {
                    buf.extend_from_slice(&b);
                    stats.0.fetch_add(b.len() as u64, Ordering::Relaxed);
                    while let Some(nl) = buf.iter().position(|&c| c == b'\n') {
                        let line: Vec<u8> = buf.drain(..=nl).collect();
                        let v = match serde_json::from_slice::<Value>(&line) {
                            Ok(v) => v,
                            Err(e) => {
                                tracing::warn!(bytes = line.len(), error = %e, "MCP: unparsable stdout line");
                                continue;
                            }
                        };
                        let Some(id) = v.get("id").and_then(|i| i.as_u64()) else {
                            continue;
                        };
                        if v.get("result").is_none() && v.get("error").is_none() {
                            continue; // a server-to-client request; we answer none
                        }
                        let tx = pending.lock().unwrap().remove(&id);
                        if let Some(tx) = tx {
                            let mut v = v;
                            v["_bytes"] = line.len().into();
                            let _ = tx.send(v);
                        }
                    }
                }
                ProcessEvent::Stderr(b) => {
                    let mut t = stderr_tail.lock().unwrap();
                    t.push_str(&String::from_utf8_lossy(&b));
                    if t.len() > 4000 {
                        let cut = t.len() - 4000;
                        let cut = (cut..t.len())
                            .find(|&i| t.is_char_boundary(i))
                            .unwrap_or(t.len());
                        t.drain(..cut);
                    }
                }
                ProcessEvent::Exit { code, error } => {
                    tracing::warn!(code, ?error, "MCP server exited");
                    break;
                }
                ProcessEvent::Detached(reason) => {
                    tracing::info!(?reason, "MCP stream detached");
                    break;
                }
            }
        }
        alive.store(false, Ordering::SeqCst);
        // Fail every waiter: their senders drop here.
        pending.lock().unwrap().clear();
    })
}

impl McpSession {
    /// Start `cmd` (e.g. [`DEFAULT_MCP_CMD`]) with stdin open and run the MCP handshake.
    pub async fn start(envd: EnvdClient, cmd: &str) -> Result<Self> {
        let opts = CommandOptions::with_timeout(Duration::from_secs(30));
        let stream = envd.spawn(cmd, &opts, true).await?;
        let pid = stream.pid;
        let pending: Pending = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        let stdout_bytes: Arc<(AtomicU64,)> = Arc::new((AtomicU64::new(0),));
        let reader = spawn_reader(
            stream,
            pending.clone(),
            alive.clone(),
            stderr_tail.clone(),
            stdout_bytes.clone(),
        );
        let s = McpSession {
            envd,
            cmd: cmd.to_string(),
            pid,
            pending,
            next_id: AtomicU64::new(1),
            alive,
            stderr_tail,
            stdout_bytes,
            reader,
            stdin: None,
            call_timeout: Duration::from_secs(60),
        };
        s.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "macbox-e2b", "version": env!("CARGO_PKG_VERSION")}}),
        )
        .await?;
        s.notify("notifications/initialized", None).await?;
        Ok(s)
    }

    /// A handle for a server already running as `pid` (e.g. inside a sandbox restored
    /// from a checkpoint) with no stream yet: call [`McpSession::reattach`] next.
    pub fn detached(envd: EnvdClient, pid: u32, cmd: &str) -> Self {
        McpSession {
            envd,
            cmd: cmd.to_string(),
            pid,
            pending: Arc::default(),
            next_id: AtomicU64::new(1_000_000),
            alive: Arc::new(AtomicBool::new(false)),
            stderr_tail: Arc::default(),
            stdout_bytes: Arc::new((AtomicU64::new(0),)),
            reader: tokio::spawn(async {}),
            stdin: None,
            call_timeout: Duration::from_secs(60),
        }
    }

    /// The server's pid inside the sandbox.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Sandbox the channel points at.
    pub fn sandbox_id(&self) -> &str {
        self.envd.sandbox_id()
    }

    /// False once the output stream ended (process exit, or a dropped connection).
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Last stderr output of the server (for error reports).
    pub fn stderr_tail(&self) -> String {
        self.stderr_tail.lock().unwrap().clone()
    }

    /// Point the channel at `envd` (the same sandbox after a snapshot, or a sandbox
    /// restored from one): attach to the same pid; if that fails, start a fresh server.
    /// Returns true if the existing process was re-attached.
    pub async fn reattach(&mut self, envd: EnvdClient) -> Result<bool> {
        self.reader.abort();
        let streamed = self.stdin.take().is_some();
        self.pending.lock().unwrap().clear();
        match envd.attach(self.pid, Duration::from_secs(15)).await {
            Ok(stream) => {
                self.envd = envd.clone();
                self.reader = spawn_reader(
                    stream,
                    self.pending.clone(),
                    self.alive.clone(),
                    self.stderr_tail.clone(),
                    self.stdout_bytes.clone(),
                );
                // Prove the round trip before reporting success.
                if streamed {
                    self.use_stream_input(true).await?;
                }
                match self.request("ping", json!({})).await {
                    Ok(_) => return Ok(true),
                    Err(e) => {
                        tracing::warn!(error = %e, "mcp ping after attach failed; restarting")
                    }
                }
            }
            Err(e) => tracing::warn!(pid = self.pid, error = %e, "mcp attach failed; restarting"),
        }
        let fresh = McpSession::start(envd, &self.cmd).await?;
        let old = std::mem::replace(self, fresh);
        drop(old);
        if streamed {
            self.use_stream_input(true).await?;
        }
        Ok(false)
    }

    /// Send requests over one long-lived `process.Process/StreamInput` request
    /// (ordered, no per-call HTTP request) instead of one `SendInput` per call.
    pub async fn use_stream_input(&mut self, on: bool) -> Result<()> {
        if let Some(old) = self.stdin.take() {
            let _ = old.close().await;
        }
        if on {
            self.stdin = Some(self.envd.stream_stdin(self.pid).await?);
        }
        Ok(())
    }

    async fn write_line(&self, msg: &Value) -> Result<()> {
        let mut line = serde_json::to_vec(msg).map_err(|e| E2bError::Invalid(e.to_string()))?;
        line.push(b'\n');
        match &self.stdin {
            Some(s) => s.send(&line),
            None => self.envd.send_stdin(self.pid, &line).await,
        }
    }

    /// Send a notification (no response).
    pub async fn notify(&self, method: &str, params: Option<Value>) -> Result<()> {
        let mut msg = json!({"jsonrpc": "2.0", "method": method});
        if let Some(p) = params {
            msg["params"] = p;
        }
        self.write_line(&msg).await
    }

    /// Send a request and wait for its response; returns `result`.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value> {
        Ok(self.request_raw(method, params).await?.0)
    }

    async fn request_raw(&self, method: &str, params: Value) -> Result<(Value, usize)> {
        if !self.is_alive() {
            return Err(self.closed_err(method));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if let Err(e) = self.write_line(&msg).await {
            self.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        let v = match tokio::time::timeout(self.call_timeout, rx).await {
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                return Err(E2bError::Timeout {
                    after: self.call_timeout,
                    what: format!(
                        "MCP {method} (id {id}) in sandbox {}: stream alive={}, {} stdout bytes received in total",
                        self.sandbox_id(),
                        self.is_alive(),
                        self.stdout_bytes.0.load(Ordering::Relaxed)
                    ),
                });
            }
            Ok(Err(_)) => return Err(self.closed_err(method)),
            Ok(Ok(v)) => v,
        };
        let bytes = v.get("_bytes").and_then(|b| b.as_u64()).unwrap_or(0) as usize;
        if let Some(err) = v.get("error") {
            return Err(E2bError::Envd {
                op: format!("MCP {method}"),
                status: None,
                code: err.get("code").map(|c| c.to_string()),
                message: err
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("")
                    .to_string(),
            });
        }
        Ok((v.get("result").cloned().unwrap_or(Value::Null), bytes))
    }

    fn closed_err(&self, method: &str) -> E2bError {
        E2bError::Envd {
            op: format!("MCP {method}"),
            status: None,
            code: Some("closed".into()),
            message: format!(
                "MCP channel to sandbox {} closed; reattach. stderr: {}",
                self.sandbox_id(),
                self.stderr_tail()
                    .chars()
                    .rev()
                    .take(300)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect::<String>()
            ),
        }
    }

    /// `tools/call`. A tool error (`isError: true`) is returned as `Ok` with
    /// `is_error` set; transport and JSON-RPC errors are `Err`.
    pub async fn call_tool(&self, name: &str, arguments: Value) -> Result<ToolResult> {
        let t = Instant::now();
        let (r, bytes) = self
            .request_raw("tools/call", json!({"name": name, "arguments": arguments}))
            .await?;
        Ok(ToolResult {
            content: r
                .get("content")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default(),
            is_error: r.get("isError").and_then(|e| e.as_bool()).unwrap_or(false),
            response_bytes: bytes,
            elapsed: t.elapsed(),
        })
    }

    /// Kill the server process.
    pub async fn close(self) -> Result<()> {
        self.envd.kill_process(self.pid).await
    }
}
