//! Electron projects: map a [`BuildRequest`] onto [`macbox_electron::build_with`].
//!
//! macbox-electron owns detection and the electron-builder invocation (docs/research/electron.md);
//! this module only chooses the [`ElectronTarget`] from the request's target triple:
//!
//! | `triple` | Target | Output |
//! |---|---|---|
//! | none, `linux`, `<host-arch>-unknown-linux-gnu` | `--linux dir` | `dist/linux*-unpacked/` ([`Platform::Linux`]), runnable with the `electron` backend |
//! | `aarch64-apple-darwin`, `arm64-apple-macosx`, `mac-arm64` | `--mac zip --arm64` | unsigned `.app` + zip ([`Platform::Macos`]) |
//! | `x86_64-apple-darwin`, `x64-apple-macosx`, `mac-x64` | `--mac zip --x64` | unsigned `.app` + zip |
//! | `universal-apple-darwin`, `mac-universal` | `--mac zip --universal` | macOS hosts only ([`Error::Unsupported`] elsewhere) |
//!
//! A Linux triple for another CPU architecture is [`Error::Unsupported`]: macbox-electron's
//! `--linux dir` packs the host architecture only.
//!
//! [`Platform::Linux`]: macbox_core::Platform::Linux
//! [`Platform::Macos`]: macbox_core::Platform::Macos

use macbox_core::{Artifact, Error, Result};
use macbox_electron::{ElectronBuildOptions, ElectronBuildRequest, ElectronTarget, MacArch};

use crate::{BuildRequest, BUILD_TIMEOUT};

/// Normalize a CPU name from a triple (`arm64` => `aarch64`, `x64`/`amd64` => `x86_64`).
fn norm_arch(a: &str) -> &str {
    match a {
        "arm64" => "aarch64",
        "x64" | "amd64" => "x86_64",
        other => other,
    }
}

/// The electron-builder target for `triple` (see the module docs for the accepted values).
///
/// # Errors
///
/// [`Error::Config`] for an unrecognized triple; [`Error::Unsupported`] for a Linux triple whose
/// CPU differs from this host's.
pub fn electron_target(triple: Option<&str>) -> Result<ElectronTarget> {
    electron_target_for_host(triple, std::env::consts::ARCH)
}

/// [`electron_target`] with an explicit host CPU (`std::env::consts::ARCH` naming), for tests.
pub fn electron_target_for_host(triple: Option<&str>, host_arch: &str) -> Result<ElectronTarget> {
    let Some(t) = triple.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(ElectronTarget::LinuxDir);
    };
    let t = t.to_ascii_lowercase();
    let mac = |arch: &str| -> Option<MacArch> {
        match norm_arch(arch) {
            "aarch64" => Some(MacArch::Arm64),
            "x86_64" => Some(MacArch::X64),
            "universal" => Some(MacArch::Universal),
            _ => None,
        }
    };
    if t == "linux" || t == "linux-dir" {
        return Ok(ElectronTarget::LinuxDir);
    }
    if let Some(arch) = t.strip_prefix("mac-") {
        if let Some(a) = mac(arch) {
            return Ok(ElectronTarget::MacZip { arch: a });
        }
    }
    let (arch, rest) = t.split_once('-').unwrap_or((t.as_str(), ""));
    if rest.starts_with("apple-darwin") || rest.starts_with("apple-macos") {
        if let Some(a) = mac(arch) {
            return Ok(ElectronTarget::MacZip { arch: a });
        }
    }
    if rest.contains("linux") {
        let want = norm_arch(arch);
        if want == norm_arch(host_arch) {
            return Ok(ElectronTarget::LinuxDir);
        }
        return Err(Error::unsupported(
            "electron-build",
            format!(
                "a {want} Linux build on a {host_arch} host: `electron-builder --linux dir` is run for the \
                 host architecture only (omit the triple, or build on a {want} host)"
            ),
        ));
    }
    Err(Error::Config(format!(
        "unsupported target '{t}' for an Electron project (expected linux, \
         aarch64-apple-darwin, x86_64-apple-darwin or universal-apple-darwin)"
    )))
}

