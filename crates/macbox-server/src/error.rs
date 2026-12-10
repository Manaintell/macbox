//! The JSON error envelope every failing response uses:
//!
//! ```json
//! {"error": {"kind": "not_found", "message": "...", "hint": "..."}, "request_id": "..."}
//! ```
//!
//! [`macbox_core::Error`] kinds map to HTTP statuses as follows:
//!
//! | core error      | status | kind            |
//! |-----------------|--------|-----------------|
//! | `Config`        | 400    | `config`        |
//! | `NotFound`      | 404    | `not_found`     |
//! | `Unsupported`   | 501    | `unsupported`   |
//! | `Protocol`      | 502    | `protocol`      |
//! | `Process`       | 502    | `process`       |
//! | `Json`          | 502    | `protocol` (the device returned malformed data) |
//! | `ToolMissing`   | 503    | `tool_missing`  |
//! | `Timeout`       | 504    | `timeout`       |
//! | `Io`            | 500    | `io`            |

use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use macbox_core::Error;
use serde_json::json;

tokio::task_local! {
    /// The current request's id, set by the request-id middleware for the whole handler.
    pub static REQUEST_ID: String;
}

/// The request id of the request being handled, or `None` outside a request.
pub fn current_request_id() -> Option<String> {
    REQUEST_ID.try_with(|id| id.clone()).ok()
}

/// An API error: HTTP status plus the `{kind, message, hint}` body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: StatusCode,
    pub kind: &'static str,
    pub message: String,
    pub hint: Option<String>,
}

impl ApiError {
    /// A new error with no hint.
    pub fn new(status: StatusCode, kind: &'static str, message: impl Into<String>) -> Self {
        ApiError {
            status,
            kind,
            message: message.into(),
            hint: None,
        }
    }

    /// Attach a hint telling the client what to do next.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing or invalid bearer token",
        )
        .with_hint("send `Authorization: Bearer <token>`")
    }

    pub fn not_found(what: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", what)
    }

    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", msg)
    }

    pub fn limit(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "limit_exceeded", msg).with_hint(
            "delete an unused session (DELETE /v1/sessions/{id}) or wait for one to expire",
        )
    }

    pub fn payload_too_large(limit: u64) -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            format!("request body exceeds {limit} bytes"),
        )
    }

    pub fn timeout(what: &str) -> Self {
        Self::new(
            StatusCode::GATEWAY_TIMEOUT,
            "timeout",
            format!("{what} did not finish within the request timeout"),
        )
        .with_hint(
            "the operation may still complete on the device; check `GET .../status` and retry",
        )
    }

    pub fn unavailable(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", msg)
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", msg)
    }

    /// The JSON body (with the current request id).
    pub fn body(&self) -> serde_json::Value {
        let mut err = json!({ "kind": self.kind, "message": self.message });
        if let Some(h) = &self.hint {
            err["hint"] = json!(h);
        }
        json!({ "error": err, "request_id": current_request_id() })
    }
}

fn hint_for(e: &Error) -> &'static str {
    match e {
        Error::ToolMissing { .. } => {
            "a host tool is missing on the macboxd machine; the operator should run `macbox doctor`"
        }
        Error::Process { .. } => "an external command failed; read its stderr in the message",
        Error::Timeout(..) => {
            "the device may still be booting or busy: check status, wait, then retry"
        }
        Error::Config(_) => "check the request arguments and the server's macbox configuration",
        Error::Protocol(_) | Error::Json(_) => {
            "the device agent did not answer correctly; check status, boot if not ready, then retry"
        }
        Error::Unsupported { .. } => {
            "this backend cannot do that operation; try another backend or approach"
        }
        Error::NotFound(_) => "check that the path / bundle id / resource exists",
        Error::Io(_) => "a server-side I/O error occurred; see the server logs",
    }
}

impl From<Error> for ApiError {
    fn from(e: Error) -> Self {
        let (status, kind) = match &e {
            Error::Config(_) => (StatusCode::BAD_REQUEST, "config"),
            Error::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
            Error::Unsupported { .. } => (StatusCode::NOT_IMPLEMENTED, "unsupported"),
            Error::Protocol(_) | Error::Json(_) => (StatusCode::BAD_GATEWAY, "protocol"),
            Error::Process { .. } => (StatusCode::BAD_GATEWAY, "process"),
            Error::ToolMissing { .. } => (StatusCode::SERVICE_UNAVAILABLE, "tool_missing"),
            Error::Timeout(..) => (StatusCode::GATEWAY_TIMEOUT, "timeout"),
            Error::Io(_) => (StatusCode::INTERNAL_SERVER_ERROR, "io"),
        };
        ApiError {
            status,
            kind,
            message: e.to_string(),
            hint: Some(hint_for(&e).to_string()),
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ({}): {}",
            self.kind,
            self.status.as_u16(),
            self.message
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut resp = (self.status, axum::Json(self.body())).into_response();
        if self.status == StatusCode::UNAUTHORIZED {
            resp.headers_mut()
                .insert("www-authenticate", HeaderValue::from_static("Bearer"));
        }
        // Marker so the outer envelope layer does not re-wrap an already JSON error.
        resp.extensions_mut().insert(Enveloped);
        resp
    }
}

/// Response extension marking a body that is already a JSON error envelope.
#[derive(Debug, Clone, Copy)]
pub struct Enveloped;

/// Result alias for handlers.
pub type ApiResult<T> = std::result::Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn mapping() {
        let cases: Vec<(Error, u16, &str)> = vec![
            (Error::unsupported("b", "op"), 501, "unsupported"),
            (Error::NotFound("x".into()), 404, "not_found"),
            (Error::Config("x".into()), 400, "config"),
            (Error::tool_missing("xtool", "h"), 503, "tool_missing"),
            (
                Error::Timeout(Duration::from_secs(1), "x".into()),
                504,
                "timeout",
            ),
            (Error::protocol("x"), 502, "protocol"),
            (
                Error::Process {
                    command: "c".into(),
                    code: Some(1),
                    stderr: "e".into(),
                },
                502,
                "process",
            ),
            (Error::Io(std::io::Error::other("x")), 500, "io"),
        ];
        for (e, status, kind) in cases {
            let a = ApiError::from(e);
            assert_eq!(a.status.as_u16(), status);
            assert_eq!(a.kind, kind);
            assert!(a.hint.is_some());
        }
    }

    #[tokio::test]
    async fn body_has_request_id() {
        let b = REQUEST_ID
            .scope("rid-1".into(), async { ApiError::not_found("gone").body() })
            .await;
        assert_eq!(b["request_id"], "rid-1");
        assert_eq!(b["error"]["kind"], "not_found");
        assert!(b["error"].get("hint").is_none());
        assert!(ApiError::not_found("x").body()["request_id"].is_null());
    }
}
