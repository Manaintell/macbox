//! Code signing and notarization via the `rcodesign` CLI (docs/research/rcodesign.md, critic.md).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use macbox_core::process::{require_tool, run};
use macbox_core::{Artifact, Error, Platform, Result, SignConfig};
use tokio::process::Command;

use crate::argv::{rcodesign_notary_args, rcodesign_sign_args, SignArgs};

pub(crate) const RCODESIGN_HINT: &str = "cargo install apple-codesign (provides `rcodesign`)";
const SIGN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const ZIP_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// `--max-wait-seconds` for notarization; the process timeout adds a margin for upload.
pub const NOTARY_MAX_WAIT_SECS: u64 = 30 * 60;
const NOTARY_UPLOAD_MARGIN: Duration = Duration::from_secs(15 * 60);

/// Signing credentials materialized for one rcodesign invocation. The password temp file is
/// deleted when this is dropped, so keep it alive until the child exits.
#[derive(Debug)]
pub(crate) struct P12Creds {
    pub p12: PathBuf,
    pub password_file: tempfile::NamedTempFile,
}

/// Resolve the p12 and write its password (from the env var named in `cfg`) to a private temp
/// file. `getenv` is injected so tests do not touch the process environment.
pub(crate) fn prepare_p12(
    cfg: &SignConfig,
    getenv: impl Fn(&str) -> Option<String>,
) -> Result<Option<P12Creds>> {
    let Some(p12) = &cfg.p12_file else {
        return Ok(None);
    };
    if !p12.is_file() {
        return Err(Error::Config(format!(
            "sign.p12_file {} does not exist",
            p12.display()
        )));
    }
    let var = cfg.p12_password_env.as_deref().ok_or_else(|| {
        Error::Config(
            "sign.p12_file is set but sign.p12_password_env is not (rcodesign would prompt)".into(),
        )
    })?;
    let pw = getenv(var).ok_or_else(|| {
        Error::Config(format!(
            "environment variable {var} (p12 password) is not set"
        ))
    })?;
    if pw.is_empty() {
        return Err(Error::Config(format!(
            "environment variable {var} (p12 password) is empty"
        )));
    }
    if pw.contains(['\n', '\r']) {
        // rcodesign only reads the first line of the password file.
        return Err(Error::Config(format!(
            "environment variable {var} contains a newline"
        )));
    }
    // NamedTempFile is created with mode 0600 on unix.
    let mut f = tempfile::Builder::new()
        .prefix("macbox-p12pw-")
        .tempfile()?;
    f.write_all(pw.as_bytes())?;
    f.write_all(b"\n")?;
    f.flush()?;
    let p12 = std::path::absolute(p12)?;
    Ok(Some(P12Creds {
        p12,
        password_file: f,
    }))
}

/// Code-sign an artifact in place with `rcodesign sign`.
///
/// - No `p12_file` in `cfg` => ad-hoc signing (no network access).
/// - With `p12_file`, the password is read from the env var named by `p12_password_env`,
///   written to a 0600 temp file and passed via `--p12-password-file` (never on argv).
/// - Entitlements are passed as `-e @main:/abs/path` (critic.md).
/// - `.ipa` inputs are unzipped, their `Payload/*.app` signed, and re-zipped in place
///   (rcodesign cannot sign zip archives).
///
/// # Errors
///
/// [`Error::ToolMissing`] (rcodesign/zip/unzip), [`Error::Config`] for bad credentials,
/// [`Error::NotFound`] if the artifact is missing, [`Error::Process`]/[`Error::Timeout`] from
/// rcodesign.
pub async fn sign(cfg: &SignConfig, artifact: &Artifact) -> Result<Artifact> {
    sign_with_env(cfg, artifact, |k| std::env::var(k).ok()).await
}

