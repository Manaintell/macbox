//! macbox-publish: package an iOS app built in a Linux sandbox and publish it to TestFlight
//! and the App Store, without a Mac.
//!
//! Modules:
//! - [`car`]: writes `Assets.car` (the compiled asset catalog holding the app icon). Since the
//!   iOS 11 SDK, App Store builds must carry their icons this way, with `CFBundleIconName` set.
//! - [`plist`] and [`plist_stamp`]: a property-list model, and the Xcode DT* stamps read from
//!   the user's own Xcode / iOS SDK.
//! - [`package`]: arm64 device-slice checks, test-build refusal, profile and entitlements,
//!   rcodesign distribution signing, and the IPA zip.
//! - [`preflight`]: offline, ITMS-style checks of an `.app` or `.ipa`.
//! - [`asc`]: the App Store Connect API (build upload, processing, TestFlight, App Review).
//!
//! [`publish`] chains them together:
//!
//! `preflight(app)` → [`package::package_with`] → `preflight(ipa)` → if not `dry_run`:
//! [`asc::AscClient::upload_build`] → [`asc::AscClient::wait_for_processing`] → optionally
//! export compliance, TestFlight groups, beta review, App Review.
//!
//! Any `Error`-severity finding stops the chain before packaging, or before upload, and
//! [`publish`] returns [`macbox_core::Error::Config`] listing the findings. `dry_run` never
//! creates a network client, and signing is offline unless
//! [`PackageOptions::timestamp_url`] names a time-stamp server.

pub mod asc;
pub mod car;
pub mod package;
pub mod plist;
pub mod plist_stamp;
pub mod preflight;

use std::io::Cursor;
use std::path::PathBuf;

use macbox_core::{Error, Result};

pub use package::{
    package_for_app_store, package_with, BundleToolchain, DistributionIdentity, IconInput,
    PackageOptions, XcodeToolchain,
};
pub use preflight::{has_errors, preflight, Finding, Severity};

/// What to do on App Store Connect after packaging. Required unless `dry_run`.
#[derive(Debug, Clone)]
pub struct UploadTarget {
    /// API key. Load it at runtime with [`asc::AscAuth::from_env`] or a file, never from code.
    pub auth: asc::AscAuth,
    /// Defaults to [`asc::DEFAULT_BASE_URL`].
    pub base_url: Option<String>,
    /// The App Store Connect app record. It must already exist, because the API cannot
    /// create apps.
    pub app: asc::AppSelector,
    /// Poll until the build is `VALID`. This is needed for every step below.
    pub wait_for_processing: bool,
    /// Answer export compliance on the build (`PATCH /v1/builds/{id}`) when Info.plist does
    /// not already contain `ITSAppUsesNonExemptEncryption`.
    pub export_compliance: Option<bool>,
    /// TestFlight beta group *names* to add the build to.
    pub testflight_groups: Vec<String>,
    /// "What to Test" text for TestFlight: `(locale, text)`, e.g. `("en-US", "...")`.
    pub what_to_test: Option<(String, String)>,
    /// Submit the build for Beta App Review (needed for external testers).
    pub submit_beta_review: bool,
    /// Submit the build for App Store review, creating the version when needed.
    pub submit_for_review: bool,
    pub release_type: Option<asc::ReleaseType>,
    /// Let App Review submission also send other items already in the app's open review
    /// submission (in-app purchases, custom product pages, ...). Off: such a submission is
    /// refused with a message listing them.
    pub review_include_other_items: bool,
    /// Client tuning (retries, polling, part concurrency). Defaults are used when `None`.
    pub config: Option<asc::AscConfig>,
}

/// Inputs for [`publish`].
#[derive(Debug, Clone)]
pub struct PublishOptions {
    /// Packaging inputs: the `.app`, the distribution identity, the icon, and so on.
    pub package: PackageOptions,
    /// DT* stamps from the user's Xcode (see [`plist_stamp::identity_from_xcode`]).
    pub xcode_identity: plist_stamp::XcodeIdentity,
    /// Package and preflight only. No network access, and no App Store Connect client is
    /// built.
    pub dry_run: bool,
    pub upload: Option<UploadTarget>,
}

