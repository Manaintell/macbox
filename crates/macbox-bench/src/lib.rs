//! macbox-bench: hyperfine-style benchmarks of a macbox [`DeviceBackend`].
//!
//! The method follows hyperfine (docs/research/bench-methods.md:21-28, 84-87):
//! for every [`Scenario`], `warmup` unmeasured runs, then `runs` measured runs, each preceded
//! by a per-run *prepare* step (the `--prepare` analogue, e.g. `shutdown` before a cold
//! `boot`, `terminate` before `launch`, removing build outputs before a clean build). Each
//! measured run is timed with a monotonic clock ([`tokio::time::Instant`], which is
//! `std::time::Instant` outside of tests that pause time) and stored raw in nanoseconds.
//! [`stats::Stats`] then gives median / mean / stddev / min / max, p95 (only when n ≥ 20) and
//! MAD modified-Z outliers (hyperfine's rule; flagged, never dropped).
//!
//! Failures never abort the suite and never panic: a failed run is recorded in
//! [`ScenarioReport::errors`]; a scenario the backend reports as
//! [`macbox_core::Error::Unsupported`] (or whose tool is missing) is
//! [`ScenarioStatus::Skipped`] with the reason; a scenario lacking required configuration
//! (no artifact, bundle id, tap point or project dir) is skipped too.
//!
//! Output: [`to_json`] / [`from_json`] (schema [`SCHEMA_VERSION`]), [`to_markdown`] and
//! [`compare_markdown`] for side-by-side backend comparison. See `docs/BENCHMARKS.md`.
//!
//! ```no_run
//! # async fn demo(backend: std::sync::Arc<dyn macbox_core::DeviceBackend>) {
//! use macbox_bench::{run, to_markdown, BenchConfig, EnvInfo, Scenario};
//! let cfg = BenchConfig { runs: 20, scenarios: vec![Scenario::Screenshot], ..Default::default() };
//! let env = EnvInfo::detect(backend.name()).await;
//! let report = run(backend, &cfg, &env).await;
//! println!("{}", to_markdown(&report));
//! # }
//! ```

pub mod env;
mod report;
mod runner;
pub mod stats;

use std::path::PathBuf;
use std::time::Duration;

use macbox_core::{Error, Point};
use serde::{Deserialize, Serialize};

pub use env::{process_rss_kb, qemu_version, EnvInfo, HostInfo, Versions};
pub use macbox_core::DeviceBackend;
pub use report::{
    compare_markdown, from_json, to_json, to_markdown, BenchReport, Phase, RunError, Sample,
    ScenarioReport, ScenarioStatus, Unit, SCHEMA_VERSION,
};
pub use runner::{
    run, run_with_macbox_config, MAX_CONSECUTIVE_FAILURES, SETTLE_BUDGET, TAP_CHANGE_TIMEOUT,
};
pub use stats::Stats;

/// What to benchmark. Construct with a struct literal or `..Default::default()`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchConfig {
    /// Unmeasured runs before the measured ones (per scenario).
    pub warmup: u32,
    /// Measured runs per scenario. p95 is reported only when this is ≥ 20.
    pub runs: u32,
    /// Scenarios, run sequentially in this order.
    pub scenarios: Vec<Scenario>,
    /// App to launch for [`Scenario::Launch`].
    pub bundle_id: Option<String>,
    /// `.ipa` / `.app` to install for [`Scenario::Install`].
    pub artifact: Option<PathBuf>,
    /// Project to build for [`Scenario::Build`].
    pub project_dir: Option<PathBuf>,
    /// Point (device points) to tap for [`Scenario::TapToPixelChange`].
    pub tap_point: Option<Point>,
}

impl Default for BenchConfig {
    /// `warmup = 1`, `runs = 10` (hyperfine's minimum), [`Scenario::default_set`], no inputs.
    fn default() -> Self {
        BenchConfig {
            warmup: 1,
            runs: 10,
            scenarios: Scenario::default_set(),
            bundle_id: None,
            artifact: None,
            project_dir: None,
            tap_point: None,
        }
    }
}

