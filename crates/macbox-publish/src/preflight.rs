//! Local, offline checks run before upload, modeled on what App Store Connect rejects.
//!
//! Apple has no validation endpoint, so these checks are the only quick feedback available
//! before server-side processing (xtool PR #327 `IPAInspector.swift` takes the same approach).
//! Each [`Finding`] has a stable `code`. Where an ITMS error is known to correspond, the message
//! names it. Most ITMS numbers come from forum posts and search snippets, not an Apple index
//! (docs/research/publish-xcode-stamps.md "Other ITMS codes"). Checks that rest on inference
//! are `Warning`, not `Error`.
//!
//! Sources:
//! - Info.plist keys and the DT* stamps: docs/research/publish-xcode-stamps.md sections A, B, G.
//! - Privacy manifests: https://developer.apple.com/documentation/bundleresources/privacy-manifest-files
//!   and the required-reason API list at
//!   https://developer.apple.com/documentation/bundleresources/describing-use-of-required-reason-api.
//!   The symbol scan in [`REQUIRED_REASON_SYMBOLS`] is best-effort.
//! - Signing and profile rules: publish-xcode-stamps.md section D (rules_apple plisttool.py).
//! - Binary rules (arm64, platform, bitcode, SwiftSupport): publish-xcode-stamps.md section E.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::package::{
    parse_version, read_plist_dict, scan_binaries, zipfile, BinaryReport, ProfileKind,
    ProvisioningProfile, PLATFORM_IOS, PLATFORM_IOSSIMULATOR, TEST_BUILD_INFO_KEY,
    TEST_BUILD_SECTION,
};

/// How bad a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Informational; no action needed.
    Info,
    /// App Store Connect may reject the build, or it may be degraded (or the check is inferred).
    Warning,
    /// App Store Connect is expected to reject the build. Publishing stops.
    Error,
}

/// One preflight result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Finding {
    /// Stable kebab-case identifier (e.g. `icon-name-missing`).
    pub code: String,
    pub severity: Severity,
    pub message: String,
    /// How to fix it.
    pub fix: String,
}

impl Finding {
    fn new(
        code: &str,
        severity: Severity,
        message: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity,
            message: message.into(),
            fix: fix.into(),
        }
    }
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sev = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        };
        write!(
            f,
            "{sev}[{}]: {} (fix: {})",
            self.code, self.message, self.fix
        )
    }
}

/// Any `Error`-severity findings?
pub fn has_errors(findings: &[Finding]) -> bool {
    findings.iter().any(|f| f.severity == Severity::Error)
}

/// Options for [`preflight_with`].
#[derive(Debug, Clone)]
pub struct PreflightOptions {
    /// Require an App Store signature, a profile and team checks. Defaults: `true` for `.ipa`
    /// input, `false` for a `.app` (which is normally checked before packaging/signing).
    pub require_signature: Option<bool>,
    /// The lowest SDK major version App Store Connect accepts. Default 26: since 2026-04-28
    /// apps must be built with Xcode 26+ and the iOS 26 SDK
    /// (https://developer.apple.com/news/upcoming-requirements/).
    pub min_sdk_major: u32,
    /// The lowest MinimumOSVersion accepted. Default 13: since 2026-09-09 iOS apps must target
    /// iOS 13+ (same source).
    pub min_deployment_major: u32,
    /// "Now", for profile expiry (injectable for tests).
    pub now: Option<SystemTime>,
    /// Report a signer that does not chain to Apple (`signer-not-apple`) or is not one of the
    /// profile's certificates (`signer-not-in-profile`) as a warning instead of an error. For
    /// test fixtures and dry runs signed with a self-signed certificate only: App Store
    /// Connect rejects such signatures.
    pub allow_untrusted_signer: bool,
}

impl Default for PreflightOptions {
    fn default() -> Self {
        Self {
            require_signature: None,
            min_sdk_major: 26,
            min_deployment_major: 13,
            now: None,
            allow_untrusted_signer: false,
        }
    }
}

/// Run all checks on an `.ipa` or `.app` with default options.
pub fn preflight(ipa_or_app: &Path) -> Vec<Finding> {
    preflight_with(ipa_or_app, &PreflightOptions::default())
}

/// Run all checks on an `.ipa` or `.app`. Never panics on malformed input. Problems reading
/// the input become findings.
pub fn preflight_with(ipa_or_app: &Path, opts: &PreflightOptions) -> Vec<Finding> {
    let mut f = Vec::new();
    let is_ipa = ipa_or_app
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ipa"));
    let require_sig = opts.require_signature.unwrap_or(is_ipa);
    if is_ipa {
        let tmp = match tempfile::Builder::new()
            .prefix("macbox-preflight-")
            .tempdir()
        {
            Ok(t) => t,
            Err(e) => {
                f.push(io_finding(&e.to_string()));
                return f;
            }
        };
        let extracted = std::fs::read(ipa_or_app)
            .map_err(|e| e.to_string())
            .and_then(|d| zipfile::extract(&d, tmp.path()).map_err(|e| e.to_string()));
        if let Err(e) = extracted {
            f.push(Finding::new(
                "ipa-unreadable",
                Severity::Error,
                format!(
                    "{} could not be read as a zip archive: {e}",
                    ipa_or_app.display()
                ),
                "rebuild the .ipa with `macbox publish` (Payload/<App>.app zipped)",
            ));
            return f;
        }
        let root = tmp.path();
        let apps: Vec<PathBuf> = std::fs::read_dir(root.join("Payload"))
            .map(|rd| {
                rd.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.extension().is_some_and(|e| e == "app"))
                    .collect()
            })
            .unwrap_or_default();
        if apps.len() != 1 {
            f.push(Finding::new(
                "ipa-layout",
                Severity::Error,
                format!(
                    "Payload/ must contain exactly one .app, found {}",
                    apps.len()
                ),
                "zip exactly one Payload/<App>.app at the archive root",
            ));
            return f;
        }
        check_app(&apps[0], Some(root), require_sig, opts, &mut f);
    } else if ipa_or_app.is_dir() {
        check_app(ipa_or_app, None, require_sig, opts, &mut f);
    } else {
        f.push(Finding::new(
            "input-missing",
            Severity::Error,
            format!(
                "{} is neither an .ipa file nor an .app directory",
                ipa_or_app.display()
            ),
            "pass the built .app or the packaged .ipa",
        ));
    }
    f
}

fn io_finding(e: &str) -> Finding {
    Finding::new(
        "io-error",
        Severity::Error,
        format!("I/O error: {e}"),
        "check disk space and permissions",
    )
}

fn s<'a>(d: &'a plist::Dictionary, k: &str) -> Option<&'a str> {
    d.get(k).and_then(|v| v.as_string())
}