/// The outcome of [`publish`].
#[derive(Debug, Clone, Default)]
pub struct PublishReport {
    /// Preflight of the input `.app`. Signature checks are off here, because the app is not
    /// yet signed.
    pub app_findings: Vec<Finding>,
    /// Preflight of the signed `.ipa`.
    pub ipa_findings: Vec<Finding>,
    pub ipa_path: Option<PathBuf>,
    pub bundle_id: Option<String>,
    pub short_version: Option<String>,
    pub build_version: Option<String>,
    pub dry_run: bool,
    pub upload: Option<asc::BuildRef>,
    pub processed: Option<asc::ProcessedBuild>,
    /// IDs of the beta groups the build was added to.
    pub testflight_group_ids: Vec<String>,
    /// `(id, betaReviewState)` of the beta review submission.
    pub beta_review: Option<(String, Option<String>)>,
    pub review_submission: Option<asc::ReviewSubmissionRef>,
}

fn blocked(stage: &str, findings: &[Finding]) -> Error {
    let lines: Vec<String> = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .map(|f| format!("  - {f}"))
        .collect();
    Error::Config(format!(
        "publish stopped at {stage}: preflight errors:\n{}",
        lines.join("\n")
    ))
}

/// Read `CFBundleIdentifier`, `CFBundleShortVersionString` and `CFBundleVersion` from the
/// `Payload/*.app/Info.plist` inside an `.ipa`.
///
/// # Errors
///
/// [`Error::Config`] when the archive or its Info.plist cannot be read.
pub fn ipa_versions(ipa: &std::path::Path) -> Result<(String, String, String)> {
    let entries = package::zipfile::read_entries(&std::fs::read(ipa)?)?;
    let info = entries
        .iter()
        .find(|e| {
            let parts: Vec<&str> = e.name.split('/').collect();
            parts.len() == 3
                && parts[0] == "Payload"
                && parts[1].ends_with(".app")
                && parts[2] == "Info.plist"
        })
        .ok_or_else(|| {
            Error::Config(format!("{} has no Payload/*.app/Info.plist", ipa.display()))
        })?;
    let d = ::plist::Value::from_reader(Cursor::new(&info.data))
        .ok()
        .and_then(::plist::Value::into_dictionary)
        .ok_or_else(|| Error::Config("Info.plist in the ipa is not a dictionary".into()))?;
    let get = |k: &str| {
        d.get(k)
            .and_then(|v| v.as_string())
            .map(str::to_owned)
            .ok_or_else(|| Error::Config(format!("Info.plist in the ipa has no {k}")))
    };
    Ok((
        get("CFBundleIdentifier")?,
        get("CFBundleShortVersionString")?,
        get("CFBundleVersion")?,
    ))
}

/// Package, preflight and (unless `dry_run`) upload and release an iOS app. See the crate
/// docs for the chain.
///
/// # Errors
///
/// - [`Error::Config`] when preflight finds errors, either before packaging or before upload.
///   The message lists every error finding.
/// - Any error from [`package::package_with`].
/// - App Store Connect errors, converted from [`asc::AscError`].
/// - [`Error::Config`] when `dry_run` is false and `upload` is `None`.
pub async fn publish(opts: PublishOptions) -> Result<PublishReport> {
    let toolchain = XcodeToolchain::new(opts.xcode_identity.clone());
    publish_with(&opts, &toolchain).await
}

