//! The [`MacboxServer`] MCP tool router.

use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use macbox_build::{BuildRequest, ProjectKind};
use macbox_core::{
    ActionPath, Artifact, DeviceBackend, ElementHit, ElementTarget, Error, ImageFormat, LogQuery,
    MacboxConfig, Platform, Point, Result, Screenshot, Swipe, TargetKey, UiNode,
};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler};
use serde_json::json;

use crate::args::*;
use crate::format::{
    any_visible, candidate_labels, check_coord, error_message, error_result, find_element,
    format_logs, infer_platform, non_empty, prune_tree, read_bundle_id, text_result,
};
use crate::observe::{
    fnv64, process_image, render_compact, same_aspect, scale_note, ImagePlan, Processed,
    StateToken, LINE_FORMAT,
};

/// Upper bound for quick device operations (tap, screenshot, ui_tree, ...). Backends apply
/// their own, usually shorter, timeouts; this is a backstop so a tool call never hangs.
pub const OP_TIMEOUT: Duration = Duration::from_secs(120);
/// Upper bound for `install` (uploading and installing a large bundle).
pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(600);
/// Upper bound for `sign`.
pub const SIGN_TIMEOUT: Duration = Duration::from_secs(600);
/// Default `ui_tree` depth.
pub const DEFAULT_UI_DEPTH: u32 = 25;
/// Default number of log lines.
pub const DEFAULT_LOG_LIMIT: u32 = 200;
/// Maximum number of log lines.
pub const MAX_LOG_LIMIT: u32 = 5000;
/// Default swipe duration in seconds.
pub const DEFAULT_SWIPE_SECONDS: f64 = 0.3;
/// Default `observe` tree line limit.
pub const DEFAULT_OBSERVE_NODES: u32 = 300;
/// Default `observe` JPEG quality.
pub const DEFAULT_JPEG_QUALITY: u8 = 80;
/// Default / maximum `wait_for` timeout in milliseconds.
pub const DEFAULT_WAIT_MS: u64 = 10_000;
pub const MAX_WAIT_MS: u64 = 120_000;
/// Maximum `wait` step in an `act` batch, in milliseconds.
pub const MAX_SLEEP_MS: u64 = 60_000;
/// Maximum number of steps in one `act` call.
pub const MAX_ACT_STEPS: usize = 50;
/// Wall-clock budget for one `act` call; remaining steps are skipped once it is spent.
pub const ACT_BUDGET: Duration = Duration::from_secs(600);
/// First / maximum delay between `wait_for` polls (the delay grows 1.5x per poll).
pub const POLL_START: Duration = Duration::from_millis(100);
pub const POLL_MAX: Duration = Duration::from_millis(1000);

/// Workflow guidance sent to clients in the `initialize` result.
pub const INSTRUCTIONS: &str = "\
macbox builds Apple (iOS / macOS) and Electron apps from Linux and drives a device runtime so you can test them \
(the device is whatever backend this server was started with: an iOS VM, an iOS Simulator, or an Electron app window).
Typical loop: `doctor` (once, if anything fails) -> `build` {project_dir} -> `boot` -> `install` {path from build} \
-> `launch` {bundle_id} -> `observe` {only_interactive: true} -> `act` {steps: [...], observe: {only_interactive: true}} -> `logs` -> repeat.
Cheapest loop: `observe` returns the screenshot (downscaled so 1 image px = 1 device point) and a compact UI tree in one call; \
`act` runs several taps / typing / waits in one call and can return the next observation; `wait_for` polls for an element \
instead of sleeping; pass `since` (the `state` token) to `observe` to skip parts that did not change. \
The single-action tools (`screenshot`, `ui_tree`, `tap_element`, `tap`, `swipe`, `type_text`, `press_button`) remain available.
Coordinates for tap/swipe are device POINTS, not screenshot pixels (on iPhones pixels = points x 3; \
on the electron backend points are CSS pixels, `press_button` is unsupported and `launch` ignores the bundle id). \
Prefer `tap_element` with a visible label (and `type_text` with `element` to fill a field), or take `@x,y` centers from `observe` (or `center` from `ui_tree`). \
Verify results with the observation `act` returns rather than a separate `screenshot`. Errors from macbox come back as tool errors with a Hint line \
telling you what to do next; arguments that do not match a tool's input schema are rejected with a short \
\"failed to deserialize parameters\" tool error (fix the arguments and call again).";

/// MCP server exposing macbox build tooling and a [`DeviceBackend`] as tools.
///
/// Cheap to clone: configuration and backend are shared behind [`Arc`]s.
#[derive(Clone)]
pub struct MacboxServer {
    cfg: Arc<MacboxConfig>,
    backend: Arc<dyn DeviceBackend>,
    /// Change-detection state for `observe` / `act` (`since: "last"`) and the last known
    /// screen size in points. Shared by clones; never held across an await.
    observed: Arc<Mutex<ObserveState>>,
    tool_router: ToolRouter<MacboxServer>,
}

#[derive(Debug, Default)]
struct ObserveState {
    /// Token of the most recent observation returned.
    last: Option<StateToken>,
    /// Root frame size (device points) of the most recent UI tree seen.
    point_size: Option<(f64, f64)>,
}

impl std::fmt::Debug for MacboxServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacboxServer")
            .field("backend", &self.backend.name())
            .finish_non_exhaustive()
    }
}

/// Await `fut`, turning an elapsed `limit` into [`Error::Timeout`].
async fn bounded<T>(
    what: &str,
    limit: Duration,
    fut: impl Future<Output = Result<T>>,
) -> Result<T> {
    match tokio::time::timeout(limit, fut).await {
        Ok(r) => r,
        Err(_) => Err(Error::Timeout(limit, what.to_string())),
    }
}

/// Map an internal result to what the MCP client sees: errors become `isError: true` results.
fn finish(op: &str, r: Result<CallToolResult>) -> std::result::Result<CallToolResult, McpError> {
    Ok(r.unwrap_or_else(|e| {
        tracing::warn!(tool = op, error = %e, "tool failed");
        error_result(op, &e)
    }))
}

/// `macos, linux` for error messages.
fn platform_list(kind: ProjectKind) -> String {
    kind.platforms()
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join(" or ")
}

fn artifact_json(a: &Artifact) -> serde_json::Value {
    json!({
        "path": a.path.display().to_string(),
        "platform": a.platform,
        "bundle_id": a.bundle_id,
        "signed": a.signed,
    })
}

/// Validate a JPEG quality argument.
fn check_quality(q: u8) -> Result<u8> {
    if !(1..=100).contains(&q) {
        return Err(Error::Config(format!("quality must be 1-100 (got {q})")));
    }
    Ok(q)
}

/// `WxH px`, or `unknown size`.
fn dims(w: u32, h: u32) -> String {
    if w > 0 && h > 0 {
        format!("{w}x{h} px")
    } else {
        "unknown size".to_string()
    }
}

