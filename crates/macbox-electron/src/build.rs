//! Building Electron apps with electron-builder (docs/research/electron.md).
//!
//! What works on a Linux host (electron-builder@a09debc):
//! - `--mac zip --x64|--arm64` packs an **unsigned** `.app` plus a zip. Signing is always
//!   skipped off macOS (codeSign/mac/macCodeSign.ts:31-37), so signing happens afterwards in
//!   `macbox-build` with rcodesign.
//! - `--linux dir` packs `linux-unpacked/`, which [`crate::ElectronBackend`] runs.
//!
//! What does not: `dmg` (needs a macOS 11+ host, docs/dmg.md:18) and `universal` (throws off
//! darwin, @electron/universal src/index.ts:105-106). We never request dmg (the target list is
//! always explicit) and reject `universal` on non-macOS hosts with [`Error::Unsupported`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use macbox_core::process::run;
use macbox_core::{Artifact, Error, Platform, Result};
use tokio::process::Command;

use crate::detect::{detect, ElectronProject, PackageManager};

/// Default timeout for one electron-builder run (downloads Electron on first use).
pub const DEFAULT_BUILD_TIMEOUT: Duration = Duration::from_secs(45 * 60);

/// Slack for filesystem timestamp granularity when deciding whether an output is fresh.
const MTIME_SLACK: Duration = Duration::from_secs(5);

/// macOS CPU architecture for [`ElectronTarget::MacZip`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MacArch {
    X64,
    Arm64,
    /// x64+arm64 merged with `@electron/universal`. Only possible on a macOS host: the merge
    /// library throws off darwin and shells out to Apple's `lipo` (research: universal builds).
    Universal,
}

impl MacArch {
    /// The electron-builder CLI flag (`--x64`, `--arm64`, `--universal`).
    pub fn flag(&self) -> &'static str {
        match self {
            MacArch::X64 => "--x64",
            MacArch::Arm64 => "--arm64",
            MacArch::Universal => "--universal",
        }
    }

    /// electron-builder's `Arch` name, used in output directory names.
    pub fn name(&self) -> &'static str {
        match self {
            MacArch::X64 => "x64",
            MacArch::Arm64 => "arm64",
            MacArch::Universal => "universal",
        }
    }
}

/// What to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElectronTarget {
    /// An unsigned macOS `.app` and its zip (`--mac zip`).
    MacZip { arch: MacArch },
    /// An unpacked Linux build of the host architecture (`--linux dir`), for running in the
    /// sandbox with [`crate::ElectronBackend`].
    LinuxDir,
}

/// Inputs for [`build`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElectronBuildRequest {
    /// Directory holding `package.json`, with dependencies already installed.
    pub project_dir: PathBuf,
    pub target: ElectronTarget,
    /// Accepted for symmetry with other build paths. electron-builder has no debug/release
    /// distinction: it always packages the app as for distribution, so this is ignored.
    pub release: bool,
}

/// Host operating system, injectable so host-dependent rules are testable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostOs {
    Linux,
    Macos,
    Other,
}

impl HostOs {
    /// The OS this process runs on.
    pub fn current() -> Self {
        if cfg!(target_os = "linux") {
            HostOs::Linux
        } else if cfg!(target_os = "macos") {
            HostOs::Macos
        } else {
            HostOs::Other
        }
    }
}

/// Advanced options for [`build_with`]. [`Default`] gives what [`build`] uses.
#[derive(Debug, Clone)]
pub struct ElectronBuildOptions {
    /// Output directory, passed as `-c.directories.output=<dir>` so a project config cannot
    /// move it. Default `<project_dir>/dist`.
    pub out_dir: Option<PathBuf>,
    /// Timeout for the whole electron-builder run.
    pub timeout: Duration,
    /// Host OS for the universal check. Default: the current host.
    pub host_os: HostOs,
    /// PATH used to look up the package manager and given to the child. Default: inherited.
    pub search_path: Option<OsString>,
    /// Extra electron-builder arguments appended after ours.
    pub extra_args: Vec<String>,
}

impl Default for ElectronBuildOptions {
    fn default() -> Self {
        ElectronBuildOptions {
            out_dir: None,
            timeout: DEFAULT_BUILD_TIMEOUT,
            host_os: HostOs::current(),
            search_path: None,
            extra_args: Vec::new(),
        }
    }
}

