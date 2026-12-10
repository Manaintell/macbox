//! Environment checks for the build/sign toolchain.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use macbox_core::process::run_stdout;
use macbox_core::MacboxConfig;
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::cargo_macos::{find_osxcross_tools, OSXCROSS_HINT};
use crate::sign::RCODESIGN_HINT;
use crate::xtool::{sdk_status, SDK_HINT, XTOOL_HINT};

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// One doctor check result.
///
/// `ok` is true when the requirement is satisfied. Checks whose name ends in `(optional)`
/// always report `ok: true`; their `detail` says whether the tool was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    /// How to fix a failed check (empty when ok).
    pub hint: String,
}

impl Check {
    fn ok(name: &str, detail: impl Into<String>) -> Self {
        Check {
            name: name.into(),
            ok: true,
            detail: detail.into(),
            hint: String::new(),
        }
    }
    fn fail(name: &str, detail: impl Into<String>, hint: impl Into<String>) -> Self {
        Check {
            name: name.into(),
            ok: false,
            detail: detail.into(),
            hint: hint.into(),
        }
    }
}

/// Check every external tool macbox-build uses, searching the process `PATH`.
/// Never fails: problems are reported as `ok: false` checks with a hint.
pub async fn doctor(cfg: &MacboxConfig) -> Vec<Check> {
    doctor_in(cfg, std::env::var_os("PATH")).await
}

/// Like [`doctor`] but resolves tools in `search_path` (a `PATH`-style list) instead of the
/// process `PATH`. Resolved tools are invoked by absolute path.
pub async fn doctor_in(cfg: &MacboxConfig, search_path: Option<OsString>) -> Vec<Check> {
    let find = |tool: &str| -> Option<PathBuf> {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        which::which_in(tool, search_path.as_deref(), cwd).ok()
    };
    let mut checks = Vec::new();

    // xtool + darwin SDK
    match find("xtool") {
        Some(x) => {
            checks.push(Check::ok("xtool", x.display().to_string()));
            checks.push(match sdk_status(&x).await {
                Ok(s) if s.installed => Check::ok(
                    "xtool darwin SDK",
                    format!(
                        "installed: {} ({}, {})",
                        s.path.unwrap_or_default(),
                        s.flavor.unwrap_or_default(),
                        s.version.unwrap_or_default()
                    ),
                ),
                Ok(_) if cfg!(target_os = "macos") => Check::ok(
                    "xtool darwin SDK",
                    "not installed (macOS host uses Xcode's SDK)",
                ),
                Ok(_) => Check::fail("xtool darwin SDK", "Not installed", SDK_HINT),
                Err(e) => Check::fail(
                    "xtool darwin SDK",
                    format!("`xtool sdk status` failed: {e}"),
                    SDK_HINT,
                ),
            });
        }
        None => {
            checks.push(Check::fail("xtool", "not found on PATH", XTOOL_HINT));
            checks.push(Check::fail(
                "xtool darwin SDK",
                "unknown (xtool missing)",
                SDK_HINT,
            ));
        }
    }

    // swift
    checks.push(match find("swift") {
        Some(s) => match version_line(&s, &["--version"]).await {
            Ok(v) => Check::ok("swift", v),
            Err(e) => Check::fail("swift", e, "install a Swift 6.4 toolchain (swift.org)"),
        },
        None => Check::fail(
            "swift",
            "not found on PATH",
            "install a Swift 6.4 toolchain (swift.org)",
        ),
    });

    // rcodesign
    checks.push(match find("rcodesign") {
        Some(r) => match version_line(&r, &["--version"]).await {
            Ok(v) => Check::ok("rcodesign", v),
            Err(e) => Check::fail("rcodesign", e, RCODESIGN_HINT),
        },
        None => Check::fail("rcodesign", "not found on PATH", RCODESIGN_HINT),
    });

    for tool in ["zip", "unzip"] {
        checks.push(match find(tool) {
            Some(p) => Check::ok(tool, p.display().to_string()),
            None => Check::fail(
                tool,
                "not found on PATH",
                format!("install {tool} (apt-get install {tool})"),
            ),
        });
    }

    // osxcross
    let root = &cfg.sdk.osxcross_root;
    checks.push(
        match find_osxcross_tools(root, crate::argv::CARGO_DEFAULT_TRIPLE) {
            Ok((clang, _)) => Check::ok("osxcross clang", clang.display().to_string()),
            Err(_) if cfg!(target_os = "macos") => Check::ok(
                "osxcross clang",
                format!("not in {}/bin (not needed on a macOS host)", root.display()),
            ),
            Err(_) => Check::fail(
                "osxcross clang",
                format!("no aarch64-apple-darwin*-clang in {}/bin", root.display()),
                OSXCROSS_HINT,
            ),
        },
    );

    // Rust target
    checks.push(rust_target_check(find("rustc").as_deref()).await);

    // usbmuxd (optional: only for real devices)
    let usbmuxd = find("usbmuxd");
    let sock = Path::new("/var/run/usbmuxd").exists();
    let env = std::env::var_os("USBMUXD_SOCKET_ADDRESS");
    let detail = match (&usbmuxd, sock, &env) {
        (_, _, Some(a)) => format!("USBMUXD_SOCKET_ADDRESS={}", a.to_string_lossy()),
        (_, true, _) => "/var/run/usbmuxd present".to_string(),
        (Some(p), _, _) => format!("{} (daemon socket not present)", p.display()),
        (None, false, None) => "not found (only needed for real iOS devices)".to_string(),
    };
    checks.push(Check::ok("usbmuxd (optional)", detail));

    checks
}

