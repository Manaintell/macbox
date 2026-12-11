//! Command-line surface (clap derive).

use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{ArgAction, Args, Parser, Subcommand, ValueEnum};

/// Build, sign and drive Apple apps from a Linux sandbox.
#[derive(Debug, Parser)]
#[command(name = "macbox", version, about, propagate_version = true)]
pub struct Cli {
    /// Path to macbox.toml (default: ./macbox.toml, $MACBOX_CONFIG, ~/.config/macbox/macbox.toml).
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Device backend for device commands.
    #[arg(long, global = true, value_enum, env = "MACBOX_BACKEND", default_value_t = BackendKind::Vphone)]
    pub backend: BackendKind,

    /// macbox-host base URL for `--backend machost` and `release`, e.g. http://127.0.0.1:7420
    /// (an SSH tunnel to the Mac). The bearer token is read from $MACBOX_HOST_TOKEN only.
    #[arg(long, global = true, env = "MACBOX_HOST_URL", value_name = "URL")]
    pub host_url: Option<String>,

    /// Simulator device on the macbox-host for `--backend machost` (UDID, or `booted` for the
    /// single booted device).
    #[arg(
        long,
        global = true,
        env = "MACBOX_HOST_UDID",
        value_name = "UDID",
        default_value = "booted"
    )]
    pub host_udid: String,

    /// Simulator window title (case-insensitive substring) for `--backend machost` when
    /// several Simulator windows are open.
    #[arg(long, global = true, value_name = "TITLE")]
    pub host_window_title: Option<String>,

    /// Machine-readable JSON on stdout.
    #[arg(long, global = true)]
    pub json: bool,

    /// More logging on stderr (-v info, -vv debug, -vvv trace). RUST_LOG overrides.
    #[arg(short, long, global = true, action = ArgAction::Count)]
    pub verbose: u8,

    #[command(subcommand)]
    pub command: Command,
}

/// Which [`macbox_core::DeviceBackend`] device commands talk to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum BackendKind {
    /// iOS under QEMU (vphone-linux) in this sandbox.
    Vphone,
    /// iOS Simulator on this Mac (`xcrun simctl`).
    Sim,
    /// iOS Simulator on a remote Mac over SSH (`[remote]` in macbox.toml).
    SimSsh,
    /// A Linux Electron build (`macbox build` of an Electron project), run under $DISPLAY or a
    /// private Xvfb and driven over CDP. The app lives inside this macbox process, so use it
    /// with `mcp`, `view --install`, `bench --artifact` or `serve`; points are CSS pixels.
    Electron,
    /// macOS (x86_64) apps under Darling on this Linux machine, shown on a private Xvfb and
    /// driven with xdotool. Xvfb and apps are detached and survive between `macbox` commands
    /// (state in `$MACBOX_DARLING_STATE`, default `$XDG_RUNTIME_DIR/macbox-darling` or
    /// `/tmp/macbox-darling-<uid>`); `shutdown` stops them. Points are X screen pixels.
    Darling,
    /// iOS Simulator on a Mac running the macbox-host daemon (hosts/macbox-host), over HTTP:
    /// --host-url (or $MACBOX_HOST_URL), token in $MACBOX_HOST_TOKEN, device --host-udid.
    /// Swipe, logs and volume buttons are unsupported (the host has no route for them).
    Machost,
}

/// Target platform override for `build` / `sign` / `install`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PlatformArg {
    Ios,
    Macos,
    /// Linux builds (Electron projects, run with `--backend electron`).
    Linux,
}

