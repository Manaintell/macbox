//! Turn a device-built iOS `.app` into an App Store-signed `.ipa`.
//!
//! Pipeline ([`package_with`]), in this order. Everything that changes the bundle happens
//! before signing, and nothing touches it afterwards:
//!
//! 1. Validate the inputs. The profile must be an App Store profile, unexpired, and match the
//!    bundle ID. The p12 and its password env var must exist.
//! 2. Refuse test builds and anything without arm64 iOS-device slices ([`scan_binaries`]):
//!    - the [`TEST_BUILD_INFO_KEY`] Info.plist key or a [`TEST_BUILD_SECTION`] section;
//!    - a Mach-O that is not arm64, or whose `LC_BUILD_VERSION` platform is not
//!      `PLATFORM_IOS` (simulator, or macOS / Darling output from `runtime/scripts/mac-cc`);
//!    - bitcode, or an encrypted binary.
//! 3. Copy the bundle into a staging `Payload/` (the input is never modified).
//! 4. Add the app icon, as `Assets.car` plus loose PNGs. It is built by [`crate::car`], or a
//!    precompiled `Assets.car` from the user's own actool is copied
//!    (docs/research/publish-car-format.md recommendations 1 and 4).
//! 5. Stamp Info.plist with Xcode's DT* keys ([`crate::plist_stamp`]) on the app and on each
//!    `.appex`.
//! 6. Copy `embedded.mobileprovision` into every signed bundle. rcodesign does not do this:
//!    there is no `mobileprovision` handling anywhere in apple-codesign/src.
//! 7. Derive entitlements from the profile ([`distribution_entitlements`]). `get-task-allow`
//!    is false, and `beta-reports-active` is set iff the profile has it.
//! 8. Sign with `rcodesign` once on the `.app`. rcodesign signs nested bundles first by itself
//!    (apple-codesign/src/bundle_signing.rs:184-221). Each `.appex` gets a scoped `-e`,
//!    because rcodesign does not pass entitlements down to nested bundles (see
//!    [`macbox_build::argv::SignArgs::scoped_entitlements`]). `--team-name` is the profile's
//!    team, and `--timestamp-url none` keeps signing offline (see
//!    [`PackageOptions::timestamp_url`]).
//! 9. Zip `Payload/` (plus `SwiftSupport/iphoneos/` when needed) into the `.ipa` with
//!    [`zipfile`].
//!
//! Code signature flags: the publish contract asked for `--code-signature-flags none`. rcodesign
//! has no `none` value; only host, hard, kill, expires, library, runtime and linker-signed are
//! accepted (apple-codesign/src/code_directory.rs:53-66). We pass no flag. rcodesign keeps
//! existing flags (signing_settings.rs:1044-1055). When it signs with a certificate it removes
//! `adhoc` and `linker-signed` itself (macho_signing.rs:480-492), so an iOS app signed for
//! distribution ends up with no flags. That matches Xcode, which does not set the hardened
//! runtime on iOS.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Cursor, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use macbox_build::argv::{rcodesign_sign_args, SignArgs};
use macbox_core::{Error, Result};

/// Info.plist key that marks a bundle as a macbox *test* build, which must never be published.
///
/// Builders that produce binaries Apple would never accept must set this key to `true`. The
/// spec (runtime/sdk/README.md) is `MacboxTestBuild = true`; detection fails closed, so the
/// key's presence with any value counts. Every `Info.plist` in the bundle is checked, at any
/// depth (nested `.appex`, frameworks, and the macOS `Contents/Info.plist` that
/// `runtime/scripts/mac-bundle` writes). That covers the Darling runner
/// (`crates/macbox-darling`), `runtime/scripts/mac-cc` (clean-room headers, no Apple SDK) and
/// any simulator or test harness bundle. [`package_with`] and
/// [`crate::preflight::preflight`] refuse such bundles.
pub const TEST_BUILD_INFO_KEY: &str = "MacboxTestBuild";

/// Mach-O section name that marks a *binary* as a macbox test build.
///
/// The marker spec (runtime/sdk/README.md "Test-build marker") puts it at segment `__TEXT`,
/// section `__macbox_test`, holding exactly [`TEST_BUILD_MARKER_BYTES`]; every
/// `runtime/scripts/mac-cc` link adds it with
/// `-Wl,-sectcreate,__TEXT,__macbox_test,runtime/sdk/share/macbox_test_build.txt`.
/// Detection fails closed: a section with this name in *any* segment, with any contents,
/// counts, and so does the marker byte string anywhere in a Mach-O file
/// ([`BinaryReport::test_marker_bytes`]). mac-cc output is also caught by its platform: it
/// targets macOS (`LC_BUILD_VERSION` platform 1), not `PLATFORM_IOS` (2).
pub const TEST_BUILD_SECTION: &str = "__macbox_test";

/// The exact contents of the [`TEST_BUILD_SECTION`] section (21 bytes,
/// runtime/sdk/share/macbox_test_build.txt).
pub const TEST_BUILD_MARKER_BYTES: &[u8] = b"MacboxTestBuild=true\n";

/// Timeout for one `rcodesign sign` of a whole bundle.
pub const SIGN_TIMEOUT: Duration = Duration::from_secs(15 * 60);

// Mach-O constants. Source: MacOSX SDK usr/include/mach-o/loader.h, fat.h and
// mach/machine.h on this host (Command Line Tools MacOSX26.5.sdk / 27.0.sdk). Line numbers:
// loader.h:92,119,123,125,279-341,1325-1331; fat.h:54,77; machine.h:87,104,110-111,344.
const MH_MAGIC: u32 = 0xfeed_face;
const MH_MAGIC_64: u32 = 0xfeed_facf;
const FAT_MAGIC: u32 = 0xcafe_babe;
const FAT_MAGIC_64: u32 = 0xcafe_babf;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const LC_LOAD_DYLIB: u32 = 0xc;
const LC_LOAD_WEAK_DYLIB: u32 = 0x18 | 0x8000_0000;
const LC_REEXPORT_DYLIB: u32 = 0x1f | 0x8000_0000;
const LC_VERSION_MIN_IPHONEOS: u32 = 0x25;
const LC_ENCRYPTION_INFO_64: u32 = 0x2c;
const LC_BUILD_VERSION: u32 = 0x32;
/// `CPU_TYPE_ARM | CPU_ARCH_ABI64`.
pub const CPU_TYPE_ARM64: u32 = 0x0100_000c;
const CPU_TYPE_X86_64: u32 = 0x0100_0007;
const CPU_TYPE_X86: u32 = 7;
const CPU_TYPE_ARM: u32 = 12;
const CPU_SUBTYPE_ARM64E: u32 = 2;
/// `PLATFORM_MACOS` (loader.h:1325).
pub const PLATFORM_MACOS: u32 = 1;
/// `PLATFORM_IOS` (loader.h:1326).
pub const PLATFORM_IOS: u32 = 2;
/// `PLATFORM_IOSSIMULATOR` (loader.h:1331).
pub const PLATFORM_IOSSIMULATOR: u32 = 7;
/// `MH_EXECUTE` (loader.h:119).
pub const MH_EXECUTE: u32 = 0x2;

// Code-signature blob constants (apple-codesign/src/embedded_signature.rs:93-118,266-311;
// CodeDirectory layout in code_directory.rs:241-285).
const CSMAGIC_EMBEDDED_SIGNATURE: u32 = 0xfade_0cc0;
const CSMAGIC_CODEDIRECTORY: u32 = 0xfade_0c02;
const CSMAGIC_EMBEDDED_ENTITLEMENTS: u32 = 0xfade_7171;
const CSMAGIC_BLOBWRAPPER: u32 = 0xfade_0b01;
const CSMAGIC_REQUIREMENT: u32 = 0xfade_0c00;
const CSMAGIC_REQUIREMENTS: u32 = 0xfade_0c01;
const CSSLOT_CODEDIRECTORY: u32 = 0;
const CSSLOT_REQUIREMENTS: u32 = 2;
/// Requirement type of the designated requirement (code_requirement.rs:59-98).
const REQUIREMENT_TYPE_DESIGNATED: u32 = 3;
const CSSLOT_ENTITLEMENTS: u32 = 5;
const CSSLOT_SIGNATURESLOT: u32 = 0x10000;
const CS_SUPPORTSTEAMID: u32 = 0x20200;
/// CodeDirectory flag for ad-hoc signatures (xnu osfmk/kern/cs_blobs.h `CS_ADHOC 0x00000002`).
const CS_ADHOC: u32 = 0x2;

// ---------------------------------------------------------------------------------------------
// Distribution identity and provisioning profiles
// ---------------------------------------------------------------------------------------------

/// The signing material for an App Store build. Secrets are never stored here: the p12
/// password is read from the environment variable named by `p12_password_env` at sign time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistributionIdentity {
    /// "Apple Distribution" certificate + private key (`.p12`).
    pub p12_path: PathBuf,
    /// Name of the environment variable holding the p12 password.
    pub p12_password_env: String,
    /// App Store provisioning profile (`.mobileprovision`) for the app's bundle ID.
    pub provisioning_profile: PathBuf,
}

/// What kind of profile a `.mobileprovision` is, derived from the keys Apple puts in it.
///
/// App Store profiles have no `ProvisionedDevices` and `get-task-allow` false. Development
/// and ad hoc profiles list devices. Enterprise profiles set `ProvisionsAllDevices`. Only App
/// Store profiles contain `beta-reports-active`
/// (https://developer.apple.com/library/archive/qa/qa1830/_index.html). The same heuristics
/// appear in xtool PR #327 IPAInspector.swift `checkProfile`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileKind {
    AppStore,
    AdHoc,
    Development,
    Enterprise,
}

/// A parsed provisioning profile.
#[derive(Debug, Clone)]
pub struct ProvisioningProfile {
    pub name: Option<String>,
    pub uuid: Option<String>,
    /// `TeamIdentifier` (an array, normally of one team ID).
    pub team_identifier: Vec<String>,
    pub team_name: Option<String>,
    /// `ApplicationIdentifierPrefix` (normally `[team ID]`).
    pub app_id_prefix: Vec<String>,
    /// `Platform` (e.g. `["iOS", "xrOS", "visionOS"]`).
    pub platforms: Vec<String>,
    pub entitlements: plist::Dictionary,
    pub expiration_date: Option<SystemTime>,
    pub creation_date: Option<SystemTime>,
    pub provisioned_devices: Option<Vec<String>>,
    pub provisions_all_devices: bool,
    /// `DeveloperCertificates`: DER of each certificate allowed to sign with this profile.
    pub developer_certificates: Vec<Vec<u8>>,
    /// The raw `.mobileprovision` bytes (CMS envelope), copied verbatim into the bundle.
    pub raw: Vec<u8>,
}

/// Find the embedded XML plist inside a `.mobileprovision`.
///
/// A `.mobileprovision` is a CMS (PKCS#7) SignedData envelope with the plist as its
/// *unencrypted* content, so the XML is a contiguous byte run from `<?xml` to the first
/// `</plist>` after it. The signature itself is not verified here. App Store Connect verifies
/// it, and we copy the file byte-for-byte. Same method: xtool PR #327 IPAInspector.swift
/// `profilePlist(from:)`.
pub fn extract_profile_plist(data: &[u8]) -> Option<&[u8]> {
    let start = find(data, b"<?xml")?;
    let end_rel = find(&data[start..], b"</plist>")?;
    Some(&data[start..start + end_rel + b"</plist>".len()])
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

impl ProvisioningProfile {
    /// Parse the bytes of a `.mobileprovision`.
    ///
    /// # Errors
    ///
    /// [`Error::Config`] when no embedded plist is found or it is not a dictionary.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let xml = extract_profile_plist(data).ok_or_else(|| {
            Error::Config(
                "provisioning profile has no embedded XML plist (<?xml ... </plist>)".into(),
            )
        })?;
        let v = plist::Value::from_reader(Cursor::new(xml))
            .map_err(|e| Error::Config(format!("provisioning profile plist is invalid: {e}")))?;
        let d = v.into_dictionary().ok_or_else(|| {
            Error::Config("provisioning profile plist is not a dictionary".into())
        })?;
        let strings = |k: &str| -> Vec<String> {
            d.get(k)
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_string().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        let string = |k: &str| d.get(k).and_then(|v| v.as_string()).map(str::to_owned);
        let date = |k: &str| d.get(k).and_then(|v| v.as_date()).map(SystemTime::from);
        Ok(Self {
            name: string("Name"),
            uuid: string("UUID"),
            team_identifier: strings("TeamIdentifier"),
            team_name: string("TeamName"),
            app_id_prefix: strings("ApplicationIdentifierPrefix"),
            platforms: strings("Platform"),
            entitlements: d
                .get("Entitlements")
                .and_then(|v| v.as_dictionary())
                .cloned()
                .unwrap_or_default(),
            expiration_date: date("ExpirationDate"),
            creation_date: date("CreationDate"),
            provisioned_devices: d
                .get("ProvisionedDevices")
                .map(|_| strings("ProvisionedDevices")),
            provisions_all_devices: d
                .get("ProvisionsAllDevices")
                .and_then(|v| v.as_boolean())
                .unwrap_or(false),
            developer_certificates: d
                .get("DeveloperCertificates")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_data().map(<[u8]>::to_vec))
                        .collect()
                })
                .unwrap_or_default(),
            raw: data.to_vec(),
        })
    }

    /// Read and parse a `.mobileprovision` file.
    ///
    /// # Errors
    ///
    /// I/O errors, or [`Error::Config`] as for [`ProvisioningProfile::parse`].
    pub fn from_file(path: &Path) -> Result<Self> {
        let data = std::fs::read(path).map_err(|e| {
            Error::Config(format!(
                "cannot read provisioning profile {}: {e}",
                path.display()
            ))
        })?;
        Self::parse(&data)
    }

    pub fn kind(&self) -> ProfileKind {
        if self.provisions_all_devices {
            ProfileKind::Enterprise
        } else if self.provisioned_devices.is_some() {
            if self.get_task_allow() {
                ProfileKind::Development
            } else {
                ProfileKind::AdHoc
            }
        } else if self.get_task_allow() {
            ProfileKind::Development
        } else {
            ProfileKind::AppStore
        }
    }

    pub fn get_task_allow(&self) -> bool {
        self.entitlements
            .get("get-task-allow")
            .and_then(|v| v.as_boolean())
            == Some(true)
    }

    pub fn beta_reports_active(&self) -> bool {
        self.entitlements
            .get("beta-reports-active")
            .and_then(|v| v.as_boolean())
            == Some(true)
    }

    /// The profile's `application-identifier` entitlement, e.g. `ABCDE12345.com.example.app`
    /// or a wildcard `ABCDE12345.*`.
    pub fn application_identifier(&self) -> Option<&str> {
        self.entitlements
            .get("application-identifier")
            .and_then(|v| v.as_string())
    }

    /// The team ID: `com.apple.developer.team-identifier`, else the first `TeamIdentifier`.
    pub fn team_id(&self) -> Option<&str> {
        self.entitlements
            .get("com.apple.developer.team-identifier")
            .and_then(|v| v.as_string())
            .or_else(|| self.team_identifier.first().map(String::as_str))
    }

    /// The application-identifier prefix (the part before the first `.`).
    pub fn app_id_prefix(&self) -> Option<&str> {
        self.application_identifier()
            .and_then(|a| a.split_once('.').map(|(p, _)| p))
            .or_else(|| self.app_id_prefix.first().map(String::as_str))
    }

    /// Does this profile cover `bundle_id`? Handles explicit and wildcard (`TEAM.*`,
    /// `TEAM.com.example.*`) App IDs.
    pub fn matches_bundle_id(&self, bundle_id: &str) -> bool {
        let Some(app_id) = self.application_identifier() else {
            return false;
        };
        let Some((_, ident)) = app_id.split_once('.') else {
            return false;
        };
        wildcard_match(ident, bundle_id)
    }

    pub fn is_expired_at(&self, now: SystemTime) -> bool {
        self.expiration_date.is_some_and(|e| e <= now)
    }
}

/// `pattern` is a literal or ends in `*` (prefix match), as in App IDs and entitlement values.
fn wildcard_match(pattern: &str, value: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => value.starts_with(prefix),
        None => pattern == value,
    }
}

/// Entitlements whose value names an environment (development / production). Xcode writes
/// the development value into the project's `.entitlements` file and signs with the value of
/// the profile in use: "Xcode sets the value of the entitlement based on your app's current
/// provisioning profile ... if you're using a development provisioning profile, Xcode sets the
/// value to `development`. Production provisioning profile and ... use `production`"
/// (https://developer.apple.com/documentation/bundleresources/entitlements/aps-environment).
/// The iCloud key is "the development or production environment to use for the iCloud
/// containers"
/// (https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.icloud-container-environment);
/// `xcodebuild -exportArchive` picks it with the `iCloudContainerEnvironment` export option,
/// which App Store exports set to Production.
pub const ENVIRONMENT_ENTITLEMENTS: [&str; 3] = [
    "aps-environment",
    "com.apple.developer.aps-environment",
    "com.apple.developer.icloud-container-environment",
];

/// The value to sign an [`ENVIRONMENT_ENTITLEMENTS`] key with: the distribution profile's own
/// value (as Xcode's App Store export does), whatever environment the project file names.
/// A profile string is used as is; from a profile array the production value is chosen.
fn environment_value(key: &str, have: &plist::Value, want: &plist::Value) -> Result<plist::Value> {
    let Some(w) = want.as_string() else {
        return Err(Error::Config(format!(
            "entitlement {key}: requested value {want:?} is not a string"
        )));
    };
    let chosen = match have {
        plist::Value::String(h) => h.clone(),
        plist::Value::Array(a) => {
            let vals: Vec<&str> = a.iter().filter_map(plist::Value::as_string).collect();
            match vals.iter().find(|v| v.eq_ignore_ascii_case("production")) {
                Some(v) => (*v).to_owned(),
                None if vals.len() == 1 => vals[0].to_owned(),
                None => {
                    return Err(Error::Config(format!(
                        "entitlement {key}: the profile allows {vals:?}, none of them production"
                    )))
                }
            }
        }
        other => {
            return Err(Error::Config(format!(
                "entitlement {key}: unexpected profile value {other:?}"
            )))
        }
    };
    if !w.eq_ignore_ascii_case(&chosen) {
        tracing::info!(
            entitlement = key,
            requested = w,
            signed = %chosen,
            "using the distribution profile's environment, as Xcode's App Store export does"
        );
    }
    Ok(plist::Value::String(chosen))
}

