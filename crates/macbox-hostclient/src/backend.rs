//! [`MacHostBackend`]: a `DeviceBackend` for one iOS Simulator device on a macbox-host,
//! using its `/v1/simulator/*` (simctl) and `/v1/ui/*` (Accessibility / CGEvent) routes.
//!
//! Coordinates: `DeviceBackend` speaks device points. Taps are sent with
//! `space: "device"` (the host maps them into the on-screen device rect), and `ui_tree`
//! frames, which the host reports in global screen points, are mapped back into device
//! points through `POST /v1/ui/device-frame`. Without `device_size` both mappings are
//! 1:1, which assumes Simulator's "Point Accurate" zoom; the host documents that
//! assumption as unverified (no Xcode on its build machine).

use async_trait::async_trait;
use macbox_core::{
    Artifact, BackendStatus, DeviceBackend, Error, LogLine, LogQuery, Platform, Point, Result,
    Screenshot, Swipe, UiNode,
};
use tokio::sync::Mutex;

use crate::client::{screen_to_device, HostClient};
use crate::types::{LaunchOptions, Size, TapRequest, UiTarget};

pub struct MacHostBackend {
    client: HostClient,
    udid: String,
    window_title: Option<String>,
    device_size: Option<Size>,
    /// Workspace used to stage local `.app` bundles for `install` (created lazily).
    install_ws: Mutex<Option<String>>,
}

impl std::fmt::Debug for MacHostBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacHostBackend")
            .field("client", &self.client)
            .field("udid", &self.udid)
            .finish()
    }
}

impl MacHostBackend {
    /// `udid` is a simulator device UUID (or `booted` for the single booted device).
    pub fn new(client: HostClient, udid: impl Into<String>) -> Self {
        MacHostBackend {
            client,
            udid: udid.into(),
            window_title: None,
            device_size: None,
            install_ws: Mutex::new(None),
        }
    }

    /// Picks the Simulator window by (case-insensitive substring of) its title, e.g. the
    /// device name, when several devices are open.
    pub fn with_window_title(mut self, title: impl Into<String>) -> Self {
        self.window_title = Some(title.into());
        self
    }

    /// The device screen size in points (e.g. 393x852), used to scale between screen and
    /// device points when the Simulator window is zoomed.
    pub fn with_device_size(mut self, width: f64, height: f64) -> Self {
        self.device_size = Some(Size { width, height });
        self
    }

    pub fn client(&self) -> &HostClient {
        &self.client
    }

    pub fn udid(&self) -> &str {
        &self.udid
    }

    fn target(&self) -> UiTarget {
        UiTarget::Simulator {
            window_title: self.window_title.clone(),
        }
    }

    /// Installs an `.app` that is already on the host (e.g. the `app_path` of a
    /// simulator `build` job's artifact).
    pub async fn install_host_path(&self, host_app_path: &str) -> Result<()> {
        Ok(self.client.install_app(&self.udid, host_app_path).await?)
    }

    async fn staging_workspace(&self) -> Result<crate::types::WorkspaceRecord> {
        let mut g = self.install_ws.lock().await;
        if let Some(id) = g.as_ref() {
            match self.client.get_workspace(id).await {
                Ok(w) => return Ok(w),
                Err(e) if e.status() == Some(404) => {}
                Err(e) => return Err(e.into()),
            }
        }
        let w = self.client.create_workspace(Some("macbox-install")).await?;
        *g = Some(w.id.clone());
        Ok(w)
    }
}

#[async_trait]
impl DeviceBackend for MacHostBackend {
    fn name(&self) -> &str {
        "mac-host"
    }

    async fn boot(&self) -> Result<()> {
        Ok(self.client.boot_device(&self.udid).await?)
    }

    async fn status(&self) -> Result<BackendStatus> {
        let info = self.client.info().await?;
        if !info.simulator.simctl_available {
            return Ok(BackendStatus {
                backend: self.name().into(),
                platform: Platform::Ios,
                ready: false,
                detail: format!(
                    "{}: simctl unavailable (full Xcode not selected on the host)",
                    self.client.base_url()
                ),
            });
        }
        let devices = self.client.list_devices().await?;
        let dev = if self.udid == "booted" {
            devices.iter().find(|d| d.state == "Booted")
        } else {
            devices
                .iter()
                .find(|d| d.udid.eq_ignore_ascii_case(&self.udid))
        };
        Ok(match dev {
            Some(d) => BackendStatus {
                backend: self.name().into(),
                platform: Platform::Ios,
                ready: d.state == "Booted",
                detail: format!(
                    "{} ({}) {}: {}",
                    d.name,
                    d.os_version.as_deref().unwrap_or(&d.runtime),
                    d.udid,
                    d.state
                ),
            },
            None => BackendStatus {
                backend: self.name().into(),
                platform: Platform::Ios,
                ready: false,
                detail: format!(
                    "device {} not found on {}",
                    self.udid,
                    self.client.base_url()
                ),
            },
        })
    }

