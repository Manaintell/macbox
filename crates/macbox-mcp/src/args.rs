//! Tool argument types. Field doc comments become the JSON-schema descriptions that MCP
//! clients show to the model, so they are written for an AI agent.

use schemars::JsonSchema;
use serde::Deserialize;

/// Arguments of the `build` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct BuildArgs {
    /// Directory containing an Electron package.json (Electron app), xtool.yml (iOS app),
    /// Package.swift (macOS SwiftPM app) or Cargo.toml (macOS Rust app). Absolute, or relative
    /// to the server's working directory.
    pub project_dir: String,
    /// Optimized release build instead of debug. Default false.
    #[serde(default)]
    pub release: Option<bool>,
    /// iOS (xtool) projects only: produce an .ipa instead of an .app. Default false.
    #[serde(default)]
    pub ipa: Option<bool>,
    /// Expected platform: "ios", "macos" or "linux". If the project cannot build for it, the
    /// call fails instead of building the wrong thing. Electron projects build "linux" by
    /// default (runnable with the electron backend) and an unsigned macOS .app with "macos".
    #[serde(default)]
    pub platform: Option<String>,
    /// Force the project kind instead of auto-detecting: "xtool-ios", "swiftpm-macos",
    /// "cargo-macos" or "electron".
    #[serde(default)]
    pub kind: Option<String>,
    /// Code-sign the result with rcodesign. Default: true only when a signing certificate
    /// (sign.p12_file) is configured in macbox.toml.
    #[serde(default)]
    pub sign: Option<bool>,
}

/// Arguments of the `install` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct InstallArgs {
    /// Path to the .app bundle or .ipa (or, on the electron backend, the unpacked Linux build
    /// directory) to install, usually the `path` returned by `build`.
    pub path: String,
}

/// Arguments of the `launch` / `terminate` tools.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct BundleArgs {
    /// App bundle identifier, e.g. "com.example.MyApp" (returned by `build`/`install`).
    pub bundle_id: String,
}

/// Arguments of the `tap` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct TapArgs {
    /// X in device points (not screenshot pixels). Use a `center` from `ui_tree`.
    pub x: f64,
    /// Y in device points (not screenshot pixels). Use a `center` from `ui_tree`.
    pub y: f64,
}

/// Arguments of the `tap_element` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct TapElementArgs {
    /// Accessibility label, identifier or value of the element to tap (exact match first,
    /// then case-insensitive substring), e.g. "Log In". On backends with direct element
    /// actions also an exact target: `path:<path>` (from `ui_tree` raw=true), `id:…`, `label:…`.
    pub text: String,
}

/// Arguments of the `swipe` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct SwipeArgs {
    /// Start X in device points.
    pub from_x: f64,
    /// Start Y in device points.
    pub from_y: f64,
    /// End X in device points.
    pub to_x: f64,
    /// End Y in device points.
    pub to_y: f64,
    /// Gesture duration in seconds (default 0.3; longer = slower drag, shorter = fling).
    #[serde(default)]
    pub duration: Option<f64>,
}

/// Arguments of the `type_text` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct TypeTextArgs {
    /// Text to type. Without `element` it goes to the currently focused field (tap it first).
    pub text: String,
    /// Optional: the field to type into, by label / identifier / value / placeholder (matched
    /// like `tap_element`), or an exact target `path:<path>` (from `ui_tree` raw=true), `id:…`,
    /// `value:…`, `label:…` (those need direct element actions). On backends with direct element actions this replaces the field's
    /// contents (no focus, no action sent); elsewhere the field is tapped and the text typed.
    #[serde(default)]
    pub element: Option<String>,
}

/// Arguments of the `press_button` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct PressButtonArgs {
    /// Hardware button: "home", "power", "volume-up" or "volume-down".
    pub name: String,
}

/// Arguments of the `ui_tree` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct UiTreeArgs {
    /// Maximum depth to return (default 25). Deeper subtrees are replaced by a
    /// `truncated` count; raise it if what you need is cut off.
    #[serde(default)]
    pub max_depth: Option<u32>,
    /// Return the inspector's own tree per app (with a `path` per node, for `path:<path>`
    /// element targets) instead. Only on backends with direct element actions. Default false.
    #[serde(default)]
    pub raw: Option<bool>,
}