/// Entitlements to sign a bundle with for App Store distribution.
///
/// The result is minimal and Xcode-like:
/// - `application-identifier = <prefix>.<bundle_id>`, with a wildcard App ID resolved;
/// - `com.apple.developer.team-identifier`;
/// - `get-task-allow = false`;
/// - `beta-reports-active = true` iff the profile has it ("must be in both or neither or the
///   upload will get rejected by Apple", rules_apple tools/plisttool/plisttool.py:1266);
/// - each `requested` entitlement (from the user's project, e.g. `aps-environment`), checked
///   against the profile in the style of rules_apple plisttool.py:1186-1310:
///   - an array must be a subset of the profile's array (wildcards allowed);
///   - a string must match the profile's value (wildcards allowed);
///   - any other value must equal the profile's value;
///   - except [`ENVIRONMENT_ENTITLEMENTS`] (`aps-environment`, ...), which are signed with the
///     profile's value, so an Xcode project file saying `development` works.
///
/// Profile entitlements that were not requested are NOT copied. Profiles carry wildcard
/// placeholders (e.g. `associated-domains = "*"`), and signing with those would be invalid.
///
/// # Errors
///
/// [`Error::Config`] when the profile does not cover `bundle_id`, has no team, or a requested
/// entitlement is not granted by the profile.
pub fn distribution_entitlements(
    profile: &ProvisioningProfile,
    bundle_id: &str,
    requested: Option<&plist::Dictionary>,
) -> Result<plist::Dictionary> {
    let team = profile
        .team_id()
        .ok_or_else(|| Error::Config("provisioning profile has no TeamIdentifier".into()))?
        .to_owned();
    let prefix = profile.app_id_prefix().unwrap_or(&team).to_owned();
    if !profile.matches_bundle_id(bundle_id) {
        return Err(Error::Config(format!(
            "provisioning profile application-identifier {:?} does not cover bundle ID {bundle_id}",
            profile.application_identifier().unwrap_or("<none>")
        )));
    }
    let app_id = format!("{prefix}.{bundle_id}");
    let mut out = plist::Dictionary::new();
    out.insert("application-identifier".into(), app_id.clone().into());
    out.insert(
        "com.apple.developer.team-identifier".into(),
        team.clone().into(),
    );
    out.insert("get-task-allow".into(), false.into());
    if profile.beta_reports_active() {
        out.insert("beta-reports-active".into(), true.into());
    }
    let Some(requested) = requested else {
        return Ok(out);
    };
    for (key, want) in requested {
        match key.as_str() {
            "get-task-allow" | "beta-reports-active" => continue, // decided above
            "application-identifier" => {
                if want.as_string() != Some(app_id.as_str()) {
                    return Err(Error::Config(format!(
                        "requested application-identifier {want:?} != {app_id}"
                    )));
                }
                continue;
            }
            "com.apple.developer.team-identifier" => {
                if want.as_string() != Some(team.as_str()) {
                    return Err(Error::Config(format!(
                        "requested team-identifier {want:?} != profile team {team}"
                    )));
                }
                continue;
            }
            _ => {}
        }
        let have = profile.entitlements.get(key).ok_or_else(|| {
            Error::Config(format!(
                "entitlement {key} is requested but the provisioning profile does not grant it \
                 (enable the capability for the App ID and regenerate the profile)"
            ))
        })?;
        if ENVIRONMENT_ENTITLEMENTS.contains(&key.as_str()) {
            out.insert(key.clone(), environment_value(key, have, want)?);
            continue;
        }
        let ok = match (have, want) {
            (plist::Value::Array(h), plist::Value::Array(w)) => w.iter().all(|wv| {
                h.iter().any(|hv| match (hv.as_string(), wv.as_string()) {
                    (Some(hs), Some(ws)) => wildcard_match(hs, ws) || hs == "*",
                    _ => hv == wv,
                })
            }),
            (plist::Value::String(h), plist::Value::String(w)) => wildcard_match(h, w),
            (plist::Value::String(h), plist::Value::Array(_)) => h == "*",
            (h, w) => h == w,
        };
        if !ok {
            return Err(Error::Config(format!(
                "entitlement {key}: requested {want:?} is not allowed by the profile value {have:?}"
            )));
        }
        out.insert(key.clone(), want.clone());
    }
    Ok(out)
}

/// Serialize a dictionary as an XML plist.
pub fn plist_to_xml(v: &plist::Value) -> Result<String> {
    let mut buf = Vec::new();
    v.to_writer_xml(&mut buf)
        .map_err(|e| Error::Config(format!("cannot serialize plist: {e}")))?;
    String::from_utf8(buf).map_err(|e| Error::Config(format!("plist is not UTF-8: {e}")))
}

/// Read a plist file in XML or binary (`bplist00`) form.
pub fn read_plist(path: &Path) -> Result<plist::Value> {
    let data = std::fs::read(path)?;
    plist::Value::from_reader(Cursor::new(data)).map_err(|e| {
        Error::Config(format!(
            "{} is not a valid property list: {e}",
            path.display()
        ))
    })
}

/// Read a plist file that must be a dictionary.
pub fn read_plist_dict(path: &Path) -> Result<plist::Dictionary> {
    read_plist(path)?
        .into_dictionary()
        .ok_or_else(|| Error::Config(format!("{} is not a dictionary plist", path.display())))
}

// ---------------------------------------------------------------------------------------------
// Mach-O inspection
// ---------------------------------------------------------------------------------------------

/// Information about one architecture slice of a Mach-O file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MachOSlice {
    pub cpu_type: u32,
    pub cpu_subtype: u32,
    pub file_type: u32,
    /// `LC_BUILD_VERSION.platform`, or [`PLATFORM_IOS`] for an `LC_VERSION_MIN_IPHONEOS` binary.
    pub platform: Option<u32>,
    /// Deployment target (`minos`), e.g. `"17.0"`.
    pub minos: Option<String>,
    /// SDK version the binary was linked against, e.g. `"26.1"`.
    pub sdk: Option<String>,
    /// Has a `__LLVM` segment (embedded bitcode; rejected since Xcode 14).
    pub has_bitcode: bool,
    /// Has a [`TEST_BUILD_SECTION`] section.
    pub test_marker: bool,
    /// `LC_ENCRYPTION_INFO_64.cryptid` (non-zero = FairPlay-encrypted, e.g. a store download).
    pub crypt_id: Option<u32>,
    /// Install names from `LC_LOAD_DYLIB` / `LC_LOAD_WEAK_DYLIB` / `LC_REEXPORT_DYLIB`.
    pub dylibs: Vec<String>,
    pub signature: Option<CodeSignatureInfo>,
}

impl MachOSlice {
    /// Human-readable architecture name.
    pub fn arch_name(&self) -> String {
        match (self.cpu_type, self.cpu_subtype & 0x00ff_ffff) {
            (CPU_TYPE_ARM64, CPU_SUBTYPE_ARM64E) => "arm64e".into(),
            (CPU_TYPE_ARM64, _) => "arm64".into(),
            (CPU_TYPE_X86_64, _) => "x86_64".into(),
            (CPU_TYPE_X86, _) => "i386".into(),
            (CPU_TYPE_ARM, _) => "armv7".into(),
            (t, s) => format!("cpu{t:#x}/{s}"),
        }
    }
}

/// What we can read from an embedded code signature without verifying it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeSignatureInfo {
    pub identifier: Option<String>,
    pub team_id: Option<String>,
    /// CodeDirectory flags (`CS_ADHOC` = 0x2, `CS_RUNTIME` = 0x10000, ...).
    pub flags: u32,
    /// A non-empty CMS blob is present (i.e. not ad-hoc).
    pub has_cms: bool,
    /// The CMS blob contains the bytes `Software Signing` (the CN of Apple's own code-signing
    /// certificate on toolchain binaries). A text search, not a certificate check.
    pub cms_names_apple_software_signing: bool,
    /// The XML entitlements blob, if any.
    pub entitlements_xml: Option<String>,
    /// Does the designated requirement demand an Apple anchor (`anchor apple` or
    /// `anchor apple generic`) on every path that can satisfy it? `None` when there is no
    /// designated requirement or it could not be parsed. Xcode and rcodesign write
    /// `anchor apple generic and ...` for Apple-issued certificates (apple-codesign
    /// policy.rs:255-300); a self-signed certificate gets `certificate root = H"..."`
    /// (policy.rs:340-372).
    pub designated_requirement_anchor_apple: Option<bool>,
    /// The CMS blob carries one of Apple's CA certificates ([`APPLE_CA_SHA256`]), matched by
    /// SHA-256 of the whole DER certificate. rcodesign (like codesign) embeds the Apple chain
    /// for an Apple-issued signing certificate (signing_settings.rs:351-367,
    /// cli/certificate_source.rs:108-117).
    pub cms_has_apple_ca: bool,
    /// The raw CMS blob (empty when ad-hoc).
    pub cms: Vec<u8>,
}

/// SHA-256 fingerprints of Apple's root and WWDR intermediate CA certificates. Computed with
/// `shasum -a 256` over the DER files apple-codesign 0.29 embeds (src/apple-certs/*.cer); the
/// three roots also match the macOS System Roots keychain
/// (`security find-certificate -a -c "Apple Root CA" -Z
/// /System/Library/Keychains/SystemRootCertificates.keychain`).
pub const APPLE_CA_SHA256: &[(&str, &str)] = &[
    (
        "Apple Root CA",
        "b0b1730ecbc7ff4505142c49f1295e6eda6bcaed7e2c68c5be91b5a11001f024",
    ),
    (
        "Apple Root Certificate Authority",
        "0d83b611b648a1a75eb8558400795375cad92e264ed8e9d7a757c1f5ee2bb22d",
    ),
    (
        "Apple Root CA - G2",
        "c2b9b042dd57830e7d117dac55ac8ae19407d38e41d88f3215bc3a890444a050",
    ),
    (
        "Apple Root CA - G3",
        "63343abfb89a6a03ebb57e9b3f5fa7be7c4f5c756f3017b3a8c488c3653e9179",
    ),
    (
        "Apple WWDR CA",
        "ce057691d730f89ca25e916f7335f4c8a15713dcd273a658c024023f8eb809c2",
    ),
    (
        "Apple WWDR CA - G2",
        "9ed4b3b88c6a339cf1387895bda9ca6ea31a6b5ce9edf7511845923b0c8ac94c",
    ),
    (
        "Apple WWDR CA G3",
        "dcf21878c77f4198e4b4614f03d696d89c66c66008d4244e1b99161aac91601f",
    ),
    (
        "Apple WWDR CA G4",
        "ea4757885538dd8cb59ff4556f676087d83c85e70902c122e42c0808b5bce14c",
    ),
    (
        "Apple WWDR CA G5",
        "53fd008278e5a595fe1e908ae9c5e5675f26243264a5a6438c023e3ce2870760",
    ),
    (
        "Apple WWDR CA G6",
        "bdd4ed6e74691f0c2bfd01be0296197af1379e0418e2d300efa9c3bef642ca30",
    ),
    (
        "Apple WWDR CA G7",
        "0f570d7502373a2102e2106faaa8fa4844944a07ee676198484f4d6ce15bea47",
    ),
    (
        "Apple WWDR CA G8",
        "29901badea37c9f300ce9869956beeb001d7e71bffb2e2d9533e132a4e87e6bd",
    ),
];

/// DER certificates embedded in a CMS blob, found by shape: a `SEQUENCE` with a two-byte
/// length whose first element is also a `SEQUENCE` (the TBSCertificate). This tolerates the
/// indefinite-length BER Apple's codesign writes around the certificate set; the certificates
/// themselves are DER. Candidates that are not certificates are harmless, because callers
/// only compare whole byte strings.
pub fn cms_certificate_candidates(cms: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= cms.len() {
        if cms[i] == 0x30
            && cms[i + 1] == 0x82
            && cms[i + 4] == 0x30
            && matches!(cms[i + 5], 0x81 | 0x82)
        {
            let len = usize::from(u16::from_be_bytes([cms[i + 2], cms[i + 3]]));
            if let Some(c) = cms.get(i..i + 4 + len) {
                out.push(c);
            }
        }
        i += 1;
    }
    out
}

/// Does `cms` embed one of [`APPLE_CA_SHA256`]?
pub fn cms_has_apple_ca(cms: &[u8]) -> bool {
    use sha2::Digest as _;
    cms_certificate_candidates(cms).iter().any(|c| {
        let h = sha2::Sha256::digest(c);
        let hex: String = h.iter().map(|b| format!("{b:02x}")).collect();
        APPLE_CA_SHA256.iter().any(|(_, f)| *f == hex)
    })
}

impl CodeSignatureInfo {
    /// `get-task-allow` from the signed entitlements (false when absent or unparsable).
    pub fn get_task_allow(&self) -> bool {
        self.entitlements()
            .and_then(|d| d.get("get-task-allow").and_then(|v| v.as_boolean()))
            == Some(true)
    }

    pub fn entitlements(&self) -> Option<plist::Dictionary> {
        let xml = self.entitlements_xml.as_ref()?;
        plist::Value::from_reader(Cursor::new(xml.as_bytes()))
            .ok()?
            .into_dictionary()
    }
}

/// Does `data` start with a Mach-O or fat magic number?
pub fn is_macho(data: &[u8]) -> bool {
    if data.len() < 4 {
        return false;
    }
    let be = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let le = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    // FAT_MAGIC collides with Java class files (0xcafebabe); require a sane nfat_arch.
    if be == FAT_MAGIC || be == FAT_MAGIC_64 {
        return data.len() >= 8 && (1..=32).contains(&be32(data, 4).unwrap_or(0));
    }
    le == MH_MAGIC_64 || le == MH_MAGIC
}

fn be32(d: &[u8], off: usize) -> Option<u32> {
    d.get(off..off + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}
fn le32(d: &[u8], off: usize) -> Option<u32> {
    d.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn be64(d: &[u8], off: usize) -> Option<u64> {
    d.get(off..off + 8)
        .map(|b| u64::from_be_bytes(b.try_into().unwrap_or([0; 8])))
}

fn truncated(what: &str) -> Error {
    Error::Config(format!("truncated or malformed Mach-O: {what}"))
}

/// Parse every architecture slice of a (thin or fat) Mach-O.
///
/// # Errors
///
/// [`Error::Config`] if the data is not a Mach-O or is truncated.
pub fn parse_macho(data: &[u8]) -> Result<Vec<MachOSlice>> {
    let magic_be = be32(data, 0).ok_or_else(|| truncated("header"))?;
    if magic_be == FAT_MAGIC || magic_be == FAT_MAGIC_64 {
        let is64 = magic_be == FAT_MAGIC_64;
        let n = be32(data, 4).ok_or_else(|| truncated("fat header"))? as usize;
        if n == 0 || n > 64 {
            return Err(truncated("fat nfat_arch"));
        }
        let entry = if is64 { 32 } else { 20 };
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let base = 8 + i * entry;
            let (offset, size) = if is64 {
                (
                    be64(data, base + 8).ok_or_else(|| truncated("fat_arch_64"))? as usize,
                    be64(data, base + 16).ok_or_else(|| truncated("fat_arch_64"))? as usize,
                )
            } else {
                (
                    be32(data, base + 8).ok_or_else(|| truncated("fat_arch"))? as usize,
                    be32(data, base + 12).ok_or_else(|| truncated("fat_arch"))? as usize,
                )
            };
            let end = offset
                .checked_add(size)
                .ok_or_else(|| truncated("fat_arch range"))?;
            let slice = data
                .get(offset..end)
                .ok_or_else(|| truncated("fat slice out of range"))?;
            out.push(parse_thin(slice)?);
        }
        Ok(out)
    } else {
        Ok(vec![parse_thin(data)?])
    }
}

fn parse_thin(d: &[u8]) -> Result<MachOSlice> {
    let magic = le32(d, 0).ok_or_else(|| truncated("header"))?;
    let (is64, hdr) = match magic {
        MH_MAGIC_64 => (true, 32usize),
        MH_MAGIC => (false, 28usize),
        _ => {
            return Err(Error::Config(format!(
                "not a little-endian Mach-O (magic {magic:#x})"
            )))
        }
    };
    let mut s = MachOSlice {
        cpu_type: le32(d, 4).ok_or_else(|| truncated("header"))?,
        cpu_subtype: le32(d, 8).ok_or_else(|| truncated("header"))?,
        file_type: le32(d, 12).ok_or_else(|| truncated("header"))?,
        ..Default::default()
    };
    let ncmds = le32(d, 16).ok_or_else(|| truncated("header"))? as usize;
    if !is64 {
        return Ok(s); // 32-bit: reported by arch alone; App Store rejects it anyway.
    }
    let mut off = hdr;
    for _ in 0..ncmds {
        let cmd = le32(d, off).ok_or_else(|| truncated("load command"))?;
        let size = le32(d, off + 4).ok_or_else(|| truncated("load command"))? as usize;
        if size < 8 || off + size > d.len() {
            return Err(truncated("load command size"));
        }
        let lc = &d[off..off + size];
        match cmd {
            LC_BUILD_VERSION => {
                s.platform = le32(lc, 8);
                s.minos = le32(lc, 12).map(fmt_version);
                s.sdk = le32(lc, 16).map(fmt_version);
            }
            LC_VERSION_MIN_IPHONEOS => {
                s.platform.get_or_insert(PLATFORM_IOS);
                s.minos = s.minos.or(le32(lc, 8).map(fmt_version));
                s.sdk = s.sdk.or(le32(lc, 12).map(fmt_version));
            }
            LC_SEGMENT_64 => {
                let segname = cstr(lc.get(8..24).unwrap_or_default());
                if segname == "__LLVM" {
                    s.has_bitcode = true;
                }
                let nsects = le32(lc, 64).unwrap_or(0) as usize;
                for i in 0..nsects {
                    let so = 72 + i * 80;
                    if let Some(sect) = lc.get(so..so + 16) {
                        if cstr(sect) == TEST_BUILD_SECTION {
                            s.test_marker = true;
                        }
                    }
                }
            }
            LC_ENCRYPTION_INFO_64 => s.crypt_id = le32(lc, 16),
            LC_LOAD_DYLIB | LC_LOAD_WEAK_DYLIB | LC_REEXPORT_DYLIB => {
                if let Some(name_off) = le32(lc, 8) {
                    if let Some(b) = lc.get(name_off as usize..) {
                        s.dylibs.push(cstr(b));
                    }
                }
            }
            LC_CODE_SIGNATURE => {
                let dataoff = le32(lc, 8).unwrap_or(0) as usize;
                let datasize = le32(lc, 12).unwrap_or(0) as usize;
                if let Some(blob) = d.get(dataoff..dataoff.saturating_add(datasize)) {
                    s.signature = Some(parse_signature(blob));
                } else {
                    s.signature = Some(CodeSignatureInfo::default());
                }
            }
            _ => {}
        }
        off += size;
    }
    Ok(s)
}

fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// `xxxx.yy.zz` nibble-encoded version (loader.h `build_version_command`) → `"X.Y"` /
/// `"X.Y.Z"`.
pub fn fmt_version(v: u32) -> String {
    let (x, y, z) = (v >> 16, (v >> 8) & 0xff, v & 0xff);
    if z == 0 {
        format!("{x}.{y}")
    } else {
        format!("{x}.{y}.{z}")
    }
}

/// Parse a dotted version into (major, minor, patch) for comparisons.
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let mut it = s.trim().split('.');
    let a = it.next()?.parse().ok()?;
    let b = it.next().map_or(Some(0), |x| x.parse().ok())?;
    let c = it.next().map_or(Some(0), |x| x.parse().ok())?;
    if it.next().is_some() {
        return None;
    }
    Some((a, b, c))
}

fn parse_signature(blob: &[u8]) -> CodeSignatureInfo {
    let mut info = CodeSignatureInfo::default();
    if be32(blob, 0) != Some(CSMAGIC_EMBEDDED_SIGNATURE) {
        return info;
    }
    let count = be32(blob, 8).unwrap_or(0) as usize;
    for i in 0..count.min(64) {
        let (Some(ty), Some(off)) = (be32(blob, 12 + i * 8), be32(blob, 16 + i * 8)) else {
            break;
        };
        let off = off as usize;
        let (Some(magic), Some(len)) = (be32(blob, off), be32(blob, off + 4)) else {
            continue;
        };
        let Some(b) = blob.get(off..off + len as usize) else {
            continue;
        };
        match (ty, magic) {
            (CSSLOT_CODEDIRECTORY, CSMAGIC_CODEDIRECTORY) => {
                let version = be32(b, 8).unwrap_or(0);
                info.flags = be32(b, 12).unwrap_or(0);
                if let Some(io) = be32(b, 20) {
                    info.identifier = b.get(io as usize..).map(cstr);
                }
                if version >= CS_SUPPORTSTEAMID {
                    if let Some(to) = be32(b, 48).filter(|&t| t != 0) {
                        info.team_id = b.get(to as usize..).map(cstr);
                    }
                }
            }
            (CSSLOT_ENTITLEMENTS, CSMAGIC_EMBEDDED_ENTITLEMENTS) => {
                let body = b.get(8..).unwrap_or_default();
                info.entitlements_xml = Some(String::from_utf8_lossy(body).into_owned());
            }
            (CSSLOT_REQUIREMENTS, CSMAGIC_REQUIREMENTS) => {
                info.designated_requirement_anchor_apple = designated_anchor_apple(b);
            }
            (CSSLOT_SIGNATURESLOT, CSMAGIC_BLOBWRAPPER) => {
                let body = b.get(8..).unwrap_or_default();
                info.has_cms = !body.is_empty();
                info.cms_names_apple_software_signing = body
                    .windows(b"Software Signing".len())
                    .any(|w| w == b"Software Signing");
                info.cms_has_apple_ca = cms_has_apple_ca(body);
                info.cms = body.to_vec();
            }
            _ => {}
        }
    }
    info
}

