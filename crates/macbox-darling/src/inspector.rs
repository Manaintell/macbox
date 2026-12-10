//! Client for `libmacbox_inspector.dylib` (`runtime/inspector`): the UI tree and direct actions
//! for AppKit apps under Darling.
//!
//! The dylib is injected with `DYLD_INSERT_LIBRARIES` (set on the Linux side of `darling shell`,
//! see [`launch_env`]) and serves one JSON object per line over a unix socket. The contract is
//! `runtime/inspector/INTEGRATION.md`:
//!
//! - `{"id":N,"cmd":"ping"}`, `{"id":N,"cmd":"tree"}` (the tree deserializes as
//!   [`macbox_core::UiNode`], frames in X11 root pixels, the space of `tap`);
//! - `{"id":N,"cmd":"press", <target>}` (`-[NSControl performClick:]`),
//!   `{"id":N,"cmd":"set_value", <target>, "text":…}` (`-setStringValue:`),
//!   `{"id":N,"cmd":"focus", <target>}`; `<target>` is `path`, `identifier`, `label` or `value`,
//!   optionally narrowed with `role`.
//!
//! Every call here has a timeout ([`crate::DarlingConfig::inspector_timeout`]): the inspector
//! README records a Darling-wide hang after another Darling process crashed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use macbox_core::{Error, Rect, Result, UiNode};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

/// `DYLD_INSERT_LIBRARIES`.
pub const ENV_DYLD_INSERT: &str = "DYLD_INSERT_LIBRARIES";
/// Socket the dylib listens on (a Darling-side path).
pub const ENV_SOCKET: &str = "MACBOX_INSPECTOR_SOCKET";
/// Main executable that should serve (basename).
pub const ENV_TARGET: &str = "MACBOX_INSPECTOR_TARGET";
/// Linux paths are seen inside Darling below this directory.
pub const SYSTEM_ROOT: &str = "/Volumes/SystemRoot";
/// `sun_path` holds 104 bytes including the NUL; the dylib accepts at most 103.
pub const MAX_DARLING_SOCKET_PATH: usize = 103;

/// The Darling-side path of a Linux path (`/Volumes/SystemRoot` + path).
pub fn darling_side(linux: &Path) -> String {
    format!("{SYSTEM_ROOT}{}", linux.to_string_lossy())
}

/// Per-launch socket: `/tmp/macbox-insp-<token>.sock`. Short on purpose: the Darling-side path
/// (19 more bytes) must fit in [`MAX_DARLING_SOCKET_PATH`], which a long state dir would not.
pub fn socket_path(token: &str) -> PathBuf {
    PathBuf::from(format!("/tmp/macbox-insp-{token}.sock"))
}

/// Join `DYLD_INSERT_LIBRARIES` entries with `:` (empty entries dropped).
pub fn join_dyld(parts: &[String]) -> String {
    parts
        .iter()
        .flat_map(|p| p.split(':'))
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(":")
}

/// What an app launch adds to the `darling shell` environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchInjection {
    /// Linux path of the assets shim, if any.
    pub assets_shim: Option<PathBuf>,
    /// Linux path of the fonts shim (`libmacbox-fonts.dylib`), if any.
    pub fonts_shim: Option<PathBuf>,
    /// Linux path of `libMacboxCompat2.dylib` (runtime/compat2: NSURLSession, view-based tables,
    /// Foundation fixes), if any.
    pub compat2: Option<PathBuf>,
    /// Directory with the libcxxfs std::filesystem shim (`libc++.1.dylib` + `libc++.D.dylib`,
    /// `runtime/compat2/libcxxfs/install.sh env`), passed as `DYLD_LIBRARY_PATH`, if any.
    pub libcxxfs_dir: Option<PathBuf>,
    /// Per-app fontconfig file from `register-app-fonts.sh` (a Linux path).
    pub fontconfig_file: Option<PathBuf>,
    /// Linux path of the inspector dylib and the per-launch socket, if any.
    pub inspector: Option<(PathBuf, PathBuf)>,
    /// `MACBOX_APPEARANCE` value.
    pub appearance: Option<String>,
}

