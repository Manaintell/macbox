//! Process execution behind a trait so the backend can be unit-tested with a fake.
//!
//! Defensive design: the first `darling shell ...` with no container running starts the
//! long-lived `darlingserver` daemon. Darling's launcher does that with `fork()` + `execl()` and
//! no `dup2`/`setsid` (`spawnInitProcess()` in `src/startup/darling.c` of darlinghq/darling
//! v0.1.20260608, lines 780-820), so the daemon inherits the caller's stdout/stderr. Measured in
//! E2B (2026-12-10): with `darling shell echo hi | cat`, the launcher exited, but darlingserver
//! (re-parented to pid 1, still in the caller's session) kept `fd/1` on the same pipe `cat` read,
//! so `cat` saw EOF only after `darling shutdown`. Any caller that waits for pipe EOF therefore
//! hangs until the container stops. The backend warms Darling with null stdio (see
//! [`crate::DarlingBackend`]), and [`SystemRunner::run`] additionally waits for the *process
//! exit* (not pipe EOF) and then drains the pipes for a short grace period only, so a daemon
//! holding a pipe can never hang it.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use macbox_core::{Error, Result};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

use crate::logs::LogBuffer;

/// How long [`SystemRunner::run`] keeps reading stdout/stderr after the process exited.
pub const DRAIN_GRACE: Duration = Duration::from_millis(400);

/// Result of a finished command. A non-zero exit is data, not an error.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandOutput {
    /// Exit code; `None` if killed by a signal.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl CommandOutput {
    /// Successful output with `stdout`.
    pub fn ok(stdout: impl Into<Vec<u8>>) -> Self {
        CommandOutput {
            code: Some(0),
            stdout: stdout.into(),
            stderr: Vec::new(),
        }
    }

    /// Failed output with `code` and `stderr`.
    pub fn fail(code: i32, stderr: impl Into<Vec<u8>>) -> Self {
        CommandOutput {
            code: Some(code),
            stdout: Vec::new(),
            stderr: stderr.into(),
        }
    }

    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    /// Turn a non-zero exit into [`Error::Process`].
    pub fn check(self, argv: &[String]) -> Result<Self> {
        if self.success() {
            return Ok(self);
        }
        let err = String::from_utf8_lossy(&self.stderr);
        let msg = if err.trim().is_empty() {
            String::from_utf8_lossy(&self.stdout)
        } else {
            err
        };
        let mut msg = msg.trim().to_string();
        if msg.len() > 4000 {
            let mut end = 4000;
            while !msg.is_char_boundary(end) {
                end -= 1;
            }
            msg.truncate(end);
            msg.push_str("… [truncated]");
        }
        Err(Error::Process {
            command: argv.join(" "),
            code: self.code,
            stderr: msg,
        })
    }
}

/// What to start with [`ProcessRunner::spawn`].
#[derive(Debug, Clone, Default)]
pub struct SpawnSpec {
    pub argv: Vec<String>,
    /// Extra environment variables (added to the inherited environment).
    pub env: Vec<(String, String)>,
    /// Capture stdout/stderr lines into this buffer under this process name. `None` => discard.
    pub logs: Option<(Arc<LogBuffer>, String)>,
}

/// A long-running child (Xvfb, an app under `darling shell`).
#[async_trait]
pub trait RunningProcess: Send + Sync {
    /// OS pid (also the process-group id: children are started in their own group).
    fn pid(&self) -> Option<u32>;
    /// Has the process exited? Returns its code (None if killed by a signal).
    fn try_exit(&mut self) -> Option<Option<i32>>;
    /// SIGTERM the process group, wait up to `grace`, then SIGKILL it.
    async fn terminate(&mut self, grace: Duration);
}

/// Executes external programs. [`SystemRunner`] is the real one.
#[async_trait]
pub trait ProcessRunner: Send + Sync {
    /// Run `argv` to completion (stdin = /dev/null), with extra `env`.
    /// `Err` only if it could not start ([`Error::ToolMissing`]) or timed out.
    async fn run(
        &self,
        argv: &[String],
        env: &[(String, String)],
        timeout: Duration,
    ) -> Result<CommandOutput>;