/// Read the designated requirement out of a RequirementSet blob (`0xfade0c01`: header, count,
/// `(type, offset)` pairs; each entry a `0xfade0c00` Requirement blob holding a `kind` word,
/// 1 = expression, then the expression). Layout per apple-codesign embedded_signature.rs:597-636
/// and code_requirement.rs:1286-1314. Returns [`requirement_anchors_apple`] of the designated
/// (type 3) requirement, or `None` when there is none or it cannot be parsed.
fn designated_anchor_apple(set: &[u8]) -> Option<bool> {
    let count = be32(set, 8)? as usize;
    for i in 0..count.min(16) {
        let ty = be32(set, 12 + i * 8)?;
        let off = be32(set, 16 + i * 8)? as usize;
        if ty != REQUIREMENT_TYPE_DESIGNATED {
            continue;
        }
        if be32(set, off)? != CSMAGIC_REQUIREMENT {
            return None;
        }
        let len = be32(set, off + 4)? as usize;
        let req = set.get(off..off.checked_add(len)?)?;
        if be32(req, 8)? != 1 {
            return None; // not an expression-form requirement
        }
        let (anchored, _) = requirement_anchors_apple(req.get(12..)?, 0)?;
        return Some(anchored);
    }
    None
}

/// Walk one requirement expression (opcodes per apple-codesign code_requirement.rs:230-500,
/// match operators 890-1060). Returns whether every way to satisfy it requires an Apple anchor
/// (`anchor apple` = op 3, `anchor apple generic` = op 15), and the rest of the input.
/// `and` needs one side anchored, `or` needs both, `not` never counts. Unknown opcodes give
/// `None`.
pub fn requirement_anchors_apple(d: &[u8], depth: usize) -> Option<(bool, &[u8])> {
    fn data(d: &[u8]) -> Option<&[u8]> {
        let len = be32(d, 0)? as usize;
        let raw = 4usize.checked_add(len)?;
        let padded = raw.checked_add(3)? & !3;
        d.get(padded..).or_else(|| d.get(raw..))
    }
    fn match_expr(d: &[u8]) -> Option<&[u8]> {
        let op = be32(d, 0)?;
        let d = d.get(4..)?;
        match op {
            0 | 14 => Some(d),
            1..=8 => data(d),
            9..=13 => d.get(8..),
            _ => None,
        }
    }
    if depth > 64 {
        return None;
    }
    let op = be32(d, 0)? & 0x00ff_ffff;
    let d = d.get(4..)?;
    match op {
        3 | 15 => Some((true, d)),
        0 | 1 | 13 | 21 | 23 => Some((false, d)),
        2 | 8 | 18 | 19 => Some((false, data(d)?)),
        4 => {
            let d = d.get(4..)?; // slot
            Some((false, data(d)?))
        }
        5 => Some((false, data(data(d)?)?)),
        6 | 7 => {
            let (a, d) = requirement_anchors_apple(d, depth + 1)?;
            let (b, d) = requirement_anchors_apple(d, depth + 1)?;
            Some((if op == 6 { a || b } else { a && b }, d))
        }
        9 => {
            let (_, d) = requirement_anchors_apple(d, depth + 1)?;
            Some((false, d))
        }
        10 | 16 => Some((false, match_expr(data(d)?)?)),
        11 | 14 | 17 | 22 => Some((false, match_expr(data(d.get(4..)?)?)?)),
        12 => Some((false, d.get(4..)?)),
        20 => Some((false, d.get(4..)?)),
        _ => None,
    }
}

/// One Mach-O found in a bundle.
#[derive(Debug, Clone)]
pub struct BinaryReport {
    /// Path relative to the bundle root.
    pub rel_path: String,
    pub slices: Vec<MachOSlice>,
    /// The file contains the bytes `MacboxTestBuild=true` (the [`TEST_BUILD_MARKER_BYTES`]
    /// payload) anywhere, e.g. a 32-bit slice whose load commands are not parsed, or a
    /// section that was renamed.
    pub test_marker_bytes: bool,
}

/// Find and parse every Mach-O file in a bundle (by magic, not by name). Symlinks are not
/// followed. Unparsable Mach-Os are returned as an error message per file.
pub fn scan_binaries(
    bundle: &Path,
) -> Result<Vec<std::result::Result<BinaryReport, (String, String)>>> {
    let mut out = Vec::new();
    for rel in walk_files(bundle)? {
        let p = bundle.join(&rel);
        let mut head = [0u8; 8];
        {
            use std::io::Read;
            let mut f = std::fs::File::open(&p)?;
            let n = f.read(&mut head)?;
            if !is_macho(&head[..n]) {
                continue;
            }
        }
        let data = std::fs::read(&p)?;
        let rel_s = rel.to_string_lossy().into_owned();
        out.push(match parse_macho(&data) {
            Ok(slices) => Ok(BinaryReport {
                rel_path: rel_s,
                slices,
                test_marker_bytes: find(&data, &TEST_BUILD_MARKER_BYTES[..20]).is_some(),
            }),
            Err(e) => Err((rel_s, e.to_string())),
        });
    }
    Ok(out)
}

/// All regular files under `root`, relative, sorted. Symlinks are skipped (not followed).
pub fn walk_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        for e in std::fs::read_dir(root.join(&rel))? {
            let e = e?;
            let ft = e.file_type()?;
            let r = rel.join(e.file_name());
            if ft.is_dir() {
                stack.push(r);
            } else if ft.is_file() {
                out.push(r);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Bundle-relative paths of every `Info.plist` (any depth, binary or XML) that has the
/// [`TEST_BUILD_INFO_KEY`] key, sorted. Unreadable plists are skipped here; other checks
/// report them.
pub fn test_build_plists(bundle: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for rel in walk_files(bundle)? {
        if rel.file_name().is_some_and(|n| n == "Info.plist")
            && read_plist_dict(&bundle.join(&rel))
                .is_ok_and(|d| d.contains_key(TEST_BUILD_INFO_KEY))
        {
            out.push(rel.to_string_lossy().into_owned());
        }
    }
    Ok(out)
}

/// Hard errors that make a bundle unpublishable as a device build: test-build markers and
/// non-arm64-iOS slices. Returns human-readable reasons (empty = OK).
pub fn device_build_problems(bundle: &Path, info: &plist::Dictionary) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let mut marked = test_build_plists(bundle)?;
    if info.contains_key(TEST_BUILD_INFO_KEY) && !marked.iter().any(|p| p == "Info.plist") {
        marked.insert(0, "Info.plist".into());
    }
    for rel in marked {
        problems.push(format!(
            "{rel} has {TEST_BUILD_INFO_KEY}: this is a macbox test build (Darling / mac-cc / simulator), not a device build"
        ));
    }
    if let Some(p) = info
        .get("CFBundleSupportedPlatforms")
        .and_then(|v| v.as_array())
    {
        if p.iter().any(|x| x.as_string() != Some("iPhoneOS")) {
            problems.push(format!(
                "CFBundleSupportedPlatforms is {p:?}, expected [\"iPhoneOS\"]"
            ));
        }
    }
    let bins = scan_binaries(bundle)?;
    if bins.is_empty() {
        problems.push("no Mach-O binaries found in the bundle".into());
    }
    for b in bins {
        let b = match b {
            Ok(b) => b,
            Err((rel, e)) => {
                problems.push(format!("{rel}: {e}"));
                continue;
            }
        };
        if b.test_marker_bytes && !b.slices.iter().any(|s| s.test_marker) {
            problems.push(format!(
                "{}: contains the macbox test-build marker bytes (MacboxTestBuild=true)",
                b.rel_path
            ));
        }
        for s in &b.slices {
            let arch = s.arch_name();
            if arch != "arm64" {
                problems.push(format!(
                    "{}: has a {arch} slice; App Store builds must contain only arm64 device code",
                    b.rel_path
                ));
            }
            match s.platform {
                Some(PLATFORM_IOS) => {}
                Some(PLATFORM_IOSSIMULATOR) => problems.push(format!(
                    "{}: built for the iOS Simulator (LC_BUILD_VERSION platform 7)",
                    b.rel_path
                )),
                Some(PLATFORM_MACOS) => problems.push(format!(
                    "{}: built for macOS (platform 1), e.g. a Darling/mac-cc test binary",
                    b.rel_path
                )),
                Some(p) => problems.push(format!("{}: LC_BUILD_VERSION platform {p} is not iOS (2)", b.rel_path)),
                None => problems.push(format!(
                    "{}: no LC_BUILD_VERSION / LC_VERSION_MIN_IPHONEOS (no Apple platform load command)",
                    b.rel_path
                )),
            }
            if s.test_marker {
                problems.push(format!(
                    "{}: contains the {TEST_BUILD_SECTION} test-build section",
                    b.rel_path
                ));
            }
            if s.has_bitcode {
                problems.push(format!("{}: contains bitcode (__LLVM segment)", b.rel_path));
            }
            if s.crypt_id.is_some_and(|c| c != 0) {
                problems.push(format!(
                    "{}: is FairPlay-encrypted (cryptid != 0)",
                    b.rel_path
                ));
            }
        }
    }
    Ok(problems)
}

// ---------------------------------------------------------------------------------------------
// Sibling-module adapter (car.rs, plist_stamp.rs)
// ---------------------------------------------------------------------------------------------

/// Where the app icon comes from.
#[derive(Debug, Clone)]
pub enum IconInput {
    /// A 1024x1024 PNG; `Assets.car` is generated by [`crate::car::build_app_icon_car`].
    Png1024(Vec<u8>),
    /// An `Assets.car` compiled by the user's own `actool` (on any Mac), plus optionally its
    /// `--output-partial-info-plist` output and loose files (e.g. `AppIcon60x60@2x.png`). This
    /// is the route that matches Xcode by construction (publish-car-format.md rec. 1).
    Precompiled {
        assets_car: PathBuf,
        partial_info_plist: Option<PathBuf>,
        loose_files: Vec<PathBuf>,
    },
    /// The bundle already has `Assets.car` + `CFBundleIconName`; leave them alone.
    Existing,
}

/// The result of preparing the main bundle's Info.plist and icon files.
#[derive(Debug, Clone, Default)]
pub struct PreparedBundle {
    /// The new Info.plist (XML).
    pub info_plist_xml: String,
    /// Bundle-relative files to write (`Assets.car`, loose icon PNGs).
    pub files: Vec<(String, Vec<u8>)>,
}

/// The steps that need the asset-catalog compiler and the Xcode identity. This trait keeps
/// all calls into sibling modules in one place ([`XcodeToolchain`]), and lets tests swap in a
/// fake.
pub trait BundleToolchain: Send + Sync {
    /// Compile the icon (when `png_1024` is `Some`) and stamp the main app's Info.plist.
    fn prepare_app(
        &self,
        info_plist_xml: &str,
        png_1024: Option<&[u8]>,
        deployment_target: &str,
    ) -> Result<PreparedBundle>;
    /// Stamp a nested bundle's (`.appex`) Info.plist.
    fn stamp_nested(&self, info_plist_xml: &str) -> Result<String>;
}

/// The real toolchain: [`crate::car`] + [`crate::plist_stamp`] with the user's Xcode identity.
#[derive(Debug, Clone)]
pub struct XcodeToolchain {
    pub identity: crate::plist_stamp::XcodeIdentity,
    /// Asset name for the icon (Xcode's default is `AppIcon`).
    pub icon_name: String,
}

impl XcodeToolchain {
    pub fn new(identity: crate::plist_stamp::XcodeIdentity) -> Self {
        Self {
            identity,
            icon_name: "AppIcon".into(),
        }
    }
}

impl BundleToolchain for XcodeToolchain {
    fn prepare_app(
        &self,
        info_plist_xml: &str,
        png_1024: Option<&[u8]>,
        deployment_target: &str,
    ) -> Result<PreparedBundle> {
        let mut files = Vec::new();
        let mut additions = Vec::new();
        if let Some(png) = png_1024 {
            let car = crate::car::build_app_icon_car(
                &crate::car::IconSource {
                    png_1024: png.to_vec(),
                },
                &crate::car::CarOptions {
                    icon_name: self.icon_name.clone(),
                    ..crate::car::CarOptions::ios(deployment_target)
                },
            )?;
            files.push(("Assets.car".to_owned(), car.car_bytes));
            files.extend(car.extra_files);
            additions = car.info_plist_additions;
        }
        let xml = crate::plist_stamp::stamp_info_plist(info_plist_xml, &self.identity, &additions)?;
        Ok(PreparedBundle {
            info_plist_xml: xml,
            files,
        })
    }

    fn stamp_nested(&self, info_plist_xml: &str) -> Result<String> {
        crate::plist_stamp::stamp_info_plist(info_plist_xml, &self.identity, &[])
    }
}

// ---------------------------------------------------------------------------------------------
// Packaging
// ---------------------------------------------------------------------------------------------

/// Everything [`package_with`] needs.
#[derive(Debug, Clone)]
pub struct PackageOptions {
    /// The device-built `.app` (from `xtool dev build`, release configuration).
    pub app_dir: PathBuf,
    /// Output `.ipa` path. Default: `<app_dir parent>/<AppName>.ipa`.
    pub output: Option<PathBuf>,
    pub identity: DistributionIdentity,
    /// Profiles for nested `.appex` bundles, keyed by their bundle ID. An extension whose
    /// bundle ID is not covered by the main profile (wildcard) must be listed here.
    pub extension_profiles: BTreeMap<String, PathBuf>,
    pub icon: IconInput,
    /// Entitlements the app requests (the project's `.entitlements` plist, as Xcode wrote it),
    /// validated against the profile. Environment keys such as `aps-environment = development`
    /// are signed with the profile's value (see [`ENVIRONMENT_ENTITLEMENTS`]). `None` = only
    /// the minimal distribution set.
    pub requested_entitlements: Option<PathBuf>,
    /// Entitlements each nested `.appex` requests (its target's `.entitlements` plist), keyed
    /// by the extension's bundle ID and validated against that extension's profile, as for
    /// `requested_entitlements`. An extension not listed gets only the minimal set. A key
    /// that matches no extension in the bundle is an error (typo guard).
    pub extension_entitlements: BTreeMap<String, PathBuf>,
    /// Where the unmodified Swift runtime dylibs for `SwiftSupport/iphoneos/` come from: the
    /// toolchain's `usr/lib/swift*/iphoneos` directory, or a toolchain root (e.g. the SDK's
    /// `Toolchains/XcodeDefault.xctoolchain`) searched for `usr/lib/swift*/iphoneos/<name>`.
    /// This is what Xcode's swift-stdlib-tool copies (docs/research/publish-xcode-stamps.md
    /// rec. 4). `None` = take the copies in the app's `Frameworks/`, but only when each still
    /// carries Apple's toolchain signature (see [`is_apple_toolchain_signed`]).
    pub swift_runtime_dir: Option<PathBuf>,
    /// Set `ITSAppUsesNonExemptEncryption` in Info.plist (`Some(false)` = only exempt
    /// encryption; skips the export-compliance questionnaire). `None` = leave as is.
    pub uses_non_exempt_encryption: Option<bool>,
    /// Allow replacing an `Assets.car` that is already in the bundle (it may hold other
    /// assets than the icon, which a generated catalog would drop).
    pub replace_existing_assets_car: bool,
    /// `rcodesign` program. `None` = find it on PATH.
    pub rcodesign: Option<PathBuf>,
    /// "Now", for profile-expiry checks (injectable for tests).
    pub now: Option<SystemTime>,
    /// Time-stamp server for the CMS signature (`rcodesign sign --timestamp-url`). `None` (the
    /// default) passes `none`: no secure timestamp and no network access while signing. That
    /// is what Apple's `codesign` does by default for any certificate that is not a Developer
    /// ID certificate, Apple Distribution included (Security,
    /// OSX/libsecurity_codesigning/lib/CodeSigner.cpp, `SecCodeSigner::Parser::Parser`, "pick
    /// default": timestamp only if `certificateHasField(signerCert, devIdLeafMarkerOID)`).
    /// Without this flag rcodesign would contact `http://timestamp.apple.com/ts01`
    /// (apple-codesign 0.29 cli/mod.rs:69,1446-1451,1532-1537). Set a URL to opt in.
    pub timestamp_url: Option<String>,
    /// Accept a signer that does not chain to Apple (a self-signed test certificate). Only
    /// the `.ipa` preflight in [`crate::publish_with`] reads it: the `signer-not-apple` and
    /// `signer-not-in-profile` findings become warnings. For tests and `dry_run` only;
    /// [`crate::publish_with`] refuses it when `dry_run` is false.
    pub allow_untrusted_signer: bool,
}

impl PackageOptions {
    pub fn new(
        app_dir: impl Into<PathBuf>,
        identity: DistributionIdentity,
        icon: IconInput,
    ) -> Self {
        Self {
            app_dir: app_dir.into(),
            output: None,
            identity,
            extension_profiles: BTreeMap::new(),
            icon,
            requested_entitlements: None,
            extension_entitlements: BTreeMap::new(),
            swift_runtime_dir: None,
            uses_non_exempt_encryption: None,
            replace_existing_assets_car: false,
            rcodesign: None,
            now: None,
            timestamp_url: None,
            allow_untrusted_signer: false,
        }
    }
}

/// Package `app_dir` into an App Store `.ipa` next to it, using the contract's inputs.
///
/// See [`package_with`] for the full pipeline and options.
///
/// # Errors
///
/// As [`package_with`].
pub async fn package_for_app_store(
    app_dir: &Path,
    identity: &DistributionIdentity,
    xcode_identity: &crate::plist_stamp::XcodeIdentity,
    icon_png_1024: &[u8],
) -> Result<PathBuf> {
    let opts = PackageOptions::new(
        app_dir,
        identity.clone(),
        IconInput::Png1024(icon_png_1024.to_vec()),
    );
    package_with(&opts, &XcodeToolchain::new(xcode_identity.clone())).await
}

/// One bundle to sign: the app itself (`rel = ""`) or a nested `.appex`.
#[derive(Debug)]
struct SignTarget {
    rel: String,
    bundle_id: String,
    profile: ProvisioningProfile,
}

/// Package a device-built `.app` into an App Store-signed `.ipa` (see the module docs).
///
/// # Errors
///
/// - [`Error::Config`] for bad inputs (profile kind, expiry, bundle-ID or entitlement
///   mismatches, missing password env var), test builds, non-device slices or an icon conflict;
/// - [`Error::ToolMissing`] if `rcodesign` is unavailable;
/// - [`Error::Process`] / [`Error::Timeout`] from rcodesign;
/// - I/O errors.
pub async fn package_with(
    opts: &PackageOptions,
    toolchain: &dyn BundleToolchain,
) -> Result<PathBuf> {
    let app = &opts.app_dir;
    let app_name = app
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| n.ends_with(".app") && app.is_dir())
        .ok_or_else(|| Error::Config(format!("{} is not an .app directory", app.display())))?
        .to_owned();
    let now = opts.now.unwrap_or_else(SystemTime::now);

    // 1. Inputs.
    let info = read_plist_dict(&app.join("Info.plist"))?;
    let bundle_id = info
        .get("CFBundleIdentifier")
        .and_then(|v| v.as_string())
        .ok_or_else(|| Error::Config("Info.plist has no CFBundleIdentifier".into()))?
        .to_owned();
    let profile = ProvisioningProfile::from_file(&opts.identity.provisioning_profile)?;
    check_profile_for(&profile, &bundle_id, now)?;
    if !opts.identity.p12_path.is_file() {
        return Err(Error::Config(format!(
            "distribution certificate {} does not exist",
            opts.identity.p12_path.display()
        )));
    }
    let password = std::env::var(&opts.identity.p12_password_env).map_err(|_| {
        Error::Config(format!(
            "environment variable {} (p12 password) is not set",
            opts.identity.p12_password_env
        ))
    })?;
    if password.is_empty() || password.contains(['\n', '\r']) {
        return Err(Error::Config(format!(
            "environment variable {} must hold a non-empty single-line password",
            opts.identity.p12_password_env
        )));
    }
    let requested = match &opts.requested_entitlements {
        Some(p) => Some(read_plist_dict(p)?),
        None => None,
    };
    let mut ext_requested = BTreeMap::new();
    for (id, p) in &opts.extension_entitlements {
        ext_requested.insert(id.clone(), read_plist_dict(p)?);
    }

    // 2. Refuse test builds / non-device slices.
    let problems = device_build_problems(app, &info)?;
    if !problems.is_empty() {
        return Err(Error::Config(format!(
            "refusing to package {app_name} for the App Store:\n  - {}",
            problems.join("\n  - ")
        )));
    }

    // Nested bundles and their profiles.
    let mut targets = vec![SignTarget {
        rel: String::new(),
        bundle_id: bundle_id.clone(),
        profile: profile.clone(),
    }];
    for rel in nested_appex(app)? {
        let ninfo = read_plist_dict(&app.join(&rel).join("Info.plist"))?;
        let nid = ninfo
            .get("CFBundleIdentifier")
            .and_then(|v| v.as_string())
            .ok_or_else(|| Error::Config(format!("{rel}/Info.plist has no CFBundleIdentifier")))?
            .to_owned();
        let nprofile = match opts.extension_profiles.get(&nid) {
            Some(p) => ProvisioningProfile::from_file(p)?,
            None if profile.matches_bundle_id(&nid) => profile.clone(),
            None => {
                return Err(Error::Config(format!(
                    "{rel} has bundle ID {nid}, which the app's profile does not cover; pass its \
                     App Store profile in extension_profiles"
                )))
            }
        };
        check_profile_for(&nprofile, &nid, now)?;
        if nprofile.team_id() != profile.team_id() {
            return Err(Error::Config(format!(
                "{rel}: profile team differs from the app's profile team"
            )));
        }
        targets.push(SignTarget {
            rel,
            bundle_id: nid,
            profile: nprofile,
        });
    }

    if let Some(unknown) = opts
        .extension_entitlements
        .keys()
        .find(|id| !targets.iter().skip(1).any(|t| &t.bundle_id == *id))
    {
        return Err(Error::Config(format!(
            "extension_entitlements names {unknown}, but no nested .appex has that bundle ID"
        )));
    }

    // SwiftSupport sources are chosen (and checked) before anything is signed.
    let swift_support = if needs_swift_support(&deployment_target_of(&info)?, app)? {
        swift_support_sources(app, opts.swift_runtime_dir.as_deref())?
    } else {
        Vec::new()
    };

    // 3. Stage.
    let stage = tempfile::Builder::new().prefix("macbox-ipa-").tempdir()?;
    let payload = stage.path().join("Payload");
    std::fs::create_dir_all(&payload)?;
    let staged = payload.join(&app_name);
    copy_tree(app, &staged)?;
    let _ = std::fs::remove_file(staged.join("embedded.mobileprovision"));

    // 4 + 5. Icon and Info.plist stamps (main app).
    let mut info_v = plist::Value::Dictionary(info.clone());
    let png = match &opts.icon {
        IconInput::Png1024(png) => {
            if staged.join("Assets.car").exists() && !opts.replace_existing_assets_car {
                return Err(Error::Config(
                    "the app already has an Assets.car (it may hold other assets); set \
                     replace_existing_assets_car, or pass IconInput::Precompiled / Existing"
                        .into(),
                ));
            }
            Some(png.as_slice())
        }
        IconInput::Precompiled {
            assets_car,
            partial_info_plist,
            loose_files,
        } => {
            std::fs::copy(assets_car, staged.join("Assets.car"))?;
            for f in loose_files {
                let name = f
                    .file_name()
                    .ok_or_else(|| Error::Config(format!("bad loose icon path {}", f.display())))?;
                std::fs::copy(f, staged.join(name))?;
            }
            if let Some(pp) = partial_info_plist {
                let partial = read_plist_dict(pp)?;
                let d = info_v.as_dictionary_mut().expect("dictionary");
                for (k, v) in partial {
                    d.insert(k, v);
                }
            }
            None
        }
        IconInput::Existing => None,
    };
    if let Some(flag) = opts.uses_non_exempt_encryption {
        info_v
            .as_dictionary_mut()
            .expect("dictionary")
            .insert("ITSAppUsesNonExemptEncryption".into(), flag.into());
    }
    let deployment_target = deployment_target_of(&info)?;
    let prepared = toolchain.prepare_app(&plist_to_xml(&info_v)?, png, &deployment_target)?;
    std::fs::write(
        staged.join("Info.plist"),
        prepared.info_plist_xml.as_bytes(),
    )?;
    for (rel, bytes) in &prepared.files {
        let dst = safe_join(&staged, rel)?;
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(dst, bytes)?;
    }
    for t in targets.iter().filter(|t| !t.rel.is_empty()) {
        let p = staged.join(&t.rel).join("Info.plist");
        let xml = plist_to_xml(&read_plist(&p)?)?;
        std::fs::write(&p, toolchain.stamp_nested(&xml)?.as_bytes())?;
    }

    // 6 + 7. Profiles and entitlements.
    let ent_dir = tempfile::Builder::new().prefix("macbox-ent-").tempdir()?;
    let ent_root = std::path::absolute(ent_dir.path())?;
    let mut sign_args = SignArgs::default();
    let mut app_ents: Option<plist::Dictionary> = None;
    for (i, t) in targets.iter().enumerate() {
        let bundle = if t.rel.is_empty() {
            staged.clone()
        } else {
            staged.join(&t.rel)
        };
        std::fs::write(bundle.join("embedded.mobileprovision"), &t.profile.raw)?;
        let req = if t.rel.is_empty() {
            requested.as_ref()
        } else {
            ext_requested.get(&t.bundle_id)
        };
        let ents = distribution_entitlements(&t.profile, &t.bundle_id, req)?;
        if t.rel.is_empty() {
            app_ents = Some(ents.clone());
        } else if let Some(a) = &app_ents {
            for w in shared_group_warnings(a, &ents, &t.rel) {
                tracing::warn!("{w}");
            }
        }
        let file = ent_root.join(format!("ent-{i}.plist"));
        std::fs::write(&file, plist_to_xml(&plist::Value::Dictionary(ents))?)?;
        if t.rel.is_empty() {
            sign_args.entitlements = Some(file);
        } else {
            sign_args.scoped_entitlements.push((t.rel.clone(), file));
        }
    }

    // 8. Sign.
    let mut pw_file = tempfile::Builder::new()
        .prefix("macbox-p12pw-")
        .tempfile()?; // 0600
    pw_file.write_all(password.as_bytes())?;
    pw_file.write_all(b"\n")?;
    pw_file.flush()?;
    sign_args.p12_file = Some(std::path::absolute(&opts.identity.p12_path)?);
    sign_args.p12_password_file = Some(pw_file.path().to_path_buf());
    // Offline by default, like codesign for Apple Distribution certificates (see
    // `PackageOptions::timestamp_url`).
    sign_args.timestamp_url = Some(opts.timestamp_url.clone().unwrap_or_else(|| "none".into()));
    // The CodeDirectory team is the profile's team (checked present by `check_profile_for`).
    // rcodesign would otherwise derive it only from an Apple-issued certificate.
    sign_args.team_name = profile.team_id().map(str::to_owned);
    let rcodesign = match &opts.rcodesign {
        Some(p) => p.clone(),
        None => macbox_core::process::require_tool(
            "rcodesign",
            "cargo install apple-codesign (provides `rcodesign`)",
        )?,
    };
    let argv = rcodesign_sign_args(&staged, &sign_args)?;
    run_signer(&rcodesign, argv).await?;
    drop(pw_file);

    // 9. SwiftSupport + zip.
    let mut extra_roots = Vec::new();
    if !swift_support.is_empty() {
        let ss = stage.path().join("SwiftSupport/iphoneos");
        std::fs::create_dir_all(&ss)?;
        for (name, src) in &swift_support {
            std::fs::copy(src, ss.join(name))?;
        }
        extra_roots.push("SwiftSupport");
    }
    let out = match &opts.output {
        Some(o) => o.clone(),
        None => app.with_file_name(format!("{}.ipa", app_name.trim_end_matches(".app"))),
    };
    let tmp_out = out.with_extension("ipa.partial");
    let mut roots = vec!["Payload"];
    roots.extend(extra_roots);
    zipfile::write_zip(stage.path(), &roots, &tmp_out)?;
    std::fs::rename(&tmp_out, &out)?;
    tracing::info!(ipa = %out.display(), "packaged App Store ipa");
    Ok(out)
}