pub(crate) async fn sign_with_env(
    cfg: &SignConfig,
    artifact: &Artifact,
    getenv: impl Fn(&str) -> Option<String>,
) -> Result<Artifact> {
    if !artifact.path.exists() {
        return Err(Error::NotFound(format!(
            "artifact {}",
            artifact.path.display()
        )));
    }
    if artifact.platform == Platform::Linux {
        return Err(Error::Config(format!(
            "{} is a Linux build; code signing applies to Apple (ios/macos) artifacts only",
            artifact.path.display()
        )));
    }
    let entitlements = match &cfg.entitlements {
        Some(e) if !e.is_file() => {
            return Err(Error::Config(format!(
                "sign.entitlements {} does not exist",
                e.display()
            )))
        }
        Some(e) => Some(std::path::absolute(e)?),
        None => None,
    };
    let creds = prepare_p12(cfg, getenv)?;
    let rcodesign = require_tool("rcodesign", RCODESIGN_HINT)?;
    let mut args = sign_args(cfg, artifact.platform, creds.as_ref(), entitlements);
    // Kept alive until rcodesign exits: holds the generated Electron entitlement plists.
    let _electron_plists =
        if artifact.platform == Platform::Macos && is_electron_app(&artifact.path) {
            Some(electron_entitlements(&artifact.path, &mut args)?)
        } else {
            None
        };

    if is_ipa(&artifact.path) {
        sign_ipa(&rcodesign, &artifact.path, &args).await?;
    } else {
        let mut c = Command::new(&rcodesign);
        c.args(rcodesign_sign_args(&artifact.path, &args)?);
        run(c, SIGN_TIMEOUT).await?;
    }
    drop(creds); // password file removed only after rcodesign exited
    Ok(Artifact {
        signed: true,
        ..artifact.clone()
    })
}

/// rcodesign settings for this artifact. macOS artifacts signed with a p12 get the hardened
/// runtime (Apple's notary service requires it); with an App Store Connect key configured
/// (notarization intended) they use `--for-notarization`, which also covers nested Mach-Os.
/// iOS and ad-hoc signing leave both off.
///
/// Timestamps: iOS p12 signing passes `--timestamp-url none`. That matches Apple's `codesign`,
/// whose default requests a secure timestamp only when the leaf certificate is a Developer ID
/// certificate (Security, OSX/libsecurity_codesigning/lib/CodeSigner.cpp,
/// `SecCodeSigner::Parser::Parser`: "pick default" → `certificateHasField(signerCert,
/// devIdLeafMarkerOID)`), and keeps signing offline. macOS keeps rcodesign's default server
/// (Developer ID and notarization need the timestamp).
fn sign_args(
    cfg: &SignConfig,
    platform: Platform,
    creds: Option<&P12Creds>,
    entitlements: Option<PathBuf>,
) -> SignArgs {
    let macos_identity = creds.is_some() && platform == Platform::Macos;
    SignArgs {
        p12_file: creds.map(|c| c.p12.clone()),
        p12_password_file: creds.map(|c| c.password_file.path().to_path_buf()),
        entitlements,
        hardened_runtime: macos_identity,
        for_notarization: macos_identity && cfg.api_key_file.is_some(),
        scoped_entitlements: Vec::new(),
        timestamp_url: (creds.is_some() && platform == Platform::Ios).then(|| "none".to_owned()),
        team_name: None,
    }
}

/// An Electron macOS bundle: `X.app/Contents/Frameworks/Electron Framework.framework`
/// (electron-builder's layout, docs/research/electron.md).
pub(crate) fn is_electron_app(app: &Path) -> bool {
    app.join("Contents/Frameworks/Electron Framework.framework")
        .is_dir()
}

/// Add Electron's per-component entitlements to `args` (one `-e <scope>:<plist>` per helper,
/// plus `@main` unless `[sign] entitlements` already set it), following electron-builder /
/// @electron/osx-sign defaults ([`macbox_electron::electron_entitlement_scopes`]). Entitlements
/// are not inherited by nested bundles in rcodesign, hence the explicit scopes.
///
/// Unverified: whether one recursive `rcodesign sign` with these scopes produces a bundle that
/// passes notarization for current Electron releases (docs/research/electron.md "Open
/// questions"; rcodesign issue #118).
///
/// Returns the temp dir holding the generated plists; keep it until rcodesign exits.
pub(crate) fn electron_entitlements(app: &Path, args: &mut SignArgs) -> Result<tempfile::TempDir> {
    let scopes = macbox_electron::electron_entitlement_scopes(app)?;
    let dir = tempfile::Builder::new()
        .prefix("macbox-electron-ent-")
        .tempdir()?;
    let dir_path = std::path::absolute(dir.path())?;
    for (i, sc) in scopes.iter().enumerate() {
        let file = dir_path.join(format!("ent-{i}.plist"));
        std::fs::write(&file, sc.kind.plist())?;
        if sc.scope == "@main" {
            if args.entitlements.is_none() {
                args.entitlements = Some(file);
            }
        } else {
            args.scoped_entitlements.push((sc.scope.clone(), file));
        }
    }
    tracing::info!(
        app = %app.display(),
        scopes = scopes.len(),
        "electron app: signing helpers with scoped entitlements"
    );
    Ok(dir)
}