/// The environment for one app launch: `base` (`DISPLAY`, `DPREFIX`), then `app_env` with every
/// `DYLD_INSERT_LIBRARIES` merged into one value. Order of that value: the assets shim, the
/// fonts shim, compat2, the inspector, then the caller's own entries from `app_env`.
/// compat2 uses `class_replaceMethod` on classes the shims do not touch (NSURLSession,
/// NSURLComponents, NSTableView, NSDocument, Foundation bug fixes), so its place is not critical;
/// it comes before the inspector so the views the inspector reads are compat2's. The two shims
/// install their hooks in their constructors and touch different classes (`NSImage`/`NSColor`/
/// `UIImage`/`UIColor` lookups vs. `NSFont`/`UIFont`, fontconfig and symbol images); they come
/// before the inspector, which only reads the view tree on request.
pub fn launch_env(
    base: Vec<(String, String)>,
    app_env: &[(String, String)],
    inj: &LaunchInjection,
    exe_name: &str,
) -> Vec<(String, String)> {
    let mut env = base;
    let mut dyld: Vec<String> = Vec::new();
    if let Some(shim) = &inj.assets_shim {
        dyld.push(darling_side(shim));
    }
    if let Some(f) = &inj.fonts_shim {
        dyld.push(darling_side(f));
    }
    if let Some(c) = &inj.compat2 {
        dyld.push(darling_side(c));
    }
    if let Some(d) = &inj.libcxxfs_dir {
        // dyld matches leaf names in DYLD_LIBRARY_PATH: the shim replaces /usr/lib/libc++.1.dylib.
        env.push(("DYLD_LIBRARY_PATH".into(), darling_side(d)));
    }
    if let Some(fc) = &inj.fontconfig_file {
        // Fontconfig is native code: a Linux path, never a Darling one.
        env.push(("FONTCONFIG_FILE".into(), fc.to_string_lossy().into_owned()));
    }
    if let Some((dylib, sock)) = &inj.inspector {
        dyld.push(darling_side(dylib));
        env.push((ENV_SOCKET.into(), darling_side(sock)));
        env.push((ENV_TARGET.into(), exe_name.to_string()));
    }
    if let Some(a) = &inj.appearance {
        env.push((crate::config::ENV_APPEARANCE.into(), a.clone()));
    }
    for (k, v) in app_env {
        if k == ENV_DYLD_INSERT {
            dyld.push(v.clone());
        } else {
            env.retain(|(ek, _)| ek != k);
            env.push((k.clone(), v.clone()));
        }
    }
    let joined = join_dyld(&dyld);
    if !joined.is_empty() {
        env.push((ENV_DYLD_INSERT.into(), joined));
    }
    env
}

/// The element types and [`ElementActions`] live in `macbox_core::element` (so the CLI and MCP
/// server can use them through [`macbox_core::DeviceBackend::element_actions`]); re-exported here
/// for existing callers.
pub use macbox_core::element::{ActionPath, ElementActions, ElementHit, ElementTarget, TargetKey};

/// One request/response round trip on a fresh connection, bounded by `timeout` in total.
pub async fn call(sock: &Path, req: &Value, timeout: Duration) -> Result<Value> {
    let fut = async {
        let mut s = UnixStream::connect(sock).await?;
        let mut line = serde_json::to_vec(req)?;
        line.push(b'\n');
        s.write_all(&line).await?;
        let mut resp = String::new();
        let n = BufReader::new(s).read_line(&mut resp).await?;
        if n == 0 {
            return Err(Error::protocol(
                "inspector closed the connection without answering",
            ));
        }
        Ok::<Value, Error>(serde_json::from_str(&resp)?)
    };
    match tokio::time::timeout(timeout, fut).await {
        Ok(r) => r.map_err(|e| match e {
            Error::Io(io) => Error::Io(std::io::Error::new(
                io.kind(),
                format!("inspector socket {}: {io}", sock.display()),
            )),
            e => e,
        }),
        Err(_) => Err(Error::Timeout(
            timeout,
            format!(
                "inspector request {} on {}",
                req["cmd"].as_str().unwrap_or("?"),
                sock.display()
            ),
        )),
    }
}

/// `ok:false` answers as errors: an unknown element is [`Error::NotFound`], anything else
/// [`Error::Protocol`] with the inspector's message.
pub fn check(resp: Value) -> Result<Value> {
    if resp["ok"] == Value::Bool(true) {
        return Ok(resp);
    }
    let msg = resp["error"]
        .as_str()
        .unwrap_or("inspector answered ok:false without an error")
        .to_string();
    if msg.starts_with("no element") {
        Err(Error::NotFound(msg))
    } else {
        Err(Error::protocol(format!("inspector: {msg}")))
    }
}

/// Is this inspector error "the view is not an NSControl", so a pixel action may work?
pub fn is_not_a_control(e: &Error) -> bool {
    matches!(e, Error::Protocol(m) if m.contains("is not an NSControl"))
}

/// The `tree` payload as raw JSON (keeps the inspector's `path`, `class`, `pid` fields).
pub async fn raw_tree(sock: &Path, id: u64, timeout: Duration) -> Result<Value> {
    let r = check(call(sock, &json!({"id": id, "cmd": "tree"}), timeout).await?)?;
    Ok(r["tree"].clone())
}

/// The `tree` payload as a [`UiNode`].
pub fn to_ui_node(raw: Value) -> Result<UiNode> {
    serde_json::from_value(raw)
        .map_err(|e| Error::protocol(format!("inspector tree is not a UiNode: {e}")))
}

/// `element` of an action answer (role + frame), if present.
pub fn element_of(resp: &Value) -> (String, Rect) {
    let el = &resp["element"];
    let role = el["role"].as_str().unwrap_or("?").to_string();
    let frame = serde_json::from_value(el["frame"].clone()).unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    });
    (role, frame)
}