/// One thing to measure. Serialized as `{"kind": "screenshot_fps", "seconds": 5}` etc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Scenario {
    /// Prepare: `shutdown()`. Timed: `boot()` (cold boot, or snapshot restore if the backend
    /// is configured for one). Skipped when `shutdown()` is unsupported, since timing an
    /// idempotent `boot()` of a running device would be meaningless.
    Boot,
    /// Timed: `status()`.
    Status,
    /// Timed: `install(artifact)`. No uninstall in between (the trait has none), so runs
    /// after the first measure a re-install.
    Install,
    /// Prepare: `terminate(bundle_id)`. Timed: `launch(bundle_id)` until the call returns
    /// (the backend's notion of launched, not first frame).
    Launch,
    /// Timed: one `screenshot()`.
    Screenshot,
    /// Each run: back-to-back `screenshot()` calls for `seconds`; value = captures per second.
    ScreenshotFps {
        /// Window length per run, in seconds (must be ≥ 1).
        seconds: u32,
    },
    /// Prepare: press `home` (best effort), then wait until two consecutive screenshots are
    /// byte-identical. Timed: `tap(tap_point)` until the first screenshot whose bytes differ
    /// from the baseline, polling at the maximum rate, with a 10 s budget
    /// ([`TAP_CHANGE_TIMEOUT`]). Compares encoded bytes (FNV-1a hash), not decoded pixels.
    TapToPixelChange,
    /// Timed: `ui_tree()`.
    UiTree,
    /// Timed: `macbox_build::build(project_dir)`. `clean`: prepare removes `.build/` and
    /// `xtool/` (SwiftPM / xtool outputs) first; clean Cargo builds are skipped (the target
    /// dir is not known). Not clean: rebuild without changes.
    Build {
        /// Remove build outputs before every run.
        clean: bool,
    },
}

impl Scenario {
    /// Scenarios run when none are given: every device scenario except `Boot` (slow) and
    /// `Build` (not a device operation).
    pub fn default_set() -> Vec<Scenario> {
        vec![
            Scenario::Status,
            Scenario::Screenshot,
            Scenario::ScreenshotFps { seconds: 5 },
            Scenario::UiTree,
            Scenario::Install,
            Scenario::Launch,
            Scenario::TapToPixelChange,
        ]
    }

    /// Every scenario kind, with `ScreenshotFps { seconds: 5 }` and both build variants.
    pub fn all() -> Vec<Scenario> {
        vec![
            Scenario::Boot,
            Scenario::Status,
            Scenario::Install,
            Scenario::Launch,
            Scenario::Screenshot,
            Scenario::ScreenshotFps { seconds: 5 },
            Scenario::TapToPixelChange,
            Scenario::UiTree,
            Scenario::Build { clean: true },
            Scenario::Build { clean: false },
        ]
    }

    /// Stable display name, also the key used to match scenarios across reports,
    /// e.g. `screenshot_fps_5s`, `build_clean`.
    pub fn name(&self) -> String {
        match self {
            Scenario::Boot => "boot".into(),
            Scenario::Status => "status".into(),
            Scenario::Install => "install".into(),
            Scenario::Launch => "launch".into(),
            Scenario::Screenshot => "screenshot".into(),
            Scenario::ScreenshotFps { seconds } => format!("screenshot_fps_{seconds}s"),
            Scenario::TapToPixelChange => "tap_to_pixel_change".into(),
            Scenario::UiTree => "ui_tree".into(),
            Scenario::Build { clean: true } => "build_clean".into(),
            Scenario::Build { clean: false } => "build_incremental".into(),
        }
    }

    /// Unit of the measured values.
    pub fn unit(&self) -> Unit {
        match self {
            Scenario::ScreenshotFps { .. } => Unit::Fps,
            _ => Unit::Ms,
        }
    }

    /// Upper bound on one measured run (the timed operation plus any untimed in-run work).
    pub fn timeout(&self) -> Duration {
        match self {
            Scenario::Boot => Duration::from_secs(3600),
            Scenario::Status => Duration::from_secs(60),
            Scenario::Install => Duration::from_secs(600),
            Scenario::Launch => Duration::from_secs(300),
            Scenario::Screenshot | Scenario::UiTree => Duration::from_secs(120),
            Scenario::ScreenshotFps { seconds } => {
                Duration::from_secs(u64::from(*seconds) + runner::SCREENSHOT_CALL_TIMEOUT.as_secs())
            }
            Scenario::TapToPixelChange => {
                SETTLE_BUDGET + TAP_CHANGE_TIMEOUT + Duration::from_secs(60)
            }
            Scenario::Build { .. } => macbox_build::BUILD_TIMEOUT + Duration::from_secs(60),
        }
    }

    /// One-line description of the timed span and the prepare step (used in reports).
    pub fn method(&self) -> &'static str {
        match self {
            Scenario::Boot => "prepare: shutdown(); timed: boot() returns",
            Scenario::Status => "timed: status() returns",
            Scenario::Install => "timed: install(artifact) returns (re-install after run 1)",
            Scenario::Launch => "prepare: terminate(bundle_id); timed: launch(bundle_id) returns",
            Scenario::Screenshot => "timed: one screenshot() returns",
            Scenario::ScreenshotFps { .. } => "back-to-back screenshot() for the window; value = captures / elapsed s",
            Scenario::TapToPixelChange => {
                "prepare: home + settle (2 identical screenshots); timed: tap() sent → end of first screenshot whose bytes differ (≤ 10 s)"
            }
            Scenario::UiTree => "timed: ui_tree() returns",
            Scenario::Build { clean: true } => "prepare: rm -rf .build xtool; timed: macbox_build::build()",
            Scenario::Build { clean: false } => "timed: macbox_build::build() with no changes (no-op rebuild)",
        }
    }
}

