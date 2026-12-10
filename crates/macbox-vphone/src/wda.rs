//! Bring WebDriverAgent up inside the vphone guest, with no Mac at run time.
//!
//! This replays vphone-ios-runner's `ci/wda-up.sh` and `wda/install-wda.js` (commit `4153cd3`,
//! summarised in `docs/research/vphone-ios-runner.md`) over [`VphonedClient`]; the only
//! difference is that the `.xctestconfiguration` is generated here with
//! [`macbox_xctest::XcTestConfiguration::standalone_wda`] instead of on macOS
//! (`wda/make-xctestconfig.swift`). Docs: `docs/VPHONE-WDA.md`.
//!
//! Steps of [`bring_up`], each with the runner line it mirrors:
//!
//! 0. `GET /status` on the forwarded port: already serving means nothing else is done
//!    (`ci/wda-up.sh:212`, `curl -sf -m 4`).
//! 1. `services.load {paths:[/var/jb/Developer/LaunchDaemons/com.apple.dt.testmanagerd.plist],
//!    override:true}`, result ignored like the runner does (`ci/wda-up.sh:48`). The patched
//!    developer disk image must already be in `/var/jb/Developer` (`ddi/ddi-install.js`).
//! 2. `apps.info {bundle_id: com.facebook.WebDriverAgentRunner.xctrunner}` for `bundle_path`
//!    and `data_path` (`ci/wda-up.sh:9,68`, `wda/install-wda.js:17-20`). When it fails (an RPC
//!    error; transport errors are returned) and an app is configured, or a reinstall is asked
//!    for: upload the `.ipa` to `/var/root/Library/Caches/<name>.ipa` and `apps.install {path}`
//!    (`wda/install-wda.js:13-15`), then `apps.info` again. A `.app` directory is first packed
//!    into an `.ipa` (`Payload/<name>.app/...`, mode `0100755`, 2026 timestamps, like
//!    `wda/prepare-wda.py:30,91-97`).
//! 3. Upload `encode(standalone_wda(bundle_path, uuid))` to
//!    `<data_path>/tmp/wda.xctestconfiguration` (`ci/wda-up.sh:69-73`).
//! 4. `script.eval` with the FrontBoard launch script (`ci/wda-up.sh:80-105`), RPC timeout
//!    `timeout_ms / 1000 + 30` s (`ci/wda-up.sh:202`), and the relaunch loop of
//!    `ci/wda-up.sh:181-242`: poll `/status` every second; every third poll,
//!    `processes.list` tells whether WDA's process is up (`ci/wda-up.sh:110-120`); a process
//!    seen and gone means a quiet end (relaunch), one up for `stuck` without serving is
//!    terminated through FrontBoard and `apps.terminate` first (`ci/wda-up.sh:141-153,
//!    186-200`), restarting SpringBoard when FrontBoard still holds a pid.
//!
//! Not done (see `docs/VPHONE-WDA.md`): installing the developer disk image, the
//! `prepare-wda.py` fix-ups (plug-in id, DDI frameworks, `get-task-allow` signature), the
//! optional `FBLaunchWatchdogScale` step and location simulation (`ci/wda-up.sh:53-65`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use macbox_core::{Error, Result};
use macbox_wda::WdaClient;
use macbox_xctest::XcTestConfiguration;
use serde_json::{json, Value};

use crate::launcher::WDA_GUEST_PORT;
use crate::vphoned::{VphonedClient, GUEST_IPA_DIR};

const BACKEND: &str = "vphone";

/// WebDriverAgent's app bundle id once installed (`ci/wda-up.sh:9`).
pub const WDA_BUNDLE_ID: &str = "com.facebook.WebDriverAgentRunner.xctrunner";
/// The test plug-in's id after `wda/prepare-wda.py` step 1 (installd refuses the original
/// `com.facebook.WebDriverAgentRunner` inside the `.xctrunner` app).
pub const WDA_PLUGIN_BUNDLE_ID: &str = "com.facebook.WebDriverAgentRunner.xctrunner.tests";
/// launchd job for the DDI's testmanagerd, written by `ddi/ddi-install.js:67` and loaded at
/// every boot (`ci/wda-up.sh:48`).
pub const TESTMANAGERD_PLIST: &str =
    "/var/jb/Developer/LaunchDaemons/com.apple.dt.testmanagerd.plist";
/// File name of the configuration in `<data_path>/tmp/` (`ci/wda-up.sh:69`).
pub const CONFIG_FILE_NAME: &str = "wda.xctestconfiguration";
const FRONTBOARD: &str = "/System/Library/PrivateFrameworks/FrontBoardServices.framework";

/// `0`, `off`, `false` or `no` turns the automatic bring-up at boot off.
pub const ENV_WDA: &str = "MACBOX_VPHONE_WDA";
/// Host path of the prepared `WebDriverAgentRunner-Runner.app` directory or `.ipa`.
pub const ENV_WDA_APP: &str = "MACBOX_VPHONE_WDA_APP";
/// `1` reinstalls WDA even when `apps.info` finds it.
pub const ENV_WDA_REINSTALL: &str = "MACBOX_VPHONE_WDA_REINSTALL";
/// Bound for one launch whose process has not been seen (the runner's `WDA_ATTEMPT_S`).
pub const ENV_WDA_ATTEMPT_S: &str = "MACBOX_VPHONE_WDA_ATTEMPT_S";
/// A process up this long without `/status` is terminated (the runner's `WDA_STUCK_S`).
pub const ENV_WDA_STUCK_S: &str = "MACBOX_VPHONE_WDA_STUCK_S";
/// `script.eval` timeout for the launch script (the runner's `WDA_LAUNCH_SCRIPT_MS`).
pub const ENV_WDA_LAUNCH_SCRIPT_MS: &str = "MACBOX_VPHONE_WDA_LAUNCH_SCRIPT_MS";

/// How [`bring_up`] runs. Defaults are `ci/wda-up.sh`'s.
#[derive(Debug, Clone, PartialEq)]
pub struct WdaOptions {
    /// Bring WDA up during [`macbox_core::DeviceBackend::boot`] when `wda_port` is set.
    pub enabled: bool,
    /// Prepared `WebDriverAgentRunner-Runner.app` or `.ipa` to install when the guest has none.
    pub app: Option<PathBuf>,
    /// Install `app` even when WDA is already installed.
    pub reinstall: bool,
    /// Launches before giving up (`for attempt in 1 2 3 4`, `ci/wda-up.sh:184`).
    pub attempts: u32,
    /// `WDA_ATTEMPT_S` (75 s).
    pub attempt_timeout: Duration,
    /// `WDA_STUCK_S` (90 s).
    pub stuck_timeout: Duration,
    /// `WDA_LAUNCH_SCRIPT_MS` (40000).
    pub launch_script_ms: u64,
    /// Interval between `/status` polls (1 s).
    pub poll_interval: Duration,
    /// Per-poll `/status` timeout (`curl -m 4`).
    pub status_timeout: Duration,
    /// Pause after a launch call that did not report "launch requested" (3 s, `:206`).
    pub failed_launch_pause: Duration,
    /// Pause before relaunching a terminated WDA (5 s, `:199`).
    pub relaunch_pause: Duration,
    /// Wait after restarting SpringBoard (15 s, `:196`).
    pub springboard_settle: Duration,
    /// Session UUID for the configuration; random when `None`.
    pub session_id: Option<[u8; 16]>,
}

