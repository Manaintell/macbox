//! Pure argv / environment builders for every external tool, kept free of I/O so they can be
//! unit tested. Citations point at the reference checkouts summarized in docs/research.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use macbox_core::{Error, Result};

/// Default `xtool dev build --triple` (DevCommand.swift:10-23).
pub const XTOOL_DEFAULT_TRIPLE: &str = "arm64-apple-ios";
/// Default SwiftPM triple for macOS builds. xtool's darwin SDK registers `arm64-apple-macosx`
/// and `x86_64-apple-macosx` (xtool-org_xtool/Sources/XToolSupport/SDKBuilder.swift:135-137,171-230).
pub const SWIFTPM_DEFAULT_TRIPLE: &str = "arm64-apple-macosx";
/// Default Rust target for macOS builds.
pub const CARGO_DEFAULT_TRIPLE: &str = "aarch64-apple-darwin";

fn os(s: impl Into<OsString>) -> OsString {
    s.into()
}

/// `xtool dev build [--configuration release] [--ipa] [--triple <t>]`.
///
/// Never passes `--sign` (that needs an Apple login); flags per
/// xtool-org_xtool/Sources/XToolSupport/DevCommand.swift:10-23.
pub fn xtool_build_args(release: bool, ipa: bool, triple: Option<&str>) -> Vec<OsString> {
    let mut a = vec![os("dev"), os("build")];
    if release {
        a.extend([os("--configuration"), os("release")]);
    }
    if ipa {
        a.push(os("--ipa"));
    }
    if let Some(t) = triple {
        a.extend([os("--triple"), os(t)]);
    }
    a
}

/// `xtool sdk status` (SDKCommand.swift:130-146).
pub fn xtool_sdk_status_args() -> Vec<OsString> {
    vec![os("sdk"), os("status")]
}

/// `swift build -c <debug|release> [--swift-sdk <triple>] [--product <name>] [--show-bin-path]`.
///|release> [--swift-sdk <triple>] [--show-bin-path]`.
///
/// `swift_sdk` is `None` for a native build (macOS host using the installed Xcode/CLT SDK).
pub fn swift_build_args(
    release: bool,
    swift_sdk: Option<&str>,
    product: Option<&str>,
    show_bin_path: bool,
) -> Vec<OsString> {
    let mut a = vec![
        os("build"),
        os("-c"),
        os(if release { "release" } else { "debug" }),
    ];
    if let Some(t) = swift_sdk {
        a.extend([os("--swift-sdk"), os(t)]);
    }
    if let Some(p) = product {
        a.extend([os("--product"), os(p)]);
    }
    if show_bin_path {
        a.push(os("--show-bin-path"));
    }
    a
}

/// `cargo build --target <triple> [--release] --message-format=json-render-diagnostics`.
///
/// JSON messages let us find the produced executable without guessing the target dir.
pub fn cargo_build_args(triple: &str, release: bool) -> Vec<OsString> {
    let mut a = vec![os("build"), os("--target"), os(triple)];
    if release {
        a.push(os("--release"));
    }
    a.push(os("--message-format=json-render-diagnostics"));
    a
}

/// Reject non-macOS Rust triples on the osxcross path (osxcross wrapper only accepts
/// darwin/macosx/macos: tpoechtrager_osxcross/wrapper/src/tools/toolchain.cpp:301-313).
pub fn check_darwin_triple(triple: &str) -> Result<()> {
    let parts: Vec<&str> = triple.split('-').collect();
    if parts.len() == 3 && parts[1] == "apple" && parts[2] == "darwin" && !parts[0].is_empty() {
        Ok(())
    } else {
        Err(Error::Config(format!(
            "cargo target '{triple}' is not a macOS triple (<arch>-apple-darwin); osxcross supports macOS SDKs only"
        )))
    }
}

