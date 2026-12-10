//! [`DarlingConfig`]: how [`crate::DarlingBackend`] finds Darling, the X display and its tools.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Configuration for [`crate::DarlingBackend`]. Every field has a sensible default for an
/// Ubuntu sandbox with the Darling `.deb`s, `xvfb`, `xdotool` and `imagemagick` installed.
#[derive(Debug, Clone, PartialEq)]
pub struct DarlingConfig {
    /// The `darling` launcher (setuid root in the official packages). Default `"darling"`.
    pub darling_bin: PathBuf,
    /// Use this X display (e.g. `":0"`). `None` => spawn a private Xvfb on a free `:N`.
    pub display: Option<String>,
    /// Xvfb executable. Default `"Xvfb"`.
    pub xvfb_bin: PathBuf,
    /// Xvfb screen `(width, height, depth)`. Default `1280x800x24`.
    pub screen: (u32, u32, u32),
    /// Darling prefix (passed as `DPREFIX`). `None` => `$DPREFIX`, else Darling's default
    /// `~/.darling`.
    ///
    /// Known limitation: in an E2B sandbox whose default prefix's darlingserver was already
    /// running, `darling shell` with a *different* `DPREFIX` hung (> 90 s, prefix directory never
    /// created). Use one prefix per machine.
    pub prefix: Option<PathBuf>,
    /// Directory inside the prefix that apps are installed to. Default `"/Applications"`.
    pub app_dir_in_prefix: String,
    /// Upper bound for `boot` (Xvfb start + the first `darling shell`, which initialises the
    /// prefix: 2.6 s measured on a 2-vCPU E2B sandbox). Default 300 s.
    pub boot_timeout: Duration,
    /// Timeout for short helper commands (xdotool, import, unzip). Default 60 s.
    pub command_timeout: Duration,
    /// `xdotool` executable. Default `"xdotool"`.
    pub xdotool_bin: PathBuf,
    /// ImageMagick `import` executable used for screenshots. Default `"import"`.
    pub import_bin: PathBuf,
    /// `unzip` executable used to unpack `.zip` artifacts. Default `"unzip"`.
    pub unzip_bin: PathBuf,
    /// First display number tried when spawning Xvfb. Default 90.
    pub first_display: u32,
    /// How many display numbers to try. Default 50.
    pub display_tries: u32,
    /// Where X servers create their sockets. Default `/tmp/.X11-unix`.
    pub x11_socket_dir: PathBuf,
    /// Disable MIT-SHM in the Xvfb we spawn (`-extension MIT-SHM`). Darling runs apps in their
    /// own IPC namespace (verified: `/proc/<app>/ns/ipc` != Xvfb's), Mesa logs "Failed to attach
    /// to x11 shm" and windows stay black; with MIT-SHM disabled they render. Default `true`.
    ///
    /// Known limitation: with an external `display` that has MIT-SHM enabled, windows render
    /// black (setting `MESA_VK_WSI_DEBUG=noshm` / `LIBGL_ALWAYS_SOFTWARE=1` did not help in our
    /// test). Start that X server with `-extension MIT-SHM`.
    pub xvfb_disable_shm: bool,
    /// Extra environment variables for launched apps.
    pub app_env: Vec<(String, String)>,
    /// Lines kept in the log ring buffer. Default 5000.
    pub log_capacity: usize,
    /// Delay between characters for `type_text` through `xdotool type --delay`, in
    /// milliseconds. Default 12 (xdotool then takes ~7.4 ms per character, measured).
    pub type_delay_ms: u32,
    /// Per-character pause for in-process (XTEST) typing, in milliseconds (half after the key
    /// press, half after the release, like xdotool). Default 0: the events are queued in the
    /// X server in order, and a 100-character mixed-case/symbol string arrived intact in an
    /// AppKit text field under Darling with 0 ms (E2B, 2026-12-10), in 1-2 ms instead of
    /// ~740 ms. Raise it for an app that drops fast input.
    pub x_type_delay_ms: u32,
    /// In-process input gives X input focus to the top-level window under the pointer before a
    /// click, drag, typing or key press (`SetInputFocus`, as a click-to-focus window manager
    /// would; Xvfb has none, and Darling's AppKit only makes a window key/active on `FocusIn`,
    /// see docs/DARLING.md). Default `true`.
    pub x_focus_on_input: bool,
    /// Detached-session mode (`None` by default). When set, Xvfb and launched apps outlive the
    /// backend (and the process that created it), and the display, pids and app log files are
    /// recorded under this directory, so a *new* backend in a *new* process (one `macbox`
    /// command each) picks them up. `shutdown` stops them. See [`crate::session`];
    /// [`crate::session::default_state_dir`] is what the `macbox` CLI uses.
    pub state_dir: Option<PathBuf>,
    /// How screenshots and input reach the X server. Default [`XMode::Auto`]: in-process
    /// (`GetImage` + XTEST over one X connection, no child processes), falling back to
    /// `import`/`xdotool` when the in-process path is unavailable. The environment variable
    /// `MACBOX_DARLING_X` (`auto`, `inprocess`, `subprocess`) overrides it for
    /// [`crate::DarlingBackend::new`].
    pub x_mode: XMode,
}

