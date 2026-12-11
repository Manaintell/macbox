//! Subcommand implementations.
//!
//! Configuration and the device backend are created lazily per command: `config init` and
//! `bench --compare` never read a config file, and toolchain commands (`doctor`, `build`,
//! `sign`, `notarize`) never construct a backend.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use macbox_build::{BuildRequest, ProjectKind};
use macbox_core::{
    ActionPath, Artifact, DeviceBackend, ElementHit, ElementTarget, Error, ImageFormat, LogLine,
    LogQuery, MacboxConfig, Platform, Point, Swipe, TargetKey, UiNode,
};
use macbox_darling::{DarlingBackend, DarlingConfig};
use macbox_electron::{ElectronBackend, ElectronBackendConfig};
use macbox_remote::SimctlBackend;
use macbox_vphone::VphoneBackend;
use serde_json::{json, Value};

use crate::cli::{BackendKind, BuildArgs, Cli, Command, ConfigCmd, SnapshotCmd, VphoneCmd};
use crate::exit;
use crate::{bench, caps, publish, release, serve, view};
use macbox_hostclient::MacHostBackend;

/// What a successful command prints, and its exit code.
#[derive(Debug)]
pub struct Outcome {
    /// Printed with `--json`.
    pub json: Value,
    /// Printed otherwise (nothing if empty).
    pub text: String,
    /// Exit code (non-zero e.g. when `doctor` finds problems).
    pub code: u8,
}

impl Outcome {
    /// A successful outcome (exit code 0).
    pub fn new(json: Value, text: impl Into<String>) -> Self {
        Outcome {
            json,
            text: text.into(),
            code: exit::OK,
        }
    }

    /// Nothing to print (used by `mcp`, `view` and `serve`, which own stdout while running).
    pub fn silent() -> Self {
        Outcome {
            json: Value::Null,
            text: String::new(),
            code: exit::OK,
        }
    }

    /// Write the result to stdout.
    pub fn print(&self, json: bool) -> std::io::Result<()> {
        let mut out = std::io::stdout().lock();
        if json {
            if !self.json.is_null() {
                serde_json::to_writer_pretty(&mut out, &self.json)?;
                writeln!(out)?;
            }
        } else if !self.text.is_empty() {
            writeln!(out, "{}", self.text.trim_end())?;
        }
        out.flush()
    }
}

/// A constructed device backend. The concrete vphone type is kept for vphone-only commands.
enum Device {
    Vphone(Arc<VphoneBackend>),
    Sim(Arc<SimctlBackend>),
    Electron(Arc<ElectronBackend>),
    Darling(Arc<DarlingBackend>),
    MacHost(Arc<MacHostBackend>),
}

impl Device {
    fn backend(&self) -> Arc<dyn DeviceBackend> {
        match self {
            Device::Vphone(b) => b.clone(),
            Device::Sim(b) => b.clone(),
            Device::Electron(b) => b.clone(),
            Device::Darling(b) => b.clone(),
            Device::MacHost(b) => b.clone(),
        }
    }
}

/// Load `--config PATH`, or discover macbox.toml.
pub fn load_config(path: Option<&Path>) -> macbox_core::Result<MacboxConfig> {
    match path {
        Some(p) => MacboxConfig::load(p),
        None => MacboxConfig::discover(),
    }
}

fn make_device(
    kind: BackendKind,
    cfg: &MacboxConfig,
    host: &release::HostOpts,
) -> macbox_core::Result<Device> {
    Ok(match kind {
        BackendKind::Vphone => Device::Vphone(Arc::new(VphoneBackend::new(cfg.vphone.clone()))),
        BackendKind::Sim => {
            Device::Sim(Arc::new(SimctlBackend::local(cfg.remote.simulator.clone())))
        }
        BackendKind::SimSsh => Device::Sim(Arc::new(SimctlBackend::ssh(cfg.remote.clone())?)),
        BackendKind::Electron => Device::Electron(Arc::new(ElectronBackend::new(
            ElectronBackendConfig::default(),
        ))),
        BackendKind::Darling => Device::Darling(Arc::new(DarlingBackend::new(darling_config()))),
        BackendKind::Machost => Device::MacHost(Arc::new(release::machost_backend(host)?)),
    })
}

/// The darling backend in detached-session mode: every `macbox` command is its own process, so
/// Xvfb, apps and their logs live outside it (see `macbox_darling::session`).
/// `MACBOX_DARLING_DISPLAY` selects an existing X display (it must run without MIT-SHM).
fn darling_config() -> DarlingConfig {
    DarlingConfig {
        state_dir: Some(macbox_darling::default_state_dir()),
        display: std::env::var("MACBOX_DARLING_DISPLAY")
            .ok()
            .filter(|d| !d.trim().is_empty()),
        ..DarlingConfig::default()
    }
}

/// The electron backend keeps the app inside this process (installing only records the
/// executable; the app dies with the process), so one-shot device commands other than
/// `status` cannot work across `macbox` invocations.
fn electron_one_shot_error(cmd: &Command) -> Option<Error> {
    let what = match cmd {
        Command::Status => return None,
        Command::Boot => "boot",
        Command::Install { .. } => "install",
        Command::Launch { .. } => "launch",
        Command::Terminate { .. } => "terminate",
        Command::Screenshot { .. } => "screenshot",
        Command::Tap { .. } => "tap",
        Command::TapElement { .. } => "tap-element",
        Command::Swipe { .. } => "swipe",
        Command::Type { .. } => "type",
        Command::Press { .. } => "press",
        Command::SetText { .. } => "set-text",
        Command::Button { .. } => "button",
        Command::UiTree { .. } => "ui-tree",
        Command::Logs { .. } => "logs",
        Command::Shutdown => "shutdown",
        _ => return None,
    };
    Some(Error::unsupported(
        "electron",
        format!(
            "`macbox {what}` as a one-shot command: the electron backend runs the app inside the macbox \
             process, so state does not survive between invocations. Use `macbox --backend electron mcp`, \
             `macbox --backend electron view --install <linux-unpacked dir>`, `macbox serve` (sessions), \
             or `macbox --backend electron bench --artifact <dir>`"
        ),
    ))
}