async fn run_signer(program: &Path, argv: Vec<OsString>) -> Result<()> {
    let mut c = tokio::process::Command::new(program);
    c.args(argv);
    macbox_core::process::run(c, SIGN_TIMEOUT).await?;
    Ok(())
}

/// Validate that `profile` can sign `bundle_id` for the App Store at `now`.
///
/// # Errors
///
/// [`Error::Config`] naming the problem.
pub fn check_profile_for(
    profile: &ProvisioningProfile,
    bundle_id: &str,
    now: SystemTime,
) -> Result<()> {
    let kind = profile.kind();
    if kind != ProfileKind::AppStore {
        return Err(Error::Config(format!(
            "provisioning profile {:?} is a {kind:?} profile; App Store uploads need an App Store \
             distribution profile (no ProvisionedDevices, get-task-allow false)",
            profile.name.as_deref().unwrap_or("?")
        )));
    }
    if profile.is_expired_at(now) {
        return Err(Error::Config(format!(
            "provisioning profile {:?} has expired",
            profile.name.as_deref().unwrap_or("?")
        )));
    }
    if !profile.platforms.is_empty() && !profile.platforms.iter().any(|p| p == "iOS") {
        return Err(Error::Config(format!(
            "provisioning profile is for {:?}, not iOS",
            profile.platforms
        )));
    }
    if !profile.matches_bundle_id(bundle_id) {
        return Err(Error::Config(format!(
            "provisioning profile application-identifier {:?} does not cover bundle ID {bundle_id}",
            profile.application_identifier().unwrap_or("<none>")
        )));
    }
    if profile.team_id().is_none() {
        return Err(Error::Config(
            "provisioning profile has no TeamIdentifier".into(),
        ));
    }
    Ok(())
}

/// Bundle-relative paths of nested app extensions (`PlugIns/*.appex`, `Extensions/*.appex`).
pub fn nested_appex(app: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for dir in ["PlugIns", "Extensions"] {
        let d = app.join(dir);
        if !d.is_dir() {
            continue;
        }
        for e in std::fs::read_dir(&d)? {
            let e = e?;
            let n = e.file_name().to_string_lossy().into_owned();
            if n.ends_with(".appex") && e.file_type()?.is_dir() {
                out.push(format!("{dir}/{n}"));
            }
        }
    }
    out.sort();
    Ok(out)
}

fn deployment_target_of(info: &plist::Dictionary) -> Result<String> {
    Ok(info
        .get("MinimumOSVersion")
        .and_then(|v| v.as_string())
        .ok_or_else(|| Error::Config("Info.plist has no MinimumOSVersion".into()))?
        .to_owned())
}

/// Apple's team ID in the CodeDirectory of the Swift runtime dylibs Xcode ships. Observed with
/// `codesign -dvv` on this host's CommandLineTools
/// `usr/lib/swift-5.5/iphoneos/libswift_Concurrency.dylib` and
/// `usr/lib/swift-5.0/iphoneos/libswiftAccelerate.dylib`: `TeamIdentifier=59GAB85EFG`,
/// `Identifier=com.apple.dt.runtime.swift...`, flags none, a CMS blob naming "Software Signing".
pub const APPLE_TOOLCHAIN_TEAM_ID: &str = "59GAB85EFG";

/// Does every slice of `data` still carry the signature Apple's toolchain dylibs ship with?
///
/// This is a heuristic read of the embedded signature, NOT a cryptographic verification: it
/// requires a non-empty CMS blob that names Apple's "Software Signing" signer, a CodeDirectory
/// that is not ad-hoc, team ID [`APPLE_TOOLCHAIN_TEAM_ID`] and an identifier starting with
/// `com.apple.dt.runtime.swift`. It exists to catch copies that a development signer (xtool's
/// AutoSigner, an earlier `macbox sign`, rcodesign ad-hoc) re-signed, which no longer match the
/// toolchain originals App Store Connect expects in `SwiftSupport/`.
pub fn is_apple_toolchain_signed(data: &[u8]) -> bool {
    let Ok(slices) = parse_macho(data) else {
        return false;
    };
    !slices.is_empty()
        && slices.iter().all(|s| {
            s.signature.as_ref().is_some_and(|sig| {
                sig.has_cms
                    && sig.cms_names_apple_software_signing
                    && sig.flags & CS_ADHOC == 0
                    && sig.team_id.as_deref() == Some(APPLE_TOOLCHAIN_TEAM_ID)
                    && sig
                        .identifier
                        .as_deref()
                        .is_some_and(|i| i.starts_with("com.apple.dt.runtime.swift"))
            })
        })
}

/// Pick the source file for every `Frameworks/libswift*.dylib`: from `runtime_dir` when given
/// (the toolchain originals), otherwise the bundle's own copy, which must still be
/// [`is_apple_toolchain_signed`]. Returns `(file name, source path)`, sorted.
fn swift_support_sources(app: &Path, runtime_dir: Option<&Path>) -> Result<Vec<(String, PathBuf)>> {
    let mut names = Vec::new();
    for e in std::fs::read_dir(app.join("Frameworks"))? {
        let n = e?.file_name().to_string_lossy().into_owned();
        if n.starts_with("libswift") && n.ends_with(".dylib") {
            names.push(n);
        }
    }
    names.sort();
    let mut out = Vec::new();
    let mut resigned = Vec::new();
    for n in names {
        let src = match runtime_dir {
            Some(dir) => find_toolchain_dylib(dir, &n)?.ok_or_else(|| {
                Error::Config(format!(
                    "SwiftSupport: {n} is not in {} (looked for <dir>/{n} and \
                     <dir>/usr/lib/swift*/iphoneos/{n})",
                    dir.display()
                ))
            })?,
            None => app.join("Frameworks").join(&n),
        };
        if !is_apple_toolchain_signed(&std::fs::read(&src)?) {
            resigned.push(src.display().to_string());
        }
        out.push((n, src));
    }
    if !resigned.is_empty() {
        let hint = if runtime_dir.is_some() {
            "these toolchain files do not carry Apple's signature"
        } else {
            "the app's copies were re-signed (or are unsigned), so they no longer match the \
             toolchain originals; set swift_runtime_dir to the SDK's \
             Toolchains/XcodeDefault.xctoolchain (or its usr/lib/swift*/iphoneos)"
        };
        return Err(Error::Config(format!(
            "SwiftSupport needs Apple-signed Swift runtime dylibs, but {hint}:\n  - {}",
            resigned.join("\n  - ")
        )));
    }
    Ok(out)
}

fn find_toolchain_dylib(dir: &Path, name: &str) -> Result<Option<PathBuf>> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Ok(Some(direct));
    }
    let lib = dir.join("usr/lib");
    if !lib.is_dir() {
        return Ok(None);
    }
    let mut cands = Vec::new();
    for e in std::fs::read_dir(&lib)? {
        let e = e?;
        if e.file_name().to_string_lossy().starts_with("swift") {
            let p = e.path().join("iphoneos").join(name);
            if p.is_file() {
                cands.push(p);
            }
        }
    }
    cands.sort();
    Ok(cands.into_iter().next())
}

