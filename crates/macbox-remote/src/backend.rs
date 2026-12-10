//! [`SimctlBackend`]: a [`DeviceBackend`] driving the iOS Simulator with `xcrun simctl`.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, LogLine, LogQuery, Platform, Point,
    RemoteConfig, Result, Screenshot, Swipe, UiNode,
};

use crate::axcli::{self, AxCliSetting, AXCLI_INSTALL_HINT};
use crate::runner::{CommandOutput, CommandRunner, LocalRunner, SshRunner};
use crate::simctl::{
    log_show_argv, parse_device_list, parse_log_ndjson, select_device, simctl, SimDevice,
};

const LIST_TIMEOUT: Duration = Duration::from_secs(60);
const BOOT_TIMEOUT: Duration = Duration::from_secs(120);
const BOOTSTATUS_TIMEOUT: Duration = Duration::from_secs(600);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(300);
const APP_TIMEOUT: Duration = Duration::from_secs(60);
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(30);
const FS_TIMEOUT: Duration = Duration::from_secs(120);

const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// `sh -c` script run as `sh -c SCRIPT sh <remote_dir> <sub>`: make sure `remote_dir` is a
/// real directory owned by the calling user and mode 0700 (refusing a symlink or a directory
/// another account pre-created in a shared place like `/tmp`), then create the fresh private
/// per-operation directory `<remote_dir>/<sub>` (plain `mkdir`: fails if it already exists).
const WORKDIR_SCRIPT: &str = r#"d=$1
mkdir -p -m 700 "$d" || exit 1
if [ -L "$d" ] || [ ! -d "$d" ] || [ ! -O "$d" ]; then
  echo "macbox: $d is a symlink or not a directory owned by $(id -un); refusing to use it (set remote_dir to a private directory)" >&2
  exit 3
fi
chmod 700 "$d" && mkdir -m 700 "$d/$2""#;

/// Hint returned for operations simctl cannot do.
const WDA_HINT: &str = "`xcrun simctl` has no touch, keyboard or accessibility-tree commands (`simctl io` only \
captures screenshots/video and cannot inject touches). Run WebDriverAgent on this simulator and use the WDA \
backend (macbox-wda) for this, or install the optional accessibility-cli helper (set MACBOX_AXCLI or put \
accessibility-cli on the target's PATH).";

/// iOS Simulator backend over `xcrun simctl`, run locally ([`SimctlBackend::local`]) or on a
/// shared remote Mac over SSH ([`SimctlBackend::ssh`]).
///
/// Supported: boot, status, install (.app / .ipa), launch, terminate, screenshot, logs,
/// shutdown. `tap`, `swipe`, `type_text`, `press_button` and `ui_tree` need the optional
/// [accessibility-cli](crate::axcli) helper on the target Mac (see [`AxCliSetting`]); without
/// it they return [`Error::Unsupported`] with an install hint (simctl cannot do them; the
/// other route is WebDriverAgent).
pub struct SimctlBackend {
    runner: Box<dyn CommandRunner>,
    simulator: Option<String>,
    remote_dir: String,
    name: &'static str,
    /// UDID resolved by the last boot/lookup.
    udid: Mutex<Option<String>>,
    /// Whether/where to look for accessibility-cli.
    axcli: AxCliSetting,
    /// accessibility-cli path resolved by a successful probe (only successes are cached, so
    /// installing it later takes effect without a restart).
    axcli_path: Mutex<Option<String>>,
}

impl std::fmt::Debug for SimctlBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimctlBackend")
            .field("name", &self.name)
            .field("simulator", &self.simulator)
            .field("remote_dir", &self.remote_dir)
            .field("axcli", &self.axcli)
            .finish_non_exhaustive()
    }
}

