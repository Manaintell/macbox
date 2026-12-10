//! iOS builds through `xtool dev build` (docs/research/xtool.md).

use std::path::{Path, PathBuf};
use std::time::Duration;

use macbox_core::process::{require_tool, run};
use macbox_core::{Artifact, Error, Platform, Result};
use tokio::process::Command;

use crate::argv::{xtool_build_args, xtool_sdk_status_args};
use crate::xtool_yml::XtoolYml;
use crate::{BuildRequest, BUILD_TIMEOUT};

/// Hint shown whenever xtool or its darwin SDK is missing.
pub(crate) const SDK_HINT: &str =
    "run scripts/extract-sdk.sh / xtool sdk install <Xcode.xip> (the darwin Swift SDK is required)";
pub(crate) const XTOOL_HINT: &str =
    "install xtool (https://github.com/xtool-org/xtool/releases, AppImage on Linux) and put it on PATH";
pub(crate) const SDK_STATUS_TIMEOUT: Duration = Duration::from_secs(60);

/// Parsed `xtool sdk status` output (xtool-org_xtool/Sources/XToolSupport/SDKCommand.swift:130-146):
///
/// ```text
/// Darwin SDK is installed
///   Path: <path>
///   Flavor: <normal|slim>
///   Version: <version>
/// ```
/// or `Not installed`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SdkStatus {
    /// Whether the darwin SDK is installed.
    pub installed: bool,
    /// Bundle path, when reported.
    pub path: Option<String>,
    /// `normal` or `slim`, when reported.
    pub flavor: Option<String>,
    /// e.g. `epoch=4,darwinTools=1.1.0,oam=1.4.1`, when reported.
    pub version: Option<String>,
}