/// "One to three period-separated integers"
/// (https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleshortversionstring,
/// .../cfbundleversion).
fn valid_bundle_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    (1..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Xcode-stamped keys (xtool PR #327 IPAInspector.swift `xcodeStampedKeys`;
/// publish-xcode-stamps.md section A). `BuildMachineOSBuild` has no truthful value on Linux
/// and is reported separately as info.
const DT_KEYS: &[&str] = &[
    "DTCompiler",
    "DTPlatformBuild",
    "DTPlatformName",
    "DTPlatformVersion",
    "DTSDKBuild",
    "DTSDKName",
    "DTXcode",
    "DTXcodeBuild",
];

fn check_app(
    app: &Path,
    ipa_root: Option<&Path>,
    require_sig: bool,
    opts: &PreflightOptions,
    f: &mut Vec<Finding>,
) {
    use Severity::*;
    // Test-build markers first, so a macOS-layout test bundle (`Contents/Info.plist` from
    // runtime/scripts/mac-bundle) is named as a test build, not only as a missing plist.
    for rel in crate::package::test_build_plists(app).unwrap_or_default() {
        f.push(Finding::new(
            "test-build",
            Error,
            format!("{rel} has {TEST_BUILD_INFO_KEY}: this is a macbox test build (Darling / mac-cc), not a device build; it can never be published"),
            "build with `xtool dev build --configuration release` against the real iOS SDK",
        ));
    }
    let info = match read_plist_dict(&app.join("Info.plist")) {
        Ok(d) => d,
        Err(e) => {
            f.push(Finding::new(
                "plist-unreadable",
                Error,
                e.to_string(),
                "the bundle needs a valid Info.plist",
            ));
            return;
        }
    };

    // --- Info.plist basics ------------------------------------------------------------------
    for k in [
        "CFBundleIdentifier",
        "CFBundleExecutable",
        "CFBundleShortVersionString",
        "CFBundleVersion",
    ] {
        if s(&info, k).unwrap_or_default().is_empty() {
            f.push(Finding::new(
                "plist-key-missing",
                Error,
                format!("Info.plist has no {k}"),
                format!("set {k} in the project's Info.plist"),
            ));
        }
    }
    if s(&info, "CFBundlePackageType").is_some_and(|t| t != "APPL") {
        f.push(Finding::new(
            "package-type",
            Warning,
            "CFBundlePackageType is not APPL",
            "set CFBundlePackageType = APPL",
        ));
    }
    for k in ["CFBundleShortVersionString", "CFBundleVersion"] {
        if let Some(v) = s(&info, k) {
            if !valid_bundle_version(v) {
                f.push(Finding::new(
                    "version-format",
                    Error,
                    format!("{k} = {v:?} is not one to three period-separated integers"),
                    format!("use e.g. \"1.2.3\" for {k}"),
                ));
            }
        }
    }
    match info
        .get("CFBundleSupportedPlatforms")
        .and_then(|v| v.as_array())
    {
        Some(a) if a.len() == 1 && a[0].as_string() == Some("iPhoneOS") => {}
        other => f.push(Finding::new(
            "supported-platforms",
            Error,
            format!("CFBundleSupportedPlatforms is {other:?}, expected [\"iPhoneOS\"]"),
            "build for the arm64-apple-ios device triple (not the simulator)",
        )),
    }
    match info.get("UIRequiredDeviceCapabilities") {
        None => f.push(Finding::new(
            "device-capabilities-missing",
            Error,
            "Info.plist has no UIRequiredDeviceCapabilities (required in the submitted plist)",
            "add UIRequiredDeviceCapabilities = [arm64]",
        )),
        Some(v) => {
            let has_arm64 = v
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x.as_string() == Some("arm64")))
                || v.as_dictionary()
                    .is_some_and(|d| d.get("arm64").and_then(|x| x.as_boolean()) == Some(true));
            if !has_arm64 {
                f.push(Finding::new(
                    "device-capabilities-arm64",
                    Warning,
                    "UIRequiredDeviceCapabilities does not list arm64",
                    "add arm64",
                ));
            }
        }
    }
    if info.get("LSRequiresIPhoneOS").and_then(|v| v.as_boolean()) != Some(true) {
        f.push(Finding::new(
            "ls-requires-iphoneos",
            Warning,
            "LSRequiresIPhoneOS is not true",
            "set LSRequiresIPhoneOS = true",
        ));
    }
    let families: Vec<u64> = info
        .get("UIDeviceFamily")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_unsigned_integer()).collect())
        .unwrap_or_default();
    if families.is_empty() {
        f.push(Finding::new(
            "device-family",
            Warning,
            "UIDeviceFamily is missing or empty",
            "set UIDeviceFamily, e.g. [1, 2]",
        ));
    }
    if families.contains(&2)
        && info
            .get("UISupportedInterfaceOrientations~ipad")
            .and_then(|v| v.as_array())
            .map_or(0, Vec::len)
            == 0
    {
        f.push(Finding::new(
            "ipad-orientations",
            Error,
            "UIDeviceFamily includes iPad (2) but UISupportedInterfaceOrientations~ipad is empty (ITMS-90474)",
            "list all four orientations in UISupportedInterfaceOrientations~ipad, or set UIRequiresFullScreen",
        ));
    }
    match (info.get("UILaunchScreen"), s(&info, "UILaunchStoryboardName")) {
        (None, None) => f.push(Finding::new(
            "launch-screen-missing",
            Error,
            "no UILaunchScreen or UILaunchStoryboardName",
            "add UILaunchScreen = {} (or a launch storyboard)",
        )),
        (Some(v), None) if v.as_dictionary().is_some_and(|d| d.is_empty()) => f.push(Finding::new(
            "launch-screen-empty",
            Info,
            "UILaunchScreen is an empty dictionary (accepted by iOS 14+; App Store validation of an empty dict is unverified)",
            "none needed; add UIColorName/UIImageName to customize",
        )),
        _ => {}
    }

    // --- Icons --------------------------------------------------------------------------------
    let icon_name = s(&info, "CFBundleIconName").is_some()
        || ["CFBundleIcons", "CFBundleIcons~ipad"].iter().any(|k| {
            info.get(k)
                .and_then(|v| v.as_dictionary())
                .and_then(|d| d.get("CFBundlePrimaryIcon"))
                .and_then(|v| v.as_dictionary())
                .is_some_and(|p| p.contains_key("CFBundleIconName"))
        });
    if !icon_name {
        f.push(Finding::new(
            "icon-name-missing",
            Error,
            "Info.plist has no CFBundleIconName; apps built with the iOS 11+ SDK must supply icons in an asset catalog (ITMS-90713)",
            "package with an icon (macbox publish --icon icon-1024.png) or a precompiled Assets.car",
        ));
    }
    if !app.join("Assets.car").is_file() {
        f.push(Finding::new(
            "assets-car-missing",
            Error,
            "the app has no Assets.car (compiled asset catalog with the app icon)",
            "package with an icon (generates Assets.car) or supply one compiled by actool",
        ));
    }

    // --- Export compliance --------------------------------------------------------------------
    if !info.contains_key("ITSAppUsesNonExemptEncryption") {
        f.push(Finding::new(
            "export-compliance",
            Warning,
            "ITSAppUsesNonExemptEncryption is not set: App Store Connect will ask the export-compliance questions for every build, and TestFlight distribution waits until they are answered",
            "set ITSAppUsesNonExemptEncryption = NO if the app uses no or only exempt encryption",
        ));
    }

    // --- Xcode stamps -------------------------------------------------------------------------
    let missing: Vec<&str> = DT_KEYS
        .iter()
        .copied()
        .filter(|k| !info.contains_key(k))
        .collect();
    if !missing.is_empty() {
        f.push(Finding::new(
            "xcode-stamps-missing",
            Warning,
            format!(
                "Info.plist is missing keys Xcode adds ({}); App Store Connect may reject the build with \"Unsupported SDK or Xcode version\" (ITMS-90534)",
                missing.join(", ")
            ),
            "package with macbox publish, which stamps them from your Xcode.xip",
        ));
    }
    if !info.contains_key("BuildMachineOSBuild") {
        f.push(Finding::new(
            "build-machine-os",
            Info,
            "BuildMachineOSBuild is absent (there is no truthful value on Linux; acceptance without it is unverified)",
            "none",
        ));
    }

    // --- Binaries -----------------------------------------------------------------------------
    let bins = match scan_binaries(app) {
        Ok(b) => b,
        Err(e) => {
            f.push(io_finding(&e.to_string()));
            return;
        }
    };
    let mut reports: Vec<BinaryReport> = Vec::new();
    for b in bins {
        match b {
            Ok(r) => reports.push(r),
            Err((rel, e)) => f.push(Finding::new(
                "macho-malformed",
                Error,
                format!("{rel}: {e}"),
                "rebuild the binary",
            )),
        }
    }
    let exe_name = s(&info, "CFBundleExecutable")
        .unwrap_or_default()
        .to_owned();
    let main = reports.iter().find(|r| r.rel_path == exe_name);
    if main.is_none() && !exe_name.is_empty() {
        f.push(Finding::new(
            "executable-missing",
            Error,
            format!("CFBundleExecutable {exe_name:?} is not a Mach-O in the bundle root"),
            "check CFBundleExecutable",
        ));
    }
    for r in &reports {
        check_binary(r, f);
    }
    for r in reports
        .iter()
        .filter(|r| r.test_marker_bytes && !r.slices.iter().any(|s| s.test_marker))
    {
        f.push(Finding::new(
            "test-build",
            Error,
            format!(
                "{}: contains the macbox test-build marker bytes (MacboxTestBuild=true)",
                r.rel_path
            ),
            "rebuild without the test harness",
        ));
    }
    let min_os = s(&info, "MinimumOSVersion");
    match min_os.and_then(parse_version) {
        None => f.push(Finding::new(
            "minimum-os-missing",
            Error,
            "MinimumOSVersion is missing or invalid (ITMS-90530)",
            "set MinimumOSVersion to the deployment target, e.g. \"17.0\"",
        )),
        Some(v) => {
            if v.0 < opts.min_deployment_major {
                f.push(Finding::new(
                    "minimum-os-too-low",
                    Error,
                    format!(
                        "MinimumOSVersion {} is below iOS {}",
                        min_os.unwrap_or_default(),
                        opts.min_deployment_major
                    ),
                    format!(
                        "raise the deployment target to at least {}.0",
                        opts.min_deployment_major
                    ),
                ));
            } else if v.0 < 15 {
                f.push(Finding::new(
                    "minimum-os-low",
                    Warning,
                    format!("MinimumOSVersion {} is below 15, the lowest deployment target Xcode 26 supports", min_os.unwrap_or_default()),
                    "raise the deployment target to 15.0 or later",
                ));
            }
        }
    }
    if let Some(m) = main.and_then(|m| m.slices.first()) {
        if let (Some(bin_min), Some(plist_min)) = (
            m.minos.as_deref().and_then(parse_version),
            min_os.and_then(parse_version),
        ) {
            if bin_min > plist_min {
                f.push(Finding::new(
                    "minimum-os-mismatch",
                    Error,
                    format!(
                        "the executable's minos {} is newer than MinimumOSVersion {} (ITMS-90208)",
                        m.minos.as_deref().unwrap_or_default(),
                        min_os.unwrap_or_default()
                    ),
                    "make MinimumOSVersion equal the deployment target the binary was linked with",
                ));
            } else if bin_min != plist_min {
                f.push(Finding::new(
                    "minimum-os-differs",
                    Warning,
                    format!(
                        "the executable's minos {} differs from MinimumOSVersion {}",
                        m.minos.as_deref().unwrap_or_default(),
                        min_os.unwrap_or_default()
                    ),
                    "keep MinimumOSVersion equal to LC_BUILD_VERSION minos",
                ));
            }
        }
        match m.sdk.as_deref().and_then(parse_version) {
            Some(sdk) if sdk.0 < opts.min_sdk_major => f.push(Finding::new(
                "sdk-too-old",
                Error,
                format!(
                    "the executable was linked against SDK {}; App Store Connect requires the iOS {} SDK or later (ITMS-90725)",
                    m.sdk.as_deref().unwrap_or_default(),
                    opts.min_sdk_major
                ),
                "install the iOS SDK from Xcode 26+ (xtool sdk install <Xcode.xip>) and rebuild",
            )),
            Some(sdk) => {
                if let Some(pv) = s(&info, "DTPlatformVersion").and_then(parse_version) {
                    if (pv.0, pv.1) != (sdk.0, sdk.1) {
                        f.push(Finding::new(
                            "sdk-stamp-mismatch",
                            Warning,
                            format!(
                                "DTPlatformVersion {} differs from the executable's LC_BUILD_VERSION sdk {}; Apple's verdict follows the binary",
                                s(&info, "DTPlatformVersion").unwrap_or_default(),
                                m.sdk.as_deref().unwrap_or_default()
                            ),
                            "stamp Info.plist from the same SDK the binary was linked with",
                        ));
                    }
                }
                if let (Some(name), Some(pv)) = (s(&info, "DTSDKName"), s(&info, "DTPlatformVersion")) {
                    if name != format!("iphoneos{pv}") {
                        f.push(Finding::new(
                            "sdk-name-mismatch",
                            Warning,
                            format!("DTSDKName {name:?} is not iphoneos{pv}"),
                            "restamp from the SDK's SDKSettings.json",
                        ));
                    }
                }
            }
            None => {}
        }
    }

    // --- SwiftSupport -------------------------------------------------------------------------
    let has_swift_dylibs = std::fs::read_dir(app.join("Frameworks"))
        .map(|rd| {
            rd.filter_map(|e| e.ok()).any(|e| {
                let n = e.file_name();
                let n = n.to_string_lossy();
                n.starts_with("libswift") && n.ends_with(".dylib")
            })
        })
        .unwrap_or(false);
    let below_26 = min_os.and_then(parse_version).is_some_and(|v| v.0 < 26);
    if has_swift_dylibs && below_26 {
        match ipa_root {
            Some(root) if !root.join("SwiftSupport/iphoneos").is_dir() => f.push(Finding::new(
                "swift-support-missing",
                Error,
                "the app bundles libswift*.dylib but the .ipa has no SwiftSupport/iphoneos/ (ITMS-90426)",
                "package with macbox publish, which adds SwiftSupport/iphoneos/",
            )),
            None => f.push(Finding::new(
                "swift-support-needed",
                Info,
                "the app bundles libswift*.dylib; the .ipa will need SwiftSupport/iphoneos/",
                "macbox publish adds it when packaging",
            )),
            _ => {}
        }
    }

    // --- Privacy manifest ---------------------------------------------------------------------
    check_privacy(app, &reports, f);

    // --- Signing / profile --------------------------------------------------------------------
    if require_sig {
        check_signing(
            app,
            &info,
            &reports,
            opts.now.unwrap_or_else(SystemTime::now),
            opts.allow_untrusted_signer,
            f,
        );
    }
}