    /// Start a long-running process in its own process group (stdin = /dev/null).
    fn spawn(&self, spec: SpawnSpec) -> Result<Box<dyn RunningProcess>>;

    /// Start a process that outlives the caller: new session (`setsid`), stdin `/dev/null`,
    /// stdout and stderr appended to `log` (or `/dev/null`), never killed on drop. Returns its pid.
    /// Used for detached sessions ([`crate::DarlingConfig::state_dir`]).
    fn spawn_detached(
        &self,
        argv: &[String],
        env: &[(String, String)],
        log: Option<&Path>,
    ) -> Result<u32>;

    /// Is `pid` alive with `needle` in its command line? (see [`crate::session::pid_alive`]).
    fn is_alive(&self, pid: u32, needle: &str) -> bool {
        crate::session::pid_alive(pid, needle)
    }

    /// Start time of `pid` (see [`crate::session::pid_start_time`]); with the pid it identifies a
    /// process across pid reuse. `None` if the process does not exist or it cannot be read.
    fn start_time(&self, pid: u32) -> Option<u64> {
        crate::session::pid_start_time(pid)
    }

    /// Send `sig` to `pid` (its process group first, see [`kill_group`]).
    fn signal(&self, pid: u32, sig: libc::c_int) {
        kill_group(Some(pid), sig);
    }

    /// Send `sig` to exactly `pid` (no process group). `false` if it failed (e.g. `EPERM`).
    fn kill_pid(&self, pid: u32, sig: libc::c_int) -> bool {
        let Ok(p) = i32::try_from(pid) else {
            return false;
        };
        if p <= 1 {
            return false;
        }
        // SAFETY: kill(2) takes plain integers.
        unsafe { libc::kill(p, sig) == 0 }
    }

    /// Host pid of the app that is pid `inner` inside Darling (see
    /// [`crate::session::host_pid_for_inner`]); lets `terminate` signal it without a
    /// `darling shell /bin/kill` round trip.
    fn host_pid_of_inner(&self, inner: u32, needle: &str) -> Option<u32> {
        crate::session::host_pid_for_inner(inner, needle)
    }

    /// Is darlingserver for `prefix` running (see [`crate::session::darlingserver_alive`])?
    fn darlingserver_alive(&self, prefix: &Path) -> bool {
        crate::session::darlingserver_alive(prefix)
    }
}

/// Runs real processes with tokio.
#[derive(Debug, Clone, Default)]
pub struct SystemRunner;

fn command(argv: &[String], env: &[(String, String)]) -> Result<Command> {
    let (prog, args) = argv
        .split_first()
        .ok_or_else(|| Error::Config("empty argv".into()))?;
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null());
    // Own process group so terminate() reaches grandchildren and Ctrl-C of the parent does not.
    #[cfg(unix)]
    cmd.process_group(0);
    Ok(cmd)
}

fn spawn_err(e: std::io::Error, prog: &str) -> Error {
    if e.kind() == std::io::ErrorKind::NotFound {
        Error::tool_missing(prog, "install it or set its path in DarlingConfig")
    } else {
        Error::Io(e)
    }
}

fn collect<R: AsyncRead + Unpin + Send + 'static>(
    r: R,
    buf: Arc<Mutex<Vec<u8>>>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut r = r;
        let mut chunk = [0u8; 8192];
        loop {
            match r.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut g = buf.lock().unwrap_or_else(|p| p.into_inner());
                    if g.len() < 64 * 1024 * 1024 {
                        g.extend_from_slice(&chunk[..n]);
                    }
                }
            }
        }
    })
}