/// Run one parsed command line.
pub async fn run(cli: Cli) -> anyhow::Result<Outcome> {
    let config_path = cli.config.clone();
    let cfg = || load_config(config_path.as_deref());
    let host = release::HostOpts {
        url: cli.host_url.clone(),
        udid: cli.host_udid.clone(),
        window_title: cli.host_window_title.clone(),
    };
    let device = |cfg: &MacboxConfig| make_device(cli.backend, cfg, &host);

    let out = match cli.command {
        Command::Config(ConfigCmd::Init { output, force }) => {
            let target = output
                .or(config_path.clone())
                .unwrap_or_else(|| PathBuf::from("macbox.toml"));
            config_init(&target, force)?
        }
        Command::Config(ConfigCmd::Show) => {
            let cfg = cfg()?;
            Outcome::new(serde_json::to_value(&cfg)?, cfg.to_toml())
        }
        Command::Doctor => doctor(&cfg()?).await,
        Command::Bench(args) if !args.compare.is_empty() => {
            bench::compare(&args.compare, args.markdown.as_deref())?
        }
        Command::Bench(args) => {
            let cfg = cfg()?;
            let dev = device(&cfg)?;
            let qemu = match &dev {
                Device::Vphone(_) => vphone_qemu(&cfg),
                _ => None,
            };
            if matches!(dev, Device::Electron(_))
                && args.scenarios.iter().any(|s| s.contains("boot"))
            {
                tracing::warn!(
                    "the boot scenario's prepare step shuts the electron backend down, which stops the app; \
                     later scenarios then have nothing on screen (run boot separately)"
                );
            }
            if let (Device::Electron(b), Some(art)) = (&dev, &args.artifact) {
                // Put the app on screen once so screenshot/ui-tree/tap measure something.
                prepare_electron(b.as_ref(), art).await?;
            }
            let backend = dev.backend();
            let out = bench::run(backend.clone(), &cfg, &args, qemu).await?;
            if matches!(dev, Device::Electron(_)) {
                let _ = backend.shutdown().await;
            }
            out
        }
        Command::View(args) => {
            let cfg = cfg()?;
            let dev = device(&cfg)?;
            let backend = dev.backend();
            let out = view::view(backend.clone(), &args, cli.json).await;
            if matches!(dev, Device::Electron(_)) {
                // Our app and Xvfb; other backends' devices are left as they were.
                let _ = backend.shutdown().await;
            }
            out?
        }
        Command::Serve(args) => serve::serve(config_path.as_deref(), &args, cli.json).await?,
        Command::Publish(args) => publish::run(&args).await?,
        Command::Release(args) => release::run(&args, &host).await?,
        Command::Build(args) => build(&cfg()?, args).await?,
        Command::Sign { path, platform } => {
            let cfg = cfg()?;
            let platform = platform
                .map(Platform::from)
                .unwrap_or_else(|| infer_platform(&path));
            let art = Artifact {
                path,
                platform,
                bundle_id: None,
                signed: false,
            };
            let signed = macbox_build::sign(&cfg.sign, &art).await?;
            Outcome::new(
                serde_json::to_value(&signed)?,
                format!("signed {}", signed.path.display()),
            )
        }
        Command::Notarize { path, staple } => {
            let cfg = cfg()?;
            macbox_build::notarize(&cfg.sign, &path, staple).await?;
            let what = if staple {
                "notarized and stapled"
            } else {
                "notarized"
            };
            Outcome::new(
                json!({"path": path, "notarized": true, "stapled": staple}),
                format!("{what} {}", path.display()),
            )
        }
        Command::Mcp => {
            let cfg = cfg()?;
            let dev = device(&cfg)?;
            serve_mcp(cfg, dev.backend()).await?;
            Outcome::silent()
        }
        Command::Vphone(cmd) => vphone_cmd(&cfg()?, cmd).await?,
        Command::Snapshot(SnapshotCmd::Save { name }) => {
            let cfg = cfg()?;
            match device(&cfg)? {
                Device::Vphone(b) => {
                    b.save_snapshot(&name).await?;
                    Outcome::new(
                        json!({"snapshot": name, "saved": true}),
                        format!("saved snapshot '{name}'"),
                    )
                }
                other => {
                    return Err(Error::unsupported(
                        other.backend().name(),
                        "snapshot save (vphone backend only)",
                    )
                    .into());
                }
            }
        }
        other => {
            let cfg = cfg()?;
            let dev = device(&cfg)?;
            if matches!(dev, Device::Electron(_)) {
                if let Some(e) = electron_one_shot_error(&other) {
                    return Err(e.into());
                }
            }
            device_command(dev.backend().as_ref(), other).await?
        }
    };
    Ok(out)
}

/// The QEMU binary a vphone launch would use (recorded in bench reports), best effort.
fn vphone_qemu(cfg: &MacboxConfig) -> Option<PathBuf> {
    let host = macbox_vphone::caps::detect(&cfg.vphone);
    let opts = macbox_vphone::LaunchOptions::from_env().ok()?;
    macbox_vphone::launcher::plan(&cfg.vphone, &opts, &host)
        .ok()?
        .qemu
}

/// Install a Linux Electron build and launch it (electron ignores bundle ids).
async fn prepare_electron(b: &ElectronBackend, path: &Path) -> anyhow::Result<()> {
    let art = Artifact {
        path: path.to_path_buf(),
        platform: Platform::Linux,
        bundle_id: None,
        signed: false,
    };
    b.install(&art)
        .await
        .with_context(|| format!("installing {}", path.display()))?;
    b.launch("").await.context("launching the Electron app")?;
    Ok(())
}

/// Default config file contents.
pub fn default_config_text() -> String {
    format!(
        "# macbox configuration. Every section and key is optional; the values below are the defaults.\n\
         # See `macbox config show` for the effective configuration (env overrides applied).\n\n{}",
        MacboxConfig::default().to_toml()
    )
}

/// Write a default macbox.toml at `path`; refuse to overwrite unless `force`.
pub fn config_init(path: &Path, force: bool) -> anyhow::Result<Outcome> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true);
    if force {
        opts.create(true).truncate(true);
    } else {
        opts.create_new(true);
    }
    let mut f = match opts.open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(Error::Config(format!(
                "{} already exists (use --force to overwrite)",
                path.display()
            ))
            .into());
        }
        Err(e) => {
            return Err(
                anyhow::Error::new(Error::Io(e)).context(format!("writing {}", path.display()))
            )
        }
    };
    f.write_all(default_config_text().as_bytes())
        .map_err(Error::Io)?;
    Ok(Outcome::new(
        json!({"path": path, "written": true}),
        format!("wrote {}", path.display()),
    ))
}

/// `macbox vphone check|create|boot`.
async fn vphone_cmd(cfg: &MacboxConfig, cmd: VphoneCmd) -> anyhow::Result<Outcome> {
    use macbox_vphone::prep;
    let vcfg = cfg.vphone.clone();
    let facts = {
        let v = vcfg.clone();
        tokio::task::spawn_blocking(move || prep::detect(&v)).await?
    };
    match cmd {
        VphoneCmd::Check => {
            let run = prep::run_checks(&vcfg, &facts);
            let create = prep::create_checks(&facts);
            let (run_ok, create_ok) = (prep::all_ok(&run), prep::all_ok(&create));
            let text = format!(
                "{}\n{}\nrun a VM here: {}\ncreate a VM here: {}",
                prep::render("run a VM bundle", &run),
                prep::render("create a VM from IPSWs", &create),
                if run_ok { "yes" } else { "no" },
                if create_ok { "yes" } else { "no" },
            );
            Ok(Outcome {
                json: json!({"run_ok": run_ok, "create_ok": create_ok, "run": run, "create": create, "facts": facts}),
                text,
                code: if run_ok { exit::OK } else { exit::ERROR },
            })
        }
        VphoneCmd::Create {
            ipsw,
            cloudos,
            name,
            vms,
            output,
        } => {
            let ios = prep::validate_ipsw(prep::IpswKind::Ios, &ipsw)?;
            let cos = prep::validate_ipsw(prep::IpswKind::CloudOs, &cloudos)?;
            let steps = prep::create_plan(&vms, &name, &ios, &cos);
            let script = prep::plan_script(&steps);
            let checks = prep::create_checks(&facts);
            let ok = prep::all_ok(&checks);
            let mut text = String::new();
            for w in ios.warnings.iter().chain(&cos.warnings) {
                let _ = writeln!(text, "warning: {w}");
            }
            text.push_str(&prep::render("create a VM from IPSWs", &checks));
            match &output {
                Some(p) => {
                    std::fs::write(p, &script).with_context(|| format!("write {}", p.display()))?;
                    let _ = writeln!(text, "wrote the plan to {}", p.display());
                }
                None => text.push_str(&script),
            }
            Ok(Outcome {
                json: json!({"ok": ok, "ipsw": ios, "cloudos": cos, "checks": checks, "steps": steps, "output": output}),
                text,
                code: if ok { exit::OK } else { exit::ERROR },
            })
        }
        VphoneCmd::Boot { force } => {
            let run = prep::run_checks(&vcfg, &facts);
            if !prep::all_ok(&run) && !force {
                return Err(Error::Config(format!(
                    "preflight failed (use --force to boot anyway):\n{}",
                    prep::render("run a VM bundle", &run)
                ))
                .into());
            }
            let b = VphoneBackend::new(vcfg);
            b.boot().await?;
            Ok(Outcome::new(
                json!({"booted": true, "preflight": run}),
                "vphone: booted".to_string(),
            ))
        }
    }
}