impl SimctlBackend {
    /// Drive simulators on this Mac. `simulator` is a UDID or device name; `None` picks the
    /// first booted device (else an available iPhone on the newest iOS runtime).
    /// Scratch files (screenshots, extracted .ipa) go under `$TMPDIR/macbox`.
    /// accessibility-cli is configured from [`axcli::AXCLI_ENV`] ([`AxCliSetting::from_env`]).
    pub fn local(simulator: Option<String>) -> Self {
        let dir = std::env::temp_dir().join("macbox");
        Self::with_runner(
            Box::new(LocalRunner),
            simulator,
            dir.to_string_lossy().into_owned(),
        )
        .with_axcli(AxCliSetting::from_env())
    }

    /// Drive simulators on a remote Mac over SSH per [`RemoteConfig`]. Fails if `host` is
    /// unset or `remote_dir` is not an absolute path (a `~` would not be expanded: every
    /// remote argument is shell-quoted). accessibility-cli is configured from
    /// [`axcli::AXCLI_ENV`] in *this* process, naming a binary on the remote Mac.
    pub fn ssh(cfg: RemoteConfig) -> Result<Self> {
        validate_remote_dir(&cfg.remote_dir)?;
        let runner = SshRunner::new(&cfg)?;
        Ok(
            Self::with_runner(Box::new(runner), cfg.simulator, cfg.remote_dir)
                .with_axcli(AxCliSetting::from_env()),
        )
    }

    /// Use any [`CommandRunner`]; `remote_dir` is the scratch/upload directory on the target
    /// and must be an absolute path (operations that need it fail with [`Error::Config`]
    /// otherwise). It is created mode 0700 and must be owned by the target user; every
    /// upload, extraction and scratch file goes into its own fresh subdirectory.
    /// The accessibility-cli helper starts [`AxCliSetting::Off`]; see [`Self::with_axcli`].
    pub fn with_runner(
        runner: Box<dyn CommandRunner>,
        simulator: Option<String>,
        remote_dir: String,
    ) -> Self {
        let name = if runner.shares_filesystem() {
            "local-sim"
        } else {
            "remote-sim"
        };
        let remote_dir = match remote_dir.trim_end_matches('/') {
            "" => "/tmp/macbox".to_string(),
            d => d.to_string(),
        };
        SimctlBackend {
            runner,
            simulator,
            remote_dir,
            name,
            udid: Mutex::new(None),
            axcli: AxCliSetting::Off,
            axcli_path: Mutex::new(None),
        }
    }

    /// Use (or not) the optional accessibility-cli helper for `tap`, `swipe`, `type_text`,
    /// `press_button` and `ui_tree`.
    pub fn with_axcli(mut self, setting: AxCliSetting) -> Self {
        self.axcli = setting;
        *self.axcli_path.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self
    }

    /// The accessibility-cli setting in effect.
    pub fn axcli_setting(&self) -> &AxCliSetting {
        &self.axcli
    }

    /// Resolve the accessibility-cli binary on the target: `Ok(None)` if it is disabled or
    /// not found. A probe that cannot run at all (e.g. SSH down) is an error.
    pub async fn axcli_path(&self) -> Result<Option<String>> {
        let Some(candidate) = self.axcli.candidate() else {
            return Ok(None);
        };
        if let Some(p) = self
            .axcli_path
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        {
            return Ok(Some(p));
        }
        let out = self
            .runner
            .run(&axcli::probe_argv(candidate), None, FS_TIMEOUT)
            .await?;
        let found = if out.success() {
            axcli::parse_probe(&out.stdout_str())
        } else {
            None
        };
        match &found {
            Some(p) => {
                tracing::debug!(path = %p, "found accessibility-cli");
                *self.axcli_path.lock().unwrap_or_else(|p| p.into_inner()) = Some(p.clone());
            }
            None => tracing::debug!(candidate, "accessibility-cli not found on target"),
        }
        Ok(found)
    }

    /// The helper path, or the `Unsupported` error for `op` when it is off or absent.
    async fn require_axcli(&self, op: &str) -> Result<String> {
        match self.axcli_path().await? {
            Some(p) => Ok(p),
            None => Err(self.unsupported(op)),
        }
    }

