//! [`StreamHub`]: one background screenshot poller per device, publishing only the latest frame.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use macbox_core::{DeviceBackend, Error, Screenshot};
use tokio::sync::{watch, Notify};
use tracing::{debug, info, warn};

/// Upper bound on a single `DeviceBackend::screenshot` call made by the poller.
///
/// vphoned's own screenshot RPC uses a 60 s timeout and has been measured at 58–73 s on a
/// 4-thread laptop (docs/research/streaming.md), so the bound sits above that rather than being
/// derived from the poll interval. Override with [`StreamHub::with_screenshot_timeout`].
pub const DEFAULT_SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(90);

/// Consecutive screenshot failures after which the stream is reported as [`StreamHealth::fatal`]
/// (WebSocket viewers are then closed with code 1011). An [`Error::Unsupported`] from the backend
/// is fatal immediately. The poller itself keeps retrying (at `max_interval`) while it has viewers.
pub const FAILURES_BEFORE_FATAL: u32 = 3;

/// Smallest poll interval the hub will use, whatever the configuration says.
const MIN_INTERVAL_FLOOR: Duration = Duration::from_millis(10);

/// Polling behaviour of a [`StreamHub`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamConfig {
    /// Fastest poll interval, used right after a changed frame or an input event. Default 100 ms.
    pub min_interval: Duration,
    /// Slowest poll interval: unchanged frames and errors double the interval up to this. Default 2 s.
    pub max_interval: Duration,
    /// Stop polling once there are no subscribers and no HTTP access for this long. Default 10 s.
    pub idle_stop_after: Duration,
}

impl Default for StreamConfig {
    fn default() -> Self {
        StreamConfig {
            min_interval: Duration::from_millis(100),
            max_interval: Duration::from_secs(2),
            idle_stop_after: Duration::from_secs(10),
        }
    }
}

impl StreamConfig {
    /// Clamp nonsensical values: `min_interval >= 10ms`, `max_interval >= min_interval`.
    fn normalized(&self) -> StreamConfig {
        let min = self.min_interval.max(MIN_INTERVAL_FLOOR);
        let max = self.max_interval.max(min);
        StreamConfig {
            min_interval: min,
            max_interval: max,
            idle_stop_after: self.idle_stop_after,
        }
    }
}

/// One captured screen image.
#[derive(Debug, Clone)]
pub struct Frame {
    /// Monotonic per-hub sequence number, starting at 1. Only changed images get a new number.
    pub seq: u64,
    /// Wall-clock time the screenshot call completed.
    pub captured_at: SystemTime,
    /// The image (PNG or JPEG, as produced by the backend).
    pub screenshot: Arc<Screenshot>,
}

/// Size of the binary header that prefixes every WebSocket frame message.
pub const WS_HEADER_LEN: usize = 16;

impl Frame {
    /// The 16-byte WebSocket header: `seq` u64 BE, `width` u32 BE, `height` u32 BE.
    ///
    /// Width/height come from the image header and may be 0 when they could not be parsed.
    pub fn ws_header(&self) -> [u8; WS_HEADER_LEN] {
        let mut h = [0u8; WS_HEADER_LEN];
        h[..8].copy_from_slice(&self.seq.to_be_bytes());
        h[8..12].copy_from_slice(&self.screenshot.width.to_be_bytes());
        h[12..16].copy_from_slice(&self.screenshot.height.to_be_bytes());
        h
    }
}

/// Poller health, observable via [`StreamHub::health`] / [`StreamHub::subscribe_health`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamHealth {
    /// Screenshot failures (errors or timeouts) since the last success.
    pub consecutive_failures: u32,
    /// Message of the most recent failure, cleared on success.
    pub last_error: Option<String>,
    /// True once failures reached [`FAILURES_BEFORE_FATAL`] or the backend said `Unsupported`.
    pub fatal: bool,
}

struct Control {
    running: bool,
    last_access: Instant,
}

