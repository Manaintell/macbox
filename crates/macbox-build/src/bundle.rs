//! Minimal macOS `.app` bundle creation: `Name.app/Contents/{MacOS/Name, Info.plist, PkgInfo}`.

use std::path::{Path, PathBuf};

use macbox_core::{Error, Result};

/// Values for a generated macOS `Info.plist`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoPlist {
    /// `CFBundleExecutable` (file name inside `Contents/MacOS`).
    pub executable: String,
    /// `CFBundleIdentifier`.
    pub bundle_id: String,
    /// `CFBundleName` / `CFBundleDisplayName`.
    pub name: String,
    /// `CFBundleShortVersionString`.
    pub short_version: String,
    /// `CFBundleVersion`.
    pub build_version: String,
    /// `LSMinimumSystemVersion`.
    pub min_macos: String,
}

/// Escape text for an XML element body / attribute.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids most control characters; drop them.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

impl InfoPlist {
    /// Render as an XML property list (Apple's PropertyList-1.0 DTD).
    pub fn to_xml(&self) -> String {
        let mut s = String::from(concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
            "<plist version=\"1.0\">\n<dict>\n"
        ));
        let strings: [(&str, &str); 10] = [
            ("CFBundleDevelopmentRegion", "en"),
            ("CFBundleDisplayName", &self.name),
            ("CFBundleExecutable", &self.executable),
            ("CFBundleIdentifier", &self.bundle_id),
            ("CFBundleInfoDictionaryVersion", "6.0"),
            ("CFBundleName", &self.name),
            ("CFBundlePackageType", "APPL"),
            ("CFBundleShortVersionString", &self.short_version),
            ("CFBundleVersion", &self.build_version),
            ("LSMinimumSystemVersion", &self.min_macos),
        ];
        for (k, v) in strings {
            s.push_str(&format!(
                "\t<key>{}</key>\n\t<string>{}</string>\n",
                xml_escape(k),
                xml_escape(v)
            ));
        }
        s.push_str("\t<key>CFBundleSupportedPlatforms</key>\n\t<array>\n\t\t<string>MacOSX</string>\n\t</array>\n");
        s.push_str("\t<key>NSHighResolutionCapable</key>\n\t<true/>\n");
        s.push_str("</dict>\n</plist>\n");
        s
    }
}

/// Turn an arbitrary name into a valid CFBundleIdentifier component
/// (alphanumerics, '-' and '.'; anything else becomes '-').
pub fn sanitize_bundle_component(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches(['-', '.']).to_string();
    if s.is_empty() {
        "app".into()
    } else {
        s
    }
}

/// Wrap a built Mach-O `executable` into `<out_dir>/<name>.app`, replacing any existing bundle.
///
/// Layout: `Contents/MacOS/<name>` (copied, mode 0755), `Contents/Info.plist`, `Contents/PkgInfo`.
///
/// # Errors
///
/// [`Error::NotFound`] if `executable` does not exist, [`Error::Io`] on file-system failures.
pub fn wrap_app(executable: &Path, out_dir: &Path, info: &InfoPlist) -> Result<PathBuf> {
    if !executable.is_file() {
        return Err(Error::NotFound(format!(
            "built executable {}",
            executable.display()
        )));
    }
    let app = out_dir.join(format!("{}.app", info.executable));
    if app.exists() {
        std::fs::remove_dir_all(&app)?;
    }
    let macos = app.join("Contents/MacOS");
    std::fs::create_dir_all(&macos)?;
    let dest = macos.join(&info.executable);
    std::fs::copy(executable, &dest)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::write(app.join("Contents/Info.plist"), info.to_xml())?;
    std::fs::write(app.join("Contents/PkgInfo"), "APPL????")?;
    Ok(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str) -> InfoPlist {
        InfoPlist {
            executable: name.into(),
            bundle_id: format!("com.example.{}", sanitize_bundle_component(name)),
            name: name.into(),
            short_version: "1.2.3".into(),
            build_version: "1".into(),
            min_macos: "13.0".into(),
        }
    }

    /// Very small well-formedness check: balanced tags, no stray '&' or '<' in text.
    fn assert_well_formed(xml: &str) {
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        let body = &xml[xml.find("<plist").unwrap()..];
        let mut stack: Vec<String> = Vec::new();
        let mut rest = body;
        while let Some(lt) = rest.find('<') {
            let text = &rest[..lt];
            assert!(!text.contains('>'), "stray '>' in {text:?}");
            if let Some(amp) = text.find('&') {
                let ent = &text[amp..];
                assert!(
                    ["&amp;", "&lt;", "&gt;", "&quot;", "&apos;"]
                        .iter()
                        .any(|e| ent.starts_with(e)),
                    "bad entity in {text:?}"
                );
            }
            let gt = rest[lt..].find('>').expect("unterminated tag") + lt;
            let tag = &rest[lt + 1..gt];
            if let Some(name) = tag.strip_prefix('/') {
                assert_eq!(stack.pop().as_deref(), Some(name), "mismatched </{name}>");
            } else if !tag.ends_with('/') {
                stack.push(tag.split_whitespace().next().unwrap().to_string());
            }
            rest = &rest[gt + 1..];
        }
        assert!(stack.is_empty(), "unclosed: {stack:?}");
    }

    #[test]
    fn plist_xml() {
        let xml = info("Hello").to_xml();
        assert_well_formed(&xml);
        assert!(xml.contains("<key>CFBundleExecutable</key>\n\t<string>Hello</string>"));
        assert!(xml.contains("<key>CFBundleIdentifier</key>\n\t<string>com.example.Hello</string>"));
        assert!(xml.contains("<string>APPL</string>"));
        assert!(xml.contains("<key>LSMinimumSystemVersion</key>\n\t<string>13.0</string>"));
    }

    #[test]
    fn plist_escaping() {
        let mut i = info("A&B <C> \"q\" 'x'\u{1}");
        i.bundle_id = "a.b".into();
        let xml = i.to_xml();
        assert_well_formed(&xml);
        assert!(xml.contains("A&amp;B &lt;C&gt; &quot;q&quot; &apos;x&apos;</string>"));
        assert_eq!(xml_escape("plain"), "plain");
    }

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_bundle_component("my_app 2"), "my-app-2");
        assert_eq!(sanitize_bundle_component("__"), "app");
        assert_eq!(sanitize_bundle_component("Foo.Bar"), "Foo.Bar");
    }

    #[test]
    fn wrap() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("hello");
        std::fs::write(&exe, b"\xcf\xfa\xed\xfe fake mach-o").unwrap();
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let app = wrap_app(&exe, &out, &info("hello")).unwrap();
        assert_eq!(app, out.join("hello.app"));
        assert!(app.join("Contents/MacOS/hello").is_file());
        assert_eq!(
            std::fs::read_to_string(app.join("Contents/PkgInfo")).unwrap(),
            "APPL????"
        );
        assert_well_formed(&std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(app.join("Contents/MacOS/hello"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755);
        }
        // Re-wrapping replaces the old bundle.
        std::fs::write(app.join("stale"), "x").unwrap();
        let app2 = wrap_app(&exe, &out, &info("hello")).unwrap();
        assert!(!app2.join("stale").exists());
        assert!(matches!(
            wrap_app(&d.path().join("nope"), &out, &info("x")),
            Err(Error::NotFound(_))
        ));
    }
}
