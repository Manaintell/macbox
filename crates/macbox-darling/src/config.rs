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
    /// Linux path of `libmacbox_inspector.dylib` (built by `runtime/inspector/build.sh <dir>` with
    /// `runtime/scripts/mac-cc`). When set, every launched app gets it in `DYLD_INSERT_LIBRARIES`
    /// with a per-launch socket, and [`crate::DarlingBackend`] serves `ui_tree` and the
    /// [`crate::inspector::ElementActions`] from it. `None` (the default) keeps pixel-only
    /// behaviour. [`DarlingConfig::with_discovered_tools`] (called by
    /// [`crate::DarlingBackend::new`]) fills it from `$MACBOX_INSPECTOR_DYLIB` or
    /// `<share>/macbox/inspector/libmacbox_inspector.dylib`.
    pub inspector_dylib: Option<PathBuf>,
    /// Upper bound for one inspector request (connect + write + answer). The dylib itself gives up
    /// on the app's main thread after 5 s. Default 10 s.
    pub inspector_timeout: Duration,
    /// How long after a launch `ui_tree` keeps retrying while the app's inspector socket is not
    /// there yet (the listener starts in the dylib constructor, before `main`). Default 10 s.
    pub inspector_ready_timeout: Duration,
    /// Linux path of `libmacbox_assets.dylib` (`runtime/assets/shim/build.sh`), injected into
    /// launched apps for asset-catalog images and named colours. Discovered from
    /// `$MACBOX_ASSETS_SHIM` or `<share>/macbox/assets/libmacbox_assets.dylib`.
    pub assets_shim: Option<PathBuf>,
    /// The `car-extract` binary (`runtime/assets/car-extract`, a separate Cargo workspace), run at
    /// install time on every `Assets.car` in the installed copy. Discovered from
    /// `$MACBOX_CAR_EXTRACT` or `<share>/macbox/bin/car-extract`. `None`: catalogs are left as
    /// they are (a warning is logged when a bundle has one).
    pub car_extract: Option<PathBuf>,
    /// `MACBOX_APPEARANCE` for launched apps (read by the assets shim). `None`: passed through
    /// from macbox's own environment when set there.
    pub appearance: Option<Appearance>,
    /// `terminate` sends SIGTERM first (then SIGKILL after 3 s) instead of SIGKILL right away.
    /// Default `false`: under Darling v0.1.20260608 an app that dies from any catchable signal
    /// (TERM, INT, HUP) is left as a zombie `mldr` under Darling's launchd, one per terminate;
    /// SIGKILL leaves none (E2B, 2026-12-10, see docs/DARLING.md). Set it for apps that clean up
    /// on SIGTERM.
    pub graceful_terminate: bool,
    /// `MacboxTheme.backend` (`runtime/fidelity/build-appkit-theme.sh build <dir>`): the macOS
    /// look and the AppKit focus/click/CPU fixes. When set, `boot` and `launch` copy it into the
    /// prefix's AppKit `Backends` folder if it is missing or different ([`crate::theme`]).
    /// Discovered from `$MACBOX_APPKIT_THEME` or `<share>/macbox/fidelity/MacboxTheme.backend`.
    pub appkit_theme: Option<PathBuf>,
    /// `libmacbox-fonts.dylib` (`runtime/fonts/shim/build-shim.sh`, installed by
    /// `runtime/fonts/install-fonts.sh --shim`): bundled app fonts, Apple font names and SF
    /// Symbols. Injected into launched apps. Discovered from `$MACBOX_FONTS_SHIM` or
    /// `<share>/macbox-fonts/lib/libmacbox-fonts.dylib`; `MACBOX_DARLING_FONTS=0` turns off
    /// both font pieces.
    pub fonts_shim: Option<PathBuf>,
    /// `runtime/fonts/register-app-fonts.sh`: run at launch for bundles that declare fonts
    /// (`ATSApplicationFontsPath` / `UIAppFonts`); its `FONTCONFIG_FILE` goes into the app's
    /// environment. Discovered from `$MACBOX_REGISTER_APP_FONTS`,
    /// `<share>/macbox-fonts/register-app-fonts.sh` or
    /// `<share>/macbox/runtime/fonts/register-app-fonts.sh`.
    pub register_app_fonts: Option<PathBuf>,
    /// `runtime/desktop/start-desktop.sh`: when set, `boot` brings up the Mac-style desktop
    /// (window manager with title bars and traffic lights, menu bar, dock, wallpaper) on the
    /// display it uses, and `shutdown` stops it again when the display is macbox's own Xvfb.
    /// Discovered from `$MACBOX_DESKTOP_SCRIPT` or
    /// `<share>/macbox/runtime/desktop/start-desktop.sh` unless `MACBOX_DESKTOP=bare` (or
    /// `off`); with it the default screen becomes 1512x982.
    pub desktop_script: Option<PathBuf>,
    /// `libMacboxCompat2.dylib` (runtime/compat2: NSURLSession, NSURLComponents, view-based
    /// NSTableView, NSDocument async save, Foundation bug fixes), injected into launched apps.
    /// Discovered from `$MACBOX_COMPAT2` (`off` opts out) or
    /// `<share>/macbox/compat2/libMacboxCompat2.dylib`.
    pub compat2: Option<PathBuf>,
    /// Directory holding runtime/compat2's std::filesystem shim for Darling's libc++
    /// (`libc++.1.dylib` + `libc++.D.dylib`, made by `runtime/compat2/libcxxfs/install.sh env`),
    /// passed to apps as `DYLD_LIBRARY_PATH`. Used only when present: the shim is built on a Mac
    /// (`build-mac.sh`), so images built on Linux do not have it. Discovered from
    /// `$MACBOX_LIBCXXFS_DIR` (`off` opts out) or `<share>/macbox/compat2/libcxxfs`.
    pub libcxxfs_dir: Option<PathBuf>,
}