impl From<PlatformArg> for macbox_core::Platform {
    fn from(p: PlatformArg) -> Self {
        match p {
            PlatformArg::Ios => macbox_core::Platform::Ios,
            PlatformArg::Macos => macbox_core::Platform::Macos,
            PlatformArg::Linux => macbox_core::Platform::Linux,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check that the build/sign toolchain is installed and report host capabilities
    /// (KVM, memory, the resolved vphone accelerator and a resource recommendation).
    Doctor,
    /// Show or create macbox.toml.
    #[command(subcommand)]
    Config(ConfigCmd),
    /// Build an app project (Electron, xtool iOS, SwiftPM macOS, or cargo macOS).
    Build(BuildArgs),
    /// Code-sign an .app / .ipa / Mach-O with rcodesign.
    Sign {
        path: PathBuf,
        /// Platform of the artifact (default: inferred from the bundle layout).
        #[arg(long, value_enum)]
        platform: Option<PlatformArg>,
    },
    /// Notarize with Apple's notary service (needs sign.api_key_file).
    Notarize {
        path: PathBuf,
        /// Staple the notarization ticket afterwards.
        #[arg(long)]
        staple: bool,
    },
    /// Boot the device (or restore it from a snapshot).
    Boot,
    /// Report device readiness.
    Status,
    /// Install an .ipa / .app on the device.
    Install {
        path: PathBuf,
        /// Platform of the artifact (default: inferred from the bundle layout).
        #[arg(long, value_enum)]
        platform: Option<PlatformArg>,
    },
    /// Launch an installed app.
    Launch { bundle_id: String },
    /// Terminate a running app.
    Terminate { bundle_id: String },
    /// Capture the screen to a file.
    Screenshot {
        /// Output file (default: screenshot.png or screenshot.jpg, matching the image format).
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
    /// Tap at a point (device points).
    #[command(allow_negative_numbers = true)]
    Tap { x: f64, y: f64 },
    /// Tap the first UI element whose label, identifier or value equals TEXT.
    TapElement { text: String },
    /// Swipe from (X1,Y1) to (X2,Y2) in device points.
    #[command(allow_negative_numbers = true)]
    Swipe {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        /// Gesture duration in seconds.
        #[arg(long, default_value_t = 0.3)]
        duration: f64,
    },
    /// Type text into the focused element.
    Type { text: String },
    /// Press a control by name, through its action (no pointer events) on backends with
    /// element actions (darling + inspector); elsewhere tap its centre. TARGET: a label,
    /// `id:<identifier>`, `value:<value>`, `label:<label>` or `path:<p>` (from `ui-tree --raw`).
    Press {
        target: String,
        /// Only match elements with this role (e.g. Button, TextField).
        #[arg(long)]
        role: Option<String>,
    },
    /// Set a text field's contents by name (replaces the text; does not send the field's
    /// action) on backends with element actions; elsewhere tap the field and type TEXT.
    /// TARGET as for `press`.
    SetText {
        target: String,
        text: String,
        /// Only match elements with this role (e.g. TextField).
        #[arg(long)]
        role: Option<String>,
    },
    /// Press a hardware button (home, power, volume-up, volume-down, ...).
    Button { name: String },
    /// Print the accessibility hierarchy of the foreground app.
    UiTree {
        /// Only print this many levels (0 = root only).
        #[arg(long)]
        depth: Option<usize>,
        /// Print the inspector's own tree per app as JSON (keeps `path`, `class`, `pid`; paths
        /// work as `path:<p>` targets). Needs element actions (darling + inspector).
        #[arg(long, conflicts_with = "depth")]
        raw: bool,
    },
    /// Fetch device / app log lines.
    Logs {
        /// Only lines from this process name.
        #[arg(long)]
        process: Option<String>,
        /// Collection / look-back window in seconds.
        #[arg(long, default_value_t = 5.0)]
        seconds: f64,
        /// Maximum number of lines.
        #[arg(long, default_value_t = 500)]
        limit: usize,
    },
    /// VM snapshots (vphone backend only).
    #[command(subcommand)]
    Snapshot(SnapshotCmd),
    /// A real iOS VM under vphone-linux: preflight, creation plan from your own IPSWs, boot.
    #[command(subcommand)]
    Vphone(VphoneCmd),
    /// Shut the device down.
    Shutdown,
    /// Serve the macbox MCP tools over stdio.
    Mcp,
    /// Benchmark the selected backend (hyperfine-style), or compare saved reports.
    Bench(BenchArgs),
    /// Serve a live view of the device screen (HTML viewer, MJPEG, WebSocket with input).
    View(ViewArgs),
    /// Run the macboxd multi-session HTTP API in this process (same as the `macboxd` binary).
    Serve(ServeArgs),
    /// Package, preflight and upload an iOS app to App Store Connect / TestFlight
    /// (see docs/PUBLISHING.md).
    Publish(Box<PublishArgs>),
    /// Archive and export a signed .ipa / .app with xcodebuild on a macbox-host Mac (uploads
    /// the project, streams the log, downloads the artifact; see docs/RELEASE.md).
    Release(Box<crate::release::ReleaseArgs>),
}

/// `macbox publish`. Secrets are never taken on the command line: the p12 password and the
/// App Store Connect key are read from files and environment variables.
#[derive(Debug, Args)]
pub struct PublishArgs {
    /// The device-built .app (e.g. from `xtool dev build --configuration release`).
    #[arg(value_name = "APP_PATH")]
    pub app: PathBuf,
    /// App Store provisioning profile (.mobileprovision) for the app's bundle ID.
    #[arg(long, value_name = "FILE")]
    pub profile: PathBuf,
    /// "Apple Distribution" certificate and private key (.p12).
    #[arg(long, value_name = "FILE")]
    pub p12: PathBuf,
    /// Name of the environment variable that holds the .p12 password (not the password).
    #[arg(long, value_name = "VAR")]
    pub p12_password_env: String,
    /// 1024x1024 PNG app icon; macbox compiles it into Assets.car and sets CFBundleIconName.
    /// Without it (or --assets-car) the app must already contain Assets.car and
    /// CFBundleIconName.
    #[arg(long, value_name = "PNG", conflicts_with = "assets_car")]
    pub icon: Option<PathBuf>,
    /// Use an Assets.car compiled by your own Xcode's actool (on any Mac) instead of --icon.
    #[arg(long, value_name = "FILE")]
    pub assets_car: Option<PathBuf>,
    /// actool's --output-partial-info-plist output, merged into Info.plist (with --assets-car).
    #[arg(long, value_name = "FILE", requires = "assets_car")]
    pub partial_info_plist: Option<PathBuf>,
    /// A loose icon file actool wrote next to Assets.car, e.g. AppIcon60x60@2x.png
    /// (repeatable; with --assets-car).
    #[arg(long = "icon-file", value_name = "FILE", requires = "assets_car")]
    pub icon_files: Vec<PathBuf>,
    /// Your Xcode: Xcode.app, an xtool SDK bundle, an iPhoneOS SDK directory or a
    /// macbox-xcode-identity.json. Default: the darwin SDK installed by `xtool sdk install`.
    #[arg(long, value_name = "PATH")]
    pub xcode: Option<PathBuf>,
    /// Set ITSAppUsesNonExemptEncryption in Info.plist (false = only exempt encryption,
    /// e.g. HTTPS). Without it, an app lacking the key gets an export-compliance warning.
    #[arg(long, value_name = "BOOL", action = ArgAction::Set)]
    pub uses_non_exempt_encryption: Option<bool>,
    /// Package and preflight only: no network access, no App Store Connect key needed.
    #[arg(long)]
    pub dry_run: bool,
    /// Output .ipa (default: <AppName>.ipa next to the .app).
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,
    /// rcodesign program (default: found on PATH).
    #[arg(long, value_name = "PATH")]
    pub rcodesign: Option<PathBuf>,
    /// App Store Connect API key ID (default: $MACBOX_ASC_KEY_ID).
    #[arg(long, value_name = "ID")]
    pub asc_key_id: Option<String>,
    /// App Store Connect issuer ID for a team key (default: $MACBOX_ASC_ISSUER_ID; omit both
    /// for an individual key).
    #[arg(long, value_name = "ID")]
    pub asc_issuer_id: Option<String>,
    /// App Store Connect private key, AuthKey_<id>.p8 (default: $MACBOX_ASC_KEY_PATH, or the
    /// PEM itself in $MACBOX_ASC_KEY_P8).
    #[arg(long, value_name = "FILE")]
    pub asc_key_file: Option<PathBuf>,
    /// App Store Connect app ID (the numeric Apple ID of the app record).
    #[arg(long, value_name = "ID", conflicts_with = "bundle_id")]
    pub app_id: Option<String>,
    /// Find the App Store Connect app record by bundle ID (default: CFBundleIdentifier of
    /// the app). The record must already exist.
    #[arg(long, value_name = "ID")]
    pub bundle_id: Option<String>,
    /// Add the processed build to this TestFlight group (repeatable).
    #[arg(long = "testflight-group", value_name = "NAME")]
    pub testflight_groups: Vec<String>,
    /// TestFlight "What to Test" text.
    #[arg(long, value_name = "TEXT")]
    pub what_to_test: Option<String>,
    /// Locale of --what-to-test.
    #[arg(long, value_name = "LOCALE", default_value = "en-US")]
    pub what_to_test_locale: String,
    /// Submit the build for Beta App Review (needed for external TestFlight testers).
    #[arg(long)]
    pub submit_beta_review: bool,
    /// Submit the build for App Store review (creates the App Store version if needed).
    #[arg(long)]
    pub submit_for_review: bool,
    /// Return after the upload instead of waiting for Apple to process the build. Not
    /// allowed with TestFlight or review options, which need the processed build.
    #[arg(long, conflicts_with_all = ["testflight_groups", "what_to_test", "submit_beta_review", "submit_for_review"])]
    pub no_wait: bool,
    /// App Store Connect API base URL (testing against a mock server).
    #[arg(long, value_name = "URL", hide = true)]
    pub asc_base_url: Option<String>,
}

/// `macbox bench`. Scenario names: boot, status, install, launch, screenshot,
/// screenshot-fps[:SECS], tap (tap-to-pixel-change), ui-tree, build, build-clean.
#[derive(Debug, Args)]
pub struct BenchArgs {
    /// Measured runs per scenario (default 10; p95 is reported from 20).
    #[arg(long, value_name = "N")]
    pub runs: Option<u32>,
    /// Unmeasured warmup runs per scenario (default 1).
    #[arg(long, value_name = "N")]
    pub warmup: Option<u32>,
    /// Scenario to run; repeatable and/or comma-separated. Default: status, screenshot,
    /// screenshot-fps:5, ui-tree, install, launch and tap (each skipped when its input is
    /// missing), plus build when --project is given.
    #[arg(long = "scenario", value_name = "NAME")]
    pub scenarios: Vec<String>,
    /// Bundle id for the launch scenario.
    #[arg(long, value_name = "ID")]
    pub bundle_id: Option<String>,
    /// .ipa / .app / Linux build dir for the install scenario (with --backend electron it is
    /// also installed and launched once before the run, so the app is on screen).
    #[arg(long, value_name = "PATH")]
    pub artifact: Option<PathBuf>,
    /// Project directory for the build scenarios.
    #[arg(long, value_name = "DIR")]
    pub project: Option<PathBuf>,
    /// Point to tap for the tap-to-pixel-change scenario, in device points.
    #[arg(long, value_name = "X,Y")]
    pub tap: Option<String>,
    /// Write the JSON report here (and the Markdown summary next to it, as .md, unless
    /// --markdown is given).
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    /// Write the Markdown summary here.
    #[arg(long, value_name = "FILE")]
    pub markdown: Option<PathBuf>,
    /// Compare saved JSON reports instead of running (prints a side-by-side Markdown table).
    #[arg(long, num_args = 1.., value_name = "REPORT")]
    pub compare: Vec<PathBuf>,
}

/// `macbox view`.
#[derive(Debug, Args)]
pub struct ViewArgs {
    /// Address to serve the viewer on.
    #[arg(long, default_value = "127.0.0.1:7701")]
    pub listen: SocketAddr,
    /// Allow a non-loopback --listen address (or a proxy/tunnel in front of a loopback one).
    /// The viewer has no authentication and accepts input (tap, swipe, text) for the device:
    /// put it behind an authenticating proxy that forwards the original Host header (browser
    /// requests whose Origin does not match Host are refused).
    #[arg(long)]
    pub allow_remote: bool,
    /// Install this artifact before serving (with --backend electron: required to see an app).
    #[arg(long, value_name = "PATH")]
    pub install: Option<PathBuf>,
    /// Launch this bundle id before serving (electron: launched automatically after --install).
    #[arg(long, value_name = "ID")]
    pub launch: Option<String>,
    /// Tokens and iframe embedding (`/embed`, docs/EMBED.md).
    #[command(flatten)]
    pub embed: crate::view::EmbedArgs,
}

/// `macbox serve`.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// macboxd.toml (see docs/SERVER.md). Without it, server defaults apply and session
    /// defaults come from macbox.toml (--config).
    #[arg(long, value_name = "PATH")]
    pub server_config: Option<PathBuf>,
    /// Override `listen` (default 127.0.0.1:7700).
    #[arg(long)]
    pub listen: Option<SocketAddr>,
    /// Override `data_dir`.
    #[arg(long, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,
    /// Run without API tokens (every client is owner "insecure-dev"). Local testing only.
    /// Tokens otherwise come from MACBOXD_TOKENS_FILE / MACBOXD_TOKEN.
    #[arg(long)]
    pub insecure_dev: bool,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// Print the effective configuration.
    Show,
    /// Write a default macbox.toml.
    Init {
        /// Where to write (default: --config, else ./macbox.toml).
        #[arg(short, long, value_name = "PATH")]
        output: Option<PathBuf>,
        /// Overwrite an existing file.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum SnapshotCmd {
    /// Save a QEMU internal snapshot of the running VM.
    Save { name: String },
}

/// `macbox vphone ...`. macbox never downloads Apple firmware: IPSWs are local files you
/// downloaded from Apple yourself.
#[derive(Debug, Subcommand)]
pub enum VphoneCmd {
    /// Can this host run a VM bundle, and can it create one? (QEMU vresearch101, vsock,
    /// /dev/shm, max_map_count, Vulkan; vhci_hcd, linux-apfs-rw, FUSE for creation.)
    Check,
    /// Validate your two local IPSWs and write vphone-linux's CREATE-ON-LINUX plan as a shell
    /// script. Exits non-zero when this host cannot create VMs (e.g. no kernel modules);
    /// the plan is still written.
    Create {
        /// The iPhone restore IPSW (local path; URLs are refused).
        #[arg(long, value_name = "FILE")]
        ipsw: String,
        /// The cloudOS IPSW (local path; URLs are refused).
        #[arg(long, value_name = "FILE")]
        cloudos: String,
        /// VM name inside the library.
        #[arg(long, default_value = "myphone")]
        name: String,
        /// VM library directory, relative to the vphone-linux checkout.
        #[arg(long, default_value = "vms")]
        vms: String,
        /// Write the plan here (default: stdout).
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
    /// Run the preflight, then boot the configured VM bundle (same as `macbox boot`).
    Boot {
        /// Boot even when a preflight check fails.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Args)]
pub struct BuildArgs {
    /// Project directory.
    #[arg(default_value = ".")]
    pub dir: PathBuf,
    /// Optimized release build.
    #[arg(long)]
    pub release: bool,
    /// Produce an .ipa (iOS projects).
    #[arg(long)]
    pub ipa: bool,
    /// Build for this platform (ios = xtool; macos = SwiftPM, cargo or an Electron .app;
    /// linux = an unpacked Electron build, the Electron default).
    #[arg(long, value_enum)]
    pub platform: Option<PlatformArg>,
    /// Force the project kind instead of detecting it (xtool-ios, swiftpm-macos, cargo-macos,
    /// electron).
    #[arg(long)]
    pub kind: Option<String>,
    /// Target triple override (Electron: linux, aarch64-apple-darwin, x86_64-apple-darwin,
    /// universal-apple-darwin).
    #[arg(long)]
    pub triple: Option<String>,
    /// Sign the result with rcodesign per [sign] in macbox.toml.
    #[arg(long)]
    pub sign: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(std::iter::once("macbox").chain(args.iter().copied())).expect("parses")
    }

    #[test]
    fn clap_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn global_flags_anywhere() {
        let c = parse(&[
            "status",
            "--json",
            "--backend",
            "sim-ssh",
            "-vv",
            "--config",
            "x.toml",
        ]);
        assert!(c.json);
        assert_eq!(c.backend, BackendKind::SimSsh);
        assert_eq!(c.verbose, 2);
        assert_eq!(c.config.as_deref(), Some(std::path::Path::new("x.toml")));
        assert!(matches!(c.command, Command::Status));
    }

    #[test]
    fn vphone_subcommands_parse() {
        match parse(&[
            "vphone",
            "create",
            "--ipsw",
            "a.ipsw",
            "--cloudos",
            "c.ipsw",
        ])
        .command
        {
            Command::Vphone(VphoneCmd::Create {
                ipsw,
                cloudos,
                name,
                vms,
                output,
            }) => {
                assert_eq!((ipsw.as_str(), cloudos.as_str()), ("a.ipsw", "c.ipsw"));
                assert_eq!(
                    (name.as_str(), vms.as_str(), output),
                    ("myphone", "vms", None)
                );
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            parse(&["vphone", "check"]).command,
            Command::Vphone(VphoneCmd::Check)
        ));
        assert!(matches!(
            parse(&["vphone", "boot", "--force"]).command,
            Command::Vphone(VphoneCmd::Boot { force: true })
        ));
        assert!(Cli::try_parse_from(["macbox", "vphone", "create", "--ipsw", "a"]).is_err());
    }

    #[test]
    fn backend_default_is_vphone() {
        // MACBOX_BACKEND may be set in the developer's shell; only assert when it is not.
        if std::env::var_os("MACBOX_BACKEND").is_none() {
            assert_eq!(parse(&["boot"]).backend, BackendKind::Vphone);
        }
        assert!(Cli::try_parse_from(["macbox", "--backend", "android", "boot"]).is_err());
        assert_eq!(
            parse(&["--backend", "darling", "boot"]).backend,
            BackendKind::Darling
        );
    }

    #[test]
    fn machost_backend_and_release_parse() {
        let c = parse(&[
            "--backend",
            "machost",
            "--host-url",
            "http://127.0.0.1:7420",
            "--host-udid",
            "ABC",
            "tap",
            "1",
            "2",
        ]);
        assert_eq!(c.backend, BackendKind::Machost);
        assert_eq!(c.host_url.as_deref(), Some("http://127.0.0.1:7420"));
        assert_eq!(c.host_udid, "ABC");
        if std::env::var_os("MACBOX_HOST_UDID").is_none() {
            assert_eq!(parse(&["status"]).host_udid, "booted");
        }
        let c = parse(&[
            "release",
            "proj",
            "--scheme",
            "App",
            "--export-method",
            "ad-hoc",
            "--build-setting",
            "A=1",
            "--provisioning-profile",
            "com.x=Prof",
            "--platform",
            "macos",
        ]);
        match c.command {
            Command::Release(a) => {
                assert_eq!(a.project_dir, std::path::PathBuf::from("proj"));
                assert_eq!(a.scheme, "App");
                assert_eq!(a.export_method, "ad-hoc");
                assert_eq!(a.build_settings, vec![("A".into(), "1".into())]);
                assert_eq!(
                    a.provisioning_profiles,
                    vec![("com.x".into(), "Prof".into())]
                );
                assert_eq!(a.platform, crate::release::ReleasePlatform::Macos);
                assert_eq!(a.timeout, 3600);
            }
            other => panic!("{other:?}"),
        }
        // --scheme is required; a lone auth-key flag needs its partners.
        assert!(Cli::try_parse_from(["macbox", "release"]).is_err());
        assert!(Cli::try_parse_from([
            "macbox",
            "release",
            "--scheme",
            "A",
            "--auth-key-path",
            "/k.p8"
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "macbox",
            "release",
            "--scheme",
            "A",
            "--build-setting",
            "x"
        ])
        .is_err());
    }

    #[test]
    fn tap_and_swipe() {
        match parse(&["tap", "10", "20.5"]).command {
            Command::Tap { x, y } => assert_eq!((x, y), (10.0, 20.5)),
            other => panic!("{other:?}"),
        }
        match parse(&["swipe", "1", "2", "3", "-4", "--duration", "1.5"]).command {
            Command::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration,
            } => {
                assert_eq!((x1, y1, x2, y2, duration), (1.0, 2.0, 3.0, -4.0, 1.5))
            }
            other => panic!("{other:?}"),
        }
        match parse(&["swipe", "1", "2", "3", "4"]).command {
            Command::Swipe { duration, .. } => assert_eq!(duration, 0.3),
            other => panic!("{other:?}"),
        }
        assert!(Cli::try_parse_from(["macbox", "tap", "1"]).is_err());
        assert!(Cli::try_parse_from(["macbox", "tap", "a", "b"]).is_err());
    }

    #[test]
    fn build_args() {
        match parse(&["build", "--release", "--ipa", "--platform", "ios", "--sign"]).command {
            Command::Build(b) => {
                assert_eq!(b.dir, PathBuf::from("."));
                assert!(b.release && b.ipa && b.sign);
                assert_eq!(b.platform, Some(PlatformArg::Ios));
            }
            other => panic!("{other:?}"),
        }
        match parse(&["build", "proj", "--kind", "cargo-macos"]).command {
            Command::Build(b) => {
                assert_eq!(b.dir, PathBuf::from("proj"));
                assert_eq!(b.kind.as_deref(), Some("cargo-macos"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn config_and_snapshot() {
        assert!(matches!(
            parse(&["config", "show"]).command,
            Command::Config(ConfigCmd::Show)
        ));
        match parse(&["config", "init", "--force", "-o", "a.toml"]).command {
            Command::Config(ConfigCmd::Init { output, force }) => {
                assert!(force);
                assert_eq!(output, Some(PathBuf::from("a.toml")));
            }
            other => panic!("{other:?}"),
        }
        match parse(&["snapshot", "save", "ready"]).command {
            Command::Snapshot(SnapshotCmd::Save { name }) => assert_eq!(name, "ready"),
            other => panic!("{other:?}"),
        }
        assert!(Cli::try_parse_from(["macbox", "snapshot"]).is_err());
    }

    #[test]
    fn logs_defaults_and_overrides() {
        match parse(&["logs"]).command {
            Command::Logs {
                process,
                seconds,
                limit,
            } => {
                assert_eq!((process, seconds, limit), (None, 5.0, 500));
            }
            other => panic!("{other:?}"),
        }
        match parse(&[
            "logs",
            "--process",
            "SpringBoard",
            "--seconds",
            "2",
            "--limit",
            "10",
        ])
        .command
        {
            Command::Logs {
                process,
                seconds,
                limit,
            } => {
                assert_eq!(
                    (process.as_deref(), seconds, limit),
                    (Some("SpringBoard"), 2.0, 10)
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn misc_commands() {
        match parse(&["screenshot", "-o", "s.jpg"]).command {
            Command::Screenshot { output } => assert_eq!(output, Some(PathBuf::from("s.jpg"))),
            other => panic!("{other:?}"),
        }
        match parse(&["ui-tree", "--depth", "3"]).command {
            Command::UiTree { depth, raw } => assert_eq!((depth, raw), (Some(3), false)),
            other => panic!("{other:?}"),
        }
        match parse(&["press", "Add note", "--role", "Button"]).command {
            Command::Press { target, role } => {
                assert_eq!(
                    (target.as_str(), role.as_deref()),
                    ("Add note", Some("Button"))
                )
            }
            other => panic!("{other:?}"),
        }
        match parse(&["set-text", "path:0/0/2", "Buy milk"]).command {
            Command::SetText { target, text, role } => {
                assert_eq!(
                    (target.as_str(), text.as_str(), role),
                    ("path:0/0/2", "Buy milk", None)
                )
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            parse(&["ui-tree", "--raw"]).command,
            Command::UiTree { raw: true, .. }
        ));
        match parse(&["tap-element", "Log in"]).command {
            Command::TapElement { text } => assert_eq!(text, "Log in"),
            other => panic!("{other:?}"),
        }
        match parse(&["install", "App.ipa", "--platform", "ios"]).command {
            Command::Install { path, platform } => {
                assert_eq!(path, PathBuf::from("App.ipa"));
                assert_eq!(platform, Some(PlatformArg::Ios));
            }
            other => panic!("{other:?}"),
        }
        match parse(&["notarize", "A.app", "--staple"]).command {
            Command::Notarize { staple, .. } => assert!(staple),
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse(&["mcp"]).command, Command::Mcp));
        assert!(matches!(
            parse(&["type", "hello world"]).command,
            Command::Type { .. }
        ));
        assert!(matches!(
            parse(&["button", "home"]).command,
            Command::Button { .. }
        ));
        assert!(Cli::try_parse_from(["macbox"]).is_err());
    }

    #[test]
    fn bench_view_serve_and_electron() {
        match parse(&[
            "bench",
            "--runs",
            "5",
            "--warmup",
            "0",
            "--scenario",
            "boot",
            "--scenario",
            "screenshot,ui-tree",
            "--tap",
            "10,20",
            "--out",
            "r.json",
        ])
        .command
        {
            Command::Bench(b) => {
                assert_eq!((b.runs, b.warmup), (Some(5), Some(0)));
                assert_eq!(b.scenarios, ["boot", "screenshot,ui-tree"]);
                assert_eq!(b.tap.as_deref(), Some("10,20"));
                assert_eq!(b.out, Some(PathBuf::from("r.json")));
                assert!(b.compare.is_empty());
            }
            other => panic!("{other:?}"),
        }
        match parse(&["bench", "--compare", "a.json", "b.json"]).command {
            Command::Bench(b) => assert_eq!(b.compare.len(), 2),
            other => panic!("{other:?}"),
        }
        match parse(&["view"]).command {
            Command::View(v) => {
                assert_eq!(v.listen.to_string(), "127.0.0.1:7701");
                assert!(!v.allow_remote);
            }
            other => panic!("{other:?}"),
        }
        match parse(&["serve", "--insecure-dev", "--listen", "127.0.0.1:0"]).command {
            Command::Serve(s) => {
                assert!(s.insecure_dev);
                assert_eq!(s.listen.unwrap().port(), 0);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            parse(&["--backend", "electron", "status"]).backend,
            BackendKind::Electron
        );
        match parse(&["build", "--platform", "linux"]).command {
            Command::Build(b) => assert_eq!(b.platform, Some(PlatformArg::Linux)),
            other => panic!("{other:?}"),
        }
    }

    const PUBLISH_REQUIRED: [&str; 8] = [
        "publish",
        "My.app",
        "--profile",
        "a.mobileprovision",
        "--p12",
        "d.p12",
        "--p12-password-env",
        "P12_PW",
    ];

    fn publish(extra: &[&str]) -> PublishArgs {
        let args: Vec<&str> = PUBLISH_REQUIRED.iter().chain(extra).copied().collect();
        match parse(&args).command {
            Command::Publish(p) => *p,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn publish_minimal_defaults() {
        let p = publish(&[]);
        assert_eq!(p.app, PathBuf::from("My.app"));
        assert_eq!(p.profile, PathBuf::from("a.mobileprovision"));
        assert_eq!(p.p12, PathBuf::from("d.p12"));
        assert_eq!(p.p12_password_env, "P12_PW");
        assert!(p.icon.is_none() && p.xcode.is_none() && p.output.is_none());
        assert_eq!(p.uses_non_exempt_encryption, None);
        assert!(!p.dry_run && !p.submit_for_review && !p.submit_beta_review && !p.no_wait);
        assert!(p.app_id.is_none() && p.bundle_id.is_none());
        assert!(p.testflight_groups.is_empty());
        assert_eq!(p.what_to_test_locale, "en-US");
    }

    #[test]
    fn publish_all_flags() {
        let p = publish(&[
            "--icon",
            "icon.png",
            "--xcode",
            "Xcode.app",
            "--uses-non-exempt-encryption",
            "false",
            "--dry-run",
            "-o",
            "out.ipa",
            "--rcodesign",
            "/opt/rcodesign",
            "--asc-key-id",
            "KEY123",
            "--asc-issuer-id",
            "ISS",
            "--asc-key-file",
            "AuthKey_KEY123.p8",
            "--bundle-id",
            "com.example.app",
            "--testflight-group",
            "Internal",
            "--testflight-group",
            "QA team",
            "--what-to-test",
            "Login flow",
            "--what-to-test-locale",
            "de-DE",
            "--submit-beta-review",
            "--submit-for-review",
            "--json",
        ]);
        assert_eq!(p.icon, Some(PathBuf::from("icon.png")));
        assert_eq!(p.xcode, Some(PathBuf::from("Xcode.app")));
        assert_eq!(p.uses_non_exempt_encryption, Some(false));
        assert!(p.dry_run && p.submit_beta_review && p.submit_for_review);
        assert_eq!(p.output, Some(PathBuf::from("out.ipa")));
        assert_eq!(p.rcodesign, Some(PathBuf::from("/opt/rcodesign")));
        assert_eq!(p.asc_key_id.as_deref(), Some("KEY123"));
        assert_eq!(p.asc_issuer_id.as_deref(), Some("ISS"));
        assert_eq!(p.asc_key_file, Some(PathBuf::from("AuthKey_KEY123.p8")));
        assert_eq!(p.bundle_id.as_deref(), Some("com.example.app"));
        assert_eq!(p.testflight_groups, ["Internal", "QA team"]);
        assert_eq!(p.what_to_test.as_deref(), Some("Login flow"));
        assert_eq!(p.what_to_test_locale, "de-DE");
        assert_eq!(
            publish(&["--uses-non-exempt-encryption", "true", "--app-id", "123"])
                .uses_non_exempt_encryption,
            Some(true)
        );
    }

    #[test]
    fn publish_rejects_bad_combinations() {
        let try_publish = |extra: &[&str]| {
            let args: Vec<&str> = std::iter::once("macbox")
                .chain(PUBLISH_REQUIRED)
                .chain(extra.iter().copied())
                .collect();
            Cli::try_parse_from(args)
        };
        assert!(try_publish(&[]).is_ok());
        // Required inputs.
        assert!(Cli::try_parse_from(["macbox", "publish", "My.app"]).is_err());
        assert!(Cli::try_parse_from([
            "macbox",
            "publish",
            "My.app",
            "--profile",
            "a",
            "--p12",
            "b"
        ])
        .is_err());
        // --app-id and --bundle-id select the same thing.
        assert!(try_publish(&["--app-id", "1", "--bundle-id", "com.x"]).is_err());
        // Only true/false.
        assert!(try_publish(&["--uses-non-exempt-encryption", "maybe"]).is_err());
        assert!(try_publish(&["--uses-non-exempt-encryption"]).is_err());
        // TestFlight / review steps need the processed build.
        for extra in [
            &["--no-wait", "--submit-for-review"][..],
            &["--no-wait", "--testflight-group", "G"],
            &["--no-wait", "--what-to-test", "x"],
            &["--no-wait", "--submit-beta-review"],
        ] {
            assert!(try_publish(extra).is_err(), "{extra:?}");
        }
        assert!(try_publish(&["--no-wait"]).is_ok());
        // Icon sources: a PNG or a precompiled catalog, not both; extras need the catalog.
        assert!(try_publish(&["--icon", "i.png", "--assets-car", "A.car"]).is_err());
        assert!(try_publish(&["--partial-info-plist", "p.plist"]).is_err());
        assert!(try_publish(&["--icon-file", "AppIcon60x60@2x.png"]).is_err());
        let p =
            match Cli::try_parse_from(std::iter::once("macbox").chain(PUBLISH_REQUIRED).chain([
                "--assets-car",
                "A.car",
                "--partial-info-plist",
                "p.plist",
                "--icon-file",
                "a.png",
                "--icon-file",
                "b.png",
            ]))
            .unwrap()
            .command
            {
                Command::Publish(p) => p,
                other => panic!("{other:?}"),
            };
        assert_eq!(p.assets_car, Some(PathBuf::from("A.car")));
        assert_eq!(p.partial_info_plist, Some(PathBuf::from("p.plist")));
        assert_eq!(
            p.icon_files,
            [PathBuf::from("a.png"), PathBuf::from("b.png")]
        );
    }
}
