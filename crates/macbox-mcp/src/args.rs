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
    /// then case-insensitive substring), e.g. "Log In".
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
    /// Text to type into the currently focused field. Tap the field first.
    pub text: String,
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
