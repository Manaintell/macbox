//! macbox-darling: run macOS apps on Linux under [Darling](https://github.com/darlinghq/darling),
//! with no Apple hardware and no Apple software.
//!
//! [`DarlingBackend`] implements [`macbox_core::DeviceBackend`]: it shows apps on an X display
//! (a private Xvfb by default), installs `.app` bundles into the Darling prefix, launches them
//! with `darling shell`, captures their stdout/stderr, takes screenshots with ImageMagick
//! `import` and injects input with `xdotool`. Coordinates are X screen pixels (Xvfb is a 1x
//! display, so points == pixels). See [`backend`] for the verified behaviour this relies on.
//!
//! Runtime requirements (Linux, x86_64): Darling (e.g. the v0.1.20260608 `.deb`s), `Xvfb`,
//! `xdotool`, ImageMagick (`import`), `unzip` (for `.zip` artifacts).
//!
//! Every external command line is built by a pure function in [`argv`] (or
//! [`backend::launch_argv`] / [`backend::kill_argv`]) and executed through the
//! [`runner::ProcessRunner`] trait, so the backend is unit-tested with [`runner::FakeRunner`].

pub mod argv;
pub mod backend;
pub mod bundle;
pub mod config;
pub mod logs;
pub mod plist;
pub mod runner;
pub mod session;

pub use backend::{DarlingBackend, BACKEND};
pub use config::DarlingConfig;
pub use logs::LogBuffer;
pub use runner::{
    CommandOutput, FakeRunner, ProcessRunner, RunningProcess, SpawnSpec, SystemRunner,
};
pub use session::{default_state_dir, SessionState};