fn check_binary(r: &BinaryReport, f: &mut Vec<Finding>) {
    use Severity::*;
    for s in &r.slices {
        let arch = s.arch_name();
        if arch != "arm64" {
            f.push(Finding::new(
                "unsupported-arch",
                Error,
                format!(
                    "{}: contains a {arch} slice; only arm64 device code is accepted (ITMS-90087)",
                    r.rel_path
                ),
                "build for arm64-apple-ios only (lipo -thin arm64)",
            ));
        }
        match s.platform {
            Some(PLATFORM_IOS) => {}
            Some(PLATFORM_IOSSIMULATOR) => f.push(Finding::new(
                "simulator-binary",
                Error,
                format!("{}: built for the iOS Simulator (LC_BUILD_VERSION platform 7)", r.rel_path),
                "rebuild for the iphoneos device SDK",
            )),
            Some(p) => f.push(Finding::new(
                "wrong-platform",
                Error,
                format!("{}: LC_BUILD_VERSION platform {p} is not iOS (2) (test build from Darling/mac-cc?)", r.rel_path),
                "rebuild for the iphoneos device SDK",
            )),
            None => f.push(Finding::new(
                "no-platform",
                Error,
                format!("{}: no LC_BUILD_VERSION / LC_VERSION_MIN_IPHONEOS load command", r.rel_path),
                "link with the iOS SDK (ld -platform_version ios ...)",
            )),
        }
        if s.test_marker {
            f.push(Finding::new(
                "test-build",
                Error,
                format!(
                    "{}: contains the macbox test-build section ({TEST_BUILD_SECTION}); this is a mac-cc / Darling test binary",
                    r.rel_path
                ),
                "rebuild without the test harness",
            ));
        }
        if s.has_bitcode {
            f.push(Finding::new(
                "bitcode",
                Error,
                format!("{}: contains bitcode (__LLVM segment); not accepted since Xcode 14 (ITMS-90482)", r.rel_path),
                "rebuild without -fembed-bitcode",
            ));
        }
        if s.crypt_id.is_some_and(|c| c != 0) {
            f.push(Finding::new(
                "encrypted-binary",
                Error,
                format!("{}: is FairPlay-encrypted", r.rel_path),
                "use the unencrypted build output",
            ));
        }
    }
}

