//! App bundle inspection and safe installation helpers (pure filesystem code, no processes).

use std::fs;
use std::path::{Component, Path, PathBuf};

use macbox_core::{Error, Result};

use crate::plist;

/// What we need to know about an installed `.app`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    /// CFBundleIdentifier.
    pub bundle_id: String,
    /// Executable path relative to the bundle root, e.g. `Contents/MacOS/Hello`.
    pub executable: PathBuf,
    /// CFBundleExecutable (the process name, used to tag log lines).
    pub executable_name: String,
}

/// Mach-O magic numbers (thin 32/64-bit, both endiannesses, and fat/universal).
pub fn is_macho(head: &[u8]) -> bool {
    matches!(
        head.get(..4),
        Some([0xfe, 0xed, 0xfa, 0xce])
            | Some([0xfe, 0xed, 0xfa, 0xcf])
            | Some([0xce, 0xfa, 0xed, 0xfe])
            | Some([0xcf, 0xfa, 0xed, 0xfe])
            | Some([0xca, 0xfe, 0xba, 0xbe])
            | Some([0xbe, 0xba, 0xfe, 0xca])
    )
}

/// Zip local-file-header magic.
pub fn is_zip(head: &[u8]) -> bool {
    head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06")
}

/// Read up to 8 bytes of a file.
pub fn read_head(p: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut f = fs::File::open(p)?;
    let mut b = vec![0u8; 8];
    let n = f.read(&mut b)?;
    b.truncate(n);
    Ok(b)
}

/// Bundle ids: reverse-DNS, `[A-Za-z0-9.-_]`, 1..=255 chars.
pub fn validate_bundle_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 255
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
    {
        return Err(Error::Config(format!(
            "invalid bundle id '{id}' (expected reverse-DNS like com.example.App)"
        )));
    }
    Ok(())
}

/// A single, harmless path component (no separators, not `.`/`..`, no NUL, not hidden-only).
pub fn validate_component(name: &str) -> Result<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0'])
        || name.len() > 255
    {
        return Err(Error::Config(format!("invalid file name '{name}'")));
    }
    Ok(())
}

/// Parse an `.app` bundle: `Contents/Info.plist` (macOS layout) or `Info.plist` (flat layout).
pub fn read_app_info(app: &Path) -> Result<AppInfo> {
    let (plist_path, exe_dir) = if app.join("Contents/Info.plist").is_file() {
        (
            app.join("Contents/Info.plist"),
            PathBuf::from("Contents/MacOS"),
        )
    } else if app.join("Info.plist").is_file() {
        (app.join("Info.plist"), PathBuf::new())
    } else {
        return Err(Error::Config(format!(
            "{} has no Contents/Info.plist",
            app.display()
        )));
    };
    let data = fs::read(&plist_path)?;
    let m = plist::parse_top_level_strings(&data)
        .map_err(|e| Error::Config(format!("{}: {e}", plist_path.display())))?;
    let bundle_id = m.get("CFBundleIdentifier").cloned().ok_or_else(|| {
        Error::Config(format!(
            "{} has no CFBundleIdentifier",
            plist_path.display()
        ))
    })?;
    validate_bundle_id(&bundle_id)?;
    let exe_name = match m.get("CFBundleExecutable") {
        Some(e) => e.clone(),
        None => app
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| Error::Config("cannot derive CFBundleExecutable".into()))?,
    };
    validate_component(&exe_name)?;
    let executable = exe_dir.join(&exe_name);
    let full = app.join(&executable);
    if !full.is_file() {
        return Err(Error::Config(format!(
            "bundle executable {} is missing",
            full.display()
        )));
    }
    Ok(AppInfo {
        bundle_id,
        executable,
        executable_name: exe_name,
    })
}

/// Validate `unzip -Z1` entry names: relative, no `..`, no backslashes or NUL.
pub fn validate_zip_entries(listing: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for raw in listing.lines() {
        let name = raw.trim_end_matches('\r');
        if name.is_empty() {
            continue;
        }
        let bad = name.starts_with('/')
            || name.contains('\\')
            || name.contains('\0')
            || name.split('/').any(|c| c == "..")
            || (name.len() >= 2 && name.as_bytes()[1] == b':');
        if bad {
            return Err(Error::Config(format!(
                "zip entry '{name}' escapes the extraction directory"
            )));
        }
        out.push(name.to_string());
    }
    if out.is_empty() {
        return Err(Error::Config("zip archive is empty".into()));
    }
    Ok(out)
}

