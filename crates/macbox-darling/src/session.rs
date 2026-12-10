//! Detached sessions: state that lets one `macbox` *process per command* drive Darling.
//!
//! The `macbox` CLI runs every device command (`boot`, `install`, `launch`, `screenshot`, `tap`,
//! ...) as a separate process. With [`crate::DarlingConfig::state_dir`] set, the backend
//! starts Xvfb and apps *detached* (new session, stdin `/dev/null`, output to a log file, never
//! killed when the backend is dropped) and records what later commands need in
//! `<state_dir>/state.json`:
//!
//! - the X display and our Xvfb's pid,
//! - per launched app: its executable name, the host pid of the `darling shell` client, the
//!   app's pid *inside* Darling (for `darling shell /bin/kill`), and its log file
//!   (`<state_dir>/apps/<bundle id>.log`, stdout and stderr interleaved).
//!
//! Liveness is checked with `/proc/<pid>` (state `Z` = dead); it never needs a child handle.
//! Pid reuse is guarded differently per process: Xvfb by a command-line substring (`Xvfb`), an
//! app's `darling shell` client by its start time ([`pid_start_time`], recorded at launch as
//! [`SessionApp::host_start`]), which an unrelated process reusing the pid cannot match. An app
//! without a recorded start time (state written by an older macbox, or `/proc` unreadable at
//! launch) is treated as not running and is never signalled.
//! Concurrent `macbox` invocations against the same state dir are not locked against each other.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use macbox_core::{Error, LogLine, Result};
use serde::{Deserialize, Serialize};

/// File name of the state inside the state dir.
pub const STATE_FILE: &str = "state.json";

/// One launched app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionApp {
    /// `CFBundleExecutable` (used as the log process name).
    pub executable_name: String,
    /// Host pid of the detached `darling shell` client.
    pub host_pid: Option<u32>,
    /// Start time of `host_pid` ([`pid_start_time`]) when it was launched; guards against pid
    /// reuse. Missing in state files written before it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_start: Option<u64>,
    /// The app's pid inside Darling, as reported by the launch wrapper.
    pub inner_pid: Option<u32>,
    /// stdout + stderr of the client (and so of the app).
    pub log: PathBuf,
    /// Linux path of the app's inspector socket (launched with the inspector dylib).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspector_socket: Option<PathBuf>,
    /// Launch time, milliseconds since the Unix epoch (orders apps, bounds the inspector
    /// readiness wait).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launched_ms: Option<u64>,
}

/// Everything persisted between commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionState {
    /// X display in use, e.g. `":90"`.
    pub display: Option<String>,
    /// Pid of the Xvfb we started (None for an external display).
    pub xvfb_pid: Option<u32>,
    /// `darling shell` warm-up succeeded.
    pub warmed: bool,
    /// Launched apps by bundle id.
    pub apps: BTreeMap<String, SessionApp>,
    /// `start-desktop.sh` ran on this session's display (runtime/desktop).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub desktop: bool,
}