/// Parse `xtool sdk status` stdout. Keyed on the text, not the exit code ("Not installed" is
/// printed on a successful exit).
pub fn parse_sdk_status(out: &str) -> SdkStatus {
    let mut s = SdkStatus {
        installed: out.contains("Darwin SDK is installed"),
        ..Default::default()
    };
    for line in out.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("Path:") {
            s.path = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("Flavor:") {
            s.flavor = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("Version:") {
            s.version = Some(v.trim().to_string());
        }
    }
    s
}

/// Find the last `Wrote to <path>` line (DevCommand.swift:115,202). Lines are split on both
/// `\n` and `\r` because `--ipa` prints `\rPackaging... N%` progress first.
pub fn parse_wrote_to(output: &str) -> Option<PathBuf> {
    output
        .split(['\n', '\r'])
        .filter_map(|l| l.trim().strip_prefix("Wrote to "))
        .map(|p| PathBuf::from(p.trim()))
        .rfind(|p| !p.as_os_str().is_empty())
}

/// Run `xtool sdk status` with `xtool` at `xtool_bin`.
pub(crate) async fn sdk_status(xtool_bin: &Path) -> Result<SdkStatus> {
    let mut c = Command::new(xtool_bin);
    c.args(xtool_sdk_status_args());
    let out = run(c, SDK_STATUS_TIMEOUT).await?;
    Ok(parse_sdk_status(&String::from_utf8_lossy(&out.stdout)))
}

pub(crate) async fn build(req: &BuildRequest) -> Result<Artifact> {
    let xtool = require_tool("xtool", XTOOL_HINT)?;
    let yml = XtoolYml::load(&req.project_dir)?;
    if let Some(v) = yml.as_ref().and_then(|y| y.version) {
        if v != 1 {
            return Err(Error::Config(format!(
                "xtool.yml: unsupported schema version {v} (expected 1)"
            )));
        }
    }

    // EnsureSDKOperation prompts "Path to Xcode.xip:" on stdin when the SDK is missing
    // (SDKCommand.swift:154-208), so check first. On macOS xtool uses Xcode's SDK and
    // `sdk install` is a no-op, so the check only applies elsewhere.
    if !cfg!(target_os = "macos") {
        let st = sdk_status(&xtool).await?;
        if !st.installed {
            return Err(Error::tool_missing("xtool darwin SDK", SDK_HINT));
        }
    }

    let mut c = Command::new(&xtool);
    // Builds run project code (build scripts, manifests): never hand them macboxd's token.
    c.env_remove("MACBOXD_TOKEN");
    c.args(xtool_build_args(
        req.release,
        req.ipa,
        req.triple.as_deref(),
    ));
    c.current_dir(&req.project_dir);
    // stdin is /dev/null (process::run), so a prompt fails fast instead of hanging.
    let out = run(c, BUILD_TIMEOUT).await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let path = parse_wrote_to(&stdout)
        .or_else(|| parse_wrote_to(&stderr))
        .map(|p| {
            if p.is_absolute() {
                p
            } else {
                req.project_dir.join(p)
            }
        })
        .or_else(|| fallback_path(&req.project_dir, yml.as_ref(), req.ipa))
        .ok_or_else(|| {
            Error::protocol(format!(
                "xtool dev build succeeded but printed no 'Wrote to <path>' line: {}",
                stdout.trim()
            ))
        })?;
    if !path.exists() {
        return Err(Error::NotFound(format!("xtool output {}", path.display())));
    }

    let product = yml
        .as_ref()
        .and_then(|y| y.product.clone())
        .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let bundle_id = yml.clone().unwrap_or_default().bundle_id_for(&product);
    let platform = match req.triple.as_deref() {
        Some(t) if t.contains("macos") => Platform::Macos,
        _ => Platform::Ios,
    };
    // xtool ad-hoc signs (embedded rcodesign) only when entitlements are configured
    // (DevCommand.swift:80-101,147-157).
    let signed = yml.as_ref().is_some_and(|y| y.entitlements_path.is_some());
    Ok(Artifact {
        path,
        platform,
        bundle_id: Some(bundle_id),
        signed,
    })
}

/// Deterministic output `<pkg>/xtool/<Product>.{app,ipa}` (Packer.swift:130), used when the
/// "Wrote to" line is missing and the product is known from xtool.yml.
fn fallback_path(dir: &Path, yml: Option<&XtoolYml>, ipa: bool) -> Option<PathBuf> {
    let product = yml?.product.as_ref()?;
    let p = dir
        .join("xtool")
        .join(format!("{product}.{}", if ipa { "ipa" } else { "app" }));
    p.exists().then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_status_parse() {
        let out = "Darwin SDK is installed\n  Path: /root/.swiftpm/swift-sdks/darwin.artifactbundle\n  Flavor: slim\n  Version: epoch=4,darwinTools=1.1.0,oam=1.4.1\n";
        let s = parse_sdk_status(out);
        assert!(s.installed);
        assert_eq!(
            s.path.as_deref(),
            Some("/root/.swiftpm/swift-sdks/darwin.artifactbundle")
        );
        assert_eq!(s.flavor.as_deref(), Some("slim"));
        assert_eq!(
            s.version.as_deref(),
            Some("epoch=4,darwinTools=1.1.0,oam=1.4.1")
        );
        assert_eq!(parse_sdk_status("Not installed\n"), SdkStatus::default());
    }

    #[test]
    fn wrote_to() {
        let out = "Planning...\nBuilding...\n\rPackaging... 10%\rPackaging... 100%\nWrote to /w/xtool/Hello.ipa\n";
        assert_eq!(
            parse_wrote_to(out).unwrap(),
            PathBuf::from("/w/xtool/Hello.ipa")
        );
        let two = "Wrote to xtool/A.app\nsomething\nWrote to xtool/B.app  \n";
        assert_eq!(parse_wrote_to(two).unwrap(), PathBuf::from("xtool/B.app"));
        assert_eq!(parse_wrote_to("Building...\nerror\n"), None);
        assert_eq!(parse_wrote_to("Wrote to \n"), None);
        let with_space = "\rPackaging...Wrote to /my dir/xtool/My App.app\n";
        assert_eq!(
            parse_wrote_to(with_space),
            None,
            "prefix must start the line"
        );
        assert_eq!(
            parse_wrote_to("Wrote to /my dir/x.app\r\n").unwrap(),
            PathBuf::from("/my dir/x.app")
        );
    }

    #[test]
    fn fallback() {
        let d = tempfile::tempdir().unwrap();
        let y = XtoolYml {
            product: Some("P".into()),
            ..Default::default()
        };
        assert_eq!(fallback_path(d.path(), Some(&y), false), None);
        std::fs::create_dir_all(d.path().join("xtool/P.app")).unwrap();
        assert_eq!(
            fallback_path(d.path(), Some(&y), false).unwrap(),
            d.path().join("xtool/P.app")
        );
        assert_eq!(fallback_path(d.path(), None, false), None);
    }
}