/// Run [`process_image`] off the async runtime (decode / resize / encode are CPU-bound).
async fn process_blocking(shot: Screenshot, plan: ImagePlan) -> Result<Processed> {
    tokio::task::spawn_blocking(move || process_image(&shot, plan))
        .await
        .map_err(|e| Error::protocol(format!("screenshot processing task failed: {e}")))
}

/// The screenshot line of an `observe` reply.
fn shot_line(p: &Processed, points: Option<(f64, f64)>) -> String {
    let mut s = format!(
        "Screenshot {} {}, {} bytes",
        dims(p.width, p.height),
        p.format.mime(),
        p.data.len()
    );
    if p.width != p.orig_width {
        s.push_str(&format!(
            " (device original {})",
            dims(p.orig_width, p.orig_height)
        ));
    }
    s.push_str(". ");
    s.push_str(&scale_note(p, points));
    if let Some(n) = &p.note {
        s.push_str(&format!(" Note: {n}."));
    }
    s
}

/// Header + compact rendering of a UI tree, stating how many nodes each filter left out.
fn compact_tree(tree: &UiNode, only: bool, depth: usize, max_nodes: usize) -> String {
    let total = tree.count();
    let (pruned, ps) = prune_tree(tree, depth);
    let (body, rs) = render_compact(&pruned, only, max_nodes);
    let mut header = format!(
        "UI ({} of {total} nodes{}, device points; line = {LINE_FORMAT}):",
        rs.shown,
        if only { ", interactive only" } else { "" }
    );
    let mut omitted = Vec::new();
    if rs.not_interactive > 0 {
        omitted.push(format!(
            "{} non-interactive hidden by only_interactive",
            rs.not_interactive
        ));
    }
    if ps.truncated > 0 {
        omitted.push(format!("{} below max_depth {depth}", ps.truncated));
    }
    if rs.over_limit > 0 {
        omitted.push(format!("{} over max_nodes {max_nodes}", rs.over_limit));
    }
    if ps.hidden > 0 {
        omitted.push(format!("{} invisible", ps.hidden));
    }
    // Whatever is left was folded away as unlabeled single-child wrappers (as in `ui_tree`).
    let collapsed = total
        .saturating_sub(rs.shown + rs.not_interactive + rs.over_limit + ps.truncated + ps.hidden);
    if collapsed > 0 {
        omitted.push(format!("{collapsed} unlabeled wrappers collapsed"));
    }
    if !omitted.is_empty() {
        header.push_str(&format!(" [omitted: {}]", omitted.join("; ")));
    }
    format!("{header}\n{}", body.trim_end())
}

/// Tool name (for error hints) and a short description of an `act` step.
fn describe_step(step: &ActStep) -> (&'static str, String) {
    match step {
        ActStep::Tap(a) => ("tap", format!("tap ({}, {})", a.x, a.y)),
        ActStep::TapElement(a) => ("tap_element", format!("tap_element {:?}", a.text)),
        ActStep::Swipe(a) => (
            "swipe",
            format!(
                "swipe ({}, {}) -> ({}, {})",
                a.from_x, a.from_y, a.to_x, a.to_y
            ),
        ),
        ActStep::Type(a) => (
            "type_text",
            match &a.element {
                Some(e) => format!("type ({} chars) into {e:?}", a.text.chars().count()),
                None => format!("type ({} chars)", a.text.chars().count()),
            },
        ),
        ActStep::Button(a) => ("press_button", format!("button {:?}", a.name)),
        ActStep::Wait(a) => ("wait", format!("wait {} ms", a.ms)),
        ActStep::WaitForElement(a) => (
            "wait_for",
            format!(
                "wait_for_element {:?}{}",
                a.text,
                if a.gone.unwrap_or(false) {
                    " (gone)"
                } else {
                    ""
                }
            ),
        ),
        ActStep::Launch(a) => ("launch", format!("launch {:?}", a.bundle_id)),
        ActStep::Terminate(a) => ("terminate", format!("terminate {:?}", a.bundle_id)),
    }
}

/// Roles `tap_element` presses through [`macbox_core::ElementActions::press_element`] when the
/// backend has element actions. Other roles (text fields, which need keyboard focus; static
/// text; containers) keep the pixel tap.
const PRESS_ROLES: &[&str] = &[
    "Button",
    "PopUpButton",
    "MenuButton",
    "CheckBox",
    "Checkbox",
    "RadioButton",
    "Link",
];

/// The exact [`ElementTarget`] for a node found by [`find_element`]: the key that equals `text`
/// (label, then identifier, then value), else the first one the node has, narrowed by its role.
fn exact_target(el: &UiNode, text: &str) -> Option<ElementTarget> {
    let keys = [
        (
            el.label.as_deref(),
            TargetKey::Label as fn(String) -> TargetKey,
        ),
        (el.identifier.as_deref(), TargetKey::Identifier),
        (el.value.as_deref(), TargetKey::Value),
    ];
    let pick = keys
        .iter()
        .find(|(v, _)| *v == Some(text))
        .or_else(|| keys.iter().find(|(v, _)| v.is_some_and(|v| !v.is_empty())))?;
    let (v, make) = pick;
    Some(ElementTarget {
        key: make(v.unwrap_or_default().to_string()),
        role: Some(el.role.clone()).filter(|r| !r.is_empty()),
    })
}

/// An element action that failed in a way that proves nothing happened in the app (no element,
/// no inspector for it, unsupported), so a pixel fallback cannot double the action. Timeouts
/// and protocol errors are not: the action may have run.
fn safe_to_fall_back(e: &Error) -> bool {
    matches!(e, Error::NotFound(_) | Error::Unsupported { .. })
        || matches!(e, Error::Io(io) if matches!(io.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused))
}

/// `path:…`, `id:…`, `value:…` or `label:…`: an exact element-action target (no fuzzy matching).
fn explicit_target(s: &str) -> Option<ElementTarget> {
    ["path:", "id:", "value:", "label:"]
        .iter()
        .any(|p| s.starts_with(p))
        .then(|| ElementTarget::parse(s))
}

fn via(hit: &ElementHit) -> &'static str {
    match hit.via {
        ActionPath::Inspector => "directly (no pointer events)",
        ActionPath::Pixel => "by a pixel tap at its centre",
    }
}

#[tool_router]
impl MacboxServer {
    /// Create a server for `cfg` driving `backend`.
    pub fn new(cfg: MacboxConfig, backend: Arc<dyn DeviceBackend>) -> Self {
        Self {
            cfg: Arc::new(cfg),
            backend,
            observed: Arc::default(),
            tool_router: Self::tool_router(),
        }
    }

    /// The configuration this server was created with.
    pub fn config(&self) -> &MacboxConfig {
        &self.cfg
    }

    /// The device backend this server drives.
    pub fn backend(&self) -> &Arc<dyn DeviceBackend> {
        &self.backend
    }

    fn boot_timeout(&self) -> Duration {
        // Saturating: a huge configured value must not overflow (wrap or panic).
        Duration::from_secs(
            self.cfg
                .vphone
                .boot_timeout_secs
                .max(60)
                .saturating_add(120),
        )
    }