/// Symbols whose presence (as a null-terminated string in the binary, i.e. a symbol or class
/// reference) suggests a "required reason" API category. Best-effort subset of
/// https://developer.apple.com/documentation/bundleresources/describing-use-of-required-reason-api
/// (categories and example APIs per that page; App Store Connect's actual detection is not
/// documented, ITMS-91053).
pub const REQUIRED_REASON_SYMBOLS: &[(&str, &[&str])] = &[
    (
        "NSPrivacyAccessedAPICategoryUserDefaults",
        &["_OBJC_CLASS_$_NSUserDefaults"],
    ),
    (
        "NSPrivacyAccessedAPICategorySystemBootTime",
        &["_mach_absolute_time", "systemUptime"],
    ),
    (
        "NSPrivacyAccessedAPICategoryFileTimestamp",
        &[
            "_stat",
            "_fstat",
            "_lstat",
            "_fstatat",
            "_getattrlist",
            "_fgetattrlist",
            "_getattrlistbulk",
            "_getattrlistat",
            "NSFileCreationDate",
            "NSFileModificationDate",
            "NSURLContentModificationDateKey",
            "NSURLCreationDateKey",
        ],
    ),
    (
        "NSPrivacyAccessedAPICategoryDiskSpace",
        &[
            "_statfs",
            "_statvfs",
            "_fstatfs",
            "_fstatvfs",
            "NSFileSystemFreeSize",
            "NSFileSystemSize",
            "NSURLVolumeAvailableCapacityKey",
            "NSURLVolumeAvailableCapacityForImportantUsageKey",
            "NSURLVolumeAvailableCapacityForOpportunisticUsageKey",
            "NSURLVolumeTotalCapacityKey",
        ],
    ),
    (
        "NSPrivacyAccessedAPICategoryActiveKeyboards",
        &["activeInputModes"],
    ),
];

const PRIVACY_TOP_KEYS: &[&str] = &[
    "NSPrivacyTracking",
    "NSPrivacyTrackingDomains",
    "NSPrivacyCollectedDataTypes",
    "NSPrivacyAccessedAPITypes",
];

fn contains_cstr(hay: &[u8], sym: &str) -> bool {
    let mut needle = Vec::with_capacity(sym.len() + 2);
    needle.push(0);
    needle.extend(sym.as_bytes());
    needle.push(0);
    hay.windows(needle.len()).any(|w| w == needle.as_slice())
}

fn check_privacy(app: &Path, reports: &[BinaryReport], f: &mut Vec<Finding>) {
    use Severity::*;
    let manifest_path = app.join("PrivacyInfo.xcprivacy");
    let mut declared: Vec<String> = Vec::new();
    let has_manifest = manifest_path.is_file();
    if has_manifest {
        match read_plist_dict(&manifest_path) {
            Err(e) => f.push(Finding::new(
                "privacy-manifest-invalid",
                Error,
                e.to_string(),
                "fix PrivacyInfo.xcprivacy",
            )),
            Ok(d) => {
                for k in d.keys() {
                    if !PRIVACY_TOP_KEYS.contains(&k.as_str()) {
                        f.push(Finding::new(
                            "privacy-manifest-key",
                            Error,
                            format!("PrivacyInfo.xcprivacy has unexpected top-level key {k:?} (App Store Connect rejects invalid manifests)"),
                            format!("use only {}", PRIVACY_TOP_KEYS.join(", ")),
                        ));
                    }
                }
                if let Some(a) = d
                    .get("NSPrivacyAccessedAPITypes")
                    .and_then(|v| v.as_array())
                {
                    for e in a {
                        if let Some(t) = e
                            .as_dictionary()
                            .and_then(|d| d.get("NSPrivacyAccessedAPIType"))
                            .and_then(|v| v.as_string())
                        {
                            declared.push(t.to_owned());
                        }
                    }
                }
            }
        }
    }
    let mut used: Vec<(&str, String)> = Vec::new();
    for r in reports {
        let Ok(data) = std::fs::read(app.join(&r.rel_path)) else {
            continue;
        };
        for (cat, syms) in REQUIRED_REASON_SYMBOLS {
            if used.iter().any(|(c, _)| c == cat) {
                continue;
            }
            if let Some(sym) = syms.iter().find(|s| contains_cstr(&data, s)) {
                used.push((cat, format!("{} references {sym}", r.rel_path)));
            }
        }
    }
    for (cat, why) in used {
        if !declared.iter().any(|d| d == cat) {
            f.push(Finding::new(
                "privacy-api-undeclared",
                Warning,
                format!(
                    "{why}, a required-reason API ({cat}), but {} (ITMS-91053; best-effort symbol scan)",
                    if has_manifest { "PrivacyInfo.xcprivacy does not declare it" } else { "the app has no PrivacyInfo.xcprivacy" }
                ),
                format!("declare {cat} with an approved reason in PrivacyInfo.xcprivacy at the bundle root"),
            ));
        }
    }
}

/// R2 of research/rea/PUBLISH-VERIFICATION.md: does the signer chain to Apple, and is it one of
/// the profile's certificates? Two independent signals of an Apple chain: the designated
/// requirement demands `anchor apple [generic]`, and the CMS blob embeds an Apple root or WWDR
/// CA certificate. Both missing (a self-signed certificate) is `signer-not-apple`; one missing
/// is a warning, so an unusual but genuine signature is not blocked. Neither is a
/// cryptographic verification; App Store Connect does that.
fn check_signer_trust(
    rel: &str,
    sig: &crate::package::CodeSignatureInfo,
    profile: Option<&ProvisioningProfile>,
    untrusted: Severity,
    f: &mut Vec<Finding>,
) {
    let dr = sig.designated_requirement_anchor_apple;
    let dr_ok = dr == Some(true);
    let dr_text = match dr {
        Some(true) => "requires `anchor apple generic`",
        Some(false) => "does not require an Apple anchor (e.g. `certificate root = H\"...\"` from a self-signed certificate)",
        None => "is missing or unreadable",
    };
    let chain_text = if sig.cms_has_apple_ca {
        "embeds an Apple CA certificate"
    } else {
        "embeds no Apple root or WWDR CA certificate"
    };
    match (dr_ok, sig.cms_has_apple_ca) {
        (true, true) => {}
        (false, false) => f.push(Finding::new(
            "signer-not-apple",
            untrusted,
            format!("{rel}: the signing certificate does not chain to Apple: the designated requirement {dr_text} and the CMS signature {chain_text} (App Store Connect rejects the signature)"),
            "sign with an Apple Distribution certificate issued by Apple to your team (.p12 exported from Keychain or created in Certificates, Identifiers & Profiles)",
        )),
        _ => f.push(Finding::new(
            "signer-chain-incomplete",
            Severity::Warning,
            format!("{rel}: only one sign of an Apple-issued signer: the designated requirement {dr_text}, and the CMS signature {chain_text}"),
            "re-sign with rcodesign and an Apple Distribution .p12; rcodesign adds the Apple chain and requirement for Apple-issued certificates",
        )),
    }
    if let Some(p) = profile {
        if !p.developer_certificates.is_empty()
            && !p
                .developer_certificates
                .iter()
                .any(|c| !c.is_empty() && sig.cms.windows(c.len()).any(|w| w == c.as_slice()))
        {
            f.push(Finding::new(
                "signer-not-in-profile",
                untrusted,
                format!("{rel}: the signing certificate is not one of the {} DeveloperCertificates in embedded.mobileprovision", p.developer_certificates.len()),
                "sign with the distribution certificate the profile was created for, or regenerate the profile to include it",
            ));
        }
    }
}