async fn doctor(cfg: &MacboxConfig) -> Outcome {
    let checks = macbox_build::doctor(cfg).await;
    let host = caps::probe(cfg).await;
    let ok = checks.iter().all(|c| c.ok);
    let mut text = String::new();
    for c in &checks {
        let _ = writeln!(
            text,
            "[{}] {}: {}",
            if c.ok { " ok " } else { "FAIL" },
            c.name,
            c.detail
        );
        if !c.ok && !c.hint.is_empty() {
            let _ = writeln!(text, "       hint: {}", c.hint);
        }
    }
    let _ = writeln!(
        text,
        "{}",
        if ok {
            "all checks passed"
        } else {
            "some checks failed"
        }
    );
    // Informational: capabilities never change `ok` or the exit code.
    text.push('\n');
    text.push_str(&caps::to_text(&cfg.vphone, host.as_ref()));
    // Informational too: real-iOS preflight (run a bundle / create one from IPSWs).
    let v = cfg.vphone.clone();
    let prep = tokio::task::spawn_blocking(move || {
        let facts = macbox_vphone::prep::detect(&v);
        (
            macbox_vphone::prep::run_checks(&v, &facts),
            macbox_vphone::prep::create_checks(&facts),
        )
    })
    .await
    .ok();
    if let Some((run, create)) = &prep {
        text.push('\n');
        text.push_str(&macbox_vphone::prep::render("vphone: run a VM bundle", run));
        text.push_str(&macbox_vphone::prep::render(
            "vphone: create a VM from IPSWs",
            create,
        ));
    }
    Outcome {
        json: json!({
            "ok": ok,
            "checks": checks,
            "capabilities": caps::to_json(&cfg.vphone, host.as_ref()),
            "vphone_preflight": prep.map(|(run, create)| json!({"run": run, "create": create})),
        }),
        text,
        code: if ok { exit::OK } else { exit::ERROR },
    }
}

/// `ios or macos` for messages.
fn platform_list(kind: ProjectKind) -> String {
    kind.platforms()
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join(" or ")
}

/// Resolve `--kind` / `--platform` / `--triple` into a project kind (None = let macbox-build
/// detect) and the triple to build with (`--platform macos` on an Electron project selects
/// `aarch64-apple-darwin`).
fn resolve_kind(args: &BuildArgs) -> macbox_core::Result<(Option<ProjectKind>, Option<String>)> {
    let kind = args
        .kind
        .as_deref()
        .map(str::parse::<ProjectKind>)
        .transpose()?;
    let Some(platform) = args.platform.map(Platform::from) else {
        return Ok((kind, args.triple.clone()));
    };
    let kind = match kind {
        Some(k) => k,
        None => macbox_build::detect(&args.dir)?,
    };
    if !kind.platforms().contains(&platform) {
        return Err(Error::Config(format!(
            "{} is a {kind} project, which builds for {}, not {platform}",
            args.dir.display(),
            platform_list(kind)
        )));
    }
    let triple = match &args.triple {
        Some(t) => {
            let got = kind.platform_for(Some(t))?;
            if got != platform {
                return Err(Error::Config(format!(
                    "--triple {t} builds for {got}, but --platform {platform} was requested"
                )));
            }
            Some(t.clone())
        }
        None => kind.triple_for_platform(platform).map(str::to_string),
    };
    Ok((Some(kind), triple))
}

async fn build(cfg: &MacboxConfig, args: BuildArgs) -> anyhow::Result<Outcome> {
    let (kind, triple) = resolve_kind(&args)?;
    if args.sign {
        // Refuse before a long build whose result cannot be signed.
        let k = match kind {
            Some(k) => k,
            None => macbox_build::detect(&args.dir)?,
        };
        if k.platform_for(triple.as_deref())? == Platform::Linux {
            return Err(Error::Config(
                "--sign: this build produces a Linux artifact; code signing applies to Apple \
                 (ios/macos) artifacts only (build with --platform macos to get a signable .app)"
                    .into(),
            )
            .into());
        }
    }
    let req = BuildRequest {
        kind,
        project_dir: args.dir,
        release: args.release,
        ipa: args.ipa,
        triple,
    };
    let mut art = macbox_build::build(cfg, &req).await?;
    if args.sign {
        art = macbox_build::sign(&cfg.sign, &art).await?;
    }
    let text = format!(
        "built {} ({}{}{})",
        art.path.display(),
        art.platform,
        art.bundle_id
            .as_deref()
            .map(|b| format!(", {b}"))
            .unwrap_or_default(),
        if art.signed { ", signed" } else { "" }
    );
    Ok(Outcome::new(serde_json::to_value(&art)?, text))
}

/// Guess an artifact's platform: `.ipa` and iOS-layout `.app` (Info.plist at the root) are iOS;
/// macOS-layout `.app` (Contents/Info.plist) is macOS; any other directory is an unpacked Linux
/// build (Electron's `linux-unpacked/`). `None` for anything else (e.g. a bare binary).
pub fn infer_platform_opt(path: &Path) -> Option<Platform> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "ipa" => Some(Platform::Ios),
        "app" if path.join("Contents").is_dir() => Some(Platform::Macos),
        "app" => Some(Platform::Ios),
        _ if path.is_dir() => Some(Platform::Linux),
        _ => None,
    }
}

/// The platform `sign` assumes: `.ipa` and iOS-layout `.app` are iOS; everything else
/// (macOS `.app`, `.framework`, `.bundle`, `.appex`, bare Mach-O) is macOS. Unlike
/// [`infer_platform_opt`], a plain directory is never taken as a Linux build: rcodesign signs
/// many Apple bundle directories.
pub fn infer_platform(path: &Path) -> Platform {
    match infer_platform_opt(path) {
        Some(Platform::Ios) => Platform::Ios,
        _ => Platform::Macos,
    }
}

/// File extension matching a screenshot format.
pub fn format_ext(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
    }
}

/// `screenshot.png` / `screenshot.jpg` in the current directory.
pub fn default_screenshot_path(f: ImageFormat) -> PathBuf {
    PathBuf::from(format!("screenshot.{}", format_ext(f)))
}

/// Does `path`'s extension agree with `f`? (No extension counts as agreeing.)
pub fn ext_matches(path: &Path, f: ImageFormat) -> bool {
    match path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
    {
        None => true,
        Some(e) => match f {
            ImageFormat::Png => e == "png",
            ImageFormat::Jpeg => e == "jpg" || e == "jpeg",
        },
    }
}

/// Copy of `node` with everything below `depth` levels removed (0 = root only).
pub fn prune(node: &UiNode, depth: usize) -> UiNode {
    let mut n = UiNode {
        children: Vec::new(),
        ..node.clone()
    };
    if depth > 0 {
        n.children = node.children.iter().map(|c| prune(c, depth - 1)).collect();
    }
    n
}

/// Indented one-line-per-node rendering of a UI tree.
pub fn render_tree(node: &UiNode) -> String {
    fn go(n: &UiNode, level: usize, out: &mut String) {
        let _ = write!(out, "{}{}", "  ".repeat(level), n.role);
        if let Some(l) = &n.label {
            let _ = write!(out, " {l:?}");
        }
        if let Some(i) = &n.identifier {
            let _ = write!(out, " id={i:?}");
        }
        if let Some(v) = &n.value {
            let _ = write!(out, " value={v:?}");
        }
        let f = n.frame;
        let _ = write!(out, " [{} {} {}x{}]", f.x, f.y, f.width, f.height);
        if !n.enabled {
            out.push_str(" disabled");
        }
        if !n.visible {
            out.push_str(" hidden");
        }
        out.push('\n');
        for c in &n.children {
            go(c, level + 1, out);
        }
    }
    let mut s = String::new();
    go(node, 0, &mut s);
    s
}