    /// The scratch/upload directory on the target.
    pub fn remote_dir(&self) -> &str {
        &self.remote_dir
    }

    /// Run a command and fail on non-zero exit.
    async fn run_ok(&self, argv: Vec<String>, timeout: Duration) -> Result<CommandOutput> {
        self.runner.run(&argv, None, timeout).await?.check(&argv)
    }

    /// All simulator devices (`xcrun simctl list devices --json`).
    pub async fn devices(&self) -> Result<Vec<SimDevice>> {
        let out = self
            .run_ok(simctl(["list", "devices", "--json"]), LIST_TIMEOUT)
            .await?;
        parse_device_list(&out.stdout_str())
    }

    fn cached_udid(&self) -> Option<String> {
        self.udid.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn set_udid(&self, udid: &str) {
        *self.udid.lock().unwrap_or_else(|p| p.into_inner()) = Some(udid.to_string());
    }

    fn clear_udid(&self) {
        *self.udid.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// Pick the configured device from `devices`, preferring the UDID resolved earlier. If
    /// that UDID is gone (the simulator was deleted and recreated, so its UDID changed), the
    /// cache is dropped and the configured name/UDID is resolved again.
    fn select(&self, devices: &[SimDevice]) -> Result<SimDevice> {
        if let Some(cached) = self.cached_udid() {
            match select_device(devices, Some(&cached)) {
                Err(Error::NotFound(_)) => {
                    tracing::info!(udid = %cached, "cached simulator UDID is gone; re-resolving");
                    self.clear_udid();
                }
                other => return other,
            }
        }
        select_device(devices, self.simulator.as_deref())
    }

    /// The configured device, freshly listed (pinned to the UDID resolved earlier, if it
    /// still exists).
    pub async fn device(&self) -> Result<SimDevice> {
        let devices = self.devices().await?;
        let dev = self.select(&devices)?;
        self.set_udid(&dev.udid);
        Ok(dev)
    }

    async fn udid(&self) -> Result<String> {
        match self.cached_udid() {
            Some(u) => Ok(u),
            None => Ok(self.device().await?.udid),
        }
    }

    /// Create a fresh private (0700) directory under `remote_dir` for one operation, after
    /// checking that `remote_dir` itself is ours. The caller removes it when done.
    async fn op_dir(&self, stem: &str) -> Result<String> {
        validate_remote_dir(&self.remote_dir)?;
        let sub = unique_name(stem, "d");
        let argv = vec![
            "sh".to_string(),
            "-c".to_string(),
            WORKDIR_SCRIPT.to_string(),
            "sh".to_string(),
            self.remote_dir.clone(),
            sub.clone(),
        ];
        self.run_ok(argv, FS_TIMEOUT).await?;
        Ok(format!("{}/{sub}", self.remote_dir))
    }

    /// Upload `local` into the private directory `dir` on the target, keeping its file name
    /// (so a bundle stays `<X>.app`); returns its path there.
    async fn stage(&self, local: &Path, dir: &str) -> Result<String> {
        let file_name = local
            .file_name()
            .ok_or_else(|| {
                Error::Config(format!(
                    "artifact path {} has no file name",
                    local.display()
                ))
            })?
            .to_string_lossy()
            .into_owned();
        let remote = format!("{dir}/{file_name}");
        self.runner.upload(local, &remote).await?;
        Ok(remote)
    }

    /// Unzip an .ipa on the target into `dir` (which `unzip` creates) and return the path of
    /// `Payload/<X>.app`. The caller removes `dir`'s parent, so a failure here leaves nothing
    /// behind.
    async fn extract_ipa(&self, ipa: &str, dir: &str) -> Result<String> {
        self.run_ok(
            vec![
                "unzip".into(),
                "-q".into(),
                "-o".into(),
                ipa.into(),
                "-d".into(),
                dir.to_string(),
            ],
            INSTALL_TIMEOUT,
        )
        .await?;
        let payload = format!("{dir}/Payload");
        let out = self
            .run_ok(vec!["ls".into(), "-1".into(), payload.clone()], FS_TIMEOUT)
            .await?;
        let app = out
            .stdout_str()
            .lines()
            .map(|l| l.trim().trim_end_matches('/'))
            .find(|l| l.ends_with(".app"))
            .map(str::to_string)
            .ok_or_else(|| Error::NotFound(format!("no Payload/*.app inside {ipa}")))?;
        Ok(format!("{payload}/{app}"))
    }

    /// Best-effort `rm -rf`.
    async fn remove(&self, path: &str) {
        let argv = vec!["rm".to_string(), "-rf".to_string(), path.to_string()];
        if let Err(e) = self.run_ok(argv, FS_TIMEOUT).await {
            tracing::warn!(path, error = %e, "cleanup failed");
        }
    }

    async fn screenshot_via_file(&self, udid: &str) -> Result<Vec<u8>> {
        let dir = self.op_dir("screenshot").await?;
        let path = format!("{dir}/screenshot.png");
        let res = async {
            self.run_ok(
                simctl(["io", udid, "screenshot", "--type=png", path.as_str()]),
                SCREENSHOT_TIMEOUT,
            )
            .await?;
            let out = self
                .run_ok(vec!["cat".into(), path.clone()], SCREENSHOT_TIMEOUT)
                .await?;
            Ok::<_, Error>(out.stdout)
        }
        .await;
        self.remove(&dir).await;
        res
    }

    fn unsupported(&self, op: &str) -> Error {
        let why = match &self.axcli {
            AxCliSetting::Off => "accessibility-cli helper disabled".to_string(),
            AxCliSetting::Auto => format!(
                "accessibility-cli not found in the target's PATH ({})",
                axcli::AXCLI_NAME
            ),
            AxCliSetting::Path(p) => {
                format!("accessibility-cli {p:?} not found or not executable on the target")
            }
        };
        Error::unsupported(
            self.name,
            format!("{op}: {WDA_HINT} ({why}.) {AXCLI_INSTALL_HINT}"),
        )
    }
}

/// `remote_dir` must be absolute: arguments are shell-quoted, so `~/x` would become a
/// literal `~` directory under the login directory.
fn validate_remote_dir(dir: &str) -> Result<()> {
    if dir.starts_with('/') {
        Ok(())
    } else {
        Err(Error::Config(format!(
            "remote_dir {dir:?} must be an absolute path (`~` is not expanded); e.g. /Users/<user>/macbox"
        )))
    }
}

/// A file name unique across processes and calls (the remote Mac may be shared).
fn unique_name(stem: &str, ext: &str) -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "macbox-{stem}-{}-{nanos}-{}.{ext}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

#[async_trait]
impl DeviceBackend for SimctlBackend {
    fn name(&self) -> &str {
        self.name
    }

    async fn boot(&self) -> Result<()> {
        let dev = self.device().await?;
        if !dev.is_booted() {
            let argv = simctl(["boot", dev.udid.as_str()]);
            let out = self.runner.run(&argv, None, BOOT_TIMEOUT).await?;
            if !out.success() {
                // Tolerate a concurrent boot: decide from the device state, not the message.
                let now = self.device().await?;
                if !(now.is_booted() || now.state == "Booting") {
                    out.check(&argv)?;
                }
            }
        }
        // `bootstatus -b` boots if needed and blocks until the device has finished booting.
        self.run_ok(
            simctl(["bootstatus", dev.udid.as_str(), "-b"]),
            BOOTSTATUS_TIMEOUT,
        )
        .await?;
        Ok(())
    }

    async fn status(&self) -> Result<BackendStatus> {
        let status = |ready: bool, detail: String| BackendStatus {
            backend: self.name.to_string(),
            platform: Platform::Ios,
            ready,
            detail,
        };
        let devices = self.devices().await?;
        Ok(match self.select(&devices) {
            Ok(d) => status(
                d.is_booted(),
                format!("{} ({}) on {}: {}", d.name, d.udid, d.runtime, d.state),
            ),
            Err(Error::NotFound(m)) => status(false, m),
            Err(e) => return Err(e),
        })
    }

    async fn install(&self, artifact: &Artifact) -> Result<()> {
        if artifact.platform != Platform::Ios {
            return Err(Error::unsupported(
                self.name,
                format!(
                    "install of a {} artifact: the simctl backend installs iOS simulator apps only",
                    artifact.platform
                ),
            ));
        }
        let ext = artifact
            .path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "app" && ext != "ipa" {
            return Err(Error::Config(format!(
                "cannot install {}: expected a .app bundle or .ipa",
                artifact.path.display()
            )));
        }
        let meta = tokio::fs::metadata(&artifact.path)
            .await
            .map_err(|e| Error::NotFound(format!("{}: {e}", artifact.path.display())))?;
        if ext == "app" && !meta.is_dir() {
            return Err(Error::Config(format!(
                "{} is not a directory (.app bundles are directories)",
                artifact.path.display()
            )));
        }
        let udid = self.udid().await?;
        let uploaded = !self.runner.shares_filesystem();
        // Uploads and .ipa extraction get their own private directory, so concurrent
        // installs of same-named artifacts (and other users of a shared Mac) cannot clobber
        // or swap them. A local .app is installed in place.
        let work = if uploaded || ext == "ipa" {
            Some(self.op_dir("install").await?)
        } else {
            None
        };
        let result = async {
            let staged = match &work {
                Some(dir) if uploaded => self.stage(&artifact.path, dir).await?,
                _ => artifact.path.to_string_lossy().into_owned(),
            };
            let app = match &work {
                Some(dir) if ext == "ipa" => {
                    self.extract_ipa(&staged, &format!("{dir}/ipa")).await?
                }
                _ => staged,
            };
            self.run_ok(
                simctl(["install", udid.as_str(), app.as_str()]),
                INSTALL_TIMEOUT,
            )
            .await
        }
        .await;
        if let Some(dir) = &work {
            self.remove(dir).await;
        }
        result.map(|_| ())
    }

    async fn launch(&self, bundle_id: &str) -> Result<()> {
        let udid = self.udid().await?;
        self.run_ok(simctl(["launch", udid.as_str(), bundle_id]), APP_TIMEOUT)
            .await?;
        Ok(())
    }

    async fn terminate(&self, bundle_id: &str) -> Result<()> {
        let udid = self.udid().await?;
        let argv = simctl(["terminate", udid.as_str(), bundle_id]);
        let out = self.runner.run(&argv, None, APP_TIMEOUT).await?;
        // UNVERIFIED message text: CoreSimulator reports "found nothing to terminate" when the
        // app is not running; treat that as success so terminate is idempotent.
        if !out.success() && out.stderr_str().contains("found nothing to terminate") {
            return Ok(());
        }
        out.check(&argv)?;
        Ok(())
    }

    async fn screenshot(&self) -> Result<Screenshot> {
        let udid = self.udid().await?;
        // `-` writes the image to stdout; fall back to a temp file if that fails or yields no PNG.
        let out = self
            .runner
            .run(
                &simctl(["io", udid.as_str(), "screenshot", "--type=png", "-"]),
                None,
                SCREENSHOT_TIMEOUT,
            )
            .await?;
        if out.success() {
            if let Some(pos) = find(&out.stdout, PNG_SIG) {
                return Ok(Screenshot::from_bytes(out.stdout[pos..].to_vec()));
            }
        }
        tracing::debug!(code = ?out.code, "screenshot to stdout unavailable; using a temp file");
        let data = self.screenshot_via_file(&udid).await?;
        match find(&data, PNG_SIG) {
            Some(pos) => Ok(Screenshot::from_bytes(data[pos..].to_vec())),
            None => Err(Error::protocol(format!(
                "simctl screenshot produced no PNG data ({} bytes)",
                data.len()
            ))),
        }
    }

    async fn tap(&self, at: Point) -> Result<()> {
        let bin = self.require_axcli("tap").await?;
        let udid = self.udid().await?;
        self.run_ok(axcli::tap_argv(&bin, &udid, at)?, axcli::INPUT_TIMEOUT)
            .await?;
        Ok(())
    }

    async fn swipe(&self, swipe: Swipe) -> Result<()> {
        let bin = self.require_axcli("swipe").await?;
        let udid = self.udid().await?;
        let timeout = axcli::INPUT_TIMEOUT
            + Duration::from_secs_f64(if swipe.duration.is_finite() {
                swipe.duration.clamp(0.0, 600.0)
            } else {
                0.0
            });
        self.run_ok(axcli::swipe_argv(&bin, &udid, &swipe)?, timeout)
            .await?;
        Ok(())
    }

    async fn type_text(&self, text: &str) -> Result<()> {
        let bin = self.require_axcli("type_text").await?;
        let udid = self.udid().await?;
        let argv = axcli::type_argv(&bin, &udid, text)?;
        let out = self.run_ok(argv.clone(), axcli::TYPE_TIMEOUT).await?;
        if !axcli::type_succeeded(&out.stdout_str()) {
            return Err(Error::Process {
                command: crate::runner::join_quoted(&argv),
                code: out.code,
                stderr: format!(
                    "accessibility-cli did not report setting a value on the focused element: {}",
                    crate::runner::truncate(out.stdout_str().trim(), 1000)
                ),
            });
        }
        Ok(())
    }

    async fn press_button(&self, button: &str) -> Result<()> {
        let no_simctl = format!(
            "press_button('{button}'): `xcrun simctl` has no hardware-button command (`simctl ui` only changes \
             appearance/accessibility settings). Use the WDA backend (POST /wda/homescreen or \
             /session/:id/wda/pressButton)"
        );
        let Some(flag) = axcli::button_flag(button) else {
            return Err(Error::unsupported(
                self.name,
                format!(
                    "{no_simctl}; accessibility-cli only has --hid-home, --hid-lock, --hid-siri and --hid-side."
                ),
            ));
        };
        let Some(bin) = self.axcli_path().await? else {
            return Err(Error::unsupported(
                self.name,
                format!("{no_simctl}, or install the optional helper. {AXCLI_INSTALL_HINT}"),
            ));
        };
        let udid = self.udid().await?;
        self.run_ok(axcli::button_argv(&bin, &udid, flag), axcli::INPUT_TIMEOUT)
            .await?;
        Ok(())
    }

    async fn ui_tree(&self) -> Result<UiNode> {
        let bin = self.require_axcli("ui_tree").await?;
        let udid = self.udid().await?;
        let out = self
            .run_ok(axcli::tree_argv(&bin, &udid), axcli::TREE_TIMEOUT)
            .await?;
        axcli::parse_tree_json(&out.stdout_str())
    }

    async fn logs(&self, query: &LogQuery) -> Result<Vec<LogLine>> {
        let udid = self.udid().await?;
        let argv = log_show_argv(&udid, query.seconds, query.process.as_deref());
        let secs = if query.seconds.is_finite() {
            query.seconds.clamp(0.0, 86_400.0)
        } else {
            0.0
        };
        let timeout = Duration::from_secs(60) + Duration::from_secs_f64(secs);
        let out = self.run_ok(argv, timeout).await?;
        Ok(parse_log_ndjson(&out.stdout_str(), query.limit))
    }

    async fn shutdown(&self) -> Result<()> {
        let dev = self.device().await?;
        if dev.state == "Shutdown" {
            return Ok(());
        }
        let argv = simctl(["shutdown", dev.udid.as_str()]);
        let out = self.runner.run(&argv, None, BOOT_TIMEOUT).await?;
        if !out.success() && self.device().await?.state != "Shutdown" {
            out.check(&argv)?;
        }
        Ok(())
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
