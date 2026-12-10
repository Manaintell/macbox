//! Command execution abstraction: run argv locally ([`LocalRunner`]) or on a remote Mac over
//! SSH ([`SshRunner`]). Tests use [`crate::mock::MockRunner`].

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use macbox_core::{Error, RemoteConfig, Result};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Captured result of a finished command. A non-zero exit is *data*, not an error, so callers
/// can inspect stderr (e.g. to tolerate "already booted").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandOutput {
    /// Exit code; `None` if the process was killed by a signal.
    pub code: Option<i32>,
    /// Captured standard output.
    pub stdout: Vec<u8>,
    /// Captured standard error.
    pub stderr: Vec<u8>,
}

impl CommandOutput {
    /// A successful output with the given stdout.
    pub fn ok(stdout: impl Into<Vec<u8>>) -> Self {
        CommandOutput {
            code: Some(0),
            stdout: stdout.into(),
            stderr: Vec::new(),
        }
    }

    /// A failed output with the given exit code and stderr.
    pub fn fail(code: i32, stderr: impl Into<Vec<u8>>) -> Self {
        CommandOutput {
            code: Some(code),
            stdout: Vec::new(),
            stderr: stderr.into(),
        }
    }

    /// Did the command exit with status 0?
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    /// stdout decoded as (lossy) UTF-8.
    pub fn stdout_str(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// stderr decoded as (lossy) UTF-8.
    pub fn stderr_str(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }

    /// Convert a non-zero exit into [`Error::Process`].
    pub fn check(self, argv: &[String]) -> Result<Self> {
        if self.success() {
            return Ok(self);
        }
        let stderr = self.stderr_str();
        let msg = if stderr.trim().is_empty() {
            self.stdout_str()
        } else {
            stderr
        };
        Err(Error::Process {
            command: join_quoted(argv),
            code: self.code,
            stderr: truncate(msg.trim(), 4000),
        })
    }
}

/// Runs commands somewhere that has `xcrun simctl` (this Mac or a remote one).
#[async_trait]
pub trait CommandRunner: Send + Sync {
    /// Run `argv` (no shell interpretation on the target) to completion, feeding `stdin` if
    /// given. Returns `Err` only if the command could not be started or timed out; a non-zero
    /// exit is reported in [`CommandOutput::code`].
    async fn run(
        &self,
        argv: &[String],
        stdin: Option<Vec<u8>>,
        timeout: Duration,
    ) -> Result<CommandOutput>;

    /// Copy a local file or directory to `remote` (the full destination path, which is
    /// replaced if it exists). Parent directories are created.
    async fn upload(&self, local: &Path, remote: &str) -> Result<()>;

    /// True if the target sees the local filesystem (no upload needed for local paths).
    fn shares_filesystem(&self) -> bool {
        false
    }
}

/// Timeout used for uploads.
pub const UPLOAD_TIMEOUT: Duration = Duration::from_secs(600);

// ---------------------------------------------------------------------------------------------
// Local

/// Runs commands on this machine (macbox itself running on a Mac with Xcode).
#[derive(Debug, Clone, Default)]
pub struct LocalRunner;

#[async_trait]
impl CommandRunner for LocalRunner {
    async fn run(
        &self,
        argv: &[String],
        stdin: Option<Vec<u8>>,
        timeout: Duration,
    ) -> Result<CommandOutput> {
        let (prog, args) = argv
            .split_first()
            .ok_or_else(|| Error::Config("empty argv".into()))?;
        let mut cmd = Command::new(prog);
        cmd.args(args);
        exec(cmd, stdin, timeout, &join_quoted(argv)).await
    }

    async fn upload(&self, local: &Path, remote: &str) -> Result<()> {
        guard_remote_path(remote)?;
        let dest = PathBuf::from(remote);
        if dest == local {
            return Ok(());
        }
        let argv: Vec<String> = vec!["rm".into(), "-rf".into(), remote.into()];
        self.run(&argv, None, UPLOAD_TIMEOUT).await?.check(&argv)?;
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let argv: Vec<String> = vec![
            "cp".into(),
            "-R".into(),
            local.to_string_lossy().into_owned(),
            remote.into(),
        ];
        self.run(&argv, None, UPLOAD_TIMEOUT).await?.check(&argv)?;
        Ok(())
    }