/// Lexically resolve `rel` (a symlink target) against `base` (dir containing the link, relative
/// to the tree root). `None` if it is absolute or climbs out of the root.
///
/// Text only: it does not follow links already in the tree, so `Some` does not prove the link
/// stays inside on disk. [`copy_tree_safe`] also checks [`link_stays_inside`].
pub fn resolve_within(base: &Path, rel: &Path) -> Option<PathBuf> {
    if rel.is_absolute() {
        return None;
    }
    let mut stack: Vec<std::ffi::OsString> = Vec::new();
    for c in base.components().chain(rel.components()) {
        match c {
            Component::Normal(n) => stack.push(n.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                stack.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(stack.iter().collect())
}

/// Does the symlink at `link` (inside the tree rooted at `root`, which must be canonical) resolve,
/// *on disk*, to a path inside `root`?
///
/// The target is resolved with [`fs::canonicalize`], so links already in the tree are followed:
/// `a -> .` plus `evil -> a/a/../../x` is caught even though it looks harmless as text (a purely
/// lexical check like [`resolve_within`] cannot see that each `a` is the root). Dangling or
/// looping links do not resolve and are refused.
pub fn link_stays_inside(root: &Path, link: &Path) -> bool {
    let Ok(target) = fs::read_link(link) else {
        return false;
    };
    if target.is_absolute() {
        return false;
    }
    let Some(parent) = link.parent() else {
        return false;
    };
    match fs::canonicalize(parent.join(&target)) {
        Ok(real) => real.starts_with(root),
        Err(_) => false,
    }
}

/// Recursively copy `src` to `dst` (which must not exist). Regular files keep their permission
/// bits; symlinks are recreated only if relative and resolving, on disk and through any other
/// links in the tree, to an existing path inside `src` (frameworks use `Versions/Current -> A`
/// and `F -> Versions/Current/F`); anything else (absolute, escaping, dangling or looping links,
/// devices, fifos) is an error. `src` itself may be a symlink to the bundle; it is resolved first.
pub fn copy_tree_safe(src: &Path, dst: &Path) -> Result<()> {
    if dst.exists() {
        return Err(Error::Config(format!("{} already exists", dst.display())));
    }
    let root = fs::canonicalize(src)?;
    copy_rec(&root, &root, dst, Path::new(""))
}

fn copy_rec(root: &Path, src: &Path, dst: &Path, rel: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(src)?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        let target = fs::read_link(src)?;
        let base = rel.parent().unwrap_or(Path::new(""));
        // Lexical check first (cheap, clear error for absolute/`../` targets), then the on-disk
        // check that also follows links already in the tree.
        if resolve_within(base, &target).is_none() || !link_stays_inside(root, src) {
            return Err(Error::Config(format!(
                "refusing symlink {} -> {} (absolute, dangling, or resolves outside the bundle)",
                src.display(),
                target.display()
            )));
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, dst)?;
        #[cfg(not(unix))]
        return Err(Error::Config("symlinks are only supported on unix".into()));
        #[allow(unreachable_code)]
        return Ok(());
    }
    if ft.is_dir() {
        fs::create_dir(dst)?;
        let mut entries: Vec<_> = fs::read_dir(src)?.collect::<std::io::Result<_>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name();
            copy_rec(root, &e.path(), &dst.join(&name), &rel.join(&name))?;
        }
        return Ok(());
    }
    if ft.is_file() {
        fs::copy(src, dst)?;
        return Ok(());
    }
    Err(Error::Config(format!(
        "refusing special file {}",
        src.display()
    )))
}

/// Find the `.app` directory in an extracted archive: at the top level or one level down
/// (ignoring `__MACOSX`). Exactly one must exist.
pub fn find_app_dir(root: &Path) -> Result<PathBuf> {
    let mut found = Vec::new();
    for e in fs::read_dir(root)? {
        let e = e?;
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name == "__MACOSX" || !e.file_type()?.is_dir() {
            continue;
        }
        if name.ends_with(".app") {
            found.push(p);
        } else {
            for e2 in fs::read_dir(&p)? {
                let e2 = e2?;
                if e2.file_type()?.is_dir() && e2.file_name().to_string_lossy().ends_with(".app") {
                    found.push(e2.path());
                }
            }
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(Error::Config("archive contains no .app bundle".into())),
        n => Err(Error::Config(format!(
            "archive contains {n} .app bundles; expected exactly one"
        ))),
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A minimal macOS `Info.plist` (XML) for wrapping a bare executable.
pub fn info_plist_xml(bundle_id: &str, executable: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleIdentifier</key>
	<string>{}</string>
	<key>CFBundleExecutable</key>
	<string>{}</string>
	<key>CFBundleName</key>
	<string>{}</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
</dict>
</plist>
"#,
        xml_escape(bundle_id),
        xml_escape(executable),
        xml_escape(executable)
    )
}

/// Default bundle id for a wrapped bare executable: `local.macbox.<sanitised name>`.
pub fn default_bundle_id(exe_name: &str) -> String {
    let clean: String = exe_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!(
        "local.macbox.{}",
        if clean.is_empty() {
            "app".into()
        } else {
            clean
        }
    )
}

/// Create `<app>/Contents/{Info.plist,MacOS/<exe>}` around the executable at `exe_src`.
pub fn wrap_executable(exe_src: &Path, app: &Path, exe_name: &str, bundle_id: &str) -> Result<()> {
    validate_component(exe_name)?;
    validate_bundle_id(bundle_id)?;
    let macos = app.join("Contents/MacOS");
    fs::create_dir_all(&macos)?;
    let dst = macos.join(exe_name);
    fs::copy(exe_src, &dst)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dst, fs::Permissions::from_mode(0o755))?;
    }
    fs::write(
        app.join("Contents/Info.plist"),
        info_plist_xml(bundle_id, exe_name),
    )?;
    Ok(())
}

/// Scan `dir` for `*.app` bundles and return those whose Info.plist parses.
pub fn scan_apps(dir: &Path) -> Vec<(PathBuf, AppInfo)> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "app") && p.is_dir() {
            if let Ok(info) = read_app_info(&p) {
                out.push((p, info));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Path of `host` as seen inside Darling: the prefix is mounted at `/`, and the Linux root at
/// `/Volumes/SystemRoot` (both verified in an E2B sandbox with Darling v0.1.20260608).
pub fn darling_path(prefix: &Path, host: &Path) -> String {
    match host.strip_prefix(prefix) {
        Ok(rel) => format!("/{}", rel.to_string_lossy()),
        Err(_) => format!("/Volumes/SystemRoot{}", host.to_string_lossy()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_app(root: &Path, name: &str, id: &str, exe: &str) -> PathBuf {
        let app = root.join(name);
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/Info.plist"), info_plist_xml(id, exe)).unwrap();
        fs::write(
            app.join("Contents/MacOS").join(exe),
            [0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1],
        )
        .unwrap();
        app
    }

    #[test]
    fn magic_detection() {
        assert!(is_macho(&[0xcf, 0xfa, 0xed, 0xfe, 0]));
        assert!(is_macho(&[0xca, 0xfe, 0xba, 0xbe]));
        assert!(!is_macho(b"\x7fELF"));
        assert!(!is_macho(&[0xcf]));
        assert!(is_zip(b"PK\x03\x04rest"));
        assert!(!is_zip(b"PK"));
    }

    #[test]
    fn ids_and_components() {
        assert!(validate_bundle_id("com.example.App-1_x").is_ok());
        assert!(validate_bundle_id("").is_err());
        assert!(validate_bundle_id("a b").is_err());
        assert!(validate_bundle_id("../x").is_err());
        assert!(validate_component("Hello").is_ok());
        for bad in ["", ".", "..", "a/b", "a\\b"] {
            assert!(validate_component(bad).is_err(), "{bad}");
        }
        assert_eq!(default_bundle_id("My Tool"), "local.macbox.My-Tool");
    }

    #[test]
    fn reads_bundle_info() {
        let t = tempfile::tempdir().unwrap();
        let app = make_app(t.path(), "Hello.app", "dev.macbox.hello", "Hello");
        let info = read_app_info(&app).unwrap();
        assert_eq!(info.bundle_id, "dev.macbox.hello");
        assert_eq!(info.executable, PathBuf::from("Contents/MacOS/Hello"));
        assert_eq!(info.executable_name, "Hello");
        // missing executable
        let bad = make_app(t.path(), "Bad.app", "dev.bad", "Bad");
        fs::remove_file(bad.join("Contents/MacOS/Bad")).unwrap();
        assert!(read_app_info(&bad).is_err());
        // traversal in CFBundleExecutable
        let evil = make_app(t.path(), "Evil.app", "dev.evil", "Evil");
        fs::write(
            evil.join("Contents/Info.plist"),
            info_plist_xml("dev.evil", "../../x"),
        )
        .unwrap();
        assert!(read_app_info(&evil).is_err());
        // binary plist
        fs::write(evil.join("Contents/Info.plist"), b"bplist00junk").unwrap();
        assert!(read_app_info(&evil)
            .unwrap_err()
            .to_string()
            .contains("plutil"));
        assert!(read_app_info(t.path()).is_err());
        let found = scan_apps(t.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1.bundle_id, "dev.macbox.hello");
    }

    #[test]
    fn zip_entry_validation() {
        assert_eq!(
            validate_zip_entries("A.app/\nA.app/Contents/Info.plist\n")
                .unwrap()
                .len(),
            2
        );
        for bad in ["/etc/passwd", "A.app/../../x", "..", "a\\b", "C:x"] {
            assert!(validate_zip_entries(bad).is_err(), "{bad}");
        }
        assert!(validate_zip_entries("\n").is_err());
        // a name merely containing dots is fine
        assert!(validate_zip_entries("A.app/..hidden").is_ok());
    }

    #[test]
    fn resolve_within_root() {
        assert_eq!(
            resolve_within(Path::new("F.framework/Versions"), Path::new("A")),
            Some(PathBuf::from("F.framework/Versions/A"))
        );
        assert_eq!(
            resolve_within(Path::new("F.framework"), Path::new("Versions/Current/F")),
            Some(PathBuf::from("F.framework/Versions/Current/F"))
        );
        assert_eq!(
            resolve_within(Path::new("a"), Path::new("../b")),
            Some(PathBuf::from("b"))
        );
        assert_eq!(resolve_within(Path::new("a"), Path::new("../../b")), None);
        assert_eq!(resolve_within(Path::new(""), Path::new("/etc")), None);
    }

    #[cfg(unix)]
    #[test]
    fn copy_tree_keeps_internal_links_and_rejects_escapes() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let t = tempfile::tempdir().unwrap();
        let app = make_app(t.path(), "A.app", "dev.a", "A");
        fs::set_permissions(
            app.join("Contents/MacOS/A"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let fw = app.join("Contents/Frameworks/F.framework/Versions");
        fs::create_dir_all(fw.join("A")).unwrap();
        fs::write(fw.join("A/F"), b"x").unwrap();
        symlink("A", fw.join("Current")).unwrap();
        let dst = t.path().join("out/A.app");
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        copy_tree_safe(&app, &dst).unwrap();
        assert_eq!(
            fs::read_link(dst.join("Contents/Frameworks/F.framework/Versions/Current")).unwrap(),
            PathBuf::from("A")
        );
        assert_eq!(
            fs::read(dst.join("Contents/Frameworks/F.framework/Versions/Current/F")).unwrap(),
            b"x"
        );
        let mode = fs::metadata(dst.join("Contents/MacOS/A"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
        assert!(copy_tree_safe(&app, &dst).is_err(), "existing destination");

        symlink("/etc/passwd", app.join("Contents/evil")).unwrap();
        assert!(copy_tree_safe(&app, &t.path().join("out/B.app")).is_err());
        fs::remove_file(app.join("Contents/evil")).unwrap();
        symlink("../../../../x", app.join("Contents/evil2")).unwrap();
        assert!(copy_tree_safe(&app, &t.path().join("out/C.app")).is_err());
        fs::remove_file(app.join("Contents/evil2")).unwrap();
        // Dangling links are refused too.
        symlink("nope", app.join("Contents/dangling")).unwrap();
        assert!(copy_tree_safe(&app, &t.path().join("out/D.app")).is_err());
        fs::remove_file(app.join("Contents/dangling")).unwrap();
        // A bundle reached through a symlink is copied (the root is resolved first).
        symlink(&app, t.path().join("link.app")).unwrap();
        copy_tree_safe(&t.path().join("link.app"), &t.path().join("out/E.app")).unwrap();
        assert!(t.path().join("out/E.app/Contents/MacOS/A").is_file());
    }

    /// `a -> .` makes every `a` the bundle root, so `a/a/a/../../../secret` climbs out on disk
    /// although, as text, it resolves to `secret` inside the bundle.
    #[cfg(unix)]
    #[test]
    fn copy_tree_rejects_escape_through_inner_links() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let outer = t.path().join("outer");
        fs::create_dir_all(&outer).unwrap();
        // The file the link would expose: outside the bundle, but it exists.
        fs::write(outer.join("secret"), b"s").unwrap();
        let app = make_app(&outer, "A.app", "dev.a", "A");
        symlink(".", app.join("a")).unwrap();
        let evil = PathBuf::from("a/a/a/../secret");
        // As text this stays inside the bundle ...
        assert_eq!(
            resolve_within(Path::new(""), &evil),
            Some(PathBuf::from("a/a/secret"))
        );
        symlink(&evil, app.join("evil")).unwrap();
        // ... but on disk it is `<outer>/secret`.
        assert_eq!(fs::read(app.join("evil")).unwrap(), b"s");
        let root = fs::canonicalize(&app).unwrap();
        assert!(link_stays_inside(&root, &root.join("a")));
        assert!(!link_stays_inside(&root, &root.join("evil")));
        let dst = t.path().join("out/A.app");
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        let err = copy_tree_safe(&app, &dst).unwrap_err().to_string();
        assert!(err.contains("evil"), "{err}");

        // The deeper form from the review (`a/a/a/a/a/../../../../../etc/passwd`).
        fs::remove_file(app.join("evil")).unwrap();
        symlink("a/a/a/a/a/../../../../../etc/passwd", app.join("evil2")).unwrap();
        assert!(!link_stays_inside(&root, &root.join("evil2")));
        assert!(copy_tree_safe(&app, &t.path().join("out/B.app")).is_err());

        // Looping links are refused.
        fs::remove_file(app.join("evil2")).unwrap();
        symlink("l2", app.join("l1")).unwrap();
        symlink("l1", app.join("l2")).unwrap();
        assert!(copy_tree_safe(&app, &t.path().join("out/C.app")).is_err());
        fs::remove_file(app.join("l1")).unwrap();
        fs::remove_file(app.join("l2")).unwrap();

        // Framework layout through an inner link is still accepted.
        let fw = app.join("Contents/Frameworks/F.framework");
        fs::create_dir_all(fw.join("Versions/A")).unwrap();
        fs::write(fw.join("Versions/A/F"), b"x").unwrap();
        symlink("A", fw.join("Versions/Current")).unwrap();
        symlink("Versions/Current/F", fw.join("F")).unwrap();
        copy_tree_safe(&app, &t.path().join("out/D.app")).unwrap();
        assert_eq!(
            fs::read(t.path().join("out/D.app/Contents/Frameworks/F.framework/F")).unwrap(),
            b"x"
        );
    }

    #[test]
    fn finds_single_app() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("__MACOSX/X.app")).unwrap();
        assert!(find_app_dir(t.path()).is_err());
        make_app(&t.path().join("build"), "One.app", "dev.one", "One");
        assert_eq!(
            find_app_dir(t.path()).unwrap(),
            t.path().join("build/One.app")
        );
        make_app(t.path(), "Two.app", "dev.two", "Two");
        assert!(find_app_dir(t.path()).is_err());
    }

    #[test]
    fn wraps_bare_executable() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("tool");
        fs::write(&exe, [0xcf, 0xfa, 0xed, 0xfe]).unwrap();
        let app = t.path().join("tool.app");
        wrap_executable(&exe, &app, "tool", "local.macbox.tool").unwrap();
        let info = read_app_info(&app).unwrap();
        assert_eq!(info.bundle_id, "local.macbox.tool");
        assert_eq!(info.executable_name, "tool");
        assert!(info_plist_xml("a&b", "<x>").contains("a&amp;b"));
    }

    #[test]
    fn darling_paths() {
        let pre = Path::new("/home/u/.darling");
        assert_eq!(
            darling_path(
                pre,
                Path::new("/home/u/.darling/Applications/A.app/Contents/MacOS/A")
            ),
            "/Applications/A.app/Contents/MacOS/A"
        );
        assert_eq!(
            darling_path(pre, Path::new("/tmp/x")),
            "/Volumes/SystemRoot/tmp/x"
        );
    }
}
