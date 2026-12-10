//! Installs `MacboxTheme.backend` (`runtime/fidelity`: macOS look plus the AppKit focus, click
//! and CPU fixes) into the Darling prefix.
//!
//! Cocotron's `NSDisplay` loads every bundle in
//! `AppKit.framework/Versions/C/Resources/Backends/`. The prefix directory on the Linux side is
//! the upper layer of Darling's overlay over `/usr/libexec/darling`, so a bundle copied to
//! `<prefix>/System/Library/Frameworks/AppKit.framework/Versions/C/Resources/Backends/` is seen
//! by every AppKit app in that prefix, with no root and no change to the installed Darling
//! (verified in E2B, 2026-12-10: `darling shell ls` of that folder listed it at once, with
//! darlingserver running). `runtime/fidelity/build-appkit-theme.sh build <out>` builds it with
//! `mac-cc`. Apps can still switch it off with `MACBOX_THEME=off` / `MACBOX_APPKIT_FIXES=off`
//! in their environment (`darling shell` passes macbox's environment through).

use std::path::{Path, PathBuf};

use macbox_core::{Error, Result};

use crate::bundle;

/// The bundle's directory name.
pub const THEME_BUNDLE: &str = "MacboxTheme.backend";
/// Backends folder relative to the prefix root.
pub const BACKENDS_REL: &str =
    "System/Library/Frameworks/AppKit.framework/Versions/C/Resources/Backends";

/// Where the bundle goes in `prefix`.
pub fn installed_path(prefix: &Path) -> PathBuf {
    prefix.join(BACKENDS_REL).join(THEME_BUNDLE)
}

/// Is `src` a theme bundle (`Contents/Info.plist` and `Contents/MacOS/MacboxTheme`)?
pub fn is_theme_bundle(src: &Path) -> bool {
    src.join("Contents/Info.plist").is_file() && src.join("Contents/MacOS/MacboxTheme").is_file()
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::read(a), std::fs::read(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Copy `src` into `prefix` unless an identical copy is there. Returns `Ok(true)` when it
/// (re)installed. The new copy is staged next to the destination and renamed into place.
pub fn install(src: &Path, prefix: &Path) -> Result<bool> {
    if !is_theme_bundle(src) {
        return Err(Error::Config(format!(
            "{} is not a MacboxTheme.backend bundle (Contents/Info.plist + Contents/MacOS/MacboxTheme); build it with runtime/fidelity/build-appkit-theme.sh build <dir>",
            src.display()
        )));
    }
    let dest = installed_path(prefix);
    let up_to_date = ["Contents/Info.plist", "Contents/MacOS/MacboxTheme"]
        .iter()
        .all(|f| same_file(&src.join(f), &dest.join(f)));
    if up_to_date {
        return Ok(false);
    }
    let dir = prefix.join(BACKENDS_REL);
    std::fs::create_dir_all(&dir)?;
    let stage = tempfile::Builder::new()
        .prefix(".macbox-theme-")
        .tempdir_in(&dir)?;
    let staged = stage.path().join(THEME_BUNDLE);
    bundle::copy_tree_safe(src, &staged)?;
    if std::fs::symlink_metadata(&dest).is_ok() {
        std::fs::remove_dir_all(&dest)?;
    }
    std::fs::rename(&staged, &dest)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(dir: &Path, bin: &[u8]) -> PathBuf {
        let b = dir.join(THEME_BUNDLE);
        std::fs::create_dir_all(b.join("Contents/MacOS")).unwrap();
        std::fs::write(b.join("Contents/Info.plist"), b"<plist/>").unwrap();
        std::fs::write(b.join("Contents/MacOS/MacboxTheme"), bin).unwrap();
        b
    }

    #[test]
    fn installs_once_and_updates() {
        let t = tempfile::tempdir().unwrap();
        let prefix = t.path().join("prefix");
        let src = make(&t.path().join("v1"), b"one");
        assert!(install(&src, &prefix).unwrap());
        let dest = installed_path(&prefix);
        assert_eq!(
            std::fs::read(dest.join("Contents/MacOS/MacboxTheme")).unwrap(),
            b"one"
        );
        assert!(
            !install(&src, &prefix).unwrap(),
            "identical copy is left alone"
        );
        let src2 = make(&t.path().join("v2"), b"two");
        assert!(install(&src2, &prefix).unwrap());
        assert_eq!(
            std::fs::read(dest.join("Contents/MacOS/MacboxTheme")).unwrap(),
            b"two"
        );
        // No staging leftovers.
        let names: Vec<_> = std::fs::read_dir(prefix.join(BACKENDS_REL))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [THEME_BUNDLE]);
        assert!(install(&t.path().join("nope"), &prefix).is_err());
    }
}