impl Default for WdaOptions {
    fn default() -> Self {
        WdaOptions {
            enabled: true,
            app: None,
            reinstall: false,
            attempts: 4,
            attempt_timeout: Duration::from_secs(75),
            stuck_timeout: Duration::from_secs(90),
            launch_script_ms: 40_000,
            poll_interval: Duration::from_secs(1),
            status_timeout: Duration::from_secs(4),
            failed_launch_pause: Duration::from_secs(3),
            relaunch_pause: Duration::from_secs(5),
            springboard_settle: Duration::from_secs(15),
            session_id: None,
        }
    }
}

impl WdaOptions {
    /// Options from the `MACBOX_VPHONE_WDA*` environment variables.
    pub fn from_env() -> std::result::Result<Self, String> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Options from an arbitrary variable lookup (tests).
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> std::result::Result<Self, String> {
        let mut o = WdaOptions::default();
        let flag = |k: &str| -> std::result::Result<Option<bool>, String> {
            match get(k).as_deref().map(str::trim) {
                None | Some("") => Ok(None),
                Some(v) => match v.to_ascii_lowercase().as_str() {
                    "1" | "on" | "true" | "yes" => Ok(Some(true)),
                    "0" | "off" | "false" | "no" => Ok(Some(false)),
                    _ => Err(format!("{k}={v:?}: expected 1/0, on/off, true/false")),
                },
            }
        };
        let num = |k: &str| -> std::result::Result<Option<u64>, String> {
            match get(k).as_deref().map(str::trim) {
                None | Some("") => Ok(None),
                Some(v) => v
                    .parse::<u64>()
                    .map(Some)
                    .map_err(|_| format!("{k}={v:?}: expected a whole number")),
            }
        };
        if let Some(b) = flag(ENV_WDA)? {
            o.enabled = b;
        }
        if let Some(b) = flag(ENV_WDA_REINSTALL)? {
            o.reinstall = b;
        }
        o.app = get(ENV_WDA_APP)
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from);
        if let Some(s) = num(ENV_WDA_ATTEMPT_S)? {
            o.attempt_timeout = Duration::from_secs(s);
        }
        if let Some(s) = num(ENV_WDA_STUCK_S)? {
            o.stuck_timeout = Duration::from_secs(s);
        }
        if let Some(ms) = num(ENV_WDA_LAUNCH_SCRIPT_MS)? {
            o.launch_script_ms = ms;
        }
        Ok(o)
    }
}

/// What [`bring_up`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WdaBringUp {
    /// `/status` answered before anything was done.
    pub already_running: bool,
    /// WDA was (re)installed.
    pub installed: bool,
    /// The installed app in the guest (`apps.info` `bundle_path`).
    pub bundle_path: String,
    /// WDA's data container (`apps.info` `data_path`).
    pub data_path: String,
    /// Guest path of the uploaded configuration.
    pub config_path: String,
    /// The configuration's session UUID.
    pub session_id: String,
    /// Launch attempts made.
    pub launches: u32,
}

/// `bundle_path` and `data_path` from `apps.info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    pub bundle_path: String,
    pub data_path: String,
}

impl AppInfo {
    fn from_result(result: &Value) -> Result<Self> {
        let field = |k: &str| {
            result
                .get(k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| {
                    Error::protocol(format!(
                        "vphoned apps.info {WDA_BUNDLE_ID}: reply has no {k}: {result}"
                    ))
                })
        };
        Ok(AppInfo {
            bundle_path: field("bundle_path")?,
            data_path: field("data_path")?,
        })
    }
}

/// Bring WDA up so that `GET /status` answers through `wda` (the host side of the
/// `hostfwd` port forward). See the module docs for the steps.
pub async fn bring_up(
    vphoned: &VphonedClient,
    wda: &WdaClient,
    opts: &WdaOptions,
) -> Result<WdaBringUp> {
    let probe = WdaClient::new(wda.base_url()).with_timeout(opts.status_timeout);
    let forced = opts.reinstall && opts.app.is_some();
    if !forced && probe.status().await.is_ok() {
        tracing::info!(url = %wda.base_url(), "WebDriverAgent already serving");
        return Ok(WdaBringUp {
            already_running: true,
            installed: false,
            bundle_path: String::new(),
            data_path: String::new(),
            config_path: String::new(),
            session_id: String::new(),
            launches: 0,
        });
    }
    if let Some(app) = &opts.app {
        check_app(app)?;
    }

    // 1. testmanagerd (ci/wda-up.sh:48 prints the reply and goes on whatever it says).
    match vphoned
        .rpc(
            "services.load",
            json!({ "paths": [TESTMANAGERD_PLIST], "override": true }),
        )
        .await
    {
        Ok(v) => tracing::debug!(reply = %v, "testmanagerd loaded"),
        Err(e @ Error::Unsupported { .. }) => return Err(e),
        Err(e) => tracing::warn!(
            error = %e,
            "services.load {TESTMANAGERD_PLIST} failed (is the patched DDI installed in /var/jb/Developer?)"
        ),
    }

    // 2. installed app.
    let mut installed = false;
    let info = match (apps_info(vphoned).await?, &opts.app) {
        (Some(info), _) if !opts.reinstall => info,
        (_, Some(app)) => {
            install(vphoned, app).await?;
            installed = true;
            apps_info(vphoned).await?.ok_or_else(|| {
                Error::protocol(format!(
                    "apps.info {WDA_BUNDLE_ID} still fails after installing {}",
                    app.display()
                ))
            })?
        }
        (Some(info), None) => info, // reinstall asked for without an app: keep what is there
        (None, None) => {
            return Err(Error::Config(format!(
                "WebDriverAgent ({WDA_BUNDLE_ID}) is not installed in the guest. Set {ENV_WDA_APP} \
                 to a prepared WebDriverAgentRunner-Runner.app or .ipa (docs/VPHONE-WDA.md), or \
                 {ENV_WDA}=0 to skip starting WDA"
            )))
        }
    };

    // 3. configuration for this install path.
    let session = match opts.session_id {
        Some(id) => id,
        None => macbox_xctest::random_session_id()?,
    };
    let config = XcTestConfiguration::standalone_wda(&info.bundle_path, session);
    let config_path = config_guest_path(&info.data_path);
    vphoned
        .upload(&config_path, &macbox_xctest::encode(&config))
        .await?;
    tracing::info!(%config_path, bundle = %info.bundle_path, "WDA configuration uploaded");

    // 4. launch loop.
    let launches = launch_until_ready(vphoned, &probe, &info, &config_path, opts).await?;
    Ok(WdaBringUp {
        already_running: false,
        installed,
        bundle_path: info.bundle_path,
        data_path: info.data_path,
        config_path,
        session_id: config.session_identifier_string(),
        launches,
    })
}

/// `<data_path>/tmp/wda.xctestconfiguration` (`ci/wda-up.sh:69`).
pub fn config_guest_path(data_path: &str) -> String {
    format!("{}/tmp/{CONFIG_FILE_NAME}", data_path.trim_end_matches('/'))
}

