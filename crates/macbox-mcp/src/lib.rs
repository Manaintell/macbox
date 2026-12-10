//! macbox-mcp: an [MCP](https://modelcontextprotocol.io) server that lets AI agents build
//! Apple apps on Linux and drive a running iOS device through a [`DeviceBackend`].
//!
//! Tools: `build`, `doctor`, `boot`, `status`, `install`, `launch`, `terminate`,
//! `screenshot`, `tap`, `tap_element`, `swipe`, `type_text`, `press_button`, `ui_tree`,
//! `logs`, `shutdown`, plus the batched observe→act loop: `observe` (screenshot + compact UI
//! tree with change detection), `act` (several steps in one call) and `wait_for` (polling
//! with backoff). See `docs/MCP.md`.
//!
//! Failures from macbox (`macbox_core::Error`) are returned as tool results with
//! `isError: true` and a `Hint:` line, never as JSON-RPC protocol errors, so the calling
//! model sees what went wrong and what to try next. Arguments that do not match a tool's
//! input schema are rejected by rmcp before the handler runs: that is also an `isError`
//! result, but with rmcp's "failed to deserialize parameters" text and no `Hint:` line.
//!
//! ```no_run
//! # async fn run(backend: std::sync::Arc<dyn macbox_core::DeviceBackend>) -> anyhow::Result<()> {
//! let cfg = macbox_core::MacboxConfig::discover()?;
//! macbox_mcp::serve_stdio(macbox_mcp::MacboxServer::new(cfg, backend)).await
//! # }
//! ```
//!
//! stdout carries the protocol: callers must send logs (tracing) to stderr only.
//!
//! [`DeviceBackend`]: macbox_core::DeviceBackend

pub mod args;
pub mod format;
pub mod observe;
mod server;

#[cfg(test)]
mod fake;

pub use server::{
    MacboxServer, ACT_BUDGET, DEFAULT_JPEG_QUALITY, DEFAULT_LOG_LIMIT, DEFAULT_OBSERVE_NODES,
    DEFAULT_SWIPE_SECONDS, DEFAULT_UI_DEPTH, DEFAULT_WAIT_MS, INSTALL_TIMEOUT, INSTRUCTIONS,
    MAX_ACT_STEPS, MAX_LOG_LIMIT, MAX_SLEEP_MS, MAX_WAIT_MS, OP_TIMEOUT, POLL_MAX, POLL_START,
    SIGN_TIMEOUT,
};

use anyhow::Context as _;
use rmcp::ServiceExt as _;
use tokio::io::{AsyncRead, AsyncWrite};

/// Serve `server` over this process's stdin/stdout until the client disconnects.
///
/// Does not install a tracing subscriber; if the caller does, it must write to stderr.
pub async fn serve_stdio(server: MacboxServer) -> anyhow::Result<()> {
    let (stdin, stdout) = rmcp::transport::stdio();
    serve_io(server, stdin, stdout).await
}

/// Serve `server` over an arbitrary byte stream pair (newline-delimited JSON-RPC), e.g. a
/// socket or a [`tokio::io::duplex`] pipe in tests. Returns when the peer disconnects.
pub async fn serve_io<R, W>(server: MacboxServer, reader: R, writer: W) -> anyhow::Result<()>
where
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
{
    let running = server
        .serve((reader, writer))
        .await
        .context("MCP initialize handshake failed")?;
    let reason = running.waiting().await.context("MCP service task failed")?;
    tracing::debug!(?reason, "MCP session ended");
    Ok(())
}
