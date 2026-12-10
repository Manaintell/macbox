//! Electron project detection from `package.json`.

use std::path::Path;

use serde_json::Value;

/// Largest `package.json` we are willing to parse (a real one is a few KiB).
const MAX_PACKAGE_JSON: u64 = 8 * 1024 * 1024;

/// electron-builder config files it auto-detects next to `package.json`
/// (electron-builder@a09debc website/docs/cli.md `migrate-schema`, website/docs/configuration.md:15).
pub const BUILDER_CONFIG_FILES: &[&str] = &[
    "electron-builder.yml",
    "electron-builder.yaml",
    "electron-builder.json",
    "electron-builder.json5",
    "electron-builder.toml",
    "electron-builder.js",
    "electron-builder.cjs",
    "electron-builder.mjs",
    "electron-builder.ts",
];

/// The JavaScript package manager a project uses. Decides how electron-builder is invoked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackageManager {
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

impl PackageManager {
    /// The program name on PATH.
    pub fn program(&self) -> &'static str {
        match self {
            PackageManager::Npm => "npx",
            PackageManager::Pnpm => "pnpm",
            PackageManager::Yarn => "yarn",
            PackageManager::Bun => "bun",
        }
    }

    /// Arguments placed before the electron-builder arguments, so that the locally installed
    /// `electron-builder` binary runs:
    ///
    /// - npm: `npx --no -- electron-builder` (`--no` refuses to install a missing package;
    ///   checked with npm 12.1.0, which still queries the registry first, so [`crate::build_with`]
    ///   requires `node_modules/.bin/electron-builder` before running it),
    /// - pnpm: `pnpm exec electron-builder`,
    /// - yarn (classic and berry): `yarn run electron-builder` (runs a package binary),
    /// - bun: `bun run electron-builder`.
    pub fn exec_prefix(&self) -> &'static [&'static str] {
        match self {
            PackageManager::Npm => &["--no", "--", "electron-builder"],
            PackageManager::Pnpm => &["exec", "electron-builder"],
            PackageManager::Yarn => &["run", "electron-builder"],
            PackageManager::Bun => &["run", "electron-builder"],
        }
    }
}

impl std::fmt::Display for PackageManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PackageManager::Npm => "npm",
            PackageManager::Pnpm => "pnpm",
            PackageManager::Yarn => "yarn",
            PackageManager::Bun => "bun",
        })
    }
}

/// An Electron project found by [`detect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElectronProject {
    /// `name` from package.json (empty if absent).
    pub name: String,
    /// `productName` from package.json, when set. electron-builder names the `.app` after it.
    pub product_name: Option<String>,
    /// A `build` key in package.json or an `electron-builder.*` config file exists.
    pub has_builder_config: bool,
    /// `electron-builder` is a (dev)dependency.
    pub has_electron_builder: bool,
    /// `build.appId` from package.json, when set.
    pub app_id: Option<String>,
    pub package_manager: PackageManager,
}

/// Detect an Electron project: a `package.json` in `dir` whose `dependencies` or
/// `devDependencies` contain `electron`. Returns `None` for anything else, including an
/// unreadable or malformed `package.json` (logged at debug level).
pub fn detect(dir: &Path) -> Option<ElectronProject> {
    let pj = dir.join("package.json");
    let meta = std::fs::metadata(&pj).ok()?;
    if !meta.is_file() || meta.len() > MAX_PACKAGE_JSON {
        return None;
    }
    let text = match std::fs::read_to_string(&pj) {
        Ok(t) => t,
        Err(e) => {
            tracing::debug!(path = %pj.display(), error = %e, "cannot read package.json");
            return None;
        }
    };
    let v: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            tracing::debug!(path = %pj.display(), error = %e, "malformed package.json");
            return None;
        }
    };
    let has_dep = |dep: &str| {
        ["dependencies", "devDependencies"]
            .iter()
            .any(|k| v.get(k).and_then(|d| d.get(dep)).is_some())
    };
    if !has_dep("electron") {
        return None;
    }
    let str_field = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let has_builder_config = v.get("build").is_some_and(Value::is_object)
        || BUILDER_CONFIG_FILES.iter().any(|f| dir.join(f).is_file());
    Some(ElectronProject {
        name: str_field("name").unwrap_or_default(),
        product_name: str_field("productName").filter(|s| !s.is_empty()),
        has_builder_config,
        has_electron_builder: has_dep("electron-builder"),
        app_id: v
            .get("build")
            .and_then(|b| b.get("appId"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string),
        package_manager: detect_package_manager(dir, &v),
    })
}