fn is_ipa(p: &Path) -> bool {
    p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ipa"))
}

async fn sign_ipa(rcodesign: &Path, ipa: &Path, args: &SignArgs) -> Result<()> {
    let unzip = require_tool("unzip", "install unzip")?;
    let zip = require_tool("zip", "install zip")?;
    let ipa = std::path::absolute(ipa)?;
    let work = tempfile::Builder::new().prefix("macbox-ipa-").tempdir()?;

    let mut c = Command::new(&unzip);
    c.arg("-q").arg(&ipa).arg("-d").arg(work.path());
    run(c, ZIP_TIMEOUT).await?;

    let apps: Vec<PathBuf> = std::fs::read_dir(work.path().join("Payload"))
        .map_err(|_| Error::Config(format!("{} has no Payload/ directory", ipa.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .collect();
    let [app] = apps.as_slice() else {
        return Err(Error::Config(format!(
            "{} must contain exactly one Payload/*.app, found {}",
            ipa.display(),
            apps.len()
        )));
    };
    let mut c = Command::new(rcodesign);
    c.args(rcodesign_sign_args(app, args)?);
    run(c, SIGN_TIMEOUT).await?;

    // Re-zip the whole extracted tree (Payload plus any other top-level entries), with symlinks
    // preserved like xtool's `zip -yqru0 app.ipa Payload` (ProcessZIPCompressor.swift:11-24),
    // next to the original, then atomically replace it.
    let tmp_ipa = ipa.with_extension("ipa.macbox-signing");
    if tmp_ipa.exists() {
        std::fs::remove_file(&tmp_ipa)?;
    }
    let mut c = Command::new(&zip);
    c.arg("-yqr")
        .arg(&tmp_ipa)
        .arg(".")
        .current_dir(work.path());
    run(c, ZIP_TIMEOUT).await?;
    std::fs::rename(&tmp_ipa, &ipa)?;
    Ok(())
}

/// Validate a notarization request before invoking rcodesign.
pub(crate) fn check_notarize_input(path: &Path, staple: bool) -> Result<()> {
    if !path.exists() {
        return Err(Error::NotFound(format!("{}", path.display())));
    }
    if staple && path.is_file() {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "dmg" | "pkg" | "xar") {
            // stapling.rs:300-330: only bundles, DMGs and XARs can be stapled.
            return Err(Error::Config(format!(
                "cannot staple {}: rcodesign staples .app bundles, .dmg and .pkg/.xar only (not zip or Mach-O)",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Submit `path` (an `.app` bundle, `.zip`, `.dmg` or `.pkg`) to Apple's Notary service with
/// `rcodesign notary-submit --api-key-file <json> --wait [--staple]`, waiting up to
/// [`NOTARY_MAX_WAIT_SECS`].
///
/// `cfg.api_key_file` must be the JSON written by `rcodesign encode-app-store-connect-api-key`.
///
/// # Errors
///
/// [`Error::Config`] without an API key or when stapling an unstaplable path,
/// [`Error::ToolMissing`] without rcodesign, [`Error::Process`]/[`Error::Timeout`] on failure.
pub async fn notarize(cfg: &SignConfig, path: &Path, staple: bool) -> Result<()> {
    let key = cfg.api_key_file.as_ref().ok_or_else(|| {
        Error::Config("sign.api_key_file is required for notarization (rcodesign encode-app-store-connect-api-key)".into())
    })?;
    if !key.is_file() {
        return Err(Error::Config(format!(
            "sign.api_key_file {} does not exist",
            key.display()
        )));
    }
    check_notarize_input(path, staple)?;
    let rcodesign = require_tool("rcodesign", RCODESIGN_HINT)?;
    let mut c = Command::new(rcodesign);
    c.args(rcodesign_notary_args(
        path,
        key,
        staple,
        NOTARY_MAX_WAIT_SECS,
    ));
    run(
        c,
        Duration::from_secs(NOTARY_MAX_WAIT_SECS) + NOTARY_UPLOAD_MARGIN,
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardened_runtime_only_for_macos_p12() {
        // Regression: macOS p12 signing never enabled the hardened runtime, so notarization
        // was rejected.
        let d = tempfile::tempdir().unwrap();
        let p12 = d.path().join("c.p12");
        std::fs::write(&p12, b"fake").unwrap();
        let mut cfg = SignConfig {
            p12_file: Some(p12),
            p12_password_env: Some("PW".into()),
            ..Default::default()
        };
        let creds = prepare_p12(&cfg, |_| Some("pw".into())).unwrap().unwrap();
        let mac = sign_args(&cfg, Platform::Macos, Some(&creds), None);
        assert!(mac.hardened_runtime && !mac.for_notarization);
        assert_eq!(
            mac.timestamp_url, None,
            "macOS keeps rcodesign's timestamp server"
        );
        let ios = sign_args(&cfg, Platform::Ios, Some(&creds), None);
        assert!(!ios.hardened_runtime && !ios.for_notarization);
        // iOS distribution signing: no secure timestamp (codesign's default for non-Developer ID
        // certificates), so signing needs no network.
        assert_eq!(ios.timestamp_url.as_deref(), Some("none"));
        assert!(
            crate::argv::rcodesign_sign_args(Path::new("/w/A.app"), &ios)
                .unwrap()
                .windows(2)
                .any(|w| w[0] == "--timestamp-url" && w[1] == "none")
        );
        let adhoc = sign_args(&cfg, Platform::Macos, None, None);
        assert!(!adhoc.hardened_runtime && !adhoc.for_notarization);
        assert_eq!(adhoc.timestamp_url, None);
        cfg.api_key_file = Some("/k/api.json".into());
        let notarize = sign_args(&cfg, Platform::Macos, Some(&creds), None);
        assert!(notarize.for_notarization);
        assert!(
            crate::argv::rcodesign_sign_args(Path::new("/w/A.app"), &notarize)
                .unwrap()
                .iter()
                .any(|a| a == "--for-notarization")
        );
    }

    #[test]
    fn p12_password_file() {
        let d = tempfile::tempdir().unwrap();
        let p12 = d.path().join("c.p12");
        std::fs::write(&p12, b"fake").unwrap();

        assert!(prepare_p12(&SignConfig::default(), |_| None)
            .unwrap()
            .is_none());

        let mut cfg = SignConfig {
            p12_file: Some(p12.clone()),
            ..Default::default()
        };
        assert!(matches!(
            prepare_p12(&cfg, |_| Some("x".into())),
            Err(Error::Config(_))
        ));

        cfg.p12_password_env = Some("MACBOX_TEST_PW".into());
        assert!(matches!(prepare_p12(&cfg, |_| None), Err(Error::Config(_))));
        assert!(matches!(
            prepare_p12(&cfg, |_| Some(String::new())),
            Err(Error::Config(_))
        ));
        assert!(matches!(
            prepare_p12(&cfg, |_| Some("a\nb".into())),
            Err(Error::Config(_))
        ));

        let creds = prepare_p12(&cfg, |k| (k == "MACBOX_TEST_PW").then(|| "s3cret".into()))
            .unwrap()
            .unwrap();
        assert_eq!(creds.p12, p12);
        let pw_path = creds.password_file.path().to_path_buf();
        assert_eq!(std::fs::read_to_string(&pw_path).unwrap(), "s3cret\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&pw_path).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        drop(creds);
        assert!(!pw_path.exists(), "password file must be removed");

        let missing = SignConfig {
            p12_file: Some(d.path().join("nope.p12")),
            ..cfg
        };
        assert!(matches!(
            prepare_p12(&missing, |_| Some("x".into())),
            Err(Error::Config(_))
        ));
    }

    #[test]
    fn notarize_checks() {
        let d = tempfile::tempdir().unwrap();
        let zip = d.path().join("a.zip");
        std::fs::write(&zip, b"PK").unwrap();
        assert!(check_notarize_input(&zip, false).is_ok());
        assert!(matches!(
            check_notarize_input(&zip, true),
            Err(Error::Config(_))
        ));
        let app = d.path().join("A.app");
        std::fs::create_dir(&app).unwrap();
        assert!(check_notarize_input(&app, true).is_ok());
        assert!(matches!(
            check_notarize_input(&d.path().join("x.dmg"), true),
            Err(Error::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn notarize_requires_key() {
        let d = tempfile::tempdir().unwrap();
        let r = notarize(&SignConfig::default(), d.path(), false).await;
        assert!(matches!(r, Err(Error::Config(_))));
    }

    #[tokio::test]
    async fn sign_missing_artifact_and_entitlements() {
        let d = tempfile::tempdir().unwrap();
        let a = Artifact {
            path: d.path().join("none.app"),
            platform: Platform::Macos,
            bundle_id: None,
            signed: false,
        };
        assert!(matches!(
            sign_with_env(&SignConfig::default(), &a, |_| None).await,
            Err(Error::NotFound(_))
        ));
        let a = Artifact {
            path: d.path().to_path_buf(),
            ..a
        };
        let cfg = SignConfig {
            entitlements: Some(d.path().join("missing.plist")),
            ..Default::default()
        };
        assert!(matches!(
            sign_with_env(&cfg, &a, |_| None).await,
            Err(Error::Config(_))
        ));
    }

    #[test]
    fn electron_app_gets_scoped_entitlements() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("My App.app");
        let fw = app.join("Contents/Frameworks");
        std::fs::create_dir_all(fw.join("Electron Framework.framework")).unwrap();
        std::fs::create_dir_all(fw.join("My App Helper (GPU).app")).unwrap();
        std::fs::create_dir_all(fw.join("My App Helper (Plugin).app")).unwrap();
        assert!(is_electron_app(&app));
        assert!(!is_electron_app(d.path()));

        let mut args = SignArgs::default();
        let keep = electron_entitlements(&app, &mut args).unwrap();
        let main = args.entitlements.clone().unwrap();
        assert!(main.starts_with(std::path::absolute(keep.path()).unwrap()));
        assert!(std::fs::read_to_string(&main)
            .unwrap()
            .contains("com.apple.security.cs.allow-jit"));
        let scopes: Vec<&str> = args
            .scoped_entitlements
            .iter()
            .map(|(s, _)| s.as_str())
            .collect();
        assert_eq!(
            scopes,
            [
                "Contents/Frameworks/My App Helper (GPU).app",
                "Contents/Frameworks/My App Helper (Plugin).app"
            ]
        );
        let plugin = std::fs::read_to_string(&args.scoped_entitlements[1].1).unwrap();
        assert!(plugin.contains("disable-library-validation"));
        // argv is well formed (absolute plists, valid scopes).
        crate::argv::rcodesign_sign_args(&app, &args).unwrap();

        // A user-supplied main entitlements file wins over the Electron default.
        let mut args = SignArgs {
            entitlements: Some("/user/ent.plist".into()),
            ..Default::default()
        };
        let _keep = electron_entitlements(&app, &mut args).unwrap();
        assert_eq!(
            args.entitlements.as_deref(),
            Some(Path::new("/user/ent.plist"))
        );
        assert_eq!(args.scoped_entitlements.len(), 2);
    }

    #[tokio::test]
    async fn linux_artifacts_are_not_signed() {
        let d = tempfile::tempdir().unwrap();
        let art = Artifact {
            path: d.path().to_path_buf(),
            platform: Platform::Linux,
            bundle_id: None,
            signed: false,
        };
        let e = sign_with_env(&SignConfig::default(), &art, |_| None)
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Config(_)), "{e}");
    }
}