#[async_trait]
impl ProcessRunner for SystemRunner {
    async fn run(
        &self,
        argv: &[String],
        env: &[(String, String)],
        timeout: Duration,
    ) -> Result<CommandOutput> {
        let mut cmd = command(argv, env)?;
        cmd.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        tracing::debug!(argv = ?argv, "run");
        let mut child = cmd.spawn().map_err(|e| spawn_err(e, &argv[0]))?;
        let out = Arc::new(Mutex::new(Vec::new()));
        let err = Arc::new(Mutex::new(Vec::new()));
        let mut readers = Vec::new();
        if let Some(o) = child.stdout.take() {
            readers.push(collect(o, out.clone()));
        }
        if let Some(e) = child.stderr.take() {
            readers.push(collect(e, err.clone()));
        }
        let status = match tokio::time::timeout(timeout, child.wait()).await {
            Ok(s) => s?,
            Err(_) => {
                kill_group(child.id(), libc::SIGKILL);
                let _ = child.start_kill();
                for r in &readers {
                    r.abort();
                }
                return Err(Error::Timeout(timeout, argv.join(" ")));
            }
        };
        // Drain briefly: a daemon (darlingserver) may hold the pipes open forever.
        let drain = async {
            for r in readers.iter_mut() {
                let _ = r.await;
            }
        };
        let _ = tokio::time::timeout(DRAIN_GRACE, drain).await;
        for r in &readers {
            r.abort();
        }
        let take = |b: &Arc<Mutex<Vec<u8>>>| {
            std::mem::take(&mut *b.lock().unwrap_or_else(|p| p.into_inner()))
        };
        Ok(CommandOutput {
            code: status.code(),
            stdout: take(&out),
            stderr: take(&err),
        })
    }

    fn spawn(&self, spec: SpawnSpec) -> Result<Box<dyn RunningProcess>> {
        let mut cmd = command(&spec.argv, &spec.env)?;
        if spec.logs.is_some() {
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        } else {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
        cmd.kill_on_drop(true);
        tracing::debug!(argv = ?spec.argv, "spawn");
        let mut child = cmd.spawn().map_err(|e| spawn_err(e, &spec.argv[0]))?;
        let mut tasks = Vec::new();
        if let Some((logs, name)) = spec.logs {
            if let Some(o) = child.stdout.take() {
                tasks.push(line_reader(o, logs.clone(), name.clone(), "stdout"));
            }
            if let Some(e) = child.stderr.take() {
                tasks.push(line_reader(e, logs, name, "stderr"));
            }
        }
        let pid = child.id();
        Ok(Box::new(SystemProcess { child, pid, tasks }))
    }

    fn spawn_detached(
        &self,
        argv: &[String],
        env: &[(String, String)],
        log: Option<&Path>,
    ) -> Result<u32> {
        Self::spawn_detached_impl(argv, env, log)
    }
}

impl SystemRunner {
    fn spawn_detached_impl(
        argv: &[String],
        env: &[(String, String)],
        log: Option<&Path>,
    ) -> Result<u32> {
        use std::os::unix::process::CommandExt;
        let (prog, args) = argv
            .split_first()
            .ok_or_else(|| Error::Config("empty argv".into()))?;
        let (out, err) = match log {
            Some(p) => {
                let f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)?;
                (Stdio::from(f.try_clone()?), Stdio::from(f))
            }
            None => (Stdio::null(), Stdio::null()),
        };
        let mut cmd = std::process::Command::new(prog);
        cmd.args(args)
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        // SAFETY: setsid(2) is async-signal-safe; it only fails if we already lead a group,
        // which a freshly forked child does not.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        tracing::debug!(argv = ?argv, "spawn detached");
        let mut child = cmd.spawn().map_err(|e| spawn_err(e, prog))?;
        let pid = child.id();
        // Reap it if it exits while we are still running (no zombie); if we exit first it is
        // re-parented and keeps running.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(pid)
    }
}

fn line_reader<R: AsyncRead + Unpin + Send + 'static>(
    r: R,
    logs: Arc<LogBuffer>,
    process: String,
    stream: &'static str,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut reader = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf);
                    logs.push_line(&process, stream, line.trim_end_matches(['\n', '\r']));
                }
            }
        }
    })
}

/// Send `sig` to the process group led by `pid`, falling back to the process alone.
pub fn kill_group(pid: Option<u32>, sig: libc::c_int) {
    let Some(pid) = pid.and_then(|p| i32::try_from(p).ok()).filter(|p| *p > 1) else {
        return;
    };
    // SAFETY: kill(2) takes plain integers; a negative pid addresses a process group.
    let rc = unsafe { libc::kill(-pid, sig) };
    if rc != 0 {
        // SAFETY: as above.
        unsafe {
            libc::kill(pid, sig);
        }
    }
}

struct SystemProcess {
    child: Child,
    pid: Option<u32>,
    tasks: Vec<JoinHandle<()>>,
}

