//! macbox-core: the shared contract every other macbox crate builds on.
//!
//! - [`types`]: platform, artifacts, screenshots, UI tree, geometry.
//! - [`backend`]: the [`DeviceBackend`] trait that iOS / macOS runtimes implement.
//! - [`config`]: `macbox.toml` loading.
//! - [`element`]: the optional [`ElementActions`] capability (press / set text by element).
//! - [`error`]: the crate-wide [`Error`] type.
//! - [`process`]: helpers for running external tools (xtool, osxcross, rcodesign, qemu, ssh).

pub mod backend;
pub mod config;
pub mod element;
pub mod error;
pub mod process;
pub mod types;

pub use backend::DeviceBackend;
pub use config::{
    Accel, MacboxConfig, RemoteConfig, SdkConfig, SignConfig, VphoneConfig, VsockMode,
};
pub use element::{ActionPath, ElementActions, ElementHit, ElementTarget, TargetKey};
pub use error::{Error, Result};
pub use types::*;
