//! Install-time conversion of compiled asset catalogs (`Assets.car`) with `car-extract`
//! (`runtime/assets`, see its INTEGRATION.md).
//!
//! Darling's AppKit (Cocotron) cannot read `Assets.car`. At install, every catalog in the
//! *private staged copy* of the bundle is converted with
//! `car-extract extract <Assets.car> <dir> --primary-idiom mac|phone`: loose
//! `name[@Nx].png` files next to the catalog (enough for `+[NSImage imageNamed:]` in light mode)
//! plus `macbox-assets/index.plist` for the assets shim (named colours, dark variants, UIKit).
//! `--overwrite` is never passed, so files the app ships itself are kept, and the user's
//! original bundle is never written. Failures are logged and never fail the install.

use std::path::{Path, PathBuf};

/// The catalog file name.
pub const CATALOG: &str = "Assets.car";

/// Every regular file named `Assets.car` below `root` (sorted). Symbolic links are neither
/// followed nor returned, so a link in the bundle cannot point the converter elsewhere.
pub fn find_catalogs(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(md) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if md.file_type().is_dir() {
                stack.push(p);
            } else if md.file_type().is_file() && e.file_name() == CATALOG {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// `mac` for a macOS bundle (`X.app/Contents/...`), `phone` for an iOS-style flat bundle
/// (`X.app/Assets.car`, no `Contents/`).
pub fn idiom_for(bundle_root: &Path) -> &'static str {
    if bundle_root.join("Contents").is_dir() {
        "mac"
    } else {
        "phone"
    }
}

/// `car-extract extract <car> <dir of car> --primary-idiom <idiom>`.
pub fn extract_argv(car_extract: &Path, car: &Path, idiom: &str) -> Vec<String> {
    let dir = car.parent().unwrap_or(Path::new("."));
    vec![
        car_extract.to_string_lossy().into_owned(),
        "extract".into(),
        car.to_string_lossy().into_owned(),
        dir.to_string_lossy().into_owned(),
        "--primary-idiom".into(),
        idiom.into(),
    ]
}

/// A one-line summary of car-extract's stdout (one JSON line:
/// `{"renditions":..,"images":..,"colors":..,"failed":..}`), or the raw text when it is not
/// JSON.
pub fn summarize(stdout: &[u8]) -> String {
    let text = String::from_utf8_lossy(stdout);
    let line = text.lines().rev().find(|l| l.trim_start().starts_with('{'));
    match line.and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok()) {
        Some(v) => format!(
            "{} renditions, {} images, {} colours, {} failed",
            v["renditions"], v["images"], v["colors"], v["failed"]
        ),
        None => text.trim().chars().take(300).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_catalogs_without_following_links() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("A.app");
        let res = app.join("Contents/Resources");
        let fw = app.join("Contents/Frameworks/F.framework/Resources");
        std::fs::create_dir_all(&res).unwrap();
        std::fs::create_dir_all(&fw).unwrap();
        std::fs::write(res.join(CATALOG), b"car").unwrap();
        std::fs::write(fw.join(CATALOG), b"car").unwrap();
        // A link to a catalog outside, and a directory link: neither followed.
        let outside = t.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join(CATALOG), b"car").unwrap();
        std::os::unix::fs::symlink(&outside, app.join("Contents/linked")).unwrap();
        let other = app.join("Contents/Other");
        std::fs::create_dir_all(&other).unwrap();
        std::os::unix::fs::symlink(outside.join(CATALOG), other.join(CATALOG)).unwrap();
        let found = find_catalogs(&app);
        assert_eq!(found, vec![fw.join(CATALOG), res.join(CATALOG)]);
        assert_eq!(idiom_for(&app), "mac");
        let ios = t.path().join("I.app");
        std::fs::create_dir_all(&ios).unwrap();
        assert_eq!(idiom_for(&ios), "phone");
    }

    #[test]
    fn argv_and_summary() {
        let a = extract_argv(
            Path::new("/b/car-extract"),
            Path::new("/p/A.app/Contents/Resources/Assets.car"),
            "mac",
        );
        assert_eq!(
            a,
            [
                "/b/car-extract",
                "extract",
                "/p/A.app/Contents/Resources/Assets.car",
                "/p/A.app/Contents/Resources",
                "--primary-idiom",
                "mac"
            ]
        );
        assert!(!a.iter().any(|x| x == "--overwrite"));
        assert_eq!(
            summarize(
                b"{\"renditions\":9,\"images\":4,\"colors\":3,\"failed\":0,\"failures\":[]}\n"
            ),
            "9 renditions, 4 images, 3 colours, 0 failed"
        );
        assert_eq!(summarize(b"oops"), "oops");
    }
}
