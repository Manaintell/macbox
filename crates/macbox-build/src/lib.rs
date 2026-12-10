//! macbox-build: build and sign Apple apps from a Linux sandbox.
//!
//! Four project kinds are supported (see [`detect`]):
//!
//! - [`ProjectKind::Electron`]: an Electron app packaged with electron-builder by
//!   [`macbox_electron`] (an unpacked Linux build by default, or an unsigned macOS `.app` for a
//!   `*-apple-darwin` triple; see [`electron`]).
//! - [`ProjectKind::XtoolIos`]: a SwiftPM package built into an iOS `.app` / `.ipa` with
//!   `xtool dev build` (docs/research/xtool.md).
//! - [`ProjectKind::SwiftPmMacos`]: a SwiftPM package with an executable target, built with
//!   `swift build --swift-sdk arm64-apple-macosx` against xtool's darwin Swift SDK and wrapped
//!   into a minimal `Name.app`.
//! - [`ProjectKind::CargoMacos`]: a Rust crate cross-compiled with
//!   `cargo build --target aarch64-apple-darwin` through osxcross and wrapped into `Name.app`.
//!
//! Signing and notarization shell out to `rcodesign` ([`sign`], [`notarize`]); [`doctor`]
//! reports which of the required external tools are present.
//!
//! Every external process is spawned with stdin set to `/dev/null` and a timeout, through
//! [`macbox_core::process::run`]. Pure argv/env builders live in [`argv`] so they can be unit
//! tested without the tools installed.

pub mod argv;
pub mod bundle;
mod cargo_macos;
mod detect;
mod doctor;
pub mod electron;
mod sign;
mod swiftpm;
mod xtool;
pub mod xtool_yml;

use std::path::PathBuf;
use std::time::Duration;

use macbox_core::{Artifact, MacboxConfig, Result};

pub use detect::{detect, swift_executable_names, ProjectKind};
pub use doctor::{doctor, doctor_in, Check};
pub use sign::{notarize, sign};
pub use xtool::{parse_sdk_status, parse_wrote_to, SdkStatus};

/// Timeout for full builds (`xtool dev build`, `swift build`, `cargo build`).
pub const BUILD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// What to build.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildRequest {
    /// Directory containing `xtool.yml` / `Package.swift` / `Cargo.toml` / an Electron
    /// `package.json`.
    pub project_dir: PathBuf,
    /// Force a project kind instead of auto-detecting it with [`detect`].
    pub kind: Option<ProjectKind>,
    /// Release (optimized) build instead of debug.
    pub release: bool,
    /// For [`ProjectKind::XtoolIos`]: produce an `.ipa` instead of an `.app`. Ignored otherwise.
    pub ipa: bool,
    /// Target triple override. Defaults: `arm64-apple-ios` (xtool's own default),
    /// `arm64-apple-macosx` (SwiftPM), `aarch64-apple-darwin` (cargo), an unpacked Linux build
    /// of the host CPU (Electron; see [`electron::electron_target`]).
    pub triple: Option<String>,
}

/// Build the project described by `req` and return the resulting (unsigned unless xtool
/// ad-hoc signed it) artifact.
///
/// # Errors
///
/// [`macbox_core::Error::ToolMissing`] when xtool / swift / cargo / osxcross or the darwin SDK
/// is unavailable, [`macbox_core::Error::Process`] when the build fails,
/// [`macbox_core::Error::Timeout`] after [`BUILD_TIMEOUT`], and
/// [`macbox_core::Error::Config`] / [`macbox_core::Error::NotFound`] for malformed projects.
pub async fn build(cfg: &MacboxConfig, req: &BuildRequest) -> Result<Artifact> {
    let kind = match req.kind {
        Some(k) => k,
        None => detect(&req.project_dir)?,
    };
    tracing::info!(?kind, dir = %req.project_dir.display(), "building");
    match kind {
        ProjectKind::XtoolIos => xtool::build(req).await,
        ProjectKind::SwiftPmMacos => swiftpm::build(cfg, req).await,
        ProjectKind::CargoMacos => cargo_macos::build(cfg, req).await,
        ProjectKind::Electron => electron::build(req).await,
    }
}
