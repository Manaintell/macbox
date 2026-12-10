/// Errors from talking to a macbox-host daemon.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// The host answered with a non-2xx status. Branch on `code`, never on `message`
    /// (API.md "Error envelope").
    #[error("macbox-host returned {status} {code}: {message}{}", request_id.as_deref().map(|r| format!(" (request {r})")).unwrap_or_default())]
    Api {
        status: u16,
        code: String,
        message: String,
        request_id: Option<String>,
    },

    /// Connection, TLS or timeout failure before a response arrived.
    #[error("cannot reach macbox-host: {0}")]
    Transport(String),

    /// A 2xx response whose body or headers could not be decoded.
    #[error("unexpected response from macbox-host: {0}")]
    Decode(String),

    /// A build job ended `failed`. `log_tail` holds the last lines of its log.
    #[error("build job {job_id} failed: {error}\n--- last log lines ---\n{log_tail}")]
    BuildFailed {
        job_id: String,
        error: String,
        log_tail: String,
    },

    /// Invalid input on the client side (bad project dir, symlink escaping it, ...).
    #[error("{0}")]
    Invalid(String),

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl HostError {
    /// The host's machine-readable error code, if this is an API error.
    pub fn code(&self) -> Option<&str> {
        match self {
            HostError::Api { code, .. } => Some(code),
            _ => None,
        }
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            HostError::Api { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub(crate) fn invalid(m: impl Into<String>) -> Self {
        HostError::Invalid(m.into())
    }
}

impl From<reqwest::Error> for HostError {
    fn from(e: reqwest::Error) -> Self {
        // reqwest's Display omits the source chain ("error sending request"); include it.
        let mut msg = e.to_string();
        let mut src = std::error::Error::source(&e);
        while let Some(s) = src {
            msg.push_str(": ");
            msg.push_str(&s.to_string());
            src = s.source();
        }
        HostError::Transport(msg)
    }
}

impl From<HostError> for macbox_core::Error {
    fn from(e: HostError) -> Self {
        match e {
            HostError::Api {
                status: 404,
                message,
                ..
            } => macbox_core::Error::NotFound(message),
            HostError::Api {
                status: 504,
                message,
                ..
            } => macbox_core::Error::Timeout(std::time::Duration::from_secs(0), message),
            HostError::Io(io) => macbox_core::Error::Io(io),
            HostError::Invalid(m) => macbox_core::Error::Config(m),
            other => macbox_core::Error::Protocol(other.to_string()),
        }
    }
}

pub type Result<T, E = HostError> = std::result::Result<T, E>;
