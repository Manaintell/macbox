//! macbox-vphone: a [`macbox_core::DeviceBackend`] for iOS running under
//! [vphone-linux](https://github.com/YahiaAngelo/vphone-linux) QEMU.
//!
//! Two control planes reach the guest (see `docs/research/vphone-linux.md`):
//!
//! - [`vphoned`]: vphone-cli's guest daemon, HTTP/1.1 on guest vsock port 1339. It installs
//!   apps, takes screenshots, injects touches and buttons, reads syslog and shuts down.
//! - [`qmp`]: QEMU's machine protocol on a unix socket, for snapshots, `screendump` and a
//!   raw pointer / keyboard fallback.
//!
//! [`launcher`] builds the `run-vphone.sh` command (or, with `MACBOX_VPHONE_LAUNCH=direct`,
//! the equivalent QEMU command from [`direct`]), [`caps`] detects host capabilities, resolves
//! `accel = "auto"` and recommends a resource budget, [`criu`] holds the CRIU
//! checkpoint/restore recipe, and [`backend`] ties everything into [`VphoneBackend`]. The UI tree and text input are not offered by vphoned; they go through
//! WebDriverAgent ([`macbox_wda`]) when `wda_port` is configured, and [`wda`] brings WDA up
//! in the guest at boot (install, `.xctestconfiguration` from [`macbox_xctest`], FrontBoard
//! launch) without a Mac.

pub mod backend;
pub mod caps;
pub mod criu;
pub mod direct;
pub mod launcher;
pub mod prep;
pub mod qmp;
mod sock;
pub mod vphoned;
pub mod wda;

pub use backend::VphoneBackend;
pub use caps::{detect, recommend, resolve_accel, HostCaps, KvmStatus, Recommendation};
pub use launcher::{LaunchMode, LaunchOptions, LaunchPlan};
pub use qmp::{QmpClient, ScreendumpFormat};
pub use vphoned::{
    Connector, Health, HttpResponse, ScreenSize, UdsConnector, VphonedClient, VsockConnector,
};
pub use wda::{WdaBringUp, WdaOptions};