#[async_trait]
impl RunningProcess for SystemProcess {
    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn try_exit(&mut self) -> Option<Option<i32>> {
        match self.child.try_wait() {
            Ok(Some(s)) => Some(s.code()),
            Ok(None) => None,
            Err(_) => Some(None),
        }
    }

    async fn terminate(&mut self, grace: Duration) {
        if self.try_exit().is_none() {
            kill_group(self.pid, libc::SIGTERM);
            if tokio::time::timeout(grace, self.child.wait())
                .await
                .is_err()
            {
                kill_group(self.pid, libc::SIGKILL);
                let _ = self.child.start_kill();
                let _ = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
            }
        }
        // Let readers pick up the last lines, then stop them (darlingserver may hold the pipe).
        let mut tasks = std::mem::take(&mut self.tasks);
        let drain = async {
            for t in tasks.iter_mut() {
                let _ = t.await;
            }
        };
        let _ = tokio::time::timeout(DRAIN_GRACE, drain).await;
        for t in &tasks {
            t.abort();
        }
    }
}

impl Drop for SystemProcess {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            kill_group(self.pid, libc::SIGKILL);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Fake runner for tests.

/// One recorded call of [`FakeRunner`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub spawned: bool,
}

type Hook = Box<dyn Fn(&[String]) -> Option<CommandOutput> + Send + Sync>;
type SpawnHook = Box<dyn Fn(&SpawnSpec) + Send + Sync>;
type ExitHook = Box<dyn Fn(&SpawnSpec) -> Option<i32> + Send + Sync>;

/// A scripted [`ProcessRunner`]: records every call; `run` answers from `responses` (matched by
/// program basename + first argument), else a custom hook, else success with empty output.
#[derive(Default)]
pub struct FakeRunner {
    pub calls: Mutex<Vec<Call>>,
    responses: Mutex<HashMap<String, CommandOutput>>,
    hook: Option<Hook>,
    on_spawn: Option<SpawnHook>,
    exits: Option<ExitHook>,
    /// Shared "alive" flags of spawned fakes, by spawn order.
    pub alive: Mutex<Vec<Arc<Mutex<bool>>>>,
    /// Fake pids that were "reused" by an unrelated process (see [`FakeRunner::reuse_pid`]).
    pub reused: Mutex<std::collections::HashSet<u32>>,
    /// Every `(pid, signal)` passed to [`signal`](ProcessRunner::signal) or
    /// [`kill_pid`](ProcessRunner::kill_pid), in order.
    pub signals: Mutex<Vec<(u32, libc::c_int)>>,
    /// Inner (Darling) pid -> fake host pid, for [`ProcessRunner::host_pid_of_inner`]. Empty by
    /// default, so `terminate` goes through `darling shell /bin/kill`.
    pub inner_hosts: Mutex<HashMap<u32, u32>>,
    /// Answer of [`ProcessRunner::darlingserver_alive`] (default `false`).
    pub server_alive: Mutex<bool>,
}

impl std::fmt::Debug for FakeRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeRunner").finish_non_exhaustive()
    }
}

impl FakeRunner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Key used to match responses: `"<basename(argv0)> <argv1>"`.
    pub fn key(argv: &[String]) -> String {
        let prog = argv
            .first()
            .map(|p| p.rsplit('/').next().unwrap_or(p).to_string())
            .unwrap_or_default();
        match argv.get(1) {
            Some(a) => format!("{prog} {a}"),
            None => prog,
        }
    }

    /// Answer calls whose [`key`](Self::key) is `key` with `out`.
    pub fn respond(self, key: &str, out: CommandOutput) -> Self {
        self.responses.lock().unwrap().insert(key.to_string(), out);
        self
    }

    /// Fallback responder consulted before `responses`.
    pub fn with_hook(
        mut self,
        f: impl Fn(&[String]) -> Option<CommandOutput> + Send + Sync + 'static,
    ) -> Self {
        self.hook = Some(Box::new(f));
        self
    }

    /// Called on every spawn (e.g. to create the Xvfb socket file).
    pub fn on_spawn(mut self, f: impl Fn(&SpawnSpec) + Send + Sync + 'static) -> Self {
        self.on_spawn = Some(Box::new(f));
        self
    }

    /// Spawned processes for which `f` returns `Some(code)` are born already exited with it.
    pub fn exits_with(
        mut self,
        f: impl Fn(&SpawnSpec) -> Option<i32> + Send + Sync + 'static,
    ) -> Self {
        self.exits = Some(Box::new(f));
        self
    }

    /// Simulate pid reuse: `pid` is alive again, but it is another process (its
    /// [`start_time`](ProcessRunner::start_time) changes from 1 to 2).
    pub fn reuse_pid(&self, pid: u32) {
        let i = pid.checked_sub(10_001).map(|i| i as usize);
        if let Some(a) = i.and_then(|i| self.alive.lock().unwrap().get(i).cloned()) {
            *a.lock().unwrap() = true;
        }
        self.reused.lock().unwrap().insert(pid);
    }

    /// Recorded argvs, in order.
    pub fn argvs(&self) -> Vec<Vec<String>> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.argv.clone())
            .collect()
    }
}

