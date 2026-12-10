//! The [`MacboxServer`] MCP tool router.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use macbox_build::{BuildRequest, ProjectKind};
use macbox_core::{
    Artifact, DeviceBackend, Error, LogQuery, MacboxConfig, Platform, Point, Result, Swipe,
};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler};
use serde_json::json;

use crate::args::*;
use crate::format::{
    candidate_labels, check_coord, error_message, error_result, find_element, format_logs,
    infer_platform, non_empty, prune_tree, read_bundle_id, text_result,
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

/// Workflow guidance sent to clients in the `initialize` result.
pub const INSTRUCTIONS: &str = "\
macbox builds Apple (iOS / macOS) and Electron apps from Linux and drives a device runtime so you can test them \
(the device is whatever backend this server was started with: an iOS VM, an iOS Simulator, or an Electron app window).
Typical loop: `doctor` (once, if anything fails) -> `build` {project_dir} -> `boot` -> `install` {path from build} \
-> `launch` {bundle_id} -> `screenshot` / `ui_tree` -> `tap_element` / `tap` / `swipe` / `type_text` -> `logs` -> repeat.
Coordinates for tap/swipe are device POINTS, not screenshot pixels (on iPhones pixels = points x 3; \
on the electron backend points are CSS pixels, `press_button` is unsupported and `launch` ignores the bundle id). \
Prefer `tap_element` with a visible label, or take `center` values from `ui_tree`; call `ui_tree` before tapping to find coordinates. \
After each action take a `screenshot` to verify the result. Errors from macbox come back as tool errors with a Hint line \
telling you what to do next; arguments that do not match a tool's input schema are rejected with a short \
\"failed to deserialize parameters\" tool error (fix the arguments and call again).";

/// MCP server exposing macbox build tooling and a [`DeviceBackend`] as tools.
///
/// Cheap to clone: configuration and backend are shared behind [`Arc`]s.
#[derive(Clone)]
pub struct MacboxServer {
    cfg: Arc<MacboxConfig>,
    backend: Arc<dyn DeviceBackend>,
    tool_router: ToolRouter<MacboxServer>,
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

#[tool_router]
impl MacboxServer {
    /// Create a server for `cfg` driving `backend`.
    pub fn new(cfg: MacboxConfig, backend: Arc<dyn DeviceBackend>) -> Self {
        Self {
            cfg: Arc::new(cfg),
            backend,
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
Then call `screenshot` or `ui_tree` to see it."
    )]
    async fn launch(
        &self,
        Parameters(args): Parameters<BundleArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("launch", self.do_launch(args).await)
    }

    async fn do_launch(&self, args: BundleArgs) -> Result<CallToolResult> {
        let id = non_empty("bundle_id", &args.bundle_id)?;
        bounded("launch", OP_TIMEOUT, self.backend.launch(id)).await?;
        Ok(text_result(format!(
            "Launched {id}. Take a `screenshot` to see it."
        )))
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
        let id = non_empty("bundle_id", &args.bundle_id)?;
        bounded("terminate", OP_TIMEOUT, self.backend.terminate(id)).await?;
        Ok(text_result(format!("Terminated {id}.")))
    }

    // ---------------------------------------------------------------- observe

    #[tool(
        description = "Capture the device screen as an image. Image size is in PIXELS; tap/swipe take device POINTS \
(pixels divided by the screen scale, usually 3 on iPhone). For exact tap targets use `ui_tree` or `tap_element`."
    )]
    async fn screenshot(&self) -> std::result::Result<CallToolResult, McpError> {
        finish("screenshot", self.do_screenshot().await)
    }

    async fn do_screenshot(&self) -> Result<CallToolResult> {
        let shot = bounded("screenshot", OP_TIMEOUT, self.backend.screenshot()).await?;
        if shot.data.is_empty() {
            return Err(Error::protocol("backend returned an empty screenshot"));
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
or the label to `tap_element`. Call this before tapping to find coordinates. Invisible nodes are dropped, unlabeled wrapper \
chains collapsed, and nodes deeper than max_depth replaced by a `truncated` count."
    )]
    async fn ui_tree(
        &self,
        Parameters(args): Parameters<UiTreeArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("ui_tree", self.do_ui_tree(args).await)
    }

    async fn do_ui_tree(&self, args: UiTreeArgs) -> Result<CallToolResult> {
        let depth = args.max_depth.unwrap_or(DEFAULT_UI_DEPTH) as usize;
        let tree = bounded("ui_tree", OP_TIMEOUT, self.backend.ui_tree()).await?;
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
        description = "Tap at (x, y) in device POINTS (not screenshot pixels). Get coordinates from a `center` \
in `ui_tree`; prefer `tap_element` when the target has a label. Take a `screenshot` afterwards to verify."
    )]
    async fn tap(
        &self,
        Parameters(args): Parameters<TapArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("tap", self.do_tap(args).await)
    }

    async fn do_tap(&self, args: TapArgs) -> Result<CallToolResult> {
        let at = Point {
            x: check_coord("x", args.x)?,
            y: check_coord("y", args.y)?,
        };
        bounded("tap", OP_TIMEOUT, self.backend.tap(at)).await?;
        Ok(text_result(format!("Tapped ({}, {}).", at.x, at.y)))
    }

    #[tool(
        description = "Find a UI element by its visible label, accessibility identifier or value (exact match first, \
then case-insensitive substring) and tap its center. The easiest way to press buttons: e.g. text=\"Log In\". If it is not \
found, the error lists the labels that are on screen."
    )]
    async fn tap_element(
        &self,
        Parameters(args): Parameters<TapElementArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("tap_element", self.do_tap_element(args).await)
    }

    async fn do_tap_element(&self, args: TapElementArgs) -> Result<CallToolResult> {
        let text = non_empty("text", &args.text)?;
        let tree = bounded("ui_tree", OP_TIMEOUT, self.backend.ui_tree()).await?;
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
        if el.frame.width <= 0.0 || el.frame.height <= 0.0 {
            return Err(Error::NotFound(format!(
                "element '{text}' ({}) has an empty frame, so it cannot be tapped; it may be off screen",
                el.role
            )));
        }
        let at = el.frame.center();
        bounded("tap", OP_TIMEOUT, self.backend.tap(at)).await?;
        let name = el
            .label
            .as_deref()
            .or(el.identifier.as_deref())
            .or(el.value.as_deref())
            .unwrap_or(text);
        let mut msg = format!("Tapped {} \"{name}\" at ({}, {}).", el.role, at.x, at.y);
        if !el.enabled {
            msg.push_str(
                " Note: the element reports enabled=false, so the tap may have had no effect.",
            );
        }
        if !el.visible {
            msg.push_str(" Note: the element reports visible=false.");
        }
        Ok(text_result(msg))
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
        Ok(text_result(format!(
            "Swiped ({}, {}) -> ({}, {}) over {duration}s.",
            from.x, from.y, to.x, to.y
        )))
    }

    #[tool(
        description = "Type text into the currently focused text field. Tap the field first (with `tap_element` \
or `tap`) so it has keyboard focus."
    )]
    async fn type_text(
        &self,
        Parameters(args): Parameters<TypeTextArgs>,
    ) -> std::result::Result<CallToolResult, McpError> {
        finish("type_text", self.do_type_text(args).await)
    }

    async fn do_type_text(&self, args: TypeTextArgs) -> Result<CallToolResult> {
        if args.text.is_empty() {
            return Err(Error::Config("`text` must not be empty".into()));
        }
        bounded("type_text", OP_TIMEOUT, self.backend.type_text(&args.text)).await?;
        Ok(text_result(format!(
            "Typed {} characters.",
            args.text.chars().count()
        )))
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
        let name = non_empty("name", &args.name)?;
        bounded("press_button", OP_TIMEOUT, self.backend.press_button(name)).await?;
        Ok(text_result(format!("Pressed {name}.")))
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
