//! `macbox publish`: package, preflight and upload an iOS app with [`macbox_publish`].
//!
//! Secrets never pass through argv or output: the p12 password is read by the library from
//! the environment variable named by `--p12-password-env`, the App Store Connect key from a
//! file or `MACBOX_ASC_KEY_P8`, and the report prints neither (nor the key ID).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use macbox_core::Error;
use macbox_publish::asc::{self, AppSelector, AscAuth};
use macbox_publish::plist_stamp::{self, XcodeIdentity};
use macbox_publish::{
    BundleToolchain, DistributionIdentity, Finding, IconInput, PackageOptions, PublishOptions,
    PublishReport, Severity, UploadTarget, XcodeToolchain,
};
use serde_json::{json, Value};

use crate::cli::PublishArgs;
use crate::commands::Outcome;

/// Run `macbox publish` with the real toolchain (the user's Xcode identity).
pub async fn run(args: &PublishArgs) -> anyhow::Result<Outcome> {
    let xcode = resolve_xcode(args.xcode.as_deref())?;
    let toolchain = XcodeToolchain::new(xcode.clone());
    run_with(args, xcode, &toolchain, &env_lookup).await
}

fn env_lookup(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.trim().is_empty())
}

/// [`run`] with an injectable toolchain and environment (tests).
async fn run_with(
    args: &PublishArgs,
    xcode: XcodeIdentity,
    toolchain: &dyn BundleToolchain,
    env: &dyn Fn(&str) -> Option<String>,
) -> anyhow::Result<Outcome> {
    let xcode_problems = xcode.upload_requirement_problems();
    if !args.dry_run && !xcode_problems.is_empty() {
        return Err(Error::Config(format!(
            "this Xcode cannot be used for App Store uploads: {}; install Xcode 26+ with `xtool sdk install` and pass it with --xcode",
            xcode_problems.join("; ")
        ))
        .into());
    }
    // Resolve credentials and the app record before packaging, so a bad key fails before
    // the (slow) signing step. A dry run needs neither.
    let upload = if args.dry_run {
        None
    } else {
        Some(UploadTarget {
            auth: resolve_auth(args, env)?,
            base_url: args.asc_base_url.clone(),
            app: app_selector(args)?,
            wait_for_processing: !args.no_wait,
            export_compliance: None,
            testflight_groups: args.testflight_groups.clone(),
            what_to_test: args
                .what_to_test
                .clone()
                .map(|t| (args.what_to_test_locale.clone(), t)),
            submit_beta_review: args.submit_beta_review,
            submit_for_review: args.submit_for_review,
            release_type: None,
            review_include_other_items: false,
            config: None,
        })
    };
    let opts = PublishOptions {
        package: package_options(args)?,
        xcode_identity: xcode.clone(),
        dry_run: args.dry_run,
        upload,
    };
    let report = macbox_publish::publish_with(&opts, toolchain).await?;
    let (json, text) = render(&report, &xcode, &xcode_problems);
    Ok(Outcome::new(json, text))
}

/// `--xcode`, else the darwin SDK `xtool sdk install` put in place.
fn resolve_xcode(arg: Option<&Path>) -> anyhow::Result<XcodeIdentity> {
    let path = match arg {
        Some(p) => p.to_path_buf(),
        None => {
            let default = plist_stamp::default_xtool_sdk_bundle();
            match default.filter(|p| p.exists()) {
                Some(p) => p,
                None => {
                    return Err(Error::Config(
                        "no --xcode given and no xtool darwin SDK found \
                         ($XDG_CONFIG_HOME/swiftpm/swift-sdks/darwin.artifactbundle or \
                         ~/.swiftpm/swift-sdks/darwin.artifactbundle); install your own Xcode 26+ \
                         with `xtool sdk install <Xcode.xip>` or pass --xcode"
                            .into(),
                    )
                    .into())
                }
            }
        }
    };
    plist_stamp::identity_from_xcode(&path)
        .with_context(|| format!("reading the Xcode identity from {}", path.display()))
}

