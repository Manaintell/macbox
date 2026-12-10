//! `macbox release` and the `machost` backend: both talk to a `macbox-host` daemon on a Mac
//! (hosts/macbox-host) through [`macbox_hostclient`].
//!
//! The bearer token is read only from `MACBOX_HOST_TOKEN`, never from argv, and is never
//! printed. `release` streams the host's build log to stderr so stdout stays clean for
//! `--json`. See docs/RELEASE.md.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clap::{Args, ValueEnum};
use macbox_core::Error;
use macbox_hostclient::{
    release_with_report, AuthenticationKey, ExportMethod, HostClient, HostError, MacHostBackend,
    ReleaseOptions, SigningStyle,
};
use serde_json::json;

use crate::commands::Outcome;

/// Environment variable holding the macbox-host bearer token.
pub const TOKEN_ENV: &str = "MACBOX_HOST_TOKEN";
/// Environment variable holding the macbox-host base URL (same as `--host-url`).
pub const URL_ENV: &str = "MACBOX_HOST_URL";

/// Connection settings shared by `--backend machost` and `macbox release`.
#[derive(Debug, Clone, Default)]
pub struct HostOpts {
    /// `--host-url` / `$MACBOX_HOST_URL`.
    pub url: Option<String>,
    /// `--host-udid` (simulator device for `--backend machost`).
    pub udid: String,
    /// `--host-window-title`.
    pub window_title: Option<String>,
}

/// Build a [`HostClient`] from `--host-url` and `$MACBOX_HOST_TOKEN`.
pub fn host_client(opts: &HostOpts) -> macbox_core::Result<HostClient> {
    host_client_with(opts, &|k| std::env::var(k).ok())
}

fn host_client_with(
    opts: &HostOpts,
    env: &dyn Fn(&str) -> Option<String>,
) -> macbox_core::Result<HostClient> {
    let url = opts
        .url
        .clone()
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| {
            Error::Config(format!(
                "the machost backend and `macbox release` need the macbox-host URL: pass --host-url \
                 (or set {URL_ENV}), e.g. http://127.0.0.1:7420 through an SSH tunnel"
            ))
        })?;
    let token = env(TOKEN_ENV)
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| {
            Error::Config(format!(
                "{TOKEN_ENV} is not set: export the macbox-host bearer token (it is never taken on the command line)"
            ))
        })?;
    HostClient::new(url, token).map_err(host_error)
}

/// `--backend machost`: one simulator device on a macbox-host.
pub fn machost_backend(opts: &HostOpts) -> macbox_core::Result<MacHostBackend> {
    let mut b = MacHostBackend::new(host_client(opts)?, opts.udid.clone());
    if let Some(t) = opts.window_title.as_ref().filter(|t| !t.trim().is_empty()) {
        b = b.with_window_title(t.clone());
    }
    Ok(b)
}

