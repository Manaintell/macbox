//! macbox-darling: run macOS apps on Linux under [Darling](https://github.com/darlinghq/darling),
//! with no Apple hardware and no Apple software.
//!
//! [`DarlingBackend`] implements [`macbox_core::DeviceBackend`]: it shows apps on an X display
//! (a private Xvfb by default), installs `.app` bundles into the Darling prefix, launches them
//! with `darling shell`, captures their stdout/stderr, and takes screenshots and injects input
//! in-process over one X11 connection (`GetImage`, XTEST; see [`xserver`]), with ImageMagick
//! `import` and `xdotool` as fallbacks. Coordinates are X screen pixels (Xvfb is a 1x
//! display, so points == pixels). See [`backend`] for the verified behaviour this relies on.
//!
//! Runtime requirements (Linux, x86_64): Darling (e.g. the v0.1.20260608 `.deb`s), `Xvfb` (with
//! XTEST, as Xvfb has by default), `unzip` (for `.zip` artifacts). `xdotool` and ImageMagick
//! (`import`) are fallbacks: used when the in-process X path is off or cannot do a request.
//!
//! Every external command line is built by a pure function in [`argv`] (or
//! [`backend::launch_argv`] / [`backend::kill_argv`]) and executed through the
//! [`runner::ProcessRunner`] trait, so the backend is unit-tested with [`runner::FakeRunner`].

// `as_chunks` (suggested by newer clippy for `chunks_exact(N)`) needs Rust 1.88; the workspace
// MSRV is 1.80. `unknown_lints` keeps older clippy quiet about the newer lint name.
#![allow(unknown_lints)]
#![allow(clippy::chunks_exact_to_as_chunks)]

pub mod argv;
pub mod assets;
pub mod backend;
pub mod bundle;
pub mod config;
pub mod frame;
pub mod inspector;
pub mod keymap;
pub mod logs;
pub mod plist;
pub mod runner;
pub mod session;
pub mod theme;
pub mod xserver;

pub use backend::{DarlingBackend, BACKEND};
pub use config::{Appearance, DarlingConfig, XMode};
pub use frame::{Frame, Rect};
pub use inspector::{ActionPath, ElementActions, ElementHit, ElementTarget, TargetKey};
pub use logs::LogBuffer;
pub use runner::{
    CommandOutput, FakeRunner, ProcessRunner, RunningProcess, SpawnSpec, SystemRunner,
};
pub use session::{default_state_dir, SessionState};
pub use xserver::{FakeXServer, WindowInfo, X11Connector, XConnector, XServer};