/// Build an Electron project with electron-builder through macbox-electron.
///
/// `req.release` is ignored (electron-builder always packages for distribution) and so is
/// `req.ipa`. The result is never signed: sign a macOS `.app` afterwards with [`crate::sign`].
///
/// # Errors
///
/// As [`macbox_electron::build_with`], plus [`electron_target`]'s errors.
pub async fn build(req: &BuildRequest) -> Result<Artifact> {
    let target = electron_target(req.triple.as_deref())?;
    if req.ipa {
        tracing::warn!("--ipa is ignored for Electron projects");
    }
    let opts = ElectronBuildOptions {
        timeout: BUILD_TIMEOUT,
        ..ElectronBuildOptions::default()
    };
    let out = macbox_electron::build_with(
        &ElectronBuildRequest {
            project_dir: req.project_dir.clone(),
            target,
            release: req.release,
        },
        &opts,
    )
    .await?;
    tracing::info!(
        artifact = %out.artifact.path.display(),
        zip = ?out.zip,
        "electron build finished"
    );
    Ok(out.artifact)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: Option<&str>) -> Result<ElectronTarget> {
        electron_target_for_host(s, "x86_64")
    }

    #[test]
    fn default_and_linux_targets() {
        assert_eq!(t(None).unwrap(), ElectronTarget::LinuxDir);
        assert_eq!(t(Some("  ")).unwrap(), ElectronTarget::LinuxDir);
        assert_eq!(t(Some("linux")).unwrap(), ElectronTarget::LinuxDir);
        assert_eq!(
            t(Some("x86_64-unknown-linux-gnu")).unwrap(),
            ElectronTarget::LinuxDir
        );
        assert_eq!(t(Some("amd64-linux")).unwrap(), ElectronTarget::LinuxDir);
        assert!(matches!(
            t(Some("aarch64-unknown-linux-gnu")),
            Err(Error::Unsupported { .. })
        ));
        assert_eq!(
            electron_target_for_host(Some("aarch64-unknown-linux-gnu"), "aarch64").unwrap(),
            ElectronTarget::LinuxDir
        );
    }

    #[test]
    fn mac_targets() {
        let mac = |a| ElectronTarget::MacZip { arch: a };
        assert_eq!(
            t(Some("aarch64-apple-darwin")).unwrap(),
            mac(MacArch::Arm64)
        );
        assert_eq!(t(Some("arm64-apple-macosx")).unwrap(), mac(MacArch::Arm64));
        assert_eq!(t(Some("X86_64-apple-darwin")).unwrap(), mac(MacArch::X64));
        assert_eq!(t(Some("mac-x64")).unwrap(), mac(MacArch::X64));
        assert_eq!(
            t(Some("universal-apple-darwin")).unwrap(),
            mac(MacArch::Universal)
        );
        assert_eq!(t(Some("mac-universal")).unwrap(), mac(MacArch::Universal));
    }

    #[test]
    fn bad_targets() {
        for bad in [
            "arm64-apple-ios",
            "wasm32-unknown-unknown",
            "mac-ppc",
            "windows",
        ] {
            assert!(matches!(t(Some(bad)), Err(Error::Config(_))), "{bad}");
        }
    }

    #[tokio::test]
    async fn build_rejects_non_electron_dir_before_running_anything() {
        let d = tempfile::tempdir().unwrap();
        let req = BuildRequest {
            project_dir: d.path().to_path_buf(),
            kind: Some(crate::ProjectKind::Electron),
            ..Default::default()
        };
        assert!(matches!(build(&req).await, Err(Error::Config(_))));
        let req = BuildRequest {
            triple: Some("sparc-sun-solaris".into()),
            ..req
        };
        assert!(matches!(build(&req).await, Err(Error::Config(_))));
    }
}