/// Everything [`build_with`] produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElectronBuildOutput {
    /// The `.app` (mac) or the `linux*-unpacked` directory (Linux). Always unsigned.
    pub artifact: Artifact,
    /// The mac zip electron-builder made, when found. It is made before any signing, so it
    /// must be re-made (symlinks preserved) after signing with rcodesign.
    pub zip: Option<PathBuf>,
    /// Combined electron-builder stdout+stderr (for diagnostics).
    pub log: String,
}

/// electron-builder arguments for `target` writing into `out_dir`.
///
/// - The target list is always explicit (`zip` / `dir`): a bare `--mac` would also build
///   `dmg`, which needs a macOS host (ElectronFramework.ts:153).
/// - `--publish never`: v27 removed implicit publishing; never upload from the sandbox.
pub fn builder_args(target: ElectronTarget, out_dir: &Path) -> Vec<OsString> {
    let mut v: Vec<OsString> = Vec::new();
    match target {
        ElectronTarget::MacZip { arch } => {
            v.extend(["--mac".into(), "zip".into(), arch.flag().into()]);
        }
        ElectronTarget::LinuxDir => v.extend(["--linux".into(), "dir".into()]),
    }
    v.extend(["--publish".into(), "never".into()]);
    let mut out = OsString::from("-c.directories.output=");
    out.push(out_dir.as_os_str());
    v.push(out);
    v
}

/// Environment for the electron-builder child: `(set, remove)`.
///
/// `CSC_IDENTITY_AUTO_DISCOVERY=false` and no `CSC_*` identity makes electron-builder skip
/// signing on every host (docs/features/code-signing/code-signing-mac.md:37). On Linux it would
/// skip anyway; this keeps a macOS host from signing with a keychain identity too, because
/// macbox signs with rcodesign afterwards.
pub fn builder_env() -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
    (
        vec![("CSC_IDENTITY_AUTO_DISCOVERY", "false")],
        vec!["CSC_LINK", "CSC_NAME", "CSC_KEY_PASSWORD"],
    )
}

/// Full argv (program first) for building `target` with `pm`.
pub fn builder_command_argv(
    pm: PackageManager,
    target: ElectronTarget,
    out_dir: &Path,
) -> Vec<OsString> {
    let mut v: Vec<OsString> = vec![pm.program().into()];
    v.extend(pm.exec_prefix().iter().map(OsString::from));
    v.extend(builder_args(target, out_dir));
    v
}

/// Build an Electron project with electron-builder (see [`build_with`]).
pub async fn build(req: &ElectronBuildRequest) -> Result<Artifact> {
    Ok(build_with(req, &ElectronBuildOptions::default())
        .await?
        .artifact)
}

/// Build with explicit options.
///
/// # Errors
///
/// - [`Error::Config`]: not an Electron project, or `node_modules/.bin/electron-builder` is
///   missing (install dependencies first; we never let the package manager download it).
/// - [`Error::Unsupported`]: `MacArch::Universal` on a non-macOS host.
/// - [`Error::ToolMissing`] / [`Error::Process`] / [`Error::Timeout`] from the run.
/// - [`Error::NotFound`]: the build succeeded but no fresh output was found.
pub async fn build_with(
    req: &ElectronBuildRequest,
    opts: &ElectronBuildOptions,
) -> Result<ElectronBuildOutput> {
    let dir = &req.project_dir;
    let project = detect(dir).ok_or_else(|| {
        Error::Config(format!(
            "{} is not an Electron project (no package.json with `electron` in dependencies/devDependencies)",
            dir.display()
        ))
    })?;
    if let ElectronTarget::MacZip {
        arch: MacArch::Universal,
    } = req.target
    {
        if opts.host_os != HostOs::Macos {
            return Err(Error::unsupported(
                "electron-build",
                "universal (x64+arm64) macOS builds need a macOS host: @electron/universal throws off darwin \
                 and needs Apple's lipo. Build --x64 and --arm64 separately on Linux.",
            ));
        }
    }
    // Yarn PnP projects have no node_modules; let yarn resolve the binary there.
    let pnp = dir.join(".pnp.cjs").is_file() || dir.join(".pnp.js").is_file();
    if !pnp && !dir.join("node_modules/.bin/electron-builder").exists() {
        return Err(Error::Config(format!(
            "electron-builder is not installed in {} (node_modules/.bin/electron-builder missing). \
             Add it as a devDependency and run `{} install` first.",
            dir.display(),
            project.package_manager
        )));
    }
    let out_dir = match &opts.out_dir {
        Some(p) if p.is_absolute() => p.clone(),
        Some(p) => dir.join(p),
        None => dir.join("dist"),
    };

    let mut argv = builder_command_argv(project.package_manager, req.target, &out_dir);
    argv.extend(opts.extra_args.iter().map(OsString::from));
    let program = resolve_program(
        project.package_manager.program(),
        opts.search_path.as_ref(),
        dir,
    )?;
    let mut cmd = Command::new(program);
    cmd.args(&argv[1..]).current_dir(dir);
    // npm / electron-builder run project scripts: never hand them macboxd's token.
    cmd.env_remove("MACBOXD_TOKEN");
    let (set, remove) = builder_env();
    for (k, v) in set {
        cmd.env(k, v);
    }
    for k in remove {
        cmd.env_remove(k);
    }
    if let Some(p) = &opts.search_path {
        cmd.env("PATH", p);
    }
    tracing::info!(project = %dir.display(), target = ?req.target, pm = %project.package_manager, "electron-builder");
    let started = SystemTime::now();
    let out = run(cmd, opts.timeout).await?;
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let fresh_since = started.checked_sub(MTIME_SLACK).unwrap_or(started);
    match req.target {
        ElectronTarget::MacZip { arch } => {
            let app = find_mac_app(&out_dir, arch, fresh_since)?;
            let zip = find_mac_zip(&out_dir, arch, fresh_since);
            let bundle_id = read_bundle_id(&app).or_else(|| Some(default_app_id(&project)));
            Ok(ElectronBuildOutput {
                artifact: Artifact {
                    path: app,
                    platform: Platform::Macos,
                    bundle_id,
                    signed: false,
                },
                zip,
                log,
            })
        }
        ElectronTarget::LinuxDir => {
            let unpacked = find_linux_unpacked(&out_dir, fresh_since)?;
            Ok(ElectronBuildOutput {
                artifact: Artifact {
                    path: unpacked,
                    platform: Platform::Linux,
                    bundle_id: Some(default_app_id(&project)),
                    signed: false,
                },
                zip: None,
                log,
            })
        }
    }
}

