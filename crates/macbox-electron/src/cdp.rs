//! A small Chrome DevTools Protocol client over one WebSocket.
//!
//! Wire format (devtools-protocol `browser_protocol.json` 1.3): requests are
//! `{"id": n, "method": "...", "params": {...}}`; a reply carries the same `id` and either
//! `result` or `error: {code, message}`; events carry `method` + `params` and no `id`.
//!
//! - Requests are correlated by id and each has a timeout; a timed-out request is forgotten.
//! - Events are fanned out on a [`tokio::sync::broadcast`] channel that survives reconnects.
//! - When the socket closes, every pending request fails at once. The next [`CdpClient::call`]
//!   reconnects and re-sends the `init_commands` (e.g. `Runtime.enable`). Requests are never
//!   replayed automatically, so an input event is never delivered twice.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use macbox_core::{Error, Result};
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

/// Largest single CDP message accepted (full-window PNG screenshots are base64 in one message).
pub const MAX_MESSAGE_BYTES: usize = 256 << 20;

/// A CDP event (`method` + `params`).
#[derive(Debug, Clone, PartialEq)]
pub struct CdpEvent {
    pub method: String,
    pub params: Value,
}

/// Options for [`CdpClient::connect`].
#[derive(Debug, Clone)]
pub struct CdpOptions {
    /// Per-request timeout.
    pub request_timeout: Duration,
    /// Timeout for one WebSocket connect attempt.
    pub connect_timeout: Duration,
    /// Connect attempts on a (re)connect before giving up.
    pub connect_attempts: u32,
    /// Commands sent, in order, after every (re)connect, e.g. `("Runtime.enable", {})`.
    pub init_commands: Vec<(String, Value)>,
    /// Capacity of the event broadcast channel. Slow subscribers see `Lagged`.
    pub event_capacity: usize,
}

impl Default for CdpOptions {
    fn default() -> Self {
        CdpOptions {
            request_timeout: Duration::from_secs(15),
            connect_timeout: Duration::from_secs(10),
            connect_attempts: 3,
            init_commands: Vec::new(),
            event_capacity: 4096,
        }
    }
}

type Pending = StdMutex<HashMap<u64, oneshot::Sender<Result<Value>>>>;

struct Shared {
    pending: Pending,
    events: broadcast::Sender<CdpEvent>,
}

impl Shared {
    fn fail_all(&self, why: &str) {
        let drained: Vec<_> = match self.pending.lock() {
            Ok(mut p) => p.drain().collect(),
            Err(poisoned) => poisoned.into_inner().drain().collect(),
        };
        for (_, tx) in drained {
            let _ = tx.send(Err(Error::protocol(format!(
                "CDP connection closed: {why}"
            ))));
        }
    }

    fn take(&self, id: u64) -> Option<oneshot::Sender<Result<Value>>> {
        match self.pending.lock() {
            Ok(mut p) => p.remove(&id),
            Err(poisoned) => poisoned.into_inner().remove(&id),
        }
    }

    fn insert(&self, id: u64, tx: oneshot::Sender<Result<Value>>) {
        match self.pending.lock() {
            Ok(mut p) => p.insert(id, tx),
            Err(poisoned) => poisoned.into_inner().insert(id, tx),
        };
    }

    /// Route one incoming text message.
    fn dispatch(&self, text: &str) {
        let v: Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, "malformed CDP message");
                return;
            }
        };
        if let Some(id) = v.get("id").and_then(Value::as_u64) {
            let Some(tx) = self.take(id) else {
                tracing::debug!(id, "CDP reply for unknown or timed-out request");
                return;
            };
            let res = if let Some(err) = v.get("error") {
                let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error");
                Err(Error::protocol(format!("CDP error {code}: {msg}")))
            } else {
                Ok(v.get("result").cloned().unwrap_or_else(|| json!({})))
            };
            let _ = tx.send(res);
        } else if let Some(method) = v.get("method").and_then(Value::as_str) {
            let params = v.get("params").cloned().unwrap_or(Value::Null);
            // No subscribers is fine.
            let _ = self.events.send(CdpEvent {
                method: method.to_string(),
                params,
            });
        }
    }
}

struct Conn {
    tx: mpsc::UnboundedSender<Message>,
    alive: Arc<AtomicBool>,
    reader: JoinHandle<()>,
    writer: JoinHandle<()>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.reader.abort();
        self.writer.abort();
    }
}