/// `apps.info` for WDA. An RPC-level error means "not installed" (what vphoned answers for
/// a missing app is not documented); transport errors and unknown methods are returned.
async fn apps_info(vphoned: &VphonedClient) -> Result<Option<AppInfo>> {
    match vphoned
        .rpc("apps.info", json!({ "bundle_id": WDA_BUNDLE_ID }))
        .await
    {
        Ok(v) => AppInfo::from_result(&v).map(Some),
        Err(Error::Protocol(msg)) => {
            tracing::info!(%msg, "apps.info {WDA_BUNDLE_ID} failed; treating WDA as not installed");
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

const INSTALL_TIMEOUT: Duration = Duration::from_secs(600);

async fn install(vphoned: &VphonedClient, app: &Path) -> Result<()> {
    if is_ipa(app) {
        let r = vphoned.install_ipa(app).await?;
        tracing::info!(reply = %r, "installed {}", app.display());
        return Ok(());
    }
    let name = app
        .file_stem()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Error::Config(format!("bad app name: {}", app.display())))?
        .to_string();
    let dir = app.to_path_buf();
    let ipa = tokio::task::spawn_blocking(move || pack_ipa(&dir))
        .await
        .map_err(|e| Error::protocol(format!("packing the .app panicked: {e}")))??;
    let guest = format!("{GUEST_IPA_DIR}/{name}.ipa");
    vphoned.upload(&guest, &ipa).await?;
    let r = vphoned
        .rpc_with_timeout("apps.install", json!({ "path": guest }), INSTALL_TIMEOUT)
        .await?;
    tracing::info!(reply = %r, "installed {} ({} bytes as {guest})", app.display(), ipa.len());
    Ok(())
}

fn is_ipa(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ipa"))
}

/// Refuse inputs that cannot work before touching the guest.
pub fn check_app(app: &Path) -> Result<()> {
    if is_ipa(app) {
        if !app.is_file() {
            return Err(Error::NotFound(format!(
                "{ENV_WDA_APP}: {} not found",
                app.display()
            )));
        }
        // The .ipa's contents are not inspected (that needs an inflater); prepare-wda.py's
        // output is expected.
        return Ok(());
    }
    if app
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        return Err(Error::unsupported(
            BACKEND,
            format!(
                "installing WDA from {}: a .zip (such as appium's WebDriverAgentRunner-Runner.zip, \
                 which has no Payload/ and no Frameworks/) is not an installable .ipa. Unzip it and run \
                 vphone-ios-runner's wda/prepare-wda.py on it first (docs/VPHONE-WDA.md)",
                app.display()
            ),
        ));
    }
    if app.extension().is_none_or(|e| e != "app") || !app.is_dir() {
        return Err(Error::Config(format!(
            "{ENV_WDA_APP}={}: expected a WebDriverAgentRunner-Runner.app directory or an .ipa",
            app.display()
        )));
    }
    let id = bundle_id(&app.join("Info.plist"))?;
    if id != WDA_BUNDLE_ID {
        return Err(Error::Config(format!(
            "{}: CFBundleIdentifier is {id:?}, expected {WDA_BUNDLE_ID:?} (WebDriverAgentRunner-Runner.app)",
            app.display()
        )));
    }
    let plugin = app.join("PlugIns/WebDriverAgentRunner.xctest/Info.plist");
    let pid = bundle_id(&plugin)?;
    if pid != WDA_PLUGIN_BUNDLE_ID {
        return Err(Error::unsupported(
            BACKEND,
            format!(
                "{} is not prepared for vphone: its test plug-in id is {pid:?}, installd needs \
                 {WDA_PLUGIN_BUNDLE_ID:?}. macbox does not do vphone-ios-runner's wda/prepare-wda.py \
                 fix-ups (plug-in id, DDI frameworks, get-task-allow signature); run it first",
                app.display()
            ),
        ));
    }
    if !app
        .join("Frameworks/XCTAutomationSupport.framework")
        .is_dir()
    {
        tracing::warn!(
            "{} has no Frameworks/XCTAutomationSupport.framework, which the generated \
             configuration names as automationFrameworkPath",
            app.display()
        );
    }
    Ok(())
}

fn bundle_id(info_plist: &Path) -> Result<String> {
    let v = plist::Value::from_file(info_plist)
        .map_err(|e| Error::Config(format!("cannot read {}: {e}", info_plist.display())))?;
    v.as_dictionary()
        .and_then(|d| d.get("CFBundleIdentifier"))
        .and_then(plist::Value::as_string)
        .map(str::to_owned)
        .ok_or_else(|| {
            Error::Config(format!(
                "{} has no CFBundleIdentifier",
                info_plist.display()
            ))
        })
}

// ---------------------------------------------------------------------------
// FrontBoard scripts (ci/wda-up.sh:83-103 and :143-150), with JSON string literals so a
// path cannot break the script.
// ---------------------------------------------------------------------------

fn js(s: &str) -> String {
    serde_json::to_string(s).expect("a string always serializes")
}

/// The `script.eval` source that launches WDA through FrontBoard with the XCTest
/// environment (`ci/wda-up.sh:83-103`).
pub fn launch_script(bundle: &str, config_path: &str, stdout: &str, stderr: &str) -> String {
    let (bundle, cfg, out, err, port) = (
        js(bundle),
        js(config_path),
        js(stdout),
        js(stderr),
        js(&WDA_GUEST_PORT.to_string()),
    );
    let fb = js(FRONTBOARD);
    format!(
        r#"ObjC.use("NSBundle").bundleWithPath_({fb}).load();
var D = ObjC.use("NSMutableDictionary");
var env = D.dictionary();
env.setObject_forKey_("DDI", "XCTestManagerVariant");
env.setObject_forKey_({cfg}, "XCTestConfigurationFilePath");
env.setObject_forKey_({port}, "USE_PORT");
env.setObject_forKey_("1", "NSUnbufferedIO");
var dbg = D.dictionary(); dbg.setObject_forKey_(env, "__Environment");
dbg.setObject_forKey_({out}, "__StdOutPath");
dbg.setObject_forKey_({err}, "__StdErrPath");
var opts = D.dictionary(); opts.setObject_forKey_(dbg, "__DebugOptions");
opts.setObject_forKey_(ObjC.use("NSNumber").numberWithBool_(true), "__UnlockDevice");
var s = ObjC.use("FBSSystemService").sharedService();
s.openApplication_options_withResult_({bundle}, opts, null);
sleep(6);
print("launch requested, pid " + s.pidForApplication_({bundle}));
"#
    )
}

/// The `script.eval` source that stops WDA through FrontBoard (`ci/wda-up.sh:143-150`).
pub fn terminate_script(bundle: &str) -> String {
    let (bundle, fb) = (js(bundle), js(FRONTBOARD));
    format!(
        r#"ObjC.use("NSBundle").bundleWithPath_({fb}).load();
var s = ObjC.use("FBSSystemService").sharedService();
s.terminateApplication_forReason_andReport_withDescription_({bundle}, 5, false, "wda-up relaunch");
var pid = -1;
for (var i = 0; i < 10; i++) {{ sleep(1); pid = s.pidForApplication_({bundle}); if (pid <= 0) break; }}
print("FrontBoard pid after terminate: " + pid);
"#
    )
}

/// Text of a `script.eval` reply to search. The runner greps the raw reply
/// (`ci/wda-up.sh:204-208`); its JSON shape is not relied on here.
fn reply_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `pid N` in a launch reply (`grep -oE 'pid [0-9]+'`); only a pid > 0 is used
/// (`ci/wda-up.sh:117-118`), so `pid -1` and `pid 0` give `None`.
pub fn launch_pid(text: &str) -> Option<u32> {
    text.match_indices("pid ").find_map(|(i, _)| {
        let digits: String = text[i + 4..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().ok().filter(|p: &u32| *p > 0)
    })
}

/// `after terminate: [1-9]` (`ci/wda-up.sh:193`): FrontBoard still holds WDA.
fn frontboard_still_holds(text: &str) -> bool {
    text.match_indices("after terminate: ").any(|(i, m)| {
        text[i + m.len()..]
            .chars()
            .next()
            .is_some_and(|c| ('1'..='9').contains(&c))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Proc {
    Up,
    Down,
    Unknown,
}

/// Is WDA's process running (`ci/wda-up.sh:110-120`)? By pid when the launch returned one,
/// else by name (the guest cuts names to 16 characters: "WebDriverAgentRu").
async fn wda_process(vphoned: &VphonedClient, pid: Option<u32>) -> Proc {
    let Ok(r) = vphoned
        .rpc_with_timeout("processes.list", json!({}), Duration::from_secs(30))
        .await
    else {
        return Proc::Unknown;
    };
    let Some(procs) = r.get("processes").and_then(Value::as_array) else {
        return Proc::Unknown;
    };
    let up = procs.iter().any(|p| match pid {
        Some(pid) => p.get("pid").and_then(Value::as_u64) == Some(u64::from(pid)),
        None => p
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.contains("WebDriverAgent")),
    });
    if up {
        Proc::Up
    } else {
        Proc::Down
    }
}

async fn launch_until_ready(
    vphoned: &VphonedClient,
    probe: &WdaClient,
    info: &AppInfo,
    config_path: &str,
    opts: &WdaOptions,
) -> Result<u32> {
    let tmp = format!("{}/tmp", info.data_path.trim_end_matches('/'));
    let (wda_out, wda_err) = (
        format!("{tmp}/wda-stdout.txt"),
        format!("{tmp}/wda-stderr.txt"),
    );
    let launch = json!({
        "source": launch_script(WDA_BUNDLE_ID, config_path, &wda_out, &wda_err),
        "timeout_ms": opts.launch_script_ms,
    });
    let launch_timeout = Duration::from_millis(opts.launch_script_ms) + Duration::from_secs(30);
    let terminate = json!({ "source": terminate_script(WDA_BUNDLE_ID), "timeout_ms": 20_000 });
    let started = Instant::now();
    let mut stuck = false;
    let mut last = String::from("no launch made");
    for attempt in 1..=opts.attempts.max(1) {
        if stuck {
            let tout = match vphoned
                .rpc_with_timeout("script.eval", terminate.clone(), Duration::from_secs(40))
                .await
            {
                Ok(v) => reply_text(&v),
                Err(e @ Error::Unsupported { .. }) => return Err(e),
                Err(e) => e.to_string(),
            };
            tracing::info!(reply = %tout, "WDA terminated through FrontBoard");
            if let Err(e) = vphoned
                .rpc_with_timeout(
                    "apps.terminate",
                    json!({ "bundle_id": WDA_BUNDLE_ID }),
                    Duration::from_secs(30),
                )
                .await
            {
                tracing::debug!(error = %e, "apps.terminate");
            }
            if frontboard_still_holds(&tout) {
                tracing::warn!("FrontBoard still holds WDA: restarting SpringBoard");
                let _ = vphoned
                    .rpc_with_timeout(
                        "services.kickstart",
                        json!({ "label": "com.apple.SpringBoard", "kill": true, "force": true }),
                        Duration::from_secs(60),
                    )
                    .await;
                tokio::time::sleep(opts.springboard_settle).await;
                let _ = vphoned.unlock().await;
            }
            tokio::time::sleep(opts.relaunch_pause).await;
        }
        stuck = false;
        let out = match vphoned
            .rpc_with_timeout("script.eval", launch.clone(), launch_timeout)
            .await
        {
            Ok(v) => reply_text(&v),
            Err(e @ Error::Unsupported { .. }) => return Err(e),
            Err(e) => e.to_string(),
        };
        if !out.contains("launch requested") {
            last = format!("launch {attempt} failed: {}", snippet(&out));
            tracing::warn!("WDA {last}");
            tokio::time::sleep(opts.failed_launch_pause).await;
            continue;
        }
        let pid = launch_pid(&out);
        tracing::info!(attempt, ?pid, "WDA launch requested");
        let ta = Instant::now();
        let (mut n, mut seen, mut tup) = (0u32, false, Instant::now());
        last = format!("launch {attempt}: WDA process never seen");
        while seen || ta.elapsed() < opts.attempt_timeout {
            if probe.status().await.is_ok() {
                tracing::info!(attempt, url = %probe.base_url(), "WebDriverAgent ready");
                return Ok(attempt);
            }
            n += 1;
            if n % 3 == 0 {
                match wda_process(vphoned, pid).await {
                    Proc::Up => {
                        if !seen {
                            tup = Instant::now();
                            seen = true;
                        }
                        if tup.elapsed() >= opts.stuck_timeout {
                            last = format!(
                                "launch {attempt}: WDA up {:?} without /status",
                                opts.stuck_timeout
                            );
                            stuck = true;
                            break;
                        }
                    }
                    Proc::Down if seen => {
                        last = format!("launch {attempt} ended quietly");
                        break;
                    }
                    // Seen, then the process list stops coming back (the runner escapes this
                    // through its QEMU-alive check and the CI job limit): bound it by the
                    // stuck clock so boot() cannot wait forever.
                    Proc::Unknown if seen && tup.elapsed() >= opts.stuck_timeout => {
                        last = format!(
                            "launch {attempt}: WDA's process unreadable for {:?} without /status",
                            opts.stuck_timeout
                        );
                        stuck = true;
                        break;
                    }
                    _ => {}
                }
            }
            tokio::time::sleep(opts.poll_interval).await;
        }
        tracing::warn!("WDA {last}");
    }
    Err(Error::Timeout(
        started.elapsed(),
        format!(
            "WebDriverAgent did not serve {}/status after {} launches ({last}); its output is in \
             the guest at {wda_out} and {wda_err}",
            probe.base_url(),
            opts.attempts.max(1)
        ),
    ))
}

fn snippet(s: &str) -> String {
    s.chars().take(200).collect()
}

// ---------------------------------------------------------------------------
// .app -> .ipa: a stored (uncompressed) zip with Payload/<name>.app/..., regular files
// mode 0100755 and a fixed 2026-01-01 timestamp like wda/prepare-wda.py:91-97; symlinks
// are kept as Info-ZIP symlink entries (mode 0120777, the target as content).
// ---------------------------------------------------------------------------

/// Pack a `.app` directory into an `.ipa` in memory.
pub fn pack_ipa(app: &Path) -> Result<Vec<u8>> {
    let name = app
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Error::Config(format!("bad app path {}", app.display())))?;
    let mut entries = Vec::new();
    collect(app, &format!("Payload/{name}"), &mut entries)?;
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    zip_stored(&entries)
}

/// (zip name, content, unix mode)
type Entry = (String, Vec<u8>, u32);

fn collect(dir: &Path, prefix: &str, out: &mut Vec<Entry>) -> Result<()> {
    let rd = std::fs::read_dir(dir)
        .map_err(|e| Error::Config(format!("cannot read {}: {e}", dir.display())))?;
    for ent in rd {
        let ent = ent?;
        let name = ent.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| Error::Config(format!("non-UTF-8 file name in {}", dir.display())))?;
        let path = ent.path();
        let zname = format!("{prefix}/{name}");
        let ft = ent.file_type()?;
        if ft.is_symlink() {
            let target = std::fs::read_link(&path)?;
            let target = target.to_str().ok_or_else(|| {
                Error::Config(format!("non-UTF-8 link target at {}", path.display()))
            })?;
            out.push((zname, target.as_bytes().to_vec(), 0o120777));
        } else if ft.is_dir() {
            collect(&path, &zname, out)?;
        } else {
            out.push((zname, std::fs::read(&path)?, 0o100755));
        }
    }
    Ok(())
}

// DOS date/time of 2026-01-01 00:00:00.
const DOS_TIME: u16 = 0;
const DOS_DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;

fn zip_stored(entries: &[Entry]) -> Result<Vec<u8>> {
    let too_big = || Error::Config("the .app is too large for a non-ZIP64 .ipa".into());
    if entries.len() > usize::from(u16::MAX) {
        return Err(too_big());
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data, mode) in entries {
        let offset = u32::try_from(out.len()).map_err(|_| too_big())?;
        let size = u32::try_from(data.len()).map_err(|_| too_big())?;
        let crc = crc32(data);
        let nlen = u16::try_from(name.len()).map_err(|_| too_big())?;
        // Local file header.
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&10u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // flags: UTF-8 names
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&DOS_TIME.to_le_bytes());
        out.extend_from_slice(&DOS_DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // Central directory entry.
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&((3u16 << 8) | 20).to_le_bytes()); // made by: Unix
        central.extend_from_slice(&10u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&DOS_TIME.to_le_bytes());
        central.extend_from_slice(&DOS_DATE.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&nlen.to_le_bytes());
        central.extend_from_slice(&[0; 8]); // extra, comment, disk, internal attrs
        central.extend_from_slice(&(mode << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = u32::try_from(out.len()).map_err(|_| too_big())?;
    let cd_size = u32::try_from(central.len()).map_err(|_| too_big())?;
    out.extend_from_slice(&central);
    let count = entries.len() as u16;
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // disk numbers
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

/// CRC-32 (IEEE 802.3, reflected 0xEDB88320), as zip uses.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::vphoned::tests::{FakeVphoned, Handler, Recorded};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const BUNDLE: &str =
        "/private/var/containers/Bundle/Application/0A1B/WebDriverAgentRunner-Runner.app";
    const DATA: &str = "/private/var/mobile/Containers/Data/Application/9F8E";
    const UUID: [u8; 16] = [
        0xBE, 0x7E, 0xDF, 0xCE, 0xDA, 0x6A, 0x40, 0x2D, 0x95, 0xD3, 0x2D, 0x91, 0x99, 0x55, 0xA2,
        0x9A,
    ];

    /// Fake WDA: `GET /status` is 200 once `ready` is set, else 503.
    pub(crate) struct FakeWda {
        pub port: u16,
        pub ready: Arc<AtomicBool>,
        hits: Arc<AtomicUsize>,
        task: tokio::task::JoinHandle<()>,
    }
    impl Drop for FakeWda {
        fn drop(&mut self) {
            self.task.abort();
        }
    }
    impl FakeWda {
        pub async fn start(ready: bool) -> Self {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = l.local_addr().unwrap().port();
            let ready = Arc::new(AtomicBool::new(ready));
            let hits = Arc::new(AtomicUsize::new(0));
            let (r2, h2) = (ready.clone(), hits.clone());
            let task = tokio::spawn(async move {
                loop {
                    let Ok((mut s, _)) = l.accept().await else {
                        return;
                    };
                    let (r, h) = (r2.clone(), h2.clone());
                    tokio::spawn(async move {
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 1024];
                        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            match s.read(&mut chunk).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                            }
                        }
                        h.fetch_add(1, Ordering::SeqCst);
                        let (status, body) = if r.load(Ordering::SeqCst) {
                            (
                                "200 OK",
                                r#"{"value":{"ready":true,"message":"WebDriverAgent is ready to accept commands"},"sessionId":null}"#,
                            )
                        } else {
                            (
                                "503 Service Unavailable",
                                r#"{"value":{"error":"unknown error","message":"starting"}}"#,
                            )
                        };
                        let resp = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = s.write_all(resp.as_bytes()).await;
                    });
                }
            });
            FakeWda {
                port,
                ready,
                hits,
                task,
            }
        }
        fn client(&self) -> WdaClient {
            WdaClient::new(format!("http://127.0.0.1:{}", self.port))
        }
    }

    pub(crate) fn fast(app: Option<PathBuf>) -> WdaOptions {
        WdaOptions {
            app,
            attempt_timeout: Duration::from_millis(600),
            stuck_timeout: Duration::from_millis(150),
            poll_interval: Duration::from_millis(10),
            status_timeout: Duration::from_millis(500),
            failed_launch_pause: Duration::from_millis(1),
            relaunch_pause: Duration::from_millis(1),
            springboard_settle: Duration::from_millis(1),
            session_id: Some(UUID),
            ..WdaOptions::default()
        }
    }

    fn write_plist(path: &Path, id: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut d = plist::Dictionary::new();
        d.insert("CFBundleIdentifier".into(), plist::Value::String(id.into()));
        plist::Value::Dictionary(d).to_file_xml(path).unwrap();
    }

    /// A minimal prepared WebDriverAgentRunner-Runner.app.
    fn fake_app(root: &Path, plugin_id: &str) -> PathBuf {
        let app = root.join("WebDriverAgentRunner-Runner.app");
        write_plist(&app.join("Info.plist"), WDA_BUNDLE_ID);
        write_plist(
            &app.join("PlugIns/WebDriverAgentRunner.xctest/Info.plist"),
            plugin_id,
        );
        std::fs::create_dir_all(app.join("Frameworks/XCTAutomationSupport.framework")).unwrap();
        std::fs::write(
            app.join("Frameworks/XCTAutomationSupport.framework/XCTAutomationSupport"),
            b"\xcf\xfa\xed\xfe",
        )
        .unwrap();
        std::fs::write(app.join("WebDriverAgentRunner-Runner"), b"exe").unwrap();
        app
    }

    /// Methods in order; PUTs as `PUT <decoded path>`.
    pub(crate) fn sequence(fake: &FakeVphoned) -> Vec<String> {
        fake.recorded()
            .iter()
            .map(|r| {
                let head = r.head();
                if head.starts_with("PUT ") {
                    format!("PUT {}", put_path(r))
                } else if head.starts_with("POST /v1/rpc") {
                    r.json()["method"].as_str().unwrap().to_string()
                } else {
                    head.lines().next().unwrap().to_string()
                }
            })
            .collect()
    }

    fn put_path(r: &Recorded) -> String {
        let line = r.head().lines().next().unwrap().to_string();
        let target = line.split(' ').nth(1).unwrap();
        let q = target.strip_prefix("/v1/files/content?path=").unwrap();
        urlencoding::decode(q).unwrap().into_owned()
    }

    fn rpcs<'a>(recs: &'a [Recorded], method: &str) -> Vec<&'a Recorded> {
        recs.iter()
            .filter(|r| r.head().starts_with("POST /v1/rpc") && r.json()["method"] == method)
            .collect()
    }

    fn rpc_error(id: &Value, code: &str, message: &str) -> (u16, Vec<u8>) {
        let body = json!({"type":"response","id":id,"error":{"code":code,"message":message}});
        (200, serde_json::to_vec(&body).unwrap())
    }

    /// A scripted guest: apps.info fails until apps.install, the first launch's process
    /// shows up once and vanishes (the silent first launch after boot), the second launch
    /// makes WDA serve.
    pub(crate) fn guest(wda_ready: Arc<AtomicBool>, installed: bool) -> Handler {
        let installed = Arc::new(AtomicBool::new(installed));
        let launches = Arc::new(AtomicUsize::new(0));
        let lists = Arc::new(AtomicUsize::new(0));
        let inner = FakeVphoned::json_handler({
            let (installed, launches, lists) = (installed.clone(), launches.clone(), lists.clone());
            move |m, _p| match m {
                "apps.install" => {
                    installed.store(true, Ordering::SeqCst);
                    json!({"msg": "installed"})
                }
                "apps.info" => {
                    json!({"bundle_path": BUNDLE, "data_path": DATA, "entitlements": {}})
                }
                "screen.unlock" => json!({"locked": false}),
                "script.eval" => {
                    let n = launches.fetch_add(1, Ordering::SeqCst) + 1;
                    if n >= 2 {
                        wda_ready.store(true, Ordering::SeqCst);
                    }
                    // The reply's shape is not relied on; only its text is searched.
                    json!({"output": "launch requested, pid 4242\n"})
                }
                "processes.list" => {
                    let n = lists.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        json!({"processes": [{"pid": 4242, "name": "WebDriverAgentRu"}]})
                    } else {
                        json!({"processes": [{"pid": 1, "name": "launchd"}]})
                    }
                }
                _ => json!({}),
            }
        });
        Arc::new(move |r: &Recorded| {
            if r.head().starts_with("POST /v1/rpc")
                && r.json()["method"] == "apps.info"
                && !installed.load(Ordering::SeqCst)
            {
                return rpc_error(&r.json()["id"], "not_found", "app not installed");
            }
            inner(r)
        })
    }

    #[tokio::test]
    async fn installs_app_uploads_config_and_relaunches_until_ready() {
        let root = tempfile::tempdir().unwrap();
        let app = fake_app(root.path(), WDA_PLUGIN_BUNDLE_ID);
        let wda = FakeWda::start(false).await;
        let fake = FakeVphoned::start(guest(wda.ready.clone(), false));
        let r = bring_up(&fake.client(), &wda.client(), &fast(Some(app.clone())))
            .await
            .unwrap();

        let cfg_path = format!("{DATA}/tmp/wda.xctestconfiguration");
        assert_eq!(
            r,
            WdaBringUp {
                already_running: false,
                installed: true,
                bundle_path: BUNDLE.into(),
                data_path: DATA.into(),
                config_path: cfg_path.clone(),
                session_id: "BE7EDFCE-DA6A-402D-95D3-2D919955A29A".into(),
                launches: 2,
            }
        );

        let seq = sequence(&fake);
        let ipa_path = "/var/root/Library/Caches/WebDriverAgentRunner-Runner.ipa";
        let expect_prefix = [
            "services.load",
            "apps.info",
            &format!("PUT {ipa_path}"),
            "apps.install",
            "apps.info",
            &format!("PUT {cfg_path}"),
            "script.eval",
        ];
        assert_eq!(seq[..expect_prefix.len()], expect_prefix, "{seq:?}");
        let rest = &seq[expect_prefix.len()..];
        // First launch: process seen, then gone -> relaunch without terminating anything.
        assert_eq!(
            rest.iter().filter(|m| *m == "script.eval").count(),
            1,
            "{seq:?}"
        );
        assert!(
            rest.iter()
                .all(|m| m == "script.eval" || m == "processes.list"),
            "{seq:?}"
        );
        assert!(
            rest.iter().filter(|m| *m == "processes.list").count() >= 2,
            "{seq:?}"
        );
        assert_eq!(seq.last().unwrap(), "script.eval");

        let recs = fake.recorded();
        // services.load params (ci/wda-up.sh:48).
        assert_eq!(
            rpcs(&recs, "services.load")[0].json()["params"],
            json!({"paths": [TESTMANAGERD_PLIST], "override": true})
        );
        assert_eq!(
            rpcs(&recs, "apps.info")[0].json()["params"],
            json!({"bundle_id": "com.facebook.WebDriverAgentRunner.xctrunner"})
        );
        assert_eq!(
            rpcs(&recs, "apps.install")[0].json()["params"],
            json!({"path": ipa_path})
        );

        // The .ipa: a zip with Payload/<app>/... and the app's files.
        let puts: Vec<&Recorded> = recs
            .iter()
            .filter(|r| r.head().starts_with("PUT "))
            .collect();
        let names = zip_names(puts[0].body());
        assert!(
            names.contains(&"Payload/WebDriverAgentRunner-Runner.app/Info.plist".to_string()),
            "{names:?}"
        );
        assert!(names.contains(
            &"Payload/WebDriverAgentRunner-Runner.app/PlugIns/WebDriverAgentRunner.xctest/Info.plist"
                .to_string()
        ));
        assert_eq!(puts[0].body(), pack_ipa(&app).unwrap().as_slice());

        // The configuration: exact bytes, and what they decode to.
        let body = puts[1].body();
        let expected = XcTestConfiguration::standalone_wda(BUNDLE, UUID);
        assert_eq!(body, macbox_xctest::encode(&expected).as_slice());
        let decoded = macbox_xctest::decode(body).unwrap();
        assert_eq!(
            decoded.test_bundle_url,
            format!("file://{BUNDLE}/PlugIns/WebDriverAgentRunner.xctest")
        );
        assert_eq!(decoded.session_identifier, UUID);
        assert!(!decoded.report_results_to_ide);
        assert!(decoded.initialize_for_ui_testing);
        assert_eq!(
            decoded.product_module_name.as_deref(),
            Some("WebDriverAgentRunner")
        );
        assert_eq!(
            decoded.automation_framework_path.as_deref(),
            Some(format!("{BUNDLE}/Frameworks/XCTAutomationSupport.framework").as_str())
        );

        // The launch (ci/wda-up.sh:80-105).
        let launch = rpcs(&recs, "script.eval")[0].json();
        assert_eq!(launch["params"]["timeout_ms"], 40_000);
        let src = launch["params"]["source"].as_str().unwrap();
        assert_eq!(
            src,
            launch_script(
                WDA_BUNDLE_ID,
                &cfg_path,
                &format!("{DATA}/tmp/wda-stdout.txt"),
                &format!("{DATA}/tmp/wda-stderr.txt")
            )
        );
        for needle in [
            r#"env.setObject_forKey_("DDI", "XCTestManagerVariant");"#,
            &format!(r#"env.setObject_forKey_("{cfg_path}", "XCTestConfigurationFilePath");"#),
            r#"env.setObject_forKey_("8100", "USE_PORT");"#,
            r#"s.openApplication_options_withResult_("com.facebook.WebDriverAgentRunner.xctrunner", opts, null);"#,
            "sleep(6);",
        ] {
            assert!(src.contains(needle), "missing {needle} in\n{src}");
        }
        assert!(wda.hits.load(Ordering::SeqCst) >= 2);
    }

    #[tokio::test]
    async fn already_serving_makes_no_rpc() {
        let wda = FakeWda::start(true).await;
        let fake = FakeVphoned::start(guest(wda.ready.clone(), true));
        let r = bring_up(&fake.client(), &wda.client(), &fast(None))
            .await
            .unwrap();
        assert!(r.already_running);
        assert!(fake.recorded().is_empty());
    }

    #[tokio::test]
    async fn installed_wda_is_not_reinstalled() {
        let wda = FakeWda::start(false).await;
        let fake = FakeVphoned::start(guest(wda.ready.clone(), true));
        let r = bring_up(&fake.client(), &wda.client(), &fast(None))
            .await
            .unwrap();
        assert!(!r.installed);
        let seq = sequence(&fake);
        assert_eq!(
            seq[..3],
            [
                "services.load",
                "apps.info",
                &format!("PUT {DATA}/tmp/wda.xctestconfiguration")
            ]
        );
        assert!(!seq.iter().any(|m| m == "apps.install"));
    }

    #[tokio::test]
    async fn not_installed_without_app_names_the_env_var() {
        let wda = FakeWda::start(false).await;
        let fake = FakeVphoned::start(guest(wda.ready.clone(), false));
        let e = bring_up(&fake.client(), &wda.client(), &fast(None))
            .await
            .unwrap_err();
        assert!(
            matches!(e, Error::Config(ref m) if m.contains(ENV_WDA_APP)),
            "{e}"
        );
        assert_eq!(sequence(&fake), ["services.load", "apps.info"]);
    }

    #[tokio::test]
    async fn unknown_script_eval_is_unsupported() {
        let wda = FakeWda::start(false).await;
        let inner = guest(wda.ready.clone(), true);
        let fake = FakeVphoned::start(Arc::new(move |r: &Recorded| {
            if r.head().starts_with("POST /v1/rpc") && r.json()["method"] == "script.eval" {
                return rpc_error(
                    &r.json()["id"],
                    "invalid_operation",
                    "Unknown method: script.eval",
                );
            }
            inner(r)
        }));
        let e = bring_up(&fake.client(), &wda.client(), &fast(None))
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Unsupported { .. }), "{e}");
        assert_eq!(
            sequence(&fake)
                .iter()
                .filter(|m| *m == "script.eval")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn stuck_wda_is_terminated_and_springboard_restarted() {
        // WDA's process stays up without serving; FrontBoard keeps its pid after terminate.
        let wda = FakeWda::start(false).await;
        let ready = wda.ready.clone();
        let launches = Arc::new(AtomicUsize::new(0));
        let fake = FakeVphoned::start(FakeVphoned::json_handler(move |m, p| match m {
            "apps.info" => json!({"bundle_path": BUNDLE, "data_path": DATA}),
            "script.eval" => {
                let src = p["source"].as_str().unwrap();
                if src.contains("terminateApplication_") {
                    json!({"output": "FrontBoard pid after terminate: 4242"})
                } else {
                    if launches.fetch_add(1, Ordering::SeqCst) == 1 {
                        ready.store(true, Ordering::SeqCst);
                    }
                    json!({"output": "launch requested, pid -1"})
                }
            }
            "processes.list" => json!({"processes": [{"pid": 4242, "name": "WebDriverAgentRu"}]}),
            "screen.unlock" => json!({"locked": false}),
            _ => json!({}),
        }));
        let r = bring_up(&fake.client(), &wda.client(), &fast(None))
            .await
            .unwrap();
        assert_eq!(r.launches, 2);
        let seq = sequence(&fake);
        let i = seq
            .iter()
            .position(|m| m == "apps.terminate")
            .expect("apps.terminate");
        assert_eq!(seq[i - 1], "script.eval"); // the FrontBoard terminate script
        assert_eq!(
            seq[i + 1..i + 4],
            ["services.kickstart", "screen.unlock", "script.eval"]
        );
        let recs = fake.recorded();
        assert_eq!(
            rpcs(&recs, "services.kickstart")[0].json()["params"],
            json!({"label": "com.apple.SpringBoard", "kill": true, "force": true})
        );
        assert_eq!(
            rpcs(&recs, "apps.terminate")[0].json()["params"],
            json!({"bundle_id": WDA_BUNDLE_ID})
        );
        let term = rpcs(&recs, "script.eval")[1].json();
        assert_eq!(term["params"]["timeout_ms"], 20_000);
        assert_eq!(term["params"]["source"], terminate_script(WDA_BUNDLE_ID));
    }

    #[tokio::test]
    async fn gives_up_after_the_attempts() {
        let wda = FakeWda::start(false).await;
        let fake = FakeVphoned::start(FakeVphoned::json_handler(|m, _| match m {
            "apps.info" => json!({"bundle_path": BUNDLE, "data_path": DATA}),
            "script.eval" => json!({"error_output": "nope"}),
            _ => json!({}),
        }));
        let mut o = fast(None);
        o.attempts = 2;
        let e = bring_up(&fake.client(), &wda.client(), &o)
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Timeout(..)), "{e}");
        assert!(e.to_string().contains("wda-stderr.txt"), "{e}");
        assert_eq!(
            sequence(&fake)
                .iter()
                .filter(|m| *m == "script.eval")
                .count(),
            2
        );
    }

    #[tokio::test]
    async fn unreadable_process_list_after_seen_is_bounded() {
        // The process shows up once, then processes.list fails for good: bring_up must end.
        let wda = FakeWda::start(false).await;
        let lists = Arc::new(AtomicUsize::new(0));
        let inner = FakeVphoned::json_handler(|m, _| match m {
            "apps.info" => json!({"bundle_path": BUNDLE, "data_path": DATA}),
            "script.eval" => json!({"output": "launch requested, pid 4242"}),
            "processes.list" => json!({"processes": [{"pid": 4242, "name": "WebDriverAgentRu"}]}),
            "screen.unlock" => json!({"locked": false}),
            _ => json!({}),
        });
        let fake = FakeVphoned::start(Arc::new(move |r: &Recorded| {
            if r.head().starts_with("POST /v1/rpc")
                && r.json()["method"] == "processes.list"
                && lists.fetch_add(1, Ordering::SeqCst) > 0
            {
                return rpc_error(&r.json()["id"], "internal", "list failed");
            }
            inner(r)
        }));
        let mut o = fast(None);
        o.attempts = 2;
        let e = tokio::time::timeout(
            Duration::from_secs(20),
            bring_up(&fake.client(), &wda.client(), &o),
        )
        .await
        .expect("bring_up must not hang")
        .unwrap_err();
        assert!(matches!(e, Error::Timeout(..)), "{e}");
        // Launch 1 was cut by the stuck clock (terminate before relaunch); launch 2 never saw
        // the process and ended on WDA_ATTEMPT_S.
        let seq = sequence(&fake);
        assert!(seq.iter().any(|m| m == "apps.terminate"), "{seq:?}");
    }

    #[tokio::test]
    async fn installs_an_ipa_byte_for_byte() {
        let root = tempfile::tempdir().unwrap();
        let ipa = root.path().join("WDA-vphone.ipa");
        std::fs::write(&ipa, b"PK\x03\x04 prepared ipa bytes").unwrap();
        let wda = FakeWda::start(false).await;
        let fake = FakeVphoned::start(guest(wda.ready.clone(), false));
        let r = bring_up(&fake.client(), &wda.client(), &fast(Some(ipa)))
            .await
            .unwrap();
        assert!(r.installed);
        let guest_ipa = "/var/root/Library/Caches/WDA-vphone.ipa";
        let seq = sequence(&fake);
        assert_eq!(
            seq[..5],
            [
                "services.load",
                "apps.info",
                &format!("PUT {guest_ipa}"),
                "apps.install",
                "apps.info"
            ]
        );
        let recs = fake.recorded();
        let put = recs.iter().find(|r| r.head().starts_with("PUT ")).unwrap();
        assert_eq!(put_path(put), guest_ipa);
        assert_eq!(put.body(), b"PK\x03\x04 prepared ipa bytes");
        assert_eq!(
            rpcs(&recs, "apps.install")[0].json()["params"],
            json!({"path": guest_ipa})
        );
    }

    #[tokio::test]
    async fn reinstall_without_app_keeps_a_serving_wda() {
        let wda = FakeWda::start(true).await;
        let fake = FakeVphoned::start(guest(wda.ready.clone(), true));
        let mut o = fast(None);
        o.reinstall = true;
        assert!(
            bring_up(&fake.client(), &wda.client(), &o)
                .await
                .unwrap()
                .already_running
        );
        assert!(fake.recorded().is_empty());
    }

    #[test]
    fn app_checks() {
        let root = tempfile::tempdir().unwrap();
        let raw = fake_app(root.path(), "com.facebook.WebDriverAgentRunner");
        assert!(matches!(check_app(&raw), Err(Error::Unsupported { .. })));
        let zip = root.path().join("WebDriverAgentRunner-Runner.zip");
        std::fs::write(&zip, b"PK").unwrap();
        assert!(matches!(check_app(&zip), Err(Error::Unsupported { .. })));
        assert!(matches!(
            check_app(&root.path().join("x.ipa")),
            Err(Error::NotFound(_))
        ));
        assert!(matches!(check_app(root.path()), Err(Error::Config(_))));
        let other = tempfile::tempdir().unwrap();
        let ok = fake_app(other.path(), WDA_PLUGIN_BUNDLE_ID);
        check_app(&ok).unwrap();
    }

    #[test]
    fn options_from_lookup() {
        let o = WdaOptions::from_lookup(|_| None).unwrap();
        assert_eq!(o, WdaOptions::default());
        let o = WdaOptions::from_lookup(|k| match k {
            ENV_WDA => Some("off".into()),
            ENV_WDA_APP => Some("/x/WDA.ipa".into()),
            ENV_WDA_REINSTALL => Some("1".into()),
            ENV_WDA_ATTEMPT_S => Some("120".into()),
            ENV_WDA_STUCK_S => Some("30".into()),
            ENV_WDA_LAUNCH_SCRIPT_MS => Some("90000".into()),
            _ => None,
        })
        .unwrap();
        assert!(!o.enabled && o.reinstall);
        assert_eq!(o.app.as_deref(), Some(Path::new("/x/WDA.ipa")));
        assert_eq!(o.attempt_timeout, Duration::from_secs(120));
        assert_eq!(o.stuck_timeout, Duration::from_secs(30));
        assert_eq!(o.launch_script_ms, 90_000);
        assert!(WdaOptions::from_lookup(|k| (k == ENV_WDA).then(|| "maybe".into())).is_err());
        assert!(WdaOptions::from_lookup(|k| (k == ENV_WDA_STUCK_S).then(|| "-1".into())).is_err());
    }

    #[test]
    fn script_helpers() {
        assert_eq!(launch_pid("launch requested, pid 321"), Some(321));
        assert_eq!(launch_pid("launch requested, pid -1"), None);
        assert_eq!(launch_pid("launch requested, pid 0"), None);
        assert!(frontboard_still_holds("FrontBoard pid after terminate: 77"));
        assert!(!frontboard_still_holds("FrontBoard pid after terminate: 0"));
        assert!(!frontboard_still_holds(
            "FrontBoard pid after terminate: -1"
        ));
        // Quotes and backslashes in a path stay inside the JS string literal.
        let s = launch_script("b", "/a\"b\\c", "/o", "/e");
        assert!(s.contains(r#"env.setObject_forKey_("/a\"b\\c", "XCTestConfigurationFilePath");"#));
        assert_eq!(config_guest_path("/d/"), "/d/tmp/wda.xctestconfiguration");
    }

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[cfg(unix)]
    #[test]
    fn ipa_layout() {
        let root = tempfile::tempdir().unwrap();
        let app = fake_app(root.path(), WDA_PLUGIN_BUNDLE_ID);
        std::os::unix::fs::symlink(
            "XCTAutomationSupport",
            app.join("Frameworks/XCTAutomationSupport.framework/Current"),
        )
        .unwrap();
        let ipa = pack_ipa(&app).unwrap();
        let entries = zip_entries(&ipa);
        let names: Vec<&str> = entries.iter().map(|e| e.0.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        assert!(names
            .iter()
            .all(|n| n.starts_with("Payload/WebDriverAgentRunner-Runner.app/")));
        let exe = entries
            .iter()
            .find(|e| e.0.ends_with("/WebDriverAgentRunner-Runner"))
            .unwrap();
        assert_eq!(exe.1, 0o100755);
        assert_eq!(exe.2, b"exe");
        let link = entries.iter().find(|e| e.0.ends_with("/Current")).unwrap();
        assert_eq!(link.1, 0o120777);
        assert_eq!(link.2, b"XCTAutomationSupport");
    }

    fn zip_names(z: &[u8]) -> Vec<String> {
        zip_entries(z).into_iter().map(|e| e.0).collect()
    }

    /// Walk the central directory: (name, unix mode, data), checking each CRC.
    fn zip_entries(z: &[u8]) -> Vec<(String, u32, Vec<u8>)> {
        let u16at = |i: usize| u16::from_le_bytes([z[i], z[i + 1]]) as usize;
        let u32at = |i: usize| u32::from_le_bytes([z[i], z[i + 1], z[i + 2], z[i + 3]]);
        let eocd = z.len() - 22;
        assert_eq!(u32at(eocd), 0x0605_4b50);
        let count = u16at(eocd + 10);
        let mut p = u32at(eocd + 16) as usize;
        let mut out = Vec::new();
        for _ in 0..count {
            assert_eq!(u32at(p), 0x0201_4b50);
            let crc = u32at(p + 16);
            let size = u32at(p + 20) as usize;
            let nlen = u16at(p + 28);
            let mode = u32at(p + 38) >> 16;
            let off = u32at(p + 42) as usize;
            let name = String::from_utf8(z[p + 46..p + 46 + nlen].to_vec()).unwrap();
            assert_eq!(u32at(off), 0x0403_4b50);
            let data_at = off + 30 + u16at(off + 26) + u16at(off + 28);
            let data = z[data_at..data_at + size].to_vec();
            assert_eq!(crc32(&data), crc, "{name}");
            out.push((name, mode, data));
            p += 46 + nlen;
        }
        out
    }
}
