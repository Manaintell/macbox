//! Xcode build-environment stamps ("DT* keys") for Info.plist.
//!
//! When Xcode builds an iOS app it writes a fixed set of build-environment keys into
//! every bundle's Info.plist: DTCompiler, DTXcode, DTXcodeBuild, BuildMachineOSBuild,
//! DTPlatformName, DTPlatformBuild, DTPlatformVersion, DTSDKName, DTSDKBuild
//! (xcbuild's reimplementation: facebookarchive/xcbuild@dbaee55
//! Libraries/builtin/Sources/infoPlistUtility/Driver.cpp:96-140). xtool writes none
//! of them (docs/research/publish-xcode-stamps.md §G). App Store Connect's handling
//! of builds without them is undocumented, but a non-Xcode build missing them was
//! rejected as "beta Xcode" (https://developer.apple.com/forums/thread/725737), and
//! ITMS-90534 rejects "unsupported SDK or Xcode version"
//! (https://developer.apple.com/forums/thread/854462). So macbox stamps them from the
//! user's own Xcode, using the derivation of Bazel rules_apple, a production non-Xcode
//! iOS build system (bazelbuild/rules_apple@22c1f07e
//! tools/environment_plist/environment_plist.sh:66-88 and
//! apple/internal/resource_actions/plist.bzl:333-373):
//!
//! | key | value | source |
//! |---|---|---|
//! | DTXcode | `printf '%02d%d%d'` of the Xcode version (26.1 -> `2610`) | `Xcode.app/Contents/version.plist:CFBundleShortVersionString` |
//! | DTXcodeBuild | Xcode build (`17B100`-style) | `Xcode.app/Contents/version.plist:ProductBuildVersion` |
//! | DTSDKName | `iphoneos26.1` | `<sdk>/SDKSettings.json:CanonicalName` |
//! | DTSDKBuild | SDK build | `<sdk>/System/Library/CoreServices/SystemVersion.plist:ProductBuildVersion` (xcbuild xcsdk/Sources/SDK/Product.cpp:33,73) |
//! | DTPlatformName | `iphoneos` | `SDKSettings.json:DefaultProperties.PLATFORM_NAME` |
//! | DTPlatformVersion | `26.1` | `SDKSettings.json:Version` |
//! | DTPlatformBuild | same as DTSDKBuild | rules_apple environment_plist.sh:74 |
//! | DTCompiler | `com.apple.compilers.llvm.clang.1_0` | `SDKSettings.json:DefaultProperties.DEFAULT_COMPILER` |
//! | BuildMachineOSBuild | host macOS build | **no truthful value on Linux**: opt-in only |
//! | CFBundleSupportedPlatforms | `["iPhoneOS"]` | constant (plist.bzl:369) |
//!
//! Verification status: the SDK file names/keys are confirmed on the macOS SDK
//! (`MacOSX26.5.sdk/SDKSettings.json` has `CanonicalName`, `Version`,
//! `DefaultProperties.{DEFAULT_COMPILER,PLATFORM_NAME}`; its `SystemVersion.plist`
//! has `ProductBuildVersion`). The iPhoneOS equivalents and the Xcode `version.plist`
//! key `ProductBuildVersion` are by analogy and **unverified** (no Xcode.app on the
//! research host). Every reader therefore fails loudly, naming the file and the keys
//! it did find, instead of guessing.
//!
//! Where the user's Xcode lives (docs/research/xtool.md "SDK location and version";
//! xtool@27c3022 Sources/PackLib/DarwinSDK.swift:44-85, Sources/XToolSupport/SDKBuilder.swift:110-127,476):
//! `$XDG_CONFIG_HOME/swiftpm/swift-sdks/darwin.artifactbundle`, else
//! `~/.swiftpm/swift-sdks/darwin.artifactbundle`, containing
//! `Developer/Platforms/iPhoneOS.platform/Developer/SDKs/iPhoneOS<maj>.<min>.sdk` and,
//! for the "normal" flavor only, `Xcode.app/Contents/{version,Info}.plist`. The
//! `--slim` flavor drops `Xcode.app` (SDKBuilder.swift:860-880), so for slim installs
//! the Xcode version must come from a sidecar written at install time
//! ([`IDENTITY_SIDECAR`], see [`write_identity_sidecar`]) or be passed explicitly
//! ([`identity_from_parts`]).

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use macbox_core::{Error, Result};

use crate::plist;
pub use crate::plist::{Dict, PlistValue};

/// File name of the identity sidecar macbox writes next to an xtool SDK bundle (or
/// anywhere) so slim SDK installs, which lack `Xcode.app/Contents/version.plist`,
/// can still be stamped truthfully.
pub const IDENTITY_SIDECAR: &str = "macbox-xcode-identity.json";

/// The keys [`stamp_dict`] always writes (BuildMachineOSBuild only when set).
pub const STAMPED_KEYS: &[&str] = &[
    "BuildMachineOSBuild",
    "CFBundleSupportedPlatforms",
    "DTCompiler",
    "DTPlatformBuild",
    "DTPlatformName",
    "DTPlatformVersion",
    "DTSDKBuild",
    "DTSDKName",
    "DTXcode",
    "DTXcodeBuild",
];

/// Build-environment identity of the user's Xcode + SDK, i.e. the values Xcode
/// itself would stamp into an Info.plist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XcodeIdentity {
    /// Xcode marketing version, e.g. `26.1`.
    pub xcode_version: String,
    /// Xcode build, e.g. `17B100` (DTXcodeBuild).
    pub xcode_build: String,
    /// DTXcode, derived from `xcode_version` by [`dt_xcode`], e.g. `2610`.
    pub dt_xcode: String,
    /// DTSDKName, e.g. `iphoneos26.1`.
    pub sdk_name: String,
    /// DTSDKBuild, e.g. `23B80`.
    pub sdk_build: String,
    /// DTPlatformName, e.g. `iphoneos`.
    pub platform_name: String,
    /// DTPlatformVersion (= SDK Version), e.g. `26.1`.
    pub platform_version: String,
    /// DTPlatformBuild (= DTSDKBuild, per rules_apple).
    pub platform_build: String,
    /// DTCompiler, e.g. `com.apple.compilers.llvm.clang.1_0`.
    pub compiler: String,
    /// BuildMachineOSBuild. `None` by default: on Linux there is no truthful value
    /// (it is the build Mac's `sw_vers -buildVersion`). Set only from a value the
    /// user supplies. When `None` the key is not written.
    pub build_machine_os_build: Option<String>,
    /// SDKSettings `MaximumDeploymentTarget`, if present (e.g. `26.1.99`).
    pub max_deployment_target: Option<String>,
    /// The SDK directory the values were read from, when known.
    pub sdk_path: Option<PathBuf>,
}

/// `printf '%02d%d%d'` over the dotted Xcode version (missing parts are 0), exactly
/// as rules_apple tools/environment_plist/environment_plist.sh:80 does:
/// `26.1` -> `2610`, `26.0.1` -> `2601`, `7.1.1` -> `0711`.
pub fn dt_xcode(xcode_version: &str) -> Result<String> {
    let parts = parse_version(xcode_version).ok_or_else(|| {
        Error::Config(format!(
            "invalid Xcode version '{xcode_version}' (expected N[.N[.N]])"
        ))
    })?;
    if parts.len() > 3 {
        return Err(Error::Config(format!(
            "invalid Xcode version '{xcode_version}' (too many components)"
        )));
    }
    let g = |i: usize| parts.get(i).copied().unwrap_or(0);
    Ok(format!("{:02}{}{}", g(0), g(1), g(2)))
}

