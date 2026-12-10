//! In-memory [`DeviceBackend`] used by the tests.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use async_trait::async_trait;
use macbox_core::{
    ActionPath, Artifact, BackendStatus, DeviceBackend, ElementActions, ElementHit, ElementTarget,
    Error, LogLine, LogQuery, Platform, Point, Rect, Result, Screenshot, Swipe, UiNode,
};

/// A 1x1-ish PNG header (signature + IHDR) declaring 1170x2532.
pub fn png_bytes() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&1170u32.to_be_bytes());
    png.extend_from_slice(&2532u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png
}

/// Recorded call on the fake.
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    Boot,
    Status,
    Install(Artifact),
    Launch(String),
    Terminate(String),
    Screenshot,
    Tap(Point),
    Swipe(Swipe),
    Type(String),
    Button(String),
    UiTree,
    Logs(LogQuery),
    Shutdown,
    Press(ElementTarget),
    SetText(ElementTarget, String),
}

impl Call {
    /// Short name of the operation, as used by [`FakeBackend::fail_kind`].
    pub fn kind(&self) -> &'static str {
        match self {
            Call::Boot => "boot",
            Call::Status => "status",
            Call::Install(_) => "install",
            Call::Launch(_) => "launch",
            Call::Terminate(_) => "terminate",
            Call::Screenshot => "screenshot",
            Call::Tap(_) => "tap",
            Call::Swipe(_) => "swipe",
            Call::Type(_) => "type",
            Call::Button(_) => "button",
            Call::UiTree => "ui_tree",
            Call::Logs(_) => "logs",
            Call::Shutdown => "shutdown",
            Call::Press(_) => "press",
            Call::SetText(..) => "set_text",
        }
    }
}

/// How an injected failure fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailMode {
    Protocol,
    Unsupported,
    NotFound,
    Timeout,
}

#[derive(Debug, Default)]
pub struct FakeBackend {
    pub calls: Mutex<Vec<Call>>,
    /// When set, every operation fails with `Error::Protocol(<msg>)`.
    pub fail: Option<String>,
    pub tree: UiNode,
    pub logs: Vec<LogLine>,
    pub shot: Option<Screenshot>,
    /// Scripted UI trees: each `ui_tree` call takes the front one; the last one repeats.
    /// Empty = always `tree`.
    pub trees: Mutex<VecDeque<UiNode>>,
    /// Only calls of this [`Call::kind`] fail.
    pub fail_kind: Option<(&'static str, FailMode)>,
    /// The first N `ui_tree` calls fail with a protocol error (transient failures).
    pub ui_tree_flakes: AtomicUsize,
    /// Offer [`ElementActions`] through `element_actions()`.
    pub element_actions: bool,
}

impl FakeBackend {
    pub fn new() -> Self {
        let button = |label: &str, y: f64| UiNode {
            role: "Button".into(),
            label: Some(label.into()),
            frame: Rect {
                x: 20.0,
                y,
                width: 100.0,
                height: 40.0,
            },
            enabled: true,
            visible: true,
            ..Default::default()
        };
        let tree = UiNode {
            role: "Application".into(),
            label: Some("Demo".into()),
            frame: Rect {
                x: 0.0,
                y: 0.0,
                width: 390.0,
                height: 844.0,
            },
            enabled: true,
            visible: true,
            children: vec![button("Log In", 100.0), button("Sign Up", 200.0)],
            ..Default::default()
        };
        FakeBackend {
            tree,
            ..Default::default()
        }
    }

