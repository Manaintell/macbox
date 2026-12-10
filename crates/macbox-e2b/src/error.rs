//! Error type for the E2B control plane and envd clients.
//!
//! No variant ever carries the API key or the envd access token: both travel only in
//! request headers (marked sensitive), and errors are built from status codes and
//! response bodies, never from request headers.

use std::time::Duration;

/// Result alias for this crate.
pub type Result<T, E = E2bError> = std::result::Result<T, E>;

/// Everything that can go wrong talking to E2B.
#[derive(Debug, thiserror::Error)]
pub enum E2bError {
    /// No key in `E2B_API_KEY` and none in `~/.e2b/config.json`.
    #[error(
        "no E2B API key: set E2B_API_KEY or log in with the e2b CLI (~/.e2b/config.json projectApiKey)"
    )]
    NoApiKey,

    /// The config file exists but cannot be used.
    #[error("cannot read E2B config {path}: {reason}")]
    Config { path: String, reason: String },

    /// A non-2xx answer from the control plane (`api.<domain>`).
    #[error("E2B API {op} failed with HTTP {status}{}: {message}", code.as_deref().map(|c| format!(" ({c})")).unwrap_or_default())]
    Api {
        op: &'static str,
        status: u16,
        /// Machine-readable `error_code` from the `Error` schema, when present.
        code: Option<String>,
        message: String,
    },

    /// 404 from the control plane or envd.
    #[error("not found: {0}")]
    NotFound(String),

    /// An error from envd (the in-sandbox daemon): HTTP status, Connect error, or a
    /// plain 502 from the E2B proxy when the sandbox is gone.
    #[error("envd {op} failed{}: {message}", status.map(|s| format!(" with HTTP {s}")).unwrap_or_default())]
    Envd {
        op: String,
        status: Option<u16>,
        /// Connect error code (`unavailable`, `deadline_exceeded`, ...), when present.
        code: Option<String>,
        message: String,
    },

    /// Transport failure (DNS, TLS, connection reset, ...).
    #[error("HTTP error during {op}: {source}")]
    Http {
        op: String,
        #[source]
        source: reqwest::Error,
    },

    /// A client-side deadline passed.
    #[error("timed out after {after:?}: {what}")]
    Timeout { after: Duration, what: String },

    /// A response that does not match the wire format we expect.
    #[error("protocol error: {0}")]
    Protocol(String),

    /// Caller passed something we refuse to send.
    #[error("invalid argument: {0}")]
    Invalid(String),

    /// A command inside the sandbox exited non-zero where success was required.
    #[error("command exited with {exit_code} in sandbox {sandbox_id}: {cmd}\n--- output tail ---\n{tail}")]
    CommandFailed {
        sandbox_id: String,
        cmd: String,
        exit_code: i32,
        tail: String,
    },

    /// Local I/O (reading the app bundle, writing a registry, ...).
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

impl E2bError {
    pub(crate) fn http(op: impl Into<String>, source: reqwest::Error) -> Self {
        // reqwest's Display includes the URL; our URLs never carry secrets (the API
        // key and envd token travel in headers only).
        E2bError::Http {
            op: op.into(),
            source,
        }
    }

    /// True when the connection could not be made (safe to retry).
    pub fn is_connect(&self) -> bool {
        matches!(self, E2bError::Http { source, .. } if source.is_connect())
    }
}
