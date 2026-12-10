use std::time::Duration;

/// Crate-wide error type shared by every macbox crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A required external tool (xtool, osxcross, rcodesign, qemu, ssh...) is not installed.
    #[error("required tool '{tool}' not found on PATH. {hint}")]
    ToolMissing { tool: String, hint: String },

    /// An external process exited unsuccessfully.
    #[error("command `{command}` failed with exit code {code:?}: {stderr}")]
    Process {
        command: String,
        code: Option<i32>,
        stderr: String,
    },

    #[error("timed out after {0:?}: {1}")]
    Timeout(Duration, String),

    #[error("configuration error: {0}")]
    Config(String),

    /// An HTTP / protocol error talking to a device agent (WDA, QMP, ...).
    #[error("protocol error: {0}")]
    Protocol(String),

    /// The backend cannot do this operation (e.g. tap on a headless build-only backend).
    #[error("unsupported by backend '{backend}': {operation}")]
    Unsupported { backend: String, operation: String },

    #[error("not found: {0}")]
    NotFound(String),

    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn unsupported(backend: impl Into<String>, operation: impl Into<String>) -> Self {
        Error::Unsupported {
            backend: backend.into(),
            operation: operation.into(),
        }
    }

    pub fn tool_missing(tool: impl Into<String>, hint: impl Into<String>) -> Self {
        Error::ToolMissing {
            tool: tool.into(),
            hint: hint.into(),
        }
    }

    pub fn protocol(msg: impl Into<String>) -> Self {
        Error::Protocol(msg.into())
    }
}
