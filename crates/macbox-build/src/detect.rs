//! Project-kind detection.

use std::path::Path;

use macbox_core::{Error, Platform, Result};
use serde::{Deserialize, Serialize};

/// The kinds of project macbox-build knows how to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectKind {
    /// SwiftPM package built into an iOS app by `xtool dev build`.
    XtoolIos,
    /// SwiftPM package with an executable target, built for macOS and wrapped into `.app`.
    SwiftPmMacos,
    /// Rust crate cross-compiled for macOS via osxcross and wrapped into `.app`.
    CargoMacos,
    /// Electron app (`package.json` with `electron` in (dev)dependencies), packaged with
    /// electron-builder by [`macbox_electron::build_with`]: an unpacked Linux build (default,
    /// runnable with the `electron` backend) or an unsigned macOS `.app` + zip.
    Electron,
}

impl ProjectKind {
    /// Every kind, in detection-priority order.
    pub const ALL: [ProjectKind; 4] = [
        ProjectKind::Electron,
        ProjectKind::XtoolIos,
        ProjectKind::SwiftPmMacos,
        ProjectKind::CargoMacos,
    ];

    /// Platforms this kind can build for. The first entry is what a build produces when no
    /// target triple is given.
    pub fn platforms(&self) -> &'static [Platform] {
        match self {
            ProjectKind::XtoolIos => &[Platform::Ios],
            ProjectKind::SwiftPmMacos | ProjectKind::CargoMacos => &[Platform::Macos],
            ProjectKind::Electron => &[Platform::Linux, Platform::Macos],
        }
    }

    /// The platform a build of this kind produces with `triple` (`None` = default).
    ///
    /// # Errors
    ///
    /// [`Error::Config`] if `triple` is not valid for this kind (see
    /// [`crate::electron::electron_target`] for Electron's triples).
    pub fn platform_for(&self, triple: Option<&str>) -> Result<Platform> {
        match self {
            ProjectKind::Electron => Ok(match crate::electron::electron_target(triple)? {
                macbox_electron::ElectronTarget::LinuxDir => Platform::Linux,
                macbox_electron::ElectronTarget::MacZip { .. } => Platform::Macos,
            }),
            other => Ok(other.platforms()[0]),
        }
    }

    /// A target triple that makes this kind build for `platform`, when `platform` is not the
    /// kind's default (Electron + macOS => `aarch64-apple-darwin`). `None` means "no triple
    /// needed" (or `platform` is not buildable; check [`ProjectKind::platforms`]).
    pub fn triple_for_platform(&self, platform: Platform) -> Option<&'static str> {
        match (self, platform) {
            (ProjectKind::Electron, Platform::Macos) => Some("aarch64-apple-darwin"),
            _ => None,
        }
    }
}

impl std::fmt::Display for ProjectKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ProjectKind::XtoolIos => "xtool-ios",
            ProjectKind::SwiftPmMacos => "swiftpm-macos",
            ProjectKind::CargoMacos => "cargo-macos",
            ProjectKind::Electron => "electron",
        })
    }
}

impl std::str::FromStr for ProjectKind {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().replace('_', "-").as_str() {
            "xtool-ios" | "xtool" | "ios" => Ok(ProjectKind::XtoolIos),
            "swiftpm-macos" | "swiftpm" | "swift" => Ok(ProjectKind::SwiftPmMacos),
            "cargo-macos" | "cargo" | "rust" => Ok(ProjectKind::CargoMacos),
            "electron" => Ok(ProjectKind::Electron),
            other => Err(Error::Config(format!(
                "unknown project kind '{other}' (expected xtool-ios|swiftpm-macos|cargo-macos|electron)"
            ))),
        }
    }
}

/// Detect the project kind of `dir`:
///
/// 1. `package.json` with `electron` in (dev)dependencies => [`ProjectKind::Electron`]
///    ([`macbox_electron::detect`]).
/// 2. `xtool.yml` present => [`ProjectKind::XtoolIos`].
/// 3. `Package.swift` declaring an executable product/target => [`ProjectKind::SwiftPmMacos`].
/// 4. `Cargo.toml` => [`ProjectKind::CargoMacos`].
/// 5. `Package.swift` without an executable => [`ProjectKind::XtoolIos`] (xtool's convention is a
///    single library product and it falls back to a default `xtool.yml`; docs/research/xtool.md).
///
/// # Errors
///
/// [`Error::NotFound`] if `dir` is not a directory or contains none of these files;
/// [`Error::Io`] if `Package.swift` cannot be read.
pub fn detect(dir: &Path) -> Result<ProjectKind> {
    if !dir.is_dir() {
        return Err(Error::NotFound(format!(
            "project directory {}",
            dir.display()
        )));
    }
    if macbox_electron::detect(dir).is_some() {
        return Ok(ProjectKind::Electron);
    }
    if dir.join("xtool.yml").is_file() {
        return Ok(ProjectKind::XtoolIos);
    }
    let pkg = dir.join("Package.swift");
    let swift_exec = if pkg.is_file() {
        Some(!swift_executable_names(&std::fs::read_to_string(&pkg)?).is_empty())
    } else {
        None
    };
    if swift_exec == Some(true) {
        return Ok(ProjectKind::SwiftPmMacos);
    }
    if dir.join("Cargo.toml").is_file() {
        return Ok(ProjectKind::CargoMacos);
    }
    if swift_exec == Some(false) {
        return Ok(ProjectKind::XtoolIos);
    }
    Err(Error::NotFound(format!(
        "no Electron package.json, xtool.yml, Package.swift or Cargo.toml in {}",
        dir.display()
    )))
}