/// `timestamp [level] process: message` per line.
pub fn render_logs(lines: &[LogLine]) -> String {
    let mut s = String::new();
    for l in lines {
        if let Some(t) = &l.timestamp {
            let _ = write!(s, "{t} ");
        }
        if let Some(lv) = &l.level {
            let _ = write!(s, "[{lv}] ");
        }
        if let Some(p) = &l.process {
            let _ = write!(s, "{p}: ");
        }
        let _ = writeln!(s, "{}", l.message);
    }
    s
}

async fn device_command(b: &dyn DeviceBackend, cmd: Command) -> anyhow::Result<Outcome> {
    let name = b.name().to_string();
    let done = |action: &str, extra: Value, text: String| {
        let mut v = json!({"ok": true, "backend": name, "action": action});
        if let (Value::Object(m), Value::Object(e)) = (&mut v, extra) {
            m.extend(e);
        }
        Outcome::new(v, text)
    };
    Ok(match cmd {
        Command::Boot => {
            b.boot().await?;
            done("boot", json!({}), format!("{name}: booted"))
        }
        Command::Status => {
            let st = b.status().await?;
            let text = format!(
                "{}: {} ({})\n{}",
                st.backend,
                if st.ready { "ready" } else { "not ready" },
                st.platform,
                st.detail
            );
            Outcome::new(serde_json::to_value(&st)?, text)
        }
        Command::Install { path, platform } => {
            let platform = match platform
                .map(Platform::from)
                .or_else(|| infer_platform_opt(&path))
            {
                Some(p) => p,
                // Unknown layout: assume what the device runs.
                None => b.status().await?.platform,
            };
            let art = Artifact {
                path: path.clone(),
                platform,
                bundle_id: None,
                signed: false,
            };
            b.install(&art).await?;
            done(
                "install",
                json!({"path": path}),
                format!("installed {}", path.display()),
            )
        }
        Command::Launch { bundle_id } => {
            b.launch(&bundle_id).await?;
            done(
                "launch",
                json!({"bundle_id": bundle_id}),
                format!("launched {bundle_id}"),
            )
        }
        Command::Terminate { bundle_id } => {
            b.terminate(&bundle_id).await?;
            done(
                "terminate",
                json!({"bundle_id": bundle_id}),
                format!("terminated {bundle_id}"),
            )
        }
        Command::Screenshot { output } => {
            let shot = b.screenshot().await?;
            let path = output.unwrap_or_else(|| default_screenshot_path(shot.format));
            if !ext_matches(&path, shot.format) {
                tracing::warn!(
                    "{} has the wrong extension: the device returned {} data, written unconverted",
                    path.display(),
                    format_ext(shot.format)
                );
            }
            tokio::fs::write(&path, &shot.data)
                .await
                .map_err(Error::Io)
                .with_context(|| format!("writing {}", path.display()))?;
            let fmt = format_ext(shot.format);
            Outcome::new(
                json!({"path": path, "format": fmt, "width": shot.width, "height": shot.height, "bytes": shot.data.len()}),
                format!(
                    "wrote {} ({fmt}, {}x{})",
                    path.display(),
                    shot.width,
                    shot.height
                ),
            )
        }
        Command::Tap { x, y } => {
            check_coord("x", x)?;
            check_coord("y", y)?;
            b.tap(Point { x, y }).await?;
            done("tap", json!({"x": x, "y": y}), format!("tapped ({x}, {y})"))
        }
        Command::TapElement { text } => {
            let tree = b.ui_tree().await?;
            let node = find_element(&tree, &text)
                .ok_or_else(|| Error::NotFound(format!("no UI element with text {text:?}")))?;
            if node.frame.width <= 0.0 || node.frame.height <= 0.0 {
                return Err(Error::NotFound(format!(
                    "UI element {text:?} ({}) has an empty frame, so it is not on screen",
                    node.role
                ))
                .into());
            }
            let at = node.frame.center();
            let role = node.role.clone();
            b.tap(at).await?;
            done(
                "tap_element",
                json!({"text": text, "role": role, "x": at.x, "y": at.y}),
                format!("tapped {role} {text:?} at ({}, {})", at.x, at.y),
            )
        }
        Command::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration,
        } => {
            for (name, v) in [("x1", x1), ("y1", y1), ("x2", x2), ("y2", y2)] {
                check_coord(name, v)?;
            }
            if !(duration.is_finite() && duration > 0.0 && duration <= MAX_SWIPE_SECS) {
                return Err(Error::Config(format!(
                    "--duration must be > 0 and <= {MAX_SWIPE_SECS} seconds, got {duration}"
                ))
                .into());
            }
            b.swipe(Swipe {
                from: Point { x: x1, y: y1 },
                to: Point { x: x2, y: y2 },
                duration,
            })
            .await?;
            done(
                "swipe",
                json!({"from": {"x": x1, "y": y1}, "to": {"x": x2, "y": y2}, "duration": duration}),
                format!("swiped ({x1}, {y1}) -> ({x2}, {y2}) in {duration}s"),
            )
        }
        Command::Type { text } => {
            b.type_text(&text).await?;
            done(
                "type",
                json!({"chars": text.chars().count()}),
                format!("typed {} characters", text.chars().count()),
            )
        }
        Command::Button { name: button } => {
            b.press_button(&button).await?;
            done(
                "button",
                json!({"button": button}),
                format!("pressed {button}"),
            )
        }
        Command::Press { target, role } => {
            let t = element_target(&target, role);
            let hit = element_action(b, &t, None).await?;
            hit_outcome(&name, "press", &t, hit)
        }
        Command::SetText { target, text, role } => {
            let t = element_target(&target, role);
            let hit = element_action(b, &t, Some(&text)).await?;
            hit_outcome(&name, "set_text", &t, hit)
        }
        Command::UiTree { raw: true, .. } => {
            let ea = b.element_actions().ok_or_else(|| {
                Error::unsupported(
                    &name,
                    "ui-tree --raw (needs element actions: the darling backend with the macbox inspector)",
                )
            })?;
            let apps = ea.inspector_raw_tree().await?;
            let v: Vec<Value> = apps
                .into_iter()
                .map(|(id, tree)| json!({"bundle_id": id, "tree": tree}))
                .collect();
            let text = serde_json::to_string_pretty(&v)?;
            Outcome::new(json!({"apps": v}), text)
        }
        Command::UiTree { depth, .. } => {
            let tree = b.ui_tree().await?;
            let tree = match depth {
                Some(d) => prune(&tree, d),
                None => tree,
            };
            Outcome::new(serde_json::to_value(&tree)?, render_tree(&tree))
        }
        Command::Logs {
            process,
            seconds,
            limit,
        } => {
            if !(seconds.is_finite() && seconds > 0.0) {
                return Err(Error::Config(format!("--seconds must be > 0, got {seconds}")).into());
            }
            let lines = b
                .logs(&LogQuery {
                    process,
                    seconds,
                    limit,
                })
                .await?;
            Outcome::new(json!({"lines": lines}), render_logs(&lines))
        }
        Command::Shutdown => {
            b.shutdown().await?;
            done("shutdown", json!({}), format!("{name}: shut down"))
        }
        // Handled in `run`.
        Command::Doctor
        | Command::Config(_)
        | Command::Build(_)
        | Command::Sign { .. }
        | Command::Notarize { .. }
        | Command::Snapshot(_)
        | Command::Vphone(_)
        | Command::Mcp
        | Command::Bench(_)
        | Command::View(_)
        | Command::Serve(_)
        | Command::Publish(_)
        | Command::Release(_) => {
            return Err(anyhow::anyhow!("internal error: not a device command"))
        }
    })
}