/// Environment for `cargo build --target <triple>` through osxcross.
///
/// Uses target-scoped `CC_<triple>` / `AR_<triple>` (not bare `CC`/`AR`, which would also
/// redirect host build scripts) plus `CARGO_TARGET_<TRIPLE>_LINKER`, `MACOSX_DEPLOYMENT_TARGET`
/// and `PATH` with `<osxcross>/bin` prepended. Mapping per docs/research/osxcross.md
/// recommendation 4 (inferred; osxcross ships no cargo guidance).
pub fn cargo_osxcross_env(
    triple: &str,
    clang: &Path,
    ar: Option<&Path>,
    osxcross_bin: &Path,
    deployment_target: &str,
    current_path: Option<&std::ffi::OsStr>,
) -> Vec<(OsString, OsString)> {
    let lower = triple.replace('-', "_");
    let upper = lower.to_ascii_uppercase();
    let mut env = vec![
        (
            os(format!("CARGO_TARGET_{upper}_LINKER")),
            clang.as_os_str().to_owned(),
        ),
        (os(format!("CC_{lower}")), clang.as_os_str().to_owned()),
    ];
    let cxx = PathBuf::from(format!("{}++", clang.display()));
    env.push((os(format!("CXX_{lower}")), cxx.into_os_string()));
    if let Some(ar) = ar {
        env.push((os(format!("AR_{lower}")), ar.as_os_str().to_owned()));
    }
    env.push((os("MACOSX_DEPLOYMENT_TARGET"), os(deployment_target)));
    let mut paths = vec![osxcross_bin.to_path_buf()];
    if let Some(p) = current_path {
        paths.extend(std::env::split_paths(p));
    }
    if let Ok(joined) = std::env::join_paths(paths) {
        env.push((os("PATH"), joined));
    }
    env
}

/// Pick the osxcross clang for `triple` from a list of file names in `<osxcross>/bin`:
/// `<arch>-apple-darwinNN-clang` (wrapper/build_wrapper.sh:107-173). `aarch64` also matches the
/// `arm64-` alias. Exact `-clang` suffix only (not `-clang++`); deterministic (sorted, last =
/// highest darwin version).
pub fn pick_osxcross_clang(triple: &str, file_names: &[String]) -> Option<String> {
    let arch = triple.split('-').next().unwrap_or_default();
    let mut prefixes = vec![format!("{arch}-apple-darwin")];
    if arch == "aarch64" {
        prefixes.push("arm64-apple-darwin".into());
    }
    for prefix in prefixes {
        let mut hits: Vec<&String> = file_names
            .iter()
            .filter(|n| n.starts_with(&prefix) && n.ends_with("-clang"))
            .filter(|n| {
                // middle must be the darwin version, e.g. "25.5"
                let mid = &n[prefix.len()..n.len() - "-clang".len()];
                !mid.contains('-')
            })
            .collect();
        hits.sort();
        if let Some(h) = hits.last() {
            return Some((*h).clone());
        }
    }
    None
}