/// [`publish`] with an injectable [`BundleToolchain`] (for tests, or a precompiled-catalog
/// toolchain).
///
/// # Errors
///
/// As [`publish`].
pub async fn publish_with(
    opts: &PublishOptions,
    toolchain: &dyn BundleToolchain,
) -> Result<PublishReport> {
    if !opts.dry_run && opts.package.allow_untrusted_signer {
        return Err(Error::Config(
            "publish: allow_untrusted_signer is for tests and dry runs only; App Store Connect \
             rejects signatures that do not chain to Apple"
                .into(),
        ));
    }
    if !opts.dry_run && opts.upload.is_none() {
        return Err(Error::Config(
            "publish: no upload target given (set dry_run to package only)".into(),
        ));
    }
    let mut report = PublishReport {
        dry_run: opts.dry_run,
        ..Default::default()
    };

    // 1. Preflight the input app. Checks that only apply after packaging (signature,
    //    profile, Assets.car / icon name / stamps, which packaging adds) are not blocking yet.
    let app_findings = preflight::preflight_with(
        &opts.package.app_dir,
        &preflight::PreflightOptions {
            require_signature: Some(false),
            ..Default::default()
        },
    );
    for f in &app_findings {
        tracing::info!(code = %f.code, severity = ?f.severity, "{}", f.message);
    }
    report.app_findings = app_findings;
    let fixed_by_packaging = |f: &&Finding| {
        let icon_supplied = !matches!(opts.package.icon, IconInput::Existing);
        let export_set = opts.package.uses_non_exempt_encryption.is_some();
        match f.code.as_str() {
            "icon-name-missing" | "assets-car-missing" => !icon_supplied,
            "export-compliance" => !export_set,
            _ => true,
        }
    };
    let blocking: Vec<Finding> = report
        .app_findings
        .iter()
        .filter(fixed_by_packaging)
        .filter(|f| f.severity == Severity::Error)
        .cloned()
        .collect();
    if !blocking.is_empty() {
        return Err(blocked("app preflight (before packaging)", &blocking));
    }

    // 2. Package and sign.
    let ipa = package::package_with(&opts.package, toolchain).await?;
    report.ipa_path = Some(ipa.clone());

    // 3. Preflight the signed IPA.
    report.ipa_findings = preflight::preflight_with(
        &ipa,
        &preflight::PreflightOptions {
            allow_untrusted_signer: opts.package.allow_untrusted_signer,
            ..Default::default()
        },
    );
    for f in &report.ipa_findings {
        tracing::info!(code = %f.code, severity = ?f.severity, "ipa: {}", f.message);
    }
    if has_errors(&report.ipa_findings) {
        return Err(blocked(
            "ipa preflight (before upload)",
            &report.ipa_findings,
        ));
    }
    let (bundle_id, short_version, build_version) = ipa_versions(&ipa)?;
    report.bundle_id = Some(bundle_id);
    report.short_version = Some(short_version.clone());
    report.build_version = Some(build_version.clone());
    if opts.dry_run {
        return Ok(report);
    }

    // 4. Upload and release.
    let Some(target) = &opts.upload else {
        unreachable!("checked above")
    };
    let base = target
        .base_url
        .clone()
        .unwrap_or_else(|| asc::DEFAULT_BASE_URL.to_owned());
    let client = match &target.config {
        Some(c) => asc::AscClient::with_config(target.auth.clone(), base, c.clone())?,
        None => asc::AscClient::new(target.auth.clone(), base)?,
    };
    let spec = asc::BuildUploadSpec {
        ipa_path: ipa.clone(),
        app: target.app.clone(),
        platform: asc::Platform::Ios,
        cf_bundle_short_version_string: short_version.clone(),
        cf_bundle_version: build_version,
    };
    let build_ref = client.upload_build(&spec).await?;
    report.upload = Some(build_ref.clone());
    let needs_build = target.export_compliance.is_some()
        || !target.testflight_groups.is_empty()
        || target.what_to_test.is_some()
        || target.submit_beta_review
        || target.submit_for_review;
    if !target.wait_for_processing && !needs_build {
        return Ok(report);
    }
    if !target.wait_for_processing {
        return Err(Error::Config(
            "TestFlight / review steps need the processed build: set wait_for_processing".into(),
        ));
    }
    let processed = client.wait_for_processing(&build_ref).await?;
    let build_id = processed.build_id.clone();
    report.processed = Some(processed);

    let plist_has_export_flag = report
        .ipa_findings
        .iter()
        .all(|f| f.code != "export-compliance");
    if let Some(flag) = target.export_compliance {
        if !plist_has_export_flag {
            client.set_export_compliance(&build_id, flag).await?;
        }
    }
    if let Some((locale, text)) = &target.what_to_test {
        client.set_what_to_test(&build_id, locale, text).await?;
    }
    let mut group_ids = Vec::new();
    for name in &target.testflight_groups {
        let g = client
            .find_beta_group(&build_ref.app_id, name)
            .await?
            .ok_or_else(|| {
                Error::Config(format!("TestFlight group {name:?} not found for this app"))
            })?;
        group_ids.push(g.id);
    }
    if !group_ids.is_empty() {
        let refs: Vec<&str> = group_ids.iter().map(String::as_str).collect();
        client.add_to_testflight_groups(&build_id, &refs).await?;
    }
    report.testflight_group_ids = group_ids;
    if target.submit_beta_review {
        report.beta_review = Some(client.submit_for_beta_review(&build_id).await?);
    }
    if target.submit_for_review {
        let req = asc::ReviewRequest {
            app_id: build_ref.app_id.clone(),
            build_id: build_id.clone(),
            version_string: short_version,
            platform: asc::Platform::Ios,
            release_type: target.release_type,
            include_other_items: target.review_include_other_items,
        };
        report.review_submission = Some(client.submit_for_review(&req).await?);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::testutil::*;
    use crate::package::PreparedBundle;

    struct NoopToolchain;
    impl BundleToolchain for NoopToolchain {
        fn prepare_app(&self, xml: &str, _png: Option<&[u8]>, _dt: &str) -> Result<PreparedBundle> {
            Ok(PreparedBundle {
                info_plist_xml: xml.to_owned(),
                files: vec![("Assets.car".into(), b"x".to_vec())],
            })
        }
        fn stamp_nested(&self, xml: &str) -> Result<String> {
            Ok(xml.to_owned())
        }
    }

    fn xcode_id() -> plist_stamp::XcodeIdentity {
        plist_stamp::XcodeIdentity {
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
        }
    }

    fn opts(
        app: &std::path::Path,
        dir: &std::path::Path,
        rcodesign: PathBuf,
        dry_run: bool,
    ) -> PublishOptions {
        let prof = dir.join("p.mobileprovision");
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
        let p12 = dir.join("d.p12");
        std::fs::write(&p12, b"p12").unwrap();
        std::env::set_var("MACBOX_PUBLISH_TEST_PW_LIB", "pw");
        let identity = DistributionIdentity {
            p12_path: p12,
            p12_password_env: "MACBOX_PUBLISH_TEST_PW_LIB".into(),
            provisioning_profile: prof,
        };
        let mut p = PackageOptions::new(app, identity, IconInput::Png1024(vec![0]));
        p.rcodesign = Some(rcodesign);
        p.uses_non_exempt_encryption = Some(false);
        PublishOptions {
            package: p,
            xcode_identity: xcode_id(),
            dry_run,
            upload: None,
        }
    }

    #[cfg(unix)]
    fn marker_signer(dir: &std::path::Path) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let marker = dir.join("signed");
        let s = dir.join("rcodesign");
        std::fs::write(&s, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o755)).unwrap();
        (s, marker)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn app_preflight_errors_stop_before_signing() {
        let dir = tempfile::tempdir().unwrap();
        let sim = FakeMachO {
            platform: Some(crate::package::PLATFORM_IOSSIMULATOR),
            ..Default::default()
        }
        .build();
        let app = write_app(dir.path(), "Sim", &[], &sim);
        let (rc, marker) = marker_signer(dir.path());
        let e = publish_with(&opts(&app, dir.path(), rc, true), &NoopToolchain)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("before packaging") && e.contains("simulator-binary"),
            "{e}"
        );
        assert!(!marker.exists(), "signer must not run");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dry_run_stops_at_ipa_preflight_without_real_signature() {
        // The fake signer does not sign, so the IPA preflight must block (adhoc / unsigned).
        // That proves the gate runs between packaging and upload. With dry_run nothing is
        // uploaded either way.
        let dir = tempfile::tempdir().unwrap();
        let app = write_app(dir.path(), "Demo", &[], &FakeMachO::default().build());
        let (rc, marker) = marker_signer(dir.path());
        let e = publish_with(&opts(&app, dir.path(), rc, true), &NoopToolchain)
            .await
            .unwrap_err()
            .to_string();
        assert!(marker.exists(), "signer ran");
        assert!(
            e.contains("ipa preflight") && e.contains("binary-unsigned"),
            "{e}"
        );
        assert!(dir.path().join("Demo.ipa").is_file());
        let (id, v, b) = ipa_versions(&dir.path().join("Demo.ipa")).unwrap();
        assert_eq!(
            (id.as_str(), v.as_str(), b.as_str()),
            ("com.example.app", "1.2.3", "45")
        );
    }

    #[tokio::test]
    async fn upload_target_required_unless_dry_run() {
        let dir = tempfile::tempdir().unwrap();
        let o = opts(
            &dir.path().join("X.app"),
            dir.path(),
            "/bin/false".into(),
            false,
        );
        let e = publish_with(&o, &NoopToolchain)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("no upload target"), "{e}");
    }

    #[tokio::test]
    async fn untrusted_signer_only_for_dry_runs() {
        let dir = tempfile::tempdir().unwrap();
        let mut o = opts(
            &dir.path().join("X.app"),
            dir.path(),
            "/bin/false".into(),
            false,
        );
        o.package.allow_untrusted_signer = true;
        let e = publish_with(&o, &NoopToolchain)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("allow_untrusted_signer"), "{e}");
    }
}
