//! macOS builds of SwiftPM executables.
//!
//! On Linux: `swift build -c <cfg> --swift-sdk arm64-apple-macosx`, using the darwin Swift SDK
//! installed by xtool, which registers the `arm64-apple-macosx` / `x86_64-apple-macosx` triples
//! (xtool-org_xtool/Sources/XToolSupport/SDKBuilder.swift:135-137,171-230). On a macOS host with
//! no explicit triple the native toolchain is used instead (no `--swift-sdk`).

use std::path::PathBuf;
use std::time::Duration;

use macbox_core::process::{require_tool, run};
use macbox_core::{Artifact, Error, MacboxConfig, Platform, Result};
use tokio::process::Command;

use crate::argv::{swift_build_args, SWIFTPM_DEFAULT_TRIPLE};
use crate::bundle::{sanitize_bundle_component, wrap_app, InfoPlist};
use crate::detect::swift_executable_names;
use crate::{BuildRequest, BUILD_TIMEOUT};

const SWIFT_HINT: &str = "install a Swift 6.x toolchain (swift.org) and put `swift` on PATH";

/// Which `--swift-sdk` to pass, if any.
pub(crate) fn swift_sdk_for(triple: Option<&str>, host_is_macos: bool) -> Option<String> {
    match triple {
        Some(t) => Some(t.to_string()),
        None if host_is_macos => None,
        None => Some(SWIFTPM_DEFAULT_TRIPLE.to_string()),
    }
}

pub(crate) async fn build(cfg: &MacboxConfig, req: &BuildRequest) -> Result<Artifact> {
    let swift = require_tool("swift", SWIFT_HINT)?;
    if let Some(t) = req.triple.as_deref() {
        if !t.contains("macos") {
            return Err(Error::Config(format!(
                "SwiftPM macOS build needs a *-apple-macosx triple, got '{t}' (use the xtool-ios kind for iOS)"
            )));
        }
    }
    let manifest = std::fs::read_to_string(req.project_dir.join("Package.swift")).map_err(|e| {
        Error::NotFound(format!(
            "Package.swift in {}: {e}",
            req.project_dir.display()
        ))
    })?;
    let names = swift_executable_names(&manifest);
    let name = names.first().cloned().ok_or_else(|| {
        Error::Config("Package.swift declares no executable product or target".into())
    })?;

    let sdk = swift_sdk_for(req.triple.as_deref(), cfg!(target_os = "macos"));
    let product = (names.len() > 1).then_some(name.as_str());
    let mut c = Command::new(&swift);
    // Builds run project code (build scripts, manifests): never hand them macboxd's token.
    c.env_remove("MACBOXD_TOKEN");
    c.args(swift_build_args(
        req.release,
        sdk.as_deref(),
        product,
        false,
    ));
    c.current_dir(&req.project_dir);
    run(c, BUILD_TIMEOUT).await?;

    let mut c = Command::new(&swift);
    // Builds run project code (build scripts, manifests): never hand them macboxd's token.
    c.env_remove("MACBOXD_TOKEN");
    c.args(swift_build_args(req.release, sdk.as_deref(), None, true));
    c.current_dir(&req.project_dir);
    let out = run(c, Duration::from_secs(300)).await?;
    let bin_dir = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| Error::protocol("`swift build --show-bin-path` printed nothing"))?;
    let exe = bin_dir.join(&name);

    let info = InfoPlist {
        executable: name.clone(),
        bundle_id: format!("com.example.{}", sanitize_bundle_component(&name)),
        name: name.clone(),
        short_version: "1.0.0".into(),
        build_version: "1".into(),
        min_macos: cfg.sdk.macos_deployment_target.clone(),
    };
    let app = wrap_app(&exe, &bin_dir, &info)?;
    Ok(Artifact {
        path: app,
        platform: Platform::Macos,
        bundle_id: Some(info.bundle_id),
        signed: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_selection() {
        assert_eq!(
            swift_sdk_for(None, false).as_deref(),
            Some("arm64-apple-macosx")
        );
        assert_eq!(swift_sdk_for(None, true), None);
        assert_eq!(
            swift_sdk_for(Some("x86_64-apple-macosx"), true).as_deref(),
            Some("x86_64-apple-macosx")
        );
    }
}