#[async_trait]
impl ProcessRunner for FakeRunner {
    async fn run(
        &self,
        argv: &[String],
        env: &[(String, String)],
        _timeout: Duration,
    ) -> Result<CommandOutput> {
        self.calls.lock().unwrap().push(Call {
            argv: argv.to_vec(),
            env: env.to_vec(),
            spawned: false,
        });
        if let Some(h) = &self.hook {
            if let Some(o) = h(argv) {
                return Ok(o);
            }
        }
        Ok(self
            .responses
            .lock()
            .unwrap()
            .get(&Self::key(argv))
            .cloned()
            .unwrap_or_else(|| CommandOutput::ok("")))
    }

    fn spawn(&self, spec: SpawnSpec) -> Result<Box<dyn RunningProcess>> {
        self.calls.lock().unwrap().push(Call {
            argv: spec.argv.clone(),
            env: spec.env.clone(),
            spawned: true,
        });
        if let Some(h) = &self.on_spawn {
            h(&spec);
        }
        let exit_code = self.exits.as_ref().and_then(|f| f(&spec));
        let alive = Arc::new(Mutex::new(exit_code.is_none()));
        self.alive.lock().unwrap().push(alive.clone());
        let pid = 10_000 + self.alive.lock().unwrap().len() as u32;
        Ok(Box::new(FakeProcess {
            pid,
            alive,
            code: exit_code.unwrap_or(0),
        }))
    }

    /// Like `spawn` (recorded with `spawned: true`, hooks run with `logs: None`); the fake pid
    /// is `10_000 + n` and [`is_alive`](ProcessRunner::is_alive) / [`signal`](ProcessRunner::signal)
    /// track it.
    fn spawn_detached(
        &self,
        argv: &[String],
        env: &[(String, String)],
        _log: Option<&Path>,
    ) -> Result<u32> {
        let spec = SpawnSpec {
            argv: argv.to_vec(),
            env: env.to_vec(),
            logs: None,
        };
        let p = self.spawn(spec)?;
        p.pid()
            .ok_or_else(|| Error::Config("fake spawn without pid".into()))
    }

    fn is_alive(&self, pid: u32, _needle: &str) -> bool {
        let i = pid.checked_sub(10_001).map(|i| i as usize);
        let alive = self.alive.lock().unwrap();
        i.and_then(|i| alive.get(i))
            .is_some_and(|a| *a.lock().unwrap())
    }

    /// 1 for a fake pid as spawned, 2 after [`FakeRunner::reuse_pid`], `None` if dead.
    fn start_time(&self, pid: u32) -> Option<u64> {
        if !self.is_alive(pid, "") {
            return None;
        }
        Some(if self.reused.lock().unwrap().contains(&pid) {
            2
        } else {
            1
        })
    }

    fn kill_pid(&self, pid: u32, sig: libc::c_int) -> bool {
        self.signal(pid, sig);
        true
    }

    fn host_pid_of_inner(&self, inner: u32, _needle: &str) -> Option<u32> {
        self.inner_hosts.lock().unwrap().get(&inner).copied()
    }

    fn darlingserver_alive(&self, _prefix: &Path) -> bool {
        *self.server_alive.lock().unwrap()
    }