    pub fn failing(msg: &str) -> Self {
        FakeBackend {
            fail: Some(msg.into()),
            ..Self::new()
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// Fail only operations of `kind`.
    pub fn failing_kind(kind: &'static str, mode: FailMode) -> Self {
        FakeBackend {
            fail_kind: Some((kind, mode)),
            ..Self::new()
        }
    }

    /// With direct element actions (`press_element`, `set_text`).
    pub fn with_element_actions(mut self) -> Self {
        self.element_actions = true;
        self
    }

    /// Serve these trees in order from `ui_tree` (the last one repeats).
    pub fn with_trees(trees: Vec<UiNode>) -> Self {
        FakeBackend {
            trees: Mutex::new(trees.into()),
            ..Self::new()
        }
    }

    fn record(&self, c: Call) -> Result<()> {
        let kind = c.kind();
        if let Ok(mut v) = self.calls.lock() {
            v.push(c);
        }
        if let Some(m) = &self.fail {
            return Err(Error::protocol(m.clone()));
        }
        match self.fail_kind {
            Some((k, FailMode::Protocol)) if k == kind => {
                Err(Error::protocol(format!("injected {kind} failure")))
            }
            Some((k, FailMode::Unsupported)) if k == kind => Err(Error::unsupported(
                "fake",
                format!("{kind} is not supported"),
            )),
            Some((k, FailMode::NotFound)) if k == kind => {
                Err(Error::NotFound(format!("injected {kind} miss")))
            }
            Some((k, FailMode::Timeout)) if k == kind => Err(Error::Timeout(
                std::time::Duration::from_secs(1),
                format!("injected {kind} timeout"),
            )),
            _ => Ok(()),
        }
    }

    fn next_tree(&self) -> Result<UiNode> {
        if self
            .ui_tree_flakes
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(Error::protocol("transient ui_tree failure"));
        }
        let mut q = self.trees.lock().expect("trees lock");
        Ok(match q.len() {
            0 => self.tree.clone(),
            1 => q[0].clone(),
            _ => q.pop_front().expect("non-empty"),
        })
    }
}

#[async_trait]
impl DeviceBackend for FakeBackend {
    fn name(&self) -> &str {
        "fake"
    }
    async fn boot(&self) -> Result<()> {
        self.record(Call::Boot)
    }
    async fn status(&self) -> Result<BackendStatus> {
        self.record(Call::Status)?;
        Ok(BackendStatus {
            backend: "fake".into(),
            platform: Platform::Ios,
            ready: true,
            detail: "ok".into(),
        })
    }
    async fn install(&self, artifact: &Artifact) -> Result<()> {
        self.record(Call::Install(artifact.clone()))
    }
    async fn launch(&self, bundle_id: &str) -> Result<()> {
        self.record(Call::Launch(bundle_id.into()))
    }
    async fn terminate(&self, bundle_id: &str) -> Result<()> {
        self.record(Call::Terminate(bundle_id.into()))
    }
    async fn screenshot(&self) -> Result<Screenshot> {
        self.record(Call::Screenshot)?;
        Ok(self
            .shot
            .clone()
            .unwrap_or_else(|| Screenshot::from_bytes(png_bytes())))
    }
    async fn tap(&self, at: Point) -> Result<()> {
        self.record(Call::Tap(at))
    }
    async fn swipe(&self, swipe: Swipe) -> Result<()> {
        self.record(Call::Swipe(swipe))
    }
    async fn type_text(&self, text: &str) -> Result<()> {
        self.record(Call::Type(text.into()))
    }
    async fn press_button(&self, button: &str) -> Result<()> {
        self.record(Call::Button(button.into()))
    }
    async fn ui_tree(&self) -> Result<UiNode> {
        self.record(Call::UiTree)?;
        self.next_tree()
    }
    async fn logs(&self, query: &LogQuery) -> Result<Vec<LogLine>> {
        self.record(Call::Logs(query.clone()))?;
        Ok(self.logs.clone())
    }
    async fn shutdown(&self) -> Result<()> {
        self.record(Call::Shutdown)
    }
    fn element_actions(&self) -> Option<&dyn ElementActions> {
        if self.element_actions {
            Some(self)
        } else {
            None
        }
    }
}

#[async_trait]
impl ElementActions for FakeBackend {
    fn inspector_enabled(&self) -> bool {
        self.element_actions
    }
    async fn press_element(&self, target: &ElementTarget) -> Result<ElementHit> {
        self.record(Call::Press(target.clone()))?;
        Ok(ElementHit {
            bundle_id: "dev.fake".into(),
            role: target.role.clone().unwrap_or_else(|| "Button".into()),
            frame: Rect {
                x: 1.0,
                y: 2.0,
                width: 3.0,
                height: 4.0,
            },
            via: ActionPath::Inspector,
        })
    }
    async fn inspector_raw_tree(&self) -> Result<Vec<(String, serde_json::Value)>> {
        Ok(vec![(
            "dev.fake".into(),
            serde_json::json!({"role": "Application", "path": "", "children": [
                {"role": "TextField", "path": "0/0/2"}]}),
        )])
    }
    async fn set_text(&self, target: &ElementTarget, text: &str) -> Result<ElementHit> {
        self.record(Call::SetText(target.clone(), text.into()))?;
        Ok(ElementHit {
            bundle_id: "dev.fake".into(),
            role: target.role.clone().unwrap_or_else(|| "TextField".into()),
            frame: Rect {
                x: 1.0,
                y: 2.0,
                width: 3.0,
                height: 4.0,
            },
            via: ActionPath::Inspector,
        })
    }
}