/// Map a [`HostError`] to a macbox error: bad input becomes `Config`, local I/O `Io`, and
/// everything else `Protocol` (right for the device backend). `run` keeps host, transport and
/// build failures as raw [`HostError`]s instead, so `release` does not show the device hint.
fn host_error(e: HostError) -> Error {
    match e {
        HostError::Invalid(m) => Error::Config(m),
        HostError::Io(io) => Error::Io(io),
        other => Error::Protocol(other.to_string()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ReleasePlatform {
    Ios,
    Macos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SigningStyleArg {
    Automatic,
    Manual,
}

/// `macbox release`: upload an Xcode project to a macbox-host, run `xcodebuild archive` and
/// `-exportArchive` there, stream the log and download the signed artifact (docs/RELEASE.md).
/// Needs --host-url (or $MACBOX_HOST_URL) and $MACBOX_HOST_TOKEN; the host needs full Xcode.
/// Anyone holding the token can run code on that Mac (the project's build scripts run there).
#[derive(Debug, Args)]
pub struct ReleaseArgs {
    /// Local project root; everything under it (minus excludes) is synced to the host.
    #[arg(value_name = "PROJECT_DIR", default_value = ".")]
    pub project_dir: PathBuf,
    /// Xcode scheme to archive.
    #[arg(long)]
    pub scheme: String,
    /// .xcodeproj or .xcworkspace relative to PROJECT_DIR (default: auto-detected).
    #[arg(long, value_name = "PATH")]
    pub project: Option<String>,
    /// Build configuration (default: Release).
    #[arg(long)]
    pub configuration: Option<String>,
    /// Target platform.
    #[arg(long, value_enum, default_value_t = ReleasePlatform::Ios)]
    pub platform: ReleasePlatform,
    /// Export method: app-store | ad-hoc | development | enterprise | developer-id |
    /// mac-application (Xcode 15.3+ names app-store-connect, release-testing and debugging
    /// are accepted too).
    #[arg(long, value_name = "METHOD", default_value = "app-store")]
    pub export_method: String,
    /// Apple Developer team ID.
    #[arg(long, value_name = "ID")]
    pub team_id: Option<String>,
    /// Code-signing style.
    #[arg(long, value_enum)]
    pub signing_style: Option<SigningStyleArg>,
    /// Pass -allowProvisioningUpdates to xcodebuild.
    #[arg(long)]
    pub allow_provisioning_updates: bool,
    /// App Store Connect API key (.p8) path *on the host* (with --auth-key-id and
    /// --auth-key-issuer-id).
    #[arg(long, value_name = "HOST_PATH", requires_all = ["auth_key_id", "auth_key_issuer_id"])]
    pub auth_key_path: Option<String>,
    /// App Store Connect API key ID.
    #[arg(long, value_name = "ID", requires = "auth_key_path")]
    pub auth_key_id: Option<String>,
    /// App Store Connect API issuer ID.
    #[arg(long, value_name = "ID", requires = "auth_key_path")]
    pub auth_key_issuer_id: Option<String>,
    /// Provisioning profile for a bundle ID, BUNDLE_ID=PROFILE_NAME_OR_UUID (repeatable).
    #[arg(long = "provisioning-profile", value_name = "BUNDLE=PROFILE", value_parser = parse_kv)]
    pub provisioning_profiles: Vec<(String, String)>,
    /// Extra build setting, KEY=VALUE (repeatable; validated by the host).
    #[arg(long = "build-setting", value_name = "KEY=VALUE", value_parser = parse_kv)]
    pub build_settings: Vec<(String, String)>,
    /// Reuse this host workspace (incremental upload, warm DerivedData). Printed by a
    /// previous release.
    #[arg(long, value_name = "ID")]
    pub workspace_id: Option<String>,
    /// Name for a newly created workspace.
    #[arg(long, value_name = "NAME")]
    pub workspace_name: Option<String>,
    /// Extra name / `*suffix` pattern to skip while collecting files (repeatable; added to
    /// the defaults).
    #[arg(long = "exclude", value_name = "PATTERN")]
    pub excludes: Vec<String>,
    /// Keep host files that no longer exist locally.
    #[arg(long)]
    pub keep_stale: bool,
    /// Where to write the artifact (default: PROJECT_DIR/build/macbox-release).
    #[arg(short, long, value_name = "DIR")]
    pub output_dir: Option<PathBuf>,
    /// Build-job deadline on the host, in seconds (60 - 14400).
    #[arg(long, value_name = "SECS", default_value_t = 3600)]
    pub timeout: u64,
}

fn parse_kv(s: &str) -> Result<(String, String), String> {
    match s.split_once('=') {
        Some((k, v)) if !k.trim().is_empty() => Ok((k.trim().to_string(), v.to_string())),
        _ => Err(format!("expected KEY=VALUE, got {s:?}")),
    }
}

impl ReleaseArgs {
    /// The library options (without the log sink).
    fn options(&self, host: HostClient) -> macbox_core::Result<ReleaseOptions> {
        let mut o = ReleaseOptions::new(host, self.project_dir.clone(), self.scheme.clone());
        o.project = self.project.clone();
        o.configuration = self.configuration.clone();
        o.platform = match self.platform {
            ReleasePlatform::Ios => macbox_core::Platform::Ios,
            ReleasePlatform::Macos => macbox_core::Platform::Macos,
        };
        o.export_method = self
            .export_method
            .parse::<ExportMethod>()
            .map_err(host_error)?;
        o.team_id = self.team_id.clone();
        o.signing_style = self.signing_style.map(|s| match s {
            SigningStyleArg::Automatic => SigningStyle::Automatic,
            SigningStyleArg::Manual => SigningStyle::Manual,
        });
        o.allow_provisioning_updates = self.allow_provisioning_updates;
        if let (Some(path), Some(key_id), Some(issuer_id)) = (
            &self.auth_key_path,
            &self.auth_key_id,
            &self.auth_key_issuer_id,
        ) {
            o.authentication_key = Some(AuthenticationKey {
                path: path.clone(),
                key_id: key_id.clone(),
                issuer_id: issuer_id.clone(),
            });
        }
        o.provisioning_profiles = self
            .provisioning_profiles
            .iter()
            .cloned()
            .collect::<BTreeMap<_, _>>();
        o.build_settings = self.build_settings.iter().cloned().collect();
        o.workspace_id = self.workspace_id.clone();
        o.workspace_name = self.workspace_name.clone();
        o.excludes.extend(self.excludes.iter().cloned());
        o.delete_stale = !self.keep_stale;
        o.output_dir = self.output_dir.clone();
        if !(60..=14_400).contains(&self.timeout) {
            return Err(Error::Config(format!(
                "--timeout must be 60-14400 seconds, got {}",
                self.timeout
            )));
        }
        o.timeout = Duration::from_secs(self.timeout);
        // Validate fields the host would reject, before uploading anything.
        if let Some(p) = &o.project {
            o.build_request(p).map_err(host_error)?;
        }
        Ok(o)
    }
}

/// Run `macbox release`.
pub async fn run(args: &ReleaseArgs, host: &HostOpts) -> anyhow::Result<Outcome> {
    let mut opts = args.options(host_client(host)?)?;
    opts.on_log = Some(Arc::new(|s: &str| eprint!("{s}")));
    let report = release_with_report(opts).await.map_err(|e| match e {
        // Bad input / local I/O keep their config / io kinds. Host answers, transport errors
        // and build failures (job id + log tail) stay as-is: exit 1 with a generic hint, not
        // the device-protocol hint.
        HostError::Invalid(_) | HostError::Io(_) => host_error(e).into(),
        e => anyhow::Error::new(e),
    })?;
    let a = &report.artifact;
    let text = format!(
        "released {} ({}, {} bytes, sha256 {})\nworkspace {} (reuse with --workspace-id {}); job {}; \
         sync: {} files, {} uploaded, {} unchanged, {} deleted",
        a.path.display(),
        report.downloaded.kind,
        report.downloaded.size_bytes,
        report.downloaded.sha256,
        report.workspace.id,
        report.workspace.id,
        report.job.id,
        report.sync.files_total,
        report.sync.files_uploaded,
        report.sync.unchanged,
        report.sync.deleted,
    );
    Ok(Outcome::new(
        json!({
            "ok": true,
            "artifact": a,
            "downloaded": report.downloaded,
            "workspace_id": report.workspace.id,
            "job_id": report.job.id,
            "project": report.project,
            "sync": {
                "files_total": report.sync.files_total,
                "files_uploaded": report.sync.files_uploaded,
                "bytes_uploaded": report.sync.bytes_uploaded,
                "unchanged": report.sync.unchanged,
                "deleted": report.sync.deleted,
                "batches": report.sync.batches,
            },
        }),
        text,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(url: Option<&str>) -> HostOpts {
        HostOpts {
            url: url.map(str::to_string),
            udid: "booted".into(),
            window_title: None,
        }
    }

    #[test]
    fn missing_url_or_token_is_a_config_error_naming_the_variable() {
        let e = host_client_with(&opts(None), &|_| Some("t".repeat(40))).unwrap_err();
        assert!(
            matches!(&e, Error::Config(m) if m.contains("--host-url")),
            "{e}"
        );
        let e = host_client_with(&opts(Some("http://127.0.0.1:7420")), &|_| None).unwrap_err();
        assert!(
            matches!(&e, Error::Config(m) if m.contains(TOKEN_ENV)),
            "{e}"
        );
        let e = host_client_with(&opts(Some("ftp://x")), &|_| Some("t".into())).unwrap_err();
        assert!(matches!(e, Error::Config(_)));
        assert!(
            host_client_with(&opts(Some("http://127.0.0.1:7420")), &|_| Some(
                "t".repeat(40)
            ))
            .is_ok()
        );
    }

    #[test]
    fn kv_parser() {
        assert_eq!(parse_kv("A=b=c").unwrap(), ("A".into(), "b=c".into()));
        assert!(parse_kv("novalue").is_err());
        assert!(parse_kv("=x").is_err());
    }
}