    // ---------------------------------------------------------------- build / setup

    #[tool(
        description = "Build an app from source on this Linux machine. Detects the project type from \
project_dir (package.json with electron -> Electron app via electron-builder: an unpacked Linux build by default, \
or with platform=\"macos\" an unsigned macOS .app; xtool.yml -> iOS app via xtool, Package.swift -> macOS SwiftPM app, \
Cargo.toml -> macOS Rust app via osxcross) and signs Apple artifacts with rcodesign when a certificate is configured. Returns the artifact path, platform and bundle_id: pass `path` \
to `install` and `bundle_id` to `launch`. Can take many minutes. On failure the compiler output is returned; if a tool is \
missing call `doctor`."
    )]
    async fn build(
        &self,
        Parameters(args): Parameters<BuildArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("build", self.do_build(args).await)
    }

    async fn do_build(&self, args: BuildArgs) -> Result<CallToolResult> {
        let dir = PathBuf::from(non_empty("project_dir", &args.project_dir)?);
        let dir = std::path::absolute(&dir)?;
        if !dir.is_dir() {
            return Err(Error::NotFound(format!(
                "project_dir {} is not a directory",
                dir.display()
            )));
        }
        let kind = match args
            .kind
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(k) => k.parse::<ProjectKind>()?,
            None => macbox_build::detect(&dir)?,
        };
        let mut triple = None;
        if let Some(p) = args
            .platform
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let want: Platform = p.parse()?;
            if !kind.platforms().contains(&want) {
                return Err(Error::Config(format!(
                    "platform '{want}' requested but {} is a {kind} project, which builds for {}",
                    dir.display(),
                    platform_list(kind)
                )));
            }
            triple = kind.triple_for_platform(want).map(str::to_string);
        }
        let req = BuildRequest {
            project_dir: dir,
            kind: Some(kind),
            release: args.release.unwrap_or(false),
            ipa: args.ipa.unwrap_or(false),
            triple,
        };
        let limit = macbox_build::BUILD_TIMEOUT + Duration::from_secs(60);
        let mut artifact = bounded("build", limit, macbox_build::build(&self.cfg, &req)).await?;

        let want_sign = args.sign.unwrap_or(self.cfg.sign.p12_file.is_some());
        let mut note = String::new();
        if artifact.platform == Platform::Linux {
            // Linux Electron builds run unsigned in the sandbox (the `electron` backend).
            note = "\nLinux build: not code-signed (signing applies to Apple artifacts only). Run it with the `electron` backend.".into();
        } else if want_sign {
            match bounded(
                "sign",
                SIGN_TIMEOUT,
                macbox_build::sign(&self.cfg.sign, &artifact),
            )
            .await
            {
                Ok(signed) => artifact = signed,
                Err(e) => {
                    tracing::warn!(error = %e, "signing failed after a successful build");
                    return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                        "The build succeeded (unsigned artifact at {}), but signing failed.\n{}",
                        artifact.path.display(),
                        error_message("sign", &e)
                    ))]));
                }
            }
        } else if !artifact.signed {
            note = "\nNot code-signed by macbox (pass sign=true to sign; ad-hoc when no sign.p12_file is configured).".into();
        }
        let body = serde_json::to_string_pretty(&artifact_json(&artifact))?;
        Ok(text_result(format!(
            "Built {kind} artifact:\n{body}{note}\nNext: `boot` (if needed), then `install` with this path, then `launch`."
        )))
    }

    #[tool(
        description = "Check the host toolchain (xtool, Swift SDK, osxcross, rcodesign, ...) and the device backend. \
Each check has ok/detail/hint. Call this first when a build or device tool reports a missing tool or odd failure."
    )]
    async fn doctor(&self) -> std::result::Result<CallToolResult, McpError> {
        finish("doctor", self.do_doctor().await)
    }

    async fn do_doctor(&self) -> Result<CallToolResult> {
        let checks = bounded("doctor", OP_TIMEOUT, async {
            Ok(macbox_build::doctor(&self.cfg).await)
        })
        .await?;
        let ok = checks.iter().filter(|c| c.ok).count();
        let backend = match bounded("status", Duration::from_secs(30), self.backend.status()).await
        {
            Ok(s) => serde_json::to_value(&s)?,
            Err(e) => json!({ "backend": self.backend.name(), "error": e.to_string() }),
        };
        let body = serde_json::to_string_pretty(&json!({ "checks": checks, "device": backend }))?;
        Ok(text_result(format!(
            "{ok}/{} toolchain checks passed.\n{body}",
            checks.len()
        )))
    }

    // ---------------------------------------------------------------- device lifecycle

    #[tool(
        description = "Boot the device (or restore its ready snapshot). Idempotent: safe to call if already running. \
A cold boot can take many minutes. Call before install/launch/screenshot if `status` says not ready."
    )]
    async fn boot(&self) -> std::result::Result<CallToolResult, McpError> {
        finish("boot", self.do_boot().await)
    }

    async fn do_boot(&self) -> Result<CallToolResult> {
        bounded("boot", self.boot_timeout(), self.backend.boot()).await?;
        let status = bounded("status", OP_TIMEOUT, self.backend.status()).await?;
        Ok(text_result(format!(
            "Booted. Status:\n{}",
            serde_json::to_string_pretty(&status)?
        )))
    }

    #[tool(
        description = "Report whether the device is up and ready (backend name, platform, ready flag, detail). \
Does not change anything. If ready is false, call `boot`."
    )]
    async fn status(&self) -> std::result::Result<CallToolResult, McpError> {
        finish("status", self.do_status().await)
    }

    async fn do_status(&self) -> Result<CallToolResult> {
        let status = bounded("status", OP_TIMEOUT, self.backend.status()).await?;
        Ok(text_result(serde_json::to_string_pretty(&status)?))
    }

    #[tool(
        description = "Shut the device down (or suspend it). Idempotent. Call when you are done testing."
    )]
    async fn shutdown(&self) -> std::result::Result<CallToolResult, McpError> {
        finish("shutdown", self.do_shutdown().await)
    }

    async fn do_shutdown(&self) -> Result<CallToolResult> {
        bounded("shutdown", OP_TIMEOUT, self.backend.shutdown()).await?;
        Ok(text_result("Device shut down."))
    }

    // ---------------------------------------------------------------- apps

    #[tool(
        description = "Install an app on the device from a local .app bundle, .ipa or (electron backend) unpacked Linux build directory (typically the `path` returned by \
`build`). The device must be booted. Returns the bundle id when it can be read; pass it to `launch`."
    )]
    async fn install(
        &self,
        Parameters(args): Parameters<InstallArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("install", self.do_install(args).await)
    }

    async fn do_install(&self, args: InstallArgs) -> Result<CallToolResult> {
        let path = std::path::absolute(non_empty("path", &args.path)?)?;
        if !path.exists() {
            return Err(Error::NotFound(format!(
                "{} does not exist",
                path.display()
            )));
        }
        let platform = match infer_platform(&path) {
            Some(p) => p,
            None => bounded("status", OP_TIMEOUT, self.backend.status())
                .await
                .map(|s| s.platform)
                .unwrap_or(Platform::Ios),
        };
        let bundle_id = if path.is_dir() {
            read_bundle_id(&path)
        } else {
            None
        };
        let artifact = Artifact {
            path,
            platform,
            bundle_id,
            signed: false,
        };
        bounded("install", INSTALL_TIMEOUT, self.backend.install(&artifact)).await?;
        let next = match &artifact.bundle_id {
            Some(id) => format!("Next: `launch` with bundle_id \"{id}\"."),
            None => "Next: `launch` with the app's bundle id.".to_string(),
        };
        Ok(text_result(format!(
            "Installed {} ({}). {next}",
            artifact.path.display(),
            artifact.platform
        )))
    }

    #[tool(
        description = "Launch (or bring to front) an installed app by bundle id, e.g. \"com.example.MyApp\". \
Then call `observe` to see it (or use a `launch` step in `act` followed by `wait_for_element`)."
    )]
    async fn launch(
        &self,
        Parameters(args): Parameters<BundleArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("launch", self.do_launch(args).await)
    }

    async fn do_launch(&self, args: BundleArgs) -> Result<CallToolResult> {
        let msg = self.launch_text(&args).await?;
        Ok(text_result(format!("{msg} Take a `screenshot` to see it.")))
    }

    async fn launch_text(&self, args: &BundleArgs) -> Result<String> {
        let id = non_empty("bundle_id", &args.bundle_id)?;
        bounded("launch", OP_TIMEOUT, self.backend.launch(id)).await?;
        Ok(format!("Launched {id}."))
    }

    #[tool(
        description = "Terminate a running app by bundle id (use before relaunching to restart it from scratch)."
    )]
    async fn terminate(
        &self,
        Parameters(args): Parameters<BundleArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("terminate", self.do_terminate(args).await)
    }

    async fn do_terminate(&self, args: BundleArgs) -> Result<CallToolResult> {
        Ok(text_result(self.terminate_text(&args).await?))
    }

    async fn terminate_text(&self, args: &BundleArgs) -> Result<String> {
        let id = non_empty("bundle_id", &args.bundle_id)?;
        bounded("terminate", OP_TIMEOUT, self.backend.terminate(id)).await?;
        Ok(format!("Terminated {id}."))
    }

    // ---------------------------------------------------------------- observe

    #[tool(
        description = "Capture the device screen as an image. Image size is in PIXELS; tap/swipe take device POINTS \
(pixels divided by the screen scale, usually 3 on iPhone). Optional max_width (downscale) and quality (JPEG) shrink the \
payload; the reply then states how image pixels map to device points. Prefer `observe`, which returns a point-scaled \
screenshot plus the tap targets in one call."
    )]
    async fn screenshot(
        &self,
        Parameters(args): Parameters<ScreenshotArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("screenshot", self.do_screenshot(args).await)
    }

    async fn do_screenshot(&self, args: ScreenshotArgs) -> Result<CallToolResult> {
        let shot = bounded("screenshot", OP_TIMEOUT, self.backend.screenshot()).await?;
        if shot.data.is_empty() {
            return Err(Error::protocol("backend returned an empty screenshot"));
        }
        if args.max_width.is_some() || args.quality.is_some() {
            let quality = check_quality(args.quality.unwrap_or(DEFAULT_JPEG_QUALITY))?;
            let plan = ImagePlan {
                max_width: args.max_width.filter(|w| *w > 0),
                format: args.quality.map(|_| ImageFormat::Jpeg),
                quality,
                auto: false,
            };
            let points = self.remembered_points(&shot);
            let p = process_blocking(shot, plan).await?;
            let text = format!(
                "Screenshot {} ({}, {} bytes{}). {}{}",
                dims(p.width, p.height),
                p.format.mime(),
                p.data.len(),
                if p.width != p.orig_width {
                    format!("; device original {}", dims(p.orig_width, p.orig_height))
                } else {
                    String::new()
                },
                scale_note(&p, points),
                p.note
                    .as_deref()
                    .map(|n| format!(" Note: {n}."))
                    .unwrap_or_default(),
            );
            let b64 = base64::engine::general_purpose::STANDARD.encode(&p.data);
            return Ok(CallToolResult::success(vec![
                ContentBlock::image(b64, p.format.mime()),
                ContentBlock::text(text),
            ]));
        }
        let mime = shot.format.mime();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&shot.data);
        let dims = if shot.width > 0 && shot.height > 0 {
            format!("{}x{} px", shot.width, shot.height)
        } else {
            "unknown size".to_string()
        };
        let text = format!(
            "Screenshot {dims} ({mime}, {} bytes). tap/swipe use device points, not these pixels; use `ui_tree` for exact coordinates.",
            shot.data.len()
        );
        Ok(CallToolResult::success(vec![
            ContentBlock::image(b64, mime),
            ContentBlock::text(text),
        ]))
    }

    #[tool(
        description = "Get the accessibility (UI element) tree of the foreground app as compact JSON. Each node has \
role, label/identifier/value, frame [x,y,w,h] and, for labeled nodes, center [x,y] in device points: pass center to `tap`, \
or the label to `tap_element`. Invisible nodes are dropped, unlabeled wrapper chains collapsed, and nodes deeper than \
max_depth replaced by a `truncated` count. `observe` returns the same tree as compact text (about half the tokens, far \
less with only_interactive) together with a screenshot; prefer it. raw=true (backends with direct element actions only, \
e.g. darling with the macbox inspector) returns the inspector's own tree per app instead, with a `path` per node: pass \
`path:<path>` as `element` to `type_text` (or as `text` to `tap_element`) to address a field that has no label."
    )]
    async fn ui_tree(
        &self,
        Parameters(args): Parameters<UiTreeArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("ui_tree", self.do_ui_tree(args).await)
    }

    async fn do_ui_tree(&self, args: UiTreeArgs) -> Result<CallToolResult> {
        if args.raw.unwrap_or(false) {
            let ea = self.backend.element_actions().ok_or_else(|| {
                Error::unsupported(
                    self.backend.name(),
                    "ui_tree raw=true (needs direct element actions: darling with the macbox inspector)",
                )
            })?;
            let apps = bounded("ui_tree", OP_TIMEOUT, ea.inspector_raw_tree()).await?;
            let v: Vec<serde_json::Value> = apps
                .into_iter()
                .map(|(id, tree)| json!({"bundle_id": id, "tree": tree}))
                .collect();
            return Ok(text_result(format!(
                "Inspector tree of {} app(s); use path:<path> as an element target.\n{}",
                v.len(),
                serde_json::to_string(&v)?
            )));
        }
        let depth = args.max_depth.unwrap_or(DEFAULT_UI_DEPTH) as usize;
        let tree = bounded("ui_tree", OP_TIMEOUT, self.backend.ui_tree()).await?;
        self.remember_tree(&tree);
        let total = tree.count();
        let (pruned, st) = prune_tree(&tree, depth);
        let mut header = format!("UI tree: {} of {total} nodes shown (points).", st.shown);
        if st.truncated > 0 {
            header.push_str(&format!(
                " {} nodes below depth {depth} truncated; raise max_depth to see them.",
                st.truncated
            ));
        }
        Ok(text_result(format!(
            "{header}\n{}",
            serde_json::to_string(&pruned)?
        )))
    }

    #[tool(
        description = "Fetch recent device log lines (newest last), optionally only from one process (e.g. your app's \
executable name). Use after launching or interacting to look for crashes and errors."
    )]
    async fn logs(
        &self,
        Parameters(args): Parameters<LogsArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("logs", self.do_logs(args).await)
    }

    async fn do_logs(&self, args: LogsArgs) -> Result<CallToolResult> {
        let seconds = args.seconds.unwrap_or(LogQuery::default().seconds);
        if !seconds.is_finite() || seconds <= 0.0 {
            return Err(Error::Config(format!(
                "seconds must be a positive number (got {seconds})"
            )));
        }
        let seconds = seconds.min(60.0);
        let limit = args
            .limit
            .unwrap_or(DEFAULT_LOG_LIMIT)
            .clamp(1, MAX_LOG_LIMIT) as usize;
        let process = args
            .process
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let query = LogQuery {
            process,
            seconds,
            limit,
        };
        let limit_time = OP_TIMEOUT + Duration::from_secs_f64(seconds);
        let lines = bounded("logs", limit_time, self.backend.logs(&query)).await?;
        if lines.is_empty() {
            return Ok(text_result(format!("No log lines in the last {seconds}s.")));
        }
        let start = lines.len().saturating_sub(limit);
        Ok(text_result(format!(
            "{} log lines:\n{}",
            lines.len() - start,
            format_logs(&lines[start..])
        )))
    }

    // ---------------------------------------------------------------- interact

    #[tool(
        description = "Tap at (x, y) in device POINTS (not screenshot pixels). Get coordinates from an `@x,y` in \
`observe` (or a `center` in `ui_tree`); prefer `tap_element` when the target has a label. For several actions, or to \
see the result in the same reply, use `act` with observe."
    )]
    async fn tap(
        &self,
        Parameters(args): Parameters<TapArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("tap", self.do_tap(args).await)
    }

    async fn do_tap(&self, args: TapArgs) -> Result<CallToolResult> {
        Ok(text_result(self.tap_text(&args).await?))
    }

    async fn tap_text(&self, args: &TapArgs) -> Result<String> {
        let at = Point {
            x: check_coord("x", args.x)?,
            y: check_coord("y", args.y)?,
        };
        bounded("tap", OP_TIMEOUT, self.backend.tap(at)).await?;
        Ok(format!("Tapped ({}, {}).", at.x, at.y))
    }

    #[tool(
        description = "Find a UI element by its visible label, accessibility identifier or value (exact match first, \
then case-insensitive substring) and tap its center. The easiest way to press buttons: e.g. text=\"Log In\". On backends \
with direct element actions (darling with the macbox inspector), an enabled button is pressed directly through its \
action instead (no pointer events; the reply says which); text fields are always tapped so they get keyboard focus. \
If it is not found, the error lists the labels that are on screen. To chain it with typing / waiting and get the \
resulting screen in one reply, use a `tap_element` step in `act`."
    )]
    async fn tap_element(
        &self,
        Parameters(args): Parameters<TapElementArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("tap_element", self.do_tap_element(args).await)
    }

    async fn do_tap_element(&self, args: TapElementArgs) -> Result<CallToolResult> {
        Ok(text_result(self.tap_element_text(&args).await?))
    }

    async fn tap_element_text(&self, args: &TapElementArgs) -> Result<String> {
        let text = non_empty("text", &args.text)?;
        if let Some(t) = explicit_target(text) {
            let ea = self.direct_actions(text)?;
            let hit = bounded("press_element", OP_TIMEOUT, ea.press_element(&t)).await?;
            return Ok(format!("Pressed {} {t} {}.", hit.role, via(&hit)));
        }
        let el = self.resolve_element(text).await?;
        let name = el
            .label
            .as_deref()
            .or(el.identifier.as_deref())
            .or(el.value.as_deref())
            .unwrap_or(text)
            .to_string();
        // Prefer the backend's direct press for enabled button-like elements.
        if el.enabled && PRESS_ROLES.contains(&el.role.as_str()) {
            if let (Some(ea), Some(target)) =
                (self.backend.element_actions(), exact_target(&el, text))
            {
                match bounded("press_element", OP_TIMEOUT, ea.press_element(&target)).await {
                    Ok(hit) => {
                        return Ok(format!(
                            "Pressed {} \"{name}\" {} (frame {},{} {}x{}).",
                            hit.role,
                            via(&hit),
                            hit.frame.x,
                            hit.frame.y,
                            hit.frame.width,
                            hit.frame.height
                        ))
                    }
                    Err(e) if safe_to_fall_back(&e) => {
                        tracing::debug!(error = %e, "press_element unavailable; tapping instead")
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        if el.frame.width <= 0.0 || el.frame.height <= 0.0 {
            return Err(Error::NotFound(format!(
                "element '{text}' ({}) has an empty frame, so it cannot be tapped; it may be off screen",
                el.role
            )));
        }
        let at = el.frame.center();
        bounded("tap", OP_TIMEOUT, self.backend.tap(at)).await?;
        let mut msg = format!("Tapped {} \"{name}\" at ({}, {}).", el.role, at.x, at.y);
        if !el.enabled {
            msg.push_str(
                " Note: the element reports enabled=false, so the tap may have had no effect.",
            );
        }
        if !el.visible {
            msg.push_str(" Note: the element reports visible=false.");
        }
        Ok(msg)
    }

    /// The backend's element actions, or Unsupported for an explicit `path:`/`id:`/... target.
    fn direct_actions(&self, target: &str) -> Result<&dyn macbox_core::ElementActions> {
        self.backend.element_actions().ok_or_else(|| {
            Error::unsupported(
                self.backend.name(),
                format!(
                    "the element target '{target}' (path:/id:/value:/label: targets need direct element actions); \
                     use a plain label instead"
                ),
            )
        })
    }

    /// The element `tap_element` / `type_text` with `element` mean (exact match first, then
    /// case-insensitive substring), or NotFound listing what is on screen.
    async fn resolve_element(&self, text: &str) -> Result<UiNode> {
        let tree = bounded("ui_tree", OP_TIMEOUT, self.backend.ui_tree()).await?;
        self.remember_tree(&tree);
        let Some(el) = find_element(&tree, text) else {
            let cands = candidate_labels(&tree, 40);
            let list = if cands.is_empty() {
                "(none)".to_string()
            } else {
                cands.join(" | ")
            };
            return Err(Error::NotFound(format!(
                "no element with label/identifier/value '{text}'. On screen: {list}"
            )));
        };
        Ok(el.clone())
    }

    #[tool(
        description = "Swipe/drag from (from_x, from_y) to (to_x, to_y) in device POINTS over `duration` seconds \
(default 0.3). To scroll content down, swipe upward (from a larger y to a smaller y). On the electron backend a \
swipe scrolls the content under the start point (mouse wheel); it does not drag."
    )]
    async fn swipe(
        &self,
        Parameters(args): Parameters<SwipeArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("swipe", self.do_swipe(args).await)
    }

    async fn do_swipe(&self, args: SwipeArgs) -> Result<CallToolResult> {
        Ok(text_result(self.swipe_text(&args).await?))
    }

    async fn swipe_text(&self, args: &SwipeArgs) -> Result<String> {
        let from = Point {
            x: check_coord("from_x", args.from_x)?,
            y: check_coord("from_y", args.from_y)?,
        };
        let to = Point {
            x: check_coord("to_x", args.to_x)?,
            y: check_coord("to_y", args.to_y)?,
        };
        let duration = args.duration.unwrap_or(DEFAULT_SWIPE_SECONDS);
        if !duration.is_finite() || duration <= 0.0 || duration > 60.0 {
            return Err(Error::Config(format!(
                "duration must be between 0 and 60 seconds (got {duration})"
            )));
        }
        let limit = OP_TIMEOUT + Duration::from_secs_f64(duration);
        bounded(
            "swipe",
            limit,
            self.backend.swipe(Swipe { from, to, duration }),
        )
        .await?;
        Ok(format!(
            "Swiped ({}, {}) -> ({}, {}) over {duration}s.",
            from.x, from.y, to.x, to.y
        ))
    }

    #[tool(
        description = "Type text into the currently focused text field (tap the field first with `tap_element` or \
`tap`), or pass `element` (label / identifier / value / placeholder of the field, matched like `tap_element`) to type \
into that field in one call. With `element`, backends with direct element actions (darling with the macbox inspector) \
REPLACE the field's contents without keyboard focus and without sending its action (press the button afterwards); other \
backends tap the field's center and type, which appends to any existing text."
    )]
    async fn type_text(
        &self,
        Parameters(args): Parameters<TypeTextArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("type_text", self.do_type_text(args).await)
    }

    async fn do_type_text(&self, args: TypeTextArgs) -> Result<CallToolResult> {
        Ok(text_result(self.type_text_text(&args).await?))
    }

    async fn type_text_text(&self, args: &TypeTextArgs) -> Result<String> {
        if args.text.is_empty() {
            return Err(Error::Config("`text` must not be empty".into()));
        }
        let n = args.text.chars().count();
        let Some(element) = args.element.as_deref() else {
            bounded("type_text", OP_TIMEOUT, self.backend.type_text(&args.text)).await?;
            return Ok(format!("Typed {n} characters."));
        };
        let element = non_empty("element", element)?;
        if let Some(t) = explicit_target(element) {
            let ea = self.direct_actions(element)?;
            let hit = bounded("set_text", OP_TIMEOUT, ea.set_text(&t, &args.text)).await?;
            return Ok(format!(
                "Set the text of {} {t} to {n} characters {}.",
                hit.role,
                via(&hit)
            ));
        }
        let el = self.resolve_element(element).await?;
        if let (Some(ea), Some(target)) =
            (self.backend.element_actions(), exact_target(&el, element))
        {
            match bounded("set_text", OP_TIMEOUT, ea.set_text(&target, &args.text)).await {
                Ok(hit) if hit.via == ActionPath::Inspector => {
                    return Ok(format!(
                        "Set the text of {} '{element}' to {n} characters directly (replaced its contents; its action was not sent).",
                        hit.role
                    ))
                }
                Ok(hit) => {
                    return Ok(format!(
                        "Tapped {} '{element}' at its centre and typed {n} characters.",
                        hit.role
                    ))
                }
                Err(e) if safe_to_fall_back(&e) => {
                    tracing::debug!(error = %e, "set_text unavailable; tapping and typing instead")
                }
                Err(e) => return Err(e),
            }
        }
        if el.frame.width <= 0.0 || el.frame.height <= 0.0 {
            return Err(Error::NotFound(format!(
                "element '{element}' ({}) has an empty frame, so it cannot be tapped; it may be off screen",
                el.role
            )));
        }
        let at = el.frame.center();
        bounded("tap", OP_TIMEOUT, self.backend.tap(at)).await?;
        bounded("type_text", OP_TIMEOUT, self.backend.type_text(&args.text)).await?;
        Ok(format!(
            "Tapped {} '{element}' at ({}, {}) and typed {n} characters.",
            el.role, at.x, at.y
        ))
    }

    #[tool(
        description = "Press a hardware button: \"home\" (go to the home screen / leave the app), \"power\" \
(lock/wake), \"volume-up\" or \"volume-down\"."
    )]
    async fn press_button(
        &self,
        Parameters(args): Parameters<PressButtonArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("press_button", self.do_press_button(args).await)
    }

    async fn do_press_button(&self, args: PressButtonArgs) -> Result<CallToolResult> {
        Ok(text_result(self.press_button_text(&args).await?))
    }

    async fn press_button_text(&self, args: &PressButtonArgs) -> Result<String> {
        let name = non_empty("name", &args.name)?;
        bounded("press_button", OP_TIMEOUT, self.backend.press_button(name)).await?;
        Ok(format!("Pressed {name}."))
    }
    // ---------------------------------------------------------------- batched observe / act

    #[tool(
        description = "PREFERRED way to look at the screen: one call returns the screenshot (downscaled by default so \
1 image px = 1 device point; PNG or JPEG, whichever is smaller) and the UI tree as compact text, one element per line: \
`Role \"label\" id=… val=… @x,y wxh` where @x,y is the tap point in device points. Use only_interactive=true to list \
just buttons / fields / cells (far fewer tokens). Every reply carries a `state` token: pass it back as `since` (or \
since=\"last\") and parts that have not changed are omitted. Then act with `act`."
    )]
    async fn observe(
        &self,
        Parameters(args): Parameters<ObserveArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("observe", self.do_observe(args).await)
    }

    async fn do_observe(&self, args: ObserveArgs) -> Result<CallToolResult> {
        Ok(CallToolResult::success(self.observe_blocks(&args).await?))
    }

    #[tool(
        description = "Run several UI actions in ONE call, in order, stopping at the first failure: steps is a list \
like [{\"tap_element\":{\"text\":\"Email\"}}, {\"type\":{\"text\":\"a@b.c\"}}, {\"tap_element\":{\"text\":\"Log In\"}}, \
{\"wait_for_element\":{\"text\":\"Welcome\",\"timeout_ms\":5000}}]. Step kinds: tap {x,y}, tap_element {text}, \
swipe {from_x,from_y,to_x,to_y,duration?}, type {text, element?} (with element: into that field, see `type_text`), button {name}, wait {ms}, wait_for_element {text,timeout_ms?,gone?}, \
launch {bundle_id}, terminate {bundle_id}. Returns one ok / FAILED / skipped line per step. Add observe: \
{\"only_interactive\": true} to get the resulting screen in the same reply (also after a failure), instead of calling \
`observe` again."
    )]
    async fn act(
        &self,
        Parameters(args): Parameters<ActArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("act", self.do_act(args).await)
    }

    async fn do_act(&self, args: ActArgs) -> Result<CallToolResult> {
        if args.steps.is_empty() && args.observe.is_none() {
            return Err(Error::Config(
                "`steps` must not be empty (or pass `observe` to only look)".into(),
            ));
        }
        if args.steps.len() > MAX_ACT_STEPS {
            return Err(Error::Config(format!(
                "at most {MAX_ACT_STEPS} steps per call (got {}); split the batch",
                args.steps.len()
            )));
        }
        let start = tokio::time::Instant::now();
        let mut lines = Vec::with_capacity(args.steps.len());
        let mut failed: Option<(usize, &'static str)> = None;
        for (i, step) in args.steps.iter().enumerate() {
            let (op, desc) = describe_step(step);
            if failed.is_some() {
                lines.push(format!("{}. skipped {desc}", i + 1));
                continue;
            }
            let r = if start.elapsed() > ACT_BUDGET {
                Err(Error::Timeout(ACT_BUDGET, "act".into()))
            } else {
                let t0 = tokio::time::Instant::now();
                self.run_step(step)
                    .await
                    .map(|m| (m, t0.elapsed().as_millis()))
            };
            match r {
                Ok((msg, ms)) => lines.push(format!("{}. ok {desc}: {msg} ({ms} ms)", i + 1)),
                Err(e) => {
                    tracing::warn!(step = i + 1, op, error = %e, "act step failed");
                    lines.push(format!(
                        "{}. FAILED {desc}: {}",
                        i + 1,
                        error_message(op, &e)
                    ));
                    failed = Some((i, op));
                }
            }
        }
        let n = args.steps.len();
        let summary = match failed {
            None => format!(
                "act: {n} of {n} steps ok ({} ms).",
                start.elapsed().as_millis()
            ),
            Some((i, op)) => format!(
                "act: step {} of {n} ({op}) FAILED; {i} ok, {} skipped. Steps before it took effect: fix the failing \
step and send only it and the skipped ones.",
                i + 1,
                n - i - 1
            ),
        };
        let mut text = summary;
        for l in &lines {
            text.push('\n');
            text.push_str(l);
        }
        let mut blocks = vec![ContentBlock::text(text)];
        if let Some(obs) = &args.observe {
            match self.observe_blocks(obs).await {
                Ok(b) => blocks.extend(b),
                Err(e) => blocks.push(ContentBlock::text(format!(
                    "The steps above ran, but the final observe failed (do not re-run the steps; call `observe`).\n{}",
                    error_message("observe", &e)
                ))),
            }
        }
        Ok(if failed.is_some() {
            CallToolResult::error(blocks)
        } else {
            CallToolResult::success(blocks)
        })
    }

    async fn run_step(&self, step: &ActStep) -> Result<String> {
        match step {
            ActStep::Tap(a) => self.tap_text(a).await,
            ActStep::TapElement(a) => self.tap_element_text(a).await,
            ActStep::Swipe(a) => self.swipe_text(a).await,
            ActStep::Type(a) => self.type_text_text(a).await,
            ActStep::Button(a) => self.press_button_text(a).await,
            ActStep::Wait(a) => {
                if a.ms > MAX_SLEEP_MS {
                    return Err(Error::Config(format!(
                        "wait ms must be at most {MAX_SLEEP_MS} (got {}); use wait_for_element",
                        a.ms
                    )));
                }
                tokio::time::sleep(Duration::from_millis(a.ms)).await;
                Ok(format!("Waited {} ms.", a.ms))
            }
            ActStep::WaitForElement(a) => self.wait_for_text(a).await,
            ActStep::Launch(a) => self.launch_text(a).await,
            ActStep::Terminate(a) => self.terminate_text(a).await,
        }
    }

    #[tool(
        description = "Wait until an element with this label / identifier / value is on screen (or, with gone=true, \
has disappeared), polling the UI tree with backoff (100 ms growing to 1 s) for up to timeout_ms (default 10000). \
Returns as soon as the condition holds, with the element's tap point. Use this instead of sleeping after a tap, a \
launch or a network action."
    )]
    async fn wait_for(
        &self,
        Parameters(args): Parameters<WaitForArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("wait_for", self.do_wait_for(args).await)
    }

    async fn do_wait_for(&self, args: WaitForArgs) -> Result<CallToolResult> {
        Ok(text_result(self.wait_for_text(&args).await?))
    }

    async fn wait_for_text(&self, args: &WaitForArgs) -> Result<String> {
        let text = non_empty("text", &args.text)?;
        let timeout_ms = args.timeout_ms.unwrap_or(DEFAULT_WAIT_MS);
        if timeout_ms > MAX_WAIT_MS {
            return Err(Error::Config(format!(
                "timeout_ms must be at most {MAX_WAIT_MS} (got {timeout_ms})"
            )));
        }
        let gone = args.gone.unwrap_or(false);
        let start = tokio::time::Instant::now();
        let deadline = start + Duration::from_millis(timeout_ms);
        let mut delay = POLL_START;
        let mut checks = 0u32;
        let mut last_tree: Option<UiNode> = None;
        let mut last_err: Option<Error>;
        loop {
            checks += 1;
            // Each check is bounded by what is left of the deadline (but always gets a
            // second, so a short timeout still makes one real check).
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let limit = left.max(Duration::from_secs(1)).min(OP_TIMEOUT);
            match bounded("ui_tree", limit, self.backend.ui_tree()).await {
                Ok(tree) => {
                    self.remember_tree(&tree);
                    let show_all = !any_visible(&tree);
                    let hit = find_element(&tree, text).filter(|n| n.visible || show_all);
                    let ms = start.elapsed().as_millis();
                    match (gone, hit) {
                        (false, Some(el)) => {
                            let c = el.frame.center();
                            let name = el
                                .label
                                .as_deref()
                                .or(el.identifier.as_deref())
                                .or(el.value.as_deref())
                                .unwrap_or(text);
                            return Ok(format!(
                                "Found {} \"{name}\" at ({}, {}) after {ms} ms ({checks} checks).",
                                el.role, c.x, c.y
                            ));
                        }
                        (true, None) => {
                            return Ok(format!("'{text}' is gone after {ms} ms ({checks} checks)."))
                        }
                        _ => {}
                    }
                    last_tree = Some(tree);
                    last_err = None;
                }
                // The backend cannot list elements at all: polling will never succeed.
                Err(e @ Error::Unsupported { .. }) => return Err(e),
                Err(e) => last_err = Some(e),
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            tokio::time::sleep(delay.min(deadline - now)).await;
            delay = (delay * 3 / 2).min(POLL_MAX);
        }
        let on_screen = match &last_tree {
            Some(t) => {
                let c = candidate_labels(t, 40);
                if c.is_empty() {
                    "(none)".to_string()
                } else {
                    c.join(" | ")
                }
            }
            None => "(UI tree never read)".to_string(),
        };
        let err = last_err
            .map(|e| format!(" Last error: {e}."))
            .unwrap_or_default();
        let what = if gone {
            "was still on screen after"
        } else {
            "did not appear within"
        };
        Err(Error::NotFound(format!(
            "'{text}' {what} {timeout_ms} ms ({checks} checks). On screen: {on_screen}.{err}"
        )))
    }

    /// The content of an `observe` reply: one text block (state token, screenshot scale,
    /// compact tree) followed by the image, minus the parts unchanged since `args.since`.
    async fn observe_blocks(&self, args: &ObserveArgs) -> Result<Vec<ContentBlock>> {
        let want_tree = args.include_tree.unwrap_or(true);
        let want_shot = args.include_screenshot.unwrap_or(true);
        if !want_tree && !want_shot {
            return Err(Error::Config(
                "include_tree and include_screenshot are both false: nothing to observe".into(),
            ));
        }
        let only = args.only_interactive.unwrap_or(false);
        let depth = args.max_depth.unwrap_or(DEFAULT_UI_DEPTH) as usize;
        let max_nodes = args.max_nodes.unwrap_or(DEFAULT_OBSERVE_NODES).max(1) as usize;
        let format = match args
            .image_format
            .as_deref()
            .map(|f| f.trim().to_ascii_lowercase())
            .as_deref()
        {
            None | Some("") | Some("auto") => None,
            Some("jpeg") | Some("jpg") => Some(ImageFormat::Jpeg),
            Some("png") => Some(ImageFormat::Png),
            Some(other) => {
                return Err(Error::Config(format!(
                    "image_format must be \"auto\", \"jpeg\" or \"png\" (got \"{other}\")"
                )))
            }
        };
        let quality = check_quality(args.quality.unwrap_or(DEFAULT_JPEG_QUALITY))?;
        let since = match args
            .since
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            None => None,
            Some("last") => self.observed.lock().ok().and_then(|s| s.last),
            Some(t) => Some(StateToken::parse(t)),
        };

        let mut token = StateToken::default();
        let mut notes: Vec<String> = Vec::new();
        let mut tree_text: Option<String> = None;
        let mut points: Option<(f64, f64)> = None;
        let mut tree_ok = false;
        if want_tree {
            match bounded("ui_tree", OP_TIMEOUT, self.backend.ui_tree()).await {
                Ok(tree) => {
                    tree_ok = true;
                    points = self.remember_tree(&tree);
                    let raw = serde_json::to_vec(&tree)?;
                    let opts = format!("tree/{only}/{depth}/{max_nodes}");
                    let h = fnv64(&[&raw, opts.as_bytes()]);
                    token.tree = Some(h);
                    if since.and_then(|s| s.tree) == Some(h) {
                        tree_text = Some("UI: unchanged since `since`.".into());
                    } else {
                        tree_text = Some(compact_tree(&tree, only, depth, max_nodes));
                    }
                }
                Err(e) if !want_shot => return Err(e),
                Err(e) => notes.push(format!(
                    "UI tree unavailable (screenshot only). {}",
                    error_message("ui_tree", &e)
                )),
            }
        }

        let mut image: Option<ContentBlock> = None;
        let mut shot_text: Option<String> = None;
        if want_shot {
            let shot = bounded("screenshot", OP_TIMEOUT, self.backend.screenshot())
                .await
                .and_then(|s| {
                    if s.data.is_empty() {
                        Err(Error::protocol("backend returned an empty screenshot"))
                    } else {
                        Ok(s)
                    }
                });
            match shot {
                Ok(shot) => {
                    // Trust a point size (fresh or remembered) only if it has the image's
                    // aspect ratio; otherwise the root frame is not the screen (a window,
                    // a rotation) and the scale is reported as unknown.
                    let points = points
                        .filter(|(w, h)| same_aspect(shot.width, shot.height, *w, *h))
                        .or_else(|| self.remembered_points(&shot));
                    let target = match args.max_width {
                        Some(0) => None,
                        Some(w) => Some(w),
                        None => points.map(|(w, _)| w.round() as u32).filter(|w| *w > 0),
                    };
                    let plan = ImagePlan {
                        max_width: target,
                        format,
                        quality,
                        auto: format.is_none(),
                    };
                    let opts = format!("shot/{target:?}/{format:?}/{quality}");
                    let h = fnv64(&[&shot.data, opts.as_bytes()]);
                    token.shot = Some(h);
                    if since.and_then(|s| s.shot) == Some(h) {
                        shot_text = Some("Screenshot: unchanged since `since`.".into());
                    } else {
                        let p = process_blocking(shot, plan).await?;
                        shot_text = Some(shot_line(&p, points));
                        image = Some(ContentBlock::image(
                            base64::engine::general_purpose::STANDARD.encode(&p.data),
                            p.format.mime(),
                        ));
                    }
                }
                Err(e) if !tree_ok => return Err(e),
                Err(e) => notes.push(format!(
                    "Screenshot unavailable (UI tree only). {}",
                    error_message("screenshot", &e)
                )),
            }
        }

        let state = token.encode();
        if let Ok(mut s) = self.observed.lock() {
            s.last = Some(token);
        }
        // "Unchanged" only when every requested part was read and matches what the caller
        // was already given (same data, same rendering options).
        let all_unchanged = since.is_some_and(|s| {
            notes.is_empty()
                && (!want_tree || (token.tree.is_some() && s.tree == token.tree))
                && (!want_shot || (token.shot.is_some() && s.shot == token.shot))
        });
        let mut text = if all_unchanged {
            format!("Unchanged since `since`: nothing on screen changed. state: {state}")
        } else {
            format!("state: {state} (pass as `since` to skip unchanged parts next time)")
        };
        if !all_unchanged {
            for part in [shot_text, tree_text].into_iter().flatten() {
                text.push('\n');
                text.push_str(&part);
            }
        }
        for n in notes {
            text.push('\n');
            text.push_str(&n);
        }
        let mut blocks = vec![ContentBlock::text(text)];
        blocks.extend(image);
        Ok(blocks)
    }

    /// Remember the screen size in points from a UI tree root; returns it if usable.
    fn remember_tree(&self, tree: &UiNode) -> Option<(f64, f64)> {
        let (w, h) = (tree.frame.width, tree.frame.height);
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return None;
        }
        if let Ok(mut s) = self.observed.lock() {
            s.point_size = Some((w, h));
        }
        Some((w, h))
    }

    /// The last known point size, if it still matches the screenshot's orientation.
    fn remembered_points(&self, shot: &Screenshot) -> Option<(f64, f64)> {
        let ps = self.observed.lock().ok().and_then(|s| s.point_size)?;
        same_aspect(shot.width, shot.height, ps.0, ps.1).then_some(ps)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for MacboxServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("macbox", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tests_batch.rs"]
mod tests_batch;