    fn shares_filesystem(&self) -> bool {
        true
    }
}

// ---------------------------------------------------------------------------------------------
// SSH

/// Runs commands on a remote Mac via the OpenSSH client:
/// `ssh -o BatchMode=yes -o ConnectTimeout=20 -p <port> [-i <identity>] <host> -- '<quoted argv>'`.
///
/// The remote command is a single shell-quoted string (ssh always passes the command through
/// the remote login shell, which is zsh on modern macOS), see [`shell_quote`].
#[derive(Debug, Clone)]
pub struct SshRunner {
    /// The ssh executable plus any leading arguments (normally just `["ssh"]`).
    program: Vec<String>,
    host: String,
    port: u16,
    identity_file: Option<PathBuf>,
}

impl SshRunner {
    /// Build from [`RemoteConfig`]. Errors if `host` is unset or looks like an option.
    pub fn new(cfg: &RemoteConfig) -> Result<Self> {
        let host = cfg
            .host
            .clone()
            .filter(|h| !h.trim().is_empty())
            .ok_or_else(|| {
                Error::Config("remote.host is not set (expected user@host or an ssh alias)".into())
            })?;
        if host.starts_with('-') {
            return Err(Error::Config(format!(
                "remote.host '{host}' must not start with '-'"
            )));
        }
        Ok(SshRunner {
            program: vec!["ssh".into()],
            host,
            port: cfg.port,
            identity_file: cfg.identity_file.clone(),
        })
    }

    /// Use a different ssh executable (tests use a fake that runs the command locally).
    pub fn with_program(mut self, program: impl Into<PathBuf>) -> Self {
        self.program = vec![program.into().to_string_lossy().into_owned()];
        self
    }

    /// Like [`with_program`](Self::with_program) but with leading arguments, e.g.
    /// `["sh", "/path/fake-ssh.sh"]`. Intended for tests.
    pub fn with_program_argv(mut self, argv: Vec<String>) -> Self {
        if !argv.is_empty() {
            self.program = argv;
        }
        self
    }

    /// The full local argv that runs `remote_argv` on the remote host.
    pub fn ssh_argv(&self, remote_argv: &[String]) -> Vec<String> {
        self.ssh_argv_raw(&join_quoted(remote_argv))
    }

    /// The full local argv that runs an already-quoted remote shell command string.
    fn ssh_argv_raw(&self, remote_cmd: &str) -> Vec<String> {
        let mut v: Vec<String> = self.program.clone();
        v.extend([
            "-o".into(),
            "BatchMode=yes".into(),
            "-o".into(),
            "ConnectTimeout=20".into(),
            "-p".into(),
            self.port.to_string(),
        ]);
        if let Some(id) = &self.identity_file {
            v.push("-i".into());
            v.push(id.to_string_lossy().into_owned());
        }
        v.push(self.host.clone());
        v.push("--".into());
        v.push(remote_cmd.to_string());
        v
    }

    fn command(&self, remote_cmd: &str) -> Command {
        let argv = self.ssh_argv_raw(remote_cmd);
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..]);
        cmd
    }
}

#[async_trait]
impl CommandRunner for SshRunner {
    async fn run(
        &self,
        argv: &[String],
        stdin: Option<Vec<u8>>,
        timeout: Duration,
    ) -> Result<CommandOutput> {
        if argv.is_empty() {
            return Err(Error::Config("empty argv".into()));
        }
        let remote_cmd = join_quoted(argv);
        let desc = format!("ssh {} -- {}", self.host, remote_cmd);
        exec(self.command(&remote_cmd), stdin, timeout, &desc).await
    }