fn package_options(args: &PublishArgs) -> anyhow::Result<PackageOptions> {
    let icon = match (&args.icon, &args.assets_car) {
        (Some(p), _) => IconInput::Png1024(
            std::fs::read(p)
                .map_err(Error::Io)
                .with_context(|| format!("reading the icon {}", p.display()))?,
        ),
        (None, Some(car)) => IconInput::Precompiled {
            assets_car: car.clone(),
            partial_info_plist: args.partial_info_plist.clone(),
            loose_files: args.icon_files.clone(),
        },
        (None, None) => IconInput::Existing,
    };
    let identity = DistributionIdentity {
        p12_path: args.p12.clone(),
        p12_password_env: args.p12_password_env.clone(),
        provisioning_profile: args.profile.clone(),
    };
    let mut p = PackageOptions::new(&args.app, identity, icon);
    p.output = args.output.clone();
    p.rcodesign = args.rcodesign.clone();
    p.uses_non_exempt_encryption = args.uses_non_exempt_encryption;
    Ok(p)
}

/// Flags first, then `MACBOX_ASC_KEY_ID` / `MACBOX_ASC_ISSUER_ID` / `MACBOX_ASC_KEY_PATH` /
/// `MACBOX_ASC_KEY_P8`. No issuer ID means an individual key.
fn resolve_auth(
    args: &PublishArgs,
    env: &dyn Fn(&str) -> Option<String>,
) -> anyhow::Result<AscAuth> {
    let key_path = args
        .asc_key_file
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    let auth = AscAuth::from_lookup(|k| {
        if k == asc::ENV_KEY_ID {
            args.asc_key_id.clone().or_else(|| env(k))
        } else if k == asc::ENV_ISSUER_ID {
            args.asc_issuer_id.clone().or_else(|| env(k))
        } else if k == asc::ENV_KEY_PATH {
            key_path.clone().or_else(|| env(k))
        } else if k == asc::ENV_KEY_P8 {
            // An explicit --asc-key-file wins over a PEM in the environment.
            if key_path.is_some() {
                None
            } else {
                env(k)
            }
        } else {
            env(k)
        }
    })
    .map_err(Error::from)
    .context("App Store Connect API key (--asc-key-id/--asc-key-file, or MACBOX_ASC_KEY_ID and MACBOX_ASC_KEY_PATH; use --dry-run to skip uploading)")?;
    Ok(auth)
}

/// `--app-id`, `--bundle-id`, else the app's own CFBundleIdentifier.
fn app_selector(args: &PublishArgs) -> anyhow::Result<AppSelector> {
    if let Some(id) = &args.app_id {
        return Ok(AppSelector::Id(id.clone()));
    }
    if let Some(b) = &args.bundle_id {
        return Ok(AppSelector::BundleId(b.clone()));
    }
    let info = args.app.join("Info.plist");
    let dict = macbox_publish::package::read_plist_dict(&info)
        .with_context(|| format!("reading {}", info.display()))?;
    let id = dict
        .get("CFBundleIdentifier")
        .and_then(|v| v.as_string())
        .ok_or_else(|| {
            Error::Config(format!(
                "{} has no CFBundleIdentifier; pass --bundle-id or --app-id",
                info.display()
            ))
        })?;
    Ok(AppSelector::BundleId(id.to_owned()))
}

fn sev(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}

fn findings_text(out: &mut String, title: &str, findings: &[Finding]) {
    let count = |s| findings.iter().filter(|f| f.severity == s).count();
    let _ = writeln!(
        out,
        "{title}: {} error(s), {} warning(s), {} info",
        count(Severity::Error),
        count(Severity::Warning),
        count(Severity::Info)
    );
    let mut sorted: Vec<&Finding> = findings.iter().collect();
    sorted.sort_by_key(|f| std::cmp::Reverse(f.severity));
    for f in sorted {
        let _ = writeln!(out, "  {}[{}]: {}", sev(f.severity), f.code, f.message);
        if f.severity != Severity::Info && !f.fix.is_empty() {
            let _ = writeln!(out, "      fix: {}", f.fix);
        }
    }
}