fn check_signing(
    app: &Path,
    info: &plist::Dictionary,
    reports: &[BinaryReport],
    now: SystemTime,
    allow_untrusted_signer: bool,
    f: &mut Vec<Finding>,
) {
    use Severity::*;
    let untrusted = if allow_untrusted_signer {
        Warning
    } else {
        Error
    };
    let bundle_id = s(info, "CFBundleIdentifier").unwrap_or_default();
    if !app.join("_CodeSignature/CodeResources").is_file() {
        f.push(Finding::new(
            "not-signed",
            Error,
            "the app has no _CodeSignature/CodeResources",
            "sign with an Apple Distribution certificate",
        ));
    }
    let profile = match std::fs::read(app.join("embedded.mobileprovision")) {
        Err(_) => {
            f.push(Finding::new(
                "profile-missing",
                Error,
                "the app has no embedded.mobileprovision (ITMS-90161)",
                "package with an App Store provisioning profile",
            ));
            None
        }
        Ok(b) => match ProvisioningProfile::parse(&b) {
            Err(e) => {
                f.push(Finding::new(
                    "profile-invalid",
                    Error,
                    e.to_string(),
                    "download the profile again",
                ));
                None
            }
            Ok(p) => Some(p),
        },
    };
    if let Some(p) = &profile {
        if p.kind() != ProfileKind::AppStore {
            f.push(Finding::new(
                "profile-not-app-store",
                Error,
                format!("embedded.mobileprovision is a {:?} profile; App Store Connect requires an App Store distribution profile", p.kind()),
                "create an App Store profile for this bundle ID",
            ));
        }
        if p.is_expired_at(now) {
            f.push(Finding::new(
                "profile-expired",
                Error,
                "embedded.mobileprovision has expired",
                "regenerate the profile",
            ));
        } else if p
            .expiration_date
            .is_some_and(|e| e <= now + Duration::from_secs(7 * 86400))
        {
            f.push(Finding::new(
                "profile-expiring",
                Warning,
                "embedded.mobileprovision expires within 7 days",
                "regenerate the profile soon",
            ));
        }
        if p.get_task_allow() {
            f.push(Finding::new(
                "profile-get-task-allow",
                Error,
                "the profile grants get-task-allow",
                "use an App Store profile",
            ));
        }
        if !bundle_id.is_empty() && !p.matches_bundle_id(bundle_id) {
            f.push(Finding::new(
                "profile-bundle-id",
                Error,
                format!(
                    "embedded.mobileprovision is for {:?}, not {bundle_id}",
                    p.application_identifier().unwrap_or("?")
                ),
                "use the profile created for this bundle ID",
            ));
        }
    }
    for appex in crate::package::nested_appex(app).unwrap_or_default() {
        if !app.join(&appex).join("embedded.mobileprovision").is_file() {
            f.push(Finding::new(
                "appex-profile-missing",
                Error,
                format!("{appex} has no embedded.mobileprovision"),
                "pass the extension's App Store profile when packaging",
            ));
        }
    }
    let exe = s(info, "CFBundleExecutable").unwrap_or_default();
    for r in reports {
        for sl in &r.slices {
            let Some(sig) = &sl.signature else {
                f.push(Finding::new(
                    "binary-unsigned",
                    Error,
                    format!("{} has no code signature (ITMS-90035)", r.rel_path),
                    "sign the bundle",
                ));
                continue;
            };
            if sig.get_task_allow() {
                f.push(Finding::new(
                    "get-task-allow",
                    Error,
                    format!("{} is signed with get-task-allow = true (development entitlement; ITMS-90164)", r.rel_path),
                    "re-sign with distribution entitlements (macbox publish derives them from the profile)",
                ));
            }
            if r.rel_path != exe {
                continue;
            }
            if !sig.has_cms {
                f.push(Finding::new(
                    "adhoc-signature",
                    Error,
                    format!("{} is ad-hoc signed (no CMS signature)", r.rel_path),
                    "sign with an Apple Distribution certificate (.p12)",
                ));
            }
            let team_id = sig.team_id.as_deref().filter(|t| !t.is_empty());
            if sig.has_cms && team_id.is_none() {
                f.push(Finding::new(
                    "team-id-missing",
                    Error,
                    format!(
                        "{}: the CodeDirectory has no TeamIdentifier (ITMS-90035-class invalid signature)",
                        r.rel_path
                    ),
                    format!(
                        "sign with the Apple Distribution certificate of team {} (macbox publish passes the profile's team to rcodesign --team-name)",
                        profile.as_ref().and_then(|p| p.team_id()).unwrap_or("<profile team>")
                    ),
                ));
            }
            if sig.has_cms {
                check_signer_trust(&r.rel_path, sig, profile.as_ref(), untrusted, f);
            }
            if let (Some(p), Some(team)) = (&profile, team_id) {
                if p.team_id().is_some_and(|t| t != team) {
                    f.push(Finding::new(
                        "team-mismatch",
                        Error,
                        format!(
                            "signature team {team} differs from the profile team {}",
                            p.team_id().unwrap_or_default()
                        ),
                        "sign with the distribution certificate of the profile's team",
                    ));
                }
            }
            let ents = sig.entitlements().unwrap_or_default();
            if let Some(p) = &profile {
                let want = format!("{}.{bundle_id}", p.app_id_prefix().unwrap_or_default());
                match ents.get("application-identifier").and_then(|v| v.as_string()) {
                    Some(a) if a == want => {}
                    other => f.push(Finding::new(
                        "entitlements-app-id",
                        Error,
                        format!("signed application-identifier is {other:?}, expected {want:?} (ITMS-90164)"),
                        "re-sign with entitlements derived from the profile",
                    )),
                }
                let signed_beta =
                    ents.get("beta-reports-active").and_then(|v| v.as_boolean()) == Some(true);
                if signed_beta != p.beta_reports_active() {
                    f.push(Finding::new(
                        "beta-reports-active",
                        Error,
                        "beta-reports-active must be in both the profile and the signed entitlements, or in neither",
                        "re-sign with entitlements derived from the profile",
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::testutil::*;
    use crate::package::{
        copy_tree, zipfile, CPU_TYPE_ARM64, PLATFORM_MACOS, TEST_BUILD_MARKER_BYTES,
    };

    fn codes(f: &[Finding]) -> Vec<&str> {
        f.iter().map(|x| x.code.as_str()).collect()
    }

    fn stamped() -> Vec<(&'static str, plist::Value)> {
        let mut v: Vec<(&'static str, plist::Value)> = DT_KEYS
            .iter()
            .map(|k| (*k, plist::Value::from("x")))
            .collect();
        v.retain(|(k, _)| *k != "DTPlatformVersion" && *k != "DTSDKName");
        v.push(("DTPlatformVersion", "26.1".into()));
        v.push(("DTSDKName", "iphoneos26.1".into()));
        v.push(("CFBundleIconName", "AppIcon".into()));
        v.push(("ITSAppUsesNonExemptEncryption", false.into()));
        v
    }

    #[test]
    fn clean_app_has_no_errors() {
        let dir = tempfile::tempdir().unwrap();
        let app = write_app(
            dir.path(),
            "Good",
            &stamped(),
            &FakeMachO::default().build(),
        );
        std::fs::write(app.join("Assets.car"), b"car").unwrap();
        let f = preflight(&app);
        assert!(!has_errors(&f), "{f:#?}");
        assert!(codes(&f).contains(&"launch-screen-empty"));
        assert!(codes(&f).contains(&"build-machine-os"));
    }

    #[test]
    fn bare_xtool_app_findings() {
        let dir = tempfile::tempdir().unwrap();
        // What xtool produces today: no icon name, no Assets.car, no DT* keys, no export flag.
        let exe = FakeMachO {
            sdk: 18 << 16 | 1 << 8,
            extra_strings: vec!["_OBJC_CLASS_$_NSUserDefaults", "_mach_absolute_time"],
            ..Default::default()
        }
        .build();
        let app = write_app(
            dir.path(),
            "Bare",
            &[
                ("CFBundleIconFile", "icon".into()),
                ("CFBundleVersion", "1.0.0.1".into()),
            ],
            &exe,
        );
        let f = preflight(&app);
        let c = codes(&f);
        for want in [
            "icon-name-missing",
            "assets-car-missing",
            "export-compliance",
            "xcode-stamps-missing",
            "sdk-too-old",
            "version-format",
            "privacy-api-undeclared",
        ] {
            assert!(c.contains(&want), "missing {want} in {c:?}");
        }
        assert_eq!(
            c.iter().filter(|x| **x == "privacy-api-undeclared").count(),
            2
        );
        assert!(has_errors(&f));
        // .app input doesn't require a signature by default...
        assert!(!c.contains(&"profile-missing"));
        // ...but can.
        let f = preflight_with(
            &app,
            &PreflightOptions {
                require_signature: Some(true),
                ..Default::default()
            },
        );
        assert!(codes(&f).contains(&"profile-missing") && codes(&f).contains(&"binary-unsigned"));
    }

    #[test]
    fn binary_checks() {
        let dir = tempfile::tempdir().unwrap();
        let sim = FakeMachO {
            cpu_type: 0x0100_0007,
            platform: Some(PLATFORM_IOSSIMULATOR),
            ..Default::default()
        }
        .build();
        let arm = FakeMachO::default().build();
        let app = write_app(
            dir.path(),
            "Fat",
            &[
                (TEST_BUILD_INFO_KEY, true.into()),
                ("MinimumOSVersion", "16.0".into()),
            ],
            &fat(&[arm, sim]),
        );
        std::fs::write(
            app.join("libmac.dylib"),
            FakeMachO {
                platform: Some(PLATFORM_MACOS),
                sections: vec![("__LLVM", "__bundle")],
                ..Default::default()
            }
            .build(),
        )
        .unwrap();
        std::fs::write(app.join("trunc.dylib"), &FakeMachO::default().build()[..40]).unwrap();
        let f = preflight(&app);
        let c = codes(&f);
        for want in [
            "unsupported-arch",
            "simulator-binary",
            "test-build",
            "wrong-platform",
            "bitcode",
            "macho-malformed",
            "minimum-os-mismatch",
        ] {
            assert!(c.contains(&want), "missing {want} in {c:?}");
        }
        let _ = CPU_TYPE_ARM64;
    }

    #[test]
    fn privacy_manifest_checks() {
        let dir = tempfile::tempdir().unwrap();
        let exe = FakeMachO {
            extra_strings: vec!["_OBJC_CLASS_$_NSUserDefaults"],
            ..Default::default()
        }
        .build();
        let app = write_app(dir.path(), "P", &stamped(), &exe);
        let mut m = plist::Dictionary::new();
        m.insert("NSPrivacyTracking".into(), false.into());
        m.insert("Bogus".into(), true.into());
        let mut api = plist::Dictionary::new();
        api.insert(
            "NSPrivacyAccessedAPIType".into(),
            "NSPrivacyAccessedAPICategoryUserDefaults".into(),
        );
        api.insert(
            "NSPrivacyAccessedAPITypeReasons".into(),
            plist::Value::Array(vec!["CA92.1".into()]),
        );
        m.insert(
            "NSPrivacyAccessedAPITypes".into(),
            plist::Value::Array(vec![plist::Value::Dictionary(api)]),
        );
        plist::Value::Dictionary(m)
            .to_file_xml(app.join("PrivacyInfo.xcprivacy"))
            .unwrap();
        let c: Vec<String> = preflight(&app).into_iter().map(|f| f.code).collect();
        assert!(c.contains(&"privacy-manifest-key".to_string()));
        assert!(!c.contains(&"privacy-api-undeclared".to_string()), "{c:?}");
    }

    fn signed_exe(team: &str, gta: bool, app_id: &str, beta: bool) -> Vec<u8> {
        signed_macho(team, gta, app_id, beta).build()
    }

    /// A distribution-signed main executable as rcodesign writes it for an Apple-issued
    /// certificate: team ID, `anchor apple generic` requirement, CMS with leaf + Apple root.
    fn signed_macho(team: &str, gta: bool, app_id: &str, beta: bool) -> FakeMachO {
        let beta = if beta {
            "<key>beta-reports-active</key><true/>"
        } else {
            ""
        };
        FakeMachO {
            entitlements_xml: Some(format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>application-identifier</key><string>{app_id}</string>{beta}<key>get-task-allow</key>{}</dict></plist>"#,
                if gta { "<true/>" } else { "<false/>" }
            )),
            team_id: Some(Box::leak(team.to_owned().into_boxed_str())),
            cms: true,
            cms_body: fake_cms(&[&fake_cert_der(0x11), APPLE_ROOT_CA_DER]),
            requirement: Some(dr_anchor_apple_generic("com.example.app")),
            ..Default::default()
        }
    }

    /// A complete, App Store-shaped .app (signed main executable, profile, CodeResources).
    fn signed_app(dir: &Path, exe: &[u8], profile: &[u8]) -> PathBuf {
        let app = write_app(dir, "S", &stamped(), exe);
        std::fs::write(app.join("Assets.car"), b"car").unwrap();
        std::fs::create_dir_all(app.join("_CodeSignature")).unwrap();
        std::fs::write(app.join("_CodeSignature/CodeResources"), b"x").unwrap();
        std::fs::write(app.join("embedded.mobileprovision"), profile).unwrap();
        app
    }

    fn app_store_profile() -> Vec<u8> {
        profile_bytes(
            "TEAM123456.com.example.app",
            false,
            false,
            "2030-01-01T00:00:00Z",
        )
    }

    fn signing_findings(app: &Path, allow_untrusted_signer: bool) -> Vec<Finding> {
        preflight_with(
            app,
            &PreflightOptions {
                require_signature: Some(true),
                allow_untrusted_signer,
                ..Default::default()
            },
        )
    }

    fn sev(f: &[Finding], code: &str) -> Option<Severity> {
        f.iter().find(|x| x.code == code).map(|x| x.severity)
    }

    #[test]
    fn team_id_missing_is_an_error() {
        // R1: a CMS signature whose CodeDirectory has no TeamIdentifier used to pass.
        let dir = tempfile::tempdir().unwrap();
        let mut m = signed_macho("TEAM123456", false, "TEAM123456.com.example.app", true);
        m.team_id = None;
        let app = signed_app(dir.path(), &m.build(), &app_store_profile());
        let f = signing_findings(&app, false);
        assert_eq!(sev(&f, "team-id-missing"), Some(Severity::Error), "{f:#?}");
        assert!(!codes(&f).contains(&"team-mismatch"));
        // An empty team string counts as missing.
        m.team_id = Some("");
        let app = signed_app(dir.path(), &m.build(), &app_store_profile());
        assert_eq!(
            sev(&signing_findings(&app, false), "team-id-missing"),
            Some(Severity::Error)
        );
        // Ad-hoc signatures report adhoc-signature, not a team problem.
        m.cms = false;
        let app = signed_app(dir.path(), &m.build(), &app_store_profile());
        let f = signing_findings(&app, false);
        assert!(codes(&f).contains(&"adhoc-signature") && !codes(&f).contains(&"team-id-missing"));
        // With the team present, no finding.
        let app = signed_app(
            dir.path(),
            &signed_exe("TEAM123456", false, "TEAM123456.com.example.app", true),
            &app_store_profile(),
        );
        let f = signing_findings(&app, false);
        assert!(!has_errors(&f), "{f:#?}");
    }

    #[test]
    fn self_signed_signer_is_refused() {
        // R2: rcodesign + a self-signed "Apple Distribution" certificate gives a DR of
        // `certificate root = H"..."` and a CMS with only the leaf.
        let dir = tempfile::tempdir().unwrap();
        let mut m = signed_macho("TEAM123456", false, "TEAM123456.com.example.app", true);
        m.requirement = Some(dr_certificate_root_hash("com.example.app"));
        m.cms_body = fake_cms(&[&fake_cert_der(0x22)]);
        let app = signed_app(dir.path(), &m.build(), &app_store_profile());
        let f = signing_findings(&app, false);
        assert_eq!(sev(&f, "signer-not-apple"), Some(Severity::Error), "{f:#?}");
        // The test/dry-run escape hatch downgrades it to a warning, and the rest of the
        // pipeline's checks still run.
        let f = signing_findings(&app, true);
        assert_eq!(sev(&f, "signer-not-apple"), Some(Severity::Warning));
        assert!(!has_errors(&f), "{f:#?}");
        // No requirement blob at all is treated the same way.
        m.requirement = None;
        let app = signed_app(dir.path(), &m.build(), &app_store_profile());
        assert_eq!(
            sev(&signing_findings(&app, false), "signer-not-apple"),
            Some(Severity::Error)
        );
        // One of the two signals present: warning only.
        m.requirement = Some(dr_anchor_apple_generic("com.example.app"));
        let app = signed_app(dir.path(), &m.build(), &app_store_profile());
        let f = signing_findings(&app, false);
        assert!(!codes(&f).contains(&"signer-not-apple"));
        assert_eq!(sev(&f, "signer-chain-incomplete"), Some(Severity::Warning));
        m.requirement = Some(dr_certificate_root_hash("com.example.app"));
        m.cms_body = fake_cms(&[&fake_cert_der(0x22), APPLE_ROOT_CA_DER]);
        let app = signed_app(dir.path(), &m.build(), &app_store_profile());
        let f = signing_findings(&app, false);
        assert_eq!(sev(&f, "signer-chain-incomplete"), Some(Severity::Warning));
        assert!(!has_errors(&f), "{f:#?}");
    }

    #[test]
    fn signer_must_be_a_profile_certificate() {
        // --team-name makes the CodeDirectory team follow the profile, so the signer is also
        // checked against the profile's DeveloperCertificates.
        let dir = tempfile::tempdir().unwrap();
        let leaf = fake_cert_der(0x11);
        let other = fake_cert_der(0x33);
        let exe = signed_exe("TEAM123456", false, "TEAM123456.com.example.app", true);
        let app = signed_app(
            dir.path(),
            &exe,
            &profile_with_certs(&app_store_profile(), &[&other]),
        );
        let f = signing_findings(&app, false);
        assert_eq!(
            sev(&f, "signer-not-in-profile"),
            Some(Severity::Error),
            "{f:#?}"
        );
        assert_eq!(
            sev(&signing_findings(&app, true), "signer-not-in-profile"),
            Some(Severity::Warning)
        );
        let app = signed_app(
            dir.path(),
            &exe,
            &profile_with_certs(&app_store_profile(), &[&other, &leaf]),
        );
        let f = signing_findings(&app, false);
        assert!(!has_errors(&f), "{f:#?}");
    }

    #[test]
    fn requirement_parser() {
        use crate::package::requirement_anchors_apple as anchors;
        let ok = dr_anchor_apple_generic("com.example.app");
        assert_eq!(
            anchors(&ok, 0).map(|(a, rest)| (a, rest.len())),
            Some((true, 0))
        );
        let root = dr_certificate_root_hash("com.example.app");
        assert_eq!(
            anchors(&root, 0).map(|(a, r)| (a, r.len())),
            Some((false, 0))
        );
        // The identifier "com.example.app" is 15 bytes: its length word is 0x0000000f, the
        // `anchor apple generic` opcode. A byte scan would be fooled; the walker is not.
        assert!(root.windows(4).any(|w| w == [0, 0, 0, 15]));
        // `anchor apple` (op 3).
        assert_eq!(anchors(&3u32.to_be_bytes(), 0).map(|x| x.0), Some(true));
        // or(anchor apple generic, certificate root) can be met without Apple: false.
        let mut or = 7u32.to_be_bytes().to_vec();
        or.extend(15u32.to_be_bytes());
        or.extend(&root);
        assert_eq!(anchors(&or, 0).map(|x| x.0), Some(false));
        // not(anchor apple generic): false.
        let mut not = 9u32.to_be_bytes().to_vec();
        not.extend(15u32.to_be_bytes());
        assert_eq!(anchors(&not, 0).map(|x| x.0), Some(false));
        // Opcode flags in the high byte are ignored.
        assert_eq!(
            anchors(&(0x8000_000fu32).to_be_bytes(), 0).map(|x| x.0),
            Some(true)
        );
        // Date match (8-byte payload) and info key match.
        let mut date = 6u32.to_be_bytes().to_vec();
        date.extend(22u32.to_be_bytes());
        date.extend(0i32.to_be_bytes());
        date.extend(4u32.to_be_bytes());
        date.extend(*b"1234");
        date.extend(10u32.to_be_bytes()); // before
        date.extend(0i64.to_be_bytes());
        date.extend(15u32.to_be_bytes());
        assert_eq!(
            anchors(&date, 0).map(|(a, r)| (a, r.len())),
            Some((true, 0))
        );
        // Unknown opcode, truncation and runaway nesting give None, never a panic.
        assert_eq!(anchors(&99u32.to_be_bytes(), 0), None);
        for cut in 0..ok.len() {
            let _ = anchors(&ok[..cut], 0);
        }
        assert_eq!(anchors(&ok[..10], 0), None);
        let deep: Vec<u8> = std::iter::repeat_n(9u32.to_be_bytes(), 200)
            .flatten()
            .collect();
        assert_eq!(anchors(&deep, 0), None);
    }

    #[test]
    fn apple_ca_detection_in_cms() {
        use crate::package::{cms_certificate_candidates, cms_has_apple_ca};
        assert!(cms_has_apple_ca(&fake_cms(&[
            &fake_cert_der(1),
            APPLE_ROOT_CA_DER
        ])));
        assert!(!cms_has_apple_ca(&fake_cms(&[&fake_cert_der(1)])));
        // The Apple root's subject text alone (as a forged self-signed cert could carry) does
        // not count: only the exact certificate does.
        let mut forged = APPLE_ROOT_CA_DER.to_vec();
        let n = forged.len();
        forged[n - 1] ^= 1;
        assert!(!cms_has_apple_ca(&fake_cms(&[&forged])));
        assert!(cms_certificate_candidates(&fake_cms(&[APPLE_ROOT_CA_DER]))
            .contains(&APPLE_ROOT_CA_DER));
        assert!(!cms_has_apple_ca(&[]) && !cms_has_apple_ca(&[0x30, 0x82, 0xff]));
    }

    fn make_ipa(dir: &Path, app: &Path, swift_support: bool) -> PathBuf {
        let stage = dir.join("stage");
        std::fs::create_dir_all(stage.join("Payload")).unwrap();
        copy_tree(app, &stage.join("Payload").join(app.file_name().unwrap())).unwrap();
        let mut roots = vec!["Payload"];
        if swift_support {
            std::fs::create_dir_all(stage.join("SwiftSupport/iphoneos")).unwrap();
            roots.push("SwiftSupport");
        }
        let ipa = dir.join("out.ipa");
        zipfile::write_zip(&stage, &roots, &ipa).unwrap();
        ipa
    }

    #[test]
    fn signed_ipa_ok_and_bad() {
        let dir = tempfile::tempdir().unwrap();
        let app = write_app(
            dir.path(),
            "S",
            &stamped(),
            &signed_exe("TEAM123456", false, "TEAM123456.com.example.app", true),
        );
        std::fs::write(app.join("Assets.car"), b"car").unwrap();
        std::fs::create_dir_all(app.join("_CodeSignature")).unwrap();
        std::fs::write(app.join("_CodeSignature/CodeResources"), b"x").unwrap();
        std::fs::write(
            app.join("embedded.mobileprovision"),
            profile_bytes(
                "TEAM123456.com.example.app",
                false,
                false,
                "2030-01-01T00:00:00Z",
            ),
        )
        .unwrap();
        std::fs::create_dir_all(app.join("Frameworks")).unwrap();
        std::fs::write(
            app.join("Frameworks/libswiftCore.dylib"),
            signed_exe("TEAM123456", false, "x", false),
        )
        .unwrap();
        let d1 = tempfile::tempdir().unwrap();
        let ipa = make_ipa(d1.path(), &app, true);
        let f = preflight(&ipa);
        assert!(!has_errors(&f), "{f:#?}");

        // Without SwiftSupport → error.
        let d2 = tempfile::tempdir().unwrap();
        let ipa2 = make_ipa(d2.path(), &app, false);
        assert!(codes(&preflight(&ipa2)).contains(&"swift-support-missing"));

        // Dev-signed nested binary, wrong team, expired dev profile, missing beta-reports.
        std::fs::write(
            app.join("Frameworks/libswiftCore.dylib"),
            signed_exe("TEAM123456", true, "x", false),
        )
        .unwrap();
        std::fs::write(
            app.join("S"),
            signed_exe("OTHERTEAM1", false, "TEAM123456.com.example.app", false),
        )
        .unwrap();
        std::fs::write(
            app.join("embedded.mobileprovision"),
            profile_bytes("TEAM123456.*", true, true, "2020-01-01T00:00:00Z"),
        )
        .unwrap();
        let d3 = tempfile::tempdir().unwrap();
        let ipa3 = make_ipa(d3.path(), &app, true);
        let c3 = preflight(&ipa3);
        let c = codes(&c3);
        for want in [
            "get-task-allow",
            "team-mismatch",
            "profile-not-app-store",
            "profile-expired",
            "profile-get-task-allow",
        ] {
            assert!(c.contains(&want), "missing {want} in {c:?}");
        }
    }

    #[test]
    fn malformed_inputs_become_findings() {
        let dir = tempfile::tempdir().unwrap();
        let bogus = dir.path().join("x.ipa");
        std::fs::write(&bogus, b"PK not really").unwrap();
        assert_eq!(codes(&preflight(&bogus)), vec!["ipa-unreadable"]);
        assert_eq!(
            codes(&preflight(&dir.path().join("missing.app"))),
            vec!["input-missing"]
        );
        let app = dir.path().join("B.app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("Info.plist"), b"bplist00\xff\xff").unwrap();
        assert_eq!(codes(&preflight(&app)), vec!["plist-unreadable"]);
        // Binary plist is accepted.
        let d2 = tempfile::tempdir().unwrap();
        let a2 = write_app(d2.path(), "Bin", &stamped(), &FakeMachO::default().build());
        let v = plist::Value::from_file(a2.join("Info.plist")).unwrap();
        v.to_file_binary(a2.join("Info.plist")).unwrap();
        std::fs::write(a2.join("Assets.car"), b"car").unwrap();
        assert!(!has_errors(&preflight(&a2)));
        // Empty Payload.
        let mut buf = Vec::new();
        zipfile::write_entries(
            &[zipfile::Entry {
                name: "Payload/".into(),
                mode: 0o040755,
                data: vec![],
            }],
            &mut buf,
        )
        .unwrap();
        let e = dir.path().join("e.ipa");
        std::fs::write(&e, buf).unwrap();
        assert_eq!(codes(&preflight(&e)), vec!["ipa-layout"]);
    }

    /// The marker exactly as the spec (runtime/sdk/README.md) and mac-cc write it.
    fn mac_cc_marked(platform: u32) -> Vec<u8> {
        FakeMachO {
            platform: Some(platform),
            section_data: vec![("__TEXT", TEST_BUILD_SECTION, TEST_BUILD_MARKER_BYTES)],
            ..Default::default()
        }
        .build()
    }

    #[test]
    fn test_build_marker_matches_spec() {
        // The constant is byte-for-byte the file mac-cc links in.
        assert_eq!(TEST_BUILD_MARKER_BYTES, b"MacboxTestBuild=true\n");
        assert_eq!(TEST_BUILD_MARKER_BYTES.len(), 21);
        let spec = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../runtime/sdk/share/macbox_test_build.txt");
        if let Ok(b) = std::fs::read(&spec) {
            assert_eq!(b, TEST_BUILD_MARKER_BYTES, "{}", spec.display());
        }
        // A synthetic Mach-O with __TEXT,__macbox_test holding the 21 bytes.
        let bin = mac_cc_marked(PLATFORM_IOS);
        let sl = &crate::package::parse_macho(&bin).unwrap()[0];
        assert!(sl.test_marker);
        // The section header points at exactly the marker bytes.
        let at = bin
            .windows(TEST_BUILD_MARKER_BYTES.len())
            .position(|w| w == TEST_BUILD_MARKER_BYTES)
            .unwrap();
        let sect = bin
            .windows(16)
            .position(|w| w.starts_with(b"__macbox_test\0"))
            .unwrap();
        assert_eq!(&bin[sect + 16..sect + 22], b"__TEXT");
        let size = u64::from_le_bytes(bin[sect + 40..sect + 48].try_into().unwrap());
        let off = u32::from_le_bytes(bin[sect + 48..sect + 52].try_into().unwrap());
        assert_eq!((off as usize, size), (at, 21));

        // Even on an otherwise perfect iOS device binary (platform 2), preflight and
        // packaging refuse it, by name.
        let dir = tempfile::tempdir().unwrap();
        let app = write_app(dir.path(), "Marked", &stamped(), &bin);
        std::fs::write(app.join("Assets.car"), b"car").unwrap();
        let f = preflight(&app);
        let tb: Vec<&Finding> = f.iter().filter(|x| x.code == "test-build").collect();
        assert_eq!(tb.len(), 1, "{f:#?}");
        assert_eq!(tb[0].severity, Severity::Error);
        assert!(tb[0].message.contains("Marked") && tb[0].message.contains(TEST_BUILD_SECTION));
        let info = read_plist_dict(&app.join("Info.plist")).unwrap();
        let p = crate::package::device_build_problems(&app, &info).unwrap();
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains(TEST_BUILD_SECTION), "{p:?}");

        // Negative control: the same binary without the section is accepted.
        let clean = write_app(
            dir.path(),
            "Clean",
            &stamped(),
            &FakeMachO::default().build(),
        );
        std::fs::write(clean.join("Assets.car"), b"car").unwrap();
        assert!(!has_errors(&preflight(&clean)));
    }

    #[test]
    fn test_build_marker_bytes_and_nested_plists() {
        let dir = tempfile::tempdir().unwrap();
        let app = write_app(dir.path(), "N", &stamped(), &FakeMachO::default().build());
        std::fs::write(app.join("Assets.car"), b"car").unwrap();
        // A 32-bit Mach-O (load commands not parsed) that carries the marker bytes.
        let mut m32 = Vec::new();
        for x in [0xfeed_faceu32, 12, 9, 6, 0, 0, 0] {
            m32.extend(x.to_le_bytes());
        }
        m32.extend(TEST_BUILD_MARKER_BYTES);
        std::fs::write(app.join("lib32.dylib"), &m32).unwrap();
        // A nested extension whose Info.plist has MacboxTestBuild (any value fails closed).
        let appex = app.join("PlugIns/W.appex");
        std::fs::create_dir_all(&appex).unwrap();
        let mut d = plist::Dictionary::new();
        d.insert(TEST_BUILD_INFO_KEY.into(), false.into());
        plist::Value::Dictionary(d)
            .to_file_binary(appex.join("Info.plist"))
            .unwrap();
        let f = preflight(&app);
        let msgs: Vec<&str> = f
            .iter()
            .filter(|x| x.code == "test-build")
            .map(|x| x.message.as_str())
            .collect();
        assert_eq!(msgs.len(), 2, "{f:#?}");
        assert!(msgs
            .iter()
            .any(|m| m.contains("PlugIns/W.appex/Info.plist")));
        assert!(msgs
            .iter()
            .any(|m| m.contains("lib32.dylib") && m.contains("MacboxTestBuild=true")));
        let info = read_plist_dict(&app.join("Info.plist")).unwrap();
        let p = crate::package::device_build_problems(&app, &info)
            .unwrap()
            .join("\n");
        assert!(
            p.contains("PlugIns/W.appex/Info.plist") && p.contains("lib32.dylib"),
            "{p}"
        );
    }

    #[test]
    fn mac_bundle_output_is_named_a_test_build() {
        // runtime/scripts/mac-bundle writes a macOS layout: Contents/Info.plist with
        // MacboxTestBuild = true and a mac-cc binary in Contents/MacOS.
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Hello.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        let mut d = plist::Dictionary::new();
        d.insert("CFBundleExecutable".into(), "hello".into());
        d.insert(TEST_BUILD_INFO_KEY.into(), true.into());
        plist::Value::Dictionary(d)
            .to_file_xml(app.join("Contents/Info.plist"))
            .unwrap();
        std::fs::write(
            app.join("Contents/MacOS/hello"),
            mac_cc_marked(PLATFORM_MACOS),
        )
        .unwrap();
        let f = preflight(&app);
        let c = codes(&f);
        assert_eq!(c.first(), Some(&"test-build"), "{f:#?}");
        assert!(f[0].message.contains("Contents/Info.plist"));
        let info = plist::Dictionary::new();
        let p = crate::package::device_build_problems(&app, &info)
            .unwrap()
            .join("\n");
        assert!(
            p.contains("Contents/Info.plist")
                && p.contains(TEST_BUILD_SECTION)
                && p.contains("macOS"),
            "{p}"
        );
    }

    #[test]
    fn version_format() {
        assert!(valid_bundle_version("1"));
        assert!(valid_bundle_version("1.2.3"));
        assert!(!valid_bundle_version("1.2.3.4"));
        assert!(!valid_bundle_version("1.2b"));
        assert!(!valid_bundle_version(""));
    }
}