/// Arguments of the `logs` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct LogsArgs {
    /// Only lines from this process name (e.g. the app's executable name).
    #[serde(default)]
    pub process: Option<String>,
    /// Collection / look-back window in seconds (default 5, max 60).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Maximum lines to return, newest last (default 200, max 5000).
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Arguments of the `screenshot` tool. With no arguments the device's original image is
/// returned byte for byte (the historical behaviour).
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ScreenshotArgs {
    /// Downscale so the image is at most this many pixels wide (aspect ratio kept, never
    /// upscaled). The reply states how image pixels map to device points so taps stay correct.
    #[serde(default)]
    pub max_width: Option<u32>,
    /// Re-encode as JPEG with this quality (1-100). Much smaller than PNG for UI screens.
    #[serde(default)]
    pub quality: Option<u8>,
}

/// Arguments of the `observe` tool (also the optional `observe` field of `act`).
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ObserveArgs {
    /// Include a screenshot (default true).
    #[serde(default)]
    pub include_screenshot: Option<bool>,
    /// Include the compact UI tree (default true).
    #[serde(default)]
    pub include_tree: Option<bool>,
    /// List only interactive elements (buttons, text fields, cells, switches, links, tabs, ...)
    /// as a flat list. Usually all you need to decide the next action. Default false.
    #[serde(default)]
    pub only_interactive: Option<bool>,
    /// Maximum tree depth (default 25); deeper subtrees are summarized as `+N`.
    #[serde(default)]
    pub max_depth: Option<u32>,
    /// Maximum tree lines to return (default 300); the rest are counted, not shown.
    #[serde(default)]
    pub max_nodes: Option<u32>,
    /// Screenshot width in pixels. Default: the screen width in device points, so one image
    /// pixel = one device point and positions read off the image can be passed to `tap`
    /// directly. 0 = the device's full resolution.
    #[serde(default)]
    pub max_width: Option<u32>,
    /// Screenshot JPEG quality 1-100 (default 80). Ignored when image_format is "png".
    #[serde(default)]
    pub quality: Option<u8>,
    /// "auto" (default: PNG or JPEG, whichever is smaller), "jpeg" or "png" (lossless).
    #[serde(default)]
    pub image_format: Option<String>,
    /// A `state` token from an earlier `observe` / `act` result, or "last" for the most
    /// recent one this server returned. Parts that have not changed since then are omitted
    /// (the reply says "unchanged"), so polling a static screen costs almost nothing.
    #[serde(default)]
    pub since: Option<String>,
}

/// Arguments of the `wait_for` tool and the `wait_for_element` step of `act`.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct WaitForArgs {
    /// Label, identifier or value to wait for (same matching as `tap_element`).
    pub text: String,
    /// Give up after this many milliseconds (default 10000, max 120000).
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// Wait until the element is gone instead of until it appears. Default false.
    #[serde(default)]
    pub gone: Option<bool>,
}

/// Arguments of the `wait` step of `act`.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct WaitArgs {
    /// Milliseconds to sleep (max 60000). Prefer `wait_for_element`, which returns as soon
    /// as the screen is ready.
    pub ms: u64,
}

/// One step of an `act` batch. Exactly one key per step, e.g. `{"tap_element": {"text": "Log In"}}`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActStep {
    /// Tap at device points: {"tap": {"x": 195, "y": 420}}.
    Tap(TapArgs),
    /// Tap the element with this label / identifier / value: {"tap_element": {"text": "Log In"}}.
    TapElement(TapElementArgs),
    /// Swipe in device points: {"swipe": {"from_x": 200, "from_y": 700, "to_x": 200, "to_y": 200}}.
    Swipe(SwipeArgs),
    /// Type into the focused field: {"type": {"text": "hello"}}, or into a named field:
    /// {"type": {"text": "hello", "element": "Email"}}.
    Type(TypeTextArgs),
    /// Press a hardware button: {"button": {"name": "home"}}.
    Button(PressButtonArgs),
    /// Sleep: {"wait": {"ms": 500}}.
    Wait(WaitArgs),
    /// Poll until an element appears (or with gone=true disappears):
    /// {"wait_for_element": {"text": "Welcome", "timeout_ms": 5000}}.
    WaitForElement(WaitForArgs),
    /// Launch an app: {"launch": {"bundle_id": "com.example.MyApp"}}.
    Launch(BundleArgs),
    /// Terminate an app: {"terminate": {"bundle_id": "com.example.MyApp"}}.
    Terminate(BundleArgs),
}

/// Arguments of the `act` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ActArgs {
    /// Steps to run in order (max 50). Execution stops at the first failing step.
    pub steps: Vec<ActStep>,
    /// When set, observe the screen after the steps (also after a failure) and include the
    /// result, e.g. {"only_interactive": true}. Same options as the `observe` tool.
    #[serde(default)]
    pub observe: Option<ObserveArgs>,
}