/// Parse `N(.N)*` into numbers. `None` for anything else.
pub fn parse_version(v: &str) -> Option<Vec<u64>> {
    if v.is_empty() {
        return None;
    }
    v.split('.')
        .map(|p| {
            if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
                p.parse().ok()
            } else {
                None
            }
        })
        .collect()
}

/// Compare dotted versions numerically, treating missing components as 0
/// (`17` == `17.0`, `17.10` > `17.9`). `None` if either is not a version.
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let (a, b) = (parse_version(a)?, parse_version(b)?);
    let n = a.len().max(b.len());
    for i in 0..n {
        match a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0)) {
            Ordering::Equal => {}
            o => return Some(o),
        }
    }
    Some(Ordering::Equal)
}

fn is_build_string(s: &str) -> bool {
    // Apple build numbers: digits, letters, e.g. 17B100, 23B80, 17A5285i.
    !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `CFBundleSupportedPlatforms` value for a DTPlatformName (rules_apple plist.bzl:369
/// uses the platform's `name_in_plist`).
fn supported_platform(platform_name: &str) -> Option<&'static str> {
    Some(match platform_name {
        "iphoneos" => "iPhoneOS",
        "macosx" => "MacOSX",
        "appletvos" => "AppleTVOS",
        "watchos" => "WatchOS",
        "xros" => "XROS",
        _ => return None,
    })
}

fn is_simulator_platform(p: &str) -> bool {
    let l = p.to_ascii_lowercase();
    l.ends_with("simulator")
}

impl XcodeIdentity {
    /// Check internal consistency. Called by every constructor and by stamping.
    pub fn validate(&self) -> Result<()> {
        let bad = |m: String| Err(Error::Config(format!("Xcode identity: {m}")));
        if dt_xcode(&self.xcode_version)? != self.dt_xcode {
            return bad(format!(
                "DTXcode '{}' does not match Xcode version '{}'",
                self.dt_xcode, self.xcode_version
            ));
        }
        for (name, v) in [
            ("Xcode build", &self.xcode_build),
            ("SDK build", &self.sdk_build),
            ("platform build", &self.platform_build),
        ] {
            if !is_build_string(v) {
                return bad(format!("{name} '{v}' is not an Apple build number"));
            }
        }
        if let Some(b) = &self.build_machine_os_build {
            if !is_build_string(b) {
                return bad(format!(
                    "BuildMachineOSBuild '{b}' is not an Apple build number"
                ));
            }
        }
        if parse_version(&self.platform_version).is_none() {
            return bad(format!(
                "platform version '{}' is not a version",
                self.platform_version
            ));
        }
        if is_simulator_platform(&self.platform_name) {
            return bad(format!(
                "platform '{}' is a simulator platform; App Store builds need the device SDK",
                self.platform_name
            ));
        }
        if supported_platform(&self.platform_name).is_none() {
            return bad(format!("unknown platform name '{}'", self.platform_name));
        }
        if self.sdk_name != format!("{}{}", self.platform_name, self.platform_version) {
            return bad(format!(
                "SDK canonical name '{}' is not platform '{}' + version '{}'",
                self.sdk_name, self.platform_name, self.platform_version
            ));
        }
        if self.compiler.trim().is_empty() {
            return bad("empty DTCompiler".into());
        }
        Ok(())
    }

    /// Problems with Apple's current upload requirements, as human-readable strings
    /// (empty = OK). Since 2026-04-28 "Apps uploaded to App Store Connect must be built
    /// with Xcode 26 or later using an SDK for iOS 26..."
    /// (https://developer.apple.com/news/upcoming-requirements/).
    pub fn upload_requirement_problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let major = |v: &str| {
            parse_version(v)
                .and_then(|p| p.first().copied())
                .unwrap_or(0)
        };
        if major(&self.xcode_version) < 26 {
            out.push(format!(
                "built with Xcode {}; App Store Connect requires Xcode 26 or later",
                self.xcode_version
            ));
        }
        if self.platform_name == "iphoneos" && major(&self.platform_version) < 26 {
            out.push(format!(
                "built with the iOS {} SDK; App Store Connect requires the iOS 26 SDK or later",
                self.platform_version
            ));
        }
        out
    }

    /// Set BuildMachineOSBuild from a user-supplied value (e.g. the `sw_vers
    /// -buildVersion` of the Mac the xip was downloaded on). Off by default.
    pub fn with_build_machine_os_build(mut self, value: impl Into<String>) -> Result<Self> {
        self.build_machine_os_build = Some(value.into());
        self.validate()?;
        Ok(self)
    }

    /// The Info.plist pairs this identity stamps, in Xcode-ish (alphabetical) order.
    pub fn stamp_pairs(&self) -> Vec<(String, PlistValue)> {
        let mut v: Vec<(String, PlistValue)> = Vec::new();
        if let Some(b) = &self.build_machine_os_build {
            v.push(("BuildMachineOSBuild".into(), b.clone().into()));
        }
        let plat = supported_platform(&self.platform_name).unwrap_or("iPhoneOS");
        v.push((
            "CFBundleSupportedPlatforms".into(),
            PlistValue::Array(vec![plat.into()]),
        ));
        v.push(("DTCompiler".into(), self.compiler.clone().into()));
        v.push(("DTPlatformBuild".into(), self.platform_build.clone().into()));
        v.push(("DTPlatformName".into(), self.platform_name.clone().into()));
        v.push((
            "DTPlatformVersion".into(),
            self.platform_version.clone().into(),
        ));
        v.push(("DTSDKBuild".into(), self.sdk_build.clone().into()));
        v.push(("DTSDKName".into(), self.sdk_name.clone().into()));
        v.push(("DTXcode".into(), self.dt_xcode.clone().into()));
        v.push(("DTXcodeBuild".into(), self.xcode_build.clone().into()));
        v
    }

    /// Serialize to the sidecar JSON format.
    pub fn to_json(&self) -> String {
        let j = serde_json::json!({
            "format": 1,
            "xcode_version": self.xcode_version,
            "xcode_build": self.xcode_build,
            "dt_xcode": self.dt_xcode,
            "sdk_name": self.sdk_name,
            "sdk_build": self.sdk_build,
            "platform_name": self.platform_name,
            "platform_version": self.platform_version,
            "platform_build": self.platform_build,
            "compiler": self.compiler,
            "build_machine_os_build": self.build_machine_os_build,
            "max_deployment_target": self.max_deployment_target,
        });
        serde_json::to_string_pretty(&j).unwrap_or_default()
    }

    /// Parse the sidecar JSON format (validates).
    pub fn from_json(text: &str) -> Result<Self> {
        let j: serde_json::Value = serde_json::from_str(text)?;
        let req = |k: &str| -> Result<String> {
            j.get(k)
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .ok_or_else(|| Error::Config(format!("Xcode identity JSON: missing string '{k}'")))
        };
        let opt = |k: &str| j.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let xcode_version = req("xcode_version")?;
        let id = XcodeIdentity {
            dt_xcode: match opt("dt_xcode") {
                Some(d) => d,
                None => dt_xcode(&xcode_version)?,
            },
            xcode_version,
            xcode_build: req("xcode_build")?,
            sdk_name: req("sdk_name")?,
            sdk_build: req("sdk_build")?,
            platform_name: req("platform_name")?,
            platform_version: req("platform_version")?,
            platform_build: req("platform_build")?,
            compiler: req("compiler")?,
            build_machine_os_build: opt("build_machine_os_build"),
            max_deployment_target: opt("max_deployment_target"),
            sdk_path: None,
        };
        id.validate()?;
        Ok(id)
    }
}