/// Inputs for [`rcodesign_sign_args`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignArgs {
    /// `--p12-file`; `None` => ad-hoc signing.
    pub p12_file: Option<PathBuf>,
    /// `--p12-password-file` (first line is the password). Required with `p12_file`.
    pub p12_password_file: Option<PathBuf>,
    /// Absolute entitlements plist, passed as `-e @main:<path>`.
    pub entitlements: Option<PathBuf>,
    /// Turn on the hardened runtime (`--code-signature-flags runtime`). Apple's notary
    /// service rejects Mach-O binaries without it. Only for macOS signing with a p12.
    pub hardened_runtime: bool,
    /// `--for-notarization`: hardened runtime on every Mach-O in the bundle, plus rcodesign's
    /// notarization checks (Developer ID certificate, timestamp) (cli/mod.rs:1480-1499,
    /// signing_settings.rs:693-712). Supersedes `hardened_runtime`. macOS + p12 only.
    pub for_notarization: bool,
    /// Extra `-e <scope>:<abs plist>` entries for nested code, e.g.
    /// `("Contents/Frameworks/App Helper (GPU).app", "/tmp/gpu.plist")`. rcodesign does not
    /// let entitlements reach nested bundles, so each needs its own scope
    /// (docs/research/electron.md "rcodesign: settings not inherited"). Scopes must not contain
    /// ':' (rcodesign splits on the first one) and must not be `@main` (use `entitlements`).
    pub scoped_entitlements: Vec<(String, PathBuf)>,
    /// `--timestamp-url <url|none>`. `None` = omit the flag, so rcodesign uses its default,
    /// Apple's time-stamp server `http://timestamp.apple.com/ts01`, and contacts it whenever it
    /// signs with a certificate (apple-codesign 0.29 cli/mod.rs:69,1446-1451,1532-1537).
    /// `Some("none")` turns secure timestamps off, which keeps signing offline. Must not be
    /// `none` together with `for_notarization` (notarization needs a timestamp:
    /// signing_settings.rs:1412-1415).
    pub timestamp_url: Option<String>,
    /// `--team-name <TEAMID>`: the team identifier written into every CodeDirectory. rcodesign
    /// otherwise copies it from the certificate, and only when the certificate chains to an
    /// Apple CA (signing_settings.rs:470-500); `--team-name` is applied after that and wins
    /// (cli/mod.rs:1547-1556). Must be ASCII alphanumeric (Apple team IDs are 10 characters,
    /// e.g. `ABCDE12345`).
    pub team_name: Option<String>,
}

/// `rcodesign -C /dev/null sign [--p12-file P --p12-password-file F]
/// [--timestamp-url <url|none>] [--team-name <TEAMID>]
/// [--for-notarization | --code-signature-flags runtime] [-e @main:/abs] <input>`.
///
/// - `-C /dev/null` skips stray `rcodesign.toml` files (apple-codesign/src/cli/mod.rs:2433-2489).
/// - The p12 password is never on argv; only `--p12-password-file` is used
///   (cli/certificate_source.rs:363-385). Without it rcodesign would prompt on a TTY.
/// - Entitlements use the explicit `@main:` scope: rcodesign splits scoped values on the first
///   ':' and only the exact string `@main` is the main scope (docs/research/critic.md;
///   cli/mod.rs:1193-1203, signing_settings.rs:184-212).
/// - Signs in place (no output path).
///
/// # Errors
///
/// [`Error::Config`] if a p12 is given without a password file, the entitlements path is not
/// absolute, the timestamp URL or team name is malformed, or `for_notarization` is combined
/// with `timestamp_url = "none"`.
pub fn rcodesign_sign_args(input: &Path, a: &SignArgs) -> Result<Vec<OsString>> {
    let mut v = vec![os("-C"), os("/dev/null"), os("sign")];
    if let Some(p12) = &a.p12_file {
        let Some(pw) = &a.p12_password_file else {
            return Err(Error::Config(
                "a p12 password file is required with --p12-file (rcodesign would prompt)".into(),
            ));
        };
        v.extend([os("--p12-file"), p12.as_os_str().to_owned()]);
        v.extend([os("--p12-password-file"), pw.as_os_str().to_owned()]);
    }
    if let Some(url) = &a.timestamp_url {
        let ok = url == "none"
            || ((url.starts_with("http://") || url.starts_with("https://"))
                && !url.chars().any(|c| c.is_whitespace() || c.is_control()));
        if !ok {
            return Err(Error::Config(format!(
                "invalid timestamp URL {url:?} (use an http(s) URL or \"none\")"
            )));
        }
        if url == "none" && a.for_notarization {
            return Err(Error::Config(
                "--for-notarization needs a time-stamp server; timestamp_url must not be \"none\""
                    .into(),
            ));
        }
        v.extend([os("--timestamp-url"), os(url.as_str())]);
    }
    if let Some(team) = &a.team_name {
        if team.is_empty() || !team.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Error::Config(format!(
                "invalid team identifier {team:?} (expected ASCII letters and digits, e.g. ABCDE12345)"
            )));
        }
        v.extend([os("--team-name"), os(team.as_str())]);
    }
    if a.for_notarization {
        v.push(os("--for-notarization"));
    } else if a.hardened_runtime {
        v.extend([os("--code-signature-flags"), os("runtime")]);
    }
    if let Some(e) = &a.entitlements {
        if !e.is_absolute() {
            return Err(Error::Config(format!(
                "entitlements path must be absolute: {}",
                e.display()
            )));
        }
        let mut scoped = os("@main:");
        scoped.push(e.as_os_str());
        v.extend([os("-e"), scoped]);
    }
    for (scope, plist) in &a.scoped_entitlements {
        if scope.is_empty() || scope.contains(':') || scope == "@main" {
            return Err(Error::Config(format!(
                "invalid entitlements scope '{scope}' (must be non-empty, contain no ':' and not be @main)"
            )));
        }
        if !plist.is_absolute() {
            return Err(Error::Config(format!(
                "entitlements path must be absolute: {}",
                plist.display()
            )));
        }
        let mut scoped = OsString::from(scope);
        scoped.push(":");
        scoped.push(plist.as_os_str());
        v.extend([os("-e"), scoped]);
    }
    v.push(input.as_os_str().to_owned());
    Ok(v)
}

