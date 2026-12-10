//! macbox-electron: build Electron apps with electron-builder and run/observe their Linux
//! builds inside the sandbox over the Chrome DevTools Protocol.
//!
//! Research: docs/research/electron.md (critic.md overrides).
//!
//! # Build ([`build()`], [`build_with`])
//!
//! - [`detect()`] finds a `package.json` with `electron` in (dev)dependencies.
//! - `ElectronTarget::MacZip { arch }` runs `electron-builder --mac zip --<arch> --publish never`
//!   with `CSC_IDENTITY_AUTO_DISCOVERY=false`, producing an **unsigned** `.app`
//!   ([`macbox_core::Platform::Macos`]). Sign it afterwards with `macbox-build` / rcodesign
//!   using [`electron_entitlement_scopes`]: rcodesign recurses into nested helpers and
//!   frameworks by itself, but entitlements are not inherited, so each helper needs its own
//!   scoped `-e` (research: "rcodesign: nested signing", "settings not inherited").
//! - `ElectronTarget::LinuxDir` runs `electron-builder --linux dir`, producing
//!   `linux-unpacked/` ([`macbox_core::Platform::Linux`]) for [`ElectronBackend`].
//! - `MacArch::Universal` is rejected off macOS ([`macbox_core::Error::Unsupported`]).
//!
//! # Runtime ([`ElectronBackend`])
//!
//! A [`macbox_core::DeviceBackend`] for the Linux build: Xvfb (if needed), the app with
//! `--remote-debugging-port=0`, and a CDP connection to its window. Points are CSS pixels.
//!
//! # Verification status
//!
//! The CDP layer (DevToolsActivePort, `/json/list`, screenshot, input, AX tree, box models,
//! console logs) has an opt-in test against real Google Chrome (`MACBOX_CHROME=<path>`); the
//! electron-builder invocation, Xvfb and real Electron were not run on this (macOS) host.

pub mod ax;
pub mod backend;
pub mod build;
pub mod cdp;
pub mod detect;
pub mod devtools;
pub mod entitlements;
pub mod logs;

pub use backend::{
    find_app_executable, inspect_x_lock, launch_args, resolve_no_sandbox, DisplayMode,
    ElectronBackend, ElectronBackendConfig, SwipeMode, XLock,
};
pub use build::{
    build, build_with, builder_args, builder_command_argv, ElectronBuildOptions,
    ElectronBuildOutput, ElectronBuildRequest, ElectronTarget, HostOs, MacArch,
};
pub use cdp::{CdpClient, CdpEvent, CdpOptions};
pub use detect::{detect, ElectronProject, PackageManager};
pub use devtools::{parse_devtools_active_port, CdpTarget, DevToolsActivePort};
pub use entitlements::{
    electron_entitlement_scopes, electron_entitlements_plist,
    electron_plugin_helper_entitlements_plist, EntitlementScope, EntitlementsKind,
};
