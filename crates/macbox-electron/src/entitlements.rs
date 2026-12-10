//! Hardened-runtime entitlements for Electron apps, and per-path scopes for rcodesign.
//!
//! Sources (docs/research/electron.md, "entitlements (Electron defaults)"):
//! - electron-builder@a09debc templates/entitlements.mac.plist and website/docs/mac.md:110-126:
//!   the app bundle gets only `com.apple.security.cs.allow-jit` (V8 JIT).
//! - @electron/osx-sign@575d276 entitlements/default.darwin*.plist and src/sign.ts:153-175:
//!   GPU and Renderer helpers get allow-jit; the Plugin helper adds
//!   allow-unsigned-executable-memory and disable-library-validation; everything else nested
//!   (frameworks, `.node` modules, other helpers) gets `default.darwin.plist`.
//!
//! rcodesign signs nested bundles/frameworks/Mach-O recursively by default, but entitlements
//! and code-signature flags are **not** inherited by nested code (signing_settings.rs:270-276),
//! so each helper needs its own `-e <scope>:<plist>`; see [`electron_entitlement_scopes`].

use std::path::Path;

use macbox_core::{Error, Result};

const HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n  <dict>\n";
const FOOTER: &str = "  </dict>\n</plist>\n";

const ALLOW_JIT: &str = "com.apple.security.cs.allow-jit";
const UNSIGNED_EXEC_MEM: &str = "com.apple.security.cs.allow-unsigned-executable-memory";
const DISABLE_LIB_VALIDATION: &str = "com.apple.security.cs.disable-library-validation";
const NESTED_DEFAULT_EXTRA: &[&str] = &[
    "com.apple.security.device.audio-input",
    "com.apple.security.device.bluetooth",
    "com.apple.security.device.camera",
    "com.apple.security.device.print",
    "com.apple.security.device.usb",
    "com.apple.security.personal-information.location",
    "com.apple.security.personal-information.photos-library",
];

fn plist(keys: &[&str]) -> String {
    let mut s = String::from(HEADER);
    for k in keys {
        s.push_str("    <key>");
        s.push_str(k);
        s.push_str("</key>\n    <true/>\n");
    }
    s.push_str(FOOTER);
    s
}

/// Which entitlements file an Electron component gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntitlementsKind {
    /// The outer `.app` (main process): allow-jit.
    App,
    /// `<Name> Helper (GPU).app`: allow-jit.
    GpuHelper,
    /// `<Name> Helper (Renderer).app`: allow-jit.
    RendererHelper,
    /// `<Name> Helper (Plugin).app`: allow-jit, allow-unsigned-executable-memory,
    /// disable-library-validation.
    PluginHelper,
    /// Any other nested code (frameworks, the plain helper, `.node` modules): osx-sign's
    /// `default.darwin.plist` (allow-jit plus device/personal-information keys).
    NestedDefault,
}

impl EntitlementsKind {
    /// The plist XML for this kind.
    pub fn plist(&self) -> String {
        match self {
            EntitlementsKind::App
            | EntitlementsKind::GpuHelper
            | EntitlementsKind::RendererHelper => plist(&[ALLOW_JIT]),
            EntitlementsKind::PluginHelper => {
                plist(&[ALLOW_JIT, UNSIGNED_EXEC_MEM, DISABLE_LIB_VALIDATION])
            }
            EntitlementsKind::NestedDefault => {
                let mut keys = vec![ALLOW_JIT];
                keys.extend_from_slice(NESTED_DEFAULT_EXTRA);
                plist(&keys)
            }
        }
    }

    /// Classify a helper bundle by name, as osx-sign does (substring match, sign.ts:153-175).
    pub fn for_helper_name(name: &str) -> Self {
        if name.contains("(Plugin).app") {
            EntitlementsKind::PluginHelper
        } else if name.contains("(GPU).app") {
            EntitlementsKind::GpuHelper
        } else if name.contains("(Renderer).app") {
            EntitlementsKind::RendererHelper
        } else {
            EntitlementsKind::NestedDefault
        }
    }
}

/// Entitlements for the Electron **app bundle** under the hardened runtime: only
/// `com.apple.security.cs.allow-jit`, as electron-builder v27 and Chromium grant. Pass it to
/// rcodesign as `-e @main:<file>`.
pub fn electron_entitlements_plist() -> String {
    EntitlementsKind::App.plist()
}