/// `rcodesign -C /dev/null notary-submit --api-key-file <json> --wait --max-wait-seconds N
/// [--staple] <path>` (cli/mod.rs:116-147,821-873; `--api-key-file` is the canonical flag,
/// `--api-key-path` its alias).
pub fn rcodesign_notary_args(
    path: &Path,
    api_key_file: &Path,
    staple: bool,
    max_wait_secs: u64,
) -> Vec<OsString> {
    let mut v = vec![
        os("-C"),
        os("/dev/null"),
        os("notary-submit"),
        os("--api-key-file"),
        api_key_file.as_os_str().to_owned(),
        os("--wait"),
        os("--max-wait-seconds"),
        os(max_wait_secs.to_string()),
    ];
    if staple {
        v.push(os("--staple"));
    }
    v.push(path.as_os_str().to_owned());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[OsString]) -> Vec<String> {
        v.iter().map(|x| x.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn xtool_args() {
        assert_eq!(s(&xtool_build_args(false, false, None)), ["dev", "build"]);
        assert_eq!(
            s(&xtool_build_args(
                true,
                true,
                Some("arm64-apple-ios-simulator")
            )),
            [
                "dev",
                "build",
                "--configuration",
                "release",
                "--ipa",
                "--triple",
                "arm64-apple-ios-simulator"
            ]
        );
        assert_eq!(s(&xtool_sdk_status_args()), ["sdk", "status"]);
    }

    #[test]
    fn swift_args() {
        assert_eq!(
            s(&swift_build_args(
                false,
                Some("arm64-apple-macosx"),
                Some("Hello"),
                false
            )),
            [
                "build",
                "-c",
                "debug",
                "--swift-sdk",
                "arm64-apple-macosx",
                "--product",
                "Hello"
            ]
        );
        assert_eq!(
            s(&swift_build_args(true, None, None, true)),
            ["build", "-c", "release", "--show-bin-path"]
        );
    }

    #[test]
    fn cargo_args_and_triple() {
        assert_eq!(
            s(&cargo_build_args("aarch64-apple-darwin", true)),
            [
                "build",
                "--target",
                "aarch64-apple-darwin",
                "--release",
                "--message-format=json-render-diagnostics"
            ]
        );
        assert!(check_darwin_triple("aarch64-apple-darwin").is_ok());
        assert!(check_darwin_triple("x86_64-apple-darwin").is_ok());
        assert!(check_darwin_triple("aarch64-apple-ios").is_err());
        assert!(check_darwin_triple("x86_64-unknown-linux-gnu").is_err());
    }

    #[test]
    fn cargo_env() {
        let env = cargo_osxcross_env(
            "aarch64-apple-darwin",
            Path::new("/o/bin/aarch64-apple-darwin25-clang"),
            Some(Path::new("/o/bin/aarch64-apple-darwin25-ar")),
            Path::new("/o/bin"),
            "13.0",
            Some(std::ffi::OsStr::new("/usr/bin:/bin")),
        );
        let get = |k: &str| {
            env.iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.to_string_lossy().into_owned())
        };
        assert_eq!(
            get("CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER").unwrap(),
            "/o/bin/aarch64-apple-darwin25-clang"
        );
        assert_eq!(
            get("CC_aarch64_apple_darwin").unwrap(),
            "/o/bin/aarch64-apple-darwin25-clang"
        );
        assert_eq!(
            get("CXX_aarch64_apple_darwin").unwrap(),
            "/o/bin/aarch64-apple-darwin25-clang++"
        );
        assert_eq!(
            get("AR_aarch64_apple_darwin").unwrap(),
            "/o/bin/aarch64-apple-darwin25-ar"
        );
        assert_eq!(get("MACOSX_DEPLOYMENT_TARGET").unwrap(), "13.0");
        assert_eq!(get("PATH").unwrap(), "/o/bin:/usr/bin:/bin");
        assert!(get("CC").is_none() && get("AR").is_none());
    }

    #[test]
    fn pick_clang() {
        let names: Vec<String> = [
            "aarch64-apple-darwin24-clang++",
            "aarch64-apple-darwin25.5-clang",
            "aarch64-apple-darwin24-clang",
            "aarch64-apple-darwin25.5-clang++-libc++",
            "x86_64-apple-darwin25.5-clang",
            "oa64-clang",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            pick_osxcross_clang("aarch64-apple-darwin", &names).unwrap(),
            "aarch64-apple-darwin25.5-clang"
        );
        assert_eq!(
            pick_osxcross_clang("x86_64-apple-darwin", &names).unwrap(),
            "x86_64-apple-darwin25.5-clang"
        );
        let arm = vec!["arm64-apple-darwin25-clang".to_string()];
        assert_eq!(
            pick_osxcross_clang("aarch64-apple-darwin", &arm).unwrap(),
            "arm64-apple-darwin25-clang"
        );
        assert_eq!(pick_osxcross_clang("aarch64-apple-darwin", &[]), None);
    }

    #[test]
    fn sign_args() {
        let input = Path::new("/w/App.app");
        assert_eq!(
            s(&rcodesign_sign_args(input, &SignArgs::default()).unwrap()),
            ["-C", "/dev/null", "sign", "/w/App.app"]
        );
        let a = SignArgs {
            p12_file: Some("/k/cert.p12".into()),
            p12_password_file: Some("/t/pw".into()),
            entitlements: Some("/w/ent:x.plist".into()),
            ..Default::default()
        };
        let v = s(&rcodesign_sign_args(input, &a).unwrap());
        assert_eq!(
            v,
            [
                "-C",
                "/dev/null",
                "sign",
                "--p12-file",
                "/k/cert.p12",
                "--p12-password-file",
                "/t/pw",
                "-e",
                "@main:/w/ent:x.plist",
                "/w/App.app"
            ]
        );
        assert!(!v.iter().any(|x| x == "--p12-password"));
        assert!(!v
            .iter()
            .any(|x| x == "--for-notarization" || x == "--code-signature-flags"));
        // Hardened runtime (needed for notarization of macOS binaries).
        let hr = SignArgs {
            p12_file: Some("/k/cert.p12".into()),
            p12_password_file: Some("/t/pw".into()),
            hardened_runtime: true,
            ..Default::default()
        };
        assert_eq!(
            s(&rcodesign_sign_args(input, &hr).unwrap())[7..],
            ["--code-signature-flags", "runtime", "/w/App.app"]
        );
        let notarize = SignArgs {
            for_notarization: true,
            ..hr
        };
        assert_eq!(
            s(&rcodesign_sign_args(input, &notarize).unwrap())[7..],
            ["--for-notarization", "/w/App.app"]
        );
        let no_pw = SignArgs {
            p12_file: Some("/k/c.p12".into()),
            ..Default::default()
        };
        assert!(rcodesign_sign_args(input, &no_pw).is_err());
        let rel = SignArgs {
            entitlements: Some("ent.plist".into()),
            ..Default::default()
        };
        assert!(rcodesign_sign_args(input, &rel).is_err());
    }

    #[test]
    fn timestamp_and_team_args() {
        let input = Path::new("/w/App.app");
        // Default: neither flag (rcodesign's own default timestamp server applies).
        let v = s(&rcodesign_sign_args(input, &SignArgs::default()).unwrap());
        assert!(!v
            .iter()
            .any(|x| x == "--timestamp-url" || x == "--team-name"));
        let a = SignArgs {
            p12_file: Some("/k/cert.p12".into()),
            p12_password_file: Some("/t/pw".into()),
            timestamp_url: Some("none".into()),
            team_name: Some("TEAM123456".into()),
            entitlements: Some("/t/e.plist".into()),
            ..Default::default()
        };
        assert_eq!(
            s(&rcodesign_sign_args(input, &a).unwrap()),
            [
                "-C",
                "/dev/null",
                "sign",
                "--p12-file",
                "/k/cert.p12",
                "--p12-password-file",
                "/t/pw",
                "--timestamp-url",
                "none",
                "--team-name",
                "TEAM123456",
                "-e",
                "@main:/t/e.plist",
                "/w/App.app"
            ]
        );
        let url = SignArgs {
            timestamp_url: Some("http://timestamp.example/ts".into()),
            ..Default::default()
        };
        assert_eq!(
            s(&rcodesign_sign_args(input, &url).unwrap())[3..],
            [
                "--timestamp-url",
                "http://timestamp.example/ts",
                "/w/App.app"
            ]
        );
        for bad in ["", "ftp://x", "http://a b", "nonE"] {
            let a = SignArgs {
                timestamp_url: Some(bad.into()),
                ..Default::default()
            };
            assert!(rcodesign_sign_args(input, &a).is_err(), "{bad:?}");
        }
        for bad in ["", "TEAM 12345", "TEAM-12345", "--evil"] {
            let a = SignArgs {
                team_name: Some(bad.into()),
                ..Default::default()
            };
            assert!(rcodesign_sign_args(input, &a).is_err(), "{bad:?}");
        }
        // Notarization needs a timestamp.
        let n = SignArgs {
            for_notarization: true,
            timestamp_url: Some("none".into()),
            ..Default::default()
        };
        assert!(rcodesign_sign_args(input, &n).is_err());
    }

    #[test]
    fn scoped_entitlements_args() {
        let input = Path::new("/w/App.app");
        let a = SignArgs {
            entitlements: Some("/t/app.plist".into()),
            scoped_entitlements: vec![(
                "Contents/Frameworks/App Helper (GPU).app".into(),
                "/t/gpu.plist".into(),
            )],
            ..Default::default()
        };
        assert_eq!(
            s(&rcodesign_sign_args(input, &a).unwrap())[3..],
            [
                "-e",
                "@main:/t/app.plist",
                "-e",
                "Contents/Frameworks/App Helper (GPU).app:/t/gpu.plist",
                "/w/App.app"
            ]
        );
        for (scope, path) in [
            ("a:b", "/t/x"),
            ("@main", "/t/x"),
            ("", "/t/x"),
            ("ok", "rel"),
        ] {
            let bad = SignArgs {
                scoped_entitlements: vec![(scope.into(), path.into())],
                ..Default::default()
            };
            assert!(rcodesign_sign_args(input, &bad).is_err(), "{scope} {path}");
        }
    }

    #[test]
    fn notary_args() {
        assert_eq!(
            s(&rcodesign_notary_args(
                Path::new("/w/A.app"),
                Path::new("/k/key.json"),
                true,
                1200
            )),
            [
                "-C",
                "/dev/null",
                "notary-submit",
                "--api-key-file",
                "/k/key.json",
                "--wait",
                "--max-wait-seconds",
                "1200",
                "--staple",
                "/w/A.app"
            ]
        );
        assert!(!s(&rcodesign_notary_args(
            Path::new("a.zip"),
            Path::new("k"),
            false,
            5
        ))
        .contains(&"--staple".into()));
    }
}
