//! Wire types for hosts/macbox-host/API.md. Keys are snake_case; optional fields are left
//! out when unset; unknown response fields are ignored (the host may add fields in v1).

use std::collections::BTreeMap;

use macbox_core::{Rect, UiNode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostInfo {
    pub api_version: String,
    pub host_version: String,
    pub os_version: String,
    pub arch: String,
    #[serde(default)]
    pub hardware_model: Option<String>,
    pub cpu_count: u32,
    pub physical_memory_bytes: u64,
    pub uptime_seconds: u64,
    pub virtualization: VirtualizationInfo,
    pub simulator: SimulatorInfo,
    pub permissions: PermissionsInfo,
    /// Absent on hosts without workspace support.
    #[serde(default)]
    pub workspaces: Option<WorkspacesInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualizationInfo {
    pub supported: bool,
    pub max_vms: u32,
    pub active_vms: u32,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulatorInfo {
    pub simctl_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionsInfo {
    pub accessibility_trusted: bool,
    pub screen_recording_granted: bool,
    #[serde(default)]
    pub hints: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspacesInfo {
    pub enabled: bool,
    pub xcodebuild_available: bool,
    pub max_upload_bytes: u64,
    pub max_concurrent_builds: u32,
}

// ---------------------------------------------------------------- images

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageRecord {
    pub id: String,
    pub name: String,
    pub bundle_path: String,
    /// `installing`, `ready` or `failed`.
    pub status: String,
    pub created_at: String,
    #[serde(default)]
    pub os_build: Option<String>,
    #[serde(default)]
    pub os_version: Option<String>,
    #[serde(default)]
    pub disk_size_bytes: Option<u64>,
    #[serde(default)]
    pub default_cpu_count: Option<u32>,
    #[serde(default)]
    pub default_memory_bytes: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub managed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterImage {
    pub name: String,
    /// Absolute path of an existing bundle on the host.
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_cpu_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_memory_bytes: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallImage {
    pub name: String,
    /// Absolute path of a local IPSW on the host (the host never downloads).
    pub ipsw_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreImageInfo {
    pub url: String,
    pub build_version: String,
    pub os_version: String,
    pub supported_on_host: bool,
}

// ---------------------------------------------------------------- jobs

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    /// `install_image` or `build`.
    pub kind: String,
    /// `queued`, `running`, `succeeded` or `failed`.
    pub status: String,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub image_id: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub artifacts: Option<Vec<String>>,
    #[serde(default)]
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl JobRecord {
    pub fn is_finished(&self) -> bool {
        self.status == "succeeded" || self.status == "failed"
    }
}

/// One page of a build job's log (`GET /v1/jobs/:id/log`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogChunk {
    pub data: Vec<u8>,
    pub offset: u64,
    pub next_offset: u64,
    pub size: u64,
    pub job_status: String,
}

impl LogChunk {
    /// True once the job has finished and this read returned no new bytes.
    pub fn is_complete(&self) -> bool {
        self.data.is_empty() && (self.job_status == "succeeded" || self.job_status == "failed")
    }
}

// ---------------------------------------------------------------- sessions

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplaySpec {
    pub width_pixels: u32,
    pub height_pixels: u32,
    pub pixels_per_inch: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub image_id: String,
    pub bundle_path: String,
    /// See API.md "Session states".
    pub state: String,
    pub cpu_count: u32,
    pub memory_bytes: u64,
    pub display: DisplaySpec,
    pub mac_address: String,
    pub has_saved_state: bool,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateSession {
    pub image_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<DisplaySpec>,
}

// ---------------------------------------------------------------- simulator

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimDevice {
    pub udid: String,
    pub name: String,
    /// e.g. `Booted`, `Shutdown`.
    pub state: String,
    pub runtime: String,
    #[serde(default)]
    pub os_version: Option<String>,
    #[serde(default = "yes")]
    pub is_available: bool,
    #[serde(default)]
    pub device_type: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchOptions {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub terminate_existing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchResult {
    pub bundle_id: String,
    #[serde(default)]
    pub pid: Option<i64>,
}

// ---------------------------------------------------------------- UI automation

/// The `target` of every UI request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiTarget {
    /// The running Simulator.app; `window_title` (case-insensitive substring) picks a window.
    Simulator {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_title: Option<String>,
    },
    /// A macOS app by bundle id **or** pid (exactly one).
    App {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundle_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pid: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_title: Option<String>,
    },
}

impl UiTarget {
    pub fn simulator() -> Self {
        UiTarget::Simulator { window_title: None }
    }
    pub fn app(bundle_id: impl Into<String>) -> Self {
        UiTarget::App {
            bundle_id: Some(bundle_id.into()),
            pid: None,
            window_title: None,
        }
    }
    pub fn pid(pid: i64) -> Self {
        UiTarget::App {
            bundle_id: None,
            pid: Some(pid),
            window_title: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetInfo {
    pub pid: i64,
    #[serde(default)]
    pub bundle_id: Option<String>,
    #[serde(default)]
    pub app_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiTreeResponse {
    pub target: TargetInfo,
    pub root: UiNode,
    pub node_count: u64,
    pub truncated: bool,
}

/// `POST /v1/ui/query`: at least one of role / name / identifier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiQuery {
    pub target: UiTarget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    /// `exact` (default) or `contains`.
    #[serde(rename = "match", skip_serializing_if = "Option::is_none")]
    pub match_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_nodes: Option<u32>,
}

impl UiQuery {
    pub fn new(target: UiTarget) -> Self {
        UiQuery {
            target,
            role: None,
            name: None,
            identifier: None,
            match_mode: None,
            enabled_only: None,
            visible_only: None,
            limit: None,
            max_depth: None,
            max_nodes: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiMatch {
    /// Element ref, e.g. `4242:0.3.1:Button@1c9a07f2`.
    #[serde(rename = "ref")]
    pub element_ref: String,
    #[serde(default)]
    pub subrole: Option<String>,
    pub node: UiNode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiQueryResponse {
    pub target: TargetInfo,
    pub truncated: bool,
    pub matches: Vec<UiMatch>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActResponse {
    /// `ax_action` or `click_fallback`.
    pub performed: String,
    pub action: String,
    pub node: UiNode,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// `POST /v1/ui/tap`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TapRequest {
    pub target: UiTarget,
    pub x: f64,
    pub y: f64,
    /// `screen` (default), `window`, or `device` (simulator only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_frame: Option<Rect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_size: Option<Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub click_count: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenPoint {
    pub screen_x: f64,
    pub screen_y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub window_id: u64,
    pub pid: i64,
    #[serde(default)]
    pub title: Option<String>,
    pub frame: Rect,
    pub layer: i64,
    pub on_screen: bool,
}

/// `POST /v1/ui/screenshot`: PNG plus the window it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowScreenshot {
    pub png: Vec<u8>,
    pub window_id: Option<u64>,
    /// Window frame in screen points (`X-Macbox-Window-Frame`).
    pub frame: Option<Rect>,
}

// ---------------------------------------------------------------- workspaces & builds

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// Absolute path of the uploaded sources on the host.
    pub src_path: String,
    /// `idle` or `building`.
    pub state: String,
    #[serde(default)]
    pub last_job_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestRequest {
    pub files: Vec<ManifestEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete_stale: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestResponse {
    pub missing: Vec<String>,
    pub stale: Vec<String>,
    pub deleted: u64,
    pub unchanged: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadResult {
    pub files_written: u64,
    pub directories_created: u64,
    pub bytes_written: u64,
}

/// App Store Connect API key **already on the host** (never uploaded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthenticationKey {
    pub path: String,
    pub key_id: String,
    pub issuer_id: String,
}

/// `POST /v1/workspaces/:id/build`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildRequest {
    /// `archive` (default) or `build`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    pub scheme: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configuration: Option<String>,
    /// `ios` or `macos`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simulator: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export_method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    /// `automatic` or `manual`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signing_style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_provisioning_updates: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication_key: Option<AuthenticationKey>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty", default)]
    pub provisioning_profiles: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty", default)]
    pub build_settings: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_symbols: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRecord {
    pub name: String,
    pub size_bytes: u64,
    /// `ipa`, `pkg`, `dmg`, `zip` or `app_zip`.
    pub kind: String,
    pub sha256: String,
    pub job_id: String,
    pub host_path: String,
    /// For `app_zip`: the unzipped `.app` on the host (usable as simulator `app_path`).
    #[serde(default)]
    pub app_path: Option<String>,
}

/// One range of an artifact (`GET /v1/workspaces/:id/artifacts/:name`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactChunk {
    pub data: Vec<u8>,
    pub offset: u64,
    pub total_size: u64,
    pub sha256: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_wire_format() {
        assert_eq!(
            serde_json::to_string(&UiTarget::simulator()).unwrap(),
            r#"{"kind":"simulator"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiTarget::app("com.apple.TextEdit")).unwrap(),
            r#"{"kind":"app","bundle_id":"com.apple.TextEdit"}"#
        );
        assert_eq!(
            serde_json::to_string(&UiTarget::pid(42)).unwrap(),
            r#"{"kind":"app","pid":42}"#
        );
    }

    #[test]
    fn build_request_omits_unset_fields() {
        let b = BuildRequest {
            scheme: "App".into(),
            project: Some("App.xcodeproj".into()),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&b).unwrap(),
            r#"{"project":"App.xcodeproj","scheme":"App"}"#
        );
    }

    #[test]
    fn decodes_api_md_examples_ignoring_unknown_fields() {
        let j = r#"{"id":"job_1","kind":"install_image","status":"running","progress":0.42,
            "image_id":"img_1","created_at":"t","updated_at":"t","future_field":1}"#;
        let job: JobRecord = serde_json::from_str(j).unwrap();
        assert!(!job.is_finished());
        let q = r#"{"target":{"pid":1},"truncated":false,"matches":[{"ref":"1:0.2:Button","subrole":"AXCloseButton",
            "node":{"role":"Button","frame":{"x":1,"y":2,"width":3,"height":4},"enabled":true,"visible":true}}]}"#;
        let r: UiQueryResponse = serde_json::from_str(q).unwrap();
        assert_eq!(r.matches[0].element_ref, "1:0.2:Button");
    }
}
