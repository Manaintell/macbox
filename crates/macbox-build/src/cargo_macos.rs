//! macOS builds of Rust crates through osxcross (docs/research/osxcross.md).

use std::path::{Path, PathBuf};

use macbox_core::process::{require_tool, run};
use macbox_core::{Artifact, Error, MacboxConfig, Platform, Result};
use tokio::process::Command;

use crate::argv::{
    cargo_build_args, cargo_osxcross_env, check_darwin_triple, pick_osxcross_clang,
    CARGO_DEFAULT_TRIPLE,
};
use crate::bundle::{sanitize_bundle_component, wrap_app, InfoPlist};
use crate::{BuildRequest, BUILD_TIMEOUT};

pub(crate) const OSXCROSS_HINT: &str =
    "build osxcross (scripts/extract-sdk.sh, then osxcross build.sh) and set sdk.osxcross_root / OSXCROSS_ROOT";

/// What macbox needs from `Cargo.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CrateInfo {
    /// Binary name to bundle (first `[[bin]]`, else the package name).
    pub bin: String,
    pub version: String,
    /// `[package.metadata.bundle] identifier` (cargo-bundle convention), if present.
    pub bundle_id: Option<String>,
}

/// Parse a `Cargo.toml` manifest.
pub(crate) fn parse_cargo_toml(text: &str) -> Result<CrateInfo> {
    let v: toml::Value =
        toml::from_str(text).map_err(|e| Error::Config(format!("Cargo.toml: {e}")))?;
    let pkg = v.get("package").ok_or_else(|| {
        Error::Config("Cargo.toml has no [package] (workspace roots are not supported; point at a member crate)".into())
    })?;
    let pkg_name = pkg
        .get("name")
        .and_then(|n| n.as_str())
        .ok_or_else(|| Error::Config("Cargo.toml: [package] has no name".into()))?;
    let bin = v
        .get("bin")
        .and_then(|b| b.as_array())
        .and_then(|a| a.first())
        .and_then(|b| b.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or(pkg_name)
        .to_string();
    let version = pkg
        .get("version")
        .and_then(|n| n.as_str())
        .unwrap_or("1.0.0")
        .to_string();
    let bundle_id = pkg
        .get("metadata")
        .and_then(|m| m.get("bundle"))
        .and_then(|b| b.get("identifier"))
        .and_then(|i| i.as_str())
        .map(str::to_string);
    Ok(CrateInfo {
        bin,
        version,
        bundle_id,
    })
}

/// Find the executable for binary `bin` in cargo's `--message-format=json` stdout
/// (`"reason":"compiler-artifact"` messages with a non-null `executable`).
pub(crate) fn find_executable(json_lines: &str, bin: &str) -> Option<PathBuf> {
    let mut fallback = None;
    for line in json_lines.lines() {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if msg.get("reason").and_then(|r| r.as_str()) != Some("compiler-artifact") {
            continue;
        }
        let Some(exe) = msg.get("executable").and_then(|e| e.as_str()) else {
            continue;
        };
        let target = msg.get("target");
        let is_bin = target
            .and_then(|t| t.get("kind"))
            .and_then(|k| k.as_array())
            .is_some_and(|k| k.iter().any(|x| x.as_str() == Some("bin")));
        if !is_bin {
            continue;
        }
        if target.and_then(|t| t.get("name")).and_then(|n| n.as_str()) == Some(bin) {
            return Some(PathBuf::from(exe));
        }
        fallback.get_or_insert_with(|| PathBuf::from(exe));
    }
    fallback
}

/// Locate the osxcross clang (and matching `-ar`) for `triple` in `<root>/bin`.
pub(crate) fn find_osxcross_tools(root: &Path, triple: &str) -> Result<(PathBuf, Option<PathBuf>)> {
    let bin = root.join("bin");
    let names: Vec<String> = std::fs::read_dir(&bin)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    let clang = pick_osxcross_clang(triple, &names).ok_or_else(|| {
        Error::tool_missing(
            format!("{}/<arch>-apple-darwin*-clang", bin.display()),
            OSXCROSS_HINT,
        )
    })?;
    let ar_name = format!("{}-ar", clang.trim_end_matches("-clang"));
    let ar = names.contains(&ar_name).then(|| bin.join(&ar_name));
    Ok((bin.join(clang), ar))
}

pub(crate) async fn build(cfg: &MacboxConfig, req: &BuildRequest) -> Result<Artifact> {
    let triple = req.triple.as_deref().unwrap_or(CARGO_DEFAULT_TRIPLE);
    check_darwin_triple(triple)?;
    let cargo = require_tool(
        "cargo",
        "install Rust via rustup and `rustup target add aarch64-apple-darwin`",
    )?;
    let manifest = std::fs::read_to_string(req.project_dir.join("Cargo.toml")).map_err(|e| {
        Error::NotFound(format!("Cargo.toml in {}: {e}", req.project_dir.display()))
    })?;
    let info = parse_cargo_toml(&manifest)?;

    let mut c = Command::new(&cargo);
    // Builds run project code (build scripts, manifests): never hand them macboxd's token.
    c.env_remove("MACBOXD_TOKEN");
    c.args(cargo_build_args(triple, req.release));
    c.current_dir(&req.project_dir);
    // On a macOS host the native Apple toolchain links darwin targets; elsewhere use osxcross.
    if !cfg!(target_os = "macos") {
        let (clang, ar) = find_osxcross_tools(&cfg.sdk.osxcross_root, triple)?;
        let path = std::env::var_os("PATH");
        for (k, v) in cargo_osxcross_env(
            triple,
            &clang,
            ar.as_deref(),
            &cfg.sdk.osxcross_root.join("bin"),
            &cfg.sdk.macos_deployment_target,
            path.as_deref(),
        ) {
            c.env(k, v);
        }
    } else {
        c.env("MACOSX_DEPLOYMENT_TARGET", &cfg.sdk.macos_deployment_target);
    }
    let out = run(c, BUILD_TIMEOUT).await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let exe = find_executable(&stdout, &info.bin).ok_or_else(|| {
        Error::NotFound(format!(
            "no binary target '{}' in cargo build output",
            info.bin
        ))
    })?;
    let out_dir = exe.parent().map(Path::to_path_buf).ok_or_else(|| {
        Error::protocol(format!("executable path has no parent: {}", exe.display()))
    })?;

    let plist = InfoPlist {
        executable: info.bin.clone(),
        bundle_id: info
            .bundle_id
            .clone()
            .unwrap_or_else(|| format!("com.example.{}", sanitize_bundle_component(&info.bin))),
        name: info.bin.clone(),
        short_version: info.version.clone(),
        build_version: info.version.clone(),
        min_macos: cfg.sdk.macos_deployment_target.clone(),
    };
    let app = wrap_app(&exe, &out_dir, &plist)?;
    Ok(Artifact {
        path: app,
        platform: Platform::Macos,
        bundle_id: Some(plist.bundle_id),
        signed: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_toml() {
        let i = parse_cargo_toml("[package]\nname = \"hello\"\nversion = \"0.3.1\"\n").unwrap();
        assert_eq!(
            i,
            CrateInfo {
                bin: "hello".into(),
                version: "0.3.1".into(),
                bundle_id: None
            }
        );
        let i = parse_cargo_toml(
            "[package]\nname='p'\nversion='1.0.0'\n[package.metadata.bundle]\nidentifier='dev.x.p'\n[[bin]]\nname='tool'\npath='src/main.rs'\n",
        )
        .unwrap();
        assert_eq!(i.bin, "tool");
        assert_eq!(i.bundle_id.as_deref(), Some("dev.x.p"));
        assert!(parse_cargo_toml("[workspace]\nmembers=['a']\n").is_err());
        assert!(parse_cargo_toml("not toml [").is_err());
    }

    #[test]
    fn cargo_json() {
        let out = r#"{"reason":"compiler-artifact","target":{"kind":["lib"],"name":"dep"},"executable":null}
{"reason":"compiler-artifact","target":{"kind":["custom-build"],"name":"build-script-build"},"executable":"/t/build/x/build-script-build"}
{"reason":"compiler-artifact","target":{"kind":["bin"],"name":"other"},"executable":"/t/aarch64-apple-darwin/debug/other"}
{"reason":"compiler-artifact","target":{"kind":["bin"],"name":"hello"},"executable":"/t/aarch64-apple-darwin/debug/hello"}
{"reason":"build-finished","success":true}"#;
        assert_eq!(
            find_executable(out, "hello").unwrap(),
            PathBuf::from("/t/aarch64-apple-darwin/debug/hello")
        );
        assert_eq!(
            find_executable(out, "nomatch").unwrap(),
            PathBuf::from("/t/aarch64-apple-darwin/debug/other")
        );
        assert_eq!(find_executable("garbage\n", "hello"), None);
    }

    #[test]
    fn osxcross_lookup() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(
            find_osxcross_tools(d.path(), "aarch64-apple-darwin"),
            Err(Error::ToolMissing { .. })
        ));
        let bin = d.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        for n in [
            "aarch64-apple-darwin25-clang",
            "aarch64-apple-darwin25-clang++",
            "aarch64-apple-darwin25-ar",
        ] {
            std::fs::write(bin.join(n), "").unwrap();
        }
        let (clang, ar) = find_osxcross_tools(d.path(), "aarch64-apple-darwin").unwrap();
        assert_eq!(clang, bin.join("aarch64-apple-darwin25-clang"));
        assert_eq!(ar.unwrap(), bin.join("aarch64-apple-darwin25-ar"));
        assert!(find_osxcross_tools(d.path(), "x86_64-apple-darwin").is_err());
    }
}