/// See [`DarlingConfig::x_mode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum XMode {
    /// In-process, else the external tools.
    #[default]
    Auto,
    /// In-process only (errors instead of falling back; for testing).
    InProcess,
    /// Always `import` / `xdotool` (the pre-0.2 behaviour).
    Subprocess,
}

impl XMode {
    /// Parse `auto` / `inprocess` / `subprocess` (case-insensitive; `in-process`, `x11`,
    /// `tools` accepted too).
    pub fn parse(s: &str) -> Option<XMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "" => Some(XMode::Auto),
            "inprocess" | "in-process" | "x11" | "xtest" => Some(XMode::InProcess),
            "subprocess" | "tools" | "xdotool" => Some(XMode::Subprocess),
            _ => None,
        }
    }
}

impl Default for DarlingConfig {
    fn default() -> Self {
        DarlingConfig {
            darling_bin: PathBuf::from("darling"),
            display: None,
            xvfb_bin: PathBuf::from("Xvfb"),
            screen: (1280, 800, 24),
            prefix: None,
            app_dir_in_prefix: "/Applications".into(),
            boot_timeout: Duration::from_secs(300),
            command_timeout: Duration::from_secs(60),
            xdotool_bin: PathBuf::from("xdotool"),
            import_bin: PathBuf::from("import"),
            unzip_bin: PathBuf::from("unzip"),
            first_display: 90,
            display_tries: 50,
            x11_socket_dir: PathBuf::from("/tmp/.X11-unix"),
            xvfb_disable_shm: true,
            app_env: Vec::new(),
            log_capacity: 5000,
            type_delay_ms: 12,
            x_type_delay_ms: 0,
            x_focus_on_input: true,
            state_dir: None,
            x_mode: XMode::Auto,
        }
    }
}

impl DarlingConfig {
    /// The prefix on the Linux side: `prefix`, else `$DPREFIX`, else `$HOME/.darling`.
    pub fn resolved_prefix(&self) -> Option<PathBuf> {
        resolve_prefix(
            self.prefix.as_deref(),
            std::env::var_os("DPREFIX").map(PathBuf::from).as_deref(),
            std::env::var_os("HOME").map(PathBuf::from).as_deref(),
        )
    }
}

/// Pure helper behind [`DarlingConfig::resolved_prefix`].
pub fn resolve_prefix(
    explicit: Option<&Path>,
    dprefix: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(p) = explicit.filter(|p| !p.as_os_str().is_empty()) {
        return Some(p.to_path_buf());
    }
    if let Some(p) = dprefix.filter(|p| !p.as_os_str().is_empty()) {
        return Some(p.to_path_buf());
    }
    home.filter(|p| !p.as_os_str().is_empty())
        .map(|h| h.join(".darling"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let c = DarlingConfig::default();
        assert_eq!(c.darling_bin, PathBuf::from("darling"));
        assert_eq!(c.screen, (1280, 800, 24));
        assert_eq!(c.app_dir_in_prefix, "/Applications");
        assert!(c.display.is_none() && c.prefix.is_none());
        assert_eq!(c.x_mode, XMode::Auto);
    }

    #[test]
    fn x_mode_parse() {
        assert_eq!(XMode::parse("Subprocess"), Some(XMode::Subprocess));
        assert_eq!(XMode::parse("in-process"), Some(XMode::InProcess));
        assert_eq!(XMode::parse(""), Some(XMode::Auto));
        assert_eq!(XMode::parse("bogus"), None);
    }

    #[test]
    fn prefix_resolution_order() {
        let e = Path::new("/p");
        let d = Path::new("/d");
        let h = Path::new("/home/u");
        assert_eq!(
            resolve_prefix(Some(e), Some(d), Some(h)),
            Some(PathBuf::from("/p"))
        );
        assert_eq!(
            resolve_prefix(None, Some(d), Some(h)),
            Some(PathBuf::from("/d"))
        );
        assert_eq!(
            resolve_prefix(None, None, Some(h)),
            Some(PathBuf::from("/home/u/.darling"))
        );
        assert_eq!(resolve_prefix(Some(Path::new("")), None, None), None);
    }
}