/// Light or dark appearance for the assets shim (`MACBOX_APPEARANCE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    /// `light` / `dark` (case-insensitive).
    pub fn parse(s: &str) -> Option<Appearance> {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Appearance::Light),
            "dark" => Some(Appearance::Dark),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
}

/// Environment variable naming the inspector dylib (`off` disables discovery).
pub const ENV_INSPECTOR_DYLIB: &str = "MACBOX_INSPECTOR_DYLIB";
/// Environment variable naming the assets shim (`off` disables discovery).
pub const ENV_ASSETS_SHIM: &str = "MACBOX_ASSETS_SHIM";
/// Environment variable naming `car-extract` (`off` disables discovery).
pub const ENV_CAR_EXTRACT: &str = "MACBOX_CAR_EXTRACT";
/// Environment variable with the appearance passed to apps (`light` / `dark`).
pub const ENV_APPEARANCE: &str = "MACBOX_APPEARANCE";
/// Environment variable naming `MacboxTheme.backend` (`off` disables discovery).
pub const ENV_APPKIT_THEME: &str = "MACBOX_APPKIT_THEME";
/// Environment variable naming `libmacbox-fonts.dylib` (`off` disables discovery).
pub const ENV_FONTS_SHIM: &str = "MACBOX_FONTS_SHIM";
/// Environment variable naming `register-app-fonts.sh` (`off` disables discovery).
pub const ENV_REGISTER_APP_FONTS: &str = "MACBOX_REGISTER_APP_FONTS";
/// `0` / `off` turns off the font shim and app-font registration
/// (runtime/fonts/INTEGRATION.md).
pub const ENV_DARLING_FONTS: &str = "MACBOX_DARLING_FONTS";
/// Path of `libMacboxCompat2.dylib` (`off` disables it).
pub const ENV_COMPAT2: &str = "MACBOX_COMPAT2";
/// Directory of the libcxxfs shim (`off` disables it).
pub const ENV_LIBCXXFS_DIR: &str = "MACBOX_LIBCXXFS_DIR";
/// `mac` (default) or `bare` / `off`: the runtime/desktop desktop on the display.
pub const ENV_DESKTOP: &str = "MACBOX_DESKTOP";
/// Path of `start-desktop.sh` (`off` disables it).
pub const ENV_DESKTOP_SCRIPT: &str = "MACBOX_DESKTOP_SCRIPT";
/// Screen of the private Xvfb when the desktop is on (a 14" MacBook's logical size; the
/// Simulator's 393x852 device needs about 960 px of height).
pub const DESKTOP_SCREEN: (u32, u32, u32) = (1512, 982, 24);