fn resolve_program(name: &str, search_path: Option<&OsString>, cwd: &Path) -> Result<PathBuf> {
    let found = match search_path {
        Some(p) => which::which_in(name, Some(p), cwd),
        None => which::which(name),
    };
    found
        .map_err(|_| Error::tool_missing(name, "install Node.js and the project's package manager"))
}

/// `build.appId`, else electron-builder's default `com.electron.<name lowercased>`
/// (appInfo.ts:118-138, ElectronFramework.ts:155).
pub fn default_app_id(p: &ElectronProject) -> String {
    p.app_id
        .clone()
        .unwrap_or_else(|| format!("com.electron.{}", p.name.to_lowercase()))
}

fn is_fresh(path: &Path, since: SystemTime) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(|t| t >= since)
        .unwrap_or(false)
}

/// Entries examined by [`is_fresh_tree`] before giving up.
const FRESHNESS_SCAN_LIMIT: usize = 4096;

/// Whether `path` or anything up to two levels below it was modified at or after `since`.
///
/// A bundle directory's own mtime only changes when a direct child is added or removed, and
/// electron-builder may copy the Electron dist with preserved timestamps, so the directory
/// alone is not a reliable signal. Files it always writes (e.g. `Contents/Info.plist`,
/// util/mac/plist.ts:34-38, or `resources/app.asar`) are two levels down.
pub fn is_fresh_tree(path: &Path, since: SystemTime) -> bool {
    if is_fresh(path, since) {
        return true;
    }
    let mut budget = FRESHNESS_SCAN_LIMIT;
    let mut level: Vec<PathBuf> = vec![path.to_path_buf()];
    for _ in 0..2 {
        let mut next = Vec::new();
        for dir in &level {
            let Ok(rd) = std::fs::read_dir(dir) else {
                continue;
            };
            for e in rd.flatten() {
                if budget == 0 {
                    return false;
                }
                budget -= 1;
                let p = e.path();
                if is_fresh(&p, since) {
                    return true;
                }
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    next.push(p);
                }
            }
        }
        level = next;
    }
    false
}