fn opt_path(p: &Option<PathBuf>) -> Value {
    p.as_ref()
        .map_or(Value::Null, |p| Value::String(p.display().to_string()))
}

/// The report as JSON and as text. Contains no secrets: `PublishReport` holds none.
fn render(r: &PublishReport, xcode: &XcodeIdentity, xcode_problems: &[String]) -> (Value, String) {
    let mut t = String::new();
    let _ = writeln!(
        t,
        "macbox publish{}",
        if r.dry_run { " (dry run)" } else { "" }
    );
    let _ = writeln!(
        t,
        "xcode: {} ({}), SDK {} ({})",
        xcode.xcode_version, xcode.xcode_build, xcode.sdk_name, xcode.sdk_build
    );
    for p in xcode_problems {
        let _ = writeln!(t, "  warning: {p}");
    }
    // Errors here can be ones packaging fixed (icon, export compliance); the IPA preflight
    // below is what gates the upload.
    findings_text(
        &mut t,
        "preflight of the .app (before packaging)",
        &r.app_findings,
    );
    findings_text(&mut t, "preflight of the signed .ipa", &r.ipa_findings);
    if let Some(ipa) = &r.ipa_path {
        let _ = writeln!(t, "ipa: {}", ipa.display());
    }
    let _ = writeln!(
        t,
        "bundle id: {}  version {} ({})",
        r.bundle_id.as_deref().unwrap_or("?"),
        r.short_version.as_deref().unwrap_or("?"),
        r.build_version.as_deref().unwrap_or("?")
    );
    match &r.upload {
        None if r.dry_run => {
            let _ = writeln!(t, "upload: skipped (dry run)");
        }
        None => {
            let _ = writeln!(t, "upload: not done");
        }
        Some(u) => {
            let _ = writeln!(
                t,
                "upload: complete (app {}, buildUpload {})",
                u.app_id, u.build_upload_id
            );
        }
    }
    match &r.processed {
        Some(p) => {
            let _ = writeln!(
                t,
                "processing: {} (build {})",
                p.processing_state, p.build_id
            );
            for w in &p.upload_warnings {
                let _ = writeln!(t, "  warning: {w}");
            }
            for i in &p.upload_infos {
                let _ = writeln!(t, "  info: {i}");
            }
        }
        None if r.upload.is_some() => {
            let _ = writeln!(
                t,
                "processing: not waited for (check App Store Connect > TestFlight)"
            );
        }
        None => {}
    }
    if !r.testflight_group_ids.is_empty() {
        let _ = writeln!(
            t,
            "testflight: added to {} group(s)",
            r.testflight_group_ids.len()
        );
    }
    if let Some((id, state)) = &r.beta_review {
        let _ = writeln!(
            t,
            "beta review: submitted ({id}, {})",
            state.as_deref().unwrap_or("state unknown")
        );
    }
    if let Some(s) = &r.review_submission {
        let _ = writeln!(
            t,
            "app review: submitted ({}, {}){}",
            s.review_submission_id,
            s.state.as_deref().unwrap_or("state unknown"),
            if s.created_version {
                ", App Store version created"
            } else {
                ""
            }
        );
    }

    let details = |v: &[asc::StateDetail]| serde_json::to_value(v).unwrap_or(Value::Null);
    let json = json!({
        "ok": true,
        "dry_run": r.dry_run,
        "xcode": {
            "version": xcode.xcode_version,
            "build": xcode.xcode_build,
            "sdk_name": xcode.sdk_name,
            "sdk_build": xcode.sdk_build,
            "problems": xcode_problems,
        },
        "app_findings": r.app_findings,
        "ipa_findings": r.ipa_findings,
        "ipa": opt_path(&r.ipa_path),
        "bundle_id": r.bundle_id,
        "short_version": r.short_version,
        "build_version": r.build_version,
        "upload": r.upload.as_ref().map(|u| json!({
            "app_id": u.app_id,
            "build_upload_id": u.build_upload_id,
            "build_upload_file_id": u.build_upload_file_id,
        })),
        "processing": r.processed.as_ref().map(|p| json!({
            "build_id": p.build_id,
            "state": p.processing_state,
            "warnings": details(&p.upload_warnings),
            "infos": details(&p.upload_infos),
        })),
        "testflight_group_ids": r.testflight_group_ids,
        "beta_review": r.beta_review.as_ref().map(|(id, state)| json!({"id": id, "state": state})),
        "review_submission": r.review_submission.as_ref().map(|s| json!({
            "review_submission_id": s.review_submission_id,
            "app_store_version_id": s.app_store_version_id,
            "review_submission_item_id": s.review_submission_item_id,
            "state": s.state,
            "created_version": s.created_version,
        })),
    });
    (json, t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser as _;
    use macbox_publish::package::PreparedBundle;

    use crate::cli::{Cli, Command};

    const SECRET: &str = "s3cret-sentinel-pw";

    fn args(extra: &[&str]) -> PublishArgs {
        let mut v = vec![
            "macbox",
            "publish",
            "My.app",
            "--profile",
            "p.mobileprovision",
            "--p12",
            "d.p12",
            "--p12-password-env",
            "PW",
        ];
        v.extend_from_slice(extra);
        match Cli::try_parse_from(v).unwrap().command {
            Command::Publish(p) => *p,
            other => panic!("{other:?}"),
        }
    }

    fn xcode() -> XcodeIdentity {
        XcodeIdentity {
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

    /// A fresh P-256 PKCS#8 PEM, generated per run (never a real App Store Connect key).
    fn test_p8() -> String {
        use p256::pkcs8::{EncodePrivateKey as _, LineEnding};
        p256::ecdsa::SigningKey::random(&mut rand_core::OsRng)
            .to_pkcs8_pem(LineEnding::LF)
            .unwrap()
            .to_string()
    }

    #[test]
    fn auth_from_flags_then_env() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("AuthKey_FLAG.p8");
        let p8 = test_p8();
        std::fs::write(&key, &p8).unwrap();
        let key_s = key.to_string_lossy().into_owned();

        // Nothing set: a clear error that names the flags and env vars.
        let none = |_: &str| None;
        let e = format!("{:#}", resolve_auth(&args(&[]), &none).unwrap_err());
        assert!(
            e.contains("MACBOX_ASC_KEY_ID") && e.contains("--dry-run"),
            "{e}"
        );

        // Flags only: a team key.
        let a = args(&[
            "--asc-key-id",
            "FLAG",
            "--asc-issuer-id",
            "ISS",
            "--asc-key-file",
            &key_s,
        ]);
        let auth = resolve_auth(&a, &none).unwrap();
        assert_eq!((auth.key_id(), auth.issuer_id()), ("FLAG", Some("ISS")));

        // Env only, no issuer: an individual key; flags override env.
        let env = |k: &str| match k {
            "MACBOX_ASC_KEY_ID" => Some("ENVKEY".to_owned()),
            "MACBOX_ASC_KEY_P8" => Some(p8.clone()),
            _ => None,
        };
        let auth = resolve_auth(&args(&[]), &env).unwrap();
        assert_eq!((auth.key_id(), auth.issuer_id()), ("ENVKEY", None));
        let auth = resolve_auth(&args(&["--asc-key-id", "FLAG"]), &env).unwrap();
        assert_eq!(auth.key_id(), "FLAG");

        // --asc-key-file wins over MACBOX_ASC_KEY_P8: a bad file is an error.
        let bad = dir.path().join("bad.p8");
        std::fs::write(&bad, "not a key").unwrap();
        let e = resolve_auth(&args(&["--asc-key-file", bad.to_str().unwrap()]), &env).unwrap_err();
        let e = format!("{e:#}");
        assert!(e.contains("could not parse"), "{e}");
        assert!(
            !e.contains("not a key"),
            "key material must not be echoed: {e}"
        );
    }

    #[test]
    fn app_selector_order() {
        assert_eq!(
            app_selector(&args(&["--app-id", "123"])).unwrap(),
            AppSelector::Id("123".into())
        );
        assert_eq!(
            app_selector(&args(&["--bundle-id", "com.x"])).unwrap(),
            AppSelector::BundleId("com.x".into())
        );
        let dir = tempfile::tempdir().unwrap();
        let app = write_app(dir.path());
        let mut a = args(&[]);
        a.app = app;
        assert_eq!(
            app_selector(&a).unwrap(),
            AppSelector::BundleId("com.example.app".into())
        );
    }

    #[test]
    fn render_full_report() {
        let r = PublishReport {
            app_findings: vec![Finding {
                code: "icon-name-missing".into(),
                severity: Severity::Error,
                message: "no CFBundleIconName".into(),
                fix: "pass --icon".into(),
            }],
            ipa_findings: vec![Finding {
                code: "privacy-manifest".into(),
                severity: Severity::Warning,
                message: "no PrivacyInfo.xcprivacy".into(),
                fix: "add one".into(),
            }],
            ipa_path: Some("/out/Demo.ipa".into()),
            bundle_id: Some("com.example.app".into()),
            short_version: Some("1.2.3".into()),
            build_version: Some("45".into()),
            dry_run: false,
            upload: Some(asc::BuildRef {
                app_id: "6400000000".into(),
                build_upload_id: "bu-1".into(),
                build_upload_file_id: "buf-1".into(),
            }),
            processed: Some(asc::ProcessedBuild {
                build_id: "b-1".into(),
                processing_state: "VALID".into(),
                upload_warnings: vec![asc::StateDetail {
                    code: Some("ITMS-90078".into()),
                    description: Some("Missing push entitlement".into()),
                }],
                upload_infos: vec![],
            }),
            testflight_group_ids: vec!["g-1".into()],
            beta_review: Some(("brs-1".into(), Some("WAITING_FOR_REVIEW".into()))),
            review_submission: Some(asc::ReviewSubmissionRef {
                review_submission_id: "rs-1".into(),
                app_store_version_id: "v-1".into(),
                review_submission_item_id: "i-1".into(),
                state: Some("WAITING_FOR_REVIEW".into()),
                created_version: true,
            }),
        };
        let (j, t) = render(&r, &xcode(), &[]);
        assert_eq!(j["ok"], true);
        assert_eq!(j["upload"]["build_upload_id"], "bu-1");
        assert_eq!(j["processing"]["state"], "VALID");
        assert_eq!(j["processing"]["warnings"][0]["code"], "ITMS-90078");
        assert_eq!(j["ipa_findings"][0]["severity"], "warning");
        assert_eq!(j["review_submission"]["created_version"], true);
        assert_eq!(j["beta_review"]["state"], "WAITING_FOR_REVIEW");
        for needle in [
            "preflight of the .app (before packaging): 1 error(s)",
            "error[icon-name-missing]: no CFBundleIconName",
            "fix: pass --icon",
            "warning[privacy-manifest]",
            "ipa: /out/Demo.ipa",
            "bundle id: com.example.app  version 1.2.3 (45)",
            "upload: complete (app 6400000000, buildUpload bu-1)",
            "processing: VALID (build b-1)",
            "warning: ITMS-90078: Missing push entitlement",
            "testflight: added to 1 group(s)",
            "app review: submitted (rs-1, WAITING_FOR_REVIEW), App Store version created",
        ] {
            assert!(t.contains(needle), "missing {needle:?} in:\n{t}");
        }

        let dry = PublishReport {
            dry_run: true,
            ..Default::default()
        };
        let (j, t) = render(&dry, &xcode(), &["Xcode 16 is too old".into()]);
        assert_eq!(j["upload"], Value::Null);
        assert!(t.contains("(dry run)") && t.contains("upload: skipped (dry run)"));
        assert!(t.contains("warning: Xcode 16 is too old"));
    }

    // ---- end-to-end dry run with synthetic inputs (no Apple files) ----

    struct FakeToolchain;
    impl BundleToolchain for FakeToolchain {
        fn prepare_app(
            &self,
            xml: &str,
            _png: Option<&[u8]>,
            _dt: &str,
        ) -> macbox_core::Result<PreparedBundle> {
            Ok(PreparedBundle {
                info_plist_xml: xml.to_owned(),
                files: vec![("Assets.car".into(), b"car".to_vec())],
            })
        }
        fn stamp_nested(&self, xml: &str) -> macbox_core::Result<String> {
            Ok(xml.to_owned())
        }
    }

    /// A thin arm64 iOS executable: mach_header_64 + LC_BUILD_VERSION (iOS, minos 17.0,
    /// sdk 26.1) + an empty __TEXT segment + LC_LOAD_DYLIB libSystem. Unsigned.
    fn fake_macho() -> Vec<u8> {
        let mut cmds: Vec<u8> = Vec::new();
        let mut ncmds = 0u32;
        for x in [0x32u32, 24, 2, 17 << 16, (26 << 16) | (1 << 8), 0] {
            cmds.extend(x.to_le_bytes());
        }
        ncmds += 1;
        // LC_SEGMENT_64 __TEXT with one __text section.
        cmds.extend(0x19u32.to_le_bytes());
        cmds.extend((72u32 + 80).to_le_bytes());
        let mut seg = [0u8; 16];
        seg[..6].copy_from_slice(b"__TEXT");
        cmds.extend(seg);
        cmds.extend([0u8; 40]);
        cmds.extend(1u32.to_le_bytes());
        cmds.extend(0u32.to_le_bytes());
        let mut sect = [0u8; 16];
        sect[..6].copy_from_slice(b"__text");
        cmds.extend(sect);
        cmds.extend(seg);
        cmds.extend([0u8; 48]);
        ncmds += 1;
        // LC_LOAD_DYLIB
        let name = b"/usr/lib/libSystem.B.dylib\0";
        let size = (24 + name.len()).div_ceil(8) * 8;
        cmds.extend(0xcu32.to_le_bytes());
        cmds.extend((size as u32).to_le_bytes());
        cmds.extend(24u32.to_le_bytes());
        cmds.extend([0u8; 12]);
        cmds.extend(name);
        cmds.resize(cmds.len() + size - 24 - name.len(), 0);
        ncmds += 1;
        let mut out = Vec::new();
        for x in [
            0xfeed_facfu32,
            0x0100_000c,
            0,
            2,
            ncmds,
            cmds.len() as u32,
            0,
            0,
        ] {
            out.extend(x.to_le_bytes());
        }
        out.extend(cmds);
        out
    }

    fn write_app(dir: &Path) -> PathBuf {
        let app = dir.join("Demo.app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(
            app.join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.example.app</string>
<key>CFBundleExecutable</key><string>Demo</string>
<key>CFBundleName</key><string>Demo</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.2.3</string>
<key>CFBundleVersion</key><string>45</string>
<key>MinimumOSVersion</key><string>17.0</string>
<key>CFBundleSupportedPlatforms</key><array><string>iPhoneOS</string></array>
<key>UIRequiredDeviceCapabilities</key><array><string>arm64</string></array>
<key>LSRequiresIPhoneOS</key><true/>
<key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UISupportedInterfaceOrientations~ipad</key><array><string>UIInterfaceOrientationPortrait</string></array>
<key>UILaunchScreen</key><dict/>
</dict></plist>"#,
        )
        .unwrap();
        std::fs::write(app.join("Demo"), fake_macho()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(app.join("Demo"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        app
    }

    /// A fake App Store `.mobileprovision`: junk around an XML plist, as CMS would wrap it.
    fn write_profile(dir: &Path) -> PathBuf {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>AppIDName</key><string>Test</string>
<key>ApplicationIdentifierPrefix</key><array><string>TEAM123456</string></array>
<key>CreationDate</key><date>2026-01-01T00:00:00Z</date>
<key>Platform</key><array><string>iOS</string></array>
<key>Entitlements</key><dict>
<key>application-identifier</key><string>TEAM123456.com.example.app</string>
<key>com.apple.developer.team-identifier</key><string>TEAM123456</string>
<key>get-task-allow</key><false/>
<key>beta-reports-active</key><true/>
<key>keychain-access-groups</key><array><string>TEAM123456.*</string></array>
</dict>
<key>ExpirationDate</key><date>2099-01-01T00:00:00Z</date>
<key>Name</key><string>Test App Store</string>
<key>TeamIdentifier</key><array><string>TEAM123456</string></array>
<key>TeamName</key><string>Example Team</string>
<key>UUID</key><string>11111111-2222-3333-4444-555555555555</string>
</dict></plist>"#;
        let mut v = vec![0x30, 0x82, 0x1f, 0x00, 0x06, 0x09, 0x2a, 0x86, 0x48];
        v.extend(xml.as_bytes());
        v.extend([0xa0, 0x82, 0x0b, 0xff, 0x30, 0x82]);
        let p = dir.join("AppStore.mobileprovision");
        std::fs::write(&p, v).unwrap();
        p
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dry_run_end_to_end_with_synthetic_inputs() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let app = write_app(dir.path());
        let profile = write_profile(dir.path());
        let p12 = dir.path().join("dist.p12");
        std::fs::write(&p12, b"not-a-real-p12").unwrap();
        // A stand-in for rcodesign that records it ran but does not sign.
        let marker = dir.path().join("signed");
        let signer = dir.path().join("rcodesign");
        std::fs::write(
            &signer,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        std::fs::set_permissions(&signer, std::fs::Permissions::from_mode(0o755)).unwrap();
        let pw_var = "MACBOX_CLI_TEST_P12_PW";
        std::env::set_var(pw_var, SECRET);

        let mut a = args(&[
            "--dry-run",
            "--icon",
            "unused.png",
            "--uses-non-exempt-encryption",
            "false",
        ]);
        a.app = app;
        a.profile = profile;
        a.p12 = p12;
        a.p12_password_env = pw_var.into();
        a.rcodesign = Some(signer);
        let icon = dir.path().join("icon.png");
        std::fs::write(&icon, b"png").unwrap();
        a.icon = Some(icon);

        // A dry run must not look at App Store Connect credentials at all.
        let no_env = |_: &str| -> Option<String> { panic!("dry run read the environment") };
        let res = run_with(&a, xcode(), &FakeToolchain, &no_env).await;
        let ipa = dir.path().join("Demo.ipa");
        assert!(marker.exists(), "the signer ran");
        assert!(ipa.is_file(), "the ipa was written");
        let (id, v, b) = macbox_publish::ipa_versions(&ipa).unwrap();
        assert_eq!(
            (id.as_str(), v.as_str(), b.as_str()),
            ("com.example.app", "1.2.3", "45")
        );
        // The fake signer leaves the binary unsigned, so the IPA preflight gate (between
        // packaging and upload) must stop the run and say why.
        let text = format!(
            "{:#}",
            res.expect_err("unsigned ipa must not pass preflight")
        );
        assert!(
            text.contains("ipa preflight") && text.contains("binary-unsigned"),
            "{text}"
        );
        assert!(!text.contains(SECRET), "p12 password leaked: {text}");
    }
}