impl std::fmt::Display for Scenario {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name())
    }
}

impl std::str::FromStr for Scenario {
    type Err = Error;

    /// Parses `boot`, `status`, `install`, `launch`, `screenshot`, `screenshot-fps[:SECS]`
    /// (default 5), `tap-to-pixel-change` / `tap`, `ui-tree`, `build` / `build-incremental`,
    /// `build-clean`. `_` and `-` are interchangeable, case-insensitive; also accepts the
    /// [`Scenario::name`] forms (`screenshot_fps_10s`).
    fn from_str(s: &str) -> Result<Self, Error> {
        let norm = s.trim().to_ascii_lowercase().replace('_', "-");
        let (head, arg) = match norm.split_once([':', '=']) {
            Some((h, a)) => (h.to_string(), Some(a.to_string())),
            None => (norm.clone(), None),
        };
        let bad = || {
            Error::Config(format!(
                "unknown scenario '{s}' (expected boot|status|install|launch|screenshot|screenshot-fps[:SECS]|tap-to-pixel-change|ui-tree|build|build-clean)"
            ))
        };
        let sc = match (head.as_str(), arg.as_deref()) {
            ("boot", None) => Scenario::Boot,
            ("status", None) => Scenario::Status,
            ("install", None) => Scenario::Install,
            ("launch", None) => Scenario::Launch,
            ("screenshot", None) => Scenario::Screenshot,
            ("screenshot-fps" | "fps", None) => Scenario::ScreenshotFps { seconds: 5 },
            ("screenshot-fps" | "fps", Some(a)) => {
                let secs: u32 = a.trim_end_matches('s').parse().map_err(|_| bad())?;
                if secs == 0 {
                    return Err(Error::Config("screenshot-fps seconds must be ≥ 1".into()));
                }
                Scenario::ScreenshotFps { seconds: secs }
            }
            ("tap-to-pixel-change" | "tap" | "tap-latency", None) => Scenario::TapToPixelChange,
            ("ui-tree" | "uitree", None) => Scenario::UiTree,
            ("build" | "build-incremental" | "build-incr", None) => {
                Scenario::Build { clean: false }
            }
            ("build-clean", None) | ("build", Some("clean")) => Scenario::Build { clean: true },
            (h, None) if h.starts_with("screenshot-fps-") && h.ends_with('s') => {
                let secs: u32 = h["screenshot-fps-".len()..h.len() - 1]
                    .parse()
                    .map_err(|_| bad())?;
                if secs == 0 {
                    return Err(Error::Config("screenshot-fps seconds must be ≥ 1".into()));
                }
                Scenario::ScreenshotFps { seconds: secs }
            }
            _ => return Err(bad()),
        };
        Ok(sc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenario_parse_and_name_roundtrip() {
        for sc in Scenario::all() {
            assert_eq!(sc.name().parse::<Scenario>().unwrap(), sc, "{sc}");
        }
        assert_eq!(
            "tap".parse::<Scenario>().unwrap(),
            Scenario::TapToPixelChange
        );
        assert_eq!(
            "Screenshot-FPS:12".parse::<Scenario>().unwrap(),
            Scenario::ScreenshotFps { seconds: 12 }
        );
        assert_eq!(
            "build:clean".parse::<Scenario>().unwrap(),
            Scenario::Build { clean: true }
        );
        assert!("screenshot-fps:0".parse::<Scenario>().is_err());
        assert!("screenshot-fps:x".parse::<Scenario>().is_err());
        assert!("warp-drive".parse::<Scenario>().is_err());
        assert!("".parse::<Scenario>().is_err());
    }

    #[test]
    fn scenario_serde_shape() {
        let j = serde_json::to_string(&Scenario::ScreenshotFps { seconds: 3 }).unwrap();
        assert_eq!(j, r#"{"kind":"screenshot_fps","seconds":3}"#);
        assert_eq!(
            serde_json::to_string(&Scenario::Boot).unwrap(),
            r#"{"kind":"boot"}"#
        );
        let back: Scenario = serde_json::from_str(r#"{"kind":"build","clean":true}"#).unwrap();
        assert_eq!(back, Scenario::Build { clean: true });
    }

    #[test]
    fn default_config() {
        let c = BenchConfig::default();
        assert_eq!((c.warmup, c.runs), (1, 10));
        assert!(!c.scenarios.contains(&Scenario::Boot));
        assert_eq!(Scenario::ScreenshotFps { seconds: 2 }.unit(), Unit::Fps);
        assert!(Scenario::Boot.timeout() > Scenario::Status.timeout());
    }
}