    fn signal(&self, pid: u32, sig: libc::c_int) {
        self.signals.lock().unwrap().push((pid, sig));
        if sig == libc::SIGTERM || sig == libc::SIGKILL {
            let i = pid.checked_sub(10_001).map(|i| i as usize);
            if let Some(a) = i.and_then(|i| self.alive.lock().unwrap().get(i).cloned()) {
                *a.lock().unwrap() = false;
            }
        }
    }
}

struct FakeProcess {
    pid: u32,
    alive: Arc<Mutex<bool>>,
    code: i32,
}

#[async_trait]
impl RunningProcess for FakeProcess {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }
    fn try_exit(&mut self) -> Option<Option<i32>> {
        if *self.alive.lock().unwrap() {
            None
        } else {
            Some(Some(self.code))
        }
    }
    async fn terminate(&mut self, _grace: Duration) {
        *self.alive.lock().unwrap() = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[tokio::test]
    async fn system_run_captures_and_reports_exit() {
        let r = SystemRunner;
        let o = r
            .run(
                &sv(&["sh", "-c", "echo out; echo err >&2; exit 3"]),
                &[],
                Duration::from_secs(5),
            )
            .await
            .unwrap();
        assert_eq!(o.code, Some(3));
        assert_eq!(o.stdout, b"out\n");
        assert_eq!(o.stderr, b"err\n");
        assert!(o.clone().check(&sv(&["sh"])).is_err());
        let o = r
            .run(
                &sv(&["sh", "-c", "echo $FOO"]),
                &[("FOO".into(), "bar".into())],
                Duration::from_secs(5),
            )
            .await
            .unwrap();
        assert_eq!(o.stdout, b"bar\n");
    }

    /// The darlingserver situation: the command exits but a background grandchild keeps the
    /// stdout pipe open. `run` must return promptly anyway.
    #[tokio::test]
    async fn system_run_does_not_wait_for_pipe_held_by_daemon() {
        let r = SystemRunner;
        let t = std::time::Instant::now();
        let o = r
            .run(
                &sv(&["sh", "-c", "echo hi; (sleep 30 &) ; exit 0"]),
                &[],
                Duration::from_secs(10),
            )
            .await
            .unwrap();
        assert!(o.success());
        assert!(String::from_utf8_lossy(&o.stdout).contains("hi"));
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "took {:?}",
            t.elapsed()
        );
    }

    #[tokio::test]
    async fn system_run_timeout_and_missing_tool() {
        let r = SystemRunner;
        assert!(matches!(
            r.run(&sv(&["sleep", "5"]), &[], Duration::from_millis(100))
                .await,
            Err(Error::Timeout(..))
        ));
        assert!(matches!(
            r.run(
                &sv(&["definitely-not-a-tool-xyz"]),
                &[],
                Duration::from_secs(1)
            )
            .await,
            Err(Error::ToolMissing { .. })
        ));
        assert!(r.run(&[], &[], Duration::from_secs(1)).await.is_err());
    }

    #[tokio::test]
    async fn system_spawn_logs_and_terminates_group() {
        let r = SystemRunner;
        let logs = Arc::new(LogBuffer::new(100));
        let mut p = r
            .spawn(SpawnSpec {
                argv: sv(&["sh", "-c", "echo started; echo oops >&2; sleep 30 & wait"]),
                env: vec![],
                logs: Some((logs.clone(), "App".into())),
            })
            .unwrap();
        for _ in 0..100 {
            if logs.len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(p.try_exit().is_none());
        p.terminate(Duration::from_secs(2)).await;
        assert!(p.try_exit().is_some());
        let lines = logs.query(&macbox_core::LogQuery {
            process: Some("app".into()),
            seconds: 0.0,
            limit: 10,
        });
        assert!(lines
            .iter()
            .any(|l| l.message == "started" && l.level.as_deref() == Some("stdout")));
        assert!(lines
            .iter()
            .any(|l| l.message == "oops" && l.level.as_deref() == Some("stderr")));
    }

    #[test]
    fn fake_key() {
        assert_eq!(
            FakeRunner::key(&sv(&["/usr/bin/xdotool", "mousemove", "1"])),
            "xdotool mousemove"
        );
        assert_eq!(FakeRunner::key(&sv(&["import"])), "import");
    }
}
