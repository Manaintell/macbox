//! macbox-stream: live screen streaming for any [`macbox_core::DeviceBackend`].
//!
//! The design follows the MVP in `docs/research/streaming.md`: one latest-frame screenshot poller
//! per device, never queueing frames, served to humans over HTTP and WebSocket. Agents keep using
//! the regular screenshot tool; streaming is for people watching (and poking) the device.
//!
//! - [`StreamHub`] polls `DeviceBackend::screenshot` only while someone is watching (live
//!   [`StreamHub::subscribe`] receivers, or an access within [`StreamConfig::idle_stop_after`]).
//!   The interval adapts: unchanged frames (same content hash) and errors double it up to
//!   `max_interval`; a changed frame or an input event resets it to `min_interval`. Each capture
//!   is bounded by [`DEFAULT_SCREENSHOT_TIMEOUT`].
//! - [`router`] serves `GET /` (embedded HTML viewer), `GET /embed` (full-bleed viewer for
//!   `<iframe>`s, see docs/EMBED.md), `GET /frame`, `GET /mjpeg` and `GET /ws`.
//!   It has no authentication or browser protections: mount it behind your own auth, or use
//!   [`guarded_router`] (Origin and loopback-Host checks against cross-site WebSocket
//!   hijacking and DNS rebinding) when serving it directly, or [`secured_router`] (adds
//!   tokens, embedding origins and view-only access, [`EmbedConfig`]) for the internet.
//!
//! Frames are whatever the backend produces (vphoned: JPEG; WDA/simctl: PNG). No transcoding is
//! done; `/mjpeg` emits PNG parts for PNG backends, whose browser support varies and is untested (see
//! [`router`]).
//!
//! WebSocket protocol (`/ws`):
//! - server → client, binary: 16-byte header `seq: u64 BE`, `width: u32 BE`, `height: u32 BE`
//!   (pixels; 0 if unknown), followed by the PNG/JPEG bytes (sniff the magic to pick the type).
//!   Only the newest frame is sent after each completed send; older frames are skipped.
//! - client → server, text JSON: see [`InputEvent`]. Each event gets one text reply
//!   `{"ok":true}` / `{"ok":false,"error":"..."}`, in request order.
//! - the server pings every [`WS_PING_INTERVAL`] and closes idle peers after [`WS_IDLE_TIMEOUT`];
//!   it closes with code 1011 once capture is fatal (see [`FAILURES_BEFORE_FATAL`]).

mod embed;
mod http;
mod hub;
mod input;

pub use embed::{
    validate_token, EmbedConfig, EmbedOrigins, DEFAULT_INPUT_BURST, DEFAULT_INPUT_RATE, MAX_FPS,
    MAX_TOKEN_LEN, MIN_TOKEN_LEN,
};
pub use http::{
    guarded_router, router, secured_router, ViewerGuard, INPUT_TIMEOUT, MAX_WS_MESSAGE,
    MJPEG_BOUNDARY, WS_IDLE_TIMEOUT, WS_PING_INTERVAL, WS_SEND_TIMEOUT,
};
pub use hub::{
    Frame, StreamConfig, StreamHealth, StreamHub, DEFAULT_SCREENSHOT_TIMEOUT,
    FAILURES_BEFORE_FATAL, WS_HEADER_LEN,
};
pub use input::{
    InputEvent, InputReply, DEFAULT_SWIPE_SECONDS, MAX_BUTTON_LEN, MAX_COORD, MAX_SWIPE_SECONDS,
    MAX_TEXT_CHARS,
};
