use async_trait::async_trait;

use crate::element::ElementActions;
use crate::{Artifact, BackendStatus, LogLine, LogQuery, Point, Result, Screenshot, Swipe, UiNode};

/// A place where Apple apps actually run and can be observed/controlled by an agent.
///
/// Implementations:
/// - `macbox-vphone`: iOS guest under QEMU (vphone-linux) inside a Linux sandbox, driven via WebDriverAgent.
/// - `macbox-remote`: a shared remote Mac over SSH (iOS Simulator via `xcrun simctl`, or macOS apps).
///
/// All coordinates are in device points (not pixels), matching WebDriverAgent / simctl conventions.
#[async_trait]
pub trait DeviceBackend: Send + Sync {
    /// Short stable identifier, e.g. "vphone" or "remote-sim".
    fn name(&self) -> &str;

    /// Bring the device up (boot, or restore from snapshot). Idempotent.
    async fn boot(&self) -> Result<()>;

    /// Report readiness without changing state.
    async fn status(&self) -> Result<BackendStatus>;

    /// Install an app bundle / ipa on the device.
    async fn install(&self, artifact: &Artifact) -> Result<()>;

    /// Launch an installed app by bundle id.
    async fn launch(&self, bundle_id: &str) -> Result<()>;

    /// Terminate a running app by bundle id.
    async fn terminate(&self, bundle_id: &str) -> Result<()>;

    async fn screenshot(&self) -> Result<Screenshot>;

    async fn tap(&self, at: Point) -> Result<()>;

    async fn swipe(&self, swipe: Swipe) -> Result<()>;

    /// Type text into the currently focused element.
    async fn type_text(&self, text: &str) -> Result<()>;

    /// Press a hardware button: "home", "power", "volume-up", "volume-down".
    async fn press_button(&self, button: &str) -> Result<()>;

    /// The current accessibility hierarchy of the foreground app.
    async fn ui_tree(&self) -> Result<UiNode>;

    /// Log lines per [`LogQuery`], newest last, at most `query.limit`.
    async fn logs(&self, query: &LogQuery) -> Result<Vec<LogLine>>;

    /// Shut the device down (or suspend it). Idempotent.
    async fn shutdown(&self) -> Result<()>;

    /// Optional capability: direct element actions (press a control, set a field's text by
    /// name, no pointer or key events). `None` (the default) means the backend only has pixel
    /// input; callers then tap the element's centre and type. Backends that implement
    /// [`ElementActions`] return `Some(self)` when the capability is usable right now.
    fn element_actions(&self) -> Option<&dyn ElementActions> {
        None
    }
}
