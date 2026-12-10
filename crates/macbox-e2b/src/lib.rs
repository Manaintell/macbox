//! macbox-e2b: host-side control of E2B sandboxes for macbox.
//!
//! - [`E2bClient`]: the E2B control plane (create/list/kill/timeout/pause/connect,
//!   snapshots, fork), wire-compatible with the e2b JS SDK 2.67.1.
//! - [`EnvdClient`]: commands (Connect-RPC `process.Process/Start`, JSON codec) and
//!   files (`/files`) inside one sandbox.
//! - [`AppReadySession`]: prepare an app once, `checkpoint`, then `restore` /
//!   `rollback` to that state in about a second, and `cleanup` by project tag.
//!
//! The API key comes only from `E2B_API_KEY` or `~/.e2b/config.json`
//! (`projectApiKey`) and is never logged (see [`auth`]).
//!
//! Wiring notes for the CLI and protocol citations: `docs/CLOUD.md`.

pub mod api;
pub mod auth;
pub mod config;
pub mod envd;
pub mod error;
pub mod mcp;
pub mod names;
pub mod process;
pub mod session;
pub mod tar;

pub use api::{
    E2bClient, ListSandboxes, Metadata, NewSandbox, SandboxHandle, SandboxInfo, SnapshotInfo,
};
pub use auth::{api_key_from_env, resolve_api_key, Secret};
pub use config::{ConnectionConfig, EnvdRouting};
pub use envd::{CommandOptions, CommandOutput, EnvdClient, OutputChunk};
pub use error::{E2bError, Result};
pub use mcp::{McpSession, ToolResult, DEFAULT_MCP_CMD};
pub use names::ProjectTag;
pub use process::{ProcessEvent, ProcessStream};
pub use session::{
    AppReadySession, Checkpoint, CleanupReport, PrepareReport, PrepareSpec, RestoreReport,
    SessionOptions, Upload,
};