async fn version_line(tool: &Path, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new(tool);
    c.args(args);
    match run_stdout(c, PROBE_TIMEOUT).await {
        Ok(s) => Ok(s.lines().next().unwrap_or_default().trim().to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// Is the Rust standard library for `aarch64-apple-darwin` installed? Checked via
/// `<rustc --print sysroot>/lib/rustlib/aarch64-apple-darwin` (works with or without rustup).
async fn rust_target_check(rustc: Option<&Path>) -> Check {
    const NAME: &str = "rust target aarch64-apple-darwin";
    const HINT: &str = "rustup target add aarch64-apple-darwin";
    let Some(rustc) = rustc else {
        return Check::fail(
            NAME,
            "rustc not found on PATH",
            "install Rust via rustup, then rustup target add aarch64-apple-darwin",
        );
    };
    let mut c = Command::new(rustc);
    c.args(["--print", "sysroot"]);
    match run_stdout(c, PROBE_TIMEOUT).await {
        Ok(sysroot) => {
            let dir = sysroot_target_dir(OsStr::new(&sysroot), crate::argv::CARGO_DEFAULT_TRIPLE);
            if dir.is_dir() {
                Check::ok(NAME, dir.display().to_string())
            } else {
                Check::fail(NAME, format!("{} missing", dir.display()), HINT)
            }
        }
        Err(e) => Check::fail(NAME, format!("rustc --print sysroot failed: {e}"), HINT),
    }
}

fn sysroot_target_dir(sysroot: &OsStr, triple: &str) -> PathBuf {
    Path::new(sysroot).join("lib/rustlib").join(triple)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn empty_path_reports_missing() {
        let empty = tempfile::tempdir().unwrap();
        let mut cfg = MacboxConfig::default();
        cfg.sdk.osxcross_root = empty.path().join("osxcross");
        let checks = doctor_in(&cfg, Some(empty.path().as_os_str().to_owned())).await;
        let get = |n: &str| {
            checks
                .iter()
                .find(|c| c.name == n)
                .unwrap_or_else(|| panic!("no check {n}"))
        };
        for n in [
            "xtool",
            "xtool darwin SDK",
            "swift",
            "rcodesign",
            "zip",
            "unzip",
            "rust target aarch64-apple-darwin",
        ] {
            let c = get(n);
            assert!(!c.ok, "{n} should be missing: {c:?}");
            assert!(!c.hint.is_empty(), "{n} needs a hint");
        }
        assert!(get("xtool").hint.contains("xtool"));
        assert!(get("xtool darwin SDK").hint.contains("xtool sdk install"));
        assert!(get("usbmuxd (optional)").ok);
        let osx = get("osxcross clang");
        assert_eq!(osx.ok, cfg!(target_os = "macos"));
    }

    #[test]
    fn sysroot_dir() {
        assert_eq!(
            sysroot_target_dir(OsStr::new("/r"), "aarch64-apple-darwin"),
            PathBuf::from("/r/lib/rustlib/aarch64-apple-darwin")
        );
    }
}
