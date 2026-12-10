//! macbox-remote: a [`DeviceBackend`](macbox_core::DeviceBackend) that drives the iOS Simulator
//! with `xcrun simctl`, either on this Mac ([`SimctlBackend::local`]) or on a shared remote Mac
//! over SSH ([`SimctlBackend::ssh`], configured by [`macbox_core::RemoteConfig`]).
//!
//! - [`runner`]: the [`CommandRunner`] abstraction with [`LocalRunner`] and [`SshRunner`]
//!   (`ssh -o BatchMode=yes -p <port> [-i <key>] <host> -- '<shell-quoted argv>'`, uploads by
//!   streaming `tar`/`cat` through ssh).
//! - [`simctl`]: parsers for `simctl list devices --json` and `log show --style ndjson`, and
//!   device selection.
//! - [`mock`]: [`MockRunner`], a scripted runner for tests.
//!
//! simctl has no touch, keyboard, hardware-button or accessibility-tree commands, so `tap`,
//! `swipe`, `type_text`, `press_button` and `ui_tree` return
//! [`Error::Unsupported`](macbox_core::Error::Unsupported) pointing at WebDriverAgent.

#![warn(missing_docs)]

pub mod backend;
pub mod mock;
pub mod runner;
pub mod simctl;

pub use backend::SimctlBackend;
pub use mock::{MockCall, MockRunner};
pub use runner::{join_quoted, shell_quote, CommandOutput, CommandRunner, LocalRunner, SshRunner};
pub use simctl::{parse_device_list, parse_log_ndjson, select_device, SimDevice};

#[cfg(test)]
mod backend_tests;