fn read_dir_sorted(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(_) => Vec::new(),
    };
    v.sort();
    v
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The per-arch app directory name: `mac` for x64 (electron-builder's default arch, whose
/// suffix is omitted), else `mac-<arch>` (platformPackager.ts:381-390, builder-util arch.ts:31-54).
pub fn expected_mac_dir(arch: MacArch) -> String {
    match arch {
        MacArch::X64 => "mac".into(),
        other => format!("mac-{}", other.name()),
    }
}

/// Find the freshly built `.app` under `out_dir/mac*/`, preferring the expected arch dir.
pub fn find_mac_app(out_dir: &Path, arch: MacArch, since: SystemTime) -> Result<PathBuf> {
    let expected = expected_mac_dir(arch);
    let mut dirs: Vec<PathBuf> = read_dir_sorted(out_dir)
        .into_iter()
        .filter(|p| p.is_dir() && file_name(p).starts_with("mac"))
        .collect();
    dirs.sort_by_key(|p| file_name(p) != expected);
    for d in dirs {
        for p in read_dir_sorted(&d) {
            if p.is_dir() && file_name(&p).ends_with(".app") && is_fresh_tree(&p, since) {
                return Ok(p);
            }
        }
    }
    Err(Error::NotFound(format!(
        "no freshly built .app under {}/{expected}/ (electron-builder output)",
        out_dir.display()
    )))
}

/// Find the fresh mac zip in `out_dir`, preferring a name that mentions the arch.
pub fn find_mac_zip(out_dir: &Path, arch: MacArch, since: SystemTime) -> Option<PathBuf> {
    let mut zips: Vec<PathBuf> = read_dir_sorted(out_dir)
        .into_iter()
        .filter(|p| p.is_file() && file_name(p).ends_with(".zip") && is_fresh(p, since))
        .collect();
    zips.sort_by_key(|p| {
        let n = file_name(p);
        (!n.contains(arch.name()), !n.contains("mac"))
    });
    zips.into_iter().next()
}

/// Find the fresh `linux*-unpacked` directory, preferring the host arch's name
/// (`linux-unpacked` for x64, `linux-arm64-unpacked` for arm64).
pub fn find_linux_unpacked(out_dir: &Path, since: SystemTime) -> Result<PathBuf> {
    let expected = if cfg!(target_arch = "aarch64") {
        "linux-arm64-unpacked"
    } else {
        "linux-unpacked"
    };
    let mut dirs: Vec<PathBuf> = read_dir_sorted(out_dir)
        .into_iter()
        .filter(|p| {
            let n = file_name(p);
            p.is_dir()
                && n.starts_with("linux")
                && n.ends_with("-unpacked")
                && is_fresh_tree(p, since)
        })
        .collect();
    dirs.sort_by_key(|p| file_name(p) != expected);
    dirs.into_iter().next().ok_or_else(|| {
        Error::NotFound(format!(
            "no freshly built linux*-unpacked directory under {}",
            out_dir.display()
        ))
    })
}

/// `CFBundleIdentifier` from `<app>/Contents/Info.plist`. electron-builder writes XML plists
/// (util/mac/plist.ts:34-38); binary plists return `None`.
pub fn read_bundle_id(app: &Path) -> Option<String> {
    let text = std::fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    plist_string_value(&text, "CFBundleIdentifier")
}

/// The `<string>` following `<key>{key}</key>` in an XML plist.
pub fn plist_string_value(xml: &str, key: &str) -> Option<String> {
    let k = format!("<key>{key}</key>");
    let rest = &xml[xml.find(&k)? + k.len()..];
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("<string>")?;
    let end = rest.find("</string>")?;
    let v = rest[..end]
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    let v = v.trim().to_string();
    (!v.is_empty()).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[OsString]) -> Vec<String> {
        v.iter().map(|o| o.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn argv_mac_and_linux() {
        let out = Path::new("/p/dist");
        assert_eq!(
            s(&builder_command_argv(
                PackageManager::Npm,
                ElectronTarget::MacZip {
                    arch: MacArch::Arm64
                },
                out
            )),
            [
                "npx",
                "--no",
                "--",
                "electron-builder",
                "--mac",
                "zip",
                "--arm64",
                "--publish",
                "never",
                "-c.directories.output=/p/dist"
            ]
        );
        assert_eq!(
            s(&builder_command_argv(
                PackageManager::Pnpm,
                ElectronTarget::LinuxDir,
                out
            )),
            [
                "pnpm",
                "exec",
                "electron-builder",
                "--linux",
                "dir",
                "--publish",
                "never",
                "-c.directories.output=/p/dist"
            ]
        );
        assert_eq!(
            s(&builder_args(
                ElectronTarget::MacZip { arch: MacArch::X64 },
                out
            ))[..3],
            ["--mac", "zip", "--x64"]
        );
        let (set, remove) = builder_env();
        assert!(set.contains(&("CSC_IDENTITY_AUTO_DISCOVERY", "false")));
        assert!(remove.contains(&"CSC_LINK"));
    }

    #[test]
    fn mac_dir_names() {
        assert_eq!(expected_mac_dir(MacArch::X64), "mac");
        assert_eq!(expected_mac_dir(MacArch::Arm64), "mac-arm64");
        assert_eq!(expected_mac_dir(MacArch::Universal), "mac-universal");
    }

    #[test]
    fn plist_lookup() {
        let xml = "<plist><dict>\n<key>CFBundleName</key>\n<string>A</string>\n<key>CFBundleIdentifier</key>\n  <string>com.x.a&amp;b</string></dict></plist>";
        assert_eq!(
            plist_string_value(xml, "CFBundleIdentifier").as_deref(),
            Some("com.x.a&b")
        );
        assert_eq!(plist_string_value(xml, "Missing"), None);
        assert_eq!(
            plist_string_value("<key>CFBundleIdentifier</key><true/>", "CFBundleIdentifier"),
            None
        );
    }

    #[test]
    fn locate_outputs_prefers_arch_and_freshness() {
        let d = tempfile::tempdir().unwrap();
        let o = d.path();
        std::fs::create_dir_all(o.join("mac/Old.app")).unwrap();
        std::fs::create_dir_all(o.join("mac-arm64/My App.app/Contents")).unwrap();
        std::fs::write(o.join("My App-1.0.0-arm64-mac.zip"), b"z").unwrap();
        std::fs::write(o.join("My App-1.0.0-mac.zip"), b"z").unwrap();
        let since = SystemTime::now() - Duration::from_secs(60);
        assert_eq!(
            find_mac_app(o, MacArch::Arm64, since).unwrap(),
            o.join("mac-arm64/My App.app")
        );
        assert_eq!(
            find_mac_app(o, MacArch::X64, since).unwrap(),
            o.join("mac/Old.app")
        );
        assert_eq!(
            find_mac_zip(o, MacArch::Arm64, since).unwrap(),
            o.join("My App-1.0.0-arm64-mac.zip")
        );
        // Nothing is fresh if the build "started" in the future.
        let future = SystemTime::now() + Duration::from_secs(3600);
        assert!(matches!(
            find_mac_app(o, MacArch::Arm64, future),
            Err(Error::NotFound(_))
        ));
        assert!(find_mac_zip(o, MacArch::Arm64, future).is_none());

        std::fs::create_dir_all(o.join("linux-unpacked")).unwrap();
        assert!(file_name(&find_linux_unpacked(o, since).unwrap()).starts_with("linux"));
        assert!(find_linux_unpacked(o, future).is_err());
    }

    fn set_old(p: &Path, t: SystemTime) {
        std::fs::File::open(p).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn bundle_with_old_dir_mtime_but_new_contents_is_fresh() {
        let d = tempfile::tempdir().unwrap();
        let o = d.path();
        let app = o.join("mac-arm64/Demo.app");
        std::fs::create_dir_all(app.join("Contents/Frameworks")).unwrap();
        let old = SystemTime::now() - Duration::from_secs(86_400);
        let since = SystemTime::now() - Duration::from_secs(60);
        std::fs::write(app.join("Contents/Info.plist"), "<plist/>").unwrap();
        for p in [
            app.join("Contents/Frameworks"),
            app.join("Contents"),
            app.clone(),
        ] {
            set_old(&p, old);
        }
        assert!(!is_fresh(&app, since), "precondition: dir mtime is old");
        assert_eq!(find_mac_app(o, MacArch::Arm64, since).unwrap(), app);
        // Everything old => stale.
        set_old(&app.join("Contents/Info.plist"), old);
        assert!(find_mac_app(o, MacArch::Arm64, since).is_err());

        let lin = o.join("linux-unpacked");
        std::fs::create_dir_all(lin.join("resources")).unwrap();
        std::fs::write(lin.join("resources/app.asar"), "x").unwrap();
        set_old(&lin.join("resources"), old);
        set_old(&lin, old);
        assert_eq!(find_linux_unpacked(o, since).unwrap(), lin);
    }

    #[test]
    fn default_app_id_rule() {
        let mut p = ElectronProject {
            name: "My-App".into(),
            product_name: None,
            has_builder_config: false,
            has_electron_builder: true,
            app_id: None,
            package_manager: PackageManager::Npm,
        };
        assert_eq!(default_app_id(&p), "com.electron.my-app");
        p.app_id = Some("com.example.x".into());
        assert_eq!(default_app_id(&p), "com.example.x");
    }
}
