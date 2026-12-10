//! Minimal reader for `xtool.yml` (schema: xtool-org_xtool/Sources/PackLib/PackSchema.swift:5-90).
//!
//! Only the top-level scalar keys macbox needs are read: `version`, `bundleID`, `orgID`,
//! `product`, `entitlementsPath` and `infoPath`. The parser handles the YAML subset xtool
//! itself generates (`key: value` lines, optional single/double quotes, `#` comments). Indented
//! lines (e.g. `extensions[].bundleID`) and sequences are ignored, so nested keys never shadow
//! top-level ones. Anything fancier (anchors, block scalars, flow maps) is not supported.

use std::path::Path;

use macbox_core::{Error, Result};

/// The subset of `xtool.yml` macbox uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XtoolYml {
    /// Schema version; xtool requires `1`.
    pub version: Option<u32>,
    /// Explicit bundle identifier (wins over `org_id`).
    pub bundle_id: Option<String>,
    /// Organization ID; bundle id becomes `<orgID>.<product>`.
    pub org_id: Option<String>,
    /// Library product to package when the package has several.
    pub product: Option<String>,
    /// Entitlements plist; when set xtool ad-hoc signs the app.
    pub entitlements_path: Option<String>,
    /// Info.plist merged over the generated keys.
    pub info_path: Option<String>,
}

impl XtoolYml {
    /// Parse `xtool.yml` text.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] if `version` is present but not an integer.
    pub fn parse(text: &str) -> Result<Self> {
        let mut out = XtoolYml::default();
        for raw in text.lines() {
            // Top-level keys only: no leading whitespace, not a sequence item or comment.
            if raw.is_empty() || raw.starts_with([' ', '\t', '-', '#']) || raw.starts_with("---") {
                continue;
            }
            let Some((key, value)) = raw.split_once(':') else {
                continue;
            };
            let key = key.trim();
            let Some(value) = scalar(value) else { continue };
            match key {
                "version" => {
                    let v = value.parse::<u32>().map_err(|_| {
                        Error::Config(format!("xtool.yml: invalid version '{value}'"))
                    })?;
                    out.version = Some(v);
                }
                "bundleID" => out.bundle_id = Some(value),
                "orgID" => out.org_id = Some(value),
                "product" => out.product = Some(value),
                "entitlementsPath" => out.entitlements_path = Some(value),
                "infoPath" => out.info_path = Some(value),
                _ => {}
            }
        }
        Ok(out)
    }

    /// Read and parse `<dir>/xtool.yml`. Returns `Ok(None)` if the file does not exist.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] on read failure, [`Error::Config`] on a malformed version.
    pub fn load(dir: &Path) -> Result<Option<Self>> {
        let path = dir.join("xtool.yml");
        if !path.is_file() {
            return Ok(None);
        }
        Ok(Some(Self::parse(&std::fs::read_to_string(path)?)?))
    }

    /// The CFBundleIdentifier xtool will use for `product` (PackSchema.swift `formBundleID`):
    /// `bundleID` if set, else `<orgID>.<product>`. When neither is set xtool falls back to
    /// `orgID: com.example` (DevCommand.swift:44-54).
    pub fn bundle_id_for(&self, product: &str) -> String {
        if let Some(b) = &self.bundle_id {
            return b.clone();
        }
        let org = self.org_id.as_deref().unwrap_or("com.example");
        format!("{org}.{product}")
    }
}

/// Normalize a YAML scalar: strip trailing comments and quotes. Empty / block values => None.
fn scalar(value: &str) -> Option<String> {
    let v = value.trim();
    if v.is_empty()
        || v.starts_with('|')
        || v.starts_with('>')
        || v.starts_with('[')
        || v.starts_with('{')
    {
        return None;
    }
    let unquoted = if let Some(rest) = v.strip_prefix('"') {
        let end = rest.find('"')?;
        rest[..end].replace("\\\"", "\"")
    } else if let Some(rest) = v.strip_prefix('\'') {
        let end = rest.find('\'')?;
        rest[..end].to_string()
    } else {
        // Unquoted: a comment starts at " #".
        let v = match v.find(" #") {
            Some(i) => &v[..i],
            None => v,
        };
        v.trim().to_string()
    };
    (!unquoted.is_empty()).then_some(unquoted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_generated() {
        // As written by `xtool new` (NewCommand.swift).
        let y = XtoolYml::parse("version: 1\nbundleID: com.example.Hello\n").unwrap();
        assert_eq!(y.version, Some(1));
        assert_eq!(y.bundle_id.as_deref(), Some("com.example.Hello"));
        assert_eq!(y.bundle_id_for("Ignored"), "com.example.Hello");
    }

    #[test]
    fn parse_full_with_nested() {
        let text = r#"
# comment
version: 1
orgID: "dev.macbox"   # trailing
product: 'MyApp'
entitlementsPath: App.entitlements
infoPath: Info.plist
resources:
  - Resources/a.png
extensions:
  - product: Widget
    bundleID: dev.macbox.MyApp.Widget
    infoPath: Widget.plist
"#;
        let y = XtoolYml::parse(text).unwrap();
        assert_eq!(y.org_id.as_deref(), Some("dev.macbox"));
        assert_eq!(
            y.bundle_id, None,
            "nested bundleID must not shadow top level"
        );
        assert_eq!(y.product.as_deref(), Some("MyApp"));
        assert_eq!(y.entitlements_path.as_deref(), Some("App.entitlements"));
        assert_eq!(y.info_path.as_deref(), Some("Info.plist"));
        assert_eq!(y.bundle_id_for("MyApp"), "dev.macbox.MyApp");
    }

    #[test]
    fn defaults_and_errors() {
        let y = XtoolYml::parse("").unwrap();
        assert_eq!(y.bundle_id_for("Foo"), "com.example.Foo");
        assert!(XtoolYml::parse("version: one\n").is_err());
        let y = XtoolYml::parse("bundleID: \"a.b\" \norgID: x\n").unwrap();
        assert_eq!(y.bundle_id_for("P"), "a.b");
    }

    #[test]
    fn load_file() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(XtoolYml::load(d.path()).unwrap(), None);
        std::fs::write(d.path().join("xtool.yml"), "version: 1\norgID: o\n").unwrap();
        assert_eq!(
            XtoolYml::load(d.path()).unwrap().unwrap().org_id.as_deref(),
            Some("o")
        );
    }
}