/// A CDP connection to one target (page or browser) WebSocket URL.
pub struct CdpClient {
    url: String,
    opts: CdpOptions,
    shared: Arc<Shared>,
    conn: Mutex<Option<Conn>>,
    next_id: AtomicU64,
    closed: AtomicBool,
}

impl std::fmt::Debug for CdpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CdpClient")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl CdpClient {
    /// Connect to `ws_url` and run `opts.init_commands`.
    ///
    /// # Errors
    ///
    /// [`Error::Protocol`] / [`Error::Timeout`] if the socket cannot be opened or an init
    /// command fails.
    pub async fn connect(ws_url: &str, opts: CdpOptions) -> Result<Self> {
        let client = Self::new(ws_url, opts);
        client.connect_now().await?;
        Ok(client)
    }

    /// A client that connects lazily (on [`CdpClient::connect_now`] or the first call). Use it
    /// to [`subscribe`](CdpClient::subscribe) before connecting, so events triggered by the
    /// `init_commands` are not missed.
    pub fn new(ws_url: &str, opts: CdpOptions) -> Self {
        let (events, _) = broadcast::channel(opts.event_capacity.max(1));
        CdpClient {
            url: ws_url.to_string(),
            opts,
            shared: Arc::new(Shared {
                pending: StdMutex::new(HashMap::new()),
                events,
            }),
            conn: Mutex::new(None),
            next_id: AtomicU64::new(1),
            closed: AtomicBool::new(false),
        }
    }

    /// Open the socket now (if not open) and run the `init_commands`.
    ///
    /// # Errors
    ///
    /// As for [`CdpClient::connect`].
    pub async fn connect_now(&self) -> Result<()> {
        self.ensure_connected().await.map(|_| ())
    }

    /// The WebSocket URL this client talks to.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Subscribe to events. Events from before the call are not replayed.
    pub fn subscribe(&self) -> broadcast::Receiver<CdpEvent> {
        self.shared.events.subscribe()
    }

    /// Whether the current socket is open (a later call may still reconnect).
    pub async fn is_connected(&self) -> bool {
        self.conn
            .lock()
            .await
            .as_ref()
            .is_some_and(|c| c.alive.load(Ordering::SeqCst))
    }

    /// Close the socket and refuse further calls.
    pub async fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Some(c) = self.conn.lock().await.take() {
            let _ = c.tx.send(Message::Close(None));
            // Give the writer a moment to flush the close frame.
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.shared.fail_all("client closed");
    }

    /// Send `method` with `params` and wait for its result, reconnecting first if the socket
    /// was closed.
    ///
    /// # Errors
    ///
    /// [`Error::Protocol`] for CDP errors or a closed socket, [`Error::Timeout`] if no reply
    /// arrives within `request_timeout`.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value> {
        let tx = self.ensure_connected().await?;
        self.send_on(&tx, method, params).await
    }

    async fn ensure_connected(&self) -> Result<mpsc::UnboundedSender<Message>> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(Error::protocol("CDP client is closed"));
        }
        let mut guard = self.conn.lock().await;
        if let Some(c) = guard.as_ref() {
            if c.alive.load(Ordering::SeqCst) {
                return Ok(c.tx.clone());
            }
            tracing::info!(url = %self.url, "CDP socket closed; reconnecting");
        }
        *guard = None;
        let mut last_err = None;
        let attempts = self.opts.connect_attempts.max(1);
        for attempt in 0..attempts {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(200 * u64::from(attempt))).await;
            }
            match self.open().await {
                Ok(conn) => {
                    let tx = conn.tx.clone();
                    *guard = Some(conn);
                    for (m, p) in &self.opts.init_commands {
                        if let Err(e) = self.send_on(&tx, m, p.clone()).await {
                            // Drop the half-initialised socket so the next call retries the
                            // init commands instead of silently running without them.
                            *guard = None;
                            return Err(e);
                        }
                    }
                    return Ok(tx);
                }
                Err(e) => {
                    tracing::debug!(url = %self.url, attempt, error = %e, "CDP connect failed");
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| Error::protocol("CDP connect failed")))
    }

    async fn open(&self) -> Result<Conn> {
        let cfg = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let fut = tokio_tungstenite::connect_async_with_config(self.url.as_str(), Some(cfg), true);
        let (ws, _resp) = tokio::time::timeout(self.opts.connect_timeout, fut)
            .await
            .map_err(|_| {
                Error::Timeout(
                    self.opts.connect_timeout,
                    format!("CDP connect {}", self.url),
                )
            })?
            .map_err(|e| Error::protocol(format!("CDP connect {}: {e}", self.url)))?;
        let (mut sink, mut stream) = ws.split();
        let alive = Arc::new(AtomicBool::new(true));
        let (tx, mut rx) = mpsc::unbounded_channel::<Message>();

        let w_alive = alive.clone();
        let w_shared = self.shared.clone();
        let writer = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                let is_close = matches!(msg, Message::Close(_));
                if let Err(e) = sink.send(msg).await {
                    tracing::debug!(error = %e, "CDP write failed");
                    w_alive.store(false, Ordering::SeqCst);
                    w_shared.fail_all("write failed");
                    break;
                }
                if is_close {
                    break;
                }
            }
        });

        let r_alive = alive.clone();
        let shared = self.shared.clone();
        let tx_pong = tx.clone();
        let reader = tokio::spawn(async move {
            let why = loop {
                match stream.next().await {
                    Some(Ok(Message::Text(t))) => shared.dispatch(t.as_str()),
                    Some(Ok(Message::Binary(b))) => match std::str::from_utf8(&b) {
                        Ok(t) => shared.dispatch(t),
                        Err(_) => tracing::warn!("non-UTF-8 binary CDP message ignored"),
                    },
                    Some(Ok(Message::Ping(p))) => {
                        let _ = tx_pong.send(Message::Pong(p));
                    }
                    Some(Ok(Message::Close(_))) => break "peer closed".to_string(),
                    Some(Ok(_)) => {}
                    Some(Err(e)) => break e.to_string(),
                    None => break "stream ended".to_string(),
                }
            };
            r_alive.store(false, Ordering::SeqCst);
            tracing::debug!(reason = %why, "CDP socket closed");
            shared.fail_all(&why);
        });
        Ok(Conn {
            tx,
            alive,
            reader,
            writer,
        })
    }

    async fn send_on(
        &self,
        tx: &mpsc::UnboundedSender<Message>,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (otx, orx) = oneshot::channel();
        self.shared.insert(id, otx);
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        tracing::trace!(id, method, "CDP send");
        if tx.send(Message::text(msg)).is_err() {
            self.shared.take(id);
            return Err(Error::protocol(format!(
                "CDP connection closed before sending {method}"
            )));
        }
        match tokio::time::timeout(self.opts.request_timeout, orx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(Error::protocol(format!(
                "CDP connection closed while waiting for {method}"
            ))),
            Err(_) => {
                self.shared.take(id);
                Err(Error::Timeout(
                    self.opts.request_timeout,
                    format!("CDP {method}"),
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_routes_replies_errors_and_events() {
        let (events, mut rx) = broadcast::channel(8);
        let s = Shared {
            pending: StdMutex::new(HashMap::new()),
            events,
        };
        let (t1, mut r1) = oneshot::channel();
        let (t2, mut r2) = oneshot::channel();
        s.insert(1, t1);
        s.insert(2, t2);
        s.dispatch(r#"{"id":1,"result":{"data":"x"}}"#);
        s.dispatch(r#"{"id":2,"error":{"code":-32601,"message":"'Foo.bar' wasn't found"}}"#);
        s.dispatch(r#"{"method":"Log.entryAdded","params":{"entry":{}}}"#);
        s.dispatch("garbage");
        s.dispatch(r#"{"id":99,"result":{}}"#);
        assert_eq!(r1.try_recv().unwrap().unwrap(), json!({"data":"x"}));
        let e = r2.try_recv().unwrap().unwrap_err().to_string();
        assert!(e.contains("-32601") && e.contains("wasn't found"), "{e}");
        assert_eq!(rx.try_recv().unwrap().method, "Log.entryAdded");
    }

    #[test]
    fn fail_all_drains() {
        let (events, _) = broadcast::channel(1);
        let s = Shared {
            pending: StdMutex::new(HashMap::new()),
            events,
        };
        let (t, mut r) = oneshot::channel();
        s.insert(5, t);
        s.fail_all("bye");
        assert!(r
            .try_recv()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("bye"));
        assert!(s.take(5).is_none());
    }
}