struct Inner {
    backend: Arc<dyn DeviceBackend>,
    cfg: StreamConfig,
    screenshot_timeout: Duration,
    frames: watch::Sender<Option<Frame>>,
    health: watch::Sender<StreamHealth>,
    control: Mutex<Control>,
    seq: AtomicU64,
    captures: AtomicU64,
    wake: Notify,
    shutdown: watch::Sender<bool>,
}

impl Inner {
    fn control(&self) -> MutexGuard<'_, Control> {
        self.control.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Record an access and start the poller if it is not running. Returns true if started.
    fn touch_and_ensure_running(self: &Arc<Self>) -> bool {
        let mut c = self.control();
        c.last_access = Instant::now();
        if c.running || *self.shutdown.borrow() {
            return false;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            warn!(
                backend = self.backend.name(),
                "macbox-stream: no tokio runtime; poller not started"
            );
            return false;
        };
        c.running = true;
        // A fresh poller run must not inherit a stale failure state (it would close new viewers).
        // Reset silently so that waiters subscribed before this call are not woken by it.
        self.health.send_if_modified(|h| {
            *h = StreamHealth::default();
            false
        });
        info!(
            backend = self.backend.name(),
            "macbox-stream: poller started"
        );
        handle.spawn(poll_loop(Arc::clone(self)));
        true
    }

    fn record_failure(&self, msg: String, unsupported: bool) {
        self.health.send_modify(|h| {
            h.consecutive_failures = h.consecutive_failures.saturating_add(1);
            h.fatal = unsupported || h.consecutive_failures >= FAILURES_BEFORE_FATAL;
            warn!(
                backend = self.backend.name(),
                failures = h.consecutive_failures,
                fatal = h.fatal,
                error = %msg,
                "macbox-stream: screenshot failed"
            );
            h.last_error = Some(msg);
        });
    }

    fn record_success(&self) {
        self.health.send_if_modified(|h| {
            if h.consecutive_failures == 0 && !h.fatal && h.last_error.is_none() {
                return false;
            }
            *h = StreamHealth::default();
            true
        });
    }
}

fn hash_bytes(data: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    data.hash(&mut h);
    h.finish()
}

fn backoff(interval: Duration, cfg: &StreamConfig) -> Duration {
    interval
        .saturating_mul(2)
        .clamp(cfg.min_interval, cfg.max_interval)
}

async fn poll_loop(inner: Arc<Inner>) {
    let cfg = inner.cfg.clone();
    let mut shutdown = inner.shutdown.subscribe();
    let mut last_hash: Option<u64> = None;
    let mut interval = cfg.min_interval;
    loop {
        {
            let mut c = inner.control();
            let idle = inner.frames.receiver_count() == 0
                && c.last_access.elapsed() >= cfg.idle_stop_after;
            if idle || *shutdown.borrow() {
                c.running = false;
                info!(
                    backend = inner.backend.name(),
                    shutdown = *shutdown.borrow(),
                    "macbox-stream: poller stopped"
                );
                return;
            }
        }

        inner.captures.fetch_add(1, Ordering::Relaxed);
        let started = Instant::now();
        let result = tokio::select! {
            r = tokio::time::timeout(inner.screenshot_timeout, inner.backend.screenshot()) => r,
            _ = shutdown.wait_for(|s| *s) => continue,
        };
        match result {
            Ok(Ok(shot)) if shot.data.is_empty() => {
                inner.record_failure("backend returned an empty screenshot".into(), false);
                interval = backoff(interval, &cfg);
            }
            Ok(Ok(shot)) => {
                inner.record_success();
                let h = hash_bytes(&shot.data);
                if last_hash == Some(h) {
                    interval = backoff(interval, &cfg);
                } else {
                    last_hash = Some(h);
                    let seq = inner.seq.fetch_add(1, Ordering::Relaxed) + 1;
                    debug!(
                        backend = inner.backend.name(),
                        seq,
                        bytes = shot.data.len(),
                        width = shot.width,
                        height = shot.height,
                        took_ms = started.elapsed().as_millis() as u64,
                        "macbox-stream: new frame"
                    );
                    inner.frames.send_replace(Some(Frame {
                        seq,
                        captured_at: SystemTime::now(),
                        screenshot: Arc::new(shot),
                    }));
                    interval = cfg.min_interval;
                }
            }
            Ok(Err(e)) => {
                let unsupported = matches!(e, Error::Unsupported { .. });
                inner.record_failure(e.to_string(), unsupported);
                interval = backoff(interval, &cfg);
            }
            Err(_) => {
                inner.record_failure(
                    format!("screenshot timed out after {:?}", inner.screenshot_timeout),
                    false,
                );
                interval = backoff(interval, &cfg);
            }
        }

        tokio::select! {
            _ = tokio::time::sleep(interval) => {}
            _ = inner.wake.notified() => { interval = cfg.min_interval; }
            _ = shutdown.wait_for(|s| *s) => {}
        }
    }
}