    /// `artifact.path` is a **local** simulator `.app` directory: it is uploaded into a
    /// staging workspace on the host and installed from there. `.ipa` files are device
    /// builds and cannot be installed on a simulator.
    async fn install(&self, artifact: &Artifact) -> Result<()> {
        let p = &artifact.path;
        let is_app = p.extension().map(|e| e == "app").unwrap_or(false);
        if !is_app || !p.is_dir() {
            return Err(Error::Config(format!(
                "{}: MacHostBackend installs local simulator .app directories (use install_host_path for apps already on the host)",
                p.display()
            )));
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::Config("non-UTF-8 app name".into()))?;
        let ws = self.staging_workspace().await?;
        let (root, prefix) = (p.clone(), name.to_string());
        let files = tokio::task::spawn_blocking(move || crate::sync::collect(&root, &prefix, &[]))
            .await
            .map_err(|e| Error::Protocol(e.to_string()))??;
        let info = self.client.info().await?;
        let max = info
            .workspaces
            .map(|w| w.max_upload_bytes)
            .unwrap_or(64 << 20);
        crate::release::sync_files(&self.client, &ws.id, &files, false, max).await?;
        let host_path = format!("{}/{}", ws.src_path.trim_end_matches('/'), name);
        Ok(self.client.install_app(&self.udid, &host_path).await?)
    }

    async fn launch(&self, bundle_id: &str) -> Result<()> {
        self.client
            .launch_app(&self.udid, bundle_id, &LaunchOptions::default())
            .await?;
        Ok(())
    }

    async fn terminate(&self, bundle_id: &str) -> Result<()> {
        Ok(self.client.terminate_app(&self.udid, bundle_id).await?)
    }

    async fn screenshot(&self) -> Result<Screenshot> {
        Ok(Screenshot::from_bytes(
            self.client.device_screenshot(&self.udid).await?,
        ))
    }

    async fn tap(&self, at: Point) -> Result<()> {
        let req = TapRequest {
            target: self.target(),
            x: at.x,
            y: at.y,
            space: Some("device".into()),
            screen_frame: None,
            device_size: self.device_size,
            click_count: None,
        };
        self.client.ui_tap(&req).await?;
        Ok(())
    }

    async fn swipe(&self, _swipe: Swipe) -> Result<()> {
        Err(Error::unsupported(
            self.name(),
            "swipe (macbox-host has no drag route)",
        ))
    }

    /// Types into the focused element. Reaches the iOS device only when Simulator's
    /// I/O > Keyboard > Connect Hardware Keyboard is on (API.md).
    async fn type_text(&self, text: &str) -> Result<()> {
        Ok(self.client.ui_type(&self.target(), text).await?)
    }

    /// `home` sends Cmd+Shift+H and `lock`/`power` Cmd+L, Simulator's Device-menu
    /// shortcuts (not verified on this machine: no Simulator). Volume buttons have no
    /// key equivalent on the host's key list.
    async fn press_button(&self, button: &str) -> Result<()> {
        let (key, mods): (&str, &[&str]) = match button {
            "home" => ("h", &["cmd", "shift"]),
            "lock" | "power" => ("l", &["cmd"]),
            other => {
                return Err(Error::unsupported(
                    self.name(),
                    format!("press_button({other})"),
                ))
            }
        };
        Ok(self.client.ui_key(&self.target(), key, mods).await?)
    }

    /// The Simulator window's Accessibility tree with frames mapped to device points.
    /// If the device rect cannot be located (`422 device_frame_unknown`) the frames stay
    /// in screen points and a warning is logged.
    async fn ui_tree(&self) -> Result<UiNode> {
        let t = self.target();
        let mut tree = self.client.ui_tree(&t, None, None).await?.root;
        match self.client.ui_device_frame(&t).await {
            Ok(frame) => screen_to_device(&mut tree, frame, self.device_size),
            Err(e) => {
                tracing::warn!(error = %e, "device frame unknown; ui_tree frames are in screen points")
            }
        }
        Ok(tree)
    }

    async fn logs(&self, _query: &LogQuery) -> Result<Vec<LogLine>> {
        Err(Error::unsupported(
            self.name(),
            "logs (macbox-host has no log route for simulators)",
        ))
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(self.client.shutdown_device(&self.udid).await?)
    }
}