/// Warnings when an extension's App Group / keychain-group entitlements share nothing with
/// the app's: a widget or share extension normally reaches the app's data through a shared
/// group, and mismatched groups break that at runtime. Not an error: an extension may
/// legitimately use fewer (or no) groups.
pub fn shared_group_warnings(
    app: &plist::Dictionary,
    ext: &plist::Dictionary,
    ext_rel: &str,
) -> Vec<String> {
    let strings = |d: &plist::Dictionary, k: &str| -> Vec<String> {
        d.get(k)
            .and_then(plist::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(plist::Value::as_string)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    for key in [
        "com.apple.security.application-groups",
        "keychain-access-groups",
    ] {
        let (a, e) = (strings(app, key), strings(ext, key));
        if key == "keychain-access-groups" {
            // Every bundle has its own default keychain group; only compare extra groups.
            let own = |d: &plist::Dictionary| {
                d.get("application-identifier")
                    .and_then(plist::Value::as_string)
                    .map(str::to_owned)
            };
            let (ao, eo) = (own(app), own(ext));
            let a: Vec<&String> = a.iter().filter(|g| Some(*g) != ao.as_ref()).collect();
            let e: Vec<&String> = e.iter().filter(|g| Some(*g) != eo.as_ref()).collect();
            if !a.is_empty() && !e.is_empty() && !e.iter().any(|g| a.contains(g)) {
                out.push(format!(
                    "{ext_rel}: {key} {e:?} shares no group with the app's {a:?}"
                ));
            } else if let Some(x) = e.iter().find(|g| !a.contains(g)) {
                if !a.is_empty() {
                    out.push(format!("{ext_rel}: {key} has {x} that the app does not"));
                }
            }
            continue;
        }
        if !a.is_empty() && e.is_empty() {
            out.push(format!(
                "{ext_rel}: signed without {key} while the app has {a:?}; pass the extension's \
                 .entitlements in extension_entitlements if it uses a shared container"
            ));
        } else if let Some(x) = e.iter().find(|g| !a.contains(g)) {
            out.push(format!("{ext_rel}: {key} has {x} that the app does not"));
        }
    }
    out
}

/// `SwiftSupport/iphoneos/` is needed when the app bundles Swift runtime dylibs and targets
/// an OS below 26 (rules_apple apple/internal/partials/swift_dylibs.bzl:64-80,146-155,205-235;
/// missing → ITMS-90426, https://developer.apple.com/forums/thread/783746).
pub fn needs_swift_support(minimum_os: &str, app: &Path) -> Result<bool> {
    if parse_version(minimum_os).is_some_and(|v| v.0 >= 26) {
        return Ok(false);
    }
    let fw = app.join("Frameworks");
    if !fw.is_dir() {
        return Ok(false);
    }
    for e in std::fs::read_dir(fw)? {
        let n = e?.file_name();
        let n = n.to_string_lossy();
        if n.starts_with("libswift") && n.ends_with(".dylib") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Join a bundle-relative path, rejecting absolute paths and `..`.
fn safe_join(root: &Path, rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    if rel.is_empty() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(Error::Config(format!(
            "unsafe bundle-relative path {rel:?}"
        )));
    }
    Ok(root.join(p))
}

/// Recursively copy `src` to `dst`, preserving symlinks (as symlinks) and permission bits.
pub fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    std::fs::set_permissions(dst, std::fs::metadata(src)?.permissions())?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let ft = e.file_type()?;
        let to = dst.join(e.file_name());
        if ft.is_symlink() {
            let target = std::fs::read_link(e.path())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &to)?;
            #[cfg(not(unix))]
            return Err(Error::Config(format!(
                "symlink {} unsupported on this OS",
                target.display()
            )));
        } else if ft.is_dir() {
            copy_tree(&e.path(), &to)?;
        } else {
            std::fs::copy(e.path(), &to)?; // copies permission bits too
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Zip (IPA) writer / reader
// ---------------------------------------------------------------------------------------------

/// A minimal, deterministic zip writer/reader for `.ipa` files.
///
/// Format: PKWARE APPNOTE.TXT 6.3.x (https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT)
/// sections 4.3.7 (local header), 4.3.12 (central directory), 4.3.16 (end of central
/// directory), 4.4.2 ("version made by" upper byte 3 = UNIX) and 4.4.15 (external attributes;
/// with UNIX hosts, the high 16 bits are `st_mode`, which is how `zip`/`unzip` keep exec bits and
/// symlinks). Entries are DEFLATE (method 8) except symlinks and empty files (stored). All
/// timestamps are 1980-01-01 00:00 (DOS epoch) so output is reproducible. ZIP64 is not
/// supported: archives over 4 GiB or 65535 entries are refused.
pub mod zipfile {
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};

    use macbox_core::{Error, Result};

    const LOCAL_SIG: u32 = 0x0403_4b50;
    const CENTRAL_SIG: u32 = 0x0201_4b50;
    const EOCD_SIG: u32 = 0x0605_4b50;
    const DOS_DATE_1980_01_01: u16 = (1 << 5) | 1;
    const S_IFDIR: u32 = 0o040000;
    const S_IFREG: u32 = 0o100000;
    const S_IFLNK: u32 = 0o120000;
    const S_IFMT: u32 = 0o170000;

    /// One archive member.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Entry {
        /// Forward-slash path; directories end with `/`.
        pub name: String,
        /// Full `st_mode` (type + permission bits).
        pub mode: u32,
        pub data: Vec<u8>,
    }

    impl Entry {
        pub fn is_dir(&self) -> bool {
            self.mode & S_IFMT == S_IFDIR
        }
        pub fn is_symlink(&self) -> bool {
            self.mode & S_IFMT == S_IFLNK
        }
    }

    /// Collect entries for `roots` (relative to `base`), depth-first, sorted by name.
    pub fn collect(base: &Path, roots: &[&str]) -> Result<Vec<Entry>> {
        let mut out = Vec::new();
        for r in roots {
            collect_rec(base, Path::new(r), &mut out)?;
        }
        Ok(out)
    }

    fn collect_rec(base: &Path, rel: &Path, out: &mut Vec<Entry>) -> Result<()> {
        let full = base.join(rel);
        let md = std::fs::symlink_metadata(&full)?;
        let name = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let perm = mode_bits(&md) & 0o7777;
        if md.file_type().is_symlink() {
            let target = std::fs::read_link(&full)?;
            out.push(Entry {
                name,
                mode: S_IFLNK | 0o755,
                data: target.to_string_lossy().into_owned().into_bytes(),
            });
        } else if md.is_dir() {
            out.push(Entry {
                name: format!("{name}/"),
                mode: S_IFDIR | perm,
                data: Vec::new(),
            });
            let mut kids: Vec<PathBuf> = std::fs::read_dir(&full)?
                .map(|e| e.map(|e| rel.join(e.file_name())))
                .collect::<std::io::Result<_>>()?;
            kids.sort();
            for k in kids {
                collect_rec(base, &k, out)?;
            }
        } else {
            out.push(Entry {
                name,
                mode: S_IFREG | perm,
                data: std::fs::read(&full)?,
            });
        }
        Ok(())
    }

    #[cfg(unix)]
    fn mode_bits(md: &std::fs::Metadata) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        md.permissions().mode()
    }
    #[cfg(not(unix))]
    fn mode_bits(md: &std::fs::Metadata) -> u32 {
        if md.is_dir() {
            0o755
        } else {
            0o644
        }
    }

    /// Zip `roots` (paths relative to `base`) into `out`.
    pub fn write_zip(base: &Path, roots: &[&str], out: &Path) -> Result<()> {
        let entries = collect(base, roots)?;
        let f = std::fs::File::create(out)?;
        let mut w = std::io::BufWriter::new(f);
        write_entries(&entries, &mut w)?;
        w.flush()?;
        Ok(())
    }

    fn too_big() -> Error {
        Error::Config("ipa too large for a non-ZIP64 archive (4 GiB / 65535 entries)".into())
    }

    /// Serialize entries as a zip archive.
    pub fn write_entries(entries: &[Entry], w: &mut impl Write) -> Result<()> {
        if entries.len() > 0xffff {
            return Err(too_big());
        }
        let mut central = Vec::new();
        let mut offset: u64 = 0;
        for e in entries {
            let crc = crc32fast::hash(&e.data);
            let (method, body): (u16, Vec<u8>) = if e.is_dir()
                || e.is_symlink()
                || e.data.is_empty()
            {
                (0, e.data.clone())
            } else {
                let mut enc =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                enc.write_all(&e.data)?;
                (8, enc.finish()?)
            };
            let name = e.name.as_bytes();
            let (csize, usize_) = (
                u32::try_from(body.len()).map_err(|_| too_big())?,
                u32::try_from(e.data.len()).map_err(|_| too_big())?,
            );
            let local_off = u32::try_from(offset).map_err(|_| too_big())?;
            let flags: u16 = 0x0800; // UTF-8 names
            let mut h = Vec::with_capacity(30 + name.len());
            h.extend(LOCAL_SIG.to_le_bytes());
            h.extend(20u16.to_le_bytes());
            h.extend(flags.to_le_bytes());
            h.extend(method.to_le_bytes());
            h.extend(0u16.to_le_bytes());
            h.extend(DOS_DATE_1980_01_01.to_le_bytes());
            h.extend(crc.to_le_bytes());
            h.extend(csize.to_le_bytes());
            h.extend(usize_.to_le_bytes());
            h.extend((name.len() as u16).to_le_bytes());
            h.extend(0u16.to_le_bytes());
            h.extend(name);
            w.write_all(&h)?;
            w.write_all(&body)?;
            offset += (h.len() + body.len()) as u64;

            let dos_attr: u32 = if e.is_dir() { 0x10 } else { 0 };
            central.extend(CENTRAL_SIG.to_le_bytes());
            central.extend(((3u16 << 8) | 20).to_le_bytes()); // made by UNIX, spec 2.0
            central.extend(20u16.to_le_bytes());
            central.extend(flags.to_le_bytes());
            central.extend(method.to_le_bytes());
            central.extend(0u16.to_le_bytes());
            central.extend(DOS_DATE_1980_01_01.to_le_bytes());
            central.extend(crc.to_le_bytes());
            central.extend(csize.to_le_bytes());
            central.extend(usize_.to_le_bytes());
            central.extend((name.len() as u16).to_le_bytes());
            central.extend(0u16.to_le_bytes()); // extra
            central.extend(0u16.to_le_bytes()); // comment
            central.extend(0u16.to_le_bytes()); // disk
            central.extend(0u16.to_le_bytes()); // internal attrs
            central.extend(((e.mode << 16) | dos_attr).to_le_bytes());
            central.extend(local_off.to_le_bytes());
            central.extend(name);
        }
        let cd_off = u32::try_from(offset).map_err(|_| too_big())?;
        let cd_len = u32::try_from(central.len()).map_err(|_| too_big())?;
        w.write_all(&central)?;
        let mut eocd = Vec::with_capacity(22);
        eocd.extend(EOCD_SIG.to_le_bytes());
        eocd.extend(0u16.to_le_bytes());
        eocd.extend(0u16.to_le_bytes());
        eocd.extend((entries.len() as u16).to_le_bytes());
        eocd.extend((entries.len() as u16).to_le_bytes());
        eocd.extend(cd_len.to_le_bytes());
        eocd.extend(cd_off.to_le_bytes());
        eocd.extend(0u16.to_le_bytes());
        w.write_all(&eocd)?;
        Ok(())
    }

    fn rd16(d: &[u8], o: usize) -> Result<u16> {
        d.get(o..o + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .ok_or_else(bad)
    }
    fn rd32(d: &[u8], o: usize) -> Result<u32> {
        d.get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(bad)
    }
    fn bad() -> Error {
        Error::Config("malformed zip archive".into())
    }

    /// Read every entry of a zip archive (stored or DEFLATE), verifying CRC-32.
    pub fn read_entries(data: &[u8]) -> Result<Vec<Entry>> {
        let min = data.len().saturating_sub(22 + 0xffff);
        let eocd = (min..=data.len().saturating_sub(22))
            .rev()
            .find(|&i| rd32(data, i).ok() == Some(EOCD_SIG))
            .ok_or_else(|| {
                Error::Config("not a zip archive (no end-of-central-directory)".into())
            })?;
        let count = rd16(data, eocd + 10)? as usize;
        let mut p = rd32(data, eocd + 16)? as usize;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            if rd32(data, p)? != CENTRAL_SIG {
                return Err(bad());
            }
            let made_by = rd16(data, p + 4)?;
            let method = rd16(data, p + 10)?;
            let crc = rd32(data, p + 16)?;
            let csize = rd32(data, p + 20)? as usize;
            let usize_ = rd32(data, p + 24)? as usize;
            let nlen = rd16(data, p + 28)? as usize;
            let xlen = rd16(data, p + 30)? as usize;
            let clen = rd16(data, p + 32)? as usize;
            let ext = rd32(data, p + 38)?;
            let loff = rd32(data, p + 42)? as usize;
            let name = String::from_utf8_lossy(data.get(p + 46..p + 46 + nlen).ok_or_else(bad)?)
                .into_owned();
            p += 46 + nlen + xlen + clen;
            if rd32(data, loff)? != LOCAL_SIG {
                return Err(bad());
            }
            let start =
                loff + 30 + rd16(data, loff + 26)? as usize + rd16(data, loff + 28)? as usize;
            let raw = data.get(start..start + csize).ok_or_else(bad)?;
            let body = match method {
                0 => raw.to_vec(),
                8 => {
                    let mut v = Vec::with_capacity(usize_);
                    flate2::read::DeflateDecoder::new(raw).read_to_end(&mut v)?;
                    v
                }
                m => {
                    return Err(Error::Config(format!(
                        "zip entry {name}: unsupported method {m}"
                    )))
                }
            };
            if body.len() != usize_ || crc32fast::hash(&body) != crc {
                return Err(Error::Config(format!(
                    "zip entry {name}: size/CRC mismatch"
                )));
            }
            let mut mode = if made_by >> 8 == 3 { ext >> 16 } else { 0 };
            if mode & S_IFMT == 0 {
                mode |= if name.ends_with('/') {
                    S_IFDIR | 0o755
                } else {
                    S_IFREG | 0o644
                };
            }
            out.push(Entry {
                name,
                mode,
                data: body,
            });
        }
        Ok(out)
    }

    /// Extract `data` into `dest`, refusing absolute paths, `..`, symlinks that point
    /// outside the archive root, entries whose path goes through a symlink an earlier entry
    /// created (a chain of individually "inside" links can otherwise reach outside `dest`),
    /// and entries whose path already exists (a file written over a symlink would follow it).
    pub fn extract(data: &[u8], dest: &Path) -> Result<()> {
        for e in read_entries(data)? {
            let rel = Path::new(e.name.trim_end_matches('/'));
            if e.name.starts_with('/')
                || rel.as_os_str().is_empty()
                || rel
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                return Err(Error::Config(format!("unsafe zip entry path {:?}", e.name)));
            }
            // Every existing ancestor under `dest` must be a real directory, never a symlink.
            let mut cur = dest.to_path_buf();
            let comps: Vec<_> = rel.components().collect();
            for c in &comps[..comps.len() - 1] {
                cur.push(c);
                match std::fs::symlink_metadata(&cur) {
                    Ok(m) if m.file_type().is_symlink() => {
                        return Err(Error::Config(format!(
                            "zip entry {} goes through a symlink",
                            e.name
                        )))
                    }
                    Ok(m) if !m.is_dir() => {
                        return Err(Error::Config(format!(
                            "zip entry {}: a parent path is not a directory",
                            e.name
                        )))
                    }
                    Ok(_) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
                    Err(err) => return Err(err.into()),
                }
            }
            let to = dest.join(rel);
            let existing = match std::fs::symlink_metadata(&to) {
                Ok(m) => Some(m),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) => return Err(err.into()),
            };
            if e.is_dir() {
                match existing {
                    Some(m) if m.is_dir() => {}
                    Some(_) => {
                        return Err(Error::Config(format!(
                            "zip directory entry {} collides with an earlier entry",
                            e.name
                        )))
                    }
                    None => std::fs::create_dir_all(&to)?,
                }
                continue;
            }
            if existing.is_some() {
                return Err(Error::Config(format!("duplicate zip entry {}", e.name)));
            }
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if e.is_symlink() {
                let target = String::from_utf8_lossy(&e.data).into_owned();
                let depth = rel.components().count() - 1;
                if !symlink_stays_inside(&target, depth) {
                    return Err(Error::Config(format!(
                        "zip symlink {} escapes the archive: {target}",
                        e.name
                    )));
                }
                #[cfg(unix)]
                std::os::unix::fs::symlink(&target, &to)?;
            } else {
                {
                    use std::io::Write as _;
                    // create_new: never follow or overwrite something at `to`.
                    let mut f = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&to)?;
                    f.write_all(&e.data)?;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&to, std::fs::Permissions::from_mode(e.mode & 0o777))?;
                }
            }
        }
        Ok(())
    }

    fn symlink_stays_inside(target: &str, depth: usize) -> bool {
        if target.starts_with('/') {
            return false;
        }
        let mut d = depth as isize;
        for c in target.split('/') {
            match c {
                ".." => d -= 1,
                "" | "." => {}
                _ => d += 1,
            }
            if d < 0 {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    //! Synthetic Mach-O, profile and bundle builders shared by package and preflight tests.

    use super::*;

    /// Options for a synthetic 64-bit Mach-O slice.
    #[derive(Debug, Clone)]
    pub struct FakeMachO {
        pub cpu_type: u32,
        pub cpu_subtype: u32,
        pub file_type: u32,
        pub platform: Option<u32>,
        pub minos: u32,
        pub sdk: u32,
        pub sections: Vec<(&'static str, &'static str)>,
        pub dylibs: Vec<&'static str>,
        pub entitlements_xml: Option<String>,
        pub team_id: Option<&'static str>,
        pub cms: bool,
        /// CMS blob body written when `cms` is set (empty = an empty, ad-hoc-style blob).
        pub cms_body: Vec<u8>,
        /// Designated requirement expression (see [`dr_anchor_apple_generic`]); written as a
        /// RequirementSet blob in slot 2 when set.
        pub requirement: Option<Vec<u8>>,
        /// Sections with contents: `(segment, section, bytes)`. Unlike `sections`, these get
        /// a real file offset and size.
        pub section_data: Vec<(&'static str, &'static str, &'static [u8])>,
        /// CodeDirectory identifier.
        pub identifier: &'static str,
        pub extra_strings: Vec<&'static str>,
    }

    /// `identifier "<id>" and anchor apple generic and certificate leaf[subject.CN] =
    /// "Apple Distribution: Example (TEAM123456)"`, encoded as a requirement expression
    /// (the shape Xcode and rcodesign write for Apple-issued certificates).
    pub fn dr_anchor_apple_generic(id: &str) -> Vec<u8> {
        let mut e = Vec::new();
        e.extend(6u32.to_be_bytes()); // and
        req_data(&mut e, 2, id.as_bytes()); // identifier
        e.extend(6u32.to_be_bytes()); // and
        e.extend(15u32.to_be_bytes()); // anchor apple generic
        e.extend(11u32.to_be_bytes()); // certificate field
        e.extend(0i32.to_be_bytes()); // leaf
        put_data(&mut e, b"subject.CN");
        e.extend(1u32.to_be_bytes()); // match equal
        put_data(&mut e, b"Apple Distribution: Example (TEAM123456)");
        e
    }

    /// `identifier "<id>" and certificate root = H"<20 bytes>"`: what rcodesign writes for a
    /// self-signed certificate (apple-codesign policy.rs:340-372).
    pub fn dr_certificate_root_hash(id: &str) -> Vec<u8> {
        let mut e = Vec::new();
        e.extend(6u32.to_be_bytes());
        req_data(&mut e, 2, id.as_bytes());
        e.extend(4u32.to_be_bytes()); // anchor certificate hash
        e.extend((-1i32).to_be_bytes()); // root
        put_data(&mut e, &[0xab; 20]);
        e
    }

    fn put_data(e: &mut Vec<u8>, d: &[u8]) {
        e.extend((d.len() as u32).to_be_bytes());
        e.extend(d);
        e.resize(e.len().div_ceil(4) * 4, 0);
    }

    fn req_data(e: &mut Vec<u8>, op: u32, d: &[u8]) {
        e.extend(op.to_be_bytes());
        put_data(e, d);
    }

    /// Apple Root CA (public certificate, DER), as apple-codesign ships it.
    pub const APPLE_ROOT_CA_DER: &[u8] = include_bytes!("../tests/fixtures/apple-root-ca.cer");

    /// A certificate-shaped DER blob (`SEQUENCE { SEQUENCE {...} ... }`) standing in for a
    /// self-signed leaf certificate.
    pub fn fake_cert_der(tag: u8) -> Vec<u8> {
        let tbs_len: u16 = 300;
        let mut c = vec![0x30, 0x82];
        c.extend((tbs_len + 4).to_be_bytes());
        c.extend([0x30, 0x82]);
        c.extend(tbs_len.to_be_bytes());
        c.extend(std::iter::repeat_n(tag, usize::from(tbs_len)));
        c
    }

    /// A CMS-like blob in Apple's indefinite-length BER shape (`30 80 06 09 <signedData> a0 80
    /// 30 80 ... a0 80 <certs> 00 00 ...`) carrying `certs`.
    pub fn fake_cms(certs: &[&[u8]]) -> Vec<u8> {
        let mut v = vec![
            0x30, 0x80, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02, 0xa0,
            0x80, 0x30, 0x80, 0x02, 0x01, 0x01, 0x31, 0x00, 0xa0, 0x80,
        ];
        for c in certs {
            v.extend(*c);
        }
        v.extend([0; 8]);
        v
    }

    /// A fake Swift runtime dylib carrying the signature fields Apple's toolchain copies have
    /// (see [`APPLE_TOOLCHAIN_TEAM_ID`]).
    pub fn apple_swift_dylib() -> Vec<u8> {
        FakeMachO {
            file_type: 6,
            team_id: Some(APPLE_TOOLCHAIN_TEAM_ID),
            cms: true,
            cms_body: b"..Apple Inc...Software Signing..".to_vec(),
            identifier: "com.apple.dt.runtime.swiftConcurrency",
            ..Default::default()
        }
        .build()
    }

    impl Default for FakeMachO {
        fn default() -> Self {
            Self {
                cpu_type: CPU_TYPE_ARM64,
                cpu_subtype: 0,
                file_type: MH_EXECUTE,
                platform: Some(PLATFORM_IOS),
                minos: 17 << 16,
                sdk: (26 << 16) | (1 << 8),
                sections: vec![("__TEXT", "__text")],
                dylibs: vec!["/usr/lib/libSystem.B.dylib"],
                entitlements_xml: None,
                team_id: None,
                cms: false,
                cms_body: b"fake-cms".to_vec(),
                requirement: None,
                section_data: vec![],
                identifier: "com.example.app",
                extra_strings: vec![],
            }
        }
    }

    fn pad8(v: &mut Vec<u8>) {
        v.resize(v.len().div_ceil(8) * 8, 0);
    }

    impl FakeMachO {
        pub fn build(&self) -> Vec<u8> {
            let mut cmds: Vec<Vec<u8>> = Vec::new();
            if let Some(p) = self.platform {
                let mut c = Vec::new();
                for x in [LC_BUILD_VERSION, 24, p, self.minos, self.sdk, 0] {
                    c.extend(x.to_le_bytes());
                }
                cmds.push(c);
            }
            let mut segs: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for (seg, sect) in &self.sections {
                segs.entry(seg).or_default().push(sect);
            }
            for (seg, sects) in segs {
                let mut c = Vec::new();
                c.extend(LC_SEGMENT_64.to_le_bytes());
                c.extend(((72 + 80 * sects.len()) as u32).to_le_bytes());
                let mut name = [0u8; 16];
                name[..seg.len()].copy_from_slice(seg.as_bytes());
                c.extend(name);
                c.extend([0u8; 32]); // vmaddr, vmsize, fileoff, filesize
                c.extend([0u8; 8]); // maxprot, initprot
                c.extend((sects.len() as u32).to_le_bytes());
                c.extend(0u32.to_le_bytes());
                for s in sects {
                    let mut sn = [0u8; 16];
                    sn[..s.len()].copy_from_slice(s.as_bytes());
                    c.extend(sn);
                    c.extend(name);
                    c.extend([0u8; 48]);
                }
                cmds.push(c);
            }
            let data_cmd_index = if self.section_data.is_empty() {
                None
            } else {
                // One extra segment-less LC_SEGMENT_64 per (segment, section) with contents;
                // offsets are patched once the header size is known.
                let mut c = Vec::new();
                for (i, (seg, sect, _)) in self.section_data.iter().enumerate() {
                    if i == 0 {
                        c.extend(LC_SEGMENT_64.to_le_bytes());
                        c.extend(((72 + 80 * self.section_data.len()) as u32).to_le_bytes());
                        let mut name = [0u8; 16];
                        name[..seg.len()].copy_from_slice(seg.as_bytes());
                        c.extend(name);
                        c.extend([0u8; 32]);
                        c.extend([0u8; 8]);
                        c.extend((self.section_data.len() as u32).to_le_bytes());
                        c.extend(0u32.to_le_bytes());
                    }
                    let mut sn = [0u8; 16];
                    sn[..sect.len()].copy_from_slice(sect.as_bytes());
                    c.extend(sn);
                    let mut name = [0u8; 16];
                    name[..seg.len()].copy_from_slice(seg.as_bytes());
                    c.extend(name);
                    c.extend([0u8; 48]);
                }
                cmds.push(c);
                Some(cmds.len() - 1)
            };
            for d in &self.dylibs {
                let mut c = Vec::new();
                c.extend(LC_LOAD_DYLIB.to_le_bytes());
                c.extend(0u32.to_le_bytes()); // size patched below
                c.extend(24u32.to_le_bytes());
                c.extend([0u8; 12]);
                c.extend(d.as_bytes());
                c.push(0);
                pad8(&mut c);
                let n = c.len() as u32;
                c[4..8].copy_from_slice(&n.to_le_bytes());
                cmds.push(c);
            }
            let has_sig = self.entitlements_xml.is_some() || self.team_id.is_some() || self.cms;
            let sig_cmd_index = if has_sig {
                cmds.push(vec![0; 16]);
                Some(cmds.len() - 1)
            } else {
                None
            };
            let sizeofcmds: usize = cmds.iter().map(Vec::len).sum();
            let mut out = Vec::new();
            for x in [
                MH_MAGIC_64,
                self.cpu_type,
                self.cpu_subtype,
                self.file_type,
                cmds.len() as u32,
                sizeofcmds as u32,
                0,
                0,
            ] {
                out.extend(x.to_le_bytes());
            }
            let cmds_start = out.len();
            for c in &cmds {
                out.extend(c);
            }
            for s in &self.extra_strings {
                out.push(0);
                out.extend(s.as_bytes());
                out.push(0);
            }
            if let Some(i) = data_cmd_index {
                let cmd_off: usize = cmds_start + cmds[..i].iter().map(Vec::len).sum::<usize>();
                for (k, (_, _, bytes)) in self.section_data.iter().enumerate() {
                    pad8(&mut out);
                    let data_off = out.len();
                    out.extend(*bytes);
                    let so = cmd_off + 72 + k * 80;
                    out[so + 40..so + 48].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
                    out[so + 48..so + 52].copy_from_slice(&(data_off as u32).to_le_bytes());
                }
            }
            pad8(&mut out);
            if let Some(i) = sig_cmd_index {
                let sig = self.signature_blob();
                let off: usize = cmds_start + cmds[..i].iter().map(Vec::len).sum::<usize>();
                let mut c = Vec::new();
                for x in [LC_CODE_SIGNATURE, 16, out.len() as u32, sig.len() as u32] {
                    c.extend(x.to_le_bytes());
                }
                out[off..off + 16].copy_from_slice(&c);
                out.extend(sig);
            }
            out
        }

        fn signature_blob(&self) -> Vec<u8> {
            let mut blobs: Vec<(u32, Vec<u8>)> = Vec::new();
            // CodeDirectory v0x20400 with identifier + team.
            let mut cd = vec![0u8; 88];
            cd[0..4].copy_from_slice(&CSMAGIC_CODEDIRECTORY.to_be_bytes());
            cd[8..12].copy_from_slice(&0x20400u32.to_be_bytes());
            let ident_off = cd.len() as u32;
            cd.extend(self.identifier.as_bytes());
            cd.push(0);
            cd[20..24].copy_from_slice(&ident_off.to_be_bytes());
            if let Some(t) = self.team_id {
                let to = cd.len() as u32;
                cd.extend(t.as_bytes());
                cd.push(0);
                cd[48..52].copy_from_slice(&to.to_be_bytes());
            }
            let n = cd.len() as u32;
            cd[4..8].copy_from_slice(&n.to_be_bytes());
            blobs.push((CSSLOT_CODEDIRECTORY, cd));
            if let Some(x) = &self.entitlements_xml {
                let mut b = Vec::new();
                b.extend(CSMAGIC_EMBEDDED_ENTITLEMENTS.to_be_bytes());
                b.extend(((8 + x.len()) as u32).to_be_bytes());
                b.extend(x.as_bytes());
                blobs.push((CSSLOT_ENTITLEMENTS, b));
            }
            let mut w = Vec::new();
            w.extend(CSMAGIC_BLOBWRAPPER.to_be_bytes());
            if let Some(expr) = &self.requirement {
                // RequirementSet { count 1, (designated, off 20) } → Requirement { kind 1, expr }.
                let mut req = Vec::new();
                req.extend(CSMAGIC_REQUIREMENT.to_be_bytes());
                req.extend(((12 + expr.len()) as u32).to_be_bytes());
                req.extend(1u32.to_be_bytes());
                req.extend(expr);
                let mut set = Vec::new();
                set.extend(CSMAGIC_REQUIREMENTS.to_be_bytes());
                set.extend(((20 + req.len()) as u32).to_be_bytes());
                set.extend(1u32.to_be_bytes());
                set.extend(REQUIREMENT_TYPE_DESIGNATED.to_be_bytes());
                set.extend(20u32.to_be_bytes());
                set.extend(req);
                blobs.push((CSSLOT_REQUIREMENTS, set));
            }
            let body: &[u8] = if self.cms { &self.cms_body } else { b"" };
            w.extend(((8 + body.len()) as u32).to_be_bytes());
            w.extend(body);
            blobs.push((CSSLOT_SIGNATURESLOT, w));

            let header = 12 + 8 * blobs.len();
            let mut out = Vec::new();
            out.extend(CSMAGIC_EMBEDDED_SIGNATURE.to_be_bytes());
            out.extend(0u32.to_be_bytes());
            out.extend((blobs.len() as u32).to_be_bytes());
            let mut off = header;
            for (ty, b) in &blobs {
                out.extend(ty.to_be_bytes());
                out.extend((off as u32).to_be_bytes());
                off += b.len();
            }
            for (_, b) in &blobs {
                out.extend(b);
            }
            let n = out.len() as u32;
            out[4..8].copy_from_slice(&n.to_be_bytes());
            out
        }
    }

    /// Wrap thin slices into a fat (universal) binary.
    pub fn fat(slices: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(FAT_MAGIC.to_be_bytes());
        out.extend((slices.len() as u32).to_be_bytes());
        let mut off = 4096usize;
        let mut layout = Vec::new();
        for s in slices {
            layout.push((off, s.len()));
            off = (off + s.len()).div_ceil(4096) * 4096;
        }
        for (s, (o, l)) in slices.iter().zip(&layout) {
            let cpu = u32::from_le_bytes(s[4..8].try_into().unwrap());
            let sub = u32::from_le_bytes(s[8..12].try_into().unwrap());
            for x in [cpu, sub, *o as u32, *l as u32, 12] {
                out.extend(x.to_be_bytes());
            }
        }
        for (s, (o, _)) in slices.iter().zip(&layout) {
            out.resize(*o, 0);
            out.extend(s);
        }
        out
    }

    /// A fake `.mobileprovision`: CMS-looking junk around an XML plist.
    pub fn profile_bytes(
        app_id: &str,
        devices: bool,
        get_task_allow: bool,
        expires: &str,
    ) -> Vec<u8> {
        let devices = if devices {
            "<key>ProvisionedDevices</key><array><string>00008110-000000000000001E</string></array>"
        } else {
            ""
        };
        let beta = if get_task_allow {
            ""
        } else {
            "<key>beta-reports-active</key><true/>"
        };
        let gta = if get_task_allow {
            "<true/>"
        } else {
            "<false/>"
        };
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>AppIDName</key><string>Test</string>
<key>ApplicationIdentifierPrefix</key><array><string>TEAM123456</string></array>
<key>CreationDate</key><date>2026-01-01T00:00:00Z</date>
<key>Platform</key><array><string>iOS</string></array>
<key>Entitlements</key><dict>
<key>application-identifier</key><string>{app_id}</string>
<key>com.apple.developer.team-identifier</key><string>TEAM123456</string>
<key>get-task-allow</key>{gta}
{beta}
<key>keychain-access-groups</key><array><string>TEAM123456.*</string></array>
<key>aps-environment</key><string>production</string>
<key>com.apple.developer.associated-domains</key><string>*</string>
</dict>
<key>ExpirationDate</key><date>{expires}</date>
<key>Name</key><string>Test App Store</string>
{devices}
<key>TeamIdentifier</key><array><string>TEAM123456</string></array>
<key>TeamName</key><string>Example Team</string>
<key>UUID</key><string>11111111-2222-3333-4444-555555555555</string>
</dict></plist>"#
        );
        let mut v = vec![0x30, 0x82, 0x1f, 0x00, 0x06, 0x09, 0x2a, 0x86, 0x48]; // DER-ish prefix
        v.extend(xml.as_bytes());
        v.extend([0xa0, 0x82, 0x0b, 0xff, 0x30, 0x82]); // trailing "signature"
        v
    }

    /// `profile` (from [`profile_bytes`]) with a `DeveloperCertificates` array of `certs`.
    pub fn profile_with_certs(profile: &[u8], certs: &[&[u8]]) -> Vec<u8> {
        use base64::Engine as _;
        let mut arr = String::from("<key>DeveloperCertificates</key><array>");
        for c in certs {
            arr.push_str("<data>");
            arr.push_str(&base64::engine::general_purpose::STANDARD.encode(c));
            arr.push_str("</data>");
        }
        arr.push_str("</array>\n</dict></plist>");
        let at = profile
            .windows(b"</dict></plist>".len())
            .position(|w| w == b"</dict></plist>")
            .expect("profile end");
        let mut v = profile[..at].to_vec();
        v.extend(arr.as_bytes());
        v.extend(&profile[at + b"</dict></plist>".len()..]);
        v
    }

    /// Write a minimal iOS app bundle and return its path.
    pub fn write_app(
        dir: &Path,
        name: &str,
        extra_info: &[(&str, plist::Value)],
        exe: &[u8],
    ) -> PathBuf {
        let app = dir.join(format!("{name}.app"));
        std::fs::create_dir_all(&app).unwrap();
        let mut d = plist::Dictionary::new();
        d.insert("CFBundleIdentifier".into(), "com.example.app".into());
        d.insert("CFBundleExecutable".into(), name.into());
        d.insert("CFBundleName".into(), name.into());
        d.insert("CFBundlePackageType".into(), "APPL".into());
        d.insert("CFBundleShortVersionString".into(), "1.2.3".into());
        d.insert("CFBundleVersion".into(), "45".into());
        d.insert("MinimumOSVersion".into(), "17.0".into());
        d.insert(
            "CFBundleSupportedPlatforms".into(),
            plist::Value::Array(vec!["iPhoneOS".into()]),
        );
        d.insert(
            "UIRequiredDeviceCapabilities".into(),
            plist::Value::Array(vec!["arm64".into()]),
        );
        d.insert("LSRequiresIPhoneOS".into(), true.into());
        d.insert(
            "UIDeviceFamily".into(),
            plist::Value::Array(vec![1.into(), 2.into()]),
        );
        d.insert(
            "UISupportedInterfaceOrientations~ipad".into(),
            plist::Value::Array(vec!["UIInterfaceOrientationPortrait".into()]),
        );
        d.insert(
            "UILaunchScreen".into(),
            plist::Value::Dictionary(Default::default()),
        );
        for (k, v) in extra_info {
            d.insert((*k).into(), v.clone());
        }
        plist::Value::Dictionary(d)
            .to_file_xml(app.join("Info.plist"))
            .unwrap();
        std::fs::write(app.join(name), exe).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(app.join(name), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        app
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn profile_parse_and_kind() {
        let p = ProvisioningProfile::parse(&profile_bytes(
            "TEAM123456.com.example.app",
            false,
            false,
            "2030-01-01T00:00:00Z",
        ))
        .unwrap();
        assert_eq!(p.kind(), ProfileKind::AppStore);
        assert_eq!(p.team_id(), Some("TEAM123456"));
        assert_eq!(p.app_id_prefix(), Some("TEAM123456"));
        assert!(p.matches_bundle_id("com.example.app"));
        assert!(!p.matches_bundle_id("com.example.other"));
        assert!(p.beta_reports_active());
        assert!(!p.is_expired_at(SystemTime::now()));
        assert_eq!(p.platforms, vec!["iOS"]);
        assert!(p.raw.starts_with(&[0x30, 0x82]));

        let dev = ProvisioningProfile::parse(&profile_bytes(
            "TEAM123456.*",
            true,
            true,
            "2020-01-01T00:00:00Z",
        ))
        .unwrap();
        assert_eq!(dev.kind(), ProfileKind::Development);
        assert!(dev.is_expired_at(SystemTime::now()));
        assert!(dev.matches_bundle_id("anything.at.all"));
        let adhoc = ProvisioningProfile::parse(&profile_bytes(
            "TEAM123456.*",
            true,
            false,
            "2030-01-01T00:00:00Z",
        ))
        .unwrap();
        assert_eq!(adhoc.kind(), ProfileKind::AdHoc);

        assert!(ProvisioningProfile::parse(b"\x30\x82 no plist here").is_err());
        assert!(check_profile_for(&dev, "x", SystemTime::now()).is_err());
        assert!(check_profile_for(&p, "com.example.app", SystemTime::now()).is_ok());
    }

    #[test]
    fn xcode_default_entitlements_file_signs_profile_environment() {
        // What Xcode writes when Push Notifications and iCloud (CloudKit) are enabled.
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("Demo.entitlements");
        std::fs::write(
            &f,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>aps-environment</key>
	<string>development</string>
	<key>com.apple.developer.icloud-container-environment</key>
	<string>Development</string>
	<key>com.apple.developer.icloud-container-identifiers</key>
	<array>
		<string>iCloud.com.example.app</string>
	</array>
</dict>
</plist>
"#,
        )
        .unwrap();
        let req = read_plist_dict(&f).unwrap();
        let mut p = ProvisioningProfile::parse(&profile_bytes(
            "TEAM123456.com.example.app",
            false,
            false,
            "2030-01-01T00:00:00Z",
        ))
        .unwrap();
        p.entitlements.insert(
            "com.apple.developer.icloud-container-environment".into(),
            plist::Value::Array(vec!["Development".into(), "Production".into()]),
        );
        p.entitlements.insert(
            "com.apple.developer.icloud-container-identifiers".into(),
            plist::Value::Array(vec!["iCloud.com.example.app".into()]),
        );
        let e = distribution_entitlements(&p, "com.example.app", Some(&req)).unwrap();
        assert_eq!(
            e.get("aps-environment").unwrap().as_string(),
            Some("production")
        );
        assert_eq!(
            e.get("com.apple.developer.icloud-container-environment")
                .unwrap()
                .as_string(),
            Some("Production")
        );
        // Still an error when the profile lacks the capability entirely.
        p.entitlements.remove("aps-environment");
        let err = distribution_entitlements(&p, "com.example.app", Some(&req))
            .unwrap_err()
            .to_string();
        assert!(err.contains("aps-environment"), "{err}");
    }

    #[test]
    fn extension_group_warnings() {
        let groups = |g: &[&str]| {
            let mut d = plist::Dictionary::new();
            d.insert(
                "com.apple.security.application-groups".into(),
                plist::Value::Array(g.iter().map(|x| (*x).into()).collect()),
            );
            d
        };
        let app = groups(&["group.com.example.shared"]);
        assert!(
            shared_group_warnings(&app, &groups(&["group.com.example.shared"]), "W").is_empty()
        );
        let w = shared_group_warnings(&app, &plist::Dictionary::new(), "PlugIns/W.appex");
        assert!(w[0].contains("extension_entitlements"), "{w:?}");
        let w = shared_group_warnings(&app, &groups(&["group.other"]), "W");
        assert!(w[0].contains("group.other"), "{w:?}");
    }

    #[test]
    fn apple_toolchain_signature_heuristic() {
        assert!(is_apple_toolchain_signed(&apple_swift_dylib()));
        // Re-signed by a development signer (user team), ad-hoc, or unsigned: refused.
        let user = FakeMachO {
            file_type: 6,
            team_id: Some("TEAM123456"),
            cms: true,
            identifier: "com.apple.dt.runtime.swiftConcurrency",
            ..Default::default()
        };
        assert!(!is_apple_toolchain_signed(&user.build()));
        let adhoc = FakeMachO {
            file_type: 6,
            team_id: Some(APPLE_TOOLCHAIN_TEAM_ID),
            identifier: "com.apple.dt.runtime.swiftConcurrency",
            cms_body: vec![],
            ..Default::default()
        };
        assert!(!is_apple_toolchain_signed(&adhoc.build()));
        let unsigned = FakeMachO {
            file_type: 6,
            ..Default::default()
        };
        assert!(!is_apple_toolchain_signed(&unsigned.build()));
        // A fat binary needs every slice to pass.
        assert!(!is_apple_toolchain_signed(&fat(&[
            apple_swift_dylib(),
            user.build()
        ])));
    }

    /// Host oracle: the Swift runtime dylibs in this Mac's CommandLineTools (read in place,
    /// never copied) must pass the heuristic. Skipped where they are absent (Linux CI).
    #[test]
    fn host_toolchain_swift_dylibs_pass_heuristic() {
        let root = Path::new("/Library/Developer/CommandLineTools");
        let Ok(Some(p)) = find_toolchain_dylib(root, "libswift_Concurrency.dylib") else {
            eprintln!("skipped: no CommandLineTools Swift iphoneos runtime on this host");
            return;
        };
        assert!(
            is_apple_toolchain_signed(&std::fs::read(&p).unwrap()),
            "{}",
            p.display()
        );
    }

    #[test]
    fn entitlements_from_profile() {
        let p = ProvisioningProfile::parse(&profile_bytes(
            "TEAM123456.*",
            false,
            false,
            "2030-01-01T00:00:00Z",
        ))
        .unwrap();
        let e = distribution_entitlements(&p, "com.example.app", None).unwrap();
        assert_eq!(
            e.get("application-identifier").unwrap().as_string(),
            Some("TEAM123456.com.example.app")
        );
        assert_eq!(e.get("get-task-allow").unwrap().as_boolean(), Some(false));
        assert_eq!(
            e.get("beta-reports-active").unwrap().as_boolean(),
            Some(true)
        );
        assert!(
            !e.contains_key("com.apple.developer.associated-domains"),
            "wildcards not copied"
        );
        assert!(!e.contains_key("aps-environment"), "only requested keys");

        let mut req = plist::Dictionary::new();
        req.insert("aps-environment".into(), "production".into());
        req.insert(
            "keychain-access-groups".into(),
            plist::Value::Array(vec!["TEAM123456.com.example.shared".into()]),
        );
        req.insert(
            "com.apple.developer.associated-domains".into(),
            plist::Value::Array(vec!["applinks:example.com".into()]),
        );
        req.insert("get-task-allow".into(), true.into()); // ignored: forced false
        let e = distribution_entitlements(&p, "com.example.app", Some(&req)).unwrap();
        assert_eq!(
            e.get("aps-environment").unwrap().as_string(),
            Some("production")
        );
        assert_eq!(e.get("get-task-allow").unwrap().as_boolean(), Some(false));
        assert!(e.contains_key("com.apple.developer.associated-domains"));

        // Xcode's project file says `development`; the App Store profile's value is signed.
        let mut xcode_default = plist::Dictionary::new();
        xcode_default.insert("aps-environment".into(), "development".into());
        let e = distribution_entitlements(&p, "com.example.app", Some(&xcode_default)).unwrap();
        assert_eq!(
            e.get("aps-environment").unwrap().as_string(),
            Some("production")
        );
        let mut bad = plist::Dictionary::new();
        bad.insert("aps-environment".into(), plist::Value::Boolean(true));
        assert!(distribution_entitlements(&p, "com.example.app", Some(&bad)).is_err());
        let mut missing = plist::Dictionary::new();
        missing.insert(
            "com.apple.developer.icloud-services".into(),
            plist::Value::Array(vec![]),
        );
        assert!(distribution_entitlements(&p, "com.example.app", Some(&missing)).is_err());

        let explicit = ProvisioningProfile::parse(&profile_bytes(
            "TEAM123456.com.example.app",
            false,
            false,
            "2030-01-01T00:00:00Z",
        ))
        .unwrap();
        assert!(distribution_entitlements(&explicit, "com.example.other", None).is_err());
    }

    #[test]
    fn macho_thin_and_fat() {
        let m = FakeMachO {
            dylibs: vec!["@rpath/libswiftCore.dylib", "/usr/lib/libSystem.B.dylib"],
            entitlements_xml: Some(
                r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>get-task-allow</key><true/></dict></plist>"#.into(),
            ),
            team_id: Some("TEAM123456"),
            cms: true,
            ..Default::default()
        }
        .build();
        assert!(is_macho(&m));
        let s = parse_macho(&m).unwrap();
        assert_eq!(s.len(), 1);
        let s = &s[0];
        assert_eq!(s.arch_name(), "arm64");
        assert_eq!(s.platform, Some(PLATFORM_IOS));
        assert_eq!(s.minos.as_deref(), Some("17.0"));
        assert_eq!(s.sdk.as_deref(), Some("26.1"));
        assert_eq!(
            s.dylibs,
            vec!["@rpath/libswiftCore.dylib", "/usr/lib/libSystem.B.dylib"]
        );
        let sig = s.signature.as_ref().unwrap();
        assert_eq!(sig.team_id.as_deref(), Some("TEAM123456"));
        assert_eq!(sig.identifier.as_deref(), Some("com.example.app"));
        assert!(sig.has_cms);
        assert!(sig.get_task_allow());

        let sim = FakeMachO {
            cpu_type: CPU_TYPE_X86_64,
            platform: Some(PLATFORM_IOSSIMULATOR),
            ..Default::default()
        }
        .build();
        let f = fat(&[m.clone(), sim]);
        assert!(is_macho(&f));
        let fs = parse_macho(&f).unwrap();
        assert_eq!(
            fs.iter().map(MachOSlice::arch_name).collect::<Vec<_>>(),
            vec!["arm64", "x86_64"]
        );
        assert_eq!(fs[1].platform, Some(PLATFORM_IOSSIMULATOR));

        let llvm = FakeMachO {
            sections: vec![("__LLVM", "__bundle"), ("__DATA", TEST_BUILD_SECTION)],
            ..Default::default()
        }
        .build();
        let l = &parse_macho(&llvm).unwrap()[0];
        assert!(l.has_bitcode && l.test_marker);

        // Truncation must error, not panic.
        for cut in [3, 20, 40, m.len() / 2] {
            let _ = parse_macho(&m[..cut]);
        }
        assert!(parse_macho(&m[..40]).is_err());
        assert!(!is_macho(b"\xca\xfe\xba\xbe\x00\x00\x00\x33")); // Java class file
        assert_eq!(fmt_version((26 << 16) | (1 << 8) | 2), "26.1.2");
        assert_eq!(parse_version("26.1"), Some((26, 1, 0)));
        assert_eq!(parse_version("1.2.3.4"), None);
    }

    #[test]
    fn device_problems_detect_test_builds() {
        let dir = tempfile::tempdir().unwrap();
        let good = write_app(dir.path(), "Good", &[], &FakeMachO::default().build());
        let info = read_plist_dict(&good.join("Info.plist")).unwrap();
        assert!(device_build_problems(&good, &info).unwrap().is_empty());

        let mac = FakeMachO {
            cpu_type: CPU_TYPE_X86_64,
            platform: Some(PLATFORM_MACOS),
            ..Default::default()
        }
        .build();
        let d2 = tempfile::tempdir().unwrap();
        let darling = write_app(
            d2.path(),
            "Darling",
            &[(TEST_BUILD_INFO_KEY, true.into())],
            &mac,
        );
        let info = read_plist_dict(&darling.join("Info.plist")).unwrap();
        let p = device_build_problems(&darling, &info).unwrap().join("\n");
        assert!(
            p.contains(TEST_BUILD_INFO_KEY) && p.contains("x86_64") && p.contains("macOS"),
            "{p}"
        );

        let none = FakeMachO {
            platform: None,
            ..Default::default()
        }
        .build();
        let d3 = tempfile::tempdir().unwrap();
        let np = write_app(d3.path(), "NoPlat", &[], &none);
        let info = read_plist_dict(&np.join("Info.plist")).unwrap();
        assert!(device_build_problems(&np, &info)
            .unwrap()
            .join("")
            .contains("no LC_BUILD_VERSION"));
    }

    #[test]
    fn zip_roundtrip_keeps_modes_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let app = write_app(dir.path(), "Z", &[], &FakeMachO::default().build());
        std::fs::create_dir_all(app.join("Frameworks/A.framework")).unwrap();
        std::fs::write(app.join("Frameworks/A.framework/A"), vec![7u8; 10_000]).unwrap();
        std::fs::write(app.join("empty"), b"").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("A.framework/A", app.join("Frameworks/link")).unwrap();
        let base = dir.path().join("stage");
        std::fs::create_dir_all(base.join("Payload")).unwrap();
        copy_tree(&app, &base.join("Payload/Z.app")).unwrap();
        let out = dir.path().join("Z.ipa");
        zipfile::write_zip(&base, &["Payload"], &out).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        let entries = zipfile::read_entries(&bytes).unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names[0], "Payload/");
        assert!(names.contains(&"Payload/Z.app/Z"));
        let exe = entries
            .iter()
            .find(|e| e.name == "Payload/Z.app/Z")
            .unwrap();
        assert_eq!(exe.mode & 0o777, 0o755);
        #[cfg(unix)]
        {
            let l = entries
                .iter()
                .find(|e| e.name == "Payload/Z.app/Frameworks/link")
                .unwrap();
            assert!(l.is_symlink());
            assert_eq!(l.data, b"A.framework/A");
        }
        // Deterministic.
        let out2 = dir.path().join("Z2.ipa");
        zipfile::write_zip(&base, &["Payload"], &out2).unwrap();
        assert_eq!(bytes, std::fs::read(&out2).unwrap());

        // Cross-check with the system unzip when present (macOS/Linux).
        if macbox_core::process::has_tool("unzip") {
            let st = std::process::Command::new("unzip")
                .arg("-tq")
                .arg(&out)
                .output()
                .unwrap();
            assert!(
                st.status.success(),
                "{}",
                String::from_utf8_lossy(&st.stdout)
            );
            let x = dir.path().join("x");
            let st = std::process::Command::new("unzip")
                .arg("-q")
                .arg(&out)
                .arg("-d")
                .arg(&x)
                .output()
                .unwrap();
            assert!(st.status.success());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let m = std::fs::metadata(x.join("Payload/Z.app/Z"))
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(m & 0o777, 0o755);
                assert!(
                    std::fs::symlink_metadata(x.join("Payload/Z.app/Frameworks/link"))
                        .unwrap()
                        .file_type()
                        .is_symlink()
                );
            }
        }
        // Our extractor too.
        let y = dir.path().join("y");
        zipfile::extract(&bytes, &y).unwrap();
        assert_eq!(
            std::fs::read(y.join("Payload/Z.app/Frameworks/A.framework/A"))
                .unwrap()
                .len(),
            10_000
        );
    }

    #[test]
    fn zip_extract_rejects_traversal() {
        let mut buf = Vec::new();
        let e = zipfile::Entry {
            name: "../evil".into(),
            mode: 0o100644,
            data: b"x".to_vec(),
        };
        zipfile::write_entries(&[e], &mut buf).unwrap();
        let d = tempfile::tempdir().unwrap();
        assert!(zipfile::extract(&buf, d.path()).is_err());
        let mut buf = Vec::new();
        let e = zipfile::Entry {
            name: "a/l".into(),
            mode: 0o120755,
            data: b"../../etc".to_vec(),
        };
        zipfile::write_entries(&[e], &mut buf).unwrap();
        assert!(zipfile::extract(&buf, d.path()).is_err());
        assert!(zipfile::read_entries(b"not a zip").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn zip_extract_rejects_symlink_chain_escape() {
        // Each link passes the textual check on its own, but `a/l/m` is created at `dest/m`
        // through `a/l -> ..`, so `../..` lands two levels above `dest`.
        let entry = |name: &str, mode: u32, data: &[u8]| zipfile::Entry {
            name: name.into(),
            mode,
            data: data.to_vec(),
        };
        let mut buf = Vec::new();
        zipfile::write_entries(
            &[
                entry("a/l", 0o120755, b".."),
                entry("a/l/m", 0o120755, b"../.."),
                entry("a/l/m/pwned/file", 0o100644, b"x"),
            ],
            &mut buf,
        )
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("one/two/three");
        std::fs::create_dir_all(&dest).unwrap();
        let err = zipfile::extract(&buf, &dest).unwrap_err().to_string();
        assert!(err.contains("through a symlink"), "{err}");
        for p in ["one/pwned", "one/two/pwned", "one/two/three/pwned", "pwned"] {
            assert!(!root.path().join(p).exists(), "{p} was written");
        }

        // A regular file written over an earlier symlink entry is refused too.
        let mut buf = Vec::new();
        zipfile::write_entries(
            &[entry("x", 0o120755, b"y"), entry("x", 0o100644, b"data")],
            &mut buf,
        )
        .unwrap();
        let d = tempfile::tempdir().unwrap();
        let err = zipfile::extract(&buf, d.path()).unwrap_err().to_string();
        assert!(err.contains("duplicate"), "{err}");
        assert!(!d.path().join("y").exists());
    }

    /// Fake toolchain: records what it was asked, writes a fake Assets.car.
    struct FakeToolchain {
        seen: Mutex<Vec<String>>,
    }
    impl BundleToolchain for FakeToolchain {
        fn prepare_app(&self, xml: &str, png: Option<&[u8]>, dt: &str) -> Result<PreparedBundle> {
            self.seen
                .lock()
                .unwrap()
                .push(format!("app png={} dt={dt}", png.map_or(0, <[u8]>::len)));
            let mut d = plist::Value::from_reader(Cursor::new(xml.as_bytes()))
                .unwrap()
                .into_dictionary()
                .unwrap();
            d.insert("DTXcode".into(), "2610".into());
            d.insert("CFBundleIconName".into(), "AppIcon".into());
            Ok(PreparedBundle {
                info_plist_xml: plist_to_xml(&plist::Value::Dictionary(d))?,
                files: vec![
                    ("Assets.car".into(), b"BOMStore-fake".to_vec()),
                    ("AppIcon60x60@2x.png".into(), b"png".to_vec()),
                ],
            })
        }
        fn stamp_nested(&self, xml: &str) -> Result<String> {
            self.seen.lock().unwrap().push("nested".into());
            let mut d = plist::Value::from_reader(Cursor::new(xml.as_bytes()))
                .unwrap()
                .into_dictionary()
                .unwrap();
            d.insert("DTXcode".into(), "2610".into());
            plist_to_xml(&plist::Value::Dictionary(d))
        }
    }

    #[cfg(unix)]
    fn fake_rcodesign(dir: &Path) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let log = dir.join("argv.log");
        let script = dir.join("rcodesign");
        // Records argv, the entitlements plists, and the password file's first line length.
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> '{log}'; done\n\
                 prev=''; for a in \"$@\"; do\n\
                 if [ \"$prev\" = '-e' ]; then f=\"${{a#*:}}\"; cat \"$f\" >> '{log}.ent'; fi\n\
                 if [ \"$prev\" = '--p12-password-file' ]; then head -n1 \"$a\" | wc -c >> '{log}.pw'; fi\n\
                 prev=\"$a\"; done\n",
                log = log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        (script, log)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn package_end_to_end_with_fake_signer() {
        let dir = tempfile::tempdir().unwrap();
        let mut exe = FakeMachO::default();
        exe.dylibs.push("@rpath/libswift_Concurrency.dylib");
        let app = write_app(dir.path(), "Demo", &[], &exe.build());
        // A framework, a back-deploy Swift dylib and an extension.
        std::fs::create_dir_all(app.join("Frameworks")).unwrap();
        std::fs::write(
            app.join("Frameworks/libswift_Concurrency.dylib"),
            FakeMachO {
                file_type: 6,
                team_id: Some("TEAM123456"),
                cms: true,
                ..Default::default()
            }
            .build(),
        )
        .unwrap();
        // The toolchain original (as Xcode's swift-stdlib-tool would copy it).
        let toolchain = dir.path().join("XcodeDefault.xctoolchain");
        std::fs::create_dir_all(toolchain.join("usr/lib/swift-5.5/iphoneos")).unwrap();
        std::fs::write(
            toolchain.join("usr/lib/swift-5.5/iphoneos/libswift_Concurrency.dylib"),
            apple_swift_dylib(),
        )
        .unwrap();
        let appex = app.join("PlugIns/Widget.appex");
        std::fs::create_dir_all(&appex).unwrap();
        let mut d = plist::Dictionary::new();
        d.insert("CFBundleIdentifier".into(), "com.example.app.widget".into());
        plist::Value::Dictionary(d)
            .to_file_xml(appex.join("Info.plist"))
            .unwrap();
        std::fs::write(appex.join("Widget"), FakeMachO::default().build()).unwrap();

        let prof = dir.path().join("dist.mobileprovision");
        std::fs::write(
            &prof,
            profile_bytes(
                "TEAM123456.com.example.app",
                false,
                false,
                "2030-01-01T00:00:00Z",
            ),
        )
        .unwrap();
        let wprof = dir.path().join("widget.mobileprovision");
        std::fs::write(
            &wprof,
            profile_bytes(
                "TEAM123456.com.example.app.widget",
                false,
                false,
                "2030-01-01T00:00:00Z",
            ),
        )
        .unwrap();
        let p12 = dir.path().join("dist.p12");
        std::fs::write(&p12, b"not really a p12").unwrap();
        let env = "MACBOX_PUBLISH_TEST_P12_PW_E2E";
        std::env::set_var(env, "s3cret");
        let (rc, log) = fake_rcodesign(dir.path());

        let identity = DistributionIdentity {
            p12_path: p12.clone(),
            p12_password_env: env.into(),
            provisioning_profile: prof.clone(),
        };
        let mut opts =
            PackageOptions::new(&app, identity.clone(), IconInput::Png1024(vec![1, 2, 3]));
        opts.rcodesign = Some(rc.clone());
        opts.uses_non_exempt_encryption = Some(false);
        let tc = FakeToolchain {
            seen: Mutex::new(vec![]),
        };

        // Missing extension profile → loud failure.
        let err = package_with(&opts, &tc).await.unwrap_err().to_string();
        assert!(err.contains("extension_profiles"), "{err}");

        opts.extension_profiles
            .insert("com.example.app.widget".into(), wprof.clone());

        // The app's Frameworks copy was re-signed with the user's team: refused for
        // SwiftSupport before anything is signed.
        let err = package_with(&opts, &tc).await.unwrap_err().to_string();
        assert!(err.contains("swift_runtime_dir"), "{err}");
        assert!(!log.exists(), "signer must not run");
        opts.swift_runtime_dir = Some(toolchain.clone());

        // Extension entitlements: a typo'd bundle ID is refused; the real one is signed.
        let wents = dir.path().join("Widget.entitlements");
        let mut wd = plist::Dictionary::new();
        wd.insert("aps-environment".into(), "development".into());
        plist::Value::Dictionary(wd).to_file_xml(&wents).unwrap();
        opts.extension_entitlements
            .insert("com.example.app.widgt".into(), wents.clone());
        let err = package_with(&opts, &tc).await.unwrap_err().to_string();
        assert!(err.contains("com.example.app.widgt"), "{err}");
        opts.extension_entitlements.clear();
        opts.extension_entitlements
            .insert("com.example.app.widget".into(), wents);

        let ipa = package_with(&opts, &tc).await.unwrap();
        assert_eq!(ipa, dir.path().join("Demo.ipa"));
        assert_eq!(
            *tc.seen.lock().unwrap(),
            vec!["app png=3 dt=17.0".to_string(), "nested".into()]
        );

        let argv = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = argv.lines().collect();
        assert_eq!(&lines[..3], &["-C", "/dev/null", "sign"]);
        assert!(lines.contains(&"--p12-file") && lines.contains(&"--p12-password-file"));
        assert!(!argv.contains("s3cret"), "password must not be on argv");
        assert!(
            !argv.contains("--code-signature-flags"),
            "no flags for iOS distribution"
        );
        assert!(lines.iter().any(|l| l.starts_with("@main:")));
        assert!(lines.iter().any(|l| l.starts_with("PlugIns/Widget.appex:")));
        assert!(lines.last().unwrap().ends_with("Payload/Demo.app"));
        // R3: offline signing by default (no secure timestamp, as codesign does for Apple
        // Distribution certificates). R4: the CodeDirectory team is the profile's team.
        assert!(
            lines.windows(2).any(|w| w == ["--timestamp-url", "none"]),
            "{argv}"
        );
        assert!(
            lines.windows(2).any(|w| w == ["--team-name", "TEAM123456"]),
            "{argv}"
        );
        assert_eq!(
            std::fs::read_to_string(log.with_extension("log.pw"))
                .unwrap()
                .trim(),
            "7"
        ); // "s3cret\n"
        let ents = std::fs::read_to_string(log.with_extension("log.ent")).unwrap();
        assert!(ents.contains("TEAM123456.com.example.app</string>"));
        assert!(ents.contains("TEAM123456.com.example.app.widget</string>"));
        assert!(!ents.contains("<key>get-task-allow</key>\n\t<true/>"));
        // Only the widget requested push; it is signed with the profile's production value.
        assert_eq!(ents.matches("<key>aps-environment</key>").count(), 1);
        assert!(ents.contains("<string>production</string>"));
        assert!(!ents.contains("<string>development</string>"));

        // Inspect the IPA.
        let entries = zipfile::read_entries(&std::fs::read(&ipa).unwrap()).unwrap();
        let get = |n: &str| {
            entries
                .iter()
                .find(|e| e.name == n)
                .unwrap_or_else(|| panic!("missing {n}"))
        };
        assert_eq!(get("Payload/Demo.app/Assets.car").data, b"BOMStore-fake");
        get("Payload/Demo.app/AppIcon60x60@2x.png");
        assert_eq!(
            get("Payload/Demo.app/embedded.mobileprovision").data,
            std::fs::read(&prof).unwrap()
        );
        assert_eq!(
            get("Payload/Demo.app/PlugIns/Widget.appex/embedded.mobileprovision").data,
            std::fs::read(&wprof).unwrap()
        );
        assert_eq!(
            get("SwiftSupport/iphoneos/libswift_Concurrency.dylib").data,
            apple_swift_dylib(),
            "SwiftSupport holds the toolchain original, not the app's re-signed copy"
        );
        let info: plist::Dictionary =
            plist::Value::from_reader(Cursor::new(get("Payload/Demo.app/Info.plist").data.clone()))
                .unwrap()
                .into_dictionary()
                .unwrap();
        assert_eq!(
            info.get("ITSAppUsesNonExemptEncryption")
                .unwrap()
                .as_boolean(),
            Some(false)
        );
        assert_eq!(info.get("DTXcode").unwrap().as_string(), Some("2610"));
        let winfo = plist::Value::from_reader(Cursor::new(
            get("Payload/Demo.app/PlugIns/Widget.appex/Info.plist")
                .data
                .clone(),
        ))
        .unwrap();
        assert!(winfo.as_dictionary().unwrap().contains_key("DTXcode"));
        // Input untouched.
        assert!(!app.join("Assets.car").exists() && !app.join("embedded.mobileprovision").exists());

        // An explicit time-stamp server is passed through.
        std::fs::remove_file(&log).unwrap();
        let mut ots = opts.clone();
        ots.timestamp_url = Some("http://timestamp.apple.com/ts01".into());
        package_with(&ots, &tc).await.unwrap();
        let argv = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = argv.lines().collect();
        assert!(lines
            .windows(2)
            .any(|w| w == ["--timestamp-url", "http://timestamp.apple.com/ts01"]));
        assert!(!lines.contains(&"none"));

        // Dev profile is refused; test build is refused.
        let devp = dir.path().join("dev.mobileprovision");
        std::fs::write(
            &devp,
            profile_bytes("TEAM123456.*", true, true, "2030-01-01T00:00:00Z"),
        )
        .unwrap();
        let mut o2 = opts.clone();
        o2.identity.provisioning_profile = devp;
        assert!(package_with(&o2, &tc)
            .await
            .unwrap_err()
            .to_string()
            .contains("Development"));

        let d2 = tempfile::tempdir().unwrap();
        let test_app = write_app(
            d2.path(),
            "T",
            &[(TEST_BUILD_INFO_KEY, true.into())],
            &FakeMachO::default().build(),
        );
        let mut o3 = PackageOptions::new(&test_app, identity, IconInput::Existing);
        o3.rcodesign = Some(rc);
        let e = package_with(&o3, &tc).await.unwrap_err().to_string();
        assert!(
            e.contains("refusing") && e.contains(TEST_BUILD_INFO_KEY),
            "{e}"
        );

        // A Mach-O carrying the spec's __TEXT,__macbox_test section (no plist key) is
        // refused too, before anything is signed.
        let d3 = tempfile::tempdir().unwrap();
        let marked = write_app(
            d3.path(),
            "M",
            &[],
            &FakeMachO {
                section_data: vec![("__TEXT", TEST_BUILD_SECTION, TEST_BUILD_MARKER_BYTES)],
                ..Default::default()
            }
            .build(),
        );
        let mut o4 = o3.clone();
        o4.app_dir = marked;
        let _ = std::fs::remove_file(&log);
        let e = package_with(&o4, &tc).await.unwrap_err().to_string();
        assert!(
            e.contains("refusing") && e.contains(TEST_BUILD_SECTION) && e.contains("test-build"),
            "{e}"
        );
        assert!(!log.exists(), "signer must not run for a test build");
    }

    fn opaque_png_1024() -> Vec<u8> {
        let rgb: Vec<u8> = (0..1024u32 * 1024)
            .flat_map(|i| [(i % 251) as u8, (i / 4096) as u8, 128])
            .collect();
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 1024, 1024);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&rgb).unwrap();
        }
        out
    }

    /// Real wiring: [`XcodeToolchain`] → `car::build_app_icon_car` + `plist_stamp`, with a
    /// fake signer. When Apple's read-only `assetutil` is on the host (macOS), the generated
    /// `Assets.car` taken out of the IPA is checked with it. That is a necessary check, not a
    /// sufficient one: publish-car-format.md "assetutil limits".
    #[cfg(unix)]
    #[tokio::test]
    async fn real_toolchain_wiring() {
        let dir = tempfile::tempdir().unwrap();
        let app = write_app(dir.path(), "Real", &[], &FakeMachO::default().build());
        let prof = dir.path().join("p.mobileprovision");
        std::fs::write(
            &prof,
            profile_bytes(
                "TEAM123456.com.example.app",
                false,
                false,
                "2030-01-01T00:00:00Z",
            ),
        )
        .unwrap();
        let p12 = dir.path().join("d.p12");
        std::fs::write(&p12, b"p12").unwrap();
        std::env::set_var("MACBOX_PUBLISH_TEST_P12_PW_REAL", "pw");
        let (rc, _log) = fake_rcodesign(dir.path());
        let identity = DistributionIdentity {
            p12_path: p12,
            p12_password_env: "MACBOX_PUBLISH_TEST_P12_PW_REAL".into(),
            provisioning_profile: prof,
        };
        let mut opts = PackageOptions::new(&app, identity, IconInput::Png1024(opaque_png_1024()));
        opts.rcodesign = Some(rc);
        let xcode = crate::plist_stamp::XcodeIdentity {
            xcode_version: "26.1".into(),
            xcode_build: "17B55".into(),
            dt_xcode: "2610".into(),
            sdk_name: "iphoneos26.1".into(),
            sdk_build: "23B77".into(),
            platform_name: "iphoneos".into(),
            platform_version: "26.1".into(),
            platform_build: "23B77".into(),
            compiler: "com.apple.compilers.llvm.clang.1_0".into(),
            build_machine_os_build: None,
            max_deployment_target: None,
            sdk_path: None,
        };
        let ipa = package_with(&opts, &XcodeToolchain::new(xcode))
            .await
            .unwrap();
        let entries = zipfile::read_entries(&std::fs::read(&ipa).unwrap()).unwrap();
        let get = |n: &str| entries.iter().find(|e| e.name == n).map(|e| e.data.clone());
        let car = get("Payload/Real.app/Assets.car").expect("Assets.car in ipa");
        assert!(car.starts_with(b"BOMStore"));
        let info =
            plist::Value::from_reader(Cursor::new(get("Payload/Real.app/Info.plist").unwrap()))
                .unwrap()
                .into_dictionary()
                .unwrap();
        assert_eq!(
            info.get("DTXcode").and_then(|v| v.as_string()),
            Some("2610")
        );
        assert_eq!(
            info.get("DTSDKName").and_then(|v| v.as_string()),
            Some("iphoneos26.1")
        );
        assert_eq!(
            info.get("CFBundleIconName").and_then(|v| v.as_string()),
            Some("AppIcon")
        );
        assert_eq!(
            info.get("CFBundleVersion").and_then(|v| v.as_string()),
            Some("45")
        );
        // Unsigned (fake signer), so the IPA preflight must still fail on signature checks only.
        let f = crate::preflight::preflight(&ipa);
        assert!(
            !f.iter().any(|x| x.code == "icon-name-missing"
                || x.code == "assets-car-missing"
                || x.code == "xcode-stamps-missing"),
            "{f:#?}"
        );
        if std::path::Path::new("/usr/bin/assetutil").exists() {
            let p = dir.path().join("Assets.car");
            std::fs::write(&p, &car).unwrap();
            let out = std::process::Command::new("/usr/bin/assetutil")
                .arg("--info")
                .arg(&p)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success(),
                "assetutil failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(text.contains("AppIcon"), "{text}");
        }
    }

    /// Find a host tool: `$env_var`, else `PATH`.
    #[cfg(target_os = "macos")]
    fn host_tool(name: &str, env_var: &str) -> Option<PathBuf> {
        if let Some(p) = std::env::var_os(env_var).map(PathBuf::from) {
            return p.is_file().then_some(p);
        }
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|d| d.join(name))
            .find(|p| p.is_file())
    }

    #[cfg(target_os = "macos")]
    fn run_ok(cmd: &mut std::process::Command) -> String {
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{cmd:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }

    /// Oracle (macOS, real rcodesign): package a real arm64 Mach-O (clang + `vtool
    /// -set-build-version ios`) with a self-signed "Apple Distribution" certificate.
    /// - R3: signing succeeds with no network (run it where `timestamp.apple.com` is
    ///   unreachable to prove it), and `codesign -dvvv` shows no secure timestamp.
    /// - R4/R1: `codesign` reports `TeamIdentifier=TEAM123456` (the profile's team).
    /// - R2: `codesign -d -r-` shows `certificate root = H"..."`, and preflight reports
    ///   `signer-not-apple` as an error, or as a warning with `allow_untrusted_signer`, in
    ///   which case nothing else blocks the self-signed fixture.
    ///
    /// `cargo test -p macbox-publish --lib oracle_ -- --ignored --nocapture`
    /// (rcodesign from PATH or `MACBOX_RCODESIGN`).
    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore = "macOS oracle: needs rcodesign (PATH or MACBOX_RCODESIGN), clang, vtool, openssl, codesign"]
    async fn oracle_real_rcodesign_offline_self_signed() {
        use std::process::Command;
        let tools = (
            host_tool("rcodesign", "MACBOX_RCODESIGN"),
            host_tool("clang", "MACBOX_CLANG"),
            host_tool("vtool", "MACBOX_VTOOL"),
            host_tool("openssl", "MACBOX_OPENSSL"),
            host_tool("codesign", "MACBOX_CODESIGN"),
        );
        let (Some(rc), Some(clang), Some(vtool), Some(openssl), Some(codesign)) = tools else {
            eprintln!("skipping: missing tools {tools:?}");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        // Self-signed "Apple Distribution: Example Dev (TEAM123456)" → .p12.
        run_ok(
            Command::new(&rc)
                .args([
                    "generate-self-signed-certificate",
                    "--profile",
                    "apple-distribution",
                ])
                .args(["--team-id", "TEAM123456", "--person-name", "Example Dev"])
                .arg("--pem-filename")
                .arg(d.join("dist")),
        );
        run_ok(
            Command::new(&openssl)
                .args(["pkcs12", "-export", "-inkey"])
                .arg(d.join("dist.key"))
                .arg("-in")
                .arg(d.join("dist.crt"))
                .arg("-out")
                .arg(d.join("dist.p12"))
                .args(["-passout", "pass:oracle-pw"])
                .args(["-certpbe", "PBE-SHA1-3DES", "-keypbe", "PBE-SHA1-3DES"])
                .args(["-macalg", "sha1"]),
        );
        // A real linked arm64 Mach-O, retargeted to iOS 17.0 / SDK 26.1.
        std::fs::write(d.join("m.c"), "int main(void){return 0;}\n").unwrap();
        run_ok(
            Command::new(&clang)
                .args(["-arch", "arm64", "-O2", "-o"])
                .arg(d.join("mac"))
                .arg(d.join("m.c")),
        );
        run_ok(
            Command::new(&vtool)
                .args([
                    "-set-build-version",
                    "ios",
                    "17.0",
                    "26.1",
                    "-replace",
                    "-output",
                ])
                .arg(d.join("ios"))
                .arg(d.join("mac")),
        );
        let exe = std::fs::read(d.join("ios")).unwrap();
        let app = write_app(d, "Demo", &[], &exe);
        let prof = d.join("p.mobileprovision");
        std::fs::write(
            &prof,
            profile_bytes(
                "TEAM123456.com.example.app",
                false,
                false,
                "2030-01-01T00:00:00Z",
            ),
        )
        .unwrap();
        std::env::set_var("MACBOX_PUBLISH_ORACLE_PW", "oracle-pw");
        let identity = DistributionIdentity {
            p12_path: d.join("dist.p12"),
            p12_password_env: "MACBOX_PUBLISH_ORACLE_PW".into(),
            provisioning_profile: prof,
        };
        let mut opts = PackageOptions::new(&app, identity, IconInput::Png1024(opaque_png_1024()));
        opts.rcodesign = Some(rc);
        opts.uses_non_exempt_encryption = Some(false);
        opts.output = Some(d.join("Demo.ipa"));
        let xcode = crate::plist_stamp::XcodeIdentity {
            xcode_version: "26.1".into(),
            xcode_build: "17B55".into(),
            dt_xcode: "2610".into(),
            sdk_name: "iphoneos26.1".into(),
            sdk_build: "23B77".into(),
            platform_name: "iphoneos".into(),
            platform_version: "26.1".into(),
            platform_build: "23B77".into(),
            compiler: "com.apple.compilers.llvm.clang.1_0".into(),
            build_machine_os_build: None,
            max_deployment_target: None,
            sdk_path: None,
        };
        let ipa = package_with(&opts, &XcodeToolchain::new(xcode))
            .await
            .expect("offline signing with --timestamp-url none");

        let x = d.join("x");
        zipfile::extract(&std::fs::read(&ipa).unwrap(), &x).unwrap();
        let bin = x.join("Payload/Demo.app/Demo");
        let info = run_ok(Command::new(&codesign).arg("-dvvv").arg(&bin));
        assert!(info.contains("TeamIdentifier=TEAM123456"), "{info}");
        assert!(
            !info.contains("Timestamp="),
            "no secure timestamp expected: {info}"
        );
        let req = run_ok(Command::new(&codesign).args(["-d", "-r-"]).arg(&bin));
        assert!(req.contains("certificate root = H\""), "{req}");

        // Our reader agrees with codesign.
        let sig = parse_macho(&std::fs::read(&bin).unwrap()).unwrap()[0]
            .signature
            .clone()
            .unwrap();
        assert_eq!(sig.team_id.as_deref(), Some("TEAM123456"));
        assert_eq!(sig.designated_requirement_anchor_apple, Some(false));
        assert!(sig.has_cms && !sig.cms_has_apple_ca);

        let f = crate::preflight::preflight(&ipa);
        let sev = |c: &str| f.iter().find(|x| x.code == c).map(|x| x.severity);
        assert_eq!(
            sev("signer-not-apple"),
            Some(crate::preflight::Severity::Error),
            "{f:#?}"
        );
        assert_eq!(sev("team-id-missing"), None, "{f:#?}");
        let f = crate::preflight::preflight_with(
            &ipa,
            &crate::preflight::PreflightOptions {
                allow_untrusted_signer: true,
                ..Default::default()
            },
        );
        assert!(!crate::preflight::has_errors(&f), "{f:#?}");

        // The profile's DeveloperCertificates check against the real CMS: the signing
        // certificate (DER) is found byte for byte; a different certificate is not.
        run_ok(
            Command::new(&openssl)
                .args(["x509", "-outform", "der", "-in"])
                .arg(d.join("dist.crt"))
                .arg("-out")
                .arg(d.join("dist.der")),
        );
        let der = std::fs::read(d.join("dist.der")).unwrap();
        let base = profile_bytes(
            "TEAM123456.com.example.app",
            false,
            false,
            "2030-01-01T00:00:00Z",
        );
        let embedded = x.join("Payload/Demo.app/embedded.mobileprovision");
        let profile_check = |profile: Vec<u8>| {
            // Swap only the embedded profile in the extracted app (the signature is not
            // re-checked against CodeResources by preflight).
            std::fs::write(&embedded, profile).unwrap();
            crate::preflight::preflight_with(
                &x.join("Payload/Demo.app"),
                &crate::preflight::PreflightOptions {
                    require_signature: Some(true),
                    ..Default::default()
                },
            )
        };
        let f = profile_check(profile_with_certs(&base, &[&der]));
        assert!(
            !f.iter().any(|x| x.code == "signer-not-in-profile"),
            "{f:#?}"
        );
        let f = profile_check(profile_with_certs(&base, &[&fake_cert_der(0x44)]));
        assert!(
            f.iter().any(|x| x.code == "signer-not-in-profile"),
            "{f:#?}"
        );

        // Through the real entry point: a dry run with the self-signed signer is blocked at
        // the .ipa preflight, unless allow_untrusted_signer is set.
        let mut popts = crate::PublishOptions {
            package: opts.clone(),
            xcode_identity: crate::plist_stamp::XcodeIdentity {
                xcode_version: "26.1".into(),
                xcode_build: "17B55".into(),
                dt_xcode: "2610".into(),
                sdk_name: "iphoneos26.1".into(),
                sdk_build: "23B77".into(),
                platform_name: "iphoneos".into(),
                platform_version: "26.1".into(),
                platform_build: "23B77".into(),
                compiler: "com.apple.compilers.llvm.clang.1_0".into(),
                build_machine_os_build: None,
                max_deployment_target: None,
                sdk_path: None,
            },
            dry_run: true,
            upload: None,
        };
        let e = crate::publish(popts.clone()).await.unwrap_err().to_string();
        assert!(
            e.contains("ipa preflight") && e.contains("signer-not-apple"),
            "{e}"
        );
        popts.package.allow_untrusted_signer = true;
        let r = crate::publish(popts)
            .await
            .expect("dry run with allow_untrusted_signer");
        assert!(r
            .ipa_findings
            .iter()
            .any(|x| x.code == "signer-not-apple"
                && x.severity == crate::preflight::Severity::Warning));
    }

    /// Oracle (macOS): the designated-requirement reader and the Apple CA detection agree with
    /// `codesign -d -r-` on Apple-signed host binaries (`anchor apple` for platform binaries,
    /// `anchor apple generic` for Developer ID apps when installed).
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "macOS oracle: reads host binaries with codesign"]
    fn oracle_requirement_reader_matches_codesign() {
        let Some(codesign) = host_tool("codesign", "MACBOX_CODESIGN") else {
            eprintln!("skipping: no codesign");
            return;
        };
        let mut bins: Vec<PathBuf> = vec!["/bin/ls".into(), "/usr/bin/codesign".into()];
        if let Ok(rd) = std::fs::read_dir("/Applications") {
            let mut apps: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
            apps.sort();
            for a in apps
                .into_iter()
                .filter(|a| a.extension().is_some_and(|e| e == "app"))
            {
                let exe = read_plist_dict(&a.join("Contents/Info.plist"))
                    .ok()
                    .and_then(|d| {
                        d.get("CFBundleExecutable")
                            .and_then(|v| v.as_string())
                            .map(str::to_owned)
                    });
                if let Some(e) = exe {
                    bins.push(a.join("Contents/MacOS").join(e));
                }
            }
        }
        let mut generic = 0;
        let mut checked = 0;
        for b in bins.iter().filter(|b| b.is_file()) {
            let out = std::process::Command::new(&codesign)
                .args(["-d", "-r-"])
                .arg(b)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr);
            let Some(dr) = text.lines().find_map(|l| l.strip_prefix("designated => ")) else {
                continue; // unsigned or ad-hoc
            };
            let want = dr.contains("anchor apple");
            generic += usize::from(dr.contains("anchor apple generic"));
            let data = std::fs::read(b).unwrap();
            if !is_macho(&data) {
                continue; // e.g. a script launcher
            }
            for sl in parse_macho(&data).unwrap() {
                let Some(sig) = &sl.signature else { continue };
                assert_eq!(
                    sig.designated_requirement_anchor_apple,
                    Some(want),
                    "{} ({}): {dr}",
                    b.display(),
                    sl.arch_name()
                );
                if want {
                    assert!(sig.cms_has_apple_ca, "{}: no Apple CA in CMS", b.display());
                }
                checked += 1;
            }
        }
        eprintln!("checked {checked} slices, {generic} with anchor apple generic");
        assert!(checked >= 2, "expected /bin/ls and codesign to be signed");
    }

    #[test]
    fn swift_support_rule() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("A.app");
        std::fs::create_dir_all(app.join("Frameworks")).unwrap();
        assert!(!needs_swift_support("17.0", &app).unwrap());
        std::fs::write(app.join("Frameworks/libswiftCore.dylib"), b"x").unwrap();
        assert!(needs_swift_support("17.0", &app).unwrap());
        assert!(!needs_swift_support("26.0", &app).unwrap());
    }
}