// ---------------------------------------------------------------------------
// Reading the user's Xcode / SDK
// ---------------------------------------------------------------------------

/// Values read from an SDK directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdkInfo {
    pub canonical_name: String,
    pub version: String,
    pub platform_name: String,
    pub compiler: String,
    pub build: String,
    pub max_deployment_target: Option<String>,
}

fn keys_found(d: &Dict) -> String {
    let k: Vec<&str> = d.keys().collect();
    if k.is_empty() {
        "(none)".into()
    } else {
        k.join(", ")
    }
}

/// Read `SDKSettings.json` (or `SDKSettings.plist`) and
/// `System/Library/CoreServices/SystemVersion.plist` from an SDK directory.
pub fn read_sdk(sdk_dir: &Path) -> Result<SdkInfo> {
    let json_path = sdk_dir.join("SDKSettings.json");
    let plist_path = sdk_dir.join("SDKSettings.plist");
    let (settings, settings_path) = if json_path.is_file() {
        let text = std::fs::read_to_string(&json_path)?;
        let j: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| Error::Config(format!("{}: {e}", json_path.display())))?;
        (json_to_plist(&j), json_path)
    } else if plist_path.is_file() {
        (plist::read_file(&plist_path)?, plist_path)
    } else {
        return Err(Error::NotFound(format!(
            "no SDKSettings.json or SDKSettings.plist in {} (is this an Apple SDK directory?)",
            sdk_dir.display()
        )));
    };
    let settings = settings.as_dict().ok_or_else(|| {
        Error::Config(format!(
            "{}: root is not a dictionary",
            settings_path.display()
        ))
    })?;
    let missing = |k: &str| {
        Error::Config(format!(
            "{}: missing '{k}' (keys found: {}) - SDK layout not recognised",
            settings_path.display(),
            keys_found(settings)
        ))
    };
    let canonical_name = settings
        .get_str("CanonicalName")
        .ok_or_else(|| missing("CanonicalName"))?
        .to_string();
    let version = settings
        .get_str("Version")
        .ok_or_else(|| missing("Version"))?
        .to_string();
    let props = settings
        .get("DefaultProperties")
        .and_then(PlistValue::as_dict);
    let compiler = props
        .and_then(|p| p.get_str("DEFAULT_COMPILER"))
        .ok_or_else(|| missing("DefaultProperties.DEFAULT_COMPILER"))?
        .to_string();
    let platform_name = match props.and_then(|p| p.get_str("PLATFORM_NAME")) {
        Some(p) => p.to_string(),
        None => canonical_name
            .strip_suffix(version.as_str())
            .unwrap_or("")
            .to_string(),
    };
    if platform_name.is_empty() {
        return Err(missing("DefaultProperties.PLATFORM_NAME"));
    }
    let max_deployment_target = settings
        .get_str("MaximumDeploymentTarget")
        .map(str::to_string);

    let sv_path = sdk_dir.join("System/Library/CoreServices/SystemVersion.plist");
    let sv = plist::read_file(&sv_path)?;
    let sv = sv
        .as_dict()
        .ok_or_else(|| Error::Config(format!("{}: root is not a dictionary", sv_path.display())))?;
    let build = sv
        .get_str("ProductBuildVersion")
        .ok_or_else(|| {
            Error::Config(format!(
                "{}: missing 'ProductBuildVersion' (keys found: {})",
                sv_path.display(),
                keys_found(sv)
            ))
        })?
        .to_string();
    Ok(SdkInfo {
        canonical_name,
        version,
        platform_name,
        compiler,
        build,
        max_deployment_target,
    })
}

fn json_to_plist(j: &serde_json::Value) -> PlistValue {
    use serde_json::Value as J;
    match j {
        J::Null => PlistValue::String(String::new()),
        J::Bool(b) => PlistValue::Bool(*b),
        J::Number(n) => n
            .as_i64()
            .map(PlistValue::Integer)
            .unwrap_or_else(|| PlistValue::Real(n.as_f64().unwrap_or(0.0))),
        J::String(s) => PlistValue::String(s.clone()),
        J::Array(a) => PlistValue::Array(a.iter().map(json_to_plist).collect()),
        J::Object(o) => {
            let mut d = Dict::new();
            for (k, v) in o {
                d.insert(k.clone(), json_to_plist(v));
            }
            PlistValue::Dict(d)
        }
    }
}

/// Read `CFBundleShortVersionString` and `ProductBuildVersion` from an Xcode
/// `Contents/version.plist`. Returns `(version, build)`.
///
/// Note: we deliberately do NOT fall back to the DT* keys inside Xcode.app's own
/// Info.plist: those describe the toolchain that built Xcode, not this Xcode.
pub fn read_xcode_version_plist(path: &Path) -> Result<(String, String)> {
    let v = plist::read_file(path)?;
    let d = v
        .as_dict()
        .ok_or_else(|| Error::Config(format!("{}: root is not a dictionary", path.display())))?;
    let get = |k: &str| {
        d.get_str(k).map(str::to_string).ok_or_else(|| {
            Error::Config(format!(
                "{}: missing '{k}' (keys found: {}) - Xcode layout not recognised; pass the Xcode version and build explicitly",
                path.display(),
                keys_found(d)
            ))
        })
    };
    Ok((
        get("CFBundleShortVersionString")?,
        get("ProductBuildVersion")?,
    ))
}

/// Pick the iPhoneOS SDK inside a `Developer` directory: the highest
/// `iPhoneOS<maj>.<min>.sdk` (the pattern xtool uses, SDKBuilder.swift:110-118),
/// falling back to `iPhoneOS.sdk`.
pub fn find_iphoneos_sdk(developer_dir: &Path) -> Result<PathBuf> {
    let sdks = developer_dir.join("Platforms/iPhoneOS.platform/Developer/SDKs");
    let entries = std::fs::read_dir(&sdks)
        .map_err(|e| Error::NotFound(format!("{}: {e} (no iPhoneOS SDK)", sdks.display())))?;
    let mut best: Option<(Vec<u64>, PathBuf)> = None;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(ver) = name
            .strip_prefix("iPhoneOS")
            .and_then(|r| r.strip_suffix(".sdk"))
        else {
            continue;
        };
        let Some(parts) = parse_version(ver) else {
            continue;
        };
        if parts.len() != 2 {
            continue;
        }
        let better = match &best {
            None => true,
            Some((b, _)) => parts > *b,
        };
        if better {
            best = Some((parts, e.path()));
        }
    }
    if let Some((_, p)) = best {
        return Ok(p);
    }
    let plain = sdks.join("iPhoneOS.sdk");
    if plain.is_dir() {
        return Ok(plain);
    }
    Err(Error::NotFound(format!(
        "no iPhoneOS*.sdk in {}",
        sdks.display()
    )))
}

