//! `macbox.toml` configuration. Every section is optional; defaults suit a sandbox
//! built from `docker/Dockerfile`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MacboxConfig {
    pub sdk: SdkConfig,
    pub sign: SignConfig,
    pub vphone: VphoneConfig,
    pub remote: RemoteConfig,
}

/// Where the Apple SDKs extracted from Xcode.xip live (see scripts/extract-sdk.sh).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SdkConfig {
    /// osxcross install dir (contains bin/<triple>-clang). Env: OSXCROSS_ROOT.
    pub osxcross_root: PathBuf,
    /// Minimum macOS deployment target for macOS builds.
    pub macos_deployment_target: String,
    /// Minimum iOS deployment target for iOS builds.
    pub ios_deployment_target: String,
}

impl Default for SdkConfig {
    fn default() -> Self {
        SdkConfig {
            osxcross_root: PathBuf::from("/opt/osxcross"),
            macos_deployment_target: "13.0".into(),
            ios_deployment_target: "17.0".into(),
        }
    }
}

/// Code signing / notarization via rcodesign.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SignConfig {
    /// PKCS#12 (.p12) signing certificate. If unset, ad-hoc signing is used.
    pub p12_file: Option<PathBuf>,
    /// Name of the env var holding the .p12 password (never store the password itself here).
    pub p12_password_env: Option<String>,
    /// App Store Connect API key JSON (from `rcodesign encode-app-store-connect-api-key`) for notarization.
    pub api_key_file: Option<PathBuf>,
    /// Entitlements plist to embed.
    pub entitlements: Option<PathBuf>,
}

/// How the host reaches the guest's vsock (vphoned listens on guest vsock port 1339).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VsockMode {
    /// Kernel vhost-vsock (`-device vhost-vsock-pci`); needs `/dev/vhost-vsock` on the host.
    /// Usually unavailable inside container sandboxes.
    Vhost,
    /// Firecracker-style hybrid vsock over a unix socket (`-device virtio-vsock-uds-pci`):
    /// connect to `<vsock_dir>/<cid>.sock`, send `CONNECT <port>\n`, read `OK <n>\n`.
    /// Needs vphone-linux's QEMU built from the `vsock-uds` branch. Works in sandboxes.
    Uds,
}

/// QEMU acceleration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accel {
    /// Use KVM when the host passes the vphone KVM capability checks, else TCG.
    Auto,
    /// Software emulation; works everywhere (x86_64 or arm64 hosts), slow.
    Tcg,
    /// arm64 Linux host with the patched linux-aurora-kvm kernel only
    /// (proven on Apple Silicon under Asahi; see docs/research/vphone-kvm.md).
    Kvm,
}

/// iOS-in-QEMU backend (vphone-linux). Field names mirror `run-vphone.sh` env vars
/// (see docs/research/vphone-linux.md).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VphoneConfig {
    /// vphone-linux checkout (contains run-vphone.sh and the built QEMU).
    pub vphone_dir: PathBuf,
    /// VM bundle dir (Disk.img, nvram.bin, ROMs, SEPStorage, config.plist, ecid).
    /// Never publish it: it contains Apple software.
    pub vm_dir: PathBuf,
    /// Guest RAM in MiB (`MEM`). vphone-linux defaults to 8 GiB; iOS 26 runs on 4 GiB devices.
    pub memory_mb: u32,
    /// Guest vCPUs (`SMP`). QEMU gets `maxcpus = cpus + 1` for the SEP.
    pub cpus: u32,
    pub accel: Accel,
    /// TCG translation-block cache size in MiB (`TB_SIZE`, default 2048). Lower to save RAM.
    pub tb_size_mb: u32,
    /// Enable the paravirtual GPU (`GFX=1`). Needs host Vulkan (lavapipe works headless).
    pub gfx: bool,
    /// Guest vsock CID (`CID`).
    pub cid: u32,
    pub vsock: VsockMode,
    /// Directory for UDS vsock sockets (`VSOCK_DIR`).
    pub vsock_dir: PathBuf,
    /// QMP unix socket (we pass `-qmp unix:<path>,server,nowait`). Used for screendump,
    /// input fallback and snapshots.
    pub qmp_socket: PathBuf,
    /// Name of a QEMU internal snapshot (`savevm`) to restore instead of cold booting.
    /// Requires a qcow2 root disk (Disk.qcow2 overlay).
    pub snapshot: Option<String>,
    /// Optional host port forwarded to WebDriverAgent (guest 8100) via user-mode networking.
    /// WDA must be built on macOS once; without it ui_tree/type_text fall back or are unsupported.
    pub wda_port: Option<u16>,
    /// Extra args appended to run-vphone.sh (forwarded verbatim to QEMU).
    pub extra_qemu_args: Vec<String>,
    /// Seconds to wait for vphoned `/v1/health` after boot/restore.
    pub boot_timeout_secs: u64,
}