    async fn upload(&self, local: &Path, remote: &str) -> Result<()> {
        guard_remote_path(remote)?;
        let meta = tokio::fs::metadata(local).await?;
        let q = shell_quote(remote);
        let desc = format!("upload {} -> {}:{}", local.display(), self.host, remote);
        if meta.is_dir() {
            // Stream `tar -C <local> -cf - .` into `ssh host 'rm -rf R && mkdir -p R && tar -xf - -C R'`.
            let remote_cmd = format!("rm -rf {q} && mkdir -p {q} && tar -xf - -C {q}");
            let mut tar = Command::new("tar");
            tar.arg("-C").arg(local).args(["-cf", "-", "."]);
            // Keep macOS bsdtar from adding AppleDouble `._*` files.
            tar.env("COPYFILE_DISABLE", "1");
            tar.stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            let mut tar_child = tar.spawn().map_err(|e| spawn_error(e, "tar"))?;
            let tar_out = tar_child
                .stdout
                .take()
                .ok_or_else(|| Error::protocol("tar stdout unavailable"))?;
            let tar_stdio: Stdio = tar_out.try_into().map_err(Error::Io)?;
            let mut ssh = self.command(&remote_cmd);
            ssh.stdin(tar_stdio);
            let ssh_fut = exec_with_stdio(ssh, &desc);
            let both = async {
                let (ssh_res, tar_res) = tokio::join!(ssh_fut, tar_child.wait_with_output());
                (ssh_res, tar_res)
            };
            let (ssh_res, tar_res) = tokio::time::timeout(UPLOAD_TIMEOUT, both)
                .await
                .map_err(|_| Error::Timeout(UPLOAD_TIMEOUT, desc.clone()))?;
            // Check the remote side first: if ssh / the remote command fails early, tar usually
            // dies of a broken pipe and its error would hide the real cause.
            let ssh_out = ssh_res?;
            let tar_out = tar_res?;
            let tar_stderr = String::from_utf8_lossy(&tar_out.stderr).trim().to_string();
            if !ssh_out.success() {
                let mut err = ssh_out.check(std::slice::from_ref(&desc)).err();
                if let (Some(Error::Process { stderr, .. }), false) =
                    (&mut err, tar_stderr.is_empty())
                {
                    stderr.push_str(&format!(" (local tar: {})", truncate(&tar_stderr, 500)));
                }
                return Err(err.unwrap_or_else(|| Error::protocol(format!("{desc} failed"))));
            }
            if !tar_out.status.success() {
                return Err(Error::Process {
                    command: format!("tar -C {} -cf - .", local.display()),
                    code: tar_out.status.code(),
                    stderr: truncate(&tar_stderr, 4000),
                });
            }
        } else {
            // Stream the file into `ssh host 'mkdir -p "$(dirname R)" && cat > R'`.
            let parent = Path::new(remote)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mkdir = if parent.is_empty() {
                String::new()
            } else {
                format!("mkdir -p {} && ", shell_quote(&parent))
            };
            let remote_cmd = format!("{mkdir}rm -rf {q} && cat > {q}");
            let file = tokio::fs::File::open(local).await?.into_std().await;
            let mut ssh = self.command(&remote_cmd);
            ssh.stdin(Stdio::from(file));
            let out = tokio::time::timeout(UPLOAD_TIMEOUT, exec_with_stdio(ssh, &desc))
                .await
                .map_err(|_| Error::Timeout(UPLOAD_TIMEOUT, desc.clone()))??;
            out.check(&[desc])?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Helpers

/// Quote one argument for a POSIX shell (and zsh). Arguments made only of
/// `[A-Za-z0-9_./:,@%+-]` are left bare; everything else is single-quoted with embedded `'`
/// written as `'\''`. `=` and `~` are always quoted (zsh expands a leading `=cmd` / `~`).
pub fn shell_quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./:,@%+-".contains(c))
    {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

/// Shell-quote each argument and join with spaces.
pub fn join_quoted(argv: &[String]) -> String {
    argv.iter()
        .map(|a| shell_quote(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Refuse obviously dangerous destinations for `rm -rf`-then-replace uploads.
fn guard_remote_path(remote: &str) -> Result<()> {
    let trimmed = remote.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "~" || trimmed == "." || trimmed == ".." {
        return Err(Error::Config(format!(
            "refusing to upload to unsafe remote path '{remote}'"
        )));
    }
    Ok(())
}

fn spawn_error(e: std::io::Error, prog: &str) -> Error {
    if e.kind() == std::io::ErrorKind::NotFound {
        Error::tool_missing(prog, "install it or add it to PATH")
    } else {
        Error::Io(e)
    }
}

/// Run `cmd` with optional stdin bytes, capturing output, killing it on timeout.
async fn exec(
    mut cmd: Command,
    stdin: Option<Vec<u8>>,
    timeout: Duration,
    desc: &str,
) -> Result<CommandOutput> {
    tracing::debug!(command = %desc, "running");
    let prog = cmd.as_std().get_program().to_string_lossy().into_owned();
    cmd.kill_on_drop(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let fut = async {
        let mut child = cmd.spawn().map_err(|e| spawn_error(e, &prog))?;
        if let (Some(data), Some(mut pipe)) = (stdin, child.stdin.take()) {
            // Write concurrently with output collection to avoid pipe deadlocks.
            tokio::spawn(async move {
                let _ = pipe.write_all(&data).await;
                let _ = pipe.shutdown().await;
            });
        }
        let out = child.wait_with_output().await?;
        Ok::<_, Error>(CommandOutput {
            code: out.status.code(),
            stdout: out.stdout,
            stderr: out.stderr,
        })
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| Error::Timeout(timeout, desc.to_string()))?
}

/// Run `cmd` whose stdin is already configured, capturing output (no timeout; caller wraps).
async fn exec_with_stdio(mut cmd: Command, desc: &str) -> Result<CommandOutput> {
    tracing::debug!(command = %desc, "running");
    let prog = cmd.as_std().get_program().to_string_lossy().into_owned();
    cmd.kill_on_drop(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = cmd.spawn().map_err(|e| spawn_error(e, &prog))?;
    let out = child.wait_with_output().await?;
    Ok(CommandOutput {
        code: out.status.code(),
        stdout: out.stdout,
        stderr: out.stderr,
    })
}

pub(crate) fn truncate(s: &str, max: usize) -> String {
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

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    const NASTY: &[&str] = &[
        "plain",
        "a b",
        "it's",
        "say \"hi\"",
        "$HOME",
        "`id`",
        "$(id)",
        "*",
        "~",
        "~/x",
        "=ls",
        "a=b",
        "",
        "line1\nline2",
        "back\\slash",
        "semi;colon && x || y | z > f < g",
        "process == \"My App\"",
        "-flag",
        "!bang",
        "#hash",
        "{a,b}",
        "tab\there",
    ];

    #[test]
    fn quoting_rules() {
        assert_eq!(shell_quote("plain"), "plain");
        assert_eq!(shell_quote("/tmp/x-1.app"), "/tmp/x-1.app");
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote("=ls"), "'=ls'");
        assert_eq!(shell_quote("~"), "'~'");
        assert_eq!(
            join_quoted(&s(&["xcrun", "simctl", "boot", "A B"])),
            "xcrun simctl boot 'A B'"
        );
    }

    /// Round-trip nasty arguments through real `sh -c` (and `zsh -c` when present): the shell
    /// must reconstruct exactly the original argv.
    #[tokio::test]
    async fn quoting_roundtrip_real_shells() {
        let args = s(NASTY);
        for shell in ["sh", "zsh", "bash"] {
            if !macbox_core::process::has_tool(shell) {
                continue;
            }
            // printf '%s\0' prints each argument NUL-terminated.
            let mut argv = s(&["printf", "%s\\0"]);
            argv.extend(args.iter().cloned());
            let cmd = join_quoted(&argv);
            let out = LocalRunner
                .run(&s(&[shell, "-c", &cmd]), None, Duration::from_secs(10))
                .await
                .unwrap()
                .check(&[])
                .unwrap();
            let got: Vec<String> = out
                .stdout
                .split(|b| *b == 0)
                .map(|p| String::from_utf8_lossy(p).into_owned())
                .collect::<Vec<_>>();
            assert_eq!(&got[..got.len() - 1], &args[..], "shell {shell}");
        }
    }

    #[test]
    fn ssh_argv_shape() {
        let cfg = RemoteConfig {
            host: Some("me@mac.local".into()),
            port: 2222,
            identity_file: Some("/keys/id ed".into()),
            ..Default::default()
        };
        let r = SshRunner::new(&cfg).unwrap();
        let argv = r.ssh_argv(&s(&["xcrun", "simctl", "launch", "UDID", "com.x.y"]));
        assert_eq!(
            argv,
            s(&[
                "ssh",
                "-o",
                "BatchMode=yes",
                "-o",
                "ConnectTimeout=20",
                "-p",
                "2222",
                "-i",
                "/keys/id ed",
                "me@mac.local",
                "--",
                "xcrun simctl launch UDID com.x.y",
            ])
        );
        let no_id = SshRunner::new(&RemoteConfig {
            host: Some("alias".into()),
            ..Default::default()
        })
        .unwrap();
        let argv = no_id.ssh_argv(&s(&["echo", "a b"]));
        assert_eq!(argv[5..], s(&["-p", "22", "alias", "--", "echo 'a b'"])[..]);
    }

    #[test]
    fn ssh_config_validation() {
        assert!(matches!(
            SshRunner::new(&RemoteConfig::default()),
            Err(Error::Config(_))
        ));
        assert!(matches!(
            SshRunner::new(&RemoteConfig {
                host: Some("-oProxyCommand=x".into()),
                ..Default::default()
            }),
            Err(Error::Config(_))
        ));
        assert!(guard_remote_path("/").is_err());
        assert!(guard_remote_path("").is_err());
        assert!(guard_remote_path("/tmp/macbox/a.app").is_ok());
    }

    #[tokio::test]
    async fn local_run_stdin_exit_timeout_missing() {
        let out = LocalRunner
            .run(
                &s(&["cat"]),
                Some(b"hello".to_vec()),
                Duration::from_secs(5),
            )
            .await
            .unwrap();
        assert_eq!(out.stdout, b"hello");
        let out = LocalRunner
            .run(
                &s(&["sh", "-c", "echo boom >&2; exit 3"]),
                None,
                Duration::from_secs(5),
            )
            .await
            .unwrap();
        assert_eq!(out.code, Some(3));
        match out.check(&s(&["x"])) {
            Err(Error::Process { code, stderr, .. }) => {
                assert_eq!(code, Some(3));
                assert_eq!(stderr, "boom");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(
            LocalRunner
                .run(&s(&["sleep", "5"]), None, Duration::from_millis(100))
                .await,
            Err(Error::Timeout(..))
        ));
        assert!(matches!(
            LocalRunner
                .run(
                    &s(&["definitely-not-a-tool-xyz"]),
                    None,
                    Duration::from_secs(1)
                )
                .await,
            Err(Error::ToolMissing { .. })
        ));
        assert!(LocalRunner
            .run(&[], None, Duration::from_secs(1))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn local_upload_copies_dir() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("My App.app");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("sub/f.txt"), "x").unwrap();
        let dest = dir.path().join("out/My App.app");
        LocalRunner
            .upload(&src, dest.to_str().unwrap())
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("sub/f.txt")).unwrap(),
            "x"
        );
        // Re-upload replaces.
        LocalRunner
            .upload(&src, dest.to_str().unwrap())
            .await
            .unwrap();
        assert!(!dest.join("My App.app").exists());
    }

    /// A fake `ssh` that checks the option layout and runs the remote command string locally
    /// through `sh -c`, exactly as sshd hands it to the login shell.
    fn fake_ssh(dir: &Path) -> RemoteConfig {
        let script = dir.join("fake-ssh.sh");
        std::fs::write(
            &script,
            r#"#!/bin/sh
[ "$1" = "-o" ] && [ "$2" = "BatchMode=yes" ] || { echo "bad args: $*" >&2; exit 254; }
while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do shift; done
[ "$1" = "--" ] || { echo "no --" >&2; exit 254; }
shift
[ "$#" -eq 1 ] || { echo "expected one command string, got $#" >&2; exit 254; }
exec sh -c "$1"
"#,
        )
        .unwrap();
        RemoteConfig {
            host: Some("fake@host".into()),
            ..Default::default()
        }
    }

    fn fake_runner(dir: &Path) -> SshRunner {
        let cfg = fake_ssh(dir);
        // Run as `sh <script>` rather than exec'ing a freshly written file (avoids ETXTBSY
        // races with parallel tests on Linux).
        let script = dir.join("fake-ssh.sh").to_string_lossy().into_owned();
        SshRunner::new(&cfg)
            .unwrap()
            .with_program_argv(vec!["sh".into(), script])
    }

    #[tokio::test]
    async fn ssh_run_roundtrip_via_fake_ssh() {
        let dir = tempfile::tempdir().unwrap();
        let r = fake_runner(dir.path());
        let mut argv = s(&["printf", "%s\\0"]);
        argv.extend(s(NASTY));
        let out = r
            .run(&argv, None, Duration::from_secs(10))
            .await
            .unwrap()
            .check(&argv)
            .unwrap();
        let got: Vec<String> = out
            .stdout
            .split(|b| *b == 0)
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect();
        assert_eq!(&got[..got.len() - 1], NASTY);
        let out = r
            .run(
                &s(&["cat"]),
                Some(b"via stdin".to_vec()),
                Duration::from_secs(10),
            )
            .await
            .unwrap();
        assert_eq!(out.stdout, b"via stdin");
    }

    #[tokio::test]
    async fn ssh_upload_file_and_dir_via_fake_ssh() {
        let dir = tempfile::tempdir().unwrap();
        let r = fake_runner(dir.path());
        // File.
        let f = dir.path().join("a.ipa");
        std::fs::write(&f, b"PK\x03\x04data").unwrap();
        let remote_root = dir.path().join("remote dir");
        let dest = remote_root.join("x/a.ipa");
        r.upload(&f, dest.to_str().unwrap()).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"PK\x03\x04data");
        // Directory (tar streamed).
        let app = dir.path().join("It's.app");
        std::fs::create_dir_all(app.join("Frameworks")).unwrap();
        std::fs::write(app.join("Info.plist"), "plist").unwrap();
        std::fs::write(app.join("Frameworks/lib.dylib"), "dylib").unwrap();
        let dest = remote_root.join("It's.app");
        std::fs::create_dir_all(dest.join("stale")).unwrap();
        r.upload(&app, dest.to_str().unwrap()).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("Info.plist")).unwrap(),
            "plist"
        );
        assert_eq!(
            std::fs::read_to_string(dest.join("Frameworks/lib.dylib")).unwrap(),
            "dylib"
        );
        assert!(!dest.join("stale").exists(), "destination is replaced");
        let names: Vec<_> = std::fs::read_dir(&dest)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(
            names.iter().all(|n| !n.to_string_lossy().starts_with("._")),
            "{names:?}"
        );
    }

    #[tokio::test]
    async fn ssh_upload_failure_surfaces() {
        let dir = tempfile::tempdir().unwrap();
        let r = fake_runner(dir.path());
        let f = dir.path().join("f");
        std::fs::write(&f, "x").unwrap();
        // Parent is a regular file, so mkdir -p fails.
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        let dest = blocker.join("sub/f");
        assert!(matches!(
            r.upload(&f, dest.to_str().unwrap()).await,
            Err(Error::Process { .. })
        ));

        // Directory larger than a pipe buffer: the remote failure (not tar's broken pipe)
        // must be reported.
        let app = dir.path().join("Big.app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("blob"), vec![7u8; 1 << 20]).unwrap();
        let dest = blocker.join("Big.app");
        match r.upload(&app, dest.to_str().unwrap()).await {
            Err(Error::Process {
                command, stderr, ..
            }) => {
                assert!(command.contains("upload"), "{command}");
                assert!(
                    stderr.to_lowercase().contains("not a directory") || stderr.contains("exists"),
                    "{stderr}"
                );
            }
            other => panic!("{other:?}"),
        }
    }
}