/// Is this connect error "nothing listening yet" (missing socket file, refused)?
pub fn not_ready(e: &Error) -> bool {
    matches!(e, Error::Io(io) if matches!(io.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_merges_dyld_in_order() {
        let inj = LaunchInjection {
            assets_shim: Some("/opt/s/libmacbox_assets.dylib".into()),
            fonts_shim: Some("/usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib".into()),
            compat2: Some("/c/libMacboxCompat2.dylib".into()),
            libcxxfs_dir: Some("/c/libcxxfs".into()),
            fontconfig_file: Some("/tmp/f/dev.x/fonts.conf".into()),
            inspector: Some((
                "/opt/i/libmacbox_inspector.dylib".into(),
                "/tmp/macbox-insp-1_0.sock".into(),
            )),
            appearance: Some("dark".into()),
        };
        let env = launch_env(
            vec![("DISPLAY".into(), ":90".into())],
            &[
                (
                    "DYLD_INSERT_LIBRARIES".into(),
                    "/Volumes/SystemRoot/u.dylib".into(),
                ),
                ("FOO".into(), "1".into()),
            ],
            &inj,
            "NotesApp",
        );
        let get = |k: &str| {
            let v: Vec<_> = env.iter().filter(|(ek, _)| ek == k).collect();
            assert!(v.len() <= 1, "{k} set twice");
            v.first().map(|(_, v)| v.clone())
        };
        assert_eq!(
            get("DYLD_INSERT_LIBRARIES").as_deref(),
            Some(
                "/Volumes/SystemRoot/opt/s/libmacbox_assets.dylib:\
                 /Volumes/SystemRoot/usr/local/share/macbox-fonts/lib/libmacbox-fonts.dylib:\
                 /Volumes/SystemRoot/c/libMacboxCompat2.dylib:/Volumes/SystemRoot/opt/i/libmacbox_inspector.dylib:/Volumes/SystemRoot/u.dylib"
            )
        );
        assert_eq!(
            get(ENV_SOCKET).as_deref(),
            Some("/Volumes/SystemRoot/tmp/macbox-insp-1_0.sock")
        );
        assert_eq!(get(ENV_TARGET).as_deref(), Some("NotesApp"));
        assert_eq!(get("MACBOX_APPEARANCE").as_deref(), Some("dark"));
        assert_eq!(get("DISPLAY").as_deref(), Some(":90"));
        assert_eq!(get("FOO").as_deref(), Some("1"));
        assert_eq!(
            get("DYLD_LIBRARY_PATH").as_deref(),
            Some("/Volumes/SystemRoot/c/libcxxfs")
        );
        assert_eq!(
            get("FONTCONFIG_FILE").as_deref(),
            Some("/tmp/f/dev.x/fonts.conf")
        );
        // Nothing to inject: no DYLD_INSERT_LIBRARIES at all.
        let plain = launch_env(vec![], &[], &LaunchInjection::default(), "X");
        assert!(plain.is_empty());
    }

    #[test]
    fn socket_path_fits_darling_limit() {
        let token = format!("{}_{}", u32::MAX, u64::MAX);
        let p = socket_path(&token);
        assert!(darling_side(&p).len() <= MAX_DARLING_SOCKET_PATH);
    }

    #[test]
    fn targets() {
        assert_eq!(
            ElementTarget::parse("path:0/0/3"),
            ElementTarget::path("0/0/3")
        );
        assert_eq!(
            ElementTarget::parse("id:add"),
            ElementTarget::identifier("add")
        );
        assert_eq!(
            ElementTarget::parse("label:path:x"),
            ElementTarget::label("path:x")
        );
        assert_eq!(
            ElementTarget::parse("Add note"),
            ElementTarget::label("Add note")
        );
        let r = ElementTarget::label("Add note")
            .with_role("Button")
            .request(7, "press");
        assert_eq!(
            r,
            json!({"id":7,"cmd":"press","label":"Add note","role":"Button"})
        );
        let tree = json!({"role":"Application","children":[{"role":"Window","path":"0","children":[
            {"role":"StaticText","label":"Add note","path":"0/0/1"},
            {"role":"Button","label":"Add note","path":"0/0/2"}]}]});
        let t = ElementTarget::label("Add note").with_role("Button");
        assert_eq!(t.find_in(&tree).unwrap()["path"], "0/0/2");
        assert_eq!(
            ElementTarget::label("Add note").find_in(&tree).unwrap()["path"],
            "0/0/1"
        );
        assert!(ElementTarget::path("9").find_in(&tree).is_none());
    }

    #[test]
    fn errors_map() {
        let e = check(json!({"id":1,"ok":false,"error":"no element with label == \"x\""}));
        assert!(matches!(e, Err(Error::NotFound(_))));
        let e = check(json!({"ok":false,"error":"Banner is not an NSControl; cannot press"}))
            .unwrap_err();
        assert!(is_not_a_control(&e));
        assert!(check(json!({"ok":true})).is_ok());
    }
}