impl Default for VphoneConfig {
    fn default() -> Self {
        VphoneConfig {
            vphone_dir: PathBuf::from("/opt/vphone-linux"),
            vm_dir: PathBuf::from("/var/lib/macbox/vphone/vm"),
            memory_mb: 4096,
            cpus: 4,
            accel: Accel::Auto,
            tb_size_mb: 1024,
            gfx: true,
            cid: 3,
            vsock: VsockMode::Uds,
            vsock_dir: PathBuf::from("/tmp/vphone-vsock"),
            qmp_socket: PathBuf::from("/tmp/macbox-qmp.sock"),
            snapshot: Some("macbox-ready".into()),
            wda_port: None,
            extra_qemu_args: Vec::new(),
            boot_timeout_secs: 1800,
        }
    }
}

/// A shared remote Mac reached over SSH.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RemoteConfig {
    /// `user@host` or an ~/.ssh/config alias. None disables the backend.
    pub host: Option<String>,
    pub port: u16,
    /// Private key for SSH (else ssh's defaults/agent).
    pub identity_file: Option<PathBuf>,
    /// Simulator UDID or device-type name (e.g. "iPhone 17"). None = first booted, else create.
    pub simulator: Option<String>,
    /// Remote working dir for uploaded artifacts.
    pub remote_dir: String,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        RemoteConfig {
            host: None,
            port: 22,
            identity_file: None,
            simulator: None,
            remote_dir: "/tmp/macbox".into(),
        }
    }
}

impl MacboxConfig {
    /// Parse from TOML text.
    pub fn from_toml(text: &str) -> Result<Self> {
        toml::from_str(text).map_err(|e| Error::Config(e.to_string()))
    }

    /// Load from an explicit path.
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::Config(format!("cannot read {}: {e}", path.display())))?;
        let mut cfg = Self::from_toml(&text)?;
        cfg.apply_env();
        Ok(cfg)
    }

    /// Search `./macbox.toml`, then `$MACBOX_CONFIG`, then `~/.config/macbox/macbox.toml`;
    /// fall back to defaults (plus env overrides) if none exist.
    pub fn discover() -> Result<Self> {
        let mut candidates = vec![PathBuf::from("macbox.toml")];
        if let Ok(p) = std::env::var("MACBOX_CONFIG") {
            candidates.insert(0, PathBuf::from(p));
        }
        if let Ok(home) = std::env::var("HOME") {
            candidates.push(Path::new(&home).join(".config/macbox/macbox.toml"));
        }
        for c in candidates {
            if c.is_file() {
                return Self::load(&c);
            }
        }
        let mut cfg = Self::default();
        cfg.apply_env();
        Ok(cfg)
    }

    /// Environment overrides for the settings most often changed per-sandbox.
    pub fn apply_env(&mut self) {
        if let Ok(v) = std::env::var("OSXCROSS_ROOT") {
            self.sdk.osxcross_root = v.into();
        }
        if let Ok(v) = std::env::var("MACBOX_REMOTE_HOST") {
            self.remote.host = Some(v);
        }
        if let Ok(v) = std::env::var("MACBOX_VPHONE_MEMORY_MB") {
            if let Ok(n) = v.parse() {
                self.vphone.memory_mb = n;
            }
        }
        if let Ok(v) = std::env::var("MACBOX_VPHONE_CPUS") {
            if let Ok(n) = v.parse() {
                self.vphone.cpus = n;
            }
        }
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("config always serializes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_roundtrip() {
        let cfg = MacboxConfig::default();
        let back = MacboxConfig::from_toml(&cfg.to_toml()).unwrap();
        assert_eq!(cfg, back);
        assert_eq!(cfg.vphone.memory_mb, 4096);
    }

    #[test]
    fn partial_and_unknown() {
        let cfg = MacboxConfig::from_toml("[remote]\nhost = \"me@mac\"\n").unwrap();
        assert_eq!(cfg.remote.host.as_deref(), Some("me@mac"));
        assert_eq!(cfg.remote.port, 22);
        assert!(MacboxConfig::from_toml("[vphone]\nbogus = 1\n").is_err());
    }

    #[test]
    fn load_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("macbox.toml");
        std::fs::write(&p, "[vphone]\ncpus = 2\n").unwrap();
        assert_eq!(MacboxConfig::load(&p).unwrap().vphone.cpus, 2);
    }
}
