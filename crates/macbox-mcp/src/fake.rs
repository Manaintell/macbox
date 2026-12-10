//! In-memory [`DeviceBackend`] used by the tests.

use std::sync::Mutex;

use async_trait::async_trait;
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, LogLine, LogQuery, Platform, Point, Rect,
    Result, Screenshot, Swipe, UiNode,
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
}

#[derive(Debug, Default)]
pub struct FakeBackend {
    pub calls: Mutex<Vec<Call>>,
    /// When set, every operation fails with `Error::Protocol(<msg>)`.
    pub fail: Option<String>,
    pub tree: UiNode,
    pub logs: Vec<LogLine>,
    pub shot: Option<Screenshot>,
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

    fn record(&self, c: Call) -> Result<()> {
        if let Ok(mut v) = self.calls.lock() {
            v.push(c);
        }
        match &self.fail {
            Some(m) => Err(Error::protocol(m.clone())),
            None => Ok(()),
        }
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
        Ok(self.tree.clone())
    }
    async fn logs(&self, query: &LogQuery) -> Result<Vec<LogLine>> {
        self.record(Call::Logs(query.clone()))?;
        Ok(self.logs.clone())
    }
    async fn shutdown(&self) -> Result<()> {
        self.record(Call::Shutdown)
    }
}
