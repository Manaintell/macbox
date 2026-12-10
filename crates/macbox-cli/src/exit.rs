//! Exit codes and user-facing error hints.

use std::process::ExitCode;

use macbox_core::Error;

/// Success.
pub const OK: u8 = 0;
/// Any failure not covered below.
pub const ERROR: u8 = 1;
/// Command-line usage error (clap uses this code too).
pub const USAGE: u8 = 2;
/// The selected backend cannot perform the operation.
pub const UNSUPPORTED: u8 = 3;
/// A required external tool is not installed.
pub const TOOL_MISSING: u8 = 4;

/// The first [`macbox_core::Error`] in an error chain, if any.
pub fn core_error(err: &anyhow::Error) -> Option<&Error> {
    err.chain().find_map(|e| e.downcast_ref::<Error>())
}

/// Stable machine-readable error kind.
pub fn kind(err: &anyhow::Error) -> &'static str {
    match core_error(err) {
        Some(Error::ToolMissing { .. }) => "tool_missing",
        Some(Error::Process { .. }) => "process",
        Some(Error::Timeout(..)) => "timeout",
        Some(Error::Config(_)) => "config",
        Some(Error::Protocol(_)) => "protocol",
        Some(Error::Unsupported { .. }) => "unsupported",
        Some(Error::NotFound(_)) => "not_found",
        Some(Error::Io(_)) => "io",
        Some(Error::Json(_)) => "json",
        None => "error",
    }
}

/// Process exit code for an error.
pub fn code(err: &anyhow::Error) -> u8 {
    match core_error(err) {
        Some(Error::Unsupported { .. }) => UNSUPPORTED,
        Some(Error::ToolMissing { .. }) => TOOL_MISSING,
        _ => ERROR,
    }
}

/// A short "what to try next" for an error.
pub fn hint(err: &anyhow::Error) -> &'static str {
    match core_error(err) {
        Some(Error::ToolMissing { .. }) => {
            "run `macbox doctor` to see every missing tool and how to install it"
        }
        Some(Error::Unsupported { .. }) => {
            "this backend cannot do that; try another --backend (vphone | sim | sim-ssh | electron | darling | machost)"
        }
        Some(Error::Config(_)) => "check macbox.toml (`macbox config show`, `macbox config init`)",
        Some(Error::Timeout(..)) => {
            "is the device up? check `macbox status`, then retry or raise the timeout"
        }
        Some(Error::Protocol(_)) => {
            "is the device booted and its agent reachable? try `macbox status` / `macbox boot`"
        }
        Some(Error::NotFound(_)) => "check the path, bundle id or element text",
        Some(Error::Process { .. }) => "re-run with -v (or -vv) for the full command log",
        Some(Error::Io(_)) | Some(Error::Json(_)) | None => "re-run with -v for more detail",
    }
}

/// Convert a raw code to [`ExitCode`].
pub fn exit(code: u8) -> ExitCode {
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn any(e: Error) -> anyhow::Error {
        anyhow::Error::new(e)
    }

    #[test]
    fn codes_per_variant() {
        assert_eq!(code(&any(Error::unsupported("sim", "tap"))), UNSUPPORTED);
        assert_eq!(
            code(&any(Error::tool_missing("xtool", "install"))),
            TOOL_MISSING
        );
        assert_eq!(code(&any(Error::Config("x".into()))), ERROR);
        assert_eq!(code(&any(Error::protocol("x"))), ERROR);
        assert_eq!(
            code(&any(Error::Timeout(Duration::from_secs(1), "x".into()))),
            ERROR
        );
        assert_eq!(code(&any(Error::NotFound("x".into()))), ERROR);
        assert_eq!(
            code(&any(Error::Process {
                command: "c".into(),
                code: Some(1),
                stderr: String::new()
            })),
            ERROR
        );
        assert_eq!(code(&any(Error::Io(std::io::Error::other("x")))), ERROR);
        assert_eq!(code(&anyhow::anyhow!("plain")), ERROR);
    }

    #[test]
    fn code_survives_context() {
        let e = any(Error::unsupported("sim", "tap")).context("tapping");
        assert_eq!(code(&e), UNSUPPORTED);
        assert_eq!(kind(&e), "unsupported");
    }

    #[test]
    fn hints_and_kinds_are_nonempty() {
        let errs = [
            any(Error::unsupported("b", "o")),
            any(Error::tool_missing("t", "h")),
            any(Error::Config("c".into())),
            any(Error::protocol("p")),
            any(Error::Timeout(Duration::from_secs(1), "t".into())),
            any(Error::NotFound("n".into())),
            any(Error::Process {
                command: "c".into(),
                code: None,
                stderr: String::new(),
            }),
            anyhow::anyhow!("x"),
        ];
        for e in &errs {
            assert!(!hint(e).is_empty());
            assert!(!kind(e).is_empty());
        }
        assert!(hint(&errs[1]).contains("doctor"));
        assert_eq!(kind(&errs[0]), "unsupported");
        assert_eq!(kind(&errs[7]), "error");
    }
}