/// Where discovery looks below each `<share>/macbox` directory.
pub const INSPECTOR_REL: &str = "inspector/libmacbox_inspector.dylib";
pub const ASSETS_SHIM_REL: &str = "assets/libmacbox_assets.dylib";
pub const CAR_EXTRACT_REL: &str = "bin/car-extract";
pub const APPKIT_THEME_REL: &str = "fidelity/MacboxTheme.backend";
pub const DESKTOP_SCRIPT_REL: &str = "runtime/desktop/start-desktop.sh";
pub const COMPAT2_REL: &str = "compat2/libMacboxCompat2.dylib";
pub const LIBCXXFS_REL: &str = "compat2/libcxxfs";
/// Relative to `<share>` (the parent of a [`share_dirs`] entry): runtime/fonts' install home.
pub const FONTS_SHIM_REL: &str = "macbox-fonts/lib/libmacbox-fonts.dylib";
pub const REGISTER_APP_FONTS_RELS: [&str; 2] = [
    "macbox-fonts/register-app-fonts.sh",
    "macbox/runtime/fonts/register-app-fonts.sh",
];

/// `<share>/macbox` candidates: next to the executable (`<exe>/../share/macbox`, so
/// `/usr/local/bin/macbox` finds `/usr/local/share/macbox`), then `/usr/local/share/macbox`,
/// then `/usr/share/macbox`.
pub fn share_dirs(exe: Option<&Path>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(dir) = exe.and_then(Path::parent).and_then(Path::parent) {
        v.push(dir.join("share/macbox"));
    }
    for d in ["/usr/local/share/macbox", "/usr/share/macbox"] {
        let p = PathBuf::from(d);
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// Resolve one optional tool: `env` set => that path (`off`, `none`, `0` or empty => disabled),
/// else the first `<share>/<rel>` for which `exists` is true. Pure (the caller passes the env
/// value and the existence check), like [`resolve_prefix`].
pub fn discover_tool(
    env: Option<&str>,
    shares: &[PathBuf],
    rel: &str,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if let Some(v) = env {
        let v = v.trim();
        return match v.to_ascii_lowercase().as_str() {
            "" | "off" | "none" | "0" => None,
            _ => Some(PathBuf::from(v)),
        };
    }
    shares.iter().map(|s| s.join(rel)).find(|p| exists(p))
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
            inspector_dylib: None,
            inspector_timeout: Duration::from_secs(10),
            inspector_ready_timeout: Duration::from_secs(10),
            assets_shim: None,
            car_extract: None,
            appearance: None,
            graceful_terminate: false,
            appkit_theme: None,
            fonts_shim: None,
            register_app_fonts: None,
            desktop_script: None,
            compat2: None,
            libcxxfs_dir: None,
        }
    }
}