/// Names of executables declared in a `Package.swift` manifest, best effort, without running
/// Swift: `.executable(name: "X", ...)` products first, then `.executableTarget(name: "X", ...)`.
///
/// This is a textual scan (comments are skipped line-wise); it does not evaluate the manifest.
pub fn swift_executable_names(manifest: &str) -> Vec<String> {
    let text: String = manifest
        .lines()
        .map(|l| match l.find("//") {
            Some(i) => &l[..i],
            None => l,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut products = names_after(&text, ".executable(");
    if products.is_empty() {
        products = names_after(&text, ".executableTarget(");
    }
    products
}

/// For each occurrence of `marker`, extract the string literal following `name:`.
fn names_after(text: &str, marker: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(marker) {
        rest = &rest[i + marker.len()..];
        let after = rest.trim_start();
        if let Some(after) = after.strip_prefix("name") {
            let after = after.trim_start();
            if let Some(after) = after.strip_prefix(':') {
                let after = after.trim_start();
                if let Some(after) = after.strip_prefix('"') {
                    if let Some(end) = after.find('"') {
                        let name = after[..end].to_string();
                        if !name.is_empty() && !out.contains(&name) {
                            out.push(name);
                        }
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXEC_PKG: &str = r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(
    name: "Hello",
    platforms: [.macOS(.v14)],
    products: [ .executable(name: "HelloApp", targets: ["Hello"]) ],
    targets: [ .executableTarget(name: "Hello") ]
)"#;

    const LIB_PKG: &str = r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(
    name: "Demo",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [ .library(name: "Demo", targets: ["Demo"]) ],
    targets: [ .target(name: "Demo") ]
    // .executableTarget(name: "Commented")
)"#;

    #[test]
    fn executable_names() {
        assert_eq!(swift_executable_names(EXEC_PKG), vec!["HelloApp"]);
        assert!(swift_executable_names(LIB_PKG).is_empty());
        let only_target = r#"targets: [.executableTarget( name : "Tool", path: "x")]"#;
        assert_eq!(swift_executable_names(only_target), vec!["Tool"]);
    }

    #[test]
    fn detect_kinds() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(detect(d.path()), Err(Error::NotFound(_))));
        assert!(matches!(
            detect(&d.path().join("missing")),
            Err(Error::NotFound(_))
        ));

        std::fs::write(d.path().join("Cargo.toml"), "[package]\nname='x'\n").unwrap();
        assert_eq!(detect(d.path()).unwrap(), ProjectKind::CargoMacos);

        std::fs::write(d.path().join("Package.swift"), EXEC_PKG).unwrap();
        assert_eq!(detect(d.path()).unwrap(), ProjectKind::SwiftPmMacos);

        // A library-only Package.swift does not shadow Cargo.toml...
        std::fs::write(d.path().join("Package.swift"), LIB_PKG).unwrap();
        assert_eq!(detect(d.path()).unwrap(), ProjectKind::CargoMacos);
        // ...but alone it is an xtool iOS package.
        std::fs::remove_file(d.path().join("Cargo.toml")).unwrap();
        assert_eq!(detect(d.path()).unwrap(), ProjectKind::XtoolIos);

        std::fs::write(d.path().join("Package.swift"), EXEC_PKG).unwrap();
        std::fs::write(d.path().join("xtool.yml"), "version: 1\nbundleID: a.b\n").unwrap();
        assert_eq!(detect(d.path()).unwrap(), ProjectKind::XtoolIos);
    }

    #[test]
    fn kind_parse_display() {
        for k in ProjectKind::ALL {
            assert_eq!(k.to_string().parse::<ProjectKind>().unwrap(), k);
        }
        assert!("gradle".parse::<ProjectKind>().is_err());
    }

    #[test]
    fn electron_detected_first() {
        let d = tempfile::tempdir().unwrap();
        // A package.json without electron is not an Electron project.
        std::fs::write(d.path().join("package.json"), r#"{"name":"web"}"#).unwrap();
        assert!(matches!(detect(d.path()), Err(Error::NotFound(_))));
        std::fs::write(d.path().join("Cargo.toml"), "[package]\nname='x'\n").unwrap();
        assert_eq!(detect(d.path()).unwrap(), ProjectKind::CargoMacos);
        std::fs::write(
            d.path().join("package.json"),
            r#"{"name":"app","devDependencies":{"electron":"^38.0.0"}}"#,
        )
        .unwrap();
        assert_eq!(detect(d.path()).unwrap(), ProjectKind::Electron);
    }

    #[test]
    fn kind_platforms() {
        assert_eq!(ProjectKind::XtoolIos.platforms(), &[Platform::Ios]);
        assert_eq!(
            ProjectKind::CargoMacos.platform_for(None).unwrap(),
            Platform::Macos
        );
        let e = ProjectKind::Electron;
        assert_eq!(e.platform_for(None).unwrap(), Platform::Linux);
        let mac = e.triple_for_platform(Platform::Macos).unwrap();
        assert_eq!(e.platform_for(Some(mac)).unwrap(), Platform::Macos);
        assert!(e.platform_for(Some("wasm32-unknown-unknown")).is_err());
        assert_eq!(
            ProjectKind::SwiftPmMacos.triple_for_platform(Platform::Macos),
            None
        );
    }
}