/// Build an identity from an explicit Xcode version/build and an SDK directory. Use
/// this for slim xtool SDKs when the user passes the values they see in Xcode's
/// About box / `xcodebuild -version`.
pub fn identity_from_parts(
    xcode_version: &str,
    xcode_build: &str,
    sdk_dir: &Path,
) -> Result<XcodeIdentity> {
    let sdk = read_sdk(sdk_dir)?;
    let id = XcodeIdentity {
        xcode_version: xcode_version.to_string(),
        xcode_build: xcode_build.to_string(),
        dt_xcode: dt_xcode(xcode_version)?,
        sdk_name: sdk.canonical_name,
        sdk_build: sdk.build.clone(),
        platform_name: sdk.platform_name,
        platform_version: sdk.version,
        // rules_apple environment_plist.sh:74: platform_build = sdk_build.
        platform_build: sdk.build,
        compiler: sdk.compiler,
        build_machine_os_build: None,
        max_deployment_target: sdk.max_deployment_target,
        sdk_path: Some(sdk_dir.to_path_buf()),
    };
    id.validate()?;
    Ok(id)
}

/// Default xtool SDK bundle location: `$XDG_CONFIG_HOME/swiftpm/swift-sdks/darwin.artifactbundle`
/// when `XDG_CONFIG_HOME` is set (must be absolute), else
/// `$HOME/.swiftpm/swift-sdks/darwin.artifactbundle` (xtool DarwinSDK.swift:44-65).
pub fn xtool_sdk_bundle_path(xdg_config_home: Option<&str>, home: &Path) -> PathBuf {
    match xdg_config_home {
        Some(x) if Path::new(x).is_absolute() => {
            Path::new(x).join("swiftpm/swift-sdks/darwin.artifactbundle")
        }
        _ => home.join(".swiftpm/swift-sdks/darwin.artifactbundle"),
    }
}

/// [`xtool_sdk_bundle_path`] from the process environment.
pub fn default_xtool_sdk_bundle() -> Option<PathBuf> {
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    Some(xtool_sdk_bundle_path(xdg.as_deref(), &home))
}

/// Write the identity sidecar into `dir` (e.g. the xtool bundle). Returns its path.
pub fn write_identity_sidecar(dir: &Path, id: &XcodeIdentity) -> Result<PathBuf> {
    id.validate()?;
    let p = dir.join(IDENTITY_SIDECAR);
    std::fs::write(&p, id.to_json())?;
    Ok(p)
}

fn load_sidecar(path: &Path) -> Result<XcodeIdentity> {
    let text = std::fs::read_to_string(path)?;
    XcodeIdentity::from_json(&text).map_err(|e| Error::Config(format!("{}: {e}", path.display())))
}

/// Where the Xcode version comes from.
enum XcodeSource {
    VersionPlist(PathBuf),
    Sidecar(PathBuf),
}

/// The directory that owns the Xcode version for `path`, so the search never strays
/// into unrelated directories (e.g. a different `~/Xcode.app` above a slim bundle):
///
/// * inside a `Developer` tree (an `.sdk`, a `.platform`, or the `Developer` dir
///   itself): the parent of the outermost-but-one `Developer`, i.e. the xtool bundle
///   root or `Xcode.app/Contents` (the `Developer` inside `*.platform` is skipped);
/// * anything else: `path` itself.
fn xcode_root(path: &Path) -> PathBuf {
    for dir in path.ancestors() {
        if dir.file_name().is_some_and(|n| n == "Developer") {
            let parent_is_platform = dir
                .parent()
                .and_then(|p| p.extension())
                .is_some_and(|e| e == "platform");
            if !parent_is_platform {
                return dir.parent().unwrap_or(dir).to_path_buf();
            }
        }
    }
    path.to_path_buf()
}

/// Look for the Xcode version source only directly in `root`.
fn find_xcode_source(root: &Path) -> Option<XcodeSource> {
    let mut cands = vec![
        root.join("Contents/version.plist"),
        root.join("Xcode.app/Contents/version.plist"),
    ];
    if root.file_name().is_some_and(|n| n == "Contents") {
        cands.insert(0, root.join("version.plist"));
    }
    if let Some(vp) = cands.into_iter().find(|c| c.is_file()) {
        return Some(XcodeSource::VersionPlist(vp));
    }
    let side = root.join(IDENTITY_SIDECAR);
    side.is_file().then_some(XcodeSource::Sidecar(side))
}