/// Owns the screenshot poller for one [`DeviceBackend`] and fans out the latest frame.
///
/// - The poller runs only while there are [`subscribe`](Self::subscribe) receivers alive or an
///   access ([`latest`](Self::latest), `subscribe`) happened within `idle_stop_after`; it restarts
///   on demand.
/// - Frames are deduplicated by content hash: an unchanged screen doubles the interval up to
///   `max_interval`; a change or [`notify_input`](Self::notify_input) resets it to `min_interval`.
/// - Distribution is a `tokio::sync::watch` channel: slow consumers see only the newest frame,
///   nothing is ever queued.
///
/// Dropping the hub stops the poller.
pub struct StreamHub {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for StreamHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamHub")
            .field("backend", &self.inner.backend.name())
            .field("cfg", &self.inner.cfg)
            .field("polling", &self.is_polling())
            .finish()
    }
}

impl StreamHub {
    /// Create a hub with [`DEFAULT_SCREENSHOT_TIMEOUT`]. Does not start polling until first use.
    pub fn new(backend: Arc<dyn DeviceBackend>, cfg: StreamConfig) -> Self {
        Self::with_screenshot_timeout(backend, cfg, DEFAULT_SCREENSHOT_TIMEOUT)
    }

    /// Like [`new`](Self::new) with an explicit bound on each screenshot call (min 1 ms).
    pub fn with_screenshot_timeout(
        backend: Arc<dyn DeviceBackend>,
        cfg: StreamConfig,
        screenshot_timeout: Duration,
    ) -> Self {
        let (frames, _) = watch::channel(None);
        let (health, _) = watch::channel(StreamHealth::default());
        let (shutdown, _) = watch::channel(false);
        StreamHub {
            inner: Arc::new(Inner {
                backend,
                cfg: cfg.normalized(),
                screenshot_timeout: screenshot_timeout.max(Duration::from_millis(1)),
                frames,
                health,
                control: Mutex::new(Control {
                    running: false,
                    last_access: Instant::now(),
                }),
                seq: AtomicU64::new(0),
                captures: AtomicU64::new(0),
                wake: Notify::new(),
                shutdown,
            }),
        }
    }

    /// Receive the latest frame (`None` until the first capture). Starts the poller if needed;
    /// it keeps running while the receiver is alive. Stale frames are dropped, never queued.
    ///
    /// Must be called within a tokio runtime to start polling; outside one it only logs a warning.
    pub fn subscribe(&self) -> watch::Receiver<Option<Frame>> {
        let rx = self.inner.frames.subscribe();
        self.inner.touch_and_ensure_running();
        rx
    }