#[cfg(feature = "mcp")]
async fn serve_mcp(cfg: MacboxConfig, backend: Arc<dyn DeviceBackend>) -> anyhow::Result<()> {
    tracing::info!(backend = backend.name(), "serving MCP on stdio");
    let server = macbox_mcp::MacboxServer::new(cfg, backend);
    macbox_mcp::serve_stdio(server).await
}

#[cfg(not(feature = "mcp"))]
async fn serve_mcp(_cfg: MacboxConfig, backend: Arc<dyn DeviceBackend>) -> anyhow::Result<()> {
    Err(Error::unsupported(
        backend.name(),
        "mcp (this macbox was built without the `mcp` feature)",
    )
    .into())
}

/// Longest accepted swipe (same limit as the MCP `swipe` tool).
const MAX_SWIPE_SECS: f64 = 60.0;

/// Reject NaN / infinite / negative coordinates before they reach a device agent (same rule
/// as the MCP tools).
fn check_coord(name: &str, v: f64) -> Result<(), Error> {
    if !v.is_finite() || v < 0.0 {
        return Err(Error::Config(format!(
            "{name} must be a finite, non-negative number of device points (got {v})"
        )));
    }
    Ok(())
}

/// `press` / `set-text` TARGET (see [`ElementTarget::parse`]) with an optional role.
fn element_target(target: &str, role: Option<String>) -> ElementTarget {
    let t = ElementTarget::parse(target);
    match role {
        Some(r) => t.with_role(r),
        None => t,
    }
}

/// How `press` / `set-text` reached the element.
enum Hit {
    /// Through the backend's [`macbox_core::ElementActions`].
    Direct(ElementHit),
    /// No element actions: a tap at the centre of the node `ui_tree` gave (and typing).
    Tapped { role: String, at: Point },
}

/// `press` (text `None`) or `set-text`: the backend's element actions when it has them, else a
/// tap at the element's centre (plus typing) found by exact label / identifier / value.
async fn element_action(
    b: &dyn DeviceBackend,
    t: &ElementTarget,
    text: Option<&str>,
) -> Result<Hit, Error> {
    if let Some(ea) = b.element_actions() {
        let hit = match text {
            None => ea.press_element(t).await?,
            Some(s) => ea.set_text(t, s).await?,
        };
        return Ok(Hit::Direct(hit));
    }
    let want = match &t.key {
        TargetKey::Label(s) | TargetKey::Identifier(s) | TargetKey::Value(s) => s.as_str(),
        TargetKey::Path(_) => {
            return Err(Error::unsupported(
                b.name(),
                "path: targets (they need element actions: the darling backend with the macbox inspector)",
            ))
        }
    };
    let tree = b.ui_tree().await?;
    let node = find_target(&tree, t, want)
        .ok_or_else(|| Error::NotFound(format!("no UI element with {t}")))?;
    if node.frame.width <= 0.0 || node.frame.height <= 0.0 {
        return Err(Error::NotFound(format!(
            "UI element with {t} ({}) has an empty frame, so it is not on screen",
            node.role
        )));
    }
    let (role, at) = (node.role.clone(), node.frame.center());
    b.tap(at).await?;
    if let Some(s) = text {
        b.type_text(s).await?;
    }
    Ok(Hit::Tapped { role, at })
}

/// First node (visible first, depth-first) whose field for `t`'s key equals `want`, with `t`'s
/// role if given.
fn find_target<'a>(root: &'a UiNode, t: &ElementTarget, want: &str) -> Option<&'a UiNode> {
    fn walk<'a>(
        n: &'a UiNode,
        t: &ElementTarget,
        want: &str,
        need_visible: bool,
    ) -> Option<&'a UiNode> {
        let field = match t.key {
            TargetKey::Label(_) => &n.label,
            TargetKey::Identifier(_) => &n.identifier,
            _ => &n.value,
        };
        let role_ok = t.role.as_deref().is_none_or(|r| n.role == r);
        if role_ok && field.as_deref() == Some(want) && (n.visible || !need_visible) {
            return Some(n);
        }
        n.children
            .iter()
            .find_map(|c| walk(c, t, want, need_visible))
    }
    walk(root, t, want, true).or_else(|| walk(root, t, want, false))
}

fn hit_outcome(backend: &str, action: &str, t: &ElementTarget, hit: Hit) -> Outcome {
    let target = t.to_string();
    match hit {
        Hit::Direct(h) => {
            let via = match h.via {
                ActionPath::Inspector => "inspector",
                ActionPath::Pixel => "pixel",
            };
            Outcome::new(
                json!({"ok": true, "backend": backend, "action": action, "target": target,
                       "bundle_id": h.bundle_id, "role": h.role, "frame": h.frame, "via": via}),
                format!("{action} {} {target} in {} via {via}", h.role, h.bundle_id),
            )
        }
        Hit::Tapped { role, at } => Outcome::new(
            json!({"ok": true, "backend": backend, "action": action, "target": target,
                   "role": role, "x": at.x, "y": at.y, "via": "tap"}),
            format!("{action} {role} {target} by a tap at ({}, {})", at.x, at.y),
        ),
    }
}