/// Derive the [`XcodeIdentity`] from the user's Xcode. `path` may be:
///
/// * an `Xcode.app` directory (or its `Contents`);
/// * an xtool SDK bundle (`darwin.artifactbundle` / `darwin.xtoolsdk`). Normal
///   flavor carries `Xcode.app/Contents/version.plist`; slim flavor needs an
///   [`IDENTITY_SIDECAR`] in the bundle;
/// * an SDK directory (`…/iPhoneOS26.1.sdk`); the Xcode version is looked up in
///   the enclosing Xcode.app / bundle / sidecar;
/// * an identity sidecar JSON file.
///
/// A `.xip` is not read directly (it is a signed XAR of a pbzx stream); install it
/// with `xtool sdk install` first. Errors name the missing file/key and the remedy.
pub fn identity_from_xcode(path: impl AsRef<Path>) -> Result<XcodeIdentity> {
    let path = path.as_ref();
    if path.is_file() {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        return match ext.as_str() {
            "json" => {
                let mut id = load_sidecar(path)?;
                id.sdk_path = None;
                Ok(id)
            }
            "xip" => Err(Error::Config(format!(
                "{}: .xip archives are not read directly; run `xtool sdk install {}` (without --slim to keep Xcode's version.plist) and pass the installed darwin.artifactbundle",
                path.display(),
                path.display()
            ))),
            _ => Err(Error::Config(format!(
                "{}: expected Xcode.app, an xtool SDK bundle, an iPhoneOS SDK directory or a {IDENTITY_SIDECAR}",
                path.display()
            ))),
        };
    }
    if !path.is_dir() {
        return Err(Error::NotFound(format!(
            "{} does not exist",
            path.display()
        )));
    }

    // Locate the SDK.
    let is_sdk = path.extension().is_some_and(|e| e == "sdk");
    let sdk_dir = if is_sdk {
        path.to_path_buf()
    } else {
        let dev_candidates = [
            path.join("Developer"),          // xtool bundle
            path.join("Contents/Developer"), // Xcode.app
            path.join("Xcode.app/Contents/Developer"),
            path.to_path_buf(), // a Developer dir / Contents dir
        ];
        let mut found = None;
        let mut last_err = None;
        for dev in dev_candidates
            .iter()
            .filter(|d| d.join("Platforms").is_dir())
        {
            match find_iphoneos_sdk(dev) {
                Ok(s) => {
                    found = Some(s);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        found.ok_or_else(|| {
            last_err.unwrap_or_else(|| {
                Error::NotFound(format!(
                    "{}: no Developer/Platforms/iPhoneOS.platform found (expected Xcode.app or an xtool darwin.artifactbundle)",
                    path.display()
                ))
            })
        })?
    };

    let root = xcode_root(path);
    match find_xcode_source(&root) {
        Some(XcodeSource::VersionPlist(vp)) => {
            let (ver, build) = read_xcode_version_plist(&vp)?;
            identity_from_parts(&ver, &build, &sdk_dir)
        }
        Some(XcodeSource::Sidecar(sc)) => {
            let saved = load_sidecar(&sc)?;
            let mut id = identity_from_parts(&saved.xcode_version, &saved.xcode_build, &sdk_dir)?;
            if id.sdk_build != saved.sdk_build || id.sdk_name != saved.sdk_name {
                return Err(Error::Config(format!(
                    "{} was recorded for {} ({}) but the installed SDK is {} ({}); re-record it from the Xcode that produced this SDK",
                    sc.display(),
                    saved.sdk_name,
                    saved.sdk_build,
                    id.sdk_name,
                    id.sdk_build
                )));
            }
            id.build_machine_os_build = saved.build_machine_os_build;
            id.validate()?;
            Ok(id)
        }
        None => Err(Error::NotFound(format!(
            "found SDK {} but no Xcode version source: neither Xcode.app/Contents/version.plist (dropped by `xtool sdk install --slim`) nor {IDENTITY_SIDECAR} in {}. \
             Reinstall the SDK without --slim, or record the Xcode version/build with identity_from_parts + write_identity_sidecar",
            sdk_dir.display(),
            root.display()
        ))),
    }
}

// ---------------------------------------------------------------------------
// Stamping
// ---------------------------------------------------------------------------

/// Stamp an already-parsed Info.plist dictionary in place.
///
/// * Refuses simulator plists (`CFBundleSupportedPlatforms` containing
///   `iPhoneSimulator`, or `DTPlatformName` ending in `simulator`).
/// * Refuses `MinimumOSVersion` newer than the SDK (cannot be built by that SDK).
/// * Writes the [`XcodeIdentity::stamp_pairs`] keys: existing keys are replaced in
///   place (order preserved), new keys appended. `BuildMachineOSBuild` is written
///   only when the identity carries one; an existing value is left untouched otherwise.
/// * For `iphoneos`: ensures `UIRequiredDeviceCapabilities` includes `arm64`
///   ("Include this key for all 64-bit apps and embedded bundles, like extensions and
///   frameworks", https://developer.apple.com/documentation/bundleresources/information-property-list/uirequireddevicecapabilities).
///   Existing entries are kept; never removed.
/// * Applies `extra` last, so callers (icons, encryption flag, ...) win on conflict.
///
/// Never touches user keys such as MinimumOSVersion, CFBundleVersion, UIDeviceFamily.
/// Idempotent.
pub fn stamp_dict(
    dict: &mut Dict,
    id: &XcodeIdentity,
    extra: &[(String, PlistValue)],
) -> Result<()> {
    id.validate()?;
    if let Some(PlistValue::Array(plats)) = dict.get("CFBundleSupportedPlatforms") {
        if let Some(sim) = plats
            .iter()
            .filter_map(PlistValue::as_str)
            .find(|p| is_simulator_platform(p))
        {
            return Err(Error::Config(format!(
                "Info.plist declares CFBundleSupportedPlatforms '{sim}': this is a simulator build and cannot be published"
            )));
        }
    }
    if let Some(p) = dict.get_str("DTPlatformName") {
        if is_simulator_platform(p) {
            return Err(Error::Config(format!(
                "Info.plist has DTPlatformName '{p}': simulator builds cannot be published"
            )));
        }
    }
    if let Some(min) = dict.get("MinimumOSVersion") {
        let min = min
            .as_str()
            .ok_or_else(|| Error::Config("MinimumOSVersion must be a string".into()))?;
        match compare_versions(min, &id.platform_version) {
            None => return Err(Error::Config(format!("MinimumOSVersion '{min}' is not a version"))),
            Some(Ordering::Greater) => {
                return Err(Error::Config(format!(
                    "MinimumOSVersion {min} is newer than the SDK ({} {}); it cannot have been built with this SDK",
                    id.platform_name, id.platform_version
                )))
            }
            _ => {}
        }
    }

    for (k, v) in id.stamp_pairs() {
        dict.insert(k, v);
    }

    if id.platform_name == "iphoneos" {
        match dict.get_mut("UIRequiredDeviceCapabilities") {
            None => {
                dict.insert(
                    "UIRequiredDeviceCapabilities",
                    PlistValue::Array(vec!["arm64".into()]),
                );
            }
            Some(PlistValue::Array(caps)) => {
                if !caps.iter().any(|c| c.as_str() == Some("arm64")) {
                    caps.push("arm64".into());
                }
            }
            Some(PlistValue::Dict(caps)) => match caps.get("arm64") {
                Some(PlistValue::Bool(false)) => return Err(Error::Config(
                    "UIRequiredDeviceCapabilities marks arm64 as false; App Store builds are arm64"
                        .into(),
                )),
                Some(_) => {}
                None => {
                    caps.insert("arm64", true);
                }
            },
            Some(other) => {
                return Err(Error::Config(format!(
                    "UIRequiredDeviceCapabilities must be an array or dict, found {}",
                    other.kind()
                )))
            }
        }
    }

    for (k, v) in extra {
        dict.insert(k.clone(), v.clone());
    }
    Ok(())
}

/// Stamp an XML Info.plist string; returns the stamped XML. See [`stamp_dict`].
/// (Binary Info.plists: parse the bytes with [`plist::parse`] and use [`stamp_dict`],
/// or use [`stamp_info_plist_file`].)
pub fn stamp_info_plist(
    plist_xml: &str,
    id: &XcodeIdentity,
    extra: &[(String, PlistValue)],
) -> Result<String> {
    let mut root = plist::parse_xml(plist_xml)?;
    let dict = root
        .as_dict_mut()
        .ok_or_else(|| Error::Config("Info.plist root is not a dictionary".into()))?;
    stamp_dict(dict, id, extra)?;
    Ok(plist::to_xml(&root))
}

/// Stamp an Info.plist file in place (XML or binary input; XML output).
pub fn stamp_info_plist_file(
    path: &Path,
    id: &XcodeIdentity,
    extra: &[(String, PlistValue)],
) -> Result<()> {
    let mut root = plist::read_file(path)?;
    let dict = root
        .as_dict_mut()
        .ok_or_else(|| Error::Config(format!("{}: root is not a dictionary", path.display())))?;
    stamp_dict(dict, id, extra).map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
    std::fs::write(path, plist::to_xml(&root))?;
    Ok(())
}

/// Stamp the app's Info.plist (with `extra_for_app`) and every nested app-like
/// bundle Xcode would also have built and stamped: `PlugIns/*.appex`,
/// `Extensions/*.appex`, `AppClips/*.app` (without `extra`). `Watch/*.app` is skipped:
/// a watchOS bundle needs a watchOS identity, not this one.
/// Embedded `Frameworks/` are NOT re-stamped: prebuilt third-party frameworks carry
/// their vendor's own DT* stamps and rewriting them would misstate how they were built.
/// Returns the Info.plist paths that were stamped, app first.
pub fn stamp_bundle(
    app_dir: &Path,
    id: &XcodeIdentity,
    extra_for_app: &[(String, PlistValue)],
) -> Result<Vec<PathBuf>> {
    let main = app_dir.join("Info.plist");
    if !main.is_file() {
        return Err(Error::NotFound(format!(
            "{} (not an iOS .app bundle?)",
            main.display()
        )));
    }
    stamp_info_plist_file(&main, id, extra_for_app)?;
    let mut done = vec![main];
    for (sub, ext) in [
        ("PlugIns", "appex"),
        ("Extensions", "appex"),
        ("AppClips", "app"),
    ] {
        let dir = app_dir.join(sub);
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut nested: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == ext) && p.join("Info.plist").is_file())
            .collect();
        nested.sort();
        for b in nested {
            // Nested apps may have their own extensions.
            if ext == "app" {
                done.extend(stamp_bundle(&b, id, &[])?);
            } else {
                let ip = b.join("Info.plist");
                stamp_info_plist_file(&ip, id, &[])?;
                done.push(ip);
            }
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic fixtures with plausible values (NOT copied from Apple files).
    const XCODE_VERSION_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>BuildVersion</key>
	<string>9</string>
	<key>CFBundleShortVersionString</key>
	<string>26.1</string>
	<key>CFBundleVersion</key>
	<string>24000.1.1</string>
	<key>ProductBuildVersion</key>
	<string>17B100</string>
	<key>ProjectName</key>
	<string>IDEFrameworks</string>
</dict>
</plist>
"#;

    const SDK_SETTINGS_JSON: &str = r#"{
  "CanonicalName": "iphoneos26.1",
  "DisplayName": "iOS 26.1",
  "Version": "26.1",
  "MinimalDisplayName": "26.1",
  "DefaultDeploymentTarget": "26.1",
  "MaximumDeploymentTarget": "26.1.99",
  "IsBaseSDK": "YES",
  "DefaultProperties": {
    "PLATFORM_NAME": "iphoneos",
    "DEFAULT_COMPILER": "com.apple.compilers.llvm.clang.1_0",
    "IPHONEOS_DEPLOYMENT_TARGET": "26.1"
  },
  "SupportedTargets": { "iphoneos": { "Archs": ["arm64", "arm64e"] } }
}"#;

    const SYSTEM_VERSION_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>ProductBuildVersion</key>
	<string>23B80</string>
	<key>ProductName</key>
	<string>iPhone OS</string>
	<key>ProductVersion</key>
	<string>26.1</string>
</dict>
</plist>
"#;

    const APP_INFO_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleExecutable</key>
	<string>Demo</string>
	<key>CFBundleIdentifier</key>
	<string>com.example.demo</string>
	<key>CFBundleShortVersionString</key>
	<string>1.2.0</string>
	<key>CFBundleSupportedPlatforms</key>
	<array>
		<string>iPhoneOS</string>
	</array>
	<key>CFBundleVersion</key>
	<string>42</string>
	<key>LSRequiresIPhoneOS</key>
	<true/>
	<key>MinimumOSVersion</key>
	<string>17.0</string>
	<key>UIDeviceFamily</key>
	<array>
		<integer>1</integer>
		<integer>2</integer>
	</array>
	<key>UILaunchScreen</key>
	<dict/>
</dict>
</plist>
"#;

    fn make_sdk(dev: &Path, name: &str) -> PathBuf {
        let sdk = dev
            .join("Platforms/iPhoneOS.platform/Developer/SDKs")
            .join(name);
        std::fs::create_dir_all(sdk.join("System/Library/CoreServices")).unwrap();
        std::fs::write(sdk.join("SDKSettings.json"), SDK_SETTINGS_JSON).unwrap();
        std::fs::write(
            sdk.join("System/Library/CoreServices/SystemVersion.plist"),
            SYSTEM_VERSION_PLIST,
        )
        .unwrap();
        sdk
    }

    /// A fake "normal" xtool bundle: Developer/... + Xcode.app/Contents/version.plist.
    fn make_normal_bundle(root: &Path) -> PathBuf {
        let b = root.join("darwin.artifactbundle");
        make_sdk(&b.join("Developer"), "iPhoneOS26.1.sdk");
        std::fs::create_dir_all(b.join("Xcode.app/Contents")).unwrap();
        std::fs::write(
            b.join("Xcode.app/Contents/version.plist"),
            XCODE_VERSION_PLIST,
        )
        .unwrap();
        std::fs::write(
            b.join("darwin-sdk-version.txt"),
            "epoch=4,darwinTools=1.1.0,oam=1.4.1",
        )
        .unwrap();
        b
    }

    fn sample_identity() -> XcodeIdentity {
        let t = tempfile::tempdir().unwrap();
        identity_from_xcode(make_normal_bundle(t.path())).unwrap()
    }

    #[test]
    fn dt_xcode_matches_rules_apple_printf() {
        assert_eq!(dt_xcode("26.1").unwrap(), "2610");
        assert_eq!(dt_xcode("26.0.1").unwrap(), "2601");
        assert_eq!(dt_xcode("26").unwrap(), "2600");
        assert_eq!(dt_xcode("7.1.1").unwrap(), "0711");
        assert_eq!(dt_xcode("16.4").unwrap(), "1640");
        assert!(dt_xcode("26.1b2").is_err());
        assert!(dt_xcode("").is_err());
        assert!(dt_xcode("1.2.3.4").is_err());
    }

    #[test]
    fn versions_compare_numerically() {
        assert_eq!(compare_versions("17", "17.0.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("17.10", "17.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("15.4", "26.1"), Some(Ordering::Less));
        assert_eq!(compare_versions("x", "1"), None);
    }

    #[test]
    fn identity_from_normal_xtool_bundle() {
        let id = sample_identity();
        assert_eq!(id.xcode_version, "26.1");
        assert_eq!(id.xcode_build, "17B100");
        assert_eq!(id.dt_xcode, "2610");
        assert_eq!(id.sdk_name, "iphoneos26.1");
        assert_eq!(id.sdk_build, "23B80");
        assert_eq!(id.platform_name, "iphoneos");
        assert_eq!(id.platform_version, "26.1");
        assert_eq!(id.platform_build, "23B80");
        assert_eq!(id.compiler, "com.apple.compilers.llvm.clang.1_0");
        assert_eq!(id.build_machine_os_build, None);
        assert_eq!(id.max_deployment_target.as_deref(), Some("26.1.99"));
        assert!(id.upload_requirement_problems().is_empty());
    }

    #[test]
    fn identity_from_xcode_app_and_from_sdk_dir() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("Xcode.app");
        let sdk = make_sdk(&app.join("Contents/Developer"), "iPhoneOS26.1.sdk");
        std::fs::write(app.join("Contents/version.plist"), XCODE_VERSION_PLIST).unwrap();
        let a = identity_from_xcode(&app).unwrap();
        let b = identity_from_xcode(&sdk).unwrap();
        let c = identity_from_xcode(app.join("Contents")).unwrap();
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_eq!(a.sdk_path.as_deref(), Some(sdk.as_path()));
    }

    #[test]
    fn picks_highest_versioned_sdk() {
        let t = tempfile::tempdir().unwrap();
        let dev = t.path().join("Developer");
        make_sdk(&dev, "iPhoneOS26.0.sdk");
        let want = make_sdk(&dev, "iPhoneOS26.10.sdk");
        make_sdk(&dev, "iPhoneOS26.2.sdk");
        std::fs::create_dir_all(dev.join("Platforms/iPhoneOS.platform/Developer/SDKs/README"))
            .unwrap();
        assert_eq!(find_iphoneos_sdk(&dev).unwrap(), want);
    }

    #[test]
    fn slim_bundle_needs_sidecar_then_uses_it() {
        let t = tempfile::tempdir().unwrap();
        let b = t.path().join("darwin.artifactbundle");
        let sdk = make_sdk(&b.join("Developer"), "iPhoneOS26.1.sdk");
        let err = identity_from_xcode(&b).unwrap_err().to_string();
        assert!(
            err.contains("--slim") && err.contains(IDENTITY_SIDECAR),
            "{err}"
        );

        let id = identity_from_parts("26.1", "17B100", &sdk).unwrap();
        write_identity_sidecar(&b, &id).unwrap();
        let back = identity_from_xcode(&b).unwrap();
        assert_eq!(back, id);

        // Direct JSON path also works.
        let j = identity_from_xcode(b.join(IDENTITY_SIDECAR)).unwrap();
        assert_eq!(j.sdk_build, "23B80");
        assert_eq!(j.sdk_path, None);
    }

    #[test]
    fn search_does_not_escape_the_bundle() {
        // A decoy Xcode two levels above a slim bundle must not be used.
        let t = tempfile::tempdir().unwrap();
        let decoy = t.path().join("Xcode.app/Contents");
        std::fs::create_dir_all(&decoy).unwrap();
        std::fs::write(
            decoy.join("version.plist"),
            XCODE_VERSION_PLIST.replace("26.1", "26.4"),
        )
        .unwrap();
        std::fs::write(t.path().join(IDENTITY_SIDECAR), "{}").unwrap();
        let b = t.path().join("home/darwin.artifactbundle");
        let sdk = make_sdk(&b.join("Developer"), "iPhoneOS26.1.sdk");
        for input in [b.clone(), sdk.clone(), b.join("Developer")] {
            let err = identity_from_xcode(&input).unwrap_err().to_string();
            assert!(err.contains("--slim"), "{input:?}: {err}");
        }
        assert_eq!(xcode_root(&sdk), b);
        assert_eq!(xcode_root(&b.join("Developer")), b);
        assert_eq!(xcode_root(&b), b);
    }

    #[test]
    fn stale_sidecar_is_rejected() {
        let t = tempfile::tempdir().unwrap();
        let b = t.path().join("darwin.artifactbundle");
        make_sdk(&b.join("Developer"), "iPhoneOS26.1.sdk");
        let mut id = sample_identity();
        id.sdk_build = "23A99".into();
        id.platform_build = "23A99".into();
        std::fs::write(b.join(IDENTITY_SIDECAR), id.to_json()).unwrap();
        let err = identity_from_xcode(&b).unwrap_err().to_string();
        assert!(err.contains("re-record"), "{err}");
    }

    #[test]
    fn missing_keys_fail_loudly_with_found_keys() {
        let t = tempfile::tempdir().unwrap();
        let b = make_normal_bundle(t.path());
        std::fs::write(
            b.join("Xcode.app/Contents/version.plist"),
            "<plist><dict><key>CFBundleShortVersionString</key><string>26.1</string></dict></plist>",
        )
        .unwrap();
        let err = identity_from_xcode(&b).unwrap_err().to_string();
        assert!(
            err.contains("ProductBuildVersion")
                && err.contains("keys found: CFBundleShortVersionString"),
            "{err}"
        );

        let sdk = find_iphoneos_sdk(&b.join("Developer")).unwrap();
        std::fs::write(
            sdk.join("SDKSettings.json"),
            r#"{"CanonicalName":"iphoneos26.1","Version":"26.1"}"#,
        )
        .unwrap();
        let err = read_sdk(&sdk).unwrap_err().to_string();
        assert!(err.contains("DEFAULT_COMPILER"), "{err}");
    }

    #[test]
    fn sdk_settings_plist_fallback() {
        let t = tempfile::tempdir().unwrap();
        let sdk = make_sdk(&t.path().join("Developer"), "iPhoneOS26.1.sdk");
        std::fs::remove_file(sdk.join("SDKSettings.json")).unwrap();
        let mut props = Dict::new();
        props.insert("DEFAULT_COMPILER", "com.apple.compilers.llvm.clang.1_0");
        let mut d = Dict::new();
        d.insert("CanonicalName", "iphoneos26.1");
        d.insert("Version", "26.1");
        d.insert("DefaultProperties", props);
        std::fs::write(sdk.join("SDKSettings.plist"), plist::to_xml(&d.into())).unwrap();
        let info = read_sdk(&sdk).unwrap();
        // PLATFORM_NAME absent: derived from CanonicalName minus Version.
        assert_eq!(info.platform_name, "iphoneos");
        assert_eq!(info.build, "23B80");
    }

    #[test]
    fn xip_and_missing_paths_error() {
        let t = tempfile::tempdir().unwrap();
        let xip = t.path().join("Xcode_26.1.xip");
        std::fs::write(&xip, b"xar!").unwrap();
        assert!(identity_from_xcode(&xip)
            .unwrap_err()
            .to_string()
            .contains("xtool sdk install"));
        assert!(identity_from_xcode(t.path().join("nope")).is_err());
        assert!(identity_from_xcode(t.path()).is_err());
    }

    #[test]
    fn simulator_sdk_identity_rejected() {
        let mut id = sample_identity();
        id.platform_name = "iphonesimulator".into();
        id.sdk_name = "iphonesimulator26.1".into();
        assert!(id.validate().is_err());
    }

    #[test]
    fn old_toolchain_flagged() {
        let t = tempfile::tempdir().unwrap();
        let b = make_normal_bundle(t.path());
        let sdk = find_iphoneos_sdk(&b.join("Developer")).unwrap();
        std::fs::write(
            sdk.join("SDKSettings.json"),
            SDK_SETTINGS_JSON.replace("26.1", "18.5"),
        )
        .unwrap();
        let id = identity_from_parts("16.4", "16F6", &sdk).unwrap();
        let p = id.upload_requirement_problems();
        assert_eq!(p.len(), 2, "{p:?}");
    }

    #[test]
    fn json_round_trip() {
        let id = sample_identity()
            .with_build_machine_os_build("25B78")
            .unwrap();
        let mut back = XcodeIdentity::from_json(&id.to_json()).unwrap();
        back.sdk_path = id.sdk_path.clone();
        assert_eq!(back, id);
        assert!(sample_identity()
            .with_build_machine_os_build("bad value")
            .is_err());
        assert!(XcodeIdentity::from_json(r#"{"xcode_version":"26.1"}"#).is_err());
        // Tampered DTXcode is caught.
        let tampered = id.to_json().replace("\"2610\"", "\"2620\"");
        assert!(XcodeIdentity::from_json(&tampered).is_err());
    }

    #[test]
    fn stamps_exact_keys_preserving_order() {
        let id = sample_identity();
        let out = stamp_info_plist(APP_INFO_PLIST, &id, &[]).unwrap();
        let v = plist::parse_xml(&out).unwrap();
        let d = v.as_dict().unwrap();
        for (k, want) in [
            ("DTCompiler", "com.apple.compilers.llvm.clang.1_0"),
            ("DTPlatformBuild", "23B80"),
            ("DTPlatformName", "iphoneos"),
            ("DTPlatformVersion", "26.1"),
            ("DTSDKBuild", "23B80"),
            ("DTSDKName", "iphoneos26.1"),
            ("DTXcode", "2610"),
            ("DTXcodeBuild", "17B100"),
        ] {
            assert_eq!(d.get_str(k), Some(want), "{k}");
        }
        assert!(!d.contains_key("BuildMachineOSBuild"));
        // Original keys keep their order and values; CFBundleSupportedPlatforms stays in place.
        let keys: Vec<_> = d.keys().collect();
        assert_eq!(
            &keys[..10],
            [
                "CFBundleDevelopmentRegion",
                "CFBundleExecutable",
                "CFBundleIdentifier",
                "CFBundleShortVersionString",
                "CFBundleSupportedPlatforms",
                "CFBundleVersion",
                "LSRequiresIPhoneOS",
                "MinimumOSVersion",
                "UIDeviceFamily",
                "UILaunchScreen",
            ]
        );
        assert_eq!(d.get_str("MinimumOSVersion"), Some("17.0"));
        assert_eq!(d.get_str("CFBundleVersion"), Some("42"));
        let caps = d
            .get("UIRequiredDeviceCapabilities")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(caps, &vec![PlistValue::from("arm64")]);
        let plats = d
            .get("CFBundleSupportedPlatforms")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(plats, &vec![PlistValue::from("iPhoneOS")]);
    }

    #[test]
    fn stamping_is_idempotent_and_extra_wins() {
        let id = sample_identity();
        let mut icons = Dict::new();
        let mut primary = Dict::new();
        primary.insert("CFBundleIconName", "AppIcon");
        primary.insert(
            "CFBundleIconFiles",
            PlistValue::Array(vec!["AppIcon60x60".into()]),
        );
        icons.insert("CFBundlePrimaryIcon", primary);
        let extra = vec![
            ("CFBundleIconName".to_string(), PlistValue::from("AppIcon")),
            ("CFBundleIcons".to_string(), PlistValue::Dict(icons)),
            (
                "ITSAppUsesNonExemptEncryption".to_string(),
                PlistValue::Bool(false),
            ),
            ("DTXcodeBuild".to_string(), PlistValue::from("17B100")),
        ];
        let once = stamp_info_plist(APP_INFO_PLIST, &id, &extra).unwrap();
        let twice = stamp_info_plist(&once, &id, &extra).unwrap();
        assert_eq!(once, twice);
        let d = plist::parse_xml(&once).unwrap();
        let d = d.as_dict().unwrap();
        assert_eq!(d.get_str("CFBundleIconName"), Some("AppIcon"));
        assert_eq!(
            d.get("ITSAppUsesNonExemptEncryption").unwrap().as_bool(),
            Some(false)
        );
        // Override really wins.
        let out =
            stamp_info_plist(APP_INFO_PLIST, &id, &[("DTCompiler".into(), "x".into())]).unwrap();
        assert!(out.contains("<string>x</string>"));
    }

    #[test]
    fn existing_stale_stamps_are_overwritten() {
        let id = sample_identity()
            .with_build_machine_os_build("25B78")
            .unwrap();
        let stale = APP_INFO_PLIST.replace(
            "<key>CFBundleVersion</key>",
            "<key>DTXcode</key><string>1640</string><key>DTSDKName</key><string>iphoneos18.5</string><key>CFBundleVersion</key>",
        );
        let out = stamp_info_plist(&stale, &id, &[]).unwrap();
        let v = plist::parse_xml(&out).unwrap();
        let d = v.as_dict().unwrap();
        assert_eq!(d.get_str("DTXcode"), Some("2610"));
        assert_eq!(d.get_str("DTSDKName"), Some("iphoneos26.1"));
        assert_eq!(d.get_str("BuildMachineOSBuild"), Some("25B78"));
        // DTXcode stays where it was (before CFBundleVersion).
        let keys: Vec<_> = d.keys().collect();
        let pos = |k: &str| keys.iter().position(|x| *x == k).unwrap();
        assert!(pos("DTXcode") < pos("CFBundleVersion"));
    }

    #[test]
    fn refuses_simulator_and_future_min_os() {
        let id = sample_identity();
        let sim = APP_INFO_PLIST.replace(
            "<string>iPhoneOS</string>",
            "<string>iPhoneSimulator</string>",
        );
        assert!(stamp_info_plist(&sim, &id, &[])
            .unwrap_err()
            .to_string()
            .contains("simulator"));
        let future = APP_INFO_PLIST.replace("<string>17.0</string>", "<string>27.0</string>");
        assert!(stamp_info_plist(&future, &id, &[])
            .unwrap_err()
            .to_string()
            .contains("newer than the SDK"));
        assert!(stamp_info_plist("<plist><array/></plist>", &id, &[]).is_err());
    }

    #[test]
    fn device_capabilities_variants() {
        let id = sample_identity();
        let arr = APP_INFO_PLIST.replace(
            "<key>UILaunchScreen</key>",
            "<key>UIRequiredDeviceCapabilities</key><array><string>metal</string></array><key>UILaunchScreen</key>",
        );
        let out = stamp_info_plist(&arr, &id, &[]).unwrap();
        let v = plist::parse_xml(&out).unwrap();
        let caps = v
            .as_dict()
            .unwrap()
            .get("UIRequiredDeviceCapabilities")
            .unwrap()
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(
            caps,
            vec![PlistValue::from("metal"), PlistValue::from("arm64")]
        );

        let dict_false = APP_INFO_PLIST.replace(
            "<key>UILaunchScreen</key>",
            "<key>UIRequiredDeviceCapabilities</key><dict><key>arm64</key><false/></dict><key>UILaunchScreen</key>",
        );
        assert!(stamp_info_plist(&dict_false, &id, &[]).is_err());
    }

    #[test]
    fn stamps_app_and_extensions_not_frameworks() {
        let id = sample_identity();
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("Demo.app");
        let ext = app.join("PlugIns/Widget.appex");
        let fw = app.join("Frameworks/Vendor.framework");
        for d in [&app, &ext, &fw] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("Info.plist"), APP_INFO_PLIST).unwrap();
        }
        let extra = vec![("CFBundleIconName".to_string(), PlistValue::from("AppIcon"))];
        let done = stamp_bundle(&app, &id, &extra).unwrap();
        assert_eq!(done, vec![app.join("Info.plist"), ext.join("Info.plist")]);
        let app_d = plist::read_file(&app.join("Info.plist")).unwrap();
        let ext_d = plist::read_file(&ext.join("Info.plist")).unwrap();
        assert_eq!(
            app_d.as_dict().unwrap().get_str("CFBundleIconName"),
            Some("AppIcon")
        );
        assert_eq!(ext_d.as_dict().unwrap().get_str("CFBundleIconName"), None);
        assert_eq!(ext_d.as_dict().unwrap().get_str("DTXcode"), Some("2610"));
        assert!(ext_d
            .as_dict()
            .unwrap()
            .contains_key("UIRequiredDeviceCapabilities"));
        assert_eq!(
            std::fs::read_to_string(fw.join("Info.plist")).unwrap(),
            APP_INFO_PLIST
        );
    }

    #[test]
    fn xtool_bundle_location() {
        let home = Path::new("/home/u");
        assert_eq!(
            xtool_sdk_bundle_path(Some("/cfg"), home),
            PathBuf::from("/cfg/swiftpm/swift-sdks/darwin.artifactbundle")
        );
        assert_eq!(
            xtool_sdk_bundle_path(None, home),
            PathBuf::from("/home/u/.swiftpm/swift-sdks/darwin.artifactbundle")
        );
        // Relative XDG_CONFIG_HOME is ignored (xtool rejects it).
        assert_eq!(
            xtool_sdk_bundle_path(Some("rel"), home),
            home.join(".swiftpm/swift-sdks/darwin.artifactbundle")
        );
    }
}