/// Package manager from package.json's `packageManager` field (e.g. `pnpm@9.1.0`), else from
/// the lockfile present, else npm.
fn detect_package_manager(dir: &Path, pkg: &Value) -> PackageManager {
    if let Some(pm) = pkg.get("packageManager").and_then(Value::as_str) {
        let name = pm.split('@').next().unwrap_or_default();
        match name {
            "pnpm" => return PackageManager::Pnpm,
            "yarn" => return PackageManager::Yarn,
            "bun" => return PackageManager::Bun,
            "npm" => return PackageManager::Npm,
            _ => {}
        }
    }
    let has = |f: &str| dir.join(f).is_file();
    if has("pnpm-lock.yaml") {
        PackageManager::Pnpm
    } else if has("yarn.lock") {
        PackageManager::Yarn
    } else if has("bun.lock") || has("bun.lockb") {
        PackageManager::Bun
    } else {
        PackageManager::Npm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, text: &str) {
        std::fs::write(dir.join(name), text).unwrap();
    }

    #[test]
    fn detects_dev_dependency_and_lockfile() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "package.json",
            r#"{"name":"my-app","productName":"My App","devDependencies":{"electron":"^38.0.0","electron-builder":"^26"},"build":{"appId":"com.example.my"}}"#,
        );
        write(d.path(), "pnpm-lock.yaml", "");
        let p = detect(d.path()).unwrap();
        assert_eq!(p.name, "my-app");
        assert_eq!(p.product_name.as_deref(), Some("My App"));
        assert!(p.has_builder_config);
        assert!(p.has_electron_builder);
        assert_eq!(p.app_id.as_deref(), Some("com.example.my"));
        assert_eq!(p.package_manager, PackageManager::Pnpm);
    }

    #[test]
    fn detects_dependency_and_config_file() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "package.json",
            r#"{"name":"x","dependencies":{"electron":"38"}}"#,
        );
        let p = detect(d.path()).unwrap();
        assert!(!p.has_builder_config);
        assert!(!p.has_electron_builder);
        assert_eq!(p.package_manager, PackageManager::Npm);
        write(d.path(), "electron-builder.yml", "appId: x\n");
        write(d.path(), "yarn.lock", "");
        let p = detect(d.path()).unwrap();
        assert!(p.has_builder_config);
        assert_eq!(p.package_manager, PackageManager::Yarn);
    }

    #[test]
    fn package_manager_field_wins() {
        let d = tempfile::tempdir().unwrap();
        write(
            d.path(),
            "package.json",
            r#"{"name":"x","packageManager":"bun@1.2.0","devDependencies":{"electron":"38"}}"#,
        );
        write(d.path(), "package-lock.json", "{}");
        assert_eq!(
            detect(d.path()).unwrap().package_manager,
            PackageManager::Bun
        );
    }

    #[test]
    fn rejects_non_electron_and_garbage() {
        let d = tempfile::tempdir().unwrap();
        assert!(detect(d.path()).is_none());
        write(
            d.path(),
            "package.json",
            r#"{"name":"web","dependencies":{"react":"19"}}"#,
        );
        assert!(detect(d.path()).is_none());
        write(d.path(), "package.json", "{not json");
        assert!(detect(d.path()).is_none());
        // `electron` mentioned elsewhere does not count.
        write(
            d.path(),
            "package.json",
            r#"{"name":"electron","keywords":["electron"]}"#,
        );
        assert!(detect(d.path()).is_none());
    }

    #[test]
    fn exec_prefixes() {
        assert_eq!(PackageManager::Npm.program(), "npx");
        assert_eq!(
            PackageManager::Npm.exec_prefix(),
            &["--no", "--", "electron-builder"]
        );
        assert_eq!(
            PackageManager::Pnpm.exec_prefix(),
            &["exec", "electron-builder"]
        );
        assert_eq!(PackageManager::Yarn.to_string(), "yarn");
    }
}
