//! macbox-server: `macboxd`, the multi-session macbox daemon.
//!
//! An axum HTTP JSON API (under `/v1`) that lets many clients (AI agents in sandboxes, CI jobs,
//! people) each hold device sessions (vphone, local simctl, simctl over SSH, electron) and run builds on
//! one host. Endpoints mirror [`macbox_core::DeviceBackend`] and the macbox-mcp tools; see
//! `docs/SERVER.md` for the full reference.
//!
//! - [`auth`]: bearer tokens stored as SHA-256 hashes, constant-time compare.
//! - [`session`]: [`session::SessionManager`] (limits, owner isolation, idle reaper) and the
//!   [`session::BackendFactory`] seam tests use to inject fake devices.
//! - [`builds`]: asynchronous build jobs under allow-listed roots, bounded concurrency.
//! - [`api`]: router, middleware (request ids, timeouts, JSON error envelope, access log,
//!   metrics) and handlers.
//! - [`metrics`]: hand-rolled Prometheus text output.
//! - [`config`]: the `macboxd.toml` schema and per-session override rules.
//! - [`daemon`]: bind + serve + graceful shutdown, shared by `macboxd` and `macbox serve`.
//!
//! ```no_run
//! # async fn run() -> anyhow::Result<()> {
//! use macbox_server::{App, ServerConfig, TokenStore};
//! let app = App::builder(ServerConfig::default(), TokenStore::from_env()?).build()?;
//! app.start_reaper();
//! let listener = tokio::net::TcpListener::bind(("127.0.0.1", 7700)).await?;
//! axum::serve(listener, app.router()).await?;
//! app.shutdown().await;
//! # Ok(()) }
//! ```

pub mod api;
pub mod auth;
pub mod builds;
pub mod config;
pub mod daemon;
pub mod error;
pub mod metrics;
pub mod session;
mod stream;

pub use api::{router, App, AppBuilder, AppState};
pub use auth::{Principal, TokenStore};
pub use builds::{BuildJob, BuildManager, BuildRunner, BuildState, RealBuildRunner};
pub use config::{Limits, ServerConfig};
pub use daemon::{Daemon, DaemonOptions};
pub use error::{ApiError, ApiResult};
pub use session::{
    device_key, BackendFactory, BackendKind, RealBackendFactory, RevocableBackend, Session,
    SessionManager, StreamMountFactory,
};
pub use stream::default_stream_factory;