impl SessionState {
    /// Load `<dir>/state.json`; a missing or unreadable file is an empty state.
    pub fn load(dir: &Path) -> SessionState {
        match std::fs::read(dir.join(STATE_FILE)) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "ignoring corrupt {}", dir.join(STATE_FILE).display());
                SessionState::default()
            }),
            Err(_) => SessionState::default(),
        }
    }

    /// Write `<dir>/state.json` atomically (temp file + rename), creating `dir` (mode 0700).
    pub fn save(&self, dir: &Path) -> Result<()> {
        ensure_dir(dir)?;
        let tmp = dir.join(format!(".{STATE_FILE}.{}", std::process::id()));
        let data = serde_json::to_vec_pretty(self)
            .map_err(|e| Error::Config(format!("serialising darling session state: {e}")))?;
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, dir.join(STATE_FILE))?;
        Ok(())
    }

    /// Remove `<dir>/state.json` (missing is fine).
    pub fn clear(dir: &Path) -> Result<()> {
        match std::fs::remove_file(dir.join(STATE_FILE)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

/// Create `dir` (and parents) with mode 0700 for the leaf.
pub fn ensure_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    if dir.is_dir() {
        return Ok(());
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    Ok(())
}

/// `<dir>/apps/<bundle_id>.log` (the bundle id must already be validated).
pub fn app_log_path(dir: &Path, bundle_id: &str) -> PathBuf {
    dir.join("apps").join(format!("{bundle_id}.log"))
}

/// The default state dir: `$MACBOX_DARLING_STATE`, else `$XDG_RUNTIME_DIR/macbox-darling`,
/// else `/tmp/macbox-darling-<uid>`.
pub fn default_state_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("MACBOX_DARLING_STATE").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = std::env::var_os("XDG_RUNTIME_DIR").filter(|p| !p.is_empty()) {
        return PathBuf::from(p).join("macbox-darling");
    }
    // SAFETY: getuid(2) has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/macbox-darling-{uid}"))
}

/// Is `pid` a live (non-zombie) process whose command line contains `needle`?
///
/// Uses `/proc` (Linux). If `/proc/<pid>/cmdline` cannot be read (a setuid process may hide
/// it), the process counts as alive when `/proc/<pid>` exists and is not a zombie.
pub fn pid_alive(pid: u32, needle: &str) -> bool {
    if pid <= 1 {
        return false;
    }
    let base = PathBuf::from(format!("/proc/{pid}"));
    let Ok(stat) = std::fs::read_to_string(base.join("stat")) else {
        return false;
    };
    // Field 3 (state) follows the last ')' of the comm field.
    let state = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap_or("?");
    if state == "Z" || state == "X" {
        return false;
    }
    match std::fs::read(base.join("cmdline")) {
        Ok(c) if !c.is_empty() => {
            let c = String::from_utf8_lossy(&c);
            needle.is_empty() || c.contains(needle)
        }
        _ => true,
    }
}

/// Start time of `pid` in clock ticks since boot: field 22 (`starttime`) of `/proc/<pid>/stat`
/// (see proc(5)). Fixed for the life of a process and unchanged by `exec`, so `(pid, start time)`
/// identifies a process across pid reuse. `None` if it cannot be read or parsed.
pub fn pid_start_time(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_start_time(&stat)
}

/// `starttime` from the text of a `/proc/<pid>/stat` file. Fields after `comm` (which may contain
/// spaces and parentheses, so it is skipped up to the *last* `)`) start at field 3 (`state`), so
/// field 22 is the 20th of them.
pub fn parse_start_time(stat: &str) -> Option<u64> {
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// The `NSpid:` line of a `/proc/<pid>/status` text: the pid in each pid namespace, outermost
/// first (see proc(5)).
pub fn parse_nspid(status: &str) -> Vec<u32> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("NSpid:"))
        .map(|rest| {
            rest.split_whitespace()
                .filter_map(|t| t.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Host pid of the process that is pid `inner` in a *nested* pid namespace (Darling's
/// container) and whose command line contains `needle` (the app's executable name). Darling
/// runs apps as ordinary Linux processes of the invoking user in its own pid namespace, and the
/// launch wrapper reports `$$` there. `None` unless exactly one process matches.
pub fn host_pid_for_inner(inner: u32, needle: &str) -> Option<u32> {
    if inner == 0 || needle.is_empty() {
        return None;
    }
    let mut found = None;
    for e in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else {
            continue;
        };
        let ns = parse_nspid(&status);
        if ns.len() < 2 || ns.last() != Some(&inner) {
            continue;
        }
        if !pid_alive(pid, needle) {
            continue;
        }
        if std::fs::read(format!("/proc/{pid}/cmdline")).map_or(true, |c| c.is_empty()) {
            continue;
        }
        if found.is_some() {
            return None;
        }
        found = Some(pid);
    }
    found
}

/// Is a `darlingserver` for `prefix` running? Its command line is
/// `darlingserver <prefix> <uid> <gid> ...` (seen in E2B: `darlingserver /home/user/.darling
/// 1001 1001 5 0`).
pub fn darlingserver_alive(prefix: &Path) -> bool {
    let want = prefix.to_string_lossy();
    let want = want.trim_end_matches('/');
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return false;
    };
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(c) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        if cmdline_is_darlingserver_for(&c, want) && pid_alive(pid, "") {
            return true;
        }
    }
    false
}

/// Pure part of [`darlingserver_alive`]: NUL-separated `cmdline` whose program basename is
/// `darlingserver` and whose first argument is `prefix` (trailing `/` ignored).
pub fn cmdline_is_darlingserver_for(cmdline: &[u8], prefix: &str) -> bool {
    let mut it = cmdline.split(|b| *b == 0);
    let prog = it.next().unwrap_or_default();
    let base = prog.rsplit(|b| *b == b'/').next().unwrap_or_default();
    if base != b"darlingserver" {
        return false;
    }
    let arg = String::from_utf8_lossy(it.next().unwrap_or_default());
    !prefix.is_empty() && arg.trim_end_matches('/') == prefix
}

/// Parse a detached app's log file into lines (newest last, at most `limit`), keeping lines
/// whose process (`process`) matches `want` (case-insensitive substring; `None` = all).
/// Lines carry no timestamp: the log file has none.
pub fn read_log_lines(path: &Path, process: &str, limit: usize) -> Vec<LogLine> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(limit);
    lines[start..]
        .iter()
        .map(|l| LogLine {
            timestamp: None,
            level: None,
            process: Some(process.to_string()),
            message: crate::logs::truncate_chars(l, crate::logs::MAX_MESSAGE_CHARS),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_roundtrip_and_clear() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("s");
        assert_eq!(SessionState::load(&dir), SessionState::default());
        let mut s = SessionState {
            display: Some(":90".into()),
            xvfb_pid: Some(42),
            warmed: true,
            ..Default::default()
        };
        s.apps.insert(
            "a.b".into(),
            SessionApp {
                executable_name: "A".into(),
                host_pid: Some(7),
                host_start: Some(123),
                inner_pid: Some(30),
                log: app_log_path(&dir, "a.b"),
                inspector_socket: None,
                launched_ms: None,
            },
        );
        s.save(&dir).unwrap();
        assert_eq!(SessionState::load(&dir), s);
        std::fs::write(dir.join(STATE_FILE), b"{not json").unwrap();
        assert_eq!(SessionState::load(&dir), SessionState::default());
        SessionState::clear(&dir).unwrap();
        SessionState::clear(&dir).unwrap();
        assert!(!dir.join(STATE_FILE).exists());
    }

    #[test]
    fn log_lines_tail() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.log");
        std::fs::write(&p, "one\ntwo\nthree\n").unwrap();
        let l = read_log_lines(&p, "App", 2);
        assert_eq!(
            l.iter().map(|l| l.message.as_str()).collect::<Vec<_>>(),
            ["two", "three"]
        );
        assert_eq!(l[0].process.as_deref(), Some("App"));
        assert!(read_log_lines(&d.path().join("missing"), "A", 5).is_empty());
    }

    #[test]
    fn legacy_state_without_host_start_loads() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join(STATE_FILE),
            br#"{"display":":90","xvfb_pid":5,"warmed":true,"apps":{"a.b":{"executable_name":"A","host_pid":7,"inner_pid":30,"log":"/x.log"}}}"#,
        )
        .unwrap();
        let s = SessionState::load(d.path());
        assert_eq!(s.apps["a.b"].host_pid, Some(7));
        assert_eq!(s.apps["a.b"].host_start, None);
    }

    #[test]
    fn start_time_parsing() {
        // comm with spaces and a ')' inside; starttime (field 22) = 4242.
        let stat = "123 (a) b) S 1 123 123 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 4242 1000 50";
        assert_eq!(parse_start_time(stat), Some(4242));
        assert_eq!(parse_start_time("123 (x) S 1"), None);
        assert_eq!(parse_start_time("garbage"), None);
        if Path::new("/proc/self/stat").exists() {
            let me = std::process::id();
            let t = pid_start_time(me).expect("own start time");
            assert_eq!(pid_start_time(me), Some(t), "stable");
            assert_eq!(pid_start_time(u32::MAX - 1), None);
        }
    }

    #[test]
    fn nspid_and_darlingserver_cmdline() {
        let st = "Name:\tMacboxHello\nTgid:\t4242\nNSpid:\t4242\t30\nNSpgid:\t1\n";
        assert_eq!(parse_nspid(st), [4242, 30]);
        assert!(parse_nspid("Name: x\n").is_empty());
        let c = b"darlingserver\0/home/user/.darling\x001001\x001001\x005\x000\0";
        assert!(cmdline_is_darlingserver_for(c, "/home/user/.darling"));
        assert!(cmdline_is_darlingserver_for(
            b"/usr/bin/darlingserver\0/home/user/.darling/\0",
            "/home/user/.darling"
        ));
        assert!(!cmdline_is_darlingserver_for(c, "/other"));
        assert!(!cmdline_is_darlingserver_for(
            b"bash\0/home/user/.darling\0",
            "/home/user/.darling"
        ));
        assert!(!cmdline_is_darlingserver_for(c, ""));
        // Our own process is not in a nested namespace (normally), and pid 0 never matches.
        assert_eq!(host_pid_for_inner(0, "x"), None);
        assert_eq!(host_pid_for_inner(std::process::id(), ""), None);
    }

    #[test]
    fn liveness() {
        assert!(!pid_alive(0, ""));
        assert!(!pid_alive(1, ""));
        assert!(!pid_alive(u32::MAX - 1, ""));
        if Path::new("/proc/self/stat").exists() {
            let me = std::process::id();
            assert!(pid_alive(me, ""));
            assert!(!pid_alive(me, "definitely-not-in-my-cmdline-\u{1}"));
        }
    }
}