impl DarlingConfig {
    /// Fill `inspector_dylib`, `assets_shim`, `car_extract`, `appkit_theme` and `appearance` where they are
    /// `None`, from the environment ([`ENV_INSPECTOR_DYLIB`], [`ENV_ASSETS_SHIM`],
    /// [`ENV_CAR_EXTRACT`], [`ENV_APPKIT_THEME`], [`ENV_APPEARANCE`]) and [`share_dirs`] of the running executable.
    /// Fields already set are kept. An environment value of `off` disables that tool.
    pub fn with_discovered_tools(mut self) -> Self {
        let exe = std::env::current_exe().ok();
        let shares = share_dirs(exe.as_deref());
        let env = |k: &str| std::env::var(k).ok();
        let file = |p: &Path| p.is_file();
        if self.inspector_dylib.is_none() {
            self.inspector_dylib = discover_tool(
                env(ENV_INSPECTOR_DYLIB).as_deref(),
                &shares,
                INSPECTOR_REL,
                file,
            );
        }
        if self.assets_shim.is_none() {
            self.assets_shim = discover_tool(
                env(ENV_ASSETS_SHIM).as_deref(),
                &shares,
                ASSETS_SHIM_REL,
                file,
            );
        }
        if self.car_extract.is_none() {
            self.car_extract = discover_tool(
                env(ENV_CAR_EXTRACT).as_deref(),
                &shares,
                CAR_EXTRACT_REL,
                file,
            );
        }
        if self.appkit_theme.is_none() {
            self.appkit_theme = discover_tool(
                env(ENV_APPKIT_THEME).as_deref(),
                &shares,
                APPKIT_THEME_REL,
                |p| p.is_dir(),
            );
        }
        let fonts_off = env(ENV_DARLING_FONTS).is_some_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "0" | "off" | "no" | "false"
            )
        });
        let roots: Vec<PathBuf> = shares
            .iter()
            .filter_map(|s| s.parent().map(Path::to_path_buf))
            .collect();
        if fonts_off {
            self.fonts_shim = None;
            self.register_app_fonts = None;
        } else {
            if self.fonts_shim.is_none() {
                self.fonts_shim =
                    discover_tool(env(ENV_FONTS_SHIM).as_deref(), &roots, FONTS_SHIM_REL, file);
            }
            if self.register_app_fonts.is_none() {
                let e = env(ENV_REGISTER_APP_FONTS);
                self.register_app_fonts = match e {
                    Some(_) => discover_tool(e.as_deref(), &roots, "", file),
                    None => REGISTER_APP_FONTS_RELS
                        .iter()
                        .find_map(|rel| discover_tool(None, &roots, rel, file)),
                };
            }
        }
        if self.appearance.is_none() {
            self.appearance = env(ENV_APPEARANCE).and_then(|v| Appearance::parse(&v));
        }
        if self.compat2.is_none() {
            self.compat2 = discover_tool(env(ENV_COMPAT2).as_deref(), &shares, COMPAT2_REL, file);
        }
        if self.libcxxfs_dir.is_none() {
            self.libcxxfs_dir = discover_tool(
                env(ENV_LIBCXXFS_DIR).as_deref(),
                &shares,
                LIBCXXFS_REL,
                |p| p.join("libc++.1.dylib").is_file(),
            );
        }
        let bare = env(ENV_DESKTOP).is_some_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "bare" | "off" | "0" | "no" | "false" | "none"
            )
        });
        if bare {
            self.desktop_script = None;
        } else if self.desktop_script.is_none() {
            self.desktop_script = discover_tool(
                env(ENV_DESKTOP_SCRIPT).as_deref(),
                &shares,
                DESKTOP_SCRIPT_REL,
                file,
            );
        }
        if self.desktop_script.is_some() && self.screen == DarlingConfig::default().screen {
            self.screen = DESKTOP_SCREEN;
        }
        self
    }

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
    fn tool_discovery() {
        let shares = share_dirs(Some(Path::new("/opt/mb/bin/macbox")));
        assert_eq!(shares[0], PathBuf::from("/opt/mb/share/macbox"));
        assert_eq!(shares[1], PathBuf::from("/usr/local/share/macbox"));
        let none = |_: &Path| false;
        let only = |want: &'static str| move |p: &Path| p == Path::new(want);
        // env wins, `off` disables, nothing found => None
        assert_eq!(
            discover_tool(Some("/x/lib.dylib"), &shares, INSPECTOR_REL, none),
            Some(PathBuf::from("/x/lib.dylib"))
        );
        assert_eq!(
            discover_tool(Some("off"), &shares, INSPECTOR_REL, |_| true),
            None
        );
        assert_eq!(discover_tool(None, &shares, INSPECTOR_REL, none), None);
        assert_eq!(
            discover_tool(
                None,
                &shares,
                INSPECTOR_REL,
                only("/usr/local/share/macbox/inspector/libmacbox_inspector.dylib")
            ),
            Some(PathBuf::from(
                "/usr/local/share/macbox/inspector/libmacbox_inspector.dylib"
            ))
        );
        assert_eq!(
            discover_tool(
                None,
                &shares,
                CAR_EXTRACT_REL,
                only("/opt/mb/share/macbox/bin/car-extract")
            ),
            Some(PathBuf::from("/opt/mb/share/macbox/bin/car-extract"))
        );
        assert_eq!(Appearance::parse("Dark"), Some(Appearance::Dark));
        assert_eq!(Appearance::parse("blue"), None);
        let c = DarlingConfig::default();
        assert!(c.inspector_dylib.is_none() && c.assets_shim.is_none() && !c.graceful_terminate);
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