    /// The latest frame, counting as an access that keeps the poller alive for `idle_stop_after`.
    ///
    /// If the poller is running and has a frame, returns it at once (check
    /// [`Frame::captured_at`] for its age: it can be old while captures keep failing). If the
    /// poller was idle, waits for a fresh capture, bounded by the screenshot timeout, and returns
    /// `None` if that capture fails. If the running poller has no frame yet, waits for the next
    /// capture or failure. See [`health`](Self::health) for the failure reason.
    pub async fn latest(&self) -> Option<Frame> {
        // Subscribe before (re)starting the poller so no publication can be missed.
        let mut frames = self.inner.frames.subscribe();
        let mut health = self.inner.health.subscribe();
        let started = self.inner.touch_and_ensure_running();
        // Do not mark as seen: a frame published by a just-started poller must wake the wait below.
        let current = frames.borrow().clone();
        if !started && (current.is_some() || health.borrow().fatal || !self.is_polling()) {
            return current;
        }
        let wait = async {
            tokio::select! {
                r = frames.changed() => r.is_ok(),
                _ = health.changed() => false,
            }
        };
        let bound = self
            .inner
            .screenshot_timeout
            .saturating_add(Duration::from_secs(1));
        match tokio::time::timeout(bound, wait).await {
            Ok(true) => frames.borrow().clone(),
            // The poller was idle and its first capture failed: the old frame may be arbitrarily
            // stale, so report no frame rather than serving it as current.
            _ if started => None,
            _ => current,
        }
    }

    /// Wake the poller now and reset to `min_interval` (call after sending input to the device).
    pub fn notify_input(&self) {
        self.inner.wake.notify_one();
    }

    /// Whether the background poller task is currently running.
    pub fn is_polling(&self) -> bool {
        self.inner.control().running
    }

    /// Current poller health.
    pub fn health(&self) -> StreamHealth {
        self.inner.health.borrow().clone()
    }

    /// Watch poller health changes (failures, recovery). Does not keep the poller alive.
    pub fn subscribe_health(&self) -> watch::Receiver<StreamHealth> {
        self.inner.health.subscribe()
    }

    /// Total screenshot calls issued so far (for metrics and tests).
    pub fn captures(&self) -> u64 {
        self.inner.captures.load(Ordering::Relaxed)
    }

    /// The backend frames are captured from and input is forwarded to.
    pub fn backend(&self) -> &Arc<dyn DeviceBackend> {
        &self.inner.backend
    }

    /// The effective (normalized) configuration.
    pub fn config(&self) -> &StreamConfig {
        &self.inner.cfg
    }

    /// The per-call screenshot bound in use.
    pub fn screenshot_timeout(&self) -> Duration {
        self.inner.screenshot_timeout
    }
}

impl Drop for StreamHub {
    fn drop(&mut self) {
        self.inner.shutdown.send_replace(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_and_normalization() {
        let d = StreamConfig::default();
        assert_eq!(d.min_interval, Duration::from_millis(100));
        assert_eq!(d.max_interval, Duration::from_secs(2));
        assert_eq!(d.idle_stop_after, Duration::from_secs(10));
        let n = StreamConfig {
            min_interval: Duration::ZERO,
            max_interval: Duration::ZERO,
            idle_stop_after: Duration::ZERO,
        }
        .normalized();
        assert_eq!(n.min_interval, MIN_INTERVAL_FLOOR);
        assert_eq!(n.max_interval, MIN_INTERVAL_FLOOR);
    }

    #[test]
    fn backoff_doubles_and_clamps() {
        let cfg = StreamConfig::default();
        assert_eq!(
            backoff(Duration::from_millis(100), &cfg),
            Duration::from_millis(200)
        );
        assert_eq!(
            backoff(Duration::from_millis(1500), &cfg),
            Duration::from_secs(2)
        );
        assert_eq!(backoff(Duration::MAX, &cfg), Duration::from_secs(2));
    }

    #[test]
    fn header_layout() {
        let f = Frame {
            seq: 0x0102030405060708,
            captured_at: SystemTime::now(),
            screenshot: Arc::new(Screenshot {
                data: vec![1],
                format: macbox_core::ImageFormat::Png,
                width: 390,
                height: 844,
            }),
        };
        let h = f.ws_header();
        assert_eq!(&h[..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(u32::from_be_bytes(h[8..12].try_into().unwrap()), 390);
        assert_eq!(u32::from_be_bytes(h[12..16].try_into().unwrap()), 844);
    }

    #[test]
    fn hash_distinguishes() {
        assert_ne!(hash_bytes(b"a"), hash_bytes(b"b"));
        assert_eq!(hash_bytes(b"a"), hash_bytes(b"a"));
    }
}
