//! macbox-hostclient: Rust client for the Swift `macbox-host` daemon (hosts/macbox-host).
//!
//! - [`HostClient`]: typed methods for every route in `hosts/macbox-host/API.md`: info,
//!   images, jobs (+ build logs), sessions (incl. save/restore state), simulator devices,
//!   UI automation, workspaces, builds and artifacts.
//! - [`MacHostBackend`]: a `macbox_core::DeviceBackend` over one simulator device.
//! - [`release`]: upload a project, `xcodebuild archive` + `-exportArchive` on the host,
//!   stream the log, download the signed artifact (see docs/RELEASE.md).
//! - [`sync`]: manifest-based incremental upload (SHA-256) with a minimal ustar writer.

pub mod backend;
pub mod client;
pub mod error;
pub mod release;
pub mod sync;
pub mod types;

pub use backend::MacHostBackend;
pub use client::HostClient;
pub use error::{HostError, Result};
pub use release::{
    release, release_with_report, ExportMethod, ReleaseOptions, ReleaseReport, SigningStyle,
};
pub use types::*;