/// The element `tap-element TEXT` means: the first visible node (depth-first) whose label,
/// identifier or value equals `text`, else any such node. Mirrors the exact-match rules of
/// the MCP `tap_element` tool.
fn find_element<'a>(root: &'a UiNode, text: &str) -> Option<&'a UiNode> {
    fn visible<'a>(n: &'a UiNode, text: &str) -> Option<&'a UiNode> {
        let hit = [&n.label, &n.identifier, &n.value]
            .iter()
            .any(|o| o.as_deref() == Some(text));
        if n.visible && hit {
            return Some(n);
        }
        n.children.iter().find_map(|c| visible(c, text))
    }
    visible(root, text).or_else(|| root.find(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use macbox_core::Rect;

    #[test]
    fn config_init_writes_and_refuses_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub/macbox.toml");
        config_init(&p, false).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert_eq!(
            MacboxConfig::from_toml(&text).unwrap(),
            MacboxConfig::default()
        );

        std::fs::write(&p, "# mine\n").unwrap();
        let e = config_init(&p, false).unwrap_err();
        assert!(e.to_string().contains("--force"), "{e}");
        assert_eq!(exit::kind(&e), "config");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "# mine\n");

        config_init(&p, true).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains("[vphone]"));
    }

    #[test]
    fn load_explicit_config() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("m.toml");
        std::fs::write(&p, "[vphone]\ncpus = 2\n").unwrap();
        assert_eq!(load_config(Some(&p)).unwrap().vphone.cpus, 2);
        assert!(load_config(Some(&dir.path().join("missing.toml"))).is_err());
    }

    #[test]
    fn platform_inference() {
        let dir = tempfile::tempdir().unwrap();
        let mac = dir.path().join("Mac.app");
        std::fs::create_dir_all(mac.join("Contents")).unwrap();
        let ios = dir.path().join("Phone.app");
        std::fs::create_dir_all(&ios).unwrap();
        assert_eq!(infer_platform(&mac), Platform::Macos);
        assert_eq!(infer_platform(&ios), Platform::Ios);
        assert_eq!(infer_platform(Path::new("x/App.IPA")), Platform::Ios);
        assert_eq!(
            infer_platform(Path::new("target/release/tool")),
            Platform::Macos
        );
        // Regression: an existing non-.app bundle directory must stay macOS for `sign`.
        let fw = dir.path().join("Foo.framework");
        std::fs::create_dir_all(&fw).unwrap();
        assert_eq!(infer_platform(&fw), Platform::Macos);
        assert_eq!(infer_platform_opt(&fw), Some(Platform::Linux));
    }

    #[test]
    fn screenshot_extensions() {
        assert_eq!(format_ext(ImageFormat::Png), "png");
        assert_eq!(format_ext(ImageFormat::Jpeg), "jpg");
        assert!(ext_matches(Path::new("a.PNG"), ImageFormat::Png));
        assert!(ext_matches(Path::new("a.jpeg"), ImageFormat::Jpeg));
        assert!(ext_matches(Path::new("a"), ImageFormat::Jpeg));
        assert!(!ext_matches(Path::new("a.png"), ImageFormat::Jpeg));
        assert_eq!(
            default_screenshot_path(ImageFormat::Jpeg),
            PathBuf::from("screenshot.jpg")
        );
        assert_eq!(
            default_screenshot_path(ImageFormat::Png),
            PathBuf::from("screenshot.png")
        );
    }

    /// In-memory backend recording taps; serves a fixed tree and a JPEG screenshot.
    struct Fake {
        taps: std::sync::Mutex<Vec<Point>>,
    }

    #[async_trait::async_trait]
    impl DeviceBackend for Fake {
        fn name(&self) -> &str {
            "fake"
        }
        async fn boot(&self) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn status(&self) -> macbox_core::Result<macbox_core::BackendStatus> {
            Ok(macbox_core::BackendStatus {
                backend: "fake".into(),
                platform: Platform::Ios,
                ready: true,
                detail: "up".into(),
            })
        }
        async fn install(&self, _a: &Artifact) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn launch(&self, _b: &str) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn terminate(&self, _b: &str) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn screenshot(&self) -> macbox_core::Result<macbox_core::Screenshot> {
            // SOI, SOF0 with height 20, width 10.
            let mut j = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 20, 0x00, 10];
            j.extend_from_slice(&[0u8; 10]);
            Ok(macbox_core::Screenshot::from_bytes(j))
        }
        async fn tap(&self, at: Point) -> macbox_core::Result<()> {
            self.taps.lock().unwrap().push(at);
            Ok(())
        }
        async fn swipe(&self, _s: Swipe) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn type_text(&self, _t: &str) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn press_button(&self, _b: &str) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn ui_tree(&self) -> macbox_core::Result<UiNode> {
            Ok(tree())
        }
        async fn logs(&self, q: &LogQuery) -> macbox_core::Result<Vec<LogLine>> {
            Ok(vec![LogLine {
                timestamp: None,
                level: None,
                process: q.process.clone(),
                message: "hi".into(),
            }])
        }
        async fn shutdown(&self) -> macbox_core::Result<()> {
            Ok(())
        }
    }

    fn fake() -> Fake {
        Fake {
            taps: std::sync::Mutex::new(Vec::new()),
        }
    }

    #[tokio::test]
    async fn screenshot_writes_real_format() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.png");
        let out = device_command(
            &fake(),
            Command::Screenshot {
                output: Some(p.clone()),
            },
        )
        .await
        .unwrap();
        assert_eq!(out.json["format"], "jpg");
        assert_eq!(
            (out.json["width"].as_u64(), out.json["height"].as_u64()),
            (Some(10), Some(20))
        );
        assert_eq!(std::fs::read(&p).unwrap()[..3], [0xFF, 0xD8, 0xFF]);
        assert!(out.text.contains("10x20"), "{}", out.text);
    }

    #[tokio::test]
    async fn tap_element_taps_frame_center() {
        let f = fake();
        let out = device_command(
            &f,
            Command::TapElement {
                text: "login".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(*f.taps.lock().unwrap(), vec![Point { x: 60.0, y: 40.0 }]);
        assert_eq!(out.json["role"], "Button");
        let e = device_command(
            &f,
            Command::TapElement {
                text: "nope".into(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(exit::kind(&e), "not_found");
        assert_eq!(f.taps.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn ui_tree_depth_and_other_commands() {
        let f = fake();
        let out = device_command(
            &f,
            Command::UiTree {
                depth: Some(1),
                raw: false,
            },
        )
        .await
        .unwrap();
        let back: UiNode = serde_json::from_value(out.json).unwrap();
        assert_eq!(back.count(), 2);
        let out = device_command(&f, Command::Status).await.unwrap();
        assert_eq!(out.json["ready"], true);
        let out = device_command(
            &f,
            Command::Logs {
                process: Some("App".into()),
                seconds: 1.0,
                limit: 5,
            },
        )
        .await
        .unwrap();
        assert_eq!(out.text, "App: hi\n");
        let out = device_command(
            &f,
            Command::Launch {
                bundle_id: "com.x".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            out.json,
            json!({"ok": true, "backend": "fake", "action": "launch", "bundle_id": "com.x"})
        );
    }

    fn tree() -> UiNode {
        UiNode {
            role: "Application".into(),
            label: Some("App".into()),
            children: vec![UiNode {
                role: "Window".into(),
                children: vec![UiNode {
                    role: "Button".into(),
                    label: Some("Login".into()),
                    identifier: Some("login".into()),
                    frame: Rect {
                        x: 10.0,
                        y: 20.0,
                        width: 100.0,
                        height: 40.0,
                    },
                    enabled: false,
                    visible: true,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// Element actions over the plain fake: records (target, text) and answers via inspector.
    struct WithActions {
        inner: Fake,
        acts: std::sync::Mutex<Vec<(ElementTarget, Option<String>)>>,
    }

    #[async_trait::async_trait]
    impl macbox_core::ElementActions for WithActions {
        fn inspector_enabled(&self) -> bool {
            true
        }
        async fn press_element(&self, t: &ElementTarget) -> macbox_core::Result<ElementHit> {
            self.acts.lock().unwrap().push((t.clone(), None));
            Ok(ElementHit {
                bundle_id: "dev.x".into(),
                role: "Button".into(),
                frame: Rect::default(),
                via: ActionPath::Inspector,
            })
        }
        async fn set_text(&self, t: &ElementTarget, s: &str) -> macbox_core::Result<ElementHit> {
            self.acts.lock().unwrap().push((t.clone(), Some(s.into())));
            Ok(ElementHit {
                bundle_id: "dev.x".into(),
                role: "TextField".into(),
                frame: Rect::default(),
                via: ActionPath::Inspector,
            })
        }
        async fn inspector_raw_tree(&self) -> macbox_core::Result<Vec<(String, Value)>> {
            Ok(vec![(
                "dev.x".into(),
                json!({"role": "Application", "path": ""}),
            )])
        }
    }

    #[async_trait::async_trait]
    impl DeviceBackend for WithActions {
        fn name(&self) -> &str {
            "fake"
        }
        async fn boot(&self) -> macbox_core::Result<()> {
            Ok(())
        }
        async fn status(&self) -> macbox_core::Result<macbox_core::BackendStatus> {
            self.inner.status().await
        }
        async fn install(&self, a: &Artifact) -> macbox_core::Result<()> {
            self.inner.install(a).await
        }
        async fn launch(&self, b: &str) -> macbox_core::Result<()> {
            self.inner.launch(b).await
        }
        async fn terminate(&self, b: &str) -> macbox_core::Result<()> {
            self.inner.terminate(b).await
        }
        async fn screenshot(&self) -> macbox_core::Result<macbox_core::Screenshot> {
            self.inner.screenshot().await
        }
        async fn tap(&self, at: Point) -> macbox_core::Result<()> {
            self.inner.tap(at).await
        }
        async fn swipe(&self, s: Swipe) -> macbox_core::Result<()> {
            self.inner.swipe(s).await
        }
        async fn type_text(&self, t: &str) -> macbox_core::Result<()> {
            self.inner.type_text(t).await
        }
        async fn press_button(&self, b: &str) -> macbox_core::Result<()> {
            self.inner.press_button(b).await
        }
        async fn ui_tree(&self) -> macbox_core::Result<UiNode> {
            self.inner.ui_tree().await
        }
        async fn logs(&self, q: &LogQuery) -> macbox_core::Result<Vec<LogLine>> {
            self.inner.logs(q).await
        }
        async fn shutdown(&self) -> macbox_core::Result<()> {
            Ok(())
        }
        fn element_actions(&self) -> Option<&dyn macbox_core::ElementActions> {
            Some(self)
        }
    }

    #[tokio::test]
    async fn press_and_set_text_use_element_actions() {
        let w = WithActions {
            inner: fake(),
            acts: Default::default(),
        };
        let out = device_command(
            &w,
            Command::Press {
                target: "Add note".into(),
                role: Some("Button".into()),
            },
        )
        .await
        .unwrap();
        assert_eq!(out.json["via"], "inspector");
        assert_eq!(out.json["action"], "press");
        let out = device_command(
            &w,
            Command::SetText {
                target: "path:0/0/2".into(),
                text: "Buy milk".into(),
                role: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(out.json["role"], "TextField");
        assert_eq!(
            *w.acts.lock().unwrap(),
            vec![
                (ElementTarget::label("Add note").with_role("Button"), None),
                (ElementTarget::path("0/0/2"), Some("Buy milk".into())),
            ]
        );
        assert!(w.inner.taps.lock().unwrap().is_empty());
        let out = device_command(
            &w,
            Command::UiTree {
                depth: None,
                raw: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(out.json["apps"][0]["bundle_id"], "dev.x");
    }

    #[tokio::test]
    async fn press_without_element_actions_taps() {
        let f = fake();
        let out = device_command(
            &f,
            Command::Press {
                target: "id:login".into(),
                role: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(out.json["via"], "tap");
        assert_eq!(*f.taps.lock().unwrap(), vec![Point { x: 60.0, y: 40.0 }]);
        // Wrong role: not found, no tap.
        let e = device_command(
            &f,
            Command::SetText {
                target: "Login".into(),
                text: "x".into(),
                role: Some("TextField".into()),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(exit::kind(&e), "not_found");
        // path: targets need the inspector.
        let e = device_command(
            &f,
            Command::Press {
                target: "path:0/1".into(),
                role: None,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(exit::kind(&e), "unsupported");
        let e = device_command(
            &f,
            Command::UiTree {
                depth: None,
                raw: true,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(exit::kind(&e), "unsupported");
        assert_eq!(f.taps.lock().unwrap().len(), 1);
    }

    #[test]
    fn prune_depth() {
        let t = tree();
        assert_eq!(prune(&t, 0).count(), 1);
        assert_eq!(prune(&t, 1).count(), 2);
        assert_eq!(prune(&t, 5), t);
    }

    #[test]
    fn tree_rendering() {
        let s = render_tree(&tree());
        let lines: Vec<_> = s.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("Application \"App\""));
        assert_eq!(
            lines[2],
            "    Button \"Login\" id=\"login\" [10 20 100x40] disabled"
        );
    }

    #[test]
    fn log_rendering() {
        let lines = vec![
            LogLine {
                timestamp: Some("t1".into()),
                level: Some("Error".into()),
                process: Some("App".into()),
                message: "boom".into(),
            },
            LogLine {
                timestamp: None,
                level: None,
                process: None,
                message: "bare".into(),
            },
        ];
        assert_eq!(render_logs(&lines), "t1 [Error] App: boom\nbare\n");
    }

    #[test]
    fn kind_resolution() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        let args = |kind: Option<&str>, platform| BuildArgs {
            dir: dir.path().to_path_buf(),
            release: false,
            ipa: false,
            platform,
            kind: kind.map(String::from),
            triple: None,
            sign: false,
        };
        use crate::cli::PlatformArg;
        assert_eq!(resolve_kind(&args(None, None)).unwrap(), (None, None));
        assert_eq!(
            resolve_kind(&args(Some("cargo"), None)).unwrap().0,
            Some(ProjectKind::CargoMacos)
        );
        assert_eq!(
            resolve_kind(&args(None, Some(PlatformArg::Macos))).unwrap(),
            (Some(ProjectKind::CargoMacos), None)
        );
        assert!(matches!(
            resolve_kind(&args(None, Some(PlatformArg::Linux))),
            Err(Error::Config(_))
        ));
        assert!(matches!(
            resolve_kind(&args(None, Some(PlatformArg::Ios))),
            Err(Error::Config(_))
        ));
        assert!(matches!(
            resolve_kind(&args(Some("bogus"), None)),
            Err(Error::Config(_))
        ));
    }

    #[tokio::test]
    async fn sim_device_commands_report_unsupported() {
        // SimctlBackend's tap / ui_tree are pure `Unsupported` and never spawn simctl.
        let b = SimctlBackend::local(None);
        let e = device_command(&b, Command::Tap { x: 1.0, y: 2.0 })
            .await
            .unwrap_err();
        assert_eq!(exit::code(&e), exit::UNSUPPORTED);
        let e = device_command(&b, Command::TapElement { text: "x".into() })
            .await
            .unwrap_err();
        assert_eq!(exit::code(&e), exit::UNSUPPORTED);
    }

    #[tokio::test]
    async fn invalid_numeric_args_rejected_before_device() {
        let b = SimctlBackend::local(None);
        let e = device_command(
            &b,
            Command::Logs {
                process: None,
                seconds: 0.0,
                limit: 1,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(exit::kind(&e), "config");
        let e = device_command(
            &b,
            Command::Swipe {
                x1: 0.0,
                y1: 0.0,
                x2: 1.0,
                y2: 1.0,
                duration: -1.0,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(exit::kind(&e), "config");
    }

    #[tokio::test]
    async fn bad_coordinates_and_zero_duration_rejected() {
        // Regression: NaN / inf / negative coordinates and a 0 s swipe reached the backend.
        let f = fake();
        for (x, y) in [(f64::NAN, 1.0), (1.0, -5.0), (f64::INFINITY, 0.0)] {
            let e = device_command(&f, Command::Tap { x, y }).await.unwrap_err();
            assert_eq!(exit::kind(&e), "config");
        }
        let swipe = |x1: f64, duration: f64| Command::Swipe {
            x1,
            y1: 0.0,
            x2: 1.0,
            y2: 1.0,
            duration,
        };
        for cmd in [
            swipe(0.0, 0.0),
            swipe(-1.0, 0.3),
            swipe(f64::NAN, 0.3),
            swipe(0.0, 61.0),
        ] {
            let e = device_command(&f, cmd).await.unwrap_err();
            assert_eq!(exit::kind(&e), "config");
        }
        assert!(f.taps.lock().unwrap().is_empty());
        device_command(&f, swipe(0.0, 0.3)).await.unwrap();
    }

    #[test]
    fn find_element_prefers_visible_and_cli_rejects_empty_frames() {
        let hidden = UiNode {
            role: "Button".into(),
            label: Some("OK".into()),
            visible: false,
            frame: Rect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
            ..Default::default()
        };
        let shown = UiNode {
            role: "Button".into(),
            label: Some("OK".into()),
            visible: true,
            frame: Rect {
                x: 10.0,
                y: 10.0,
                width: 20.0,
                height: 20.0,
            },
            ..Default::default()
        };
        let root = UiNode {
            role: "Application".into(),
            children: vec![hidden.clone(), shown],
            ..Default::default()
        };
        assert_eq!(find_element(&root, "OK").unwrap().frame.x, 10.0);
        let only_hidden = UiNode {
            role: "Application".into(),
            children: vec![hidden],
            ..Default::default()
        };
        assert!(!find_element(&only_hidden, "OK").unwrap().visible);
    }

    #[tokio::test]
    async fn tap_element_with_empty_frame_is_not_found() {
        struct Hidden(Fake);
        #[async_trait::async_trait]
        impl DeviceBackend for Hidden {
            fn name(&self) -> &str {
                "hidden"
            }
            async fn boot(&self) -> macbox_core::Result<()> {
                self.0.boot().await
            }
            async fn status(&self) -> macbox_core::Result<macbox_core::BackendStatus> {
                self.0.status().await
            }
            async fn install(&self, a: &Artifact) -> macbox_core::Result<()> {
                self.0.install(a).await
            }
            async fn launch(&self, b: &str) -> macbox_core::Result<()> {
                self.0.launch(b).await
            }
            async fn terminate(&self, b: &str) -> macbox_core::Result<()> {
                self.0.terminate(b).await
            }
            async fn screenshot(&self) -> macbox_core::Result<macbox_core::Screenshot> {
                self.0.screenshot().await
            }
            async fn tap(&self, at: Point) -> macbox_core::Result<()> {
                self.0.tap(at).await
            }
            async fn swipe(&self, s: Swipe) -> macbox_core::Result<()> {
                self.0.swipe(s).await
            }
            async fn type_text(&self, t: &str) -> macbox_core::Result<()> {
                self.0.type_text(t).await
            }
            async fn press_button(&self, b: &str) -> macbox_core::Result<()> {
                self.0.press_button(b).await
            }
            async fn ui_tree(&self) -> macbox_core::Result<UiNode> {
                Ok(UiNode {
                    role: "Application".into(),
                    children: vec![UiNode {
                        role: "Button".into(),
                        label: Some("Ghost".into()),
                        visible: false,
                        ..Default::default()
                    }],
                    ..Default::default()
                })
            }
            async fn logs(&self, q: &LogQuery) -> macbox_core::Result<Vec<LogLine>> {
                self.0.logs(q).await
            }
            async fn shutdown(&self) -> macbox_core::Result<()> {
                self.0.shutdown().await
            }
        }
        let h = Hidden(fake());
        let e = device_command(
            &h,
            Command::TapElement {
                text: "Ghost".into(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(exit::kind(&e), "not_found");
        assert!(h.0.taps.lock().unwrap().is_empty());
    }

    #[test]
    fn sim_ssh_without_host_is_config_error() {
        let cfg = MacboxConfig::default();
        assert!(make_device(BackendKind::SimSsh, &cfg, &release::HostOpts::default()).is_err());
        assert!(make_device(BackendKind::Sim, &cfg, &release::HostOpts::default()).is_ok());
        assert!(matches!(
            make_device(BackendKind::Vphone, &cfg, &release::HostOpts::default()),
            Ok(Device::Vphone(_))
        ));
        // Constructing the electron backend spawns nothing.
        assert!(matches!(
            make_device(BackendKind::Electron, &cfg, &release::HostOpts::default()),
            Ok(Device::Electron(_))
        ));
        // Nor does constructing the darling backend; it runs in detached-session mode.
        match make_device(BackendKind::Darling, &cfg, &release::HostOpts::default()) {
            Ok(Device::Darling(b)) => {
                assert_eq!(b.name(), "darling");
                assert!(b.config().state_dir.is_some());
            }
            _ => panic!("expected the darling backend"),
        }
    }

    #[test]
    fn electron_kind_resolution() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name":"e","devDependencies":{"electron":"^38.0.0"}}"#,
        )
        .unwrap();
        let args = |platform, triple: Option<&str>| BuildArgs {
            dir: dir.path().to_path_buf(),
            release: false,
            ipa: false,
            platform,
            kind: None,
            triple: triple.map(String::from),
            sign: false,
        };
        use crate::cli::PlatformArg;
        assert_eq!(
            resolve_kind(&args(Some(PlatformArg::Macos), None)).unwrap(),
            (
                Some(ProjectKind::Electron),
                Some("aarch64-apple-darwin".into())
            )
        );
        assert_eq!(
            resolve_kind(&args(Some(PlatformArg::Linux), None)).unwrap(),
            (Some(ProjectKind::Electron), None)
        );
        let e = resolve_kind(&args(Some(PlatformArg::Ios), None)).unwrap_err();
        assert!(e.to_string().contains("linux or macos"), "{e}");
        // A triple that contradicts --platform is refused.
        assert!(
            resolve_kind(&args(Some(PlatformArg::Linux), Some("x86_64-apple-darwin"))).is_err()
        );
    }

    #[tokio::test]
    async fn electron_sign_of_linux_build_refused_before_building() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name":"e","dependencies":{"electron":"38.0.0"}}"#,
        )
        .unwrap();
        let args = BuildArgs {
            dir: dir.path().to_path_buf(),
            release: false,
            ipa: false,
            platform: None,
            kind: None,
            triple: None,
            sign: true,
        };
        let e = build(&MacboxConfig::default(), args).await.unwrap_err();
        assert_eq!(exit::kind(&e), "config");
        assert!(e.to_string().contains("Linux artifact"), "{e}");
    }

    #[test]
    fn electron_one_shot_commands_are_unsupported() {
        assert!(electron_one_shot_error(&Command::Status).is_none());
        assert!(electron_one_shot_error(&Command::Doctor).is_none());
        for c in [
            Command::Boot,
            Command::Screenshot { output: None },
            Command::Launch {
                bundle_id: "x".into(),
            },
        ] {
            assert!(matches!(
                electron_one_shot_error(&c),
                Some(Error::Unsupported { .. })
            ));
        }
    }

    #[tokio::test]
    async fn install_of_linux_dir_and_unknown_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(infer_platform_opt(dir.path()), Some(Platform::Linux));
        assert_eq!(infer_platform_opt(Path::new("missing-binary")), None);
        // Unknown layout falls back to the device's platform (the fake reports ios).
        let f = fake();
        let out = device_command(
            &f,
            Command::Install {
                path: PathBuf::from("missing-binary"),
                platform: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(out.json["action"], "install");
    }

    #[tokio::test]
    async fn bench_runs_against_a_fake_backend() {
        let dir = tempfile::tempdir().unwrap();
        let out_path = dir.path().join("r.json");
        let args = crate::cli::BenchArgs {
            runs: Some(2),
            warmup: Some(0),
            scenarios: vec!["status,screenshot".into()],
            bundle_id: None,
            artifact: None,
            project: None,
            tap: None,
            out: Some(out_path.clone()),
            markdown: None,
            compare: Vec::new(),
        };
        let b: Arc<dyn DeviceBackend> = Arc::new(fake());
        let out = bench::run(b, &MacboxConfig::default(), &args, None)
            .await
            .unwrap();
        assert_eq!(out.code, exit::OK, "{}", out.text);
        assert_eq!(out.json["env"]["backend"], "fake");
        assert!(out_path.is_file());
        let md = dir.path().join("r.md");
        assert!(std::fs::read_to_string(&md).unwrap().contains("status"));
        // The saved report compares with itself.
        let cmp = bench::compare(&[out_path.clone(), out_path], None).unwrap();
        assert!(cmp.text.contains("fake"), "{}", cmp.text);
    }

    // `doctor` itself probes the real toolchain; it is covered hermetically (empty PATH) by
    // tests/cli.rs `doctor_json_has_capabilities`.
}
