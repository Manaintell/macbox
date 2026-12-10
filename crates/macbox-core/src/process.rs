//! Helpers for running external tools with timeouts and useful errors.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Output;
use std::time::Duration;

use tokio::process::{Child, Command};

use crate::{Error, Result};

/// Locate a tool on PATH, or return [`Error::ToolMissing`] with an install hint.
pub fn require_tool(tool: &str, hint: &str) -> Result<PathBuf> {
    which::which(tool).map_err(|_| Error::tool_missing(tool, hint))
}

/// Is `tool` on PATH?
pub fn has_tool(tool: &str) -> bool {
    which::which(tool).is_ok()
}

/// Render a command for error messages / logs.
pub fn describe(cmd: &Command) -> String {
    let std = cmd.as_std();
    let mut s = std.get_program().to_string_lossy().into_owned();
    for a in std.get_args() {
        s.push(' ');
        s.push_str(&shell_quote(a));
    }
    s
}

fn shell_quote(a: &OsStr) -> String {
    let a = a.to_string_lossy();
    if !a.is_empty()
        && a.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:,@%+".contains(c))
    {
        a.into_owned()
    } else {
        format!("'{}'", a.replace('\'', r"'\''"))
    }
}

/// How long [`spawn`] keeps retrying while the executable is busy.
const BUSY_RETRY_FOR: Duration = Duration::from_secs(2);

/// Spawn `cmd`, retrying for a short while if the executable is busy (`ETXTBSY`).
///
/// Linux refuses to exec a file that any process holds open for writing. A file this process
/// has just written (a generated launcher script, a freshly built binary) can still be open in
/// a child that another thread forked before the write was closed and that has not exec'd yet
/// (the descriptor is close-on-exec, so this window is short). The failure is transient, so it
/// is retried; every other error is returned at once.
pub async fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    let deadline = tokio::time::Instant::now() + BUSY_RETRY_FOR;
    loop {
        match cmd.spawn() {
            Err(e)
                if e.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && tokio::time::Instant::now() < deadline =>
            {
                tracing::debug!(command = %describe(cmd), "executable busy (ETXTBSY); retrying spawn");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            r => return r,
        }
    }
}

/// Run a command to completion with a timeout; error on non-zero exit.
///
/// stdout/stderr are captured. The child is killed if the timeout elapses.
pub async fn run(mut cmd: Command, timeout: Duration) -> Result<Output> {
    let desc = describe(&cmd);
    tracing::debug!(command = %desc, "running");
    cmd.kill_on_drop(true);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let fut = async {
        let child = spawn(&mut cmd).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                let prog = cmd.as_std().get_program().to_string_lossy().into_owned();
                Error::tool_missing(prog, "install it or add it to PATH")
            } else {
                Error::Io(e)
            }
        })?;
        child.wait_with_output().await.map_err(Error::Io)
    };
    let out = match tokio::time::timeout(timeout, fut).await {
        Ok(r) => r?,
        Err(_) => return Err(Error::Timeout(timeout, desc)),
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stderr = if stderr.trim().is_empty() {
            String::from_utf8_lossy(&out.stdout)
        } else {
            stderr
        };
        return Err(Error::Process {
            command: desc,
            code: out.status.code(),
            stderr: truncate(stderr.trim(), 4000),
        });
    }
    Ok(out)
}

/// Like [`run`] but returns trimmed stdout as a String.
pub async fn run_stdout(cmd: Command, timeout: Duration) -> Result<String> {
    let out = run(cmd, timeout).await?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… [truncated]", &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn run_ok_and_fail() {
        let mut c = Command::new("sh");
        c.args(["-c", "echo hi"]);
        assert_eq!(run_stdout(c, Duration::from_secs(5)).await.unwrap(), "hi");

        let mut c = Command::new("sh");
        c.args(["-c", "echo boom >&2; exit 3"]);
        match run(c, Duration::from_secs(5)).await {
            Err(Error::Process { code, stderr, .. }) => {
                assert_eq!(code, Some(3));
                assert_eq!(stderr, "boom");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[tokio::test]
    async fn run_timeout() {
        let mut c = Command::new("sleep");
        c.arg("5");
        assert!(matches!(
            run(c, Duration::from_millis(100)).await,
            Err(Error::Timeout(..))
        ));
    }

    #[tokio::test]
    async fn missing_tool() {
        let c = Command::new("definitely-not-a-real-tool-xyz");
        assert!(matches!(
            run(c, Duration::from_secs(1)).await,
            Err(Error::ToolMissing { .. })
        ));
        assert!(require_tool("definitely-not-a-real-tool-xyz", "hint").is_err());
    }

    #[test]
    fn quoting() {
        let mut c = Command::new("echo");
        c.args(["a b", "plain", "it's"]);
        assert_eq!(describe(&c), r"echo 'a b' plain 'it'\''s'");
    }
}