/// Entitlements for the `<Name> Helper (Plugin).app` helper.
pub fn electron_plugin_helper_entitlements_plist() -> String {
    EntitlementsKind::PluginHelper.plist()
}

/// One rcodesign entitlements scope: pass as `-e <scope>:<file with kind.plist()>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntitlementScope {
    /// `@main`, or a bundle-relative path such as `Contents/Frameworks/My App Helper (GPU).app`.
    /// rcodesign maps a path scope naming a nested bundle to that bundle's main executable
    /// (research: rcodesign scoping syntax; inferred from source, not run).
    pub scope: String,
    pub kind: EntitlementsKind,
}

/// The per-scope entitlements for a built Electron `.app`: `@main` for the app, plus one scope
/// per `Contents/Frameworks/*Helper*.app` found on disk.
///
/// # Errors
///
/// [`Error::NotFound`] if `app` has no `Contents/`, [`Error::Config`] if a helper path contains
/// `:` (rcodesign splits scoped values on the first `:`).
pub fn electron_entitlement_scopes(app: &Path) -> Result<Vec<EntitlementScope>> {
    if !app.join("Contents").is_dir() {
        return Err(Error::NotFound(format!(
            "{} is not an app bundle (no Contents/)",
            app.display()
        )));
    }
    let mut out = vec![EntitlementScope {
        scope: "@main".into(),
        kind: EntitlementsKind::App,
    }];
    let mut helpers: Vec<String> = match std::fs::read_dir(app.join("Contents/Frameworks")) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".app") && n.contains("Helper"))
            .collect(),
        Err(_) => Vec::new(),
    };
    helpers.sort();
    for h in helpers {
        if h.contains(':') {
            return Err(Error::Config(format!(
                "helper bundle name '{h}' contains ':' and cannot be used as an rcodesign scope"
            )));
        }
        out.push(EntitlementScope {
            kind: EntitlementsKind::for_helper_name(&h),
            scope: format!("Contents/Frameworks/{h}"),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_plist_is_jit_only() {
        let p = electron_entitlements_plist();
        assert!(p.starts_with("<?xml"));
        assert!(p.contains("<key>com.apple.security.cs.allow-jit</key>\n    <true/>"));
        assert!(!p.contains("disable-library-validation"));
        assert!(!p.contains("allow-unsigned-executable-memory"));
        assert_eq!(p.matches("<key>").count(), 1);
    }

    #[test]
    fn plugin_and_nested_plists() {
        let p = electron_plugin_helper_entitlements_plist();
        assert_eq!(p.matches("<key>").count(), 3);
        assert!(p.contains(DISABLE_LIB_VALIDATION));
        let n = EntitlementsKind::NestedDefault.plist();
        assert_eq!(n.matches("<key>").count(), 8);
        assert!(n.contains("personal-information.photos-library"));
    }

    #[test]
    fn scopes_from_bundle() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("My App.app");
        for h in [
            "My App Helper.app",
            "My App Helper (GPU).app",
            "My App Helper (Plugin).app",
            "My App Helper (Renderer).app",
            "Electron Framework.framework",
        ] {
            std::fs::create_dir_all(app.join("Contents/Frameworks").join(h)).unwrap();
        }
        let s = electron_entitlement_scopes(&app).unwrap();
        assert_eq!(
            s[0],
            EntitlementScope {
                scope: "@main".into(),
                kind: EntitlementsKind::App
            }
        );
        assert_eq!(s.len(), 5);
        let find = |n: &str| {
            s.iter()
                .find(|x| x.scope == format!("Contents/Frameworks/{n}"))
                .unwrap()
                .kind
        };
        assert_eq!(
            find("My App Helper (Plugin).app"),
            EntitlementsKind::PluginHelper
        );
        assert_eq!(find("My App Helper (GPU).app"), EntitlementsKind::GpuHelper);
        assert_eq!(
            find("My App Helper (Renderer).app"),
            EntitlementsKind::RendererHelper
        );
        assert_eq!(find("My App Helper.app"), EntitlementsKind::NestedDefault);
        assert!(electron_entitlement_scopes(d.path()).is_err());
    }
}
